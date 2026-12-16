struct Scratch {delta:vec4f, pressure:vec4f, reaction:vec4f, result:vec4f}
@group(0) @binding(2) var<storage, read_write> grid: array<atomic<u32>>;
@group(0) @binding(6) var<storage, read_write> work: array<Scratch>;
const GRID = 32768u;
const NONE = 0xffffffffu;
// Reuse a Verlet list while each endpoint has moved at most half the
// padding. Rebuild before the next query if any endpoint leaves that ball.
// Contact candidates come first. A parcel then lists the rest of
// its corn neighbors, leaving a homogeneous cheese-only suffix.
// If a column overflows, consumers scan all particles for this query.
struct Candidates {
    stale: atomic<u32>,
    end: atomic<u32>,
    ranges: array<vec4u, 32768>,
    data: array<u32>,
}
@group(0) @binding(7) var<storage, read_write> cache: Candidates;

fn cellWidth()->f32 {
    return 0.006;
}

// At 2 mm a corn proxy has many more neighbors than a cheese parcel.
// Keep the two sets of columns separate so only the proxies pay for it.
fn capacity(i:u32)->u32 {
    return select(PROXY_CAPACITY, CAPACITY, i<u.counts.y);
}

fn slotOf(i:u32, k:u32)->u32 {
    let n = u.counts.y;
    let rigid = CAPACITY*n + (i-n) + k*(u.counts.x-n);
    return 4u*u.counts.x + select(rigid, i+k*n, i<n);
}

fn markMoved(i: u32, x: vec3f) {
    let delta = x-vec3f(bitcast<f32>(cache.data[4u*i]), bitcast<f32>(cache.data[4u*i+1u]), bitcast<f32>(cache.data[4u*i+2u]));
    if dot(delta, delta)>PAD*PAD*0.25 {
        atomicStore(&cache.stale, 1u);
    }
}

fn packed(k: u32)->u32 {
    return 4u*u.counts.x+CAPACITY*u.counts.y+PROXY_CAPACITY*(u.counts.x-u.counts.y)+4u*k;
}
// Count, reserve and pack. Kernels occupy a contiguous prefix within
// each bin, so knot contact does not walk the much larger fluid set.
@compute @workgroup_size(64)
fn countBins(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i>=u.counts.x || atomicLoad(&cache.stale)==0u {
        return;
    }
    let bin = index(cell(food[i].x.xyz));
    let offset = atomicAdd(&grid[bin+select(0u, GRID, i<u.counts.y)], 1u);
    atomicStore(&grid[2u*GRID+i], offset);
}

@compute @workgroup_size(64)
fn reserve(@builtin(global_invocation_id) id: vec3u) {
    if atomicLoad(&cache.stale)==0u {
        return;
    }
    let hard = atomicLoad(&grid[id.x]);
    let n = hard+atomicLoad(&grid[GRID+id.x]);
    var start = 0u;
    if n>0u {
        start = atomicAdd(&cache.end, n);
    }
    cache.ranges[id.x] = vec4u(start, start+n, start+hard, 0u);
}

@compute @workgroup_size(64)
fn pack(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i>=u.counts.x || atomicLoad(&cache.stale)==0u {
        return;
    }
    let pos = food[i].x.xyz;
    let range = cache.ranges[index(cell(pos))];
    let start = select(range.x, range.z, i<u.counts.y);
    let idx = packed(start+atomicLoad(&grid[2u*GRID+i]));
    let y = bitcast<vec3u>(pos);
    cache.data[idx] = y.x;
    cache.data[idx+1u] = y.y;
    cache.data[idx+2u] = y.z;
    cache.data[idx+3u] = i;
}

@compute @workgroup_size(64)
fn neighbors(@builtin(global_invocation_id) id: vec3u) {
    if id.x>=u.counts.x || atomicLoad(&cache.stale)==0u {
        return;
    }
    // Traverse in packed cell order for better cache locality across lanes.
    let i = cache.data[packed(id.x)+3u];
    let x = food[i].x.xyz;
    let h = u.settings.y;
    let reach = select(0.0071+h+PAD, 0.00355+1.5*h+PAD, i<u.counts.y);
    let lo = region(x-vec3f(reach));
    let hi = region(x+vec3f(reach));
    // The mixed query is wider than the cheese-cheese cutoff.
    // Skip the fluid suffix of bins outside that smaller sphere. Clamped
    // boundary bins extend to infinity on their outer faces.
    let gridPoint = clamp(x/cellWidth()+vec3f(16.,16.,4.), vec3f(0.),vec3f(32.));
    let cutoff = select(0.00355+1.5*h,2.*h,i<u.counts.y)+PAD;
    var contacts = 0u;
    var front = 0u;
    var back = 0u;
    for (var z = lo.z;z<=hi.z;z++) {
        for (var y = lo.y;y<=hi.y;y++) {
            for (var a = lo.x;a<=hi.x;a++) {
                let cellId = vec3i(a,y,z);
                let range = cache.ranges[index(cellId)];
                let center = vec3f(cellId)+0.5;
                let gap = max(vec3f(0.),abs(gridPoint-center)-0.5)*cellWidth();
                let end = select(range.z,range.y,dot(gap,gap)<=(cutoff+1e-7)*(cutoff+1e-7));
                for (var b = range.x;b<end;b++) {
                    let idx = packed(b);
                    let j = cache.data[idx+3u];
                    let v = x-bitcast<vec3f>(vec3u(cache.data[idx], cache.data[idx+1u], cache.data[idx+2u]));
                    let solid = max(i, j)>=u.counts.y;
                    let r = select(2.*h+PAD, select(0.0071+h+PAD, 0.00355+1.5*h+PAD, min(i, j)<u.counts.y), solid);
                    if dot(v, v)<r*r && !same(i, j) {
                        let contactDist = select(0.0071, 0.00355+0.45*h, min(i, j)<u.counts.y)+PAD;
                        let close = solid && dot(v, v)<contactDist*contactDist;
                        let prefix = close || (i<u.counts.y && j>=u.counts.y);
                        if front+back<capacity(i) {
                            // Insert hard contacts at the front by rotating
                            // one non-contact proxy to the end of the prefix.
                            var slot = select(capacity(i)-1u-back, front, prefix);
                            if close {
                                slot = contacts;
                                if contacts<front {
                                    cache.data[slotOf(i, front)] = cache.data[slotOf(i, contacts)];
                                }
                            }
                            cache.data[slotOf(i,slot)] = j;
                        }
                        contacts+=u32(close);
                        front+=u32(prefix);
                        back+=u32(!prefix);
                    }
                }
            }
        }
    }
    cache.data[4u*i] = bitcast<u32>(x.x);
    cache.data[4u*i+1u] = bitcast<u32>(x.y);
    cache.data[4u*i+2u] = bitcast<u32>(x.z);
    // Each count fits in ten bits. Never decode a truncated count.
    let counts = front|(back<<10u)|(contacts<<20u);
    cache.data[4u*i+3u] = select(counts, NONE, front+back>capacity(i));
}

struct List {front:u32, length:u32,overflow:bool}

fn neighborsOf(i: u32, contacts: bool)->List {
    let counts = cache.data[4u*i+3u];
    if counts==NONE { return List(0u, u.counts.x, true); }
    let front = counts&1023u;
    let back = (counts>>10u)&1023u;
    return List(front, select(front+back, counts>>20u, contacts), false);
}

fn getNeighbor(i: u32, k: u32, list: List)->u32 {
    if list.overflow {
        return k;
    }
    return cache.data[slotOf(i,select(capacity(i)-1u-(k-list.front), k, k<list.front))];
}

// A fluid query can run the pressure loop independently of the more
// expensive corn contact law. Split an exhaustive scan at the same boundary.
fn cornCount(list: List)->u32 {
    return select(list.front, u.counts.x-u.counts.y, list.overflow);
}

fn cornNeighbor(i: u32, k: u32, list: List)->u32 {
    if list.overflow { return u.counts.y+k; }
    return cache.data[4u*u.counts.x+i+u.counts.y*k];
}

fn fluidNeighbor(i: u32, k: u32, list: List)->u32 {
    if list.overflow { return k; }
    return cache.data[4u*u.counts.x+i+u.counts.y*(CAPACITY-1u-k)];
}

fn cell(x: vec3f)->vec3i {
    return vec3i(floor(x/cellWidth()))+vec3i(16, 16, 4);
}

fn index(c: vec3i)->u32 {
    let a = vec3u(clamp(c, vec3i(0), vec3i(31)));
    return a.x+32u*(a.y+32u*a.z);
}

