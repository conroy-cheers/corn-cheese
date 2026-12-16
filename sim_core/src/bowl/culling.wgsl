// Current-frame Hi-Z. A tile can hide a kernel only if every covered
// pixel and sample is nearer than the kernel's nearest possible point.
struct View {
    camera: mat4x4f, light: mat4x4f, eye: vec4f, disabled: vec4u,
    corn: vec4u, // first index, indices per kernel, vertices per kernel, count
}
@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(2) var<storage,read_write> tiles: array<f32>;
@group(1) @binding(0) var<storage,read> positions: array<f32>;
@group(1) @binding(1) var<storage,read> indices: array<u32>;
struct Visible {
    count:u32, instances:u32, first:u32, base:u32, start:u32,
    mask:array<atomic<u32>,WORDS>,
    indices:array<u32>,
}
@group(1) @binding(2) var<storage,read_write> output: Visible;

@compute @workgroup_size(8,8)
fn reduceDepth(@builtin(global_invocation_id) id:vec3u) {
    let size = textureDimensions(depth);
    let begin = id.xy*8u;
    if any(begin>=size) { return; }
    var far = 0.;
    for (var y=0u; y<8u; y++) {
        for (var x=0u; x<8u; x++) {
            let pixel = vec2i(min(begin+vec2u(x,y),size-1u));
            for (var s=0; s<SAMPLES; s++) {
                far = max(far,textureLoad(depth,pixel,s));
            }
        }
    }
    tiles[id.y*((size.x+7u)/8u)+id.x] = far;
}

var<workgroup> low: array<vec3f,64>;
var<workgroup> high: array<vec2f,64>;

@compute @workgroup_size(64)
fn testCorn(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) lane:u32) {
    let count = view.corn.z;
    var lo = vec3f(1e20);
    var hi = vec2f(-1e20);
    // Bound every actual skin vertex, including displaced mesh coating.
    // The bowl camera is orthographic. All triangles lie inside these bounds.
    for (var i=lane; i<count; i+=64u) {
        let base = (group.x*count+i)*STRIDE;
        let p = view.camera*vec4f(positions[base],positions[base+1u],positions[base+2u],1.);
        let screen = p.xy*vec2f(0.5,-0.5)+0.5;
        lo = min(lo,vec3f(screen,p.z));
        hi = max(hi,screen);
    }
    low[lane] = lo;
    high[lane] = hi;
    workgroupBarrier();
    if lane<8u {
        for (var j=8u;j<64u;j+=8u) {
            lo = min(lo,low[lane+j]);
            hi = max(hi,high[lane+j]);
        }
        low[lane] = lo;
        high[lane] = hi;
    }
    workgroupBarrier();
    if lane==0u {
        for (var j=1u;j<8u;j++) {
            lo = min(lo,low[j]);
            hi = max(hi,high[j]);
        }
        low[0] = lo;
        high[0] = hi;
    }
    workgroupBarrier();
    let size = textureDimensions(depth);
    let a = floor(low[0].xy*vec2f(size)-1.);
    let b = ceil(high[0]*vec2f(size)+1.);
    let begin = vec2u(clamp(a,vec2f(0.),vec2f(size)))/8u;
    let end = (vec2u(clamp(b,vec2f(0.),vec2f(size)))+7u)/8u;
    let span = end-begin;
    if all(b>vec2f(0.)) && all(a<vec2f(size)) {
        for (var t=lane; t<span.x*span.y; t+=64u) {
            let tile = begin+vec2u(t%span.x,t/span.x);
            if tiles[tile.y*((size.x+7u)/8u)+tile.x] >= low[0].z-0.00001 {
                atomicOr(&output.mask[group.x/32u],1u<<(group.x%32u));
                break;
            }
        }
    }
}

// Stable draw order avoids changing depth ties between redraws. Each group
// counts the preceding set bits, so compaction never needs a CPU readback.
@compute @workgroup_size(64)
fn compactCorn(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) lane:u32) {
    let word = group.x/32u;
    let bit = 1u<<(group.x%32u);
    let mask = atomicLoad(&output.mask[word]);
    let visible = (mask&bit)!=0u;
    let last = group.x+1u==view.corn.w;
    if !visible && !last { return; }
    var prior = countOneBits(mask&(bit-1u));
    for (var i=0u; i<word; i++) { prior+=countOneBits(atomicLoad(&output.mask[i])); }
    let n = view.corn.y;
    if last && lane==0u {
        output.count = n*(prior+u32(visible));
        output.instances = 1u;
    }
    if !visible { return; }
    let first = view.corn.x+group.x*n;
    for (var i=lane; i<n; i+=64u) { output.indices[prior*n+i] = indices[first+i]; }
}
