// Interpolating three different unit vectors gives the barycentric weights
// of the triangle. The fourth, unused channel is constant across the face.
fn corner(slot:u32)->vec4f {
    return select(vec4f(0.),vec4f(1.),vec4u(0u,1u,2u,3u)==vec4u(slot));
}

fn wire(b:vec4f)->f32 {
    let dx = dpdx(b);
    let dy = dpdy(b);
    let grad = sqrt(dx*dx+dy*dy);
    let pixels = abs(b)/max(grad,vec4f(0.00001));
    // Suppress the unused channel and dim lines in subpixel triangles.
    let strength = select(vec4f(0.),1.-0.77*smoothstep(vec4f(0.14),vec4f(0.76),grad),grad>vec4f(0.00001));
    let line = (1.-smoothstep(vec4f(0.),vec4f(0.84),pixels))*strength;
    return max(max(line.x,line.y),max(line.z,line.w));
}