fn adj(i: u32)->u32 {
    return 2u*GRID+u.counts.x+i;
}
// Each endpoint contributes 30% of one parcel to at most one strand.
fn claim(i: u32)->u32 {
    return 2u*GRID+2u*u.counts.x+i;
}

fn fraction(i: u32)->f32 {
    return food[i].old.w;
}

@compute @workgroup_size(64)
fn debit(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i>=u.counts.x {
        return;
    }
    let credit = work[i].result;
    let returning = credit.w>0.;
    food[i].old.w = select(1., 0.70, !returning && atomicLoad(&grid[claim(i)])==0u);
    if returning {
        // Preserve the knot momentum and heat when their endpoint mass is restored.
        let f = food[i];
        let v = 0.7*f.v+credit;
        food[i].x = vec4f(f.x.xyz+u.settings.z*(v.xyz-f.v.xyz), f.x.w);
        markMoved(i, food[i].x.xyz);
        food[i].v = v;
        // The next relief pass also uses this slot. Never interpret
        // returned heat and momentum as a requested tool displacement.
        work[i].result = vec4f(0.);
    }
}

fn mass(i: u32)->f32 {
    let h = u.settings.y;
    // The 3.55 mm collision lobes also exclude the centers of nearby
    // parcels. Use a 0.36 g effective mass per kernel, shared equally
    // between its proxies. The same mass enters both sides of contact.
    return select(0.00018, 1000.*h*h*h*fraction(i), i<u.counts.y);
}

// Rounded cork cylinder in radial/height coordinates, matching skillet.rs.
// Expand the 1 mm bevel by the parcel (or kernel lobe) contact radius.
const CORK_CENTER = vec2f(-0.003,-0.009);
const CORK_CORNER = vec2f(0.084,-0.0051);
const CORK_BEVEL = 0.001;

fn supportContact(p:vec3f,r:f32)->vec3f {
    var q = vec3f(p.xy,max(p.z,COUNTER_Z+r));
    let reach = CORK_BEVEL+r;
    if q.z>=CORK_CORNER.y+reach { return q; }
    let offset = q.xy-CORK_CENTER;
    let rho = length(offset);
    let d = vec2f(rho,q.z)-CORK_CORNER;
    if d.x>=reach { return q; }
    // Resolve against the nearest face below the bevel. A sideways push
    // from the counter must never be converted to a full mat-height lift.
    if d.x<=0. && d.x<=d.y {
        q.z = CORK_CORNER.y+reach;
        return q;
    }
    let axis = offset/max(rho,1e-7);
    if d.y<=0. {
        return q+vec3f(axis*(reach-d.x),0.);
    }
    let dist = length(d);
    if dist>=reach { return q; }
    let push = d*(reach/dist-1.);
    return q+vec3f(axis*push.x,push.y);
}

// Same angular profile as the two pouring lips in skillet.rs.
fn lipReach(axisX:f32)->f32 {
    let a = axisX/LIP_WIDTH;
    let w = max(0.,1.-a*a);
    return LIP_REACH*w*w*w;
}

fn boundary(p: vec3f, r: f32)->vec3f {
    var q = p;
    let rho = length(p.xy);
    let axis = p.xy/max(rho, 1e-7);
    // Skillet contact proxy with a 17 mm fillet and a rounded rim.
    if rho<=0.053 {
        q.z = max(q.z, r);
    }
    else {
        // The radial component is strictly positive. Clamping the divisor
        // here would shrink the wall radius as we cross the fillet center.
        let foot = vec2f(rho-0.053, min(p.z-0.017, 0.));
        let norm = foot/length(foot);
        let cap = SKILLET_RIM-0.002;
        var wall = vec2f(0.053, clamp(p.z, 0.017, cap))+norm*0.019;
        // Extend the top contact across the flare. Keep the inner stop
        // circular so a scrape can slide smoothly past either spout.
        if rho>0.072 && p.z>=cap {
            wall.x = min(rho,0.072+lipReach(axis.x));
        }
        let delta = vec2f(rho, p.z)-wall;
        if p.z>=cap && length(delta)<1e-7 {
            q.z = SKILLET_RIM+r;
        } else if length(delta)<0.002+r {
            let v = delta*((0.002+r)/max(length(delta),1e-7)-1.);
            q+=vec3f(axis*v.x, v.y);
        }
        if rho>0.072 && p.z<cap && p.z>0.016 {
            let flare = lipReach(axis.x)*smoothstep(0.016,cap,p.z);
            q+=vec3f(axis*max(0.,0.074+r+flare-dot(q.xy,axis)),0.);
        }
        // The casting thickens toward the foot. Close the wedge between
        // the round contact shell and the cork on the outside only.
        if p.z<0.009 && length(foot)>=0.019 {
            q = supportContact(q,r);
            let skirt = min(0.0685+0.425*(q.z-0.0027)+1.09*r,
                            0.0654+0.713*(q.z+0.00165)+1.23*r);
            // Moving radially out from the pan also moves away from the
            // cork center, so the foot cannot undo the support projection.
            return q+vec3f(axis*max(0.,skirt-dot(q.xy,axis)),0.);
        }
    }
    return supportContact(q,r);
}

// The nearest wall normal flips halfway through the iron. Only a step
// longer than half the thickness can get there from a valid contact.
// Shorten that step on the incident side, then resolve contact as usual.
fn foodBoundary(p:vec3f, old:vec3f, r:f32)->vec3f {
    let delta = p-old;
    var trial = p;
    if dot(delta,delta)>0.002*0.002 && crossesSkillet(old,p,r) {
        trial = old+safe(delta)*0.0019;
    }
    return boundary(trial,r);
}

fn spoonContact(p: vec3f, prev: vec3f, r: f32)->vec4f {
    let rot = basis(motor.pose.w, motor.angles.x);
    let a = transpose(rot)*(p-motor.pose.xyz);
    let b = transpose(basis(motor.prior.w, motor.angles.y))*(prev-motor.prior.xyz);
    let t = clamp(dot(a-stem(0.), stem(1.)-stem(0.))/dot(stem(1.)-stem(0.), stem(1.)-stem(0.)), 0., 1.);
    let h = a-stem(t);
    var normal = safe(h);
    var gap = length(h)-r-0.0024;
    if abs(a.x)<0.026 && abs(a.y)<0.034 && abs(a.z)<0.025 {
        // Solve for the closest point on the paraboloid. The surface
        // normal at a's XY projection is a poor estimate near the lip.
        let curvature = 0.02/(size*size);
        let uv = a.xy/size;
        var dz = clamp((a.z-0.01*dot(uv, uv))/(1.+dot(a.xy*curvature, a.xy*curvature)), -0.01, 0.008);
        for (var j = 0;j<2;j++) {
            let inv = 1./(1.-dz*curvature);
            let pxy = a.xy*inv;
            let slope = pxy*curvature;
            dz = clamp(dz+(a.z-dz-0.5*dot(pxy, slope))/(1.+dot(slope*slope, inv)), -0.012, 0.009);
        }
        let x = a.xy/(1.-dz*curvature);
        let slope = x*curvature;
        let n = normalize(vec3f(-slope, 1.));
        var dist = dot(n, a-vec3f(x, 0.5*dot(x, slope)));
        let w = b.xy/size;
        let prior = b.z-0.01*dot(w, w);
        let side = select(-1., 1., select(prior, dist, dot(w, w)>1.)>=0.);
        var v = n*side;
        dist*=side;
        if dot(x/size, x/size)>1. {
            // Minimize along the elliptical rim using a tangent rotation.
            var radial = normalize(uv);
            for (var j = 0;j<2;j++) {
                let point = radial*size;
                let tangent = vec2f(-radial.y, radial.x);
                let diff = point-a.xy;
                let t = tangent*size;
                let da = dot(diff, t)/max(dot(t, t)-dot(diff, point), 0.00012);
                radial = normalize(radial-da*tangent);
            }
            let e = a-vec3f(radial*size, 0.01);
            v = safe(e);
            dist = length(e);
        }
        let g = dist-r-0.00065;
        if g<gap {
            gap = g;
            normal = v;
        }
    }
    return vec4f(rot*normal, gap);
}

fn spoon(p: vec3f, prev: vec3f, r: f32)->vec4f {
    let hit = spoonContact(p,prev,r);
    return vec4f(-min(hit.w,0.)*hit.xyz,hit.w);
}

