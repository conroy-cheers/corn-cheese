// A short, intact bulk link between two pulled parcels can carry a thin
// film at their common attachment. Proximity alone never creates a face.
// Sample along the outgoing direction, past any knots folded into the spoon.
fn sampleRoot(owner: u32, count: u32, reverse: bool, sample: u32, link: Link, offset: u32) {
    let start = select(offset, count-offset, reverse);
    let p = sections[start].center;
    let delta = sections[select(count, 0u, reverse)].center-p;
    let span = length(delta);
    if span<0.012 {
        return;
    }
    let axis = delta/span;
    let toLocal = transpose(basis(motor.pose.w, motor.angles.x));
    let x = toLocal*(p-motor.pose.xyz);
    let d = toLocal*axis;
    let q = x.xy/size;
    let below = max(0., x.z-0.010*dot(q, q));
    let rim = 1.-smoothstep(0.88, 1.16, length(q));
    let steel = rim*(1.-smoothstep(0.012, 0.018, below))*smoothstep(0.35, 0.85, -d.z);
    let depth = select(steel*min(0.31*span, below/max(0.35, -d.z)), 0., offset!=0u);
    let reach = min(0.022, 0.49*span-depth);
    if sample==0u {
        let strength = smoothstep(0.012, 0.023, span)*smoothstep(0., 0.09, link.activeTime)*
                           (1.-smoothstep(0.46, 0.93, link.damage));
        mesh.roots[owner].axis = vec4f(axis, strength);
    }
    let level = depth+reach*f32(sample)/f32(ROOT_STEPS);
    var i = start;
    for (var s = offset+1u;s<=count;s++) {
        let j = select(s, count-s, reverse);
        let a = lobe(sections[i], false);
        let b = lobe(sections[j], false);
        let hi = dot(b.center-p, axis);
        if hi>=level || s==count {
            let lo = dot(a.center-p, axis);
            let t = clamp((level-lo)/max(hi-lo, 1e-8), 0., 1.);
            mesh.roots[owner].path[sample] = mix(vec4f(a.center, a.radius), vec4f(b.center, b.radius), t);
            return;
        }
        i = j;
    }
}

fn rootAt(i: u32, t: f32)->vec4f {
    let s = clamp(t, 0., 1.)*f32(ROOT_STEPS);
    let j = min(u32(s), ROOT_STEPS-1u);
    return mix(mesh.roots[i].path[j], mesh.roots[i].path[j+1u], s-f32(j));
}

fn sharedRoot(i: u32, j: u32, age: f32)->f32 {
    let a = mesh.roots[i].axis;
    let b = mesh.roots[j].axis;
    if a.w*b.w<=0. {
        return 0.;
    }
    let h = u.settings.y;
    if crossesSkillet(food[i].x.xyz,food[j].x.xyz,0.) { return 0.; }
    let length0 = distance(food[i].x.xyz, food[j].x.xyz);
    let attachment = 1.-smoothstep(1.55*h, 2.75*h, length0);
    let alignment = smoothstep(0.51, 0.94, dot(a.xyz, b.xyz));
    let near = mesh.roots[i].path[0].xyz-mesh.roots[j].path[0].xyz;
    // Project onto the transverse direction at the root. Both centerlines
    // must stay in the same order all the way out to the edge of the film.
    let axis = safe(a.xyz+b.xyz);
    let across = safe(near-axis*dot(axis, near));
    var narrow = dot(near, across);
    var widest = length(near);
    for (var k = 1u;k<=ROOT_STEPS;k++) {
        if crossesSkillet(mesh.roots[i].path[k].xyz,mesh.roots[j].path[k].xyz,0.) { return 0.; }
        let delta = mesh.roots[i].path[k].xyz-mesh.roots[j].path[k].xyz;
        narrow = min(narrow, dot(across, delta));
        widest = max(widest, length(delta));
    }
    let separation = smoothstep(0.00025, 0.00135, narrow);
    let opening = 1.-smoothstep(2.4*h, 3.9*h, widest);
    return attachment*alignment*separation*opening*min(a.w, b.w)*smoothstep(0., 0.10, age);
}

struct WebPoint { top: PullVertex, bottom: PullVertex }

