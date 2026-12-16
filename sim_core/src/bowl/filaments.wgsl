// A strip is swept along each connected piece of a physical thread. One
// workgroup builds a centerline, then one lane emits each adjacent ring pair.
// Keep both sides of a tear separate in every operation, including shading.
const SIDES = 10u;

struct Section {
    center: vec3f, radius: f32,
    major: vec3f, minor: vec3f,
    tangent: vec3f, fork: f32,
}
// Queue only candidates with live geometry. Web selection runs after
// the strand pass, so the two lists can reuse the same three words per
// parcel. Each active link still has its own parallel ring or web build.
const PULL_COUNT = 9u;
const WEB_COUNT = 10u;

fn enqueue(counter: u32, k: u32) {
    let i = atomicAdd(&draw.args[counter], 1u);
    mesh.roots[i/3u].queue[i%3u] = k;
}

@compute @workgroup_size(64)
fn selectPulls(@builtin(global_invocation_id) id: vec3u) {
    let k = id.x;
    if k<u.counts.y*3u && links[k].j!=0u && links[k].activeTime!=0. {
        let a = food[k/3u].x.xyz;
        let b = food[links[k].j-1u].x.xyz;
        let broken = links[k].activeTime<0.;
        if blockedPull(k,a,b,drape(a,b,!broken),broken) { return; }
        enqueue(PULL_COUNT, k);
    }
}

var<workgroup> live: u32;
fn linkCount(counter: u32, lane: u32)->u32 {
    if lane==0u { live = atomicLoad(&draw.args[counter]); }
    return workgroupUniformLoad(&live);
}

fn queuedLink(i: u32)->u32 {
    return mesh.roots[i/3u].queue[i%3u];
}
var<workgroup> pullIndex: u32;

// Parametric coordinates on the physical six-segment strand. The packed
// key survives arbitrary quad allocation order and changes in tessellation.
fn bindPull(span:vec2u, first:u32, last:u32) {
    if !REFIT || span.x>=arrayLength(&vertices) { return; }
    let k = 0x80000000u|pullIndex;
    let a = k | (u32(round(spine[first].w*32767.))<<16u);
    let b = k | (u32(round(spine[last].w*32767.))<<16u);
    let i = record(span.x);
    draw.records[i+span.y].w=a;
    draw.records[i+1u].w=a;
    draw.records[i+2u-span.y].w=b;
    draw.records[i+3u+span.y].w=b;
    draw.records[i+4u].w=b;
    draw.records[i+5u-span.y].w=a;
}
// Positions in xyz and material coordinates in w.
var<workgroup> spine: array<vec4f, 64>;
var<workgroup> width: array<f32, 64>;
// x follows all attachments, y only the pool. Keep the flared base
// separate from the thinner band running over bare metal.
var<workgroup> support: array<vec2f, 64>;
var<workgroup> sections: array<Section, 64>;

fn rootSupport(x: vec3f)->vec2f {
    // Reconstruct where the thread emerges from a wet surface. The first
    // knot can be several millimetres inside the pool or behind the spoon.
    let p = gridAt(x);
    let base = vec3i(floor(p));
    var rho = 0.;
    for (var j = 0u;j<8u;j++) {
        let off = cornerOf(j);
        let w = 1.-abs(fract(p)-vec3f(off));
        rho+=w.x*w.y*w.z*(iso(linear(base+off))+ISOVALUE);
    }
    let local = transpose(basis(motor.pose.w, motor.angles.x))*(x-motor.pose.xyz);
    let q = local.xy/size;
    let r = length(q);
    let normal = vec3f(-0.02*q/size, 1.);
    let plane = (local.z-0.010*min(1., r*r))/length(normal);
    let rim = max(0., r-1.)*0.018;
    let gap = length(vec2f(plane, rim));
    let metalContact = 1.-smoothstep(0.00085, 0.0024, gap);
    let liquid = smoothstep(0.10, 1.60, rho/ISOVALUE);
    return vec2f(max(liquid, 0.93*metalContact), liquid);
}

