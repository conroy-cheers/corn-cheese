// World-space surface nets. All geometry uses the same shadow and lighting passes.
struct Point { p:vec4f, n:vec4f }
@group(0) @binding(2) var<storage, read_write> field: array<atomic<u32>>;
struct BowlVertex { shading:array<f32,11>, xy:u32, zTag:u32 }
@group(0) @binding(6) var<storage, read_write> vertices: array<BowlVertex>;
struct Draw {
    // 0..3 indirect draw, 4 overflow, 5 deformable vertex count,
    // 6 last tick, 7 elapsed ticks, 8 diagnostic point vertex count,
    // 9 active filaments, 10 web candidates.
    args: array<atomic<u32>, 64>,
    records: array<vec4u>,
}
@group(0) @binding(7) var<storage, read_write> draw: Draw;
const PLANE = WIDTH*WIDTH;
const DENSE = PLANE*WIDTH;
const EMPTY = DENSE+SPILL_SLOTS;
const VOXELS = EMPTY+1u;
// Ring centers stay in full precision. The two ellipse vectors, in mm,
// fit in three pairs of half floats. Store material position and fork too.
struct RingRecord { center:vec3f, t:f32, axes:vec3u, fork:f32 }
struct Snapshot {
    stamp:f32, age:f32, key:u32, last:u32,
    rings:array<RingRecord,RINGS_PER_PULL>,
}
struct PullRoot {
    axis: vec4f,
    path: array<vec4f, (ROOT_STEPS+1u)>,
    history: array<Snapshot,2>,
    head: u32,
    queue: array<u32,3>, // reuse the alignment gap before the histories
    parcel: Trail,
    foot: Trail,
    lip: Trail,
}
struct MeshScratch {
    flowTicks: u32,
    cells: array<Point, VOXELS>,
    roots: array<PullRoot>,
}
@group(0) @binding(8) var<storage, read_write> mesh: MeshScratch;
const origin = vec3f(vec2f(-0.001*f32(WIDTH)), -0.018);
const dx = 0.002;

// Keep the bed fixed. Above the rim, let the sampling lattice translate
// with the load. A whole voxel of travel just relabels the samples there.
// Interpolate between the two domains in the gap, with an exact inverse for splats.
const bed = 0.030;
const gap = 0.008;
fn gridShift()->vec3f {
    let g = motor.pose.xyz/dx;
    return (g-round(g))*dx;
}
fn gridAt(x:vec3f)->vec3f {
    let s = gridShift();
    let t = clamp((x.z-bed)/(gap+s.z),0.,1.);
    return (x-t*s-origin)/dx;
}
fn worldAt(g:vec3f)->vec3f {
    let x = origin+dx*g;
    return x+gridShift()*clamp((x.z-bed)/gap,0.,1.);
}

// Cheese stores a unit direction in rgb. Only free fibers use its
// orientation. Its length after emit() carries the same occlusion everywhere.
const cheese = vec4f(1., 0., 0., 0.24);
const metal = vec4f(0.46, 0.55, 0.62, 0.16);

// The refit buffer begins with one displacement and one reference
// position per parcel, followed by knots and then per-vertex bindings.
fn knotBase(owner:u32)->u32 {
    return 2u*u.counts.y+14u*owner;
}

fn record(i:u32)->u32 {
    return u.counts.y*16u+i;
}

fn put(index: u32, x: vec3f, n: vec3f, c: vec4f, h: f32) {
    vertices[index] = BowlVertex(array<f32,11>(
        x.x,x.y,x.z,n.x,n.y,n.z,c.r,c.g,c.b,c.a,h),0u,0u);
}

fn point(p: vec3f, n: vec3f)->Point {
    return Point(vec4f(p, 1.), vec4f(n, 0.));
}
// p.w carries contact occlusion. n.w carries local optical thickness.
fn emit(i: u32, p: Point, c: vec4f, h: f32) {
    put(i, p.p.xyz, p.n.xyz, vec4f(c.rgb*p.p.w, c.a), h+p.n.w);
}

fn reserveQuad()->u32 {
    let i = atomicAdd(&draw.args[0], 6u);
    if i>=arrayLength(&vertices) {
        atomicSub(&draw.args[0], 6u);
        atomicStore(&draw.args[4], 1u);
    }
    return i;
}

fn quad(a: Point, b: Point, c: Point, d: Point, color: vec4f, h: f32) {
    gradientQuad(a, b, c, d, color, color, h);
}

fn gradientQuad(a: Point, b: Point, c: Point, d: Point, ab: vec4f, cd: vec4f, h: f32) {
    coloredQuad(a, b, c, d, ab, ab, cd, cd, h);
}

fn coloredQuad(a: Point, b: Point, c: Point, d: Point, ca: vec4f, cb: vec4f, cc: vec4f, cd: vec4f, h: f32)->vec2u {
    let i = reserveQuad();
    if i>=arrayLength(&vertices) {
        return vec2u(i,0u);
    }
    let f = select(2u, 0u, dot(cross(b.p.xyz-a.p.xyz, d.p.xyz-a.p.xyz), a.n.xyz)>=0.);
    emit(i+f, a, ca, h);
    emit(i+1u, b, cb, h);
    emit(i+2u-f, c, cc, h);
    emit(i+3u+f, c, cc, h);
    emit(i+4u, d, cd, h);
    emit(i+5u-f, a, ca, h);
    return vec2u(i,f);
}

