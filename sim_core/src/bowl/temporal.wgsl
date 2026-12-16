// Depth is the current camera's orthographic depth, including the foremost
// covered MSAA sample so that a thin strand keeps its own history.
struct Resolve { camera: mat4x4f, previousCamera: mat4x4f, weight: f32, ticks: f32, strands: f32, fluid: f32 }
@group(0) @binding(0) var<uniform> u: Resolve;
@group(0) @binding(1) var current: texture_2d<f32>;
@group(0) @binding(3) var previous: texture_2d<f32>;

@group(0) @binding(5) var owners: texture_2d<u32>;

@vertex fn fullscreen(@builtin(vertex_index) i: u32)->@builtin(position) vec4f {
    return vec4f(f32(i&1u)*4.-1.,f32(i>>1u)*4.-1.,0.,1.);
}

// The low byte of fluid tags is confidence, not a surface ID. Keep
// all fluid samples separate from the spoon, kernels and strand lobes.
const FLUID = 0xff00u;
fn accumulate(pixel: vec2i, z: f32, now: vec3f, back: vec4u, coverage: u32)->vec3f {
    let size = vec2f(textureDimensions(current));
    let uv = (vec2f(pixel)+0.5)/size;
    var p = u.camera*vec4f((uv-0.5)*vec2f(2.,-2.),z,1.);
    let cameraMotion = length((p.xy*vec2f(0.5,-0.5)+0.5)*size-0.5-vec2f(pixel));
    let owner = min(back.w,FLUID);
    let moving = owner!=0u;
    let fluid = owner==FLUID;
    let confidence = select(1.,f32(back.w&255u)/255.,fluid);
    var motionWeight = select(0.,1.,moving);
    if moving {
        // The displacement belongs to a particular reconstruction interval.
        // Accept only the matching image, including multi-tick desktop frames.
        let span = 1u+(back.x>>15u)+2u*(back.y>>15u)+4u*(back.z>>15u);
        if confidence==0. || back.x==0u || f32(span)!=u.ticks { return now; }
        let delta = (vec3f(back.xyz&vec3u(32767u))-16384.)*0.000002;
        // Orthographic cameras are affine. Add the vector transformed by
        // the previous camera, including its effect on expected depth.
        // Fluid stores mean displacement per tick, strands the whole span.
        let shift = u.previousCamera*vec4f(delta*select(1.,u.ticks,fluid),0.);
        // Tiny residual motion in the settled bed can oscillate around
        // a pixel center. Ease in subpixel resampling as the fluid moves.
        if fluid {
            motionWeight = smoothstep(0.04,0.35,length(shift.xy*size*0.5));
        }
        p+=vec4f(shift.xy*motionWeight,shift.z,0.);
    }
    let pos = (p.xy*vec2f(0.5,-0.5)+0.5)*size-0.5;
    // A stationary patch can retain a little more of its own history.
    // Preserve the zero history weight after a reset or a camera cut.
    let still = select(0.,1.-motionWeight,fluid)*(1.-smoothstep(0.,1.,cameraMotion));
    let reuse = confidence*u.weight*(1.+0.06*still)*(1.-smoothstep(2.,18.,cameraMotion));
    if reuse<=0. || any(pos<vec2f(0.)) || any(pos>=size-1.) { return now; }

    // Test each tap before interpolation so that a foreground spoon can't
    // contribute to the newly exposed pool behind it. Depth is stored
    // relative to the middle of the frustum to retain half-float precision.
    // A remeshed surface moves relative to the parcels by a fraction of
    // a cell. Allow up to 1.3 mm of depth drift on coherent fluid patches.
    let depthScale = select(1.,1.+0.8*confidence,fluid);
    var sum = vec3f(0.);
    var support = 0.;
    for (var i=0;i<4;i++) {
        let offset = vec2i(i&1,i>>1);
        let samplePixel = vec2i(floor(pos))+offset;
        let id = textureLoad(owners,samplePixel,0).r;
        if (id&65535u)!=owner { continue; }
        // A mixed pixel carries some of the old background. Prefer taps
        // with similar foreground coverage and limit reuse on a silhouette.
        let prior = f32(id>>16u);
        let overlap = 1.-motionWeight*abs(f32(coverage)-prior)/f32(SAMPLES);
        let old = textureLoad(previous,samplePixel,0);
        let d = abs(old.w-(p.z-0.5))/depthScale;
        let w = 1.-abs(fract(pos)-vec2f(offset));
        let weight = overlap*w.x*w.y*(1.-smoothstep(0.00012,0.00060,d));
        sum+=old.rgb*weight;
        support+=weight;
    }
    if support<0.01 { return now; }
    let old = sum/support;
    let dark = min(sqrt(old),sqrt(now));
    let delta = abs(sqrt(old)-sqrt(now))/(0.65+0.75*dark);
    let change = max(delta.r,max(delta.g,delta.b));
    // Limit trails from motion within a depth layer. Reject large color
    // changes outright and confine old detail to the current neighborhood.
    let foreground = mix(1., f32(coverage)/f32(SAMPLES), motionWeight);
    let weight = reuse*support*foreground*(1.-smoothstep(0.042,0.185,change));
    let hi = vec2i(size)-1;
    let a = textureLoad(current,max(pixel-vec2i(1,0),vec2i(0)),0).rgb;
    let b = textureLoad(current,min(pixel+vec2i(1,0),hi),0).rgb;
    let c = textureLoad(current,max(pixel-vec2i(0,1),vec2i(0)),0).rgb;
    let d = textureLoad(current,min(pixel+vec2i(0,1),hi),0).rgb;
    let margin = 0.038*sqrt(now);
    let low = min(now,min(min(a,b),min(c,d)))-margin;
    let high = max(now,max(max(a,b),max(c,d)))+margin;
    return mix(now,clamp(old,low,high),weight);
}

struct Result { @location(0) color: vec4f, @location(1) history: vec4f, @location(2) owner: u32 }
@fragment fn resolve(@builtin(position) coord: vec4f)->Result {
    let pixel = vec2i(coord.xy);
    var z = 1.;
    var nearest = 0;
    for (var i=0;i<SAMPLES;i++) {
        let d = textureLoad(depth,pixel,i);
        if d<z { nearest = i; z = d; }
    }
    var back = vec4u(0u);
    let motion = textureLoad(vectors,pixel,nearest);
    if select(u.strands,u.fluid,motion.w>=FLUID)>0. { back = motion; }
    let owner = min(back.w,FLUID);
    let now = textureLoad(current,pixel,0).rgb;
    var coverage = 0u;
    if owner!=0u {
        for (var i=0;i<SAMPLES;i++) {
            coverage+=u32(min(textureLoad(vectors,pixel,i).w,FLUID)==owner);
        }
    }
    let rgb = accumulate(pixel,z,now,back,coverage);
    return Result(vec4f(rgb,1.),vec4f(rgb,z-0.5),owner|(coverage<<16u));
}