fn axisAt(i: u32, first: u32, last: u32)->vec3f {
    let before = spine[i].xyz-spine[max(i, first+1u)-1u].xyz;
    let after = spine[min(i+1u, last)].xyz-spine[i].xyz;
    let tangent = safe(before)+safe(after);
    if dot(tangent, tangent)>0.0001 {
        return normalize(tangent);
    }
    if dot(after, after)>1e-16 {
        return normalize(after);
    }
    if dot(before, before)>1e-16 {
        return normalize(before);
    }
    return vec3f(0., 0., 1.);
}
// Fit the core to the volume assigned to this piece. Widening a ribbon
// reduces its depth. Root collars overlap the pool and the radius limit
// prevents spikes where many knots recoil to nearly the same position.
fn buildPiece(first: u32, last: u32, volume: f32, phase: f32, damage: f32, guide: Draping, load: f32) {
    var integral = 0.;
    for (var i = first+1u;i<=last;i++) {
        let ds = distance(spine[i].xyz, spine[i-1u].xyz);
        let a = width[i-1u];
        let b = width[i];
        integral+=ds*(a*a+a*b+b*b)/3.;
        support[i] = max(support[i], support[i-1u]*exp(vec2f(-ds)/vec2f(0.00285, 0.00260)));
    }
    for (var i = last;i>first;i--) {
        let ds = distance(spine[i].xyz, spine[i-1u].xyz);
        support[i-1u] = max(support[i-1u], support[i]*exp(vec2f(-ds)/vec2f(0.00285, 0.00260)));
    }
    let delta = spine[last].xyz-spine[first].xyz;
    let radiusScale = sqrt(volume/(PI*max(integral, 0.0002)));
    let stretch = smoothstep(0.009, 0.031, length(delta));
    let radiusLimit = u.settings.y*mix(0.37, 0.24, stretch);
    let angle = phase*2.*PI;
    let chord = safe(delta);
    // Align the wide axis once per draw. Choosing its sign independently
    // at each ring can invert an entire quad as the ribbon turns over the lip.
    let acrossLip = cross(guide.up, guide.outward);
    let side = kernelSide(chord, select(vec3f(cos(angle), sin(angle), 0.), acrossLip, guide.guided));
    // Open a slit along the broadest intact ribbons. Its position follows
    // the material, so a change of view or subdivision cannot move the slit.
    let center = 0.5+0.135*cos(2.*angle);
    let draw = smoothstep(0.020, 0.046, length(delta));
    let intact = 1.-smoothstep(0.36, 0.91, damage);
    let spread = smoothstep(0.05, 0.68, sin(3.*angle))*draw*intact;
    for (var i = first;i<=last;i++) {
        // Carry a material direction from the chord to the local axis by
        // shortest rotation. A folded end cannot spin the entire ribbon.
        let axis = axisAt(i, first, last);
        let turn = cross(chord, axis);
        let rotated = side+cross(turn, side)+cross(turn, cross(turn, side))/max(0.01, 1.+dot(chord, axis));
        let across = kernelSide(axis, rotated);
        let t = spine[i].w;
        let lip = select(0., 1.-smoothstep(0.003, 0.018, distance(spine[i].xyz, guide.rim)), guide.guided);
        let twist = (t-0.5)*(1.45+1.25*cos(angle))*(1.-lip);
        let major = across*cos(twist)+cross(axis, across)*sin(twist);
        let minor = cross(axis, major);
        let exposed = 1.-support[i].x;
        let flatten = 1.+stretch*(0.91+0.55*sin(3.*angle)+0.30*cos(t*6.+angle))*(1.-0.36*damage);
        let r = min(radiusLimit, radiusScale*width[i]);
        let continuity = 0.5+0.5*dot(safe(spine[i].xyz-spine[max(i, first+1u)-1u].xyz),
                                    safe(spine[min(last, i+1u)].xyz-spine[i].xyz));
        let flare = support[i].x*u.settings.y*(0.01+0.29*stretch)*(0.21+0.79*load)*mix(0.24, 1., continuity);
        // Spread the foot across the wet surface. The dense interior
        // hides its widest ring. The radius falls away on the air side.
        let spreadRoot = support[i].y*u.settings.y*(0.04+0.28*stretch)*mix(0.82, 1., load)*(1.-0.76*lip);
        let radius = r+flare+spreadRoot;
        let shape = mix(mix(1.06, flatten, exposed), 1.06+1.08*load, lip);
        let window = (t-center)/(0.24+0.065*sin(angle));
        let fork = spread*exposed*(1.-lip)*pow(max(0., 1.-window*window), 1.55);
        sections[i] = Section(spine[i].xyz, radius, major*(radius*shape), minor*(radius/shape), axis, select(0., fork, enabled(FX_Forks)));
    }
}