// Backward displacement in two-micron units. The three unused high bits
// encode a one-to-eight tick interval. Zero X rejects the match while retaining the owner.
fn packMotion(delta:vec3f, tag:u32, ticks:u32)->vec2u {
    let v = vec3u(clamp(round(delta*500000.)+vec3f(16384.),vec3f(1.),vec3f(32767.)));
    let span = max(1u,ticks)-1u;
    let bits = vec3u(span&1u,(span>>1u)&1u,span>>2u)*32768u;
    let packed = v|bits;
    return vec2u(select(0u,packed.x|(packed.y<<16u),ticks!=0u),packed.z|(tag<<16u));
}
fn writeMotion(i:u32, motion:vec2u) {
    vertices[i].xy = motion.x;
    vertices[i].zTag = motion.y;
}
fn quadMotion(span:vec2u, a:vec2u, b:vec2u, c:vec2u, d:vec2u) {
    let i = span.x;
    if i>=arrayLength(&vertices) { return; }
    let flip = span.y;
    writeMotion(i+flip,a);
    writeMotion(i+1u,b);
    writeMotion(i+2u-flip,c);
    writeMotion(i+3u+flip,c);
    writeMotion(i+4u,d);
    writeMotion(i+5u-flip,a);
}

// Outside the dense grid only occupied samples and their incident cells
// need storage. Both regions share one integer lattice, including faces,
// normals and flow across the seam. The field clear also frees these keys.
fn dense(c:vec3i)->bool {
    return all(vec3u(c)<vec3u(WIDTH));
}
fn denseIndex(c:vec3i)->u32 {
    return u32(c.x+i32(WIDTH)*(c.y+i32(WIDTH)*c.z));
}

// 11/11/10 signed bits at 2 mm cover the entire 2 m table. Bias away
// from 0 (empty) and 1 (reserved), both well outside the table.
// Double hashing uses an odd
// stride so every slot is reachable in the power-of-two table.
const BIAS = vec3i(1024,1024,512);
fn spillKey(c:vec3i)->u32 {
    let p = vec3u(c+BIAS);
    if any(p>=vec3u(2048u,2048u,1024u)) { return 0u; }
    return p.x|(p.y<<11u)|(p.z<<22u);
}
fn spillSlot(key:u32, create:bool)->u32 {
    if key<=1u { return EMPTY; }
    let start = arrayLength(&field)-SPILL_SLOTS;
    let h = key*2654435769u;
    var slot = (h>>16u)&(SPILL_SLOTS-1u);
    for (var n=0u;n<64u;n++) {
        let j = start+slot;
        var found = atomicLoad(&field[j]);
        if found==0u && create {
            // Avoid WebKit's invalid Metal compare-exchange result type.
            // Only the lane advancing 0 -> 1 can publish a key. A racing
            // max(1) leaves any published key intact.
            if atomicMax(&field[j],1u)==0u {
                atomicStore(&field[j],key);
            }
            found = atomicLoad(&field[j]);
        }
        // Retry the same slot until published, within the probe budget.
        // Skipping it could allocate the same coordinate twice.
        if found==1u { continue; }
        if found==key { return DENSE+slot; }
        if found==0u { break; }
        slot = (slot+(h|1u))&(SPILL_SLOTS-1u);
    }
    return EMPTY;
}
fn linear(c:vec3i)->u32 {
    if dense(c) { return denseIndex(c); }
    return spillSlot(spillKey(c),false);
}
fn allocate(c:vec3i)->u32 {
    if dense(c) { return denseIndex(c); }
    let i = spillSlot(spillKey(c),true);
    if i==EMPTY { atomicStore(&draw.args[4],1u); }
    return i;
}
fn coord(i: u32)->vec3i {
    if i>=DENSE {
        let key = atomicLoad(&field[arrayLength(&field)-SPILL_SLOTS+i-DENSE]);
        return vec3i(vec3u(key&2047u,(key>>11u)&2047u,key>>22u))-BIAS;
    }
    return vec3i(vec3u(i%WIDTH, (i/WIDTH)%WIDTH, i/PLANE));
}
// Sample corn, bulk cheese and pulled fibers outside the surface.
// The proxy channel also marks regions where the liquid can climb the corn.
const ISOVALUE = 221.;

fn showCoating()->bool {
    return u.counts.y>0u && u.display.x==0u && u.display.y==0u && (u.display.w&1u)!=0u && u.material.y>0.;
}

fn occlusion(x: vec3f, n: vec3f)->f32 {
    if !enabled(FX_Occlusion) || u.display.x!=0u || u.display.y!=0u {
        return 1.;
    }
    let p = gridAt(x+0.0019*n);
    let base = vec3i(floor(p));
    var amount = 0.;
    for (var j = 0u;j<8u;j++) {
        let offset = vec3i(i32(j&1u), i32((j>>1u)&1u), i32(j>>2u));
        let index = linear(base+offset);
        let w = 1.-abs(fract(p)-vec3f(offset));
        let volume = max(densityAt(index), iso(index)+ISOVALUE)+f32(atomicLoad(&field[index+VOXELS]));
        let threads = f32(atomicLoad(&field[index+3u*VOXELS]));
        amount+=w.x*w.y*w.z*min(1., (volume+threads)/470.);
    }
    return 1.-0.70*amount;
}

fn edible(x: vec3f, n: vec3f)->Point {
    return Point(vec4f(x, occlusion(x, n)), vec4f(n, 0.));
}

fn tint(t: f32)->vec4f {
    if u.display.x==0u {
        return cheese;
    }
    return vec4f(mix(vec3f(0.06, 0.22, 0.91), vec3f(0.96, 0.13, 0.02), clamp((t-22.)/48., 0., 1.)), 0.4);
}

// Clip a parcel's density to its own side of the steel. A splat is wider
// than the spoon is thick, especially where a strand pulls on its root.
// Use the local tangent plane only within the dish, fading out at the lip.
fn spoonPlane(x: vec3f)->vec4f {
    let frame = basis(motor.pose.w, motor.angles.x);
    let p = transpose(frame)*(x-motor.pose.xyz);
    let q = p.xy/size;
    let side = p.z-0.010*dot(q, q);
    if dot(q, q)>=1. || abs(side)>0.010 {
        return vec4f(0., 0., 0., 1.);
    }
    let n = frame*normalize(vec3f(-0.020*q/size, 1.));
    let direction = select(-n, n, side>=0.);
    let offset = dot(direction, frame*vec3f(0., 0., side));
    return vec4f(direction, offset+0.006*smoothstep(0.84, 1., length(q)));
}

