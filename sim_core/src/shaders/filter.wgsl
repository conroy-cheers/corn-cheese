@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var destination: texture_storage_2d<rgba16float,write>;
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size=vec2<i32>(textureDimensions(source));let uv=vec2<i32>(id.xy);
    if any(uv>=size) { return; }
    let center=textureLoad(source,uv,0);
    // Never grow the mask into a hole or across exposed pan.
    if center.y<0.5 {textureStore(destination,uv,vec4<f32>(0.0));return;}
    var sum=0.0;var weights=0.0;
    for(var y=-5;y<=5;y++){for(var x=-5;x<=5;x++){
        let sample=textureLoad(source,clamp(uv+vec2<i32>(x,y),vec2<i32>(0),size-1),0);
        let dz=sample.x-center.x;
        let w=exp(-f32(x*x+y*y)/18.0-dz*dz/0.0004)*sample.y;
        sum+=sample.x*w;weights+=w;
    }}
    textureStore(destination,uv,vec4<f32>(sum/max(weights,0.0001),1.0,center.z,0.0));
}
