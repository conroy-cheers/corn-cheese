// Top-down orthographic samples in millimetres. The pool has a fixed
// physical sample pitch even at grazing camera angles and under zoom.
const PIXELS = SIDE*SIDE;
const PITCH = 1.0;
const CENTER = vec3f(0.,0.,0.09);
struct Layer {
    z:f32, path:f32, flow:vec2u,
}
struct Atlas {
    front:array<atomic<u32>,PIXELS>,
    path:array<atomic<u32>,PIXELS>,
    rows:array<Layer,PIXELS>,
    filtered:array<Layer,PIXELS>,
    casters:array<vec4f>,
}
struct Sheet {
    count:atomic<u32>, instances:u32, first:u32, base:u32, start:u32,
    indices:array<u32>,
}
struct Sample { z:f32, xy:u32, za:u32, toast:f32 }
struct Projection {
    frame:vec4f,
    history:array<Sample>,
}
@group(0) @binding(10) var<storage,read_write> projection:Projection;
@group(0) @binding(11) var<storage,read_write> atlas:Atlas;
@group(0) @binding(12) var<storage,read_write> sheet:Sheet;

@compute @workgroup_size(64)
fn projectFluid(@builtin(global_invocation_id) id:vec3u) {
    let i=id.x;
    if i>=u.counts.y { return; }
    let f=food[i];
    let grid=gridAt(f.x.xyz);
    // Only the pool is single-valued. Lifted cheese and spills keep
    // their mesh, including back faces, gaps and the underside at the lip.
    let rim=poolEdge(f.x.xyz);
    let blend=1.1*u.settings.y;
    if rim>=blend || looseDrop(grid) {
        atlas.casters[i]=vec4f(0.);
        return;
    }
    // Overlap the mesh by one parcel spacing, shrinking the pool
    // footprint and its shadow together as cheese leaves the surface.
    let coverage=1.-smoothstep(0.,blend,rim);
    atlas.casters[i]=vec4f(f.x.xyz,f.x.w*sqrt(coverage));
    if coverage<0.001 { return; }
    let p=(f.x.xyz-CENTER)*1000.;
    let h=u.settings.y*1000.;
    let mass=coverage*select(f.old.w,1.,f.old.w==0.);
    let r=h*1.29*sqrt(mass);
    let speed=f.v.xy;
    let stretch=min(0.32,length(speed)*0.75);
    let axis=speed/max(length(speed),0.00001);
    let extent=vec2f(r*(1.+stretch)/PITCH);
    let uv=p.xy/PITCH+0.5*f32(SIDE);
    let lo=max(vec2i(ceil(uv-extent)),vec2i(4));
    let hi=min(vec2i(floor(uv+extent)),vec2i(i32(SIDE)-5));
    let plane=spoonPlane(f.x.xyz);
    for(var y=lo.y;y<=hi.y;y++) {
        for(var x=lo.x;x<=hi.x;x++) {
            let d=(vec2f(f32(x),f32(y))-uv)*PITCH;
            let q=d-axis*(dot(axis,d)*stretch/(1.+stretch));
            let w=1.-dot(q,q)/(r*r);
            if w<=0. { continue; }
            // The footprint tapers below the core before it runs out.
            // A new texel on the fringe should rarely displace its neighbor.
            let skirt=(1.-w)*(1.-w);
            let halfHeight=r*0.86*sqrt(w);
            var rise=halfHeight-r*0.68*skirt*skirt+0.20*h;
            // Clip the column, not just its peak. Under the dish the
            // top may be inside the steel while the base is still liquid.
            // Heights and lateral distances here are in millimetres.
            let clearance=(plane.w-0.00035)*1000.+dot(plane.xy,d);
            if clearance+plane.z*rise<0. {
                if plane.z>=-0.0001 || clearance-plane.z*halfHeight<=0. { continue; }
                rise=-clearance/plane.z;
            }
            let j=u32(y)*SIDE+u32(x);
            // Upper 17 bits select the foremost surface to 4 microns.
            // The low 15 bits break ties and identify the material sample.
            let depth=u32(clamp(round((p.z+rise+256.)*250.),1.,131071.));
            atomicMax(&atlas.front[j], (depth<<15u)|i);
            // Integrated projected kernel volume divided by footprint area.
            let path=mass*h*h*h*(3./PI)*w*w/(r*r*(1.+stretch));
            atomicAdd(&atlas.path[j],u32(round(path*1024.)));
        }
    }
}