fn retained(plane: vec4f, delta: vec3f)->f32 {
    return smoothstep(-0.00038, 0.00115, plane.w+dot(plane.xyz, delta));
}

// The initial bed is seeded bottom to top. A few upper parcels carry
// browned spots from broiling. Their color moves with them through a stir.
// The high half of the density word can hold either this pigment or the
// diagnostic temperature. Both are averaged with the same kernel.
fn pigmentOf(i: u32)->f32 {
    if u.display.x!=0u {
        return food[i].v.w/80.;
    }
    let layer = f32(i)/f32(u.counts.y);
    let seed = fract(f32(i)*0.618034+0.31);
    return smoothstep(0.51, 0.86, layer)*smoothstep(0.68, 0.86, seed);
}

// Preserve the diagnostic split at the old dense reconstruction bounds.
fn looseDrop(g:vec3f)->bool {
    let original = g + vec3f(vec2f(f32(112u-WIDTH)*0.5),0.);
    return any(original<vec3f(3.)) || any(original>vec3f(108.));
}

@compute @workgroup_size(64)
fn splat(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i>=u.counts.x {
        return;
    }
    let f = food[i];
    let x = gridAt(f.x.xyz);
    let base = vec3i(round(x));
    if i>=u.counts.y {
        for (var z = -2;z<=2;z++) {
            for (var y = -2;y<=2;y++) {
                for (var a = -2;a<=2;a++) {
                    let p = base+vec3i(a, y, z);
                    let q = (worldAt(vec3f(p))-f.x.xyz)/dx;
                    let occupancy = 1.-smoothstep(0.9, 2.65, length(q));
                    if occupancy>0. {
                        let cell = allocate(p);
                        if cell!=EMPTY { atomicMax(&field[VOXELS+cell], u32(480.*occupancy)); }
                    }
                }
            }
        }
        return;
    }
    // A given parcel owns at most one strand. Invalidate last frame's
    // sample before the active owners write their paths in filaments().
    mesh.roots[i].axis = vec4f(0.);
    let trail = follow(mesh.roots[i].parcel,f.x.xyz);
    mesh.roots[i].parcel = trail;
    if REFIT {
        draw.records[u.counts.y+i] = bitcast<vec4u>(f.x);
    }
    let ticks = interval(trail);
    if i==0u { mesh.flowTicks = ticks; }
    let flow = movement(trail,ticks);
    // Only particle diagnostics draw individual octahedra.
    if u.display.y!=0u {
        if !enabled(FX_Fluid) { return; }
        let r = f.x.w;
        for (var j = 0u;j<4u;j++) {
            let angle = f32(j)*PI/2.;
            let a = vec3f(cos(angle), sin(angle), 0.);
            let b = vec3f(-a.y, a.x, 0.);
            let z = vec3f(0., 0., 1.);
            let p = f.x.xyz;
            let color = tint(f.v.w);
            let face = coloredQuad(point(p+r*a, a), point(p+r*z, z), point(p+r*b, b), point(p-r*z, -z),
                                   color,color,color,color,r*2.);
            let motion = packMotion(flow.delta,0xffffu,flow.ticks);
            quadMotion(face,motion,motion,motion,motion);
            if REFIT && face.x<arrayLength(&vertices) {
                for(var z0=0u;z0<6u;z0++) { draw.records[record(face.x+z0)].w = i+1u; }
            }
        }
        return;
    }
    if !enabled(FX_LooseDrops) && looseDrop(x) { return; }
    // Approximate the voxel average instead of point-sampling a moving
    // parcel. Poly6 has variance R²/11 per axis, a unit box adds 1/12.
    // Limit the widening so a centered drop survives the 0.72 core filter
    // and the extra support stays inside the existing five-sample stencil.
    let radius = u.settings.y*1.53/dx;
    let r2 = radius*radius;
    let spread = min(11./12., min(0.20*r2, max(0., 2.5*2.5-r2)));
    let invRadius2 = 1./(r2+spread);
    let scale = radius*sqrt(invRadius2);
    let peak = 422.*scale*scale*scale;
    let plane = spoonPlane(f.x.xyz);
    let color = pigmentOf(i);
    for (var z = -2;z<=2;z++) {
        for (var y = -2;y<=2;y++) {
            for (var a = -2;a<=2;a++) {
                let p = base+vec3i(a, y, z);
                let r = (worldAt(vec3f(p))-f.x.xyz)/dx;
                let w = 1.-dot(r, r)*invRadius2;
                if w>0. {
                    let v = u32(peak*w*w*w*retained(plane, r*dx)*select(f.old.w, 1., f.old.w==0.));
                    deposit(p,v,color,flow,i);
                }
            }
        }
    }
}
// Extend the reconstructed pool a short way up a pulled strand. Each
// endpoint contributes a local taper towards its own adjacent knot.
fn flare(x: vec3f, knot: vec3f, parcel:u32, age:f32) {
    let span = distance(x, knot);
    let h = u.settings.y;
    if span<h*0.55 {
        return;
    }
    let center = mix(x, knot, min(0.62, 0.72*h/span));
    let trail = follow(mesh.roots[parcel].foot,center);
    mesh.roots[parcel].foot = trail;
    let flow = attachmentFlow(trail,age);
    let color = pigmentOf(parcel);
    let axis = safe(knot-x);
    let extension = smoothstep(h, 3.*h, span);
    let plane = spoonPlane(x);
    let base = vec3i(round(gridAt(center)));
    for (var z = -2;z<=2;z++) {
        for (var y = -2;y<=2;y++) {
            for (var a = -2;a<=2;a++) {
                let p = base+vec3i(a, y, z);
                let d = (worldAt(vec3f(p))-center)/h;
                // Pull the surface along the attachment direction. Keep
                // the support short even as the far knot moves away.
                let u0 = dot(d, axis);
                let w = max(0., 1.-(dot(d, d)-0.43*extension*u0*u0)/1.55);
                if w>0. {
                    let v = u32((173.+93.*extension)*w*w*retained(plane, worldAt(vec3f(p))-x));
                    deposit(p,v,color,flow,parcel);
                }
            }
        }
    }
}

