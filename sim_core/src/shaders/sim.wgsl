struct Particle { position: vec4<f32>, previous: vec4<f32>, velocity: vec4<f32>, local: vec4<f32> }
struct Scratch { delta: vec4<f32>, aux: vec4<f32> }
struct Bond { ends: vec4<u32>, material: vec4<f32>, delta: vec4<f32> }
struct Body { center: vec4<f32>, rotation: vec4<f32> }
struct Params { counts: vec4<u32>, domain: vec4<f32>, material: vec4<f32>, tool: vec4<f32>, tool_previous: vec4<f32>, step: vec4<f32>, settings: vec4<u32> }
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage,read_write> particles: array<Particle>;
@group(0) @binding(2) var<storage,read_write> scratch: array<Scratch>;
@group(0) @binding(3) var<storage,read_write> grid: array<atomic<u32>>;
@group(0) @binding(4) var<storage,read_write> bonds: array<Bond>;
@group(0) @binding(5) var<storage,read_write> bodies: array<Body>;
@group(0) @binding(6) var<storage,read_write> attachments: array<vec4<f32>>;
const CELLS: u32 = 25600u;
const NONE: u32 = 0xffffffffu;
fn bounded(v: vec3<f32>, limit: f32) -> vec3<f32> { return v * min(1.0,limit/max(length(v),0.000001)); }
fn cell(v: vec3<f32>) -> vec3<i32> { return clamp(vec3<i32>(floor((v+vec3<f32>(1.0,1.0,0.1))/max(p.domain.y,1.84/40.0))),vec3<i32>(0),vec3<i32>(39,39,15)); }
fn index(c: vec3<i32>) -> u32 { return u32(c.x + c.y*40 + c.z*1600); }
fn head(i: u32) -> u32 { return CELLS*3u+p.counts.x+i; }
fn degree(i: u32) -> u32 { return CELLS*3u+p.counts.x*2u+i; }
fn priority(i: u32) -> u32 {
    var x=i; x=(x^(x>>16u))*0x7feb352du; x=(x^(x>>15u))*0x846ca68bu;
    return x^(x>>16u);
}
fn owns_pair(i: u32,j: u32) -> bool {
    let a=priority(i);let b=priority(j);return a<b || (a==b && i<j);
}
fn weight(r: vec3<f32>) -> f32 { let q = max(0.0,1.0-dot(r,r)/(p.domain.y*p.domain.y)); return q*q*q; }
fn gradient(r: vec3<f32>) -> vec3<f32> { let q = max(0.0,1.0-dot(r,r)/(p.domain.y*p.domain.y)); return -6.0*r*q*q/(p.domain.y*p.domain.y*p.domain.w); }
fn rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> { return v + 2.0*cross(q.xyz,cross(q.xyz,v)+q.w*v); }
fn qmul(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> { return vec4<f32>(a.w*b.xyz+b.w*a.xyz+cross(a.xyz,b.xyz),a.w*b.w-dot(a.xyz,b.xyz)); }
// Effective inverse mass after rigid fitting, including the lever arm. Treating a
// single proxy as an independent mass under-corrected contacts by up to fourfold.
fn effective_mass(i: u32, normal: vec3<f32>) -> f32 {
    let w=particles[i].previous.w;
    if i<p.counts.y {return w;}
    let body=bodies[(i-p.counts.y)/4u];
    let inverse_q=vec4<f32>(-body.rotation.xyz,body.rotation.w);
    let arm=rotate(inverse_q,particles[i].position.xyz-body.center.xyz);
    let axis=cross(arm,rotate(inverse_q,normal));
    // Inverse of sum(|r|^2 I - r r^T) for the four declared rest offsets.
    let inverse_inertia=vec3<f32>(axis.x/0.000338,
        (0.001088*axis.y-0.00004*axis.z)/0.0000009232,
        (-0.00004*axis.y+0.00085*axis.z)/0.0000009232)*w;
    return w*0.25+dot(axis,inverse_inertia);
}
// Rounded spoon bowl: a horizontal capsule. Swept position evaluated at each fixed substep.
fn tool_closest(v: vec3<f32>, center: vec3<f32>) -> vec3<f32> {
    return center + vec3<f32>(clamp(v.x-center.x,-p.tool_previous.w*0.55,p.tool_previous.w*0.55),0.0,0.0);
}
fn boundaries(v: vec3<f32>, radius: f32) -> vec3<f32> {
    var result = v;
    result.z = max(result.z,radius);
    let radial = length(result.xy);
    if radial > p.domain.x-radius { result = vec3<f32>(result.xy*(p.domain.x-radius)/radial,result.z); }
    if p.tool.w > 0.5 && p.settings.x!=4u {
        // Closest point to the swept capsule; prevents pointer jumps tunnelling through food.
        let movement = p.tool.xyz-p.tool_previous.xyz;
        let t = clamp(dot(result-p.tool_previous.xyz,movement)/max(dot(movement,movement),0.000001),0.0,1.0);
        let center = mix(p.tool_previous.xyz,p.tool.xyz,t);
        let closest = tool_closest(result,center);
        let diff = result-closest;
        let d = length(diff);
        let surface = p.tool_previous.w*0.58+radius;
        if d < surface { result = closest + select(vec3<f32>(0.0,0.0,1.0),diff/max(d,0.000001),d>0.000001)*surface; }
    }
    // Resolve the intersection of the spoon and floor: escape sideways, never under the pan.
    if result.z<radius {
        result.z=radius;
        if p.tool.w>0.5 && p.settings.x!=4u {
            let closest=tool_closest(result,p.tool.xyz);
            let dz=radius-closest.z;
            let surface=p.tool_previous.w*0.58+radius;
            let horizontal=sqrt(max(0.0,surface*surface-dz*dz));
            let diff=result.xy-closest.xy;
            if length(diff)<horizontal {
                result=vec3<f32>(closest.xy+select(vec2<f32>(0.0,1.0),normalize(diff),length(diff)>0.00001)*horizontal,radius);
            }
        }
    }
    let final_radius=length(result.xy);
    if final_radius>p.domain.x-radius {result=vec3<f32>(result.xy*(p.domain.x-radius)/final_radius,result.z);}
    return result;
}
fn pinned(i: u32) -> bool {
    return particles[i].previous.w==0.0 || (p.settings.x==4u && p.settings.w<15u);
}
fn fixture_position(i: u32) -> vec3<f32> {
    var pos=particles[i].local.xyz;
    if p.settings.x==4u && abs(pos.x)>0.25 && p.tool.w>0.5 {
        let displacement=clamp(p.tool.x-0.30,0.0,0.42);
        pos.x+=sign(pos.x)*displacement;
    }
    return pos;
}
@compute @workgroup_size(64)
fn predict(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x; if i>=p.counts.x { return; }
    var a = particles[i];
    a.previous = vec4<f32>(a.position.xyz,a.previous.w);
    let velocity = bounded(a.velocity.xyz+vec3<f32>(0.0,0.0,-9.81)*p.step.x,3.5);
    a.position = vec4<f32>(boundaries(a.position.xyz+velocity*p.step.x,a.position.w),a.position.w);
    if i<p.counts.y {
        var attachment=attachments[i];
        if p.tool.w<0.5 || p.step.y<0.001 || p.settings.x==4u {attachment=vec4<f32>(0.0);}
        else {
            let closest=tool_closest(a.position.xyz,p.tool.xyz);
            let gap=distance(a.position.xyz,closest)-(p.tool_previous.w*0.58+a.position.w);
            if attachment.w==0.0 && abs(gap)<p.domain.z*0.6 {attachment=vec4<f32>(a.position.xyz-p.tool.xyz,0.001);}
            if attachment.w>0.0 {
                attachment.w=min(attachment.w+p.step.x,1.0);
                if distance(a.position.xyz,p.tool.xyz+attachment.xyz)>p.domain.z*5.0 {attachment=vec4<f32>(0.0);}
            }
        }
        attachments[i]=attachment;
    }
    if pinned(i) { a.position=vec4<f32>(fixture_position(i),a.position.w); }
    particles[i] = a;
    atomicStore(&grid[head(i)],NONE);
    atomicStore(&grid[degree(i)],0u);
}
@compute @workgroup_size(64)
fn clear_grid(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x<CELLS { atomicStore(&grid[id.x],0u); atomicStore(&grid[CELLS*2u+id.x],0u); }
}
@compute @workgroup_size(64)
fn count_cells(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x<p.counts.x { atomicAdd(&grid[index(cell(particles[id.x].position.xyz))],1u); }
}
var<workgroup> scan: array<u32,64>;
var<workgroup> carry: u32;
fn sums() -> u32 { return CELLS*3u+p.counts.x*3u; }
@compute @workgroup_size(64)
fn scan_cells(@builtin(local_invocation_id) id: vec3<u32>, @builtin(workgroup_id) group: vec3<u32>) {
    let lane=id.x; let c=group.x*64u+lane;
    let count=atomicLoad(&grid[c]); scan[lane]=count; workgroupBarrier();
    for(var stride=1u;stride<64u;stride*=2u) {
        var value=0u; if lane>=stride { value=scan[lane-stride]; }
        workgroupBarrier(); scan[lane]+=value; workgroupBarrier();
    }
    atomicStore(&grid[CELLS+c],scan[lane]-count);
    if lane==63u { atomicStore(&grid[sums()+group.x],scan[lane]); }
}
@compute @workgroup_size(64)
fn scan_totals(@builtin(local_invocation_id) id: vec3<u32>) {
    let lane=id.x;
    if lane==0u { carry=0u; } workgroupBarrier();
    for(var block=0u;block<400u;block+=64u) {
        var count=0u; if block+lane<400u { count=atomicLoad(&grid[sums()+block+lane]); }
        scan[lane]=count; workgroupBarrier();
        for(var stride=1u;stride<64u;stride*=2u) {
            var value=0u; if lane>=stride { value=scan[lane-stride]; }
            workgroupBarrier(); scan[lane]+=value; workgroupBarrier();
        }
        if block+lane<400u { atomicStore(&grid[sums()+400u+block+lane],carry+scan[lane]-count); }
        workgroupBarrier(); if lane==0u { carry+=scan[63]; } workgroupBarrier();
    }
}
@compute @workgroup_size(64)
fn add_offsets(@builtin(global_invocation_id) id: vec3<u32>) {
    let i=id.x; if i<CELLS { atomicAdd(&grid[CELLS+i],atomicLoad(&grid[sums()+400u+i/64u])); }
}
@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) id: vec3<u32>) {
    let i=id.x; if i>=p.counts.x { return; }
    let c=index(cell(particles[i].position.xyz));
    let offset=atomicAdd(&grid[CELLS*2u+c],1u);
    atomicStore(&grid[CELLS*3u+atomicLoad(&grid[CELLS+c])+offset],i);
}
// Each particle owns up to six edges selected through hashed, spatially decorrelated priorities.
// Incoming adjacency is unbounded linked storage
// (two links per edge), rebuilt without float atomics. Stable IDs never depend on spatial order.
@compute @workgroup_size(64)
fn update_bonds(@builtin(global_invocation_id) id: vec3<u32>) {
    let i=id.x; if i>=p.counts.y { return; }
    let a=particles[i].position.xyz;
    for(var slot=0u;slot<6u;slot++) {
        let e=i*6u+slot;
        var b=bonds[e];
        if b.ends.y!=NONE {
            let d=distance(a,particles[b.ends.y].position.xyz);
            if b.material.z<0.15 {
                // Contact time is consecutive, not lifetime. A separating candidate cannot mature.
                if d>p.domain.z*1.60 {b.ends.y=NONE; b.material=vec4<f32>(0.0);}
                else {b.material.z+=p.step.x;b.material.x=d;b.delta.w=d;b.material.y=0.0;}
            } else {
                let elastic_stretch=d/max(b.material.x,0.0001);
                let total_stretch=d/max(b.delta.w,0.0001);
                // Damage remembers extension relative to the birth configuration. Plastic creep
                // cannot keep increasing the breaking length indefinitely.
                b.material.w+=p.step.x*(max(elastic_stretch-1.6,0.0)+max(total_stretch-1.8,0.0));
                if total_stretch>p.material.w || b.material.w>=1.0 {
                    b.ends.y=NONE;b.material=vec4<f32>(0.0);
                } else {
                    let log_strain=log(max(elastic_stretch,0.01));
                    let plastic_strain=sign(log_strain)*max(abs(log_strain)-p.step.w,0.0);
                    b.material.x*=exp(plastic_strain*(1.0-exp(-p.step.x/max(p.material.z,0.05))));
                    b.material.z=min(b.material.z+p.step.x,1.0);
                    b.material.y=0.0;
                }
            }
        }
        bonds[e]=b;
    }
    let c=cell(a);
    // Healing only after sustained contact: candidate edges mature before exerting force.
    for(var slot=0u;slot<6u;slot++) {
        let e=i*6u+slot;
        if bonds[e].ends.y!=NONE { continue; }
        var best=NONE; var best_d=p.domain.z*1.55;
        for(var z=-1;z<=1;z++) { for(var y=-1;y<=1;y++) { for(var x=-1;x<=1;x++) {
            let cc=c+vec3<i32>(x,y,z); if any(cc<vec3<i32>(0)) || any(cc>vec3<i32>(39,39,15)) { continue; }
            let k=index(cc); let start=atomicLoad(&grid[CELLS+k]); let count=atomicLoad(&grid[k]);
            for(var n=0u;n<count;n++) {
                let j=atomicLoad(&grid[CELLS*3u+start+n]);
                if j==i || j>=p.counts.y || !owns_pair(i,j) { continue; }
                var exists=false; for(var s=0u;s<6u;s++) { if bonds[i*6u+s].ends.y==j { exists=true; } }
                if exists { continue; }
                let d=distance(a,particles[j].position.xyz);
                if d<best_d { best_d=d; best=j; }
            }
        }}}
        if best!=NONE { bonds[e].ends=vec4<u32>(i,best,NONE,NONE); bonds[e].material=vec4<f32>(best_d,0.0,0.0,0.0); bonds[e].delta=vec4<f32>(0.0,0.0,0.0,best_d); }
    }
}
@compute @workgroup_size(64)
fn link_bonds(@builtin(global_invocation_id) id: vec3<u32>) {
    let e=id.x; if e>=p.counts.w || bonds[e].ends.y==NONE { return; }
    let a=bonds[e].ends.x; let b=bonds[e].ends.y;
    if bonds[e].material.z>=0.15 {atomicAdd(&grid[degree(a)],1u);atomicAdd(&grid[degree(b)],1u);}
    bonds[e].ends.z=atomicExchange(&grid[head(a)],e);
    bonds[e].ends.w=atomicExchange(&grid[head(b)],e);
}
@compute @workgroup_size(64)
fn density(@builtin(global_invocation_id) id: vec3<u32>) {
    let i=id.x; if i>=p.counts.x { return; }
    scratch[i].aux=vec4<f32>(0.0);
    let a=particles[i].position.xyz; let c=cell(a);
    var rho=0.0; var grad_sum=vec3<f32>(0.0); var denom=0.0;var contact_count=0.0;
    for(var z=-1;z<=1;z++) { for(var y=-1;y<=1;y++) { for(var x=-1;x<=1;x++) {
        let cc=c+vec3<i32>(x,y,z); if any(cc<vec3<i32>(0)) || any(cc>vec3<i32>(39,39,15)) { continue; }
        let k=index(cc); let start=atomicLoad(&grid[CELLS+k]); let count=atomicLoad(&grid[k]);
        for(var n=0u;n<count;n++) {
            let j=atomicLoad(&grid[CELLS*3u+start+n]); let r=a-particles[j].position.xyz;
            if i!=j && (i>=p.counts.y || j>=p.counts.y) {
                let same_body=i>=p.counts.y && j>=p.counts.y && (i-p.counts.y)/4u==(j-p.counts.y)/4u;
                if !same_body && length(r)<particles[i].position.w+particles[j].position.w {contact_count+=1.0;}
            }
            let volume=select(1.0,1.3*pow(0.02/p.domain.z,3.0),j>=p.counts.y);
            rho+=weight(r)*volume;
            if i!=j { let g=gradient(r)*volume; grad_sum+=g; denom+=dot(g,g)*particles[j].previous.w; }
        }
    }}}
    denom+=dot(grad_sum,grad_sum)*particles[i].previous.w;
    // Unilateral density constraint: do not pull a free surface inward to fill missing neighbours.
    scratch[i].aux=vec4<f32>(select(0.0,-max(rho/p.domain.w-1.0,0.0)/(denom+0.032/(p.domain.z*p.domain.z)),i<p.counts.y),rho/p.domain.w,contact_count,0.0);
}
@compute @workgroup_size(64)
fn solve_bonds(@builtin(global_invocation_id) id: vec3<u32>) {
    let e=id.x; if e>=p.counts.w { return; }
    var b=bonds[e]; b.delta=vec4<f32>(0.0,0.0,0.0,b.delta.w);
    if b.ends.y!=NONE && b.material.z>=0.15 {
        let r=particles[b.ends.x].position.xyz-particles[b.ends.y].position.xyz;
        let d=length(r); let maturity=smoothstep(0.15,0.30,b.material.z);
        // A constant-volume bridge has A ~ 1/L and axial stiffness ~ A/L.
        // Extension therefore softens a neck, while accumulated damage weakens it further.
        let stretch=max(1.0,d/max(b.delta.w,0.0001));
        let compliance=p.material.y*stretch*stretch/max(0.05,1.0-b.material.w);
        let alpha=compliance/(p.step.x*p.step.x*max(maturity,0.001));
        let trial=(-(d-b.material.x)-alpha*b.material.y)/(particles[b.ends.x].previous.w+particles[b.ends.y].previous.w+alpha);
        let next_lambda=min(0.0,b.material.y+trial);
        // Weighted Jacobi: relax the multiplier AND the corresponding displacement.
        let omega=1.0/f32(max(1u,max(atomicLoad(&grid[degree(b.ends.x)]),atomicLoad(&grid[degree(b.ends.y)]))));
        let dl=(next_lambda-b.material.y)*omega;
        b.material.y+=dl;
        b.delta=vec4<f32>(r/max(d,0.00001)*dl,b.delta.w);
    }
    bonds[e]=b;
}
fn solve_particle(i: u32, contacts_only: bool) {
    if i>=p.counts.x { return; }
    let a=particles[i]; let c=cell(a.position.xyz);
    var delta=vec3<f32>(0.0); var contact=vec3<f32>(0.0); 
    for(var z=-1;z<=1;z++) { for(var y=-1;y<=1;y++) { for(var x=-1;x<=1;x++) {
        let cc=c+vec3<i32>(x,y,z); if any(cc<vec3<i32>(0)) || any(cc>vec3<i32>(39,39,15)) { continue; }
        let k=index(cc); let start=atomicLoad(&grid[CELLS+k]); let count=atomicLoad(&grid[k]);
        for(var n=0u;n<count;n++) {
            let j=atomicLoad(&grid[CELLS*3u+start+n]); if i==j { continue; }
            let b=particles[j]; let r=a.position.xyz-b.position.xyz; let d=length(r);
            if d<0.00001 || d>max(p.domain.y,a.position.w+b.position.w) { continue; }
            let solid=i>=p.counts.y || j>=p.counts.y;
            if solid {
                if i>=p.counts.y && j>=p.counts.y && (i-p.counts.y)/4u==(j-p.counts.y)/4u { continue; }
                let penetration=a.position.w+b.position.w-d;
                if penetration>0.0 {
                    let normal=r/d; let share=a.previous.w/max(effective_mass(i,normal)+effective_mass(j,normal),0.000001);
                    let relative=(a.position.xyz-a.previous.xyz)-(b.position.xyz-b.previous.xyz);
                    let tangent=relative-normal*dot(relative,normal);
                    let omega=0.8/sqrt(max(1.0,max(scratch[i].aux.z,scratch[j].aux.z)));
                    contact+=(normal*penetration-bounded(tangent,penetration*0.35))*share*omega;
                }
            }
            if contacts_only {continue;}
            let volume=select(1.0,1.3*pow(0.02/p.domain.z,3.0),j>=p.counts.y);
            // The solid receives the equal opposite density correction, weighted by inverse mass.
            if i<p.counts.y { delta+=(scratch[i].aux.x+scratch[j].aux.x)*gradient(r)*volume*a.previous.w; }
            else if j<p.counts.y { delta+=scratch[j].aux.x*gradient(r)*1.3*pow(0.02/p.domain.z,3.0)*a.previous.w; }
            if !solid {
                let q=d/p.domain.y;
                delta-=r/d*p.step.z*0.00015*max(q-0.35,0.0)*(1.0-q);
            }
        }
    }}}
    delta+=contact;
    var result=a.position.xyz+delta;
    if !contacts_only && p.tool.w>0.5 && p.settings.x!=4u && i<p.counts.y {
        let closest=tool_closest(result,p.tool.xyz);
        let gap=distance(result,closest)-(p.tool_previous.w*0.58+a.position.w);
        if gap>0.0 && gap<p.domain.z*1.2 {
            result+=bounded(closest-result,gap)*p.step.y*0.06;
        }
    }
    if !contacts_only && i<p.counts.y && attachments[i].w>0.0 {
        let attachment=attachments[i];
        let target_position=p.tool.xyz+attachment.xyz;
        result+=bounded(target_position-result,p.domain.z*0.3)*p.step.y*0.45;
    }
    result=boundaries(result,a.position.w);
    // Static/kinetic floor friction based on contact displacement.
    if result.z<a.position.w+0.0005 {
        let lateral=result.xy-a.previous.xy;
        result=vec3<f32>(result.xy-lateral*select(1.0-exp(-5.0*p.step.x/5.0),0.12,i>=p.counts.y),result.z);
    }
    scratch[i].delta=vec4<f32>(boundaries(result,a.position.w)-a.position.xyz,0.0);
}
@compute @workgroup_size(64)
fn solve(@builtin(global_invocation_id) id: vec3<u32>) {solve_particle(id.x,false);}
@compute @workgroup_size(64)
fn contact_polish(@builtin(global_invocation_id) id: vec3<u32>) {solve_particle(id.x,true);}
@compute @workgroup_size(64)
fn gather_bonds(@builtin(global_invocation_id) id: vec3<u32>) {
    let i=id.x;if i>=p.counts.x {return;}
    var e=atomicLoad(&grid[head(i)]);
    var bond_delta=vec3<f32>(0.0);
    loop {
        if e==NONE { break; }
        let b=bonds[e];
        if b.ends.x==i { bond_delta+=b.delta.xyz; e=b.ends.z; }
        else { bond_delta-=b.delta.xyz; e=b.ends.w; }
    }
    scratch[i].delta=vec4<f32>(bond_delta*particles[i].previous.w,0.0);
}
@compute @workgroup_size(64)
fn apply(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x<p.counts.x {
        var position=particles[id.x].position.xyz+scratch[id.x].delta.xyz;
        if pinned(id.x) {position=fixture_position(id.x);}
        particles[id.x].position=vec4<f32>(position,particles[id.x].position.w);
    }
}
@compute @workgroup_size(64)
fn rigid(@builtin(global_invocation_id) id: vec3<u32>) {
    let b=id.x; if b>=p.counts.z { return; }
    let start=p.counts.y+b*4u;
    var center=vec3<f32>(0.0);
    for(var k=0u;k<4u;k++) { center+=particles[start+k].position.xyz*0.25; }
    var q=bodies[b].rotation;
    // Iterative polar decomposition: extract the best fitting rigid rotation of the proxy cluster.
    for(var iteration=0u;iteration<8u;iteration++) {
        var cross_sum=vec3<f32>(0.0); var dot_sum=0.0;
        for(var k=0u;k<4u;k++) {
            let r=rotate(q,particles[start+k].local.xyz); let fitted=particles[start+k].position.xyz-center;
            cross_sum+=cross(r,fitted); dot_sum+=dot(r,fitted);
        }
        let omega=bounded(cross_sum/(abs(dot_sum)+0.0000001),0.5);
        q=normalize(qmul(normalize(vec4<f32>(omega*0.5,1.0)),q));
    }
    // Project the fitted pose against spoon and pan without changing pair distances.
    for(var iteration=0u;iteration<6u;iteration++) {
        var correction=vec3<f32>(0.0);
        for(var k=0u;k<4u;k++) {
            let point=center+rotate(q,particles[start+k].local.xyz);
            let d=boundaries(point,particles[start+k].position.w)-point;
            if dot(d,d)>dot(correction,correction) {correction=d;}
        }
        center+=correction;
    }
    for(var k=0u;k<4u;k++) { particles[start+k].position=vec4<f32>(center+rotate(q,particles[start+k].local.xyz),particles[start+k].position.w); }
    bodies[b].center=vec4<f32>(center,0.0); bodies[b].rotation=q;
}
@compute @workgroup_size(64)
fn velocity(@builtin(global_invocation_id) id: vec3<u32>) {
    let i=id.x; if i>=p.counts.x { return; }
    let v=bounded((particles[i].position.xyz-particles[i].previous.xyz)/p.step.x,3.5);
    particles[i].velocity=vec4<f32>(v*0.999,particles[i].velocity.w);
    scratch[i].aux=vec4<f32>(v,0.0); // RHS for implicit viscosity iterations
}
@compute @workgroup_size(64)
fn viscosity(@builtin(global_invocation_id) id: vec3<u32>) {
    let i=id.x; if i>=p.counts.x { return; }
    let a=particles[i]; let c=cell(a.position.xyz);
    var total=0.0; var momentum=vec3<f32>(0.0);
    for(var z=-1;z<=1;z++) { for(var y=-1;y<=1;y++) { for(var x=-1;x<=1;x++) {
        let cc=c+vec3<i32>(x,y,z); if any(cc<vec3<i32>(0)) || any(cc>vec3<i32>(39,39,15)) { continue; }
        let k=index(cc); let start=atomicLoad(&grid[CELLS+k]); let count=atomicLoad(&grid[k]);
        for(var n=0u;n<count;n++) {
            let j=atomicLoad(&grid[CELLS*3u+start+n]); if i==j { continue; }
            if i>=p.counts.y && j>=p.counts.y { continue; }
            let w=weight(a.position.xyz-particles[j].position.xyz)/p.domain.w;
            total+=w; momentum+=particles[j].velocity.xyz*w;
        }
    }}}
    let factor=p.material.x*p.step.x*a.previous.w;
    scratch[i].delta=vec4<f32>((scratch[i].aux.xyz+factor*momentum)/(1.0+factor*total),0.0);
}
@compute @workgroup_size(64)
fn apply_velocity(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x<p.counts.x { particles[id.x].velocity=vec4<f32>(scratch[id.x].delta.xyz,particles[id.x].velocity.w); }
}

