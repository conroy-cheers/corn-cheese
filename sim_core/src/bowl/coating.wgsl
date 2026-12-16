// Camera-space normal XY, signed depth in metres and visible cheese coverage.
// All other materials write zero while still occluding the cheese behind them.
@group(1) @binding(0) var contacts: texture_2d<f32>;
@group(1) @binding(1) var contactSampler: sampler;

@fragment fn contact_surface(v: Output)->@location(0) vec4f {
    if v.thickness<=0. || v.color.a<0.20 || v.color.a>=0.33 { return vec4f(0.); }
    let rows = transpose(u.camera);
    let n = normalize(v.normal);
    return vec4f(dot(normalize(rows[0].xyz),n), dot(normalize(rows[1].xyz),n),
                 dot(normalize(rows[2].xyz), v.world), 1.);
}

// Gather the facing surface over a 3 mm disk. Project physical offsets
// through the orthographic camera so zoom never sets the contact width.
fn screenFilm(v: Output, normal: vec3f)->vec4f {
    let rows = transpose(u.camera);
    let x = normalize(rows[0].xyz);
    let y = normalize(rows[1].xyz);
    let z = normalize(rows[2].xyz);
    let center = (u.camera*vec4f(v.world,1.)).xy*vec2f(0.5,-0.5)+0.5;
    let toUV = vec2f(length(rows[0].xyz),-length(rows[1].xyz))*0.5;
    let depth = dot(z, v.world);
    let turn = mat2x2f(-0.737369,0.675490,-0.675490,-0.737369);
    var dir = vec2f(1.,0.);
    var total = 0.;
    var slope = vec2f(0.);
    var bend = vec2f(0.);
    let taps = select(64u,16u,FAST && enabled(FX_FastContacts));
    for (var i = 0u;i<taps;i++) {
        let r = (f32(i)+0.5)/f32(taps);
        let offset = dir*(0.003*r);
        dir = turn*dir;
        let uv = center+offset*toUV;
        let hit = textureSampleLevel(contacts, contactSampler, uv, 0.);
        if hit.w<0.005 || any(uv<vec2f(0.)) || any(uv>vec2f(1.)) { continue; }
        // Divide out fractional coverage from bilinear sampling at an edge.
        let sample = hit.xyz/hit.w;
        let dz = sample.z-depth;
        let gap = length(vec3f(offset,dz));
        let w = hit.w*(1.-smoothstep(0.0006,0.0035,gap));
        total+=w;
        slope+=w*sample.xy;
        bend+=w*offset/0.003;
    }
    // Keep the integrated film response independent of quadrature count.
    let scale = 64./f32(taps);
    slope*=scale;
    bend*=scale;
    total*=scale;
    let support = max(1.,total);
    let xy = slope/support;
    let liquid = x*xy.x+y*xy.y-z*sqrt(max(0.,1.-dot(xy,xy)));
    let toward = (x*bend.x+y*bend.y)/support;
    let wet = 1.-exp(-0.073*total*clamp(u.eye.w,0.,2.));
    // Round the contact lip into the liquid normal. Keep a thin, glossy
    // transition on the exposed side even after the spoon clears the pool.
    let n = mix(normal, liquid, 0.9*wet*wet)-toward*(0.46*wet*(1.-wet));
    return vec4f(n*inverseSqrt(max(dot(n,n),1e-8)),wet);
}