// The narrow parts of the pull disappear below an isosurface threshold.
// Integrate their projected area into a separate occlusion field, so a
// nearby liquid surface can follow them without thickening free spans.
fn shadeSpan(a: vec3f, b: vec3f, radius: f32) {
    let span = distance(a, b)/dx;
    let steps = clamp(u32(ceil(span)), 1u, 32u);
    let weight = 161.*(radius/0.00034)*span/f32(steps);
    for (var j = 0u;j<steps;j++) {
        let x = mix(a, b, (f32(j)+0.5)/f32(steps));
        let base = vec3i(round(gridAt(x)));
        for (var z = -1;z<=1;z++) {
            for (var y = -1;y<=1;y++) {
                for (var i = -1;i<=1;i++) {
                    let p = base+vec3i(i, y, z);
                    let d = (x-worldAt(vec3f(p)))/dx;
                    let w = max(0., 1.-dot(d, d)/2.25);
                    if w>0. {
                        let cell = allocate(p);
                        if cell!=EMPTY { atomicAdd(&field[cell+3u*VOXELS], u32(weight*w*w)); }
                    }
                }
            }
        }
    }
}

// The five knots can straddle the steel even when each knot individually
// clears it. Carry an intact pull up the inside of the spoon, over its lip
// and down to the free tail. Work in the spoon frame for either link order.
struct Draping {
    rim: vec3f,
    outward: vec3f,
    up: vec3f,
    reverse: bool,
    guided: bool,
}

fn drape(a: vec3f, b: vec3f, intact: bool)->Draping {
    var guide: Draping;
    if !intact || u.display.y!=0u {
        return guide;
    }
    let frame = basis(motor.pose.w, motor.angles.x);
    let pa = transpose(frame)*(a-motor.pose.xyz);
    let pb = transpose(frame)*(b-motor.pose.xyz);
    let reverse = pb.z>pa.z;
    let top = select(pa, pb, reverse);
    let tail = select(pb, pa, reverse);
    let q = top.xy/size;
    let r = dot(q, q);
    let above = top.z-0.010*r;
    let bottom = tail.xy/size;
    let below = 0.010*min(1., dot(bottom, bottom))-tail.z;
    if r>1. || above<0. || above>0.014 || below<0. || top.z-tail.z<0.009 {
        return guide;
    }
    // A pull which already clears the lip needs no bend. Otherwise use
    // the load position and the pull direction to select the exit point.
    let t = clamp((top.z-0.010)/(top.z-tail.z), 0., 1.);
    if length(mix(top.xy, tail.xy, t)/size)>1.08 {
        return guide;
    }
    let bias = q+0.17*bottom;
    let direction = normalize(select(bias, vec2f(1., 0.), dot(bias, bias)<1e-8));
    let rim = tool(vec3f(direction*size, 0.010));
    let outward = frame*normalize(vec3f(direction/size, 0.));
    return Draping(rim, outward, frame[2], reverse, true);
}

// Both the mesh and its occupancy samples use the same guided centerline.
fn pullNode(k: u32, index: u32, a: vec3f, b: vec3f, guide: Draping)->vec3f {
    if index==0u {
        return a;
    }
    if index==6u {
        return b;
    }
    let knot = strands[k].x[index-1u].xyz;
    if !guide.guided {
        return knot;
    }
    let i = select(index, 6u-index, guide.reverse);
    if i==1u {
        return guide.rim-0.00102*guide.outward+0.00116*guide.up;
    }
    let down = guide.rim+0.00107*guide.outward-0.00038*guide.up;
    if i==2u {
        return down;
    }
    let tail = select(b, a, guide.reverse);
    let t = f32(i-2u)*0.25;
    // Ease back onto the simulated path below the point of contact.
    let chord = mix(down, tail, t);
    let slack = max(0., dot(guide.outward, down-tail));
    let bow = guide.outward*min(0.003, 0.24*slack)*4.*t*(1.-t);
    return mix(chord+bow, knot, 0.35*smoothstep(0.14, 1., t));
}

// The spoon guide can change the path after the solve. Check what we
// actually draw, including the frame before history() returns the mass.
fn blockedPull(k:u32, a:vec3f, b:vec3f, guide:Draping, broken:bool)->bool {
    var p = a;
    for (var j=0u; j<6u; j++) {
        let q = pullNode(k,j+1u,a,b,guide);
        if !(broken && j==2u) && crossesSkillet(p,q,0.) { return true; }
        p = q;
    }
    return false;
}

fn attachmentLoad(link: Link)->f32 {
    let contact = smoothstep(0.90, 1.21, link.birth/u.settings.y);
    return (0.14+0.86*contact)*(1.-smoothstep(0.46, 1., link.damage));
}

