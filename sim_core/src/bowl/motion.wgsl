// Reproject material points, not triangle indices. Each endpoint owns at
// most one live thread. Its ring count and the quad allocation order can
// both change between frames.
var<workgroup> oldSections: array<Section,64>;
var<workgroup> writeSlot: u32;
var<workgroup> elapsed: u32;
var<workgroup> strandTag: u32;

fn beginPull(k:u32, link:Link, guide:Draping, last:u32) {
    let owner = k/3u;
    // A worker can build another strand after one with valid history.
    elapsed = 0u;
    strandTag = 1u+2u*owner;
    let stamp = frameIndex()+1.;
    let head = mesh.roots[owner].head;
    // A pause, a material toggle or a comparison redraw must not advance
    // the ring history twice. A reset also invalidates the image history.
    let slot = select(1u-head,head,mesh.roots[owner].history[head].stamp==stamp);
    writeSlot = slot;
    let old = 1u-slot;
    let ticks = (stamp-mesh.roots[owner].history[old].stamp);
    let age = mesh.roots[owner].history[old].age;
    let bend = select(0u,select(1u,2u,guide.reverse),guide.guided);
    let key = link.j | ((k%3u)<<16u) | (bend<<18u);
    // Rejected matches include new pulls, cuts, slot reuse and a change
    // in how the pull is routed around the lip.
    if (ticks>=1. && ticks<=MAX_TICKS && ticks==floor(ticks)) && age>0. && link.activeTime>age &&
        abs((link.activeTime-age)-ticks*tickSeconds())<0.001 && mesh.roots[owner].history[old].key==key {
        elapsed = u32(ticks);
    }
    mesh.roots[owner].head = slot;
    mesh.roots[owner].history[slot].stamp = stamp;
    mesh.roots[owner].history[slot].age = link.activeTime;
    mesh.roots[owner].history[slot].key = key;
    mesh.roots[owner].history[slot].last = last;
}

fn unpackSection(r:RingRecord)->Section {
    let ab = unpack2x16float(r.axes.x)*0.001;
    let cd = unpack2x16float(r.axes.y)*0.001;
    let ef = unpack2x16float(r.axes.z)*0.001;
    return Section(r.center,0.,vec3f(ab,cd.x),vec3f(cd.y,ef),vec3f(0.),r.fork);
}

fn trackRing(owner:u32, lane:u32) {
    let s = sections[lane];
    let t = spine[lane].w;
    let axes = vec3u(pack2x16float(s.major.xy*1000.),
        pack2x16float(vec2f(s.major.z,s.minor.x)*1000.),pack2x16float(s.minor.yz*1000.));
    mesh.roots[owner].history[writeSlot].rings[lane] = RingRecord(s.center,t,axes,s.fork);
    if elapsed==0u { return; }
    // Search the previous adaptive tessellation in material coordinates.
    let old = 1u-writeSlot;
    var lo = 0u;
    var hi = mesh.roots[owner].history[old].last;
    while hi-lo>1u {
        let mid = (hi+lo)/2u;
        if mesh.roots[owner].history[old].rings[mid].t<t { lo = mid; }
        else { hi = mid; }
    }
    let a = mesh.roots[owner].history[old].rings[lo];
    let b = mesh.roots[owner].history[old].rings[hi];
    let f = clamp((t-a.t)/max(1e-6,b.t-a.t),0.,1.);
    let left = unpackSection(a);
    let right = unpackSection(b);
    oldSections[lane] = Section(mix(a.center,b.center,f),0.,
        mix(left.major,right.major,f),mix(left.minor,right.minor,f),vec3f(0.),mix(a.fork,b.fork,f));
}

fn trackQuad(span:vec2u, a:vec3f, b:vec3f, c:vec3f, d:vec3f, fine:bool, matched:bool) {
    let tag = strandTag+u32(fine);
    let valid = matched && max(max(length(a),length(b)),max(length(c),length(d)))<0.032;
    let ticks = select(0u,elapsed,valid);
    quadMotion(span,packMotion(a,tag,ticks),packMotion(b,tag,ticks),
                    packMotion(c,tag,ticks),packMotion(d,tag,ticks));
}