// With XY fixed, solve for the lowest allowed height on the same
// skillet floor, curved wall and rounded rim used by boundary().
fn toolHeight(p: vec3f, r: f32) -> f32 {
    let rho = length(p.xy);
    let foot = max(0., rho - 0.053);
    let inner = 0.017 - r;
    if foot <= inner {
        return 0.017 - sqrt(max(0., inner*inner - foot*foot));
    }
    let edge = rho - clamp(rho,0.072,0.072+lipReach(p.x/rho));
    let rim = 0.002 + r;
    if abs(edge) < rim {
        return SKILLET_RIM-0.002 + sqrt(max(0., rim*rim - edge*edge));
    }
    let lateral = max(0.,length(p.xy-CORK_CENTER)-CORK_CORNER.x);
    let reach = CORK_BEVEL+r;
    if lateral>=reach { return COUNTER_Z+r; }
    return CORK_CORNER.y+sqrt(max(0.,reach*reach-lateral*lateral));
}

@compute @workgroup_size(64)
fn drive(@builtin(global_invocation_id) id: vec3u) {
    if id.x!=0u {
        return;
    }
    let dt = u.settings.z;
    var a = motor.pose;
    var v = motor.speed+(1500.*(u.goal-a)-72.*motor.speed+motor.load)*dt;
    let direct = u.disabled.w!=0u;
    motor.prior = a;
    if direct {
        v = vec4f(0., 0., v.zw);
    }
    motor.angles.y = motor.angles.x;
    let limit = mix(0.12, 0.24, smoothstep(0.018, 0.05, a.z));
    var pitchLimit = 3.;
    if direct && a.z>0.038 {
        // The assisted wrist can turn quickly while clear of the food.
        // Wait for the actual pitch to catch up before lowering the spoon.
        let omega = min(115., 0.55/dt);
        let error = u.goal.w-a.w;
        v.w = motor.speed.w+(omega*omega*error-2.*omega*motor.speed.w+motor.load.w)*dt;
        pitchLimit = 10.;
        if u.goal.z<=a.z && abs(error)>0.03 {
            v.z = max(0., v.z);
        }
    }
    v = vec4f(v.xyz*min(1., limit/max(length(v.xyz), 0.001)), clamp(v.w, -pitchLimit, pitchLimit));
    var q = a+v*dt;
    motor.angles.x+=clamp(u.settings.x-motor.angles.x, -3.*dt, 3.*dt);
    let rot = basis(q.w, motor.angles.x);
    if direct {
        // Sweep across the substeps of this frame so a clinging load
        // sees the steel's velocity throughout the move. Still hit the
        // exact cursor target on the final step, with no smoothing.
        let step = select(u32(motor.stats.y)%u.counts.z,
                          u32(motor.stats.y-u.timing.z),u.timing.x>0.);
        let left = u.counts.z-step;
        var pivotGoal = u.goal.xy;
        if u.grip.z>0. {
            let gripOffset = rot*HANDLE_GRIP;
            let pivot = u.goal.xy+u.grip.xy*(q.z+gripOffset.z)-gripOffset.xy;
            pivotGoal = pivot*min(1., u.grip.z/max(length(pivot),1e-8));
        }
        let offset = pivotGoal-a.xy;
        let next = select(a.xy+offset/f32(left),pivotGoal,left==1u);
        // A discontinuous pointer jump must not catapult the load.
        let travel = (next-a.xy)*min(1., 0.35*dt/max(distance(next,a.xy), 1e-8));
        motor.prior = vec4f(next-travel, a.zw);
        a = vec4f(next, a.zw);
        q = vec4f(next, q.zw);
        // Vertical corrections don't change the radius of another sample.
        // One sweep suffices even when the handle rests on the rim.
        var rise = 0.;
        for (var j = 0;j<48;j++) {
            let pt = q.xyz+rot*bowl(f32(j/16)*0.5, f32(j%16)*PI/8.);
            rise = max(rise, toolHeight(pt, 0.0007)-pt.z);
        }
        for (var j = 0;j<=24;j++) {
            let pt = q.xyz+rot*stem(f32(j)/24.);
            rise = max(rise, toolHeight(pt, 0.0024)-pt.z);
        }
        q.z+=rise;
    } else {
        for (var k = 0;k<3;k++) {
            // After a sweep with unchanged pose, every subsequent projection
            // would see exactly the same inputs.
            let initial = q.xyz;
            for (var j = 0;j<48;j++) {
                let pt = q.xyz+rot*bowl(f32(j/16)*0.5, f32(j%16)*PI/8.);
                q = vec4f(q.xyz+boundary(pt, 0.0007)-pt, q.w);
            }
            for (var j = 0;j<=24;j++) {
                let pt = q.xyz+rot*stem(f32(j)/24.);
                q = vec4f(q.xyz+boundary(pt, 0.0024)-pt, q.w);
            }
            if all(q.xyz==initial) { break; }
        }
    }
    motor.pose = q;
    motor.speed = (q-a)/dt;
    // Keep the short-step list across tick boundaries. predict, debit
    // and all projections still invalidate it on half-skin displacement.
    let variable = u.timing.x>0.;
    let first = select(u32(motor.stats.y)%u.counts.z==0u, motor.stats.y==u.timing.z, variable);
    if motor.stats.y==0. || (u.counts.z>1u && first) {
        atomicStore(&cache.stale, 1u);
    }
    atomicStore(&motor.span, 0u);
    atomicStore(&motor.longStrands, 0u);
    motor.stats.y+=1.;
    motor.stats.x = select(motor.stats.y*dt, u.timing.y+(motor.stats.y-u.timing.z)*dt, variable);
}

@compute @workgroup_size(64)
fn predict(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i>=u.counts.x {
        return;
    }
    let dt = u.settings.z;
    let f = food[i];
    food[i].old = vec4f(f.x.xyz, 0.);
    work[i].reaction = vec4f(0.);
    work[i].result = vec4f(0.);
    atomicStore(&grid[adj(i)], NONE);
    atomicStore(&grid[claim(i)], NONE);
    // The fresh lattice has gaps between layers. Load it gradually so
    // they settle into contact without a single impact against the floor.
    let gravity = select(9.81, 9.81*smoothstep(0., 0.20, motor.stats.x), u.counts.y>0u);
    let x = f.x.xyz+dt*(f.v.xyz-vec3f(0., 0., select(gravity*dt, 0., u.counts.w!=0u)));
    markMoved(i, x);
    food[i].x = vec4f(x, f.x.w);
    // A parcel already against the bowl cannot follow the spoon through
    // the floor. Compute the part of the requested motion blocked by it.
    let r = f.x.w;
    let push = spoon(x, f.x.xyz, r).xyz;
    if dot(push, push)>0. {
        let wall = foodBoundary(x+push, f.x.xyz, r)-(x+push);
        let n = safe(push);
        let blocked = min(length(push), max(0., -dot(wall, n)));
        work[i].result = vec4f(-n*blocked, blocked);
    }
}
// The first reduction processes 256 particles per workgroup, leaving the
// partial result in its own first scratch slot. Only the final pass moves
// the motor. No extra global buffer or float atomics are required.
const TILE = 256u;
var<workgroup> stops: array<vec4f, 64>;

fn mostBlocked(lane:u32, start:u32, end:u32, step:u32) {
    var stop = vec4f(0.);
    for (var i = start; i<end; i+=step) {
        let candidate = work[i].result;
        stop = select(stop, candidate, candidate.w>stop.w);
        work[i].result = vec4f(0.);
    }
    stops[lane] = stop;
    for (var stride = 32u;stride>0u;stride/=2u) {
        workgroupBarrier();
        if lane<stride {
            let other = stops[lane+stride];
            stops[lane] = select(stops[lane], other, other.w>stops[lane].w);
        }
    }
}

@compute @workgroup_size(64)
fn blockedTiles(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) lane:u32) {
    let base = group.x*TILE;
    mostBlocked(lane,base+lane,min(base+TILE,u.counts.x),64u);
    if lane==0u { work[base].result = stops[0]; }
}

// Apply the largest blocked displacement once, irrespective of how many
// proxies contact a trapped item. The next solve uses the corrected pose.
@compute @workgroup_size(64)
fn relieve(@builtin(local_invocation_index) lane:u32) {
    mostBlocked(lane,lane*TILE,u.counts.x,64u*TILE);
    if lane==0u {
        let shift = select(stops[0].xyz,vec3f(0.,0.,stops[0].z),u.disabled.w!=0u);
        motor.pose = motor.pose+vec4f(shift, 0.);
        if u.disabled.w!=0u {
            motor.speed = vec4f(0., 0., (motor.pose.zw-motor.prior.zw)/u.settings.z);
        } else {
            motor.speed = (motor.pose-motor.prior)/u.settings.z;
        }
    }
}