// Broader attachments draw a patch of the surface along with them. Keep
// the deposit at the spoon, never along the hanging span or across a cut.
fn mantle(guide: Draping, load: f32, parcel: u32, support: f32, age:f32) {
    let along = cross(guide.up, guide.outward);
    let color = pigmentOf(parcel);
    let root = food[parcel].x.xyz;
    let gap = dot(guide.rim-root, guide.outward);
    let contact = support*(1.-smoothstep(0.008, 0.016, gap))*(0.32+0.68*load);
    let height = clamp(dot(root-guide.rim, guide.up), -0.002, 0.003);
    let center = guide.rim-0.0021*guide.outward+(0.00122+0.24*height)*guide.up;
    let base = vec3i(round(gridAt(center)));
    let trail = follow(mesh.roots[parcel].lip,center);
    mesh.roots[parcel].lip = trail;
    let flow = attachmentFlow(trail,age);
    let reach = 0.0042+0.0019*load;
    for (var z = -4;z<=4;z++) {
        for (var y = -4;y<=4;y++) {
            for (var x = -4;x<=4;x++) {
                let p = base+vec3i(x, y, z);
                let delta = worldAt(vec3f(p))-center;
                let r = dot(delta, guide.outward);
                let z0 = dot(delta, guide.up);
                // Bend the patch over the edge with the guided strand. Keep the
                // underside thin inside the bowl of the spoon.
                let bend = smoothstep(0., 0.0048, r);
                let d = vec3f(dot(delta, along)/reach, r/0.0065,
                              (z0+0.15*r+0.00125*bend)/(0.00345+0.00080*bend));
                let w = max(0., 1.-dot(d, d));
                let v = u32(520.*contact*w*w);
                if v>0u {
                    deposit(p,v,color,flow,parcel);
                }
            }
        }
    }
}

@compute @workgroup_size(64)
fn roots(@builtin(global_invocation_id) id: vec3u) {
    if REFIT && id.x==0u {
        // Only diagnostic points have emitted geometry in splat().
        atomicStore(&draw.args[8],atomicLoad(&draw.args[0]));
    }
    let k = id.x/6u;
    let span = id.x%6u;
    if k>=u.counts.y*3u || u.display.y!=0u {
        return;
    }
    let link = links[k];
    if link.j==0u || link.activeTime==0. {
        return;
    }
    let a = food[k/3u];
    let b = food[link.j-1u];
    let guide = drape(a.x.xyz, b.x.xyz, link.activeTime>0.);
    let p = pullNode(k, span, a.x.xyz, b.x.xyz, guide);
    let q = pullNode(k, span+1u, a.x.xyz, b.x.xyz, guide);
    if crossesSkillet(p,q,0.) { return; }
    if enabled(FX_SpoonMantle) && guide.guided && span==select(0u, 5u, guide.reverse) {
        let support = smoothstep(0.006, 0.018, distance(a.x.xyz, b.x.xyz));
        mantle(guide, attachmentLoad(link), select(k/3u, link.j-1u, guide.reverse), support, link.activeTime);
    }
    if enabled(FX_RootFlares) && span==0u {
        flare(p, q, k/3u, link.activeTime);
    }
    if enabled(FX_RootFlares) && span==5u {
        flare(q, p, link.j-1u, link.activeTime);
    }
    if !(link.activeTime<0. && span==2u) {
        shadeSpan(p, q, strandRadius(distance(a.x.xyz, b.x.xyz)));
    }
}

// Signed distance to the top and sides of the projected pool. Keep
// the handoff in world space so orbiting cannot change the silhouette.
fn poolEdge(p: vec3f)->f32 {
    // Keep low spills on the mesh even where the wall curves inward.
    let rho = length(p.xy);
    var side = rho-0.072;
    if rho>0.053 && p.z<0.017 {
        side = length(vec2f(rho-0.053,p.z-0.017))-0.019;
    }
    return max(p.z-poolHeight()-0.0045,side);
}

// A top-down sheet has no sides where the spoon splits the pool into
// overlapping layers. Keep the density contour as a backing surface within
// one dish radius plus a few cells of wake. Leave the sheet and its shadow
// intact so there is no moving cut at the boundary of this patch.
fn meshEdge(p:vec3f)->f32 {
    return max(poolEdge(p),size.y+4.*dx-distance(p,motor.pose.xyz));
}

// Low 17 bits hold filtered density (16 bits plus at most 309 from
// contact and lift). The upper byte holds the eight corner signs.
const DENSITY_MASK = 0x1ffffu;
const MESH_FACE = 1u<<22u;
const NEEDS_VERTEX = 1u<<23u;

fn densityAt(i: u32)->f32 {
    return f32(atomicLoad(&field[i])&65535u);
}
// A short tent filter suppresses parcel-sized dimples. Preserve the core
// of isolated drops. Lower the isovalue only in a wet contact band, with
// finite support in both the corn and the liquid fields.
@compute @workgroup_size(64)
fn filterSurface(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    let raw = densityAt(i);
    if raw==0. {
        return;
    }
    let pos = coord(i);
    let interior = all(vec3u(pos-vec3i(1))<vec3u(WIDTH-2u));
    var total = 0.;
    for (var z = -1;z<=1;z++) {
        for (var y = -1;y<=1;y++) {
            let w = f32((2-abs(y))*(2-abs(z)));
            if interior {
                let b = u32(i32(i)+y*i32(WIDTH)+z*i32(PLANE));
                total+=w*(densityAt(b-1u)+2.*densityAt(b)+densityAt(b+1u));
            } else {
                for (var x=-1;x<=1;x++) {
                    total+=w*f32(2-abs(x))*densityAt(linear(pos+vec3i(x,y,z)));
                }
            }
        }
    }
    let filtered = select(raw, max(raw*0.72, mix(raw, total/64., 0.69)), enabled(FX_DensityFilter));
    let occupied = f32(atomicLoad(&field[i+VOXELS]))/480.;
    let contact = smoothstep(0., 0.61, occupied)*smoothstep(0., 95., filtered);
    let rise = select(0., contact*min(161., 102.*u.material.y), showCoating() && enabled(FX_Meniscus));
    // A strand can raise an existing contour into a meniscus. Leave the
    // interior of gaps and the free span to the sub-grid mesh.
    let pulls = f32(atomicLoad(&field[i+3u*VOXELS]));
    let lift = 148.*smoothstep(0., 115., filtered)*smoothstep(10., 228., pulls);
    // Flag the solid side of each potential crossing. All eight cells
    // sharing that corner need vertices, plus a one-cell band for relaxation.
    // Piggyback on the sign writes to skip the rest of the pool in cells().
    let level = u32(filtered+rise+select(0., lift, enabled(FX_StrandLift)));
    let solid = level>u32(ISOVALUE);
    var edge = 0.;
    if solid && u.disabled.z!=0u { edge = meshEdge(worldAt(vec3f(pos))); }
    atomicOr(&field[i+2u*VOXELS], level|select(0u, MESH_FACE, solid && edge>=0.));
    if solid {
        let vertex = select(0u, NEEDS_VERTEX, edge>= -dx);
        for (var j = 0u;j<8u;j++) {
            var cell = i-((j&1u)+(j&2u)*(WIDTH/2u)+(j&4u)*(PLANE/4u));
            if !interior { cell = allocate(pos-cornerOf(j)); }
            if cell!=EMPTY { atomicOr(&field[cell+2u*VOXELS],vertex|(1u<<(24u+j))); }
        }
    }
}