fn ringOffset(s: Section, circle: vec2f)->vec3f {
    return s.major*circle.x+s.minor*circle.y;
}

// Divide the cross-sectional area between a broad pull and a finer fiber.
// Offsets balance about the simulated centerline. The fine tip starts inside
// the broad one and emerges as they pull apart. Both share the same ends.
fn lobe(s: Section, fine: bool)->Section {
    let share = 0.34*smoothstep(0., 0.58, s.fork);
    let fraction = select(1.-share, share, fine);
    let shift = select(-share, 1.-share, fine)*s.fork;
    let center = s.center+shift*min(0.0032, 3.7*length(s.major))*safe(s.major);
    let scale = sqrt(max(0.0004, fraction));
    let roundness = select(1.-0.24*s.fork, 0.50, fine);
    return Section(center, s.radius*scale, s.major*(scale*roundness),
                   s.minor*(scale/roundness), s.tangent, 0.);
}

// Use the nearby liquid mesh as a moving boundary for the swept geometry.
// The cell centers can be on either side of a ring. Fit a tangent plane
// from the same surface samples as faces(), ignoring empty cells and the
// back of a thin sheet. This also works on an oblique wall or an overhang.
struct PullVertex { point: Point, color: vec4f }

fn joinSurface(p: Point, color: vec4f)->PullVertex {
    let x = p.p.xyz;
    let cell = vec3i(floor(gridAt(x)));
    if !enabled(FX_SurfaceJoin) || u.display.y!=0u {
        return PullVertex(p, color);
    }
    var pos = vec4f(0.);
    var normal = vec4f(0.);
    var total = 0.;
    for (var z = -1;z<=1;z++) {
        for (var y = -1;y<=1;y++) {
            for (var i = -1;i<=1;i++) {
                let index = linear(cell+vec3i(i, y, z));
                if !hasVertex(index) {
                    continue;
                }
                let v = mesh.cells[index];
                let d = (v.p.xyz-x)/dx;
                let w = max(0., 1.-dot(d, d)/2.56);
                let weight = w*w*smoothstep(-0.97, -0.44, dot(p.n.xyz, v.n.xyz))/(0.35+dot(d, d));
                total+=weight;
                pos+=weight*v.p;
                normal+=weight*v.n;
            }
        }
    }
    if total<0.008 || dot(normal.xyz, normal.xyz)<0.01*total*total {
        return PullVertex(p, color);
    }
    pos/=total;
    normal/=total;
    let n = normalize(normal.xyz);
    let height = dot(x-pos.xyz, n);
    let facing = smoothstep(-0.98, -0.64, dot(n, p.n.xyz));
    let merge = facing*(1.-smoothstep(0.00035, 0.0029, abs(height)))*smoothstep(0.008, 0.28, total);
    let joint = Point(vec4f(x, mix(p.p.w, pos.w, merge)),
                      vec4f(safe(mix(p.n.xyz, n, merge)), mix(p.n.w, normal.w, merge)));
    var tint0 = color;
    if u.display.x==0u {
        let skin = sampleSurface(Point(vec4f(x-height*n, 1.), vec4f(n, normal.w)),false).color;
        // The free end stores its across-fiber coordinate below 0.22.
        // Interpolate browning above 0.24 only as the grooves fade.
        tint0.a = mix(color.a, cheese.a, smoothstep(0., 0.45, merge))+(skin.a-cheese.a)*merge;
    }
    return PullVertex(joint, tint0);
}

fn pullQuad(a: PullVertex, b: PullVertex, c: PullVertex, d: PullVertex)->vec2u {
    return coloredQuad(a.point, b.point, c.point, d.point, a.color, b.color, c.color, d.color, 0.);
}