fn zOf(word:u32)->f32 { return f32(word>>15u)*0.004-256.; }
fn nearWeight(delta:f32)->f32 {
    let spacing=u.settings.y*1000.;
    return 1.-smoothstep(1.25*spacing,3.5*spacing,abs(delta));
}
fn layer(z:f32,path:f32,v:vec4f)->Layer {
    return Layer(z,path,vec2u(pack2x16float(v.xy),pack2x16float(v.zw)));
}
fn speedOf(a:Layer)->vec4f {
    return vec4f(unpack2x16float(a.flow.x),unpack2x16float(a.flow.y));
}

// Separate the two bilateral passes. Never grow coverage into an empty
// pixel or mix the spoonful with the pool across an intervening air gap.
@compute @workgroup_size(64)
fn filterRows(@builtin(global_invocation_id) id:vec3u) {
    let i=id.x;
    let hit=atomicLoad(&atlas.front[i]);
    if hit==0u { return; }
    let z=zOf(hit);
    var sum=vec3f(0.);
    var v=vec4f(0.);
    for(var k=-4;k<=4;k++) {
        // Every tile has a four-sample empty border for both filter passes.
        let j=u32(i32(i)+k);
        let a=atomicLoad(&atlas.front[j]);
        if a==0u { continue; }
        let zw=zOf(a);
        let owner=a&32767u;
        let trail=mesh.roots[owner].parcel;
        let flow=movement(trail,interval(trail));
        let mm=flow.delta*1000.;
        let weight=nearWeight(zw-z)*exp(-0.141*f32(k*k));
        sum+=weight*vec3f(zw,min(12.,f32(atomicLoad(&atlas.path[j]))/1024.),1.);
        v+=weight*vec4f(mm,select(100.,dot(mm,mm),flow.ticks>0u));
    }
    atlas.rows[i]=layer(sum.x/sum.z,sum.y/sum.z,v/sum.z);
}

@compute @workgroup_size(64)
fn filterColumns(@builtin(global_invocation_id) id:vec3u) {
    let i=id.x;
    if atomicLoad(&atlas.front[i])==0u { return; }
    let center=atlas.rows[i].z;
    var sum=vec3f(0.);
    var v=vec4f(0.);
    for(var k=-4;k<=4;k++) {
        let j=u32(i32(i)+k*i32(SIDE));
        if atomicLoad(&atlas.front[j])==0u { continue; }
        let a=atlas.rows[j];
        let weight=nearWeight(a.z-center)*exp(-0.141*f32(k*k));
        sum+=weight*vec3f(a.z,a.path,1.);
        v+=weight*speedOf(a);
    }
    atlas.filtered[i]=layer(sum.x/sum.z,sum.y/sum.z,v/sum.z);
}

fn sampleZ(i:u32,center:f32)->f32 {
    if atomicLoad(&atlas.front[i])==0u { return center; }
    let z=atlas.filtered[i].z;
    return mix(center,z,nearWeight(z-center));
}

fn depthAt(i:u32)->f32 {
    return select(-1000.,atlas.filtered[i].z,atomicLoad(&atlas.front[i])!=0u);
}

// Fit an edge to the occupied part of a 3x3 patch. Move a boundary vertex
// by the estimated fraction of a cell, including concave corners.
fn outline(i:u32, z:f32, gap:f32)->vec2f {
    var area=0.;
    var outward=vec2f(0.);
    for(var y=-1;y<=1;y++){
        for(var x=-1;x<=1;x++){
            let j=u32(i32(i)+x+y*i32(SIDE));
            if abs(depthAt(j)-z)<gap {
                area+=1.;
                outward-=vec2f(f32(x),f32(y));
            }
        }
    }
    return outward/max(1.,length(outward))*clamp((area-4.5)/3.,-0.24,0.68);
}
fn triangle(i:u32,j:u32,k:u32) {
    let slot=atomicAdd(&sheet.count,3u);
    sheet.indices[slot]=i;
    sheet.indices[slot+1u]=j;
    sheet.indices[slot+2u]=k;
}