// Bounded 2D covariance reconstruction. Preserve projected splat area while aligning
// elongated surface elements with the local particle distribution.
@compute @workgroup_size(64)
fn surface_shape(@builtin(global_invocation_id) id: vec3<u32>) {
    let i=id.x; if i>=p.counts.y {return;}
    let a=particles[i].position.xyz;let c=cell(a);
    var xx=0.000001;var yy=0.000001;var xy=0.0;
    for(var z=-1;z<=1;z++){for(var y=-1;y<=1;y++){for(var x=-1;x<=1;x++){
        let cc=c+vec3<i32>(x,y,z);if any(cc<vec3<i32>(0))||any(cc>vec3<i32>(39,39,15)){continue;}
        let k=index(cc);let start=atomicLoad(&grid[CELLS+k]);let count=atomicLoad(&grid[k]);
        for(var n=0u;n<count;n++){
            let j=atomicLoad(&grid[CELLS*3u+start+n]);if j>=p.counts.y {continue;}
            let r=particles[j].position.xyz-a;let w=weight(r);
            xx+=r.x*r.x*w;yy+=r.y*r.y*w;xy+=r.x*r.y*w;
        }
    }}}
    let discriminant=sqrt((xx-yy)*(xx-yy)+4.0*xy*xy);
    let major=(xx+yy+discriminant)*0.5;let minor=max((xx+yy-discriminant)*0.5,0.000001);
    let angle=0.5*atan2(2.0*xy,xx-yy);
    let stretch=clamp(pow(major/minor,0.25),1.0,1.65);
    scratch[i].delta=vec4<f32>(cos(angle),sin(angle),stretch,1.0/stretch);
}