fn strandVertex(i: u32, first: u32, last: u32, circle: vec2f, fine: bool, color: vec4f)->PullVertex {
    let s = lobe(sections[i], fine);
    let before = lobe(sections[max(first+1u, i)-1u], fine);
    let after = lobe(sections[min(i+1u, last)], fine);
    let offset = ringOffset(s, circle);
    let longitudinal = after.center-before.center+ringOffset(after, circle)-ringOffset(before, circle);
    let tangent = ringOffset(s, vec2f(-circle.y, circle.x));
    var normal = safe(cross(tangent, longitudinal));
    if dot(normal, offset)<1e-8 {
        normal = safe(offset);
    }
    let x = s.center+offset;
    let ao = occlusion(x, normal);
    let p = Point(vec4f(x, ao), vec4f(normal, max(0.00004, 2.*s.radius)));
    let tint0 = fiberColor(color, circle.x);
    if support[i].x<0.025 {
        return PullVertex(p, tint0);
    }
    return joinSurface(p, tint0);
}
// In the strand material the color channels carry a world-space tangent.
// Keep the temperature view on the regular diagnostic color path.
fn strandTint(t: f32, axis: vec3f)->vec4f {
    if u.display.x!=0u {
        return tint(t);
    }
    return vec4f(axis, 0.21);
}

fn domePoint(s: Section, axis: vec3f, circle: vec2f, angle: f32, color: vec4f)->PullVertex {
    let offset = ringOffset(s, circle);
    let x = s.center+offset*cos(angle)+axis*s.radius*sin(angle);
    let n = safe(safe(offset)*cos(angle)+axis*sin(angle));
    return joinSurface(Point(vec4f(x, occlusion(x, n)), vec4f(n, 2.*s.radius)), fiberColor(color, circle.x));
}

fn dome(index: u32, sign0: f32, a: vec2f, b: vec2f, color: vec4f) {
    let s = sections[index];
    let axis = sign0*s.tangent;
    let old = oldSections[index];
    let normal = cross(old.major,old.minor);
    let tip = sign0*safe(normal)*sqrt(length(normal));
    var oldA = old.center+ringOffset(old,a);
    var oldB = old.center+ringOffset(old,b);
    var p = domePoint(s, axis, a, 0., color);
    var q = domePoint(s, axis, b, 0., color);
    for (var i = 1u;i<=3u;i++) {
        let angle = f32(i)*PI/6.;
        let x = domePoint(s, axis, a, angle, color);
        let y = domePoint(s, axis, b, angle, color);
        let oldX = old.center+ringOffset(old,a)*cos(angle)+tip*sin(angle);
        let oldY = old.center+ringOffset(old,b)*cos(angle)+tip*sin(angle);
        let span = pullQuad(p, q, y, x);
        bindPull(span,index,index);
        trackQuad(span,oldA-p.point.p.xyz,oldB-q.point.p.xyz,oldY-y.point.p.xyz,oldX-x.point.p.xyz,false,elapsed!=0u);
        oldA = oldX;
        oldB = oldY;
        p = x;
        q = y;
    }
}

@compute @workgroup_size(64)
fn filaments(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32,
             @builtin(num_workgroups) groups: vec3u) {
    let count = linkCount(PULL_COUNT, lane);
    for (var i = group.x; i<count; i+=groups.x) {
        filament(queuedLink(i), lane);
        workgroupBarrier();
    }
}