@compute @workgroup_size(64)
fn clear(@builtin(global_invocation_id) id: vec3u) {
    if atomicLoad(&cache.stale)==0u {
        return;
    }
    if id.x==0u {
        atomicStore(&cache.end, 0u);
    }
    atomicStore(&grid[id.x], 0u);
    atomicStore(&grid[id.x+GRID], 0u);
}

fn hash(i: u32)->u32 {
    let a = i*2654435761u;
    return a^(a>>16u);
}

fn choose(i: u32, x: vec3f)->u32 {
    let list = neighborsOf(i, false);
    var best = NONE;
    var score = 1.32*u.settings.y;
    for (var k = 0u;k<list.length;k++) {
        let j = getNeighbor(i, k, list);
        if j<u.counts.y && hash(i)<hash(j) {
            let d = distance(x, food[j].x.xyz);
            if d<score && links[3u*i].j!=j+1u && links[3u*i+1u].j!=j+1u && links[3u*i+2u].j!=j+1u {
                best = j;
                score = d;
            }
        }
    }
    return best;
}
fn inPool(p: vec3f, level: f32)->bool {
    return p.z<level && dot(p.xy,p.xy)<0.072*0.072;
}

fn submerged(k: u32, a: vec3f, b: vec3f, level: f32)->bool {
    if !inPool(a,level) || !inPool(b,level) { return false; }
    // Both ends can be low while the span is draped over a raised spoon.
    for (var j=0u; j<5u; j++) {
        if !inPool(strands[k].x[j].xyz,level) { return false; }
    }
    return true;
}

// Use the last solved path. The current endpoints in history() are
// predictions and still await contact. Skip the gap in a torn strand.
fn throughIron(k:u32, a:vec3f, b:vec3f, broken:bool)->bool {
    var p = a;
    for (var j=0u; j<5u; j++) {
        let q = strands[k].x[j].xyz;
        if !(broken && j==2u) && crossesSkillet(p,q,0.) { return true; }
        p = q;
    }
    return crossesSkillet(p,b,0.);
}

// Links store other ID + 1 so a zeroed buffer is a valid empty graph.
@compute @workgroup_size(64)
fn history(@builtin(global_invocation_id) id: vec3u) {
    if id.x==0u {
        atomicStore(&cache.stale, 0u);
    }
    let i = id.x;
    if i>=u.counts.y {
        return;
    }
    let f = food[i];
    let dt = u.settings.z;
    let h = u.settings.y;
    var searched = false;
    for (var k = 3u*i;k<3u*i+3u;k++) {
        var l = links[k];
        if l.j==0u {
            if l.age<0. {
                links[k].age+=dt;
                continue;
            }
            if searched||u.material.z==0. {
                continue;
            }
            searched = true;
            let j = choose(i, f.x.xyz);
            if j==NONE {
                links[k].age = -0.016;
                continue;
            }
            l.j = j+1u;
            l.age = 0.;
            l.damage = 0.;
            l.activeTime = 0.;
            l.birth = max(distance(f.x.xyz, food[j].x.xyz), 0.7*h);
            l.rest = l.birth;
        }
        let j = l.j-1u;
        let g = food[j];
        let d = distance(f.x.xyz, g.x.xyz);
        if l.age<0.06 && d>1.45*h {
            links[k].j = 0u;
            continue;
        }
        l.age+=dt;
        l.multiplier = 0.;
        let tau = 0.42*exp((70.-f.v.w)*0.032);
        l.rest+=max(0., d-l.rest)*(1.-exp(-dt/tau));
        // Shear inside the bowl can stretch an ordinary elastic link without
        // drawing a free strand. Require one end to clear the surface band
        // before claiming either parcel. Spilled cheese can still stretch.
        let clear = poolHeight()+2.*h;
        if l.activeTime==0. && l.age>0.06 && d>2.2*h && min(f.wet.z, g.wet.z)<3.85 &&
            dot(f.v.xyz-g.v.xyz, safe(f.x.xyz-g.x.xyz))>0.008 &&
            !(inPool(f.x.xyz,clear) && inPool(g.x.xyz,clear)) &&
            !crossesSkillet(f.x.xyz,g.x.xyz,0.) {
            atomicMin(&grid[claim(i)], k+1u);
            atomicMin(&grid[claim(j)], k+1u);
        }
        if l.activeTime==0. && d>3.2*h {
            links[k].j = 0u;
            links[k].age = -0.16;
            continue;
        }
        if l.activeTime!=0. {
            // A held pull can relax as the rest length catches up. Keep a
            // slow creep rate even at rest. Very thin necks stay vulnerable
            // regardless of the rate of drawing. Damage never heals.
            let stretch = d/l.birth;
            let neck = h/l.birth;
            let elastic = max(0., d-l.rest)/max(d, l.birth);
            let draw = smoothstep(0.01, 0.33, elastic);
            let fragile = smoothstep(16., 31., stretch);
            let rate = mix(0.35, 1., max(draw, fragile));
            l.damage+=dt*max(0., stretch-6.)*0.063*neck*rate;
            if l.activeTime>0. && (l.damage>=1. || stretch>43.) {
                l.activeTime = -0.12;
                atomicAdd(&motor.broken, 1u);
            }
            // Leave half a spacing of hysteresis. A long strand laid back
            // into the pool can merge before its endpoints come together.
            let merged = l.activeTime>0.08 && (d<1.5*h ||
                (d<3.*h && min(f.wet.z, g.wet.z)>4.) ||
                submerged(k,f.x.xyz,g.x.xyz,clear-0.5*h));
            if (l.activeTime<0. && l.activeTime+dt>=0.) || merged ||
                throughIron(k,f.old.xyz,g.old.xyz,l.activeTime<0.) {
                // Claims are exclusive. Prevent another conversion at either endpoint
                // until this thread's mass has been credited back by debit().
                atomicStore(&grid[claim(i)], 0u);
                atomicStore(&grid[claim(j)], 0u);
                var left = vec4f(0.);
                var right = vec4f(0.);
                for (var a = 0u;a<5u;a++) {
                    let knot = strands[k].v[a]*0.12;
                    let w = f32(a+1u)/6.;
                    left+=knot*(1.-w);
                    right+=knot*w;
                }
                work[i].result = left;
                work[j].result = right;
                links[k].j = 0u;
                links[k].age = -0.12;
                links[k].activeTime = 0.;
                atomicAdd(&motor.returned, 1u);
                continue;
            }
            atomicStore(&grid[claim(i)], 0u);
            atomicStore(&grid[claim(j)], 0u);
            l.activeTime+=dt;
            for (var a = 0u;a<5u;a++) {
                let p = strands[k].x[a].xyz;
                let v = strands[k].v[a].xyz*exp(-5.*dt)-vec3f(0., 0., 9.81*dt);
                strands[k].v[a] = vec4f(p, strands[k].v[a].w);
                strands[k].x[a] = vec4f(p+dt*v, 0.);
            }
        }
        l.next = atomicExchange(&grid[adj(j)], k);
        links[k] = l;
    }
}

@compute @workgroup_size(64)
fn extract(@builtin(global_invocation_id) id: vec3u) {
    let k = id.x;
    if k>=3u*u.counts.y {
        return;
    }
    let i = k/3u;
    let l = links[k];
    if l.j==0u||atomicLoad(&grid[claim(i)])!=k+1u {
        return;
    }
    let j = l.j-1u;
    if atomicLoad(&grid[claim(j)])!=k+1u {
        return;
    }
    atomicStore(&grid[claim(i)], 0u);
    atomicStore(&grid[claim(j)], 0u);
    let f = food[i];
    let g = food[j];
    links[k].activeTime = u.settings.z;
    atomicAdd(&motor.spawned, 1u);
    // Equal mass knots at 1/6 ... 5/6 have centroid and mean velocity
    // identical to the two equal endpoint debits. v.xyz stores previous x during solve.
    for (var a = 0u;a<5u;a++) {
        let t = f32(a+1u)/6.;
        strands[k].x[a] = vec4f(mix(f.x.xyz, g.x.xyz, t), 0.);
        strands[k].v[a] = vec4f(mix(f.old.xyz, g.old.xyz, t), mix(f.v.w, g.v.w, t));
    }
}

// Neighbors in a Jacobi pass all respond to the same error. Apply a
// fraction of their summed correction so opposing contacts converge
// instead of reversing each substep. Keep both ends of a pair in sync.
const RELAX = 0.58;

// Several simultaneous contacts can reverse a tiny overlap on every
// projection. Soften only the first 3% of a spacing. Beyond that band
// each additional unit of overlap still gets the full response.
fn contactResponse(overlap: f32)->f32 {
    return overlap-0.45*min(overlap, 0.03*u.settings.y);
}

