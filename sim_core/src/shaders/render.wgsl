struct Particle { position:vec4<f32>,previous:vec4<f32>,velocity:vec4<f32>,local:vec4<f32> }
struct Body {center:vec4<f32>,rotation:vec4<f32>}
struct Bond {ends:vec4<u32>,material:vec4<f32>,delta:vec4<f32>}
struct View {scale:vec4<f32>,counts:vec4<u32>,tool:vec4<f32>,sizes:vec4<f32>}
@group(0) @binding(0) var<uniform> view:View;
@group(0) @binding(1) var<storage,read> particles:array<Particle>;
@group(0) @binding(2) var<storage,read> bodies:array<Body>;
@group(0) @binding(3) var<storage,read> bonds:array<Bond>;
struct Scratch {delta:vec4<f32>,aux:vec4<f32>}
@group(0) @binding(4) var<storage,read> shapes:array<Scratch>;
@group(1) @binding(0) var opaque:texture_2d<f32>;
@group(1) @binding(1) var opaque_depth:texture_depth_2d;
@group(1) @binding(2) var cheese:texture_2d<f32>;
@group(1) @binding(3) var optical:texture_2d<f32>;
fn rotate(q:vec4<f32>,v:vec3<f32>)->vec3<f32>{return v+2.0*cross(q.xyz,cross(q.xyz,v)+q.w*v);}
fn project(v:vec3<f32>)->vec4<f32>{return vec4<f32>(v.xy*view.scale.xy,clamp(0.8-v.z*0.5,0.001,0.999),1.0);}
fn hash(v:vec2<f32>)->f32{return fract(sin(dot(v,vec2<f32>(127.1,311.7)))*43758.5453);}
struct Full {@builtin(position) position:vec4<f32>,@location(0) uv:vec2<f32>}
@vertex fn fullscreen(@builtin(vertex_index) i:u32)->Full{
    var positions=array<vec2<f32>,3>(vec2<f32>(-1.0,-1.0),vec2<f32>(3.0,-1.0),vec2<f32>(-1.0,3.0));
    var o:Full;o.position=vec4<f32>(positions[i],0.9,1.0);o.uv=positions[i];return o;
}
struct OpaqueOut {@location(0) color:vec4<f32>,@builtin(frag_depth) depth:f32}
@fragment fn pan(v:Full)->OpaqueOut{
    let world=v.uv/view.scale.xy;let r=length(world);var o:OpaqueOut;o.depth=0.8;
    let grain=hash(floor(world*1200.0));
    var color=vec3<f32>(0.024,0.027,0.029)*(0.85+grain*0.3);
    if r<0.82 {color*=0.8+0.45*pow(r/0.82,5.0);}
    else if r<0.875 {let rim=sin((r-0.82)/0.055*3.14159);color=vec3<f32>(0.055,0.059,0.063)*(0.6+rim*1.2);o.depth=0.765;}
    else {let wood=sin(world.y*100.0+sin(world.x*5.0)*2.0);color=vec3<f32>(0.060,0.041,0.032)*(0.8+wood*0.08+grain*0.1);o.depth=0.9;}
    if abs(world.y)<0.073 && abs(world.x)>0.85 && abs(world.x)<1.1 {color=vec3<f32>(0.025);o.depth=0.77;}
    o.color=vec4<f32>(color,1.0);return o;
}
struct KernelOut {@builtin(position) position:vec4<f32>,@location(0) normal:vec3<f32>,@location(1) local:vec3<f32>,@location(2) @interpolate(flat) seed:u32,@location(3) world:vec3<f32>}
@vertex fn kernel(@location(0) local:vec3<f32>,@builtin(instance_index) i:u32)->KernelOut{
    var o:KernelOut;var center:vec3<f32>;var q=vec4<f32>(0.0,0.0,0.0,1.0);var scale=vec3<f32>(0.039,0.026,0.024);
    if i<view.counts.y {center=bodies[i].center.xyz;q=bodies[i].rotation;scale*=0.94+0.12*hash(vec2<f32>(f32(i),1.0));}
    else {center=view.tool.xyz;scale=vec3<f32>(1.13,0.58,0.58)*view.tool.w;if view.tool.w==0.0 {center=vec3<f32>(9.0);}}
    if view.counts.z==4u && i==view.counts.y {center=select(vec3<f32>(0.30,0.0,0.055),view.tool.xyz,view.tool.w>0.0);scale=vec3<f32>(0.055,0.14,0.05);}
    if i==view.counts.y+1u {center=vec3<f32>(-0.31,0.0,0.08);if view.counts.z==4u && view.tool.w>0.0 {center.x-=clamp(view.tool.x-0.30,0.0,0.42);}
    scale=vec3<f32>(0.055,0.16,0.05);}
    let shape=1.0-0.08*local.x+0.045*local.y*local.z;
    let rounded=sign(local)*pow(abs(local),vec3<f32>(0.82,0.82,0.90));
    let p=center+rotate(q,rounded*scale*shape);
    o.position=project(p);o.normal=rotate(q,normalize(local/scale));o.local=local;o.seed=i;o.world=p;return o;
}
@fragment fn kernel_fragment(v:KernelOut)->@location(0) vec4<f32>{
    let light=normalize(vec3<f32>(-0.5,0.65,1.4));let n=normalize(v.normal);let diffuse=max(dot(n,light),0.0);
    let half_vector=normalize(light+vec3<f32>(0.0,0.0,1.0));
    let spec=pow(max(dot(n,half_vector),0.0),48.0)*0.55;
    let variation=hash(vec2<f32>(f32(v.seed),2.0));
    var base=mix(vec3<f32>(0.95,0.49,0.035),vec3<f32>(1.0,0.73,0.14),variation);
    let groove=exp(-pow((v.local.x+0.15)/0.14,2.0))*smoothstep(0.25,0.85,v.local.z);
    base*=1.0-groove*0.18;
    if v.seed>=view.counts.y {base=vec3<f32>(0.32,0.37,0.40);}
    return vec4<f32>(base*(0.33+0.67*diffuse)+vec3<f32>(spec),1.0);
}
struct SplatOut {@builtin(position) position:vec4<f32>,@location(0) local:vec2<f32>,@location(1) shape:vec4<f32>}
fn corner(i:u32)->vec2<f32>{var c=array<vec2<f32>,6>(vec2<f32>(-1.0,-1.0),vec2<f32>(1.0,-1.0),vec2<f32>(-1.0,1.0),vec2<f32>(-1.0,1.0),vec2<f32>(1.0,-1.0),vec2<f32>(1.0,1.0));return c[i];}
@vertex fn splat(@builtin(vertex_index) v:u32,@builtin(instance_index) i:u32)->SplatOut{
    let a=particles[i];let radius=view.scale.z*0.88;
    let local=corner(v);let shape=shapes[i].delta;
    let major=select(vec2<f32>(1.0,0.0),shape.xy,shape.z>0.0);
    let stretch=select(vec2<f32>(1.0),shape.zw,shape.z>0.0);
    let offset=(major*local.x*stretch.x+vec2<f32>(-major.y,major.x)*local.y*stretch.y)*radius;
    var o:SplatOut;o.position=project(a.position.xyz+vec3<f32>(offset,0.0));
    o.local=local;o.shape=vec4<f32>(a.position.z,radius,0.0,0.0);return o;
}
@vertex fn bridge(@builtin(vertex_index) v:u32,@builtin(instance_index) i:u32)->SplatOut{
    let b=bonds[i];var o:SplatOut;o.position=vec4<f32>(3.0,3.0,0.5,1.0);o.local=corner(v);o.shape=vec4<f32>(0.0);
    if b.ends.y==0xffffffffu || b.material.z<0.15 {return o;}
    let a=particles[b.ends.x].position.xyz;let end=particles[b.ends.y].position.xyz;let d=distance(a,end);
    if d<view.scale.z*1.6 || d>b.material.x*3.3 {return o;}
    let axis=normalize(end.xy-a.xy+vec2<f32>(0.000001,0.0));let normal=vec2<f32>(-axis.y,axis.x);
    // Fixed material allocation per edge, narrowing with stretch; no independent physical mass.
    let radius=view.scale.z*0.17*sqrt(min(1.0,b.material.x/d));let t=(o.local.x+1.0)*0.5;
    let p=mix(a,end,t)+vec3<f32>(normal*o.local.y*radius,0.0);
    o.position=project(p);o.shape=vec4<f32>(p.z,radius,1.0,0.0);return o;
}
struct SurfaceOut {@location(0) field:vec4<f32>,@builtin(frag_depth) depth:f32}
@fragment fn surface(v:SplatOut)->SurfaceOut{
    let r2=select(dot(v.local,v.local),v.local.y*v.local.y,v.shape.z>0.5);if r2>1.0 {discard;}
    let height=v.shape.x+sqrt(max(0.0,1.0-r2))*v.shape.y*0.65;
    var o:SurfaceOut;o.field=vec4<f32>(height,1.0,v.shape.z,0.0);o.depth=clamp(0.8-height*0.5,0.001,0.999);return o;
}
@fragment fn thickness(v:SplatOut)->@location(0) vec4<f32>{let r2=dot(v.local,v.local);if r2>1.0 {discard;}return vec4<f32>(2.0*v.shape.y*sqrt(1.0-r2),0.0,0.0,0.0);}
fn fluid_at(uv:vec2<i32>)->vec4<f32>{return textureLoad(cheese,clamp(uv,vec2<i32>(0),vec2<i32>(textureDimensions(cheese))-1),0);}
fn fluid_sample(uv:vec2<f32>)->vec4<f32>{
    let base=vec2<i32>(floor(uv));let t=fract(uv);
    let a=fluid_at(base);let b=fluid_at(base+vec2<i32>(1,0));let c=fluid_at(base+vec2<i32>(0,1));let d=fluid_at(base+vec2<i32>(1,1));
    let weights=vec4<f32>((1.0-t.x)*(1.0-t.y),t.x*(1.0-t.y),(1.0-t.x)*t.y,t.x*t.y)*vec4<f32>(a.y,b.y,c.y,d.y);
    let sum=dot(weights,vec4<f32>(1.0));
    return vec4<f32>(dot(weights,vec4<f32>(a.x,b.x,c.x,d.x))/max(sum,0.00001),sum,0.0,0.0);
}
@fragment fn compose(v:Full)->@location(0) vec4<f32>{
    let pixel=vec2<i32>(v.position.xy);let size=vec2<i32>(textureDimensions(opaque));
    let fp=vec2<i32>(v.position.xy*vec2<f32>(textureDimensions(cheese))/vec2<f32>(size));
    let f=fluid_sample(v.position.xy*vec2<f32>(textureDimensions(cheese))/vec2<f32>(size)-0.5);let solid=textureLoad(opaque,pixel,0);let sd=textureLoad(opaque_depth,pixel,0);
    let fd=0.8-f.x*0.5;
    if f.y<0.05 || fd>=sd {
        // Short contact shadow from nearby cheese above the opaque surface.
        let nearby=fluid_at(fp+vec2<i32>(-3,-4));
        let shadow=select(1.0,0.76,nearby.y>0.5 && 0.8-nearby.x*0.5<sd-0.001);
        return vec4<f32>(solid.rgb*shadow,1.0);
    }
    let left=fluid_at(fp-vec2<i32>(1,0));let right=fluid_at(fp+vec2<i32>(1,0));let top=fluid_at(fp-vec2<i32>(0,1));let bottom=fluid_at(fp+vec2<i32>(0,1));
    let dx=select(f.x,right.x,right.y>0.5)-select(f.x,left.x,left.y>0.5);
    let dy=select(f.x,top.x,top.y>0.5)-select(f.x,bottom.x,bottom.y>0.5);
    let world_pixel=2.0/(vec2<f32>(textureDimensions(cheese))*view.scale.xy);
    let n=normalize(vec3<f32>(-dx/(2.0*world_pixel.x),-dy/(2.0*world_pixel.y),1.0));
    let light=normalize(vec3<f32>(-0.5,0.65,1.4));let h=normalize(light+vec3<f32>(0.0,0.0,1.0));
    let thick=textureLoad(optical,fp,0).x;let thin=exp(-thick*28.0);
    let base=mix(vec3<f32>(0.76,0.51,0.20),vec3<f32>(0.94,0.73,0.36),1.0-thin);
    let spec=0.20*pow(max(dot(n,h),0.0),70.0)+0.06*pow(max(dot(n,h),0.0),12.0);
    var shadow=1.0;
    for(var j=1;j<=4;j++) {
        let pos=clamp(pixel+vec2<i32>(-j*3,-j*4),vec2<i32>(0),size-1);
        let depth=textureLoad(opaque_depth,pos,0);
        if depth<fd-f32(j)*0.0015 {shadow-=0.075;}
    }
    let shade=(0.45+0.55*max(dot(n,light),0.0))*shadow;
    return vec4<f32>(mix(solid.rgb,base*shade+vec3<f32>(spec*shadow)+vec3<f32>(0.05,0.025,0.004)*thin,smoothstep(0.05,0.95,f.y)),1.0);
}