fn filament(k: u32, lane: u32) {
    let link = links[k];
    let a = food[k/3u];
    let b = food[link.j-1u];
    let broken = link.activeTime<0.;
    let guide = drape(a.x.xyz, b.x.xyz, !broken);
    var knots: array<vec3f, 7>;
    knots[0] = a.x.xyz;
    knots[6] = b.x.xyz;
    for (var i = 0u;i<5u;i++) {
        knots[i+1u] = pullNode(k, i+1u, a.x.xyz, b.x.xyz, guide);
    }
    if REFIT {
        if lane==0u { pullIndex=k; }
        if lane<7u {
            let identity = select(k+1u,link.j,lane==1u);
            draw.records[knotBase(k/3u)+lane] = vec4u(bitcast<vec3u>(knots[lane]),identity);
        }
    }
    var lengthOf: array<f32, 6>;
    var total = 0.;
    for (var i = 0u;i<6u;i++) {
        lengthOf[i] = select(distance(knots[i], knots[i+1u]), 0., broken && i==2u);
        total+=lengthOf[i];
    }
    // At most 60 intervals. Reserve two per span, two extra at each
    // liquid attachment and six more at the lip. Distribute the rest
    // by length. A cut skips one interval and contributes no length.
    var count = 0u;
    var split = 0u;
    var lip = 0u;
    var span = 0u;
    var t = 0.;
    for (var i = 0u;i<6u;i++) {
        let cut = broken && i==2u;
        let bend = guide.guided && i==select(1u, 4u, guide.reverse);
        if bend && !guide.reverse {
            lip = count;
        }
        let budget = select(44., 38., guide.guided);
        let minimum = select(2u, 4u, i==0u || i==5u);
        let extra = u32(budget*lengthOf[i]/max(0.051, total));
        let steps = select(select(minimum, 8u, bend)+extra, 1u, cut);
        if bend && guide.reverse {
            lip = count+steps;
        }
        if !cut && lane>=count && lane<=count+steps {
            span = i;
            t = f32(lane-count)/f32(steps);
        }
        count+=steps;
        if cut {
            split = count;
        }
    }
    // With no break, the first piece includes the very last ring.
    if !broken {
        split = count+1u;
    }
    let phase = fract(f32(k)*0.754877666);
    let damage = clamp(link.damage, 0., 1.);
    let load = select(1., attachmentLoad(link), guide.guided);
    if lane<=count {
        let start = span==0u || (broken && span==3u);
        let end = span==5u || (broken && span==1u);
        let p = knots[span];
        let q = knots[span+1u];
        let v = q-p;
        let left = select(p-knots[max(1u, span)-1u], v, start);
        let right = select(knots[min(6u, span+2u)]-q, v, end);
        let slope0 = 0.5*length(v)*(safe(left)+safe(v));
        let slope1 = 0.5*length(v)*(safe(right)+safe(v));
        let x = mix(p, q, t)+t*(1.-t)*mix(slope0-v, v-slope1, t);
        let s = (f32(span)+t)/6.;
        spine[lane] = vec4f(x, s);
        let root = min(s, 1.-s);
        let neck = (s-2.5/6.)/0.116;
        let local = mix(length(left), length(right), t)*0.5+0.5*length(v);
        let strain = clamp(local/max(0.0001, total/6.), 0.45, 2.8);
        // Fluid leaves the neck and gathers on its shoulders before a
        // break. The lower shoulder is fuller on a vertical pull.
        let gravity = -safe(b.x.xyz-a.x.xyz).z;
        let shoulder = (abs(neck)-1.04)/0.49;
        let bead = exp(-shoulder*shoulder)*(0.44+0.19*gravity*sign(neck));
        let draw = 1.+0.22*cos(10.*s+2.*PI*phase)+0.075*sin(23.*s+7.*phase);
        let waist = 1.+damage*(bead-0.83*exp(-1.65*neck*neck));
        let cut = broken && (lane==split||lane+1u==split);
        let pool = smoothstep(0.24, 0.46, abs(s-0.5));
        let gather = mix(1., 0.26+2.3*pool, 1.-load);
        width[lane] = select(gather*draw*waist*inverseSqrt(strain), 0.83, cut);
        let rim = select(0., 0.98*exp(-distance(x, guide.rim)/0.0045), guide.guided);
        let endBead = max(rim, 0.64*exp(-root*total/0.00155));
        let contact = max(vec2f(endBead, 0.), rootSupport(x));
        support[lane] = select(contact, vec2f(0.), cut);
    }
    workgroupBarrier();
    if lane==0u {
        beginPull(k,link,guide,count);
        let volume = 0.60*u.settings.y*u.settings.y*u.settings.y;
        if broken {
            // Two of the five equal-mass knots retract towards A, three
            // towards B. A collapsing half cannot inflate the other half.
            buildPiece(0u, split-1u, 0.4*volume, phase, 1., guide, load);
            buildPiece(split, count, 0.6*volume, phase, 1., guide, load);
        }
        else {
            buildPiece(0u, count, volume, phase, damage, guide, load);
        }
    }
    workgroupBarrier();
    if lane<=count { trackRing(k/3u,lane); }
    workgroupBarrier();
    if !broken && lane<2u*(ROOT_STEPS+1u) && u.display.y==0u {
        let end = lane>ROOT_STEPS;
        let owner = select(k/3u, link.j-1u, end);
        let offset = select(0u, select(lip, count-lip, end), guide.guided && end==guide.reverse);
        sampleRoot(owner, count, end, lane%(ROOT_STEPS+1u), link, offset);
    }
    // Webs use the sampled roots above even when the strand itself is hidden.
    if !enabled(FX_Strands) { return; }
    // Shade one sector of a cap per lane. Sampling the nearby liquid
    // for all ten sectors on the end ring's single lane serialized most
    // of this pass. A torn strand has four caps, an intact strand two.
    let end = lane/SIDES;
    if enabled(FX_Caps) && end<select(2u,4u,broken) {
        let index = select(select(0u,count,end==1u),select(split,split-1u,end==3u),end>=2u);
        let j = lane%SIDES;
        let a0 = f32(j)*2.*PI/f32(SIDES);
        let a1 = f32((j+1u)%SIDES)*2.*PI/f32(SIDES);
        let color = strandTint(mix(a.v.w,b.v.w,spine[index].w),sections[index].tangent);
        dome(index,select(-1.,1.,end%2u==1u),vec2f(cos(a0),sin(a0)),vec2f(cos(a1),sin(a1)),color);
    }
    if lane>=count || lane+1u==split {
        return;
    }
    let first = select(0u, split, lane>=split);
    let last = select(split-1u, count, lane>=split);
    let color0 = strandTint(mix(a.v.w, b.v.w, spine[lane].w), sections[lane].tangent);
    let color1 = strandTint(mix(a.v.w, b.v.w, spine[lane+1u].w), sections[lane+1u].tangent);
    drawRings(lane, first, last, color0, color1, false);
    if max(sections[lane].fork, sections[lane+1u].fork)>0. {
        drawRings(lane, first, last, color0, color1, true);
    }
}