fn webPoint(a: u32, b: u32, strength: f32, u0: f32, v: f32)->WebPoint {
    // Free edge retreats fastest at the center of the film. Cosine spacing
    // along the arch resolves the steep shoulders where it meets the pulls.
    let t = 0.5-0.5*cos(PI*u0);
    let reach = distance(rootAt(a, 0.).xyz, rootAt(a, 1.).xyz);
    let arch = 1.-mix(0.20, 0.54, smoothstep(0.009, 0.022, reach))*sin(PI*u0);
    let height = v*arch*strength;
    let left = rootAt(a, height);
    let right = rootAt(b, height);
    let axis = safe(mix(mesh.roots[a].axis.xyz, mesh.roots[b].axis.xyz, t));
    let side = right.xyz-left.xyz;
    let normal = safe(cross(side, axis));
    let lateral = cross(axis, normal);
    // Surface tension hollows both faces toward the thin free edge.
    let center = mix(left.xyz, right.xyz, t);
    let shoulder = pow(abs(2.*t-1.), 4.);
    let radius = mix(left.w, right.w, t);
    let lip = smoothstep(0.70, 1., v);
    let depth = (mix(0.00011, 0.00051, (1.-v)*(1.-v))+0.00009*lip)*strength;
    let half = mix(depth, 0.65*radius, shoulder);
    let slope = (1.-2.*t)*(0.34+1.12*shoulder)*lateral;
    let outward = safe(axis+1.8*(1.-2.*t)*lateral);
    let rounded = lip*1.24*outward+0.13*(1.-v)*axis;
    let front = safe(normal+slope+rounded);
    let back = safe(-normal+slope+rounded);
    let p = center+half*normal;
    let q = center-half*normal;
    let color = strandTint(mix(food[a].v.w, food[b].v.w, t), axis);
    return WebPoint(joinSurface(Point(vec4f(p, occlusion(p, front)), vec4f(front, 2.*half)), color),
                    joinSurface(Point(vec4f(q, occlusion(q, back)), vec4f(back, 2.*half)), color));
}
fn webQuad(i:u32, j:u32, a:PullVertex, b:PullVertex, c:PullVertex, d:PullVertex) {
    let span = pullQuad(a,b,c,d);
    if REFIT && span.x<arrayLength(&vertices) {
        // Move the membrane with the two parcel roots it joins.
        let anchors = (i+1u)|((j+1u)<<16u);
        for (var v=0u; v<6u; v++) {
            draw.records[record(span.x+v)].w = anchors;
        }
    }
}

// Share the 17 by 9 grid across two rows of quads per lane. It fits
// within the 16 KiB workgroup storage limit.
var<workgroup> webGrid: array<WebPoint, 153>;
var<workgroup> webStrength: f32;

@compute @workgroup_size(64)
fn selectWebs(@builtin(global_invocation_id) id: vec3u) {
    let k = id.x;
    if k<u.counts.y*3u && links[k].j!=0u && links[k].activeTime==0. &&
            mesh.roots[k/3u].axis.w>0. && mesh.roots[links[k].j-1u].axis.w>0. {
        enqueue(WEB_COUNT, k);
    }
}

@compute @workgroup_size(64)
fn webs(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32,
        @builtin(num_workgroups) groups: vec3u) {
    let count = linkCount(WEB_COUNT, lane);
    for (var i = group.x; i<count; i+=groups.x) {
        web(queuedLink(i), lane);
        workgroupBarrier();
    }
}

fn web(k: u32, lane: u32) {
    let i = k/3u;
    let edge = links[k];
    if lane==0u {
        webStrength = sharedRoot(i, edge.j-1u, edge.age);
    }
    let strength = workgroupUniformLoad(&webStrength);
    if strength<0.06 {
        return;
    }
    let j = edge.j-1u;
    let x = lane%16u;
    for (var index = lane;index<153u;index+=64u) {
        webGrid[index] = webPoint(i, j, strength, f32(index%17u)/16., f32(index/17u)/8.);
    }
    workgroupBarrier();
    for (var y = lane/16u;y<8u;y+=4u) {
        let index = 17u*y+x;
        let a = webGrid[index];
        let b = webGrid[index+1u];
        let c = webGrid[index+18u];
        let d = webGrid[index+17u];
        webQuad(i,j,a.top, d.top, c.top, b.top);
        webQuad(i,j,a.bottom, d.bottom, c.bottom, b.bottom);
        if y==7u {
            webQuad(i,j,d.top, d.bottom, c.bottom, c.top);
        }
    }
}
