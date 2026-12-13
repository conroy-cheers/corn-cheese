// World-space materials. For cheese, color.a encodes either a transverse
// fiber coordinate (0.202–0.218) or the browned fraction (0.24–0.32).
// Other surfaces use the original roughness channel.
fn grain(p: vec2f)->f32 {
    let q = fract(vec3f(p.xyx)*vec3f(0.1031, 0.103, 0.0973));
    let v = q+dot(q, q.yzx+33.33);
    return fract((v.x+v.y)*v.z);
}

fn noise(p: vec2f)->f32 {
    let i = floor(p);
    let f = smoothstep(vec2f(0.), vec2f(1.), fract(p));
    return mix(mix(grain(i), grain(i+vec2f(1., 0.)), f.x),
        mix(grain(i+vec2f(0., 1.)), grain(i+vec2f(1.)), f.x), f.y);
}

// Average blocker separation under an orthographic key light. Soft shadows
// for a lifted spoon, tight contact shadows for corn resting on cheese.
fn lightVisibility(p: vec3f, facing: f32)->f32 {
    let uv = p.xy*vec2f(0.5, -0.5)+vec2f(0.5);
    let texels = vec2f(textureDimensions(shadow));
    let depth = p.z-0.00042-0.00038*(1.-facing);
    var separation = 0.;
    var disk = vec2f(1.,0.);
    let rot = mat2x2f(-0.7374,0.6755,-0.6755,-0.7374);
    for (var j = 0;j<12;j++) {
        let offset = sqrt(f32(j))*3.*disk;
        let z = textureLoad(shadow, vec2i(uv*texels+offset), 0);
        separation+=max(0.,depth-z);
        disk = rot*disk;
    }
    let width = clamp(0.9+separation*27.,1.,18.);
    var lit = 0.;
    for (var j = 0;j<24;j++) {
        let offset = disk*sqrt((f32(j)+0.5)/24.)*width;
        lit+=textureSampleCompare(shadow,shadow_sampler,uv+offset/texels,depth);
        disk = rot*disk;
    }
    return lit/24.;
}

fn walnut(xy: vec2f)->vec3f {
    let warp = noise(xy*vec2f(7.,25.));
    let wood = xy.y+warp*0.008+noise(xy*vec2f(21.,62.))*0.0014;
    let streaks = noise(vec2f(xy.x*12., wood*860.));
    let bands = noise(vec2f(xy.x*4., wood*115.));
    let pores = noise(xy*vec2f(300.,1800.));
    let heart = 0.5+0.5*cos(wood*680.+bands*6.);
    return vec3f(0.134,0.064,0.035)*(0.57+0.29*streaks+0.42*bands+0.09*heart+0.06*pores);
}

// The shadow and contact passes only consume the original vertex fields.
struct MovingSurface {
    @builtin(position) clip:vec4f,
    @location(0) world:vec3f,
    @location(1) normal:vec3f,
    @location(2) color:vec4f,
    @location(3) light:vec4f,
    @location(4) thickness:f32,
    @location(5) @interpolate(linear,centroid) back:vec4f,
}
@vertex fn movingVertex(v:Input, @location(4) back:vec4u)->MovingSurface {
    let p = vec4f(v.position,1.);
    return MovingSurface(u.camera*p,v.position,v.normal,v.color,u.light*p,v.thickness,vec4f(back));
}

struct Shaded { @location(0) color:vec4f, @location(1) motion:vec4u }
@fragment fn bowl_light(v:Output, @builtin(front_facing) front:bool,
    @location(5) @interpolate(linear,centroid) back:vec4f)->Shaded {
    return Shaded(shade(v,front),vec4u(round(back)));
}

