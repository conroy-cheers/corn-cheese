// Track accepted positions at reconstruction time. A solver substep is too
// short and a paused rebuild must keep using the same pair of positions.
struct Flow { delta: vec3f, ticks: u32 }
struct Trail { previous: vec4f, current: vec4f }
fn follow(trail:Trail, x:vec3f)->Trail {
    let stamp = frameIndex()+1.;
    let prev = select(trail.current,trail.previous,trail.current.w==stamp);
    return Trail(prev,vec4f(x,stamp));
}

fn interval(trail:Trail)->u32 {
    let ticks = (trail.current.w-trail.previous.w);
    return select(0u,u32(ticks),trail.previous.w>0. && (ticks>=1. && ticks<=MAX_TICKS && ticks==floor(ticks)));
}

fn movement(trail:Trail, ticks:u32)->Flow {
    // Mean displacement per tick extends the range on multi-tick frames.
    let delta = (trail.previous.xyz-trail.current.xyz)/max(1.,f32(ticks));
    return Flow(delta,select(0u,ticks,length(delta)<0.032));
}

// The density at a pull's foot or over the rim can move differently
// from its nearest parcel. Match these samples only for a surviving
// attachment spanning the same two renders as the parcel history.
fn attachmentFlow(trail:Trail, age:f32)->Flow {
    let ticks = interval(trail);
    let matched = ticks==mesh.flowTicks && age>f32(ticks)*tickSeconds()+0.0001;
    return movement(trail,select(0u,ticks,matched));
}

// Accumulate the first and second moments of backward displacement in
// exactly the density footprint of each parcel, including the steel clip.
// The extra weight channel excludes unmatched samples.
// 500 units/mm and 64 units/mm² fit the 16-bit density budget in 32 bits.
fn deposit(p:vec3i, v:u32, color:f32, flow:Flow, parcel:u32) {
    if v==0u { return; }
    let i = allocate(p);
    if i==EMPTY { return; }
    atomicAdd(&field[i],v+65536u*u32(f32(v)*color));
    // The projected pool gets flow from its frontmost parcel. Keep a
    // halo for the mesh's inward interpolation and material bindings.
    if u.disabled.z!=0u && meshEdge(worldAt(vec3f(p)))< -3.*dx { return; }
    if REFIT {
        // Include the flared thread feet and spoon lip. Break ties by ID.
        atomicMax(&field[i+9u*VOXELS],(v<<16u)|(parcel+1u));
    }
    if flow.ticks==0u { return; }
    let j = 4u*VOXELS+5u*i;
    let mm = flow.delta*1000.;
    let sum = bitcast<vec3u>(vec3i(round(mm*(500.*f32(v)))));
    atomicAdd(&field[j],v);
    atomicAdd(&field[j+1u],sum.x);
    atomicAdd(&field[j+2u],sum.y);
    atomicAdd(&field[j+3u],sum.z);
    atomicAdd(&field[j+4u],u32(round(dot(mm,mm)*(64.*f32(v)))));
}

struct Moments { mass:f32, sum:vec3f, squared:f32 }
fn flowAt(i:u32)->Moments {
    let j = 4u*VOXELS+5u*i;
    let sum = vec3u(atomicLoad(&field[j+1u]),atomicLoad(&field[j+2u]),atomicLoad(&field[j+3u]));
    return Moments(f32(atomicLoad(&field[j])),vec3f(bitcast<vec3i>(sum))/500.,
                   f32(atomicLoad(&field[j+4u]))/64.);
}

// Tags 1..37500 identify strand lobes. Reserve the high byte 0xff for
// the fluid, interpolating a confidence in its low byte across each face.
fn fluidMotion(m:Moments, density:f32)->vec2u {
    let weight = max(1.,m.mass);
    let mm = m.sum/weight;
    let variance = max(0.,m.squared/weight-dot(mm,mm));
    let support = smoothstep(0.25,0.85,m.mass/max(1.,density));
    // At a split or impact, nearby parcels can have different origins.
    // Fade history before their average starts to smear the two streams.
    let trust = support*(1.-smoothstep(0.09,1.,variance));
    return packMotion(mm*0.001,0xff00u|u32(round(255.*trust)),mesh.flowTicks);
}