// Pressure pushes are expressed in parcel spacings. A longer prediction
// step or finer spacing needs more headroom to undo the same gravitational
// acceleration (displacement scales as dt²). Keep the small-error gain fixed.
fn pressureScale()->f32 {
    let dt = u.settings.z*240.;
    return clamp(dt*dt*(0.003/u.settings.y), 1., 1.8);
}

fn weight(d: f32)->f32 {
    let q = max(1.-d*d, 0.);
    return q*q*q;
}

fn region(x: vec3f)->vec3i {
    return clamp(cell(x), vec3i(0), vec3i(31));
}

@compute @workgroup_size(64)
fn density(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i>=u.counts.x {
        return;
    }
    let f = food[i];
    let x = f.x.xyz;
    let h = u.settings.y;
    if i==0u {
        atomicStore(&cache.stale, 0u);
    }
    var rho = fraction(i);
    var contacts = 0.;
    if i<u.counts.y {
        let list = neighborsOf(i, false);
        let kernels = cornCount(list);
        for (var k = 0u;k<kernels;k++) {
            let g = food[cornNeighbor(i, k, list)].x;
            rho+=1.05*weight(max(distance(x, g.xyz)-g.w, 0.)/(1.5*h));
        }
        for (var k = 0u;k<list.length-kernels;k++) {
            let j = fluidNeighbor(i, k, list);
            if list.overflow && i==j { continue; }
            let v = x-food[j].x.xyz;
            let w = max(0., 1.-dot(v, v)/(4.*h*h));
            rho+=fraction(j)*w*w*w;
        }
    }
    var edge = atomicLoad(&grid[adj(i)]);
    while edge!=NONE {
        contacts+=1.;
        edge = links[edge].next;
    }
    if i<u.counts.y {
        for (var k = 3u*i;k<3u*i+3u;k++) {
            contacts+=select(0., 1., links[k].j!=0u);
        }
    }
    let error = rho/5.1-1.;
    // The 60 Hz presets update pressure several times per tick. Short
    // substeps in the finer bowl can release stored pressure sooner.
    let fine = clamp((0.003-h)*1000.,0.,1.);
    let carry = select(0.90, 0.86-0.08*fine, u.settings.z<=1./240.);
    var gain = vec2f(0.80, carry);
    if u.counts.z==1u {
        // At 400 Hz all three projections read the previous tick's
        // multiplier. Retaining too much feeds a vertical pressure wave
        // after a deep stir. Use more of the current density at 2 mm
        // to support the load without overcorrecting coarser parcels.
        gain = vec2f(mix(0.80, 0.92, fine), 0.70);
        // At 1 kHz only one projection precedes the velocity update.
        if tickSeconds()<0.002 {
            gain = mix(vec2f(0.32,0.72),vec2f(0.50,0.70),fine);
        }
    }
    let lambda = clamp(gain.x*error+gain.y*f.wet.y, 0., 0.24*pressureScale());
    work[i].pressure = vec4f(max(error, 0.), contacts, rho, lambda);
}

@compute @workgroup_size(64)
fn tension(@builtin(global_invocation_id) id: vec3u) {
    let k = id.x;
    if k>=3u*u.counts.y {
        return;
    }
    let l = links[k];
    if l.j==0u {
        return;
    }
    let i = k/3u;
    let j = l.j-1u;
    let a = food[i].x.xyz;
    let b = food[j].x.xyz;
    let d = distance(a, b);
    let dt = u.settings.z;
    let h = u.settings.y;
    let ratio = max(d/l.birth, 1.);
    let area = h*h/max(3., 0.5*(work[i].pressure.y+work[j].pressure.y));
    let stiffness = u.material.z*360.*area/l.birth/ratio;
    let alpha = (1000.*h*h*h)/max(1e-10, stiffness*dt*dt);
    let c = max(0., d-l.rest)*min(l.age/0.06, 1.);
    let dl = max(-l.multiplier, (c-alpha*l.multiplier)/(1./fraction(i)+1./fraction(j)+alpha))*0.5;
    links[k].multiplier+=dl;
    // Extensional drag acts on the draw rate of mature connections.
    // Limit its work on a single link and taper it on a thin neck.
    let draw = d-distance(food[i].old.xyz, food[j].old.xyz);
    let drag = 0.24*u.material.x*min(l.age/0.06, 1.)/max(1., 0.5*ratio);
    let viscous = RELAX*drag*clamp(draw, 0., 0.24*h);
    links[k].correction = vec4f(safe(b-a)*select(dl+viscous, 0., l.activeTime<0.), 0.);
    if l.activeTime==0. {
        return;
    }
    var nodes: array<vec3f, 7>;
    nodes[0] = a;
    nodes[6] = b;
    for (var s = 1u;s<=5u;s++) {
        nodes[s] = strands[k].x[s-1u].xyz;
    }
    let rest = max(l.rest, d)*0.17;
    let radius = strandRadius(d);
    for (var sweep = 0u;sweep<3u;sweep++) {
        for (var m = 0u;m<6u;m++) {
            let s = select(m, 5u-m, sweep==1u);
            if l.activeTime<0. && s==2u {
                continue;
            }
            let v = nodes[s+1u]-nodes[s];
            let delta = safe(v)*max(0., length(v)-select(rest, 0.0003, l.activeTime<0.));
            if s>0u {
                nodes[s]+=delta*select(0.5, 1., s==5u);
            }
            if s<5u {
                nodes[s+1u]-=delta*select(0.5, 1., s==0u);
            }
        }
    }
    for (var s = 1u;s<=5u;s++) {
        var x = nodes[s];
        let old = strands[k].v[s-1u].xyz;
        x = foodBoundary(x+spoon(x, old, radius).xyz, old, radius);
        let radiusWithSkin = vec3f(radius+0.00355+0.5*PAD);
        let lo = region(x-radiusWithSkin);
        let hi = region(x+radiusWithSkin);
        for (var z = lo.z;z<=hi.z;z++) {
            for (var y = lo.y;y<=hi.y;y++) {
                for (var a = lo.x;a<=hi.x;a++) {
                    let range = cache.ranges[index(vec3i(a, y, z))];
                    for (var b = range.x;b<range.z;b++) {
                        let other = cache.data[packed(b)+3u];
                        let diff = x-food[other].x.xyz;
                        x+=safe(diff)*max(0., radius+food[other].x.w-length(diff));
                    }
                }
            }
        }
        // A corn contact can push a previously clear knot into the iron.
        strands[k].x[s-1u] = vec4f(foodBoundary(x,old,radius), radius);
    }
}

fn same(i: u32, j: u32)->bool {
    return i==j || (i>=u.counts.y && j>=u.counts.y && (i-u.counts.y)/2u==(j-u.counts.y)/2u);
}

// Corn proxies have much longer neighbor lists than fluid parcels.
// Keep a single lane per parcel, but divide each proxy query between
// PROXY_LANES workers and reduce its contributions in workgroup memory.
var<workgroup> partial: array<vec4f, 64>;

// Adjacent lanes look up the same neighbor slot on adjacent proxies.
// The first row reduces the strided results into one value per proxy.
const PROXIES_PER_GROUP = 64u/PROXY_LANES;
fn proxyIndex(groupOffset: u32, lane: u32)->u32 {
    return u.counts.y+groupOffset*PROXIES_PER_GROUP+lane%PROXIES_PER_GROUP;
}