fn shade(v:Output, front:bool)->vec4f {
    let eye = normalize(u.eye.xyz-v.world);
    // Surface nets may fold at a very thin neck. The interpolated normal
    // remains continuous even when a tiny triangle changes winding.
    let edible = v.thickness!=0.;
    var n = normalize(select(-v.normal, v.normal, front || edible));
    let l = normalize(vec3f(-0.3,-0.2,0.6));
    let hybrid = abs(v.color.a-0.38)<0.001;
    let r = select(v.color.a, 0.35, hybrid);
    // Fade the grooves before their spacing falls below a pixel.
    let across = clamp((r-0.21)/0.008,-1.,1.);
    let resolved = 1.-smoothstep(0.085,0.31,fwidth(across));
    // Color.rgb carries a unit direction times openness for all cheese.
    // Keep a slight longitudinal ripple only on the free, resolved span.
    let cheese = v.thickness>0. && r>=0.2 && r<0.33;
    let openness = clamp(length(v.color.rgb),0.3,1.);
    let axis = v.color.rgb/openness;
    let fiber = (1.-smoothstep(0.218,0.24,r))*(1.-smoothstep(0.00032,0.0036,v.thickness));
    if cheese {
        let grooves = 0.072*sin(10.*across)+0.031*sin(21.*across);
        n = normalize(n+cross(axis,n)*grooves*resolved*fiber);
    }
    var coverage = max(0.,-v.thickness)/0.00073;
    // Only hybrid corn carries the 0.38 material tag. Mesh film, bare
    // kernels, diagnostics, strands and steel retain their own shading.
    if hybrid && u.eye.w>0. {
        let film = screenFilm(v,n);
        n = film.xyz;
        coverage = 1.-(1.-coverage)*(1.-film.w);
    }
    let reflection = reflect(-eye,n);
    let ndl = max(dot(n,l),0.);
    let visibility = lightVisibility(v.light.xyz/v.light.w,ndl);
    let fresnel = pow(1.-clamp(dot(n,eye),0.,1.),4.);
    let softbox = smoothstep(0.60,0.94,reflection.z)*(1.-smoothstep(0.04,0.19,abs(reflection.x+0.32)));
    let strip = smoothstep(0.22,0.8,reflection.y)*(1.-smoothstep(0.07,0.14,abs(reflection.z-0.46)));
    let gloss = pow(max(dot(n,normalize(l+eye)),0.),mix(260.,10.,r));
    var albedo = v.color.rgb;
    let sky = smoothstep(-0.22,0.32,reflection.z);
    let top = max(n.z,0.);
    var ambient = vec3f(0.24,0.205,0.173)+vec3f(0.14,0.156,0.172)*top;
    var shine = 0.46*gloss*visibility+0.068*fresnel+0.116*softbox+0.058*strip;
    if r>0.8 {
        let radius = length(v.world.xy);
        let floor = walnut(v.world.xy)*(0.33+0.64*visibility);
        let vignette = 1.-0.42*smoothstep(0.06,0.215,radius);
        let table = floor*vignette*smoothstep(0.046,0.083,radius);
        // Fade into the camera clear color at grazing angles.
        return vec4f(mix(table,vec3f(0.018,0.025,0.032),smoothstep(0.215,0.48,radius)),1.);
    }
    if r<0.2 {
        let stripe = pow(abs(reflection.y),6.);
        let steel = mix(vec3f(0.14,0.085,0.051),vec3f(0.40,0.49,0.58),sky);
        let bounce = smoothstep(0.81,0.97,dot(reflection,normalize(-v.world)));
        let bare = steel*(0.41+0.50*stripe+0.25*visibility)+vec3f(0.42,0.245,0.04)*bounce+
                   vec3f(softbox+strip+gloss*visibility+fresnel*0.36);
        let wet = smoothstep(0.00010,0.00061,v.thickness);
        let sheen = pow(max(0.,dot(n,normalize(eye+vec3f(-0.5,-0.85,-0.2)))),32.);
        let film = vec3f(0.61,0.53,0.396)*(0.67+0.19*visibility-0.19*n.z)+
                   0.123*fresnel+0.16*strip+0.28*sheen;
        return vec4f(mix(bare,film,wet),1.);
    }
    if cheese {
        albedo = vec3f(1.,0.945,0.80)*openness;
    }
    if v.thickness>0. || albedo.b<=albedo.r {
        // Resolve the optical path per pixel so that the exposed gold, the
        // thin amber edge and the opaque pool meet in a continuous gradient.
        let bulk = v.thickness>0.;
        let opacity = select(smoothstep(0.32,0.93,coverage),smoothstep(0.23,1.14,coverage),hybrid);
        let depth = 0.000021*coverage+0.00072*opacity;
        let path = depth/(0.62+0.38*abs(dot(n,eye)));
        let coat = 1.-exp(-vec3f(5200.,4600.,3800.)*path);
        let glaze = select(1.-exp(-path*8700.), 1., bulk);
        let ivory = vec3f(1.,0.935,0.766)*albedo.r;
        albedo = mix(albedo, ivory, coat);

        // Warm light through short chords and a broader diffuse lobe under
        // the glossy surface. A film on opaque corn has no rear light path.
        let scatter = select(0., 1., bulk)*(1.-smoothstep(0.005,0.010,v.thickness));
        let trans = exp(-vec3f(120.,195.,287.)*max(0.,v.thickness))*scatter;
        let wrap = clamp((dot(n,l)+0.36)/1.36,0.,1.);
        let thin = exp(-373.*max(0.,v.thickness));
        let through = trans*(0.07+0.27*max(-dot(n,l),0.)+0.34*thin)*(0.77+0.23*visibility);
        let bounce = vec3f(0.138,0.104,0.068)*(1.-ndl);
        ambient = vec3f(0.201,0.179,0.150)+vec3f(0.108,0.122,0.138)*top+bounce+through;
        let direct = vec3f(0.633,0.620,0.592)*visibility*mix(ndl,wrap,0.71);

        // Area lights with soft shoulders. Narrower reflections survive
        // only on the slick layer. Keep the shadowed contact line dark.
        let light0 = dot(reflection,normalize(vec3f(-0.45,0.13,0.87)));
        let light1 = dot(reflection,normalize(vec3f(0.62,0.73,0.26)));
        let streak = exp(-17.*(reflection.x+0.34)*(reflection.x+0.34))*smoothstep(0.36,0.92,reflection.z);
        let panel = dot(reflection,normalize(vec3f(-0.64,0.50,0.58)));
        let glint = pow(max(0.,panel),88.);
        let window = 0.74*pow(max(0.,light0),20.)+0.72*pow(max(0.,light1),26.)+streak+1.38*glint;
        let h = max(0.,dot(n,normalize(l+eye)));
        let specular = 0.104*pow(h,33.)+mix(0.24,0.76,glaze)*pow(h,mix(135.,415.,glaze));
        shine = specular*visibility+mix(0.066,0.216,glaze)*window+
            (0.045+0.130*glaze)*fresnel*(0.38+0.62*sky);
        // The exposed skin has a tawny fringe around a deeper toasted
        // center. A strand emerging through it inherits the same pigment.
        let roast = select(0., clamp((r-0.24)/0.08, 0., 1.), cheese);
        let golden = smoothstep(0.18, 0.36, roast);
        let browned = smoothstep(0.37, 0.70, roast);
        let crust = mix(vec3f(1.,0.58,0.16),vec3f(0.55,0.125,0.023),browned);
        albedo*=mix(vec3f(1.),crust,golden);
        shine*=1.-0.44*golden;
        // Narrow wet surfaces reflect a streak of the same window. Only
        // the highlight is anisotropic. Absorption and shadows are shared.
        if cheese && fiber>0. {
            let panelH = eye+normalize(vec3f(-0.88,0.15,0.55));
            let transverse = panelH-axis*dot(panelH,axis);
            let alignment = max(0.,dot(n,transverse)*inverseSqrt(max(dot(transverse,transverse),0.01)));
            let rimH = eye+normalize(vec3f(0.75,0.68,0.42));
            let rim = rimH-axis*dot(rimH,axis);
            let edge = max(0.,dot(n,rim)*inverseSqrt(max(dot(rim,rim),0.01)));
            shine+=fiber*(0.09*pow(alignment,8.)+0.5*pow(alignment,64.)+0.28*pow(edge,42.))*(0.6+0.4*visibility);
        }
        return vec4f(albedo*(ambient+direct)+vec3f(shine)*(0.39+0.61*albedo.r),1.);
    }
    else {
        // Thrown stoneware with a speckled glaze and subtle throwing rings.
        let coord = vec2f(atan2(v.world.y,v.world.x)*0.072,v.world.z);
        let fleck = noise(coord*1530.);
        let rings = sin(coord.y*1680.+noise(coord*62.)*1.5);
        albedo*=0.87+0.20*noise(coord*220.)+0.043*rings-0.60*smoothstep(0.78,0.96,fleck);
        ambient+=0.10;
        shine+=0.045*softbox+0.07*strip+0.028*rings*sky;
        shine*=smoothstep(-0.006,0.010,v.world.z);
    }
    let direct = vec3f(0.81,0.77,0.70)*visibility*ndl;
    return vec4f(albedo*(ambient+direct)+vec3f(max(0.,shine)),1.);
}