fn cornerOf(j:u32)->vec3i {
    return vec3i(vec3u(j&1u,(j>>1u)&1u,j>>2u));
}
fn axisOf(j:u32)->vec3i {
    return vec3i(vec3u(j)==vec3u(0u,1u,2u));
}

fn iso(i: u32)->f32 {
    return f32(atomicLoad(&field[i+2u*VOXELS])&DENSITY_MASK)-ISOVALUE;
}

// Besides the visible mesh, strand attachments in the projected pool
// need local tangents. Writers and readers must agree on these cells.
fn hasVertex(i: u32)->bool {
    let cell = atomicLoad(&field[i+2u*VOXELS]);
    let mask = cell>>24u;
    return mask!=0u && mask!=255u &&
        ((cell&NEEDS_VERTEX)!=0u || atomicLoad(&field[i+3u*VOXELS])!=0u);
}
// Estimate the continuous inward chord. Stop at air or a kernel, even
// when there is more cheese on the far side of the gap.
fn opticalDepth(p: vec3f, n: vec3f)->f32 {
    var sum = 0.;
    var filled = 1.;
    for (var k = 0u;k<5u;k++) {
        let x = gridAt(p-n*dx*(0.55+f32(k)));
        let base = vec3i(floor(x));
        var amount = 0.;
        for (var j = 0u;j<8u;j++) {
            let off = vec3i(i32(j&1u), i32((j>>1u)&1u), i32(j>>2u));
            let i = linear(base+off);
            let corn = f32(atomicLoad(&field[i+VOXELS]));
            let w = 1.-abs(fract(x)-vec3f(off));
            amount+=w.x*w.y*w.z*min(1., densityAt(i)/330.)*(1.-smoothstep(220., 460., corn));
        }
        filled*=smoothstep(0.16, 0.84, amount);
        sum+=filled;
    }
    return 0.00075+sum*dx;
}

@compute @workgroup_size(64)
fn cells(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if !hasVertex(i) {
        return;
    }
    let c = coord(i);
    let interior = all(vec3u(c-vec3i(1))<vec3u(WIDTH-3u));
    var a: array<f32, 8>;
    for (var j = 0u;j<8u;j++) {
        a[j] = iso(linear(c+cornerOf(j)));
    }
    var q = vec3f(0.);
    var count = 0.;
    for (var j = 0u;j<7u;j++) {
        let p = vec3f(f32(j&1u), f32((j>>1u)&1u), f32(j>>2u));
        for (var k = 0u;k<3u;k++) {
            let b = j|(1u<<k);
            if (a[j]>0.)!=(a[b]>0.) {
                var v = p;
                v[k] = a[j]/(a[j]-a[b]);
                q+=v;
                count+=1.;
            }
        }
    }
    // Sample the gradient at the crossing centroid. Using the cell center
    // makes the light jump as the surface passes from one cell to the next.
    // Optional smoothing gives each of the eight corners some extra weight.
    let uvw = q/count;
    let smoothing = select(0., 0.25, enabled(FX_SmoothNormals));
    var gradient = vec3f(0.);
    for (var j = 0u;j<8u;j++) {
        let b = i+(j&1u)+(j&2u)*(WIDTH/2u)+(j&4u)*(PLANE/4u);
        let corner = vec3f(vec3u(j&1u, (j>>1u)&1u, j>>2u));
        let w = 1.-abs(uvw-corner);
        var slope:vec3f;
        if interior {
            slope = vec3f(iso(b-1u)-iso(b+1u), iso(b-WIDTH)-iso(b+WIDTH), iso(b-PLANE)-iso(b+PLANE));
        } else {
            let at = c+cornerOf(j);
            for (var k=0u;k<3u;k++) {
                slope[k] = iso(linear(at-axisOf(k)))-iso(linear(at+axisOf(k)));
            }
        }
        gradient+=mix(w.x*w.y*w.z, 0.125, smoothing)*slope;
    }
    // At a density saddle the wider differences can cancel. Fall back to
    // the slopes across the cell itself before normalizing.
    if dot(gradient,gradient)<1e-6 {
        gradient = vec3f(a[0]-a[1]+a[2]-a[3]+a[4]-a[5]+a[6]-a[7],
                         a[0]+a[1]-a[2]-a[3]+a[4]+a[5]-a[6]-a[7],
                         a[0]+a[1]+a[2]+a[3]-a[4]-a[5]-a[6]-a[7]);
    }
    let surface = vec3f(c)+uvw;
    // Transform the gradient by the inverse transpose in the transition
    // band. The bed and the upper lattice are pure translations.
    let pos = worldAt(surface);
    let shift = gridShift();
    if pos.z>bed && pos.z<bed+gap+shift.z {
        gradient.z-=dot(gradient,shift)/(gap+shift.z);
    }
    let normal = safe(gradient);
    var vertex = edible(pos, normal);
    vertex.n.w = opticalDepth(pos, normal);
    mesh.cells[i] = vertex;
}
// Relax along like-facing neighbors only. Keep the two sides of a thin
// sheet separate. Inactive cells have zero occlusion in the net buffer.
fn relaxed(c: vec3i)->Point {
    let i = linear(c);
    let center = mesh.cells[i];
    if !enabled(FX_Relaxation) { return center; }
    var x = vec3f(0.);
    var n = vec3f(0.);
    var values = vec2f(0.);
    var total = 0.;
    for (var j = 0u;j<6u;j++) {
        let axis = axisOf(j/2u);
        let neighbor = linear(select(c-axis,c+axis,(j&1u)==1u));
        if !hasVertex(neighbor) {
            continue;
        }
        let other = mesh.cells[neighbor];
        // When an adjacent patch shrinks to a corner, taper its pull
        // before it drops out of the surface net on the next tick.
        let local = gridAt(other.p.xyz);
        let corner = local-round(local);
        let support = smoothstep(0., 0.34, length(corner));
        let w = support*smoothstep(-0.05, 0.78, dot(center.n.xyz, other.n.xyz));
        total+=w;
        n+=w*other.n.xyz;
        x+=w*other.p.xyz;
        values+=w*vec2f(other.p.w, other.n.w);
    }
    let pos = (6.*center.p.xyz+x)/(6.+total);
    let v = (3.*vec2f(center.p.w, center.n.w)+values)/(3.+total);
    return Point(vec4f(pos, v.x), vec4f(safe(3.5*center.n.xyz+n), v.y));
}

