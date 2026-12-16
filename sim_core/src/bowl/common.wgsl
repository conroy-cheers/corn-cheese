struct Params { counts:vec4u, goal:vec4f, settings:vec4f, material:vec4f, display:vec4u, disabled:vec4u, timing:vec4f, grip:vec4f }

struct Parcel { x:vec4f, old:vec4f, v:vec4f, wet:vec4f }

struct Link {
    j: u32, next: u32, rest: f32, age: f32,
    multiplier: f32, damage: f32, activeTime: f32, birth: f32,
    correction: vec4f,
}

struct Thread { x:array<vec4f,5>, v:array<vec4f,5> }

struct Motor {
    pose: vec4f, prior: vec4f, speed: vec4f, angles: vec4f, load: vec4f, stats: vec2f, span: atomic<u32>, longStrands: atomic<u32>,
    spawned: atomic<u32>, broken: atomic<u32>, returned: atomic<u32>, invalid: atomic<u32>,
    report: vec4f
}
@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var<storage, read_write> food: array<Parcel>;
@group(0) @binding(3) var<storage, read_write> links: array<Link>;
@group(0) @binding(4) var<storage, read_write> strands: array<Thread>;
@group(0) @binding(5) var<storage, read_write> motor: Motor;
const PI = 3.14159265;
const size = vec2f(0.018, 0.026);

// Estimate the pool height from the fill and the usable bowl radius above
// the fillet. A kernel proxy displaces its effective mass at bulk density.
// This must also work on physics ticks with no surface reconstruction.
fn poolHeight()->f32 {
    let h = u.settings.y;
    let liquid = f32(u.counts.y)*h*h*h;
    let corn = f32(u.counts.x-u.counts.y)*0.00018/1000.;
    return (liquid+corn)/(PI*0.067*0.067);
}

// Variable frames have different numbers of solver steps. Use the
// presentation sequence for motion, even when the last step size changed.
fn frameIndex()->f32 {
    return select(motor.stats.y/f32(u.counts.z),u.timing.x,u.timing.x>0.);
}

fn tickSeconds()->f32 {
    return u.settings.z*f32(u.counts.z);
}

fn safe(v: vec3f)->vec3f {
    return v*inverseSqrt(max(dot(v, v), 1e-18));
}

fn basis(p: f32, y: f32)->mat3x3f {
    let a = vec3f(cos(y), sin(y), 0.);
    let b = vec3f(-a.y, a.x, 0.);
    return mat3x3f(a, b*cos(p)+vec3f(0., 0., sin(p)), vec3f(0., 0., cos(p))-b*sin(p));
}

fn bowl(r: f32, a: f32)->vec3f {
    return vec3f(size*vec2f(cos(a), sin(a))*r, 0.010*r*r);
}

fn stem(t: f32)->vec3f {
    return vec3f(0., -0.026-0.088*t, 0.010+0.064*t);
}

fn tool(p: vec3f)->vec3f {
    return motor.pose.xyz+basis(motor.pose.w, motor.angles.x)*p;
}

fn strandRadius(length: f32)->f32 {
    return sqrt(0.60*u.settings.y*u.settings.y*u.settings.y/(PI*max(length, 0.002)));
}

// Which side of the iron's mid-surface? A puddle on the cork can sit
// well inside the rim radius, underneath the curved part of the wall.
fn insideSkillet(p:vec3f)->bool {
    let foot = vec2f(max(length(p.xy)-0.053,0.), min(p.z-0.017,0.));
    return dot(foot,foot)<0.019*0.019;
}

// Clip the segment to the part below the lip before comparing sides.
// A strand can drape over the rim even with both ends down on the food.
fn crossesSkillet(a:vec3f,b:vec3f,clearance:f32)->bool {
    let top = SKILLET_RIM+clearance;
    if min(a.z,b.z)>=top { return false; }
    if max(a.z,b.z)<=top { return insideSkillet(a)!=insideSkillet(b); }
    let rim = mix(a,b,(top-a.z)/(b.z-a.z));
    return insideSkillet(select(a,b,b.z<a.z))!=insideSkillet(rim);
}

fn kernelSide(axis: vec3f, transported: vec3f)->vec3f {
    let side = transported-axis*dot(transported,axis);
    if dot(side,side)>0.0001 {
        return normalize(side);
    }
    return safe(cross(axis,select(vec3f(0.,0.,1.),vec3f(1.,0.,0.),abs(axis.z)>0.8)));
}

// Material coordinates shared by the wetting solve and the kernel mesh.
// The poles and seam have unique samples so rolling cannot split a wet patch.
const FILM_SITES = SECTORS*(RINGS-1u)+2u;
// The six directions are fixed in material space. The full skin is
// reserved for switching to the original renderer or doing an A/B capture.
struct Film {
    lobes:array<f32, 6>,
    mesh:array<f32, FILM_SITES>,
    meshValid:f32,
}
fn filmCoverage(n:vec3f, samples:array<f32, 6>)->f32 {
    let plus = vec3f(samples[0], samples[2], samples[4]);
    let minus = vec3f(samples[1], samples[3], samples[5]);
    return dot(n*n, select(minus, plus, n>vec3f(0.)));
}
fn ringOf(index: u32)->u32 { return (index+SECTORS-1u)/SECTORS; }
fn sectorOf(index: u32)->u32 { return (index+SECTORS-1u)%SECTORS; }
fn site(ring: u32, sector: u32)->u32 {
    if ring==0u { return 0u; }
    if ring>=RINGS { return FILM_SITES-1u; }
    return 1u+(ring-1u)*SECTORS+(sector%SECTORS);
}

fn kernelFrame(first: u32)->mat3x3f {
    let axis = safe(food[first+1u].x.xyz-food[first].x.xyz);
    let side = kernelSide(axis, food[first].wet.xyz);
    return mat3x3f(axis, side, cross(axis, side));
}

struct Skin { offset:vec3f, normal:vec3f, crease:f32, root:f32 }
fn kernelSkin(body: u32, index: u32)->Skin {
    let polar = f32(ringOf(index))*PI/f32(RINGS);
    let azimuth = f32(sectorOf(index))*2.*PI/f32(SECTORS);
    let n = vec3f(cos(polar), sin(polar)*cos(azimuth), sin(polar)*sin(azimuth));
    let variation = 2.*fract(f32(body)*0.7623)-1.;
    let radii = vec3f(0.00513+variation*0.00019, 0.00364+variation*0.00022, 0.00347-variation*0.00020);
    var q = sign(n)*pow(abs(n), vec3f(0.74));
    q.y*=1.+0.18*q.x;
    q.z*=1.+0.115*q.x-0.07*max(n.z, 0.);
    let groove = q.y+0.18*variation*q.x;
    let crease = exp(-22.*groove*groove-3.*q.x*q.x);
    q.z*=1.-0.14*crease;
    let normal = sign(n)*pow(abs(n), vec3f(1.26))*0.00355/radii;
    let direction = safe(normal-vec3f(0.17*(1.-q.x*q.x), 6.*groove*crease*q.z*q.z, 0.));
    return Skin(radii*q, direction, crease*abs(q.z), smoothstep(0.65, 0.99, -q.x));
}
