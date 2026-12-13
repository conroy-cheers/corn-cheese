// World-space surface nets. All geometry uses the same shadow and lighting passes.
struct Point { p:vec4f, n:vec4f }
@group(0) @binding(2) var<storage, read_write> field: array<atomic<u32>>;
struct BowlVertex { shading:array<f32,11>, xy:u32, zTag:u32 }
@group(0) @binding(6) var<storage, read_write> vertices: array<BowlVertex>;
@group(0) @binding(7) var<storage, read_write> args: array<atomic<u32>>;
const VOXELS = 112u*112u*112u;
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
const origin = vec3f(-0.112, -0.112, -0.018);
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
const ceramic = vec4f(0.032, 0.124, 0.142, 0.27);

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
    let i = atomicAdd(&args[0], 6u);
    if i>=arrayLength(&vertices) {
        atomicSub(&args[0], 6u);
        atomicStore(&args[4], 1u);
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

// Backward displacement in two-micron units. Set the high bit for a
// two-tick interval. Zero X rejects the match while retaining the owner.
fn packMotion(delta:vec3f, tag:u32, ticks:u32)->vec2u {
    let v = vec3u(clamp(round(delta*500000.)+vec3f(16384.),vec3f(1.),vec3f(32767.)));
    let steps = select(0u,32768u,ticks==2u);
    return vec2u(select(0u,v.x|steps|(v.y<<16u),ticks!=0u),v.z|(tag<<16u));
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

fn linear(c: vec3i)->u32 {
    return u32(c.x+112*(c.y+112*c.z));
}

fn coord(i: u32)->vec3i {
    return vec3i(vec3u(i%112u, (i/112u)%112u, i/12544u));
}
// Sample corn, bulk cheese and pulled fibers outside the surface.
// The proxy channel also marks regions where the liquid can climb the corn.
const ISOVALUE = 221.;

fn showCoating()->bool {
    return u.counts.y>0u && u.display.x==0u && u.display.y==0u && (u.display.w&1u)!=0u && u.material.y>0.;
}

fn occlusion(x: vec3f, n: vec3f)->f32 {
    if u.display.x!=0u || u.display.y!=0u {
        return 1.;
    }
    let p = gridAt(x+0.0019*n);
    let base = vec3i(floor(p));
    if any(base<vec3i(0)) || any(base>=vec3i(111)) {
        return 1.;
    }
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
                    if all(p>=vec3i(0)) && all(p<vec3i(112)) {
                        let occupancy = 1.-smoothstep(0.9, 2.65, length(q));
                        atomicMax(&field[VOXELS+linear(p)], u32(480.*occupancy));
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
    let ticks = interval(trail);
    if i==0u { mesh.flowTicks = ticks; }
    let flow = movement(trail,ticks);
    // Parcels beyond the dense grid remain visible on the table. The same
    // geometry provides a diagnostic view without surface interpolation.
    if u.display.y!=0u || any(x<vec3f(3.)) || any(x>vec3f(108.)) {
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
        }
        return;
    }
    let radius = u.settings.y*1.53/dx;
    let plane = spoonPlane(f.x.xyz);
    let color = pigmentOf(i);
    for (var z = -2;z<=2;z++) {
        for (var y = -2;y<=2;y++) {
            for (var a = -2;a<=2;a++) {
                let p = base+vec3i(a, y, z);
                let r = (worldAt(vec3f(p))-f.x.xyz)/dx;
                let w = 1.-dot(r, r)/(radius*radius);
                if w>0. && all(p>=vec3i(2)) && all(p<vec3i(110)) {
                    let v = u32(422.*w*w*w*retained(plane, r*dx)*select(f.old.w, 1., f.old.w==0.));
                    deposit(linear(p),v,color,flow);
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
                if w>0. && all(p>=vec3i(2)) && all(p<vec3i(110)) {
                    let v = u32((173.+93.*extension)*w*w*retained(plane, worldAt(vec3f(p))-x));
                    deposit(linear(p),v,color,flow);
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
        if any(base<vec3i(1)) || any(base>vec3i(110)) {
            continue;
        }
        for (var z = -1;z<=1;z++) {
            for (var y = -1;y<=1;y++) {
                for (var i = -1;i<=1;i++) {
                    let p = base+vec3i(i, y, z);
                    let d = (x-worldAt(vec3f(p)))/dx;
                    let w = max(0., 1.-dot(d, d)/2.25);
                    atomicAdd(&field[linear(p)+3u*VOXELS], u32(weight*w*w));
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
                if any(p<vec3i(2)) || any(p>vec3i(109)) {
                    continue;
                }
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
                    deposit(linear(p),v,color,flow);
                }
            }
        }
    }
}

@compute @workgroup_size(64)
fn roots(@builtin(global_invocation_id) id: vec3u) {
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
    if guide.guided && span==select(0u, 5u, guide.reverse) {
        let support = smoothstep(0.006, 0.018, distance(a.x.xyz, b.x.xyz));
        mantle(guide, attachmentLoad(link), select(k/3u, link.j-1u, guide.reverse), support, link.activeTime);
    }
    if span==0u {
        flare(p, q, k/3u, link.activeTime);
    }
    if span==5u {
        flare(q, p, link.j-1u, link.activeTime);
    }
    if !(link.activeTime<0. && span==2u) {
        shadeSpan(p, q, strandRadius(distance(a.x.xyz, b.x.xyz)));
    }
}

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
    var total = 0.;
    for (var z = -1;z<=1;z++) {
        for (var y = -1;y<=1;y++) {
            let b = u32(i32(i)+y*112+z*12544);
            let w = f32((2-abs(y))*(2-abs(z)));
            total+=w*(densityAt(b-1u)+2.*densityAt(b)+densityAt(b+1u));
        }
    }
    let filtered = max(raw*0.72, mix(raw, total/64., 0.69));
    let occupied = f32(atomicLoad(&field[i+VOXELS]))/480.;
    let contact = smoothstep(0., 0.61, occupied)*smoothstep(0., 95., filtered);
    let rise = select(0., contact*min(161., 102.*u.material.y), showCoating());
    // A strand can raise an existing contour into a meniscus. Leave the
    // interior of gaps and the free span to the sub-grid mesh.
    let pulls = f32(atomicLoad(&field[i+3u*VOXELS]));
    let lift = 148.*smoothstep(0., 115., filtered)*smoothstep(10., 228., pulls);
    atomicStore(&field[i+2u*VOXELS], u32(filtered+rise+lift));
}

fn iso(i: u32)->f32 {
    return f32(atomicLoad(&field[i+2u*VOXELS]))-ISOVALUE;
}
// Estimate the continuous inward chord. Stop at air or a kernel, even
// when there is more cheese on the far side of the gap.
fn opticalDepth(p: vec3f, n: vec3f)->f32 {
    var sum = 0.;
    var filled = 1.;
    for (var k = 0u;k<5u;k++) {
        let x = gridAt(p-n*dx*(0.55+f32(k)));
        let base = vec3i(floor(x));
        if any(base<vec3i(0)) || any(base>=vec3i(111)) {
            break;
        }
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
    let c = coord(i);
    if any(c>=vec3i(111)) {
        return;
    }
    var a: array<f32, 8>;
    var mask = 0u;
    for (var j = 0u;j<8u;j++) {
        a[j] = iso(i+(j&1u)+(j&2u)*56u+(j&4u)*3136u);
        if a[j]>0. {
            mask|=1u<<j;
        }
    }
    if mask==0u||mask==255u {
        mesh.cells[i].p.w = 0.;
        return;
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
    let n = vec3f(a[0]-a[1]+a[2]-a[3]+a[4]-a[5]+a[6]-a[7],
    a[0]+a[1]-a[2]-a[3]+a[4]+a[5]-a[6]-a[7],
    a[0]+a[1]+a[2]+a[3]-a[4]-a[5]-a[6]-a[7]);
    // Blend the cell gradient with central differences at its corners.
    // This only affects shading, so narrow gaps retain their geometry.
    var grad = vec3f(0.);
    for (var j = 0u;j<8u;j++) {
        let b = i+(j&1u)+(j&2u)*56u+(j&4u)*3136u;
        grad+=vec3f(iso(b-1u)-iso(b+1u), iso(b-112u)-iso(b+112u), iso(b-12544u)-iso(b+12544u));
    }
    let surface = vec3f(c)+q/count;
    // Transform the gradient by the inverse transpose in the transition
    // band. The bed and the upper lattice are pure translations.
    let pos = worldAt(surface);
    var gradient = 0.20*n+0.25*grad;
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
fn relaxed(i: u32)->Point {
    let center = mesh.cells[i];
    var x = vec3f(0.);
    var n = vec3f(0.);
    var values = vec2f(0.);
    var total = 0.;
    for (var j = 0u;j<6u;j++) {
        let stride = select(select(12544u, 112u, j<4u), 1u, j<2u);
        let other = mesh.cells[select(i-stride, i+stride, (j&1u)==1u)];
        if other.p.w==0. {
            continue;
        }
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
    let base = clamp(vec3i(floor(x)), vec3i(0), vec3i(110));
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
    let a = iso(i);
    if a<=0. {
        return;
    }
    for (var j = 0u;j<3u;j++) {
        let axis = select(select(12544u, 112u, j==1u), 1u, j==0u);
        let b = select(1u, 112u, j==0u);
        let c = select(12544u, 112u, j==2u);
        for (var k = 0u;k<2u;k++) {
            if iso(select(i-axis, i+axis, k==1u))<=0. {
                let p = select(i-axis, i, k==1u);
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

fn ring(t: f32, a: f32)->Point {
    var r = 0.;
    var z = 0.;
    var n = vec2f(0., 1.);
    if t>0. && t<=9. {
        let b = (t-1.)*PI/16.;
        r = 0.053+0.017*sin(b);
        z = 0.017*(1.-cos(b));
        n = vec2f(-sin(b), cos(b));
    }
    else if t>9. && t<=18. {
        let b = (t-10.)*PI/8.;
        r = 0.072-0.002*cos(b);
        z = 0.033+0.002*sin(b);
        n = vec2f(-cos(b), sin(b));
    }
    else if t>18. {
        let b = (27.-t)*PI/16.;
        r = 0.053+0.021*sin(b);
        z = 0.017-0.021*cos(b);
        n = vec2f(sin(b), -cos(b));
    }
    let d = vec2f(cos(a), sin(a));
    return point(vec3f(r*d, z), vec3f(n.x*d, n.y));
}

// A strand touching a solid spreads locally into a meniscus. The spoon
// also samples the pool. Corn already has persistent bulk coverage.
fn contactFilm(x: vec3f, pool: bool)->f32 {
    let p = gridAt(x);
    let base = vec3i(floor(p));
    if any(base<vec3i(0)) || any(base>=vec3i(111)) {
        return 0.;
    }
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

fn spoonPoint(r: f32, a: f32, s: f32)->Point {
    let p = bowl(r, a);
    let n = normalize(vec3f(-0.02*p.xy/(size*size), 1.));
    let outward = s*basis(motor.pose.w, motor.angles.x)*n;
    let x = tool(p+s*0.00065*n);
    if s<0. && showCoating() {
        let center = x+0.00076*outward;
        let depth = 0.00090*(1.-smoothstep(0.9, 1., r));
        let film = depth*spoonWet(center);
        if film>0. {
            let u0 = kernelSide(outward, basis(motor.pose.w, motor.angles.x)[0]);
            let v = cross(outward, u0);
            let du = spoonWet(center+0.00085*u0)-spoonWet(center-0.00085*u0);
            let dv = spoonWet(center+0.00085*v)-spoonWet(center-0.00085*v);
            let normal = safe(outward-(u0*du+v*dv)*(depth/0.0030));
            return Point(vec4f(x+film*outward, 1.), vec4f(normal, film));
        }
    }
    return point(x, outward);
}

fn spoonLip(a: f32, side: f32)->Point {
    var rim = spoonPoint(1., a, side);
    let radial = normalize(vec2f(cos(a), sin(a))/size);
    let normal = basis(motor.pose.w, motor.angles.x)*vec3f(radial, 0.);
    rim.n = vec4f(safe(normal+0.28*rim.n.xyz), 0.);
    return rim;
}
// Rounded steel handle follows the same centerline as the collision capsule.
// Build the cross section in the spoon frame so rolling the spoon never
// changes which way the flattened grip faces.
fn gripPoint(t: f32, angle: f32)->Point {
    let axis = normalize(stem(1.)-stem(0.));
    let side = vec3f(1., 0., 0.);
    let up = cross(axis, side);
    let along = clamp((t-4.)/12., 0., 1.);
    let cap = (t-4.-12.*along)*PI/8.;
    let radii = vec2f(0.0022+0.0015*along*along, 0.00145);
    let radial = vec2f(cos(angle), sin(angle));
    let offset = radii*radial*cos(cap);
    let p = stem(along)+side*offset.x+up*offset.y+axis*(0.0024*sin(cap));
    let gradient = radial/radii*cos(cap);
    let n = normalize(side*gradient.x+up*gradient.y+axis*(sin(cap)/0.0024));
    return point(tool(p), basis(motor.pose.w, motor.angles.x)*n);
}

@compute @workgroup_size(64)
fn solids(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i==0u {
        atomicStore(&args[1], 1u);
        let n = vec3f(0., 0., 1.);
        quad(point(vec3f(-1., -1., -0.0042), n), point(vec3f(1., -1., -0.0042), n), point(vec3f(1., 1., -0.0042), n), point(vec3f(-1., 1., -0.0042), n), vec4f(0.115, 0.083, 0.068, 0.9), 0.);
    }
    if i<16u*20u {
        let t = f32(i/16u);
        let a = f32(i%16u)*PI/8.;
        let b = a+PI/8.;
        quad(gripPoint(t, a), gripPoint(t, b), gripPoint(t+1., b), gripPoint(t+1., a), metal, 0.);
    }
    if i<128u*27u {
        let t = f32(i/128u);
        let a = f32(i%128u)*PI/64.;
        let b = a+PI/64.;
        quad(ring(t, a), ring(t+1., a), ring(t+1., b), ring(t, b), select(ceramic, vec4f(0.71, 0.65, 0.5, 0.35), t==14.), 0.);
    }
    if i<128u*24u {
        let a = f32(i%128u)*PI/64.;
        let b = a+PI/64.;
        let r = f32(i/128u)/24.;
        let s = r+1./24.;
        for (var k = 0;k<2;k++) {
            let side = f32(k*2-1);
            quad(spoonPoint(r, a, side), spoonPoint(s, a, side), spoonPoint(s, b, side), spoonPoint(r, b, side), metal, 0.);
        }
        if i<128u {
            quad(spoonLip(a, 1.), spoonLip(b, 1.), spoonLip(b, -1.), spoonLip(a, -1.), metal, 0.);
        }
    }
}
@group(0) @binding(9) var<storage, read_write> coating: array<Film>;
var<workgroup> coated: array<Point, FILM_SITES>;
var<workgroup> pigment: array<vec4f, FILM_SITES>;

fn cornVertex(index: u32, s: u32) {
    emit(index, coated[s], pigment[s], 0.);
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
            film = wet*(0.54+0.19*skin.crease+0.055*skin.root);
        } else if showCoating() {
            let deposit = select(wet, coating[body].mesh[i], coating[body].meshValid>0.);
            let draw = contactFilm(surface+0.00075*normal, false);
            film = 1.-(1.-deposit)*(1.-0.31*deposit)*(1.-0.89*draw);
        }
        let bodyFilm = smoothstep(0.24, 0.96, film);
        let depth = 0.000024*film+(0.00071+0.00027*skin.crease)*bodyFilm;
        let p = surface+normal*select(depth, 0., hybrid);
        let shade = 1.-(0.17*skin.crease+0.10*skin.root)*(1.-film);
        let germ = 1.-smoothstep(0., 0.0007, abs(skin.offset.y+0.16*skin.offset.x));
        let tint = mix(base, vec3f(1., 0.81, 0.42), 0.62*skin.root+0.10*skin.crease*germ);
        pigment[i] = vec4f(tint*shade, select(0.35, 0.38, hybrid));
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
    for (var i = lane;i<RINGS*SECTORS;i+=64u) {
        let r = i/SECTORS;
        let a = i%SECTORS;
        let k = reserveQuad();
        if k>=arrayLength(&vertices) {
            continue;
        }
        cornVertex(k, site(r, a));
        cornVertex(k+1u, site(r+1u, a));
        cornVertex(k+2u, site(r+1u, a+1u));
        cornVertex(k+3u, site(r+1u, a+1u));
        cornVertex(k+4u, site(r, a+1u));
        cornVertex(k+5u, site(r, a));
    }
}