// The strand roughness band has room for a transverse coordinate. This
// follows the ellipse through twists and leaves diagnostic colors alone.
fn fiberColor(tint0: vec4f, across: f32)->vec4f {
    return vec4f(tint0.rgb, tint0.a+select(0., 0.008*across, u.display.x==0u));
}

fn drawRings(lane: u32, first: u32, last: u32, color0: vec4f, color1: vec4f, fine: bool) {
    let oldP = lobe(oldSections[lane],fine);
    let oldQ = lobe(oldSections[lane+1u],fine);
    let matched = elapsed!=0u && (!fine || max(oldSections[lane].fork,oldSections[lane+1u].fork)>0.);
    var prevCircle = vec2f(1., 0.);
    var p = strandVertex(lane, first, last, prevCircle, fine, color0);
    var q = strandVertex(lane+1u, first, last, prevCircle, fine, color1);
    for (var j = 1u;j<=SIDES;j++) {
        let theta = f32(j%SIDES)*2.*PI/f32(SIDES);
        let circle = vec2f(cos(theta), sin(theta));
        let nextP = strandVertex(lane, first, last, circle, fine, color0);
        let nextQ = strandVertex(lane+1u, first, last, circle, fine, color1);
        let quadId = pullQuad(p, nextP, nextQ, q);
        bindPull(quadId,lane,lane+1u);
        trackQuad(quadId,oldP.center+ringOffset(oldP,prevCircle)-p.point.p.xyz,
            oldP.center+ringOffset(oldP,circle)-nextP.point.p.xyz,
            oldQ.center+ringOffset(oldQ,circle)-nextQ.point.p.xyz,
            oldQ.center+ringOffset(oldQ,prevCircle)-q.point.p.xyz, fine,matched);
        prevCircle = circle;
        p = nextP;
        q = nextQ;
    }
}
