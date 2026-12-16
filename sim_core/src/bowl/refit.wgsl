// The surface net can keep its connectivity across short steps.
// Attach vertices to material at remesh time. Use displacements from those
// reference positions on each tick to avoid integrating render errors.
fn bindLiquid(p: vec3f)->u32 {
    let g = gridAt(p);
    let base = vec3i(floor(g));
    let uvw = fract(g);
    var best = vec2u(0u);
    for (var j=0u; j<8u; j++) {
        let off = vec3i(vec3u(j&1u, (j>>1u)&1u, j>>2u));
        let w = 1.-abs(uvw-vec3f(off));
        let hit = atomicLoad(&field[9u*VOXELS+linear(base+off)]);
        let score = min(65535u,u32(128.*w.x*w.y*w.z*f32(hit>>16u)));
        let candidate = (score<<16u)|(hit&65535u);
        if candidate>best.x {
            if (candidate&65535u)!=(best.x&65535u) { best.y = best.x; }
            best.x = candidate;
        } else if candidate>best.y && (candidate&65535u)!=(best.x&65535u) {
            best.y = candidate;
        }
    }
    // Average the two strongest parcels when both make a significant
    // contribution. IDs fit in 15 bits even at the minimum 2 mm spacing.
    let pair = (best.y>>16u)*4u>=(best.x>>16u);
    return (best.x&65535u)|select(0u,best.y<<16u,pair);
}

fn position(i:u32)->vec3f {
    return vec3f(vertices[i].shading[0],vertices[i].shading[1],vertices[i].shading[2]);
}

@compute @workgroup_size(64)
fn saveMesh(@builtin(global_invocation_id) id:vec3u) {
    let count = atomicLoad(&draw.args[0]);
    let loose = atomicLoad(&draw.args[8]);
    if id.x==0u {
        atomicStore(&draw.args[5],count);
        atomicStore(&draw.args[6],u32(frameIndex()));
    }
    for (var i=id.x; i<count; i+=65536u) {
        let x = position(i);
        let tag = vertices[i].zTag>>16u;
        // Diagnostic points, webs and strands already have exact bindings.
        var key = draw.records[record(i)].w;
        if tag>=0xff00u && i>=loose {
            let n = vec3f(vertices[i].shading[3],vertices[i].shading[4],vertices[i].shading[5]);
            key = bindLiquid(x-0.45*dx*n);
        }
        draw.records[record(i)] = vec4u(bitcast<vec3u>(x),key);
    }
}

@compute @workgroup_size(64)
fn moveKnots(@builtin(global_invocation_id) id:vec3u) {
    let k = id.x;
    if k==0u {
        // Discard the previous rigid geometry, keeping the liquid and pulls.
        atomicStore(&draw.args[0],atomicLoad(&draw.args[5]));
        let tick = u32(frameIndex());
        let last = atomicExchange(&draw.args[6],tick);
        atomicStore(&draw.args[7],tick-last);
    }
    if k<u.counts.y {
        let x = food[k].x.xyz;
        let delta = x-bitcast<vec3f>(draw.records[u.counts.y+k].xyz);
        draw.records[k] = vec4u(bitcast<vec3u>(delta),0u);
        // A full reconstruction still needs the last distinct frame for
        // reprojection, even though its mesh reference is several ticks old.
        mesh.roots[k].parcel = follow(mesh.roots[k].parcel,x);
    }
    if k>=3u*u.counts.y { return; }
    let link = links[k];
    if link.j==0u || link.activeTime==0. { return; }
    let start = knotBase(k/3u);
    if draw.records[start].w!=k+1u { return; }
    let a = food[k/3u].x.xyz;
    let b = food[link.j-1u].x.xyz;
    let guide = drape(a,b,link.activeTime>0.);
    if blockedPull(k,a,b,guide,link.activeTime<0.) {
        draw.records[start+1u].w = 0u;
        return;
    }
    for (var j=0u; j<7u; j++) {
        let delta = pullNode(k,j,a,b,guide)-bitcast<vec3f>(draw.records[start+j].xyz);
        draw.records[start+7u+j] = vec4u(bitcast<vec3u>(delta),k);
    }
}

fn parcelDelta(key:u32)->vec3f {
    if key==0u { return vec3f(0.); }
    return bitcast<vec3f>(draw.records[key-1u].xyz);
}

@compute @workgroup_size(64)
fn refit(@builtin(global_invocation_id) id:vec3u) {
    let count = atomicLoad(&draw.args[5]);
    let ticks = atomicLoad(&draw.args[7]);
    if ticks==0u { return; }
    for (var i=id.x; i<count; i+=65536u) {
        let binding = draw.records[record(i)];
        let key = binding.w;
        let pull = (key>>31u)!=0u;
        let a = key&65535u;
        var x = bitcast<vec3f>(binding.xyz);
        if pull {
            let t = f32((key>>16u)&32767u)*(6./32767.);
            let j = min(5u,u32(t));
            let start = knotBase(a/3u);
            let base = start+7u+j;
            let d0 = bitcast<vec3f>(draw.records[base].xyz);
            let d1 = bitcast<vec3f>(draw.records[base+1u].xyz);
            x+=mix(d0,d1,t-f32(j));
            // Collapse returned or reassigned threads between remeshes.
            if links[a].activeTime==0. || draw.records[start+1u].w!=links[a].j {
                x = food[a/3u].x.xyz;
            }
        } else {
            var delta = parcelDelta(a);
            let b = key>>16u;
            if b!=0u { delta = 0.5*(delta+parcelDelta(b)); }
            x+=delta;
        }
        let back = position(i)-x;
        let tag = vertices[i].zTag>>16u;
        let scale = select(f32(ticks),1.,pull);
        writeMotion(i,packMotion(back/scale,tag,select(0u,ticks,length(back)<0.032*scale)));
        vertices[i].shading[0] = x.x;
        vertices[i].shading[1] = x.y;
        vertices[i].shading[2] = x.z;
    }
}