fn forces(i: u32, lane: u32, step: u32)->vec4f {
    let f = food[i];
    let x = f.x.xyz;
    let h = u.settings.y;
    let limit = pressureScale();
    var delta = vec3f(0.);
    var maxPen = 0.;
    let list = neighborsOf(i, false);
    let singleStep = u.counts.z==1u;
    let rigid = select(list.length, cornCount(list), i<u.counts.y);
    for (var k = lane;k<rigid;k+=step) {
        var j = 0u;
        if i<u.counts.y {
            j = cornNeighbor(i, k, list);
        } else {
            j = getNeighbor(i, k, list);
            if list.overflow && same(i, j) { continue; }
        }
        let g = food[j];
        let diff = x-g.x.xyz;
        let d = length(diff);
        let n = diff/max(d, 1e-8);
        let share = mass(j)/(mass(i)+mass(j));
        let gap = d-f.x.w-g.x.w;
        let relative = (x-f.old.xyz)-(g.x.xyz-g.old.xyz);
        maxPen = max(maxPen, -gap);
        let prior = f.x.w+g.x.w-distance(f.old.xyz, g.old.xyz);
        // Don't add a second separating impulse for a shallow resting
        // contact. The current overlap still contributes below.
        let bias = clamp((prior-0.015*h)*0.80, 0., 0.12*h);
        let overlap = max(0., bias-gap);
        var correction = 0.94*select(overlap, contactResponse(overlap), singleStep);
        if min(i, j)<u.counts.y {
            let depth = max(d-max(f.x.w, g.x.w), 0.)/(1.5*h);
            correction+=h*min(0.32*limit, 1.8*work[min(i, j)].pressure.w)*weight(depth);
        }
        let opening = dot(n, relative);
        if gap<0. {
            let slip = relative-n*opening;
            delta-=share*safe(slip)*min(-0.24*gap, 0.35*length(slip));
        }
        if min(i, j)<u.counts.y && gap<0.64*h {
            // A wet kernel and a cheese parcel resist sliding and
            // separation through their shared film. Allow approach
            // and fade the attraction to zero at hard contact.
            let film = u.material.y*(1.-smoothstep(0., 0.64*h, gap));
            let slip = relative-n*min(0., opening);
            let drag = min(0.24, 0.05*h/max(length(slip), 1e-7));
            delta-=share*min(film*u.material.x, 1.)*drag*slip;
            correction-=film*clamp(0.36*gap, 0., 0.036*h);
        }
        delta+=n*share*correction;
    }
    for (var k = 0u;k<list.length-rigid;k++) {
        let j = fluidNeighbor(i, k, list);
        if list.overflow && i==j { continue; }
        let g = food[j];
        let diff = x-g.x.xyz;
        let d = length(diff);
        let n = diff/max(d, 1e-8);
        let share = mass(j)/(mass(i)+mass(j));
        let gap = d-f.x.w-g.x.w;
        let relative = (x-f.old.xyz)-(g.x.xyz-g.old.xyz);
        // A parcel squeezed between several neighbors can reverse
        // direction each tick. Relax repulsion on single-substep clocks.
        var correction = select(0.94,0.62,singleStep)*contactResponse(max(0., -gap));
        let w = d/(2.*h);
        let pressure = work[i].pressure.w+work[j].pressure.w;
        // Damp relative motion before it feeds the next density estimate.
        delta-=share*u.material.x*0.25*weight(w)*relative;
        correction+=h*min(0.60*limit, 2.2*pressure)*w*pow(max(0., 1.-w*w), 2.);
        correction-=h*0.0045*u.material.w*max(0., 1.-abs(w-0.64)*4.);
        delta+=n*share*correction;
    }
    delta*=RELAX;
    // Tensile links already relax the multiplier and drag in tension().
    if i<u.counts.y {
        for (var k = 3u*i;k<3u*i+3u;k++) {
            if links[k].j!=0u {
                delta+=links[k].correction.xyz/fraction(i);
            }
        }
        var edge = atomicLoad(&grid[adj(i)]);
        while edge!=NONE {
            delta-=links[edge].correction.xyz/fraction(i);
            edge = links[edge].next;
        }
    }
    return vec4f(delta, maxPen);
}

fn mobility(i: u32, n: vec3f)->f32 {
    if i<u.counts.y {
        return 1.;
    }
    let mate = u.counts.y+((i-u.counts.y)^1u);
    let a = dot(n, safe(food[i].x.xyz-food[mate].x.xyz));
    return 1.-0.5*a*a;
}
// Solve the residual rigid contacts separately from tensile and density
// corrections. Only the full material passes apply wetting and friction.
fn contacts(i: u32, lane: u32, step: u32)->vec4f {
    let f = food[i].x;
    var shift = vec3f(0.);
    var penetration = 0.;
    let list = neighborsOf(i, true);
    for (var k = lane;k<list.length;k+=step) {
        let j = getNeighbor(i, k, list);
        if list.overflow && same(i, j) {
            continue;
        }
        if max(i, j)<u.counts.y {
            continue;
        }
        let g = food[j].x;
        let v = f.xyz-g.xyz;
        let d = length(v);
        let overlap = f.w+g.w-d;
        if overlap>0. {
            let n = v/max(d, 1e-8);
            let share = mass(j)/(mass(i)+mass(j));
            // Axis projection transfers half of the axial response to the
            // partner proxy. Account for this in the effective normal mass.
            let left = mobility(i, n)-select(0., n.z*n.z*0.85, f.z<f.w+0.00005 && n.z<0.);
            let right = mobility(j, n)-select(0., n.z*n.z*0.85, g.z<g.w+0.00005 && n.z>0.);
            let inv = max(0.44, share*left+(1.-share)*right);
            // In the 400 Hz solve, a parcel pinned to the floor can get
            // four simultaneous corrections from the lobes of two kernels.
            // Relax both sides of each mixed pair until the parcel lifts.
            let floorGap = select(g.z-g.w, f.z-f.w, i<u.counts.y);
            let pinned = min(i,j)<u.counts.y && u.counts.z==1u && tickSeconds()>=0.002;
            let relax = select(1., mix(0.55,1.,smoothstep(0.,0.0002,floorGap)), pinned);
            shift+=n*(share*contactResponse(overlap)*relax/inv);
            penetration = max(penetration, overlap);
        }
    }
    return vec4f(shift*0.93, penetration);
}

fn contribution(i: u32, lane: u32, step: u32, wet: bool)->vec4f {
    if wet { return forces(i, lane, step); }
    return contacts(i, lane, step);
}

fn sumForces(group: u32, lane: u32, wet: bool) {
    let base = (u.counts.y+63u)/64u;
    if group<base {
        let i = 64u*group+lane;
        if i<u.counts.y {
            work[i].delta = contribution(i, 0u, 1u, wet);
        }
        return;
    }
    let i = proxyIndex(group-base, lane);
    if i<u.counts.x {
        partial[lane] = contribution(i, lane/PROXIES_PER_GROUP, PROXY_LANES, wet);
    }
    workgroupBarrier();
    if lane<PROXIES_PER_GROUP && i<u.counts.x {
        var sum = partial[lane];
        for (var t = lane+PROXIES_PER_GROUP;t<64u;t+=PROXIES_PER_GROUP) {
            sum = vec4f(sum.xyz+partial[t].xyz, max(sum.w, partial[t].w));
        }
        work[i].delta = sum;
    }
}

@compute @workgroup_size(64)
fn solve(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    sumForces(group.x, lane, true);
}

@compute @workgroup_size(64)
fn contact(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    if group.x==0u && lane==0u { atomicStore(&cache.stale, 0u); }
    sumForces(group.x, lane, false);
}

fn project(i: u32, wet: bool)->vec3f {
    let f = food[i];
    if u.counts.w!=0u {
        let phase = motor.stats.x%6.5;
        let stretch = clamp(min(phase-0.4, 6.-phase)*0.018, 0., 0.045);
        return vec3f((f32(i)-8.)*u.settings.y+select(-stretch, stretch, i>=8u), 0., 0.075);
    }
    var x = f.x.xyz+work[i].delta.xyz;
    let s = spoonContact(x, f.old.xyz, f.x.w);
    var force = -min(s.w,0.)*s.xyz;
    // A discontinuous pointer jump can put the steel through a kernel.
    // Resolve deep overlap over several contact projections instead of
    // giving the kernel the full displacement as velocity in a single pass.
    let maxPush = 0.00015;
    if u.disabled.w!=0u && s.w < -maxPush {
        force *= maxPush / -s.w;
    }
    if wet && i<u.counts.y && s.w<0.00095 && u.material.y>0. {
        let rot = basis(motor.pose.w, motor.angles.x);
        let before = basis(motor.prior.w, motor.angles.y);
        let anchor = motor.pose.xyz+rot*transpose(before)*(f.old.xyz-motor.prior.xyz);
        // The cheese can creep along the steel without losing normal
        // adhesion. Resist shear relative to the moving contact point.
        let drag = anchor-x;
        let slip = drag-s.xyz*dot(drag,s.xyz);
        let coat = 1.-smoothstep(0.00015, 0.00095, s.w);
        // Short substeps have fewer material passes to transmit the same load.
        let dt = u.settings.z;
        let slow = smoothstep(0.001,0.004,dt);
        let grip = mix(0.32,0.02,slow)+0.60*u.material.x;
        force+=safe(slip)*min(length(slip)*grip, 0.00040*u.material.y)*coat;
        // A thin wet bridge can support its own weight. Taper its pull
        // to zero on separation and never pull through the surface.
        let pull = min(max(s.w,0.)*0.72,mix(21.,4.5,slow)*dt*dt*u.material.y);
        force-=s.xyz*(pull*coat);
    }
    x+=force;
    let impulse = mass(i)*force/(u.settings.z*u.settings.z);
    work[i].reaction-=vec4f(impulse, dot(cross(x-motor.pose.xyz, impulse), basis(motor.pose.w, motor.angles.x)[0]));
    let wall = foodBoundary(x, f.old.xyz, f.x.w)-x;
    if wet && motor.pose.z<0.035 {
        // A contact correction can wedge a kernel under the spoon even
        // after predict(). Yield fully to the part the skillet blocks,
        // and more gradually to a jam against other food.
        let normal = s.xyz;
        let pressure = max(0., -s.w-0.00015);
        let jam = min(pressure, work[i].delta.w);
        let pinch = min(pressure, max(0., -dot(wall, normal)));
        // A jam in the cheese can switch sides each substep. Reduce its
        // feedback while keeping dry kernels and the skillet stop firm.
        let yieldFactor = select(0.4, 0.18, u.counts.y>0u);
        work[i].result = vec4f(-normal*max(pinch, yieldFactor*jam), max(pinch, jam));
    }
    let n = safe(wall);
    let motion = x-f.old.xyz;
    let slip = motion-dot(motion, n)*n;
    return x+wall-safe(slip)*min(select(0., 0.22, wet)*length(wall), length(slip));
}