// Filter unlit attributes. Current positions and coverage always control
// the silhouette, even across a change in view.
fn stabilize(i:u32,z:f32,world:vec3f,n:vec3f,ao:f32,toast:f32,delta:vec3f,trust:f32)->Sample {
    let p=(world-CENTER)*1000.+delta*projection.frame.x;
    let uv=p.xy/PITCH+0.5*f32(SIDE);
    var normal=n;
    var open=ao;
    var crust=toast;
    if trust>0. && all(uv>=vec2f(0.)) && all(uv<vec2f(f32(SIDE-1u))) {
        let src=(1u-u32(projection.frame.z))*PIXELS;
        for(var k=0u;k<4u;k++) {
            let off=vec2u(k&1u,k>>1u);
            let j=vec2u(uv)+off;
            let s=projection.history[src+j.x+j.y*SIDE];
            let dz=abs(s.z-p.z);
            if dz>=1.6 { continue; }
            let za=unpack2x16snorm(s.za);
            let old=vec3f(unpack2x16snorm(s.xy),za.x);
            let w=1.-abs(fract(uv)-vec2f(off));
            let valid=trust*w.x*w.y*(1.-smoothstep(0.35,1.6,dz))*smoothstep(0.65,0.94,dot(old,n));
            normal+=valid*(old-n);
            open+=valid*clamp(za.y-ao,-0.12,0.12);
            crust+=valid*clamp(s.toast-toast,-0.008,0.008);
        }
    }
    normal=normalize(normal);
    return Sample(z,pack2x16snorm(normal.xy),pack2x16snorm(vec2f(normal.z,open)),crust);
}

@compute @workgroup_size(64)
fn buildSheet(@builtin(global_invocation_id) id:vec3u) {
    let i=id.x;
    if i==0u { sheet.instances=1u; }
    // A missing corner only removes its own triangle. Never bridge
    // separated layers.
    let gap=4500.*u.settings.y;
    let b=i+1u;
    let c=i+SIDE;
    let d=c+1u;
    let za=depthAt(i);
    let dst=u32(projection.frame.z)*PIXELS+i;
    if za<=-1000. { projection.history[dst].z=-1000.; }
    if za<=-1000. && (d>=PIXELS || atomicLoad(&atlas.front[d])==0u) { return; }
    let zb=depthAt(b);
    let zc=depthAt(c);
    let zd=depthAt(d);
    // Changing diagonals across a smooth patch makes its specular
    // highlight pop. Only adapt the split at a genuine discontinuity.
    let span=max(max(za,zb),max(zc,zd))-min(min(za,zb),min(zc,zd));
    let split=select(abs(zb-zc)<abs(za-zd),((i+i/SIDE)&1u)==0u,span<gap);
    if split {
        if zb > -1000. && abs(zb-zc)<gap {
            if max(abs(za-zb),abs(za-zc))<gap { triangle(i,b,c); }
            if max(abs(zd-zb),abs(zd-zc))<gap { triangle(b,d,c); }
        }
    } else if za > -1000. && abs(za-zd)<gap {
        if max(abs(zb-za),abs(zb-zd))<gap { triangle(i,b,d); }
        if max(abs(zc-za),abs(zc-zd))<gap { triangle(i,d,c); }
    }
    if za<=-1000. { return; }
    let s=atlas.filtered[i];
    let z=s.z;
    let uv=vec2f(f32(i%SIDE),f32(i/SIDE))-0.5*f32(SIDE);
    let edge=outline(i,z,gap);
    let world=CENTER+vec3f((uv+edge)*PITCH,z)*0.001;
    var slope=vec2f(sampleZ(i-1u,z)-sampleZ(i+1u,z),
        sampleZ(i-SIDE,z)-sampleZ(i+SIDE,z));
    if enabled(FX_SmoothNormals) {
        let wide=vec2f(sampleZ(i-2u,z)-sampleZ(i+2u,z),
            sampleZ(i-2u*SIDE,z)-sampleZ(i+2u*SIDE,z));
        slope=mix(slope,0.5*wide,0.55);
    }
    let n=normalize(vec3f(slope+1.4*edge,2.*PITCH));
    // Share toasted pigment with the strands. Choosing the nearest
    // parcel's color would make the crust jump at each change of owner.
    let tint=sampleSurface(point(world-0.4*dx*n,n),false).color;
    let path=clamp(s.path*n.z,0.25,10.)*0.001;
    let delta=speedOf(s);
    let variance=max(0.,delta.w-dot(delta.xyz,delta.xyz));
    let confidence=1.-smoothstep(0.09,1.,variance);
    let trail=mesh.roots[0].parcel;
    let ticks=interval(trail);
    let trust=select(0.,0.88*confidence*projection.frame.y, ticks>0u && f32(ticks)==projection.frame.x);
    let sample=stabilize(i,z,world,n,occlusion(world,n),tint.a,delta.xyz,trust);
    projection.history[dst]=sample;
    let attr=unpack2x16snorm(sample.za);
    let smoothN=vec3f(unpack2x16snorm(sample.xy),attr.x);
    put(i,world,smoothN,vec4f(tint.rgb*attr.y,mix(cheese.a,sample.toast,0.90)),path);
    writeMotion(i,packMotion(delta.xyz*0.001,0xff00u|u32(round(255.*confidence)),ticks));
}