// Interpolate at the relaxed vertices so adjacent faces agree. Sample
// just inside the surface where the density-weighted color is supported.
struct SurfaceSample { color:vec4f, motion:vec2u }
fn sampleSurface(p:Point, withFlow:bool)->SurfaceSample {
    let x = gridAt(p.p.xyz-0.45*dx*p.n.xyz);
    let base = vec3i(floor(x));
    var sum = vec2f(0.);
    var m:Moments;
    for (var j = 0u;j<8u;j++) {
        let off = vec3i(i32(j&1u), i32((j>>1u)&1u), i32(j>>2u));
        let w = 1.-abs(fract(x)-vec3f(off));
        let index = linear(base+off);
        let raw = atomicLoad(&field[index]);
        let weight = w.x*w.y*w.z;
        sum+=weight*vec2f(f32(raw>>16u), f32(raw&65535u));
        if withFlow {
            let f = flowAt(index);
            m.mass+=weight*f.mass;
            m.sum+=weight*f.sum;
            m.squared+=weight*f.squared;
        }
    }
    let value = sum.x/max(1., sum.y);
    if u.display.x!=0u {
        return SurfaceSample(tint(80.*value),vec2u(0u));
    }
    let roast = value*smoothstep(-0.26, 0.65, p.n.z);
    var motion = vec2u(0u);
    if withFlow { motion = fluidMotion(m,sum.y); }
    return SurfaceSample(vec4f(cheese.rgb, cheese.a+0.08*roast),motion);
}

@compute @workgroup_size(64)
fn faces(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if (atomicLoad(&field[i+2u*VOXELS])&MESH_FACE)==0u {
        return;
    }
    let at = coord(i);
    if !enabled(FX_Fluid) && !looseDrop(vec3f(at)) { return; }
    for (var j = 0u;j<3u;j++) {
        let axis = axisOf(j);
        let b = axisOf(select(0u,1u,j==0u));
        let c = axisOf(select(2u,1u,j==2u));
        for (var k = 0u;k<2u;k++) {
            if iso(linear(select(at-axis, at+axis, k==1u)))<=0. {
                let p = select(at-axis, at, k==1u);
                let q0 = relaxed(p);
                let q1 = relaxed(p-b);
                let q2 = relaxed(p-b-c);
                let q3 = relaxed(p-c);
                let a0 = sampleSurface(q0,true);
                let a1 = sampleSurface(q1,true);
                let a2 = sampleSurface(q2,true);
                let a3 = sampleSurface(q3,true);
                let span = coloredQuad(q0,q1,q2,q3,a0.color,a1.color,a2.color,a3.color,0.);
                quadMotion(span,a0.motion,a1.motion,a2.motion,a3.motion);
            }
        }
    }
}


// A strand touching a solid spreads locally into a meniscus. The spoon
// also samples the pool. Corn already has persistent bulk coverage.
fn contactFilm(x: vec3f, pool: bool)->f32 {
    let p = gridAt(x);
    let base = vec3i(floor(p));
    var cover = 0.;
    for (var j = 0u;j<8u;j++) {
        let off = vec3i(i32(j&1u), i32((j>>1u)&1u), i32(j>>2u));
        let w = 1.-abs(fract(p)-vec3f(off));
        let i = linear(base+off);
        let pulls = f32(atomicLoad(&field[i+3u*VOXELS]));
        let bulk = select(0., iso(i)+ISOVALUE, pool);
        cover+=w.x*w.y*w.z*min(2., (bulk+pulls)/ISOVALUE);
    }
    return smoothstep(0.12, 1.12, cover);
}

fn spoonWet(x: vec3f)->f32 {
    return contactFilm(x, true);
}

// The static indexed model uses local positions and normals. The fourth
// normal component is the maximum wet-film displacement on each face.
@group(0) @binding(10) var<storage, read_write> spoonModel: array<Point>;
@group(0) @binding(13) var<storage, read_write> spoonExpiry: array<f32>;