@compute @workgroup_size(64)
fn apply(@builtin(global_invocation_id) id: vec3u) {
    moveBody(id.x, true);
}

@compute @workgroup_size(64)
fn polish(@builtin(global_invocation_id) id: vec3u) {
    moveBody(id.x, false);
}

fn moveBody(i: u32, wet: bool) {
    if i>=u.counts.x {
        return;
    }
    if i<u.counts.y {
        let x = project(i, wet);
        markMoved(i, x);
        food[i].x = vec4f(x, food[i].x.w);
    }
    else if (i-u.counts.y)%2u==0u {
        let a = project(i, wet);
        let b = project(i+1u, wet);
        let axis = safe(b-a)*0.00155;
        markMoved(i, 0.5*(a+b)-axis);
        markMoved(i+1u, 0.5*(a+b)+axis);
        food[i].x = vec4f(0.5*(a+b)-axis, food[i].x.w);
        food[i+1u].x = vec4f(0.5*(a+b)+axis, food[i+1u].x.w);
    }
}

// Use the same mixed dispatch as the pressure and contact passes.
// Reduce velocity, heat and the two least-squares roll terms before
// doing any per-particle boundary, cooling or telemetry work.
var<workgroup> exchangeTerms: array<vec4f, 64>;

@compute @workgroup_size(64)
fn velocity(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let base = (u.counts.y+63u)/64u;
    let proxy = group.x>=base;
    var i = group.x*64u+lane;
    if proxy {
        i = proxyIndex(group.x-base, lane);
    }
    let valid = i < select(u.counts.y, u.counts.x, proxy);
    // Mask the final partial workgroup without diverging at the barrier.
    i = min(i, u.counts.x-1u);
    let dt = u.settings.z;
    let f = food[i];
    let x = f.x.xyz;
    let v = (x-f.old.xyz)/dt;
    var dv = vec3f(0.);
    var heat = 0.;
    var total = 0.;
    var axle = vec3f(0.);
    var roll = vec2f(0.);
    if i>=u.counts.y {
        let first = i-((i-u.counts.y)&1u);
        axle = safe(food[first+1u].x.xyz-food[first].x.xyz);
    }
    let list = neighborsOf(i, false);
    let first = select(0u, lane/PROXIES_PER_GROUP, proxy);
    let step = select(1u, PROXY_LANES, proxy);
    for (var k = first;k<list.length;k+=step) {
        let j = getNeighbor(i, k, list);
        if list.overflow && same(i, j) {
            continue;
        }
        let g = food[j];
        let gap = distance(x, g.x.xyz)-f.x.w-g.x.w;
        let w = clamp(1.-gap/u.settings.y, 0., 1.);
        let rel = (g.x.xyz-g.old.xyz)/dt-v;
        let share = mass(j)/(mass(i)+mass(j));
        let coeff = select(0.12, u.material.x*exp((70.-f.v.w)*0.016), min(i, j)<u.counts.y);
        dv+=share*w*rel*coeff;
        total+=share*w;
        heat+=w*share*(g.v.w-f.v.w);
        if i>=u.counts.y && gap<0.0004 {
            let tangent = cross(axle, safe(g.x.xyz-x));
            let load = clamp(1.-gap/0.0004, 0., 1.);
            roll+=load*vec2f(dot(tangent, rel), dot(tangent, tangent));
        }
    }
    if proxy {
        partial[lane] = vec4f(dv, total);
        exchangeTerms[lane] = vec4f(roll, heat, 0.);
        workgroupBarrier();
        if lane>=PROXIES_PER_GROUP { return; }
        for (var t = lane+PROXIES_PER_GROUP;t<64u;t+=PROXIES_PER_GROUP) {
            dv+=partial[t].xyz;
            total+=partial[t].w;
            heat+=exchangeTerms[t].z;
            roll+=exchangeTerms[t].xy;
        }
    }
    if !valid { return; }
    if i<u.counts.y {
        for (var k = i*3u;k<i*3u+3u;k++) {
            if links[k].activeTime>0. {
                let d = distance(food[i].x.xyz, food[links[k].j-1u].x.xyz);
                atomicMax(&motor.span, bitcast<u32>(d));
                if d>=0.03 {
                    atomicAdd(&motor.longStrands, 1u);
                }
            }
        }
    }
    let touch = spoon(x, f.old.xyz, f.x.w).w<0.0005;
    let skillet = distance(x, boundary(x, f.x.w+0.0003))>0.;
    let exchange = vec2f(select(0., 0.08*(f.v.w-motor.report.x), touch), select(0., 0.035*(f.v.w-motor.report.y), skillet));
    work[i].delta = vec4f(exchange*mass(i)*3300., 0., work[i].delta.w);
    let exposed = 1.-min(1., work[i].pressure.z/5.);
    let cooling = (f.v.w-22.)*(0.001+0.004*exposed)+exchange.x+exchange.y;
    let temp = f.v.w+u.settings.w*dt*(0.04*heat-cooling);
    if i>=u.counts.y {
        let toWall = x-boundary(x, f.x.w+0.00015);
        let t = cross(axle, safe(toWall));
        roll+=vec2f(-dot(t, v), dot(t, t));
        let onTool = spoon(x, f.old.xyz, f.x.w+0.00015);
        let grip = cross(axle, -safe(onTool.xyz));
        let before = transpose(basis(motor.prior.w, motor.angles.y))*(f.old.xyz-motor.prior.xyz);
        let dvTool = (tool(before)-x)/dt;
        roll+=vec2f(dot(grip, dvTool), dot(grip, grip));
        // Density scratch is dead after the solve. Both proxies contribute
        // a least-squares estimate of axial rolling speed.
        work[i].pressure = vec4f(roll, 0., 0.);
    }
    work[i].result = vec4f((v+dv/max(1., 1.5*total))*exp(-dt*0.85), temp);
}
// Each proxy pair owns one transported transverse axis plus spin.
// Only the first lane commits this pair. These do not change proxy geometry.
fn rollKernel(i: u32) {
    let axis = safe(food[i+1u].x.xyz-food[i].x.xyz);
    let previous = safe(food[i+1u].old.xyz-food[i].old.xyz);
    let v = cross(previous, axis);
    let transverse = kernelSide(previous, food[i].wet.xyz);
    let carried = transverse+cross(v, transverse)+cross(v, cross(v, transverse))/max(1.+dot(previous, axis), 0.00001);
    let side = kernelSide(axis, carried);
    let contacts = work[i].pressure+work[i+1u].pressure;
    let dt = u.settings.z;
    let targetSpin = contacts.x/(food[i].x.w*max(contacts.y, 0.5));
    let spin = mix(food[i+1u].wet.x*exp(-1.6*dt), targetSpin, 1.-exp(-dt*24.*min(contacts.y, 4.)));
    let angle = spin*dt;
    let up = side*cos(angle)+cross(axis, side)*sin(angle);
    food[i].wet = vec4f(up, work[i].delta.w);
    food[i+1u].wet = vec4f(spin, 0., 0., work[i+1u].delta.w);
}

