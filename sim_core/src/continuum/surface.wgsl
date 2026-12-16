struct Reveal { cork:f32, iron:f32, corn:f32, cheese:f32, spoon:f32, table:f32, padding:vec2f }
struct Uniform { camera:mat4x4<f32>, light:mat4x4<f32>, eye:vec4<f32>, disabled:vec4u, corn:vec4u, reveal:Reveal }
@group(0) @binding(0) var<uniform> u:Uniform;
@group(0) @binding(1) var shadow:texture_depth_2d;
@group(0) @binding(2) var shadow_sampler:sampler_comparison;
struct Input { @location(0) position:vec3<f32>, @location(1) normal:vec3<f32>, @location(2) color:vec4<f32>, @location(3) thickness:f32 }
struct Output { @builtin(position) position:vec4<f32>, @location(0) world:vec3<f32>, @location(1) normal:vec3<f32>, @location(2) color:vec4<f32>, @location(3) light:vec4<f32>, @location(4) thickness:f32 }
@vertex fn vertex(v:Input)->Output {
    var o:Output;o.position=u.camera*vec4(v.position,1.);o.world=v.position;o.normal=v.normal;o.color=v.color;o.light=u.light*vec4(v.position,1.);o.thickness=v.thickness;return o;
}
@vertex fn shadow_vertex(v:Input)->@builtin(position) vec4<f32> {return u.light*vec4(v.position,1.);}
@fragment fn fragment(v:Output,@builtin(front_facing) front:bool)->@location(0) vec4<f32> {
    var n=normalize(v.normal);if !front {n=-n;}
    let l=normalize(vec3(-0.3,-0.2,0.6));let eye=normalize(u.eye.xyz-v.world);let h=normalize(l+eye);
    let p=v.light.xyz/v.light.w;let uv=p.xy*vec2(0.5,-0.5)+vec2(0.5);
    let visibility=textureSampleCompare(shadow,shadow_sampler,uv,p.z-0.001);
    let diffuse=max(dot(n,l),0.);let rough=v.color.a;
    let spec=pow(max(dot(n,h),0.),mix(150.,8.,rough))*mix(0.65,0.08,rough);
    let ambient=0.22+0.10*max(n.z,0.);
    let rim=pow(1.-max(dot(n,eye),0.),3.)*0.05;
    // Restrained Beer-Lambert backlighting on mass-bearing cheese geometry.
    // This approximates transmission, not a multiple-scattering solution.
    var transmission=vec3(0.);
    if v.thickness>0. { transmission=exp(-vec3(180.,300.,600.)*v.thickness)*max(dot(-n,l),0.)*0.35; }
    let color=v.color.rgb*(ambient+visibility*diffuse*0.85+transmission)+vec3(spec*visibility+rim);
    return vec4(color,1.);
}