@compute @workgroup_size(64)
fn poseSpoon(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i>=arrayLength(&spoonModel) { return; }
    let local = spoonModel[i];
    let frame = basis(motor.pose.w, motor.angles.x);
    let outward = frame*local.n.xyz;
    let x = motor.pose.xyz+frame*local.p.xyz;
    let depth = local.n.w;
    var p = point(x, outward);
    if depth>0. {
        let center = x+0.00076*outward;
        // Store a drying time per material vertex. Repeated draws of a
        // paused tick are idempotent, and the smear moves with the steel.
        let now = motor.stats.x;
        let fresh = spoonWet(center);
        let life = 8.;
        let deposit = fresh*min(0.78,0.66*u.material.y);
        let expiry = max(spoonExpiry[i], now+life*deposit);
        spoonExpiry[i] = select(0.,expiry,u.material.y>0.);
        let film = depth*max(fresh,(expiry-now)/life);
        if film>0. && showCoating() && enabled(FX_SpoonFilm) {
            let u0 = kernelSide(outward, frame[0]);
            let v = cross(outward, u0);
            let du = spoonWet(center+0.00085*u0)-spoonWet(center-0.00085*u0);
            let dv = spoonWet(center+0.00085*v)-spoonWet(center-0.00085*v);
            let normal = safe(outward-(u0*du+v*dv)*(depth/0.0030));
            p = Point(vec4f(x+film*outward, 1.), vec4f(normal, film));
        }
    }
    emit(i, p, metal, 0.);
    // Tag zero leaves XY available for the wire corner ID, even as the spoon moves.
    vertices[i].xy = u32(local.p.w);
}

// Append the table after the deformable mesh and set the indirect instance count.
@compute @workgroup_size(1)
fn finishDraw() {
    atomicStore(&draw.args[1], 1u);
    if enabled(FX_Table) {
        let n = vec3f(0., 0., 1.);
        quad(point(vec3f(-1., -1., COUNTER_Z), n), point(vec3f(1., -1., COUNTER_Z), n), point(vec3f(1., 1., COUNTER_Z), n), point(vec3f(-1., 1., COUNTER_Z), n), vec4f(0.94, 0.955, 0.98, 0.9), 0.);
    }
}
@group(0) @binding(9) var<storage, read_write> coating: array<Film>;
var<workgroup> coated: array<Point, FILM_SITES>;
var<workgroup> pigment: array<vec4f, FILM_SITES>;

fn cornVertex(index: u32, s: u32, step: u32) {
    emit(index, coated[s], pigment[s], 0.);
    // Color the drawn topology after applying the kernel LOD.
    vertices[index].xy = 1u + ((sectorOf(s)/step)&1u) + 2u*((ringOf(s)/step)&1u);
}
// Each workgroup builds a closed skin. Only the mesh reference displaces
// the surface. Hybrid carries glaze coverage to the screen-space shader.
@compute @workgroup_size(64)
fn kernels(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let body = group.x;
    let j = u.counts.y+2u*body;
    let frame = kernelFrame(j);
    let center = (food[j].x.xyz+food[j+1u].x.xyz)*0.5;
    let ripe = fract(f32(body)*0.618);
    let base = vec3f(1., 0.366+0.268*ripe, 0.005+0.018*ripe);
    for (var i = lane;i<FILM_SITES;i+=64u) {
        let skin = kernelSkin(body, i);
        let normal = frame*skin.normal;
        let hybrid = showCoating() && (u.display.w&2u)==0u;
        let wet = filmCoverage(skin.normal, coating[body].lobes);
        let surface = center+frame*skin.offset;
        var film = 0.;
        if hybrid {
            // Thin retained glaze travels with the corn. Fresh contacts
            // and the rounded boundary are resolved at the pixel scale.
            film = select(0., wet*(0.54+0.19*skin.crease+0.055*skin.root), enabled(FX_RetainedFilm));
        } else if showCoating() {
            let retainedFilm = select(wet, coating[body].mesh[i], coating[body].meshValid>0.);
            let deposit = select(0., retainedFilm, enabled(FX_RetainedFilm));
            let draw = select(0., contactFilm(surface+0.00075*normal, false), enabled(FX_ContactFilm));
            film = 1.-(1.-deposit)*(1.-0.31*deposit)*(1.-0.89*draw);
        }
        let bodyFilm = smoothstep(0.24, 0.96, film);
        let depth = 0.000024*film+(0.00071+0.00027*skin.crease)*bodyFilm;
        let p = surface+normal*select(depth, 0., hybrid);
        let shade = 1.-(0.17*skin.crease+0.10*skin.root)*(1.-film);
        let germ = 1.-smoothstep(0., 0.0007, abs(skin.offset.y+0.16*skin.offset.x));
        let tint = mix(base, vec3f(1., 0.81, 0.42), 0.62*skin.root+0.10*skin.crease*germ);
        pigment[i] = vec4f(select(vec3f(1.,0.50,0.015), tint*shade, enabled(FX_KernelPigment)), select(0.35, 0.38, hybrid));
        // Encode the unshaped optical path with a negative sign for a
        // backed film. Apply the nonlinear absorption after interpolation.
        coated[i] = Point(vec4f(p, occlusion(p, normal)), vec4f(normal, -film*(0.00073+skin.crease*0.00018)));
    }
    workgroupBarrier();
    for (var i = lane+1u;i<FILM_SITES-1u;i+=64u) {
        let r = ringOf(i);
        let a = sectorOf(i);
        let across = coated[site(r, a+1u)].p.xyz-coated[site(r, a+SECTORS-1u)].p.xyz;
        let along = coated[site(r+1u, a)].p.xyz-coated[site(r-1u, a)].p.xyz;
        let n = safe(cross(along, across));
        let sample0 = coated[i].n;
        coated[i].n = vec4f(safe(mix(sample0.xyz, n, 0.34+0.6*smoothstep(0., 0.00035, -sample0.w))), sample0.w);
    }
    workgroupBarrier();
    let step = select(1u,2u,(MOBILE || u.timing.w==1000.) && enabled(FX_CoarseKernels));
    // Shared, indexed sites. Keep the full grid above for coating and
    // smooth normals even when only every second ring and sector is drawn.
    let sectors = SECTORS/step;
    let count = (RINGS/step-1u)*sectors+2u;
    for (var i = lane;i<count;i+=64u) {
        var source = 0u;
        if i==count-1u {
            source = FILM_SITES-1u;
        } else if i>0u {
            source = site((1u+(i-1u)/sectors)*step, ((i-1u)%sectors)*step);
        }
        cornVertex(body*count+i, source, step);
    }
}