@compute @workgroup_size(64)
fn commit(@builtin(global_invocation_id) id: vec3u) {
    if id.x==0u {
        atomicStore(&cache.stale, 0u);
    }
    let i = id.x;
    if i>=u.counts.x {
        return;
    }
    let v = work[i].result;
    if !(length(v.xyz)<6.) || !(abs(v.w)<150.) || !(length(food[i].x.xyz)<10.) {
        atomicMax(&motor.invalid, i+1u);
    }
    food[i].v = v;
    if i>=u.counts.y {
        if (i-u.counts.y)%2u==0u {
            rollKernel(i);
        }
    }
    else {
        food[i].wet = vec4f(work[i].pressure.xwz, work[i].delta.w);
        for (var k = i*3u;k<i*3u+3u;k++) {
            if links[k].activeTime!=0. {
                for (var a = 0u;a<5u;a++) {
                    let p = strands[k].v[a];
                    let speed = (strands[k].x[a].xyz-p.xyz)/u.settings.z;
                    if !(length(speed)<100.) {
                        atomicMax(&motor.invalid, i+1u);
                    }
                    strands[k].v[a] = vec4f(speed, p.w);
                }
            }
        }
    }
}
var<workgroup> loads: array<vec4f, 64>;
var<workgroup> flux: array<vec2f, 64>;

fn sumLoad(t:u32, start:u32, end:u32, step:u32) {
    var load = vec4f(0.);
    var heat = vec2f(0.);
    for (var i = start;i<end;i+=step) {
        load+=work[i].reaction;
        heat+=work[i].delta.xy;
    }
    loads[t] = load;
    flux[t] = heat;
    for (var stride = 32u;stride>0u;stride/=2u) {
        workgroupBarrier();
        if t<stride {
            loads[t]+=loads[t+stride];
            flux[t]+=flux[t+stride];
        }
    }
}

@compute @workgroup_size(64)
fn loadTiles(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) t:u32) {
    let base = group.x*TILE;
    sumLoad(t,base+t,min(base+TILE,u.counts.x),64u);
    if t==0u {
        work[base].reaction = loads[0];
        work[base].delta = vec4f(flux[0],0.,0.);
    }
}

@compute @workgroup_size(64)
fn reaction(@builtin(local_invocation_index) t:u32) {
    sumLoad(t,t*TILE,u.counts.x,64u*TILE);
    if t==0u {
        motor.load = loads[0]/vec4f(0.13, 0.13, 0.13, 0.00032);
        let temp = motor.report.xy;
        motor.report = vec4f(temp+u.settings.z*u.settings.w*(flux[0]/vec2f(38., 460.)-0.002*(temp-vec2f(22.))), 0., 0.);
    }
}
// Fractional coverage of a sub-grid optical film, in the rotating material
// frame. Bulk mass and thread debits remain entirely with the parcels.
@group(0) @binding(8) var<storage, read_write> coating: array<Film>;

// Integrate nearby cheese over six directions in the rolling kernel frame.
// Partition by the nearest proxy so a parcel in both lists is counted once.
// Only the short-lived contact shape is reconstructed in screen space.
// Each half-wave walks one of the two lists once. Accumulate all
// six lobes together, then let six lanes update the directional film.
var<workgroup> facingPlus: array<vec3f,64>;
var<workgroup> facingMinus: array<vec3f,64>;
@compute @workgroup_size(64)
fn wetKernel(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let body = group.x;
    let first = u.counts.y+2u*body;
    let wetting = clamp(u.material.y, 0., 2.);
    let frame = kernelFrame(first);
    let center = 0.5*(food[first].x.xyz+food[first+1u].x.xyz);
    let h = u.settings.y;
    let side = lane/32u;
    let i = first+side;
    let list = neighborsOf(i, false);
    var plus = vec3f(0.);
    var minus = vec3f(0.);
    for (var k = lane%32u;k<list.length;k+=32u) {
        let j = getNeighbor(i, k, list);
        if j>=u.counts.y { continue; }
        let x = food[j].x.xyz;
        let offset = x-center;
        if (dot(offset, frame[0])>=0.)!=(side==1u) { continue; }
        let gap = distance(x, food[i].x.xyz)-food[i].x.w;
        let facing = transpose(frame)*safe(offset);
        let w = smoothstep(vec3f(0.60),vec3f(1.),abs(facing));
        let weight = w*w*(1.-smoothstep(0.38*h, 1.05*h, gap))*fraction(j);
        plus+=select(vec3f(0.),weight,facing>vec3f(0.));
        minus+=select(vec3f(0.),weight,facing<vec3f(0.));
    }
    facingPlus[lane] = plus;
    facingMinus[lane] = minus;
    for(var stride=32u;stride>0u;stride/=2u) {
        workgroupBarrier();
        if lane<stride {
            facingPlus[lane]+=facingPlus[lane+stride];
            facingMinus[lane]+=facingMinus[lane+stride];
        }
    }
    workgroupBarrier();
    if lane>=6u || atomicLoad(&motor.invalid)!=0u { return; }
    if lane==0u {
        coating[body].meshValid = select(0., 1., u.display.w>=2u && wetting>0.);
    }
    if wetting==0. {
        coating[body].lobes[lane] = 0.;
        return;
    }
    let axis = select(frame[0], select(frame[1], frame[2], lane>=4u), lane>=2u);
    let direction = axis*select(1., -1., lane%2u!=0u);
    let load = select(facingPlus[0],facingMinus[0],lane%2u!=0u)[lane/2u];
    let hot = smoothstep(38.,70.,food[first].v.w);
    let drain = mix(0.003, 0.016, hot)*(1.+0.35*direction.z);
    // The original pickup and retention factors describe 1/60 second.
    let scale = tickSeconds()*60.;
    let retained = coating[body].lobes[lane]*pow(1.-drain,scale);
    let pickup = 1.-exp(-scale*0.19*wetting*load*(h/0.003)*(h/0.003));
    coating[body].lobes[lane] = clamp(mix(retained, 1., pickup), 0., 1.);
}

const SITES_PER_LANE = (FILM_SITES+63u)/64u;
var<workgroup> previousFilm: array<f32, FILM_SITES>;
var<workgroup> height: array<f32, FILM_SITES>;
// Capillary spreading along the surface and preferential flow downhill.
// Use the old map at both ends so the result is independent of lane order.
fn spread(i: u32, j: u32)->f32 {
    let slope = clamp((height[j]-height[i])/0.0014, -1., 1.);
    let a = previousFilm[i];
    let b = previousFilm[j];
    return 0.033*(b-a)+0.037*slope*select(a, b, slope>0.);
}

@compute @workgroup_size(64)
fn coat(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let body = group.x;
    let first = u.counts.y+2u*body;
    let frame = kernelFrame(first);
    let center = 0.5*(food[first].x.xyz+food[first+1u].x.xyz);
    var skin: array<Skin, SITES_PER_LANE>;
    for (var i = lane;i<FILM_SITES;i+=64u) {
        let s = kernelSkin(body, i);
        skin[i/64u] = s;
        previousFilm[i] = select(filmCoverage(s.normal, coating[body].lobes),
            coating[body].mesh[i], coating[body].meshValid>0.);
        height[i] = (frame*s.offset).z;
    }
    workgroupBarrier();
    if atomicLoad(&motor.invalid)!=0u {
        return;
    }
    let wetting = clamp(u.material.y, 0., 2.);
    let hot = smoothstep(38., 70., food[first].v.w);
    for (var i = lane;i<FILM_SITES;i+=64u) {
        if wetting==0. || u.counts.y==0u {
            coating[body].mesh[i] = 0.;
            continue;
        }
        let s = skin[i/64u];
        let p = center+frame*s.offset;
        // Query the closer proxy's neighbor list at the shaped skin.
        let half = first+select(0u, 1u, s.offset.x>=0.);
        let list = neighborsOf(half, false);
        let h = u.settings.y;
        var load = 0.;
        for (var k = 0u;k<list.length;k++) {
            let j = getNeighbor(half, k, list);
            if j<u.counts.y {
                let d = food[j].x.xyz-p;
                let w = max(0., 1.-dot(d, d)/(1.40*h*h));
                load+=w*w*food[j].old.w;
            }
        }
        let ring = ringOf(i);
        let a = sectorOf(i);
        var flux = 0.;
        if ring==0u || ring==RINGS {
            let adjacent = select(1u, RINGS-1u, ring==RINGS);
            for (var k = 0u;k<SECTORS;k++) {
                flux+=4./f32(SECTORS)*spread(i, site(adjacent, k));
            }
        }
        else {
            flux = spread(i, site(ring-1u, a))+spread(i, site(ring+1u, a))+
                   spread(i, site(ring, a+SECTORS-1u))+spread(i, site(ring, a+1u));
        }
        let scale = tickSeconds()*60.;
        let film = previousFilm[i]+scale*flux*mix(0.34, 1., hot);
        let retained = film*pow(1.-mix(0.002, 0.010, hot)*(1.-0.7*s.crease),scale);
        let pickup = 1.-exp(-scale*0.49*load*wetting);
        coating[body].mesh[i] = clamp(mix(retained, 1., pickup), 0., 1.);
    }
}
