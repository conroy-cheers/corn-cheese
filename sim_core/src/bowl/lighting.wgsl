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
    if !enabled(FX_Lighting) || !enabled(FX_Shadows) { return 1.; }
    let uv = p.xy*vec2f(0.5, -0.5)+vec2f(0.5);
    let texels = vec2f(textureDimensions(shadow));
    let depth = p.z-0.00042-0.00038*(1.-facing);
    if !enabled(FX_SoftShadows) {
        return textureSampleCompareLevel(shadow,shadow_sampler,uv,depth);
    }
    var separation = 0.;
    var disk = vec2f(1.,0.);
    let rot = mat2x2f(-0.7374,0.6755,-0.6755,-0.7374);
    let reduced = FAST && enabled(FX_FastShadows);
    let blockers = select(12,6,reduced);
    let samples = select(24,12,reduced);
    for (var j = 0;j<blockers;j++) {
        let offset = sqrt(f32(j)*12./f32(blockers))*3.*disk;
        let z = textureLoad(shadow, vec2i(uv*texels+offset), 0);
        separation+=max(0.,depth-z);
        disk = rot*disk;
    }
    let width = clamp(0.9+separation*(324./f32(blockers)),1.,18.);
    var lit = 0.;
    for (var j = 0;j<samples;j++) {
        let offset = disk*sqrt((f32(j)+0.5)/f32(samples))*width;
        lit+=textureSampleCompare(shadow,shadow_sampler,uv+offset/texels,depth);
        disk = rot*disk;
    }
    return lit/f32(samples);
}

fn marble(xy: vec2f)->vec3f {
    let uv = vec2f(xy.x+xy.y*0.64,xy.y-xy.x*0.64);
    let stone = noise(uv*9.);
    let veins = noise(uv*vec2f(7.,24.) + 0.84*stone + 0.09*noise(uv*87.));
    let d = abs(veins-0.59);
    let vein = (1.-smoothstep(0.,0.084,d))*(1.-smoothstep(0.20,0.72,stone));
    return vec3f(0.94+0.11*stone)-vec3f(0.095,0.084,0.066)*vein;
}

fn cork(p:vec3f, n:vec3f, pixel:f32)->vec3f {
    var uv = p.xy;
    if abs(n.z)<0.72 {
        uv = vec2f(0.085*atan2(p.y+0.009,p.x+0.003),p.z);
    }
    let chip = noise(uv*740.+noise(uv*352.)*0.79);
    let grit = noise(uv*2230.)-0.5;
    let pores = 1.-smoothstep(0.00025,0.00082,pixel);
    let crumb = smoothstep(0.67,0.86,chip+0.27*grit);
    let pits = 1.-smoothstep(0.05,0.27,chip+0.30*grit);
    let shade = 0.91+0.20*chip+0.29*crumb-0.42*pits+pores*0.67*grit;
    return vec3f(shade,shade+0.08*crumb,shade+0.21*crumb);
}

// A filtered room reflection for polished steel. The warm lower hemisphere
// is anchored to the table, with separate bands for the skillet and food.
fn steelRoom(p: vec3f, r: vec3f, blur: f32)->vec3f {
    let down = max(-r.z, 0.01);
    let hit = p.xy + r.xy * max(0., p.z - 0.018) / down;
    let radius = length(hit);
    let footprint = 0.006 + (0.04 + blur) * abs(p.z - 0.018) / down;
    let table = mix(vec3f(0.42,0.24,0.11),vec3f(0.86,0.88,0.91),
        smoothstep(0.085-footprint,0.085+footprint,radius))*(0.56+0.44*down);
    let bowl = mix(vec3f(0.039,0.038,0.037), table,
        smoothstep(0.074-footprint,0.074+footprint,radius));
    let food = vec3f(0.79,0.54,0.22) * (0.7 + 0.3*down);
    let lower = mix(food,bowl,smoothstep(0.061-footprint,0.061+footprint,radius));
    let ceiling = vec3f(0.40,0.45,0.51) * (0.35 + 0.65*r.z);
    let room = mix(lower,ceiling,smoothstep(-0.12,0.23,r.z));
    let horizon = 0.7 * (1.-smoothstep(0.,0.27,abs(r.z-0.04)));

    // Broad window, narrow fill and a dark flag. Blur the reflections
    // across subpixel sections of the rolled lip as its normals turn.
    let band = dot(r, normalize(vec3f(1.,0.38,-0.17)));
    let window = smoothstep(-0.95,-0.34,band)*(1.-smoothstep(-0.20,-0.08,band));
    let frame = 1.-smoothstep(0.015,0.059,abs(band+0.48));
    let fill = 1.-smoothstep(0.025,0.12,abs(band-0.76));
    let flag = smoothstep(0.11,0.33,band)*(1.-smoothstep(0.43,0.68,band));
    let upper = smoothstep(-0.16,0.22,r.z);
    let light = vec3f(0.70,0.77,0.82)*window*(1.-0.63*frame) + vec3f(0.71,0.59,0.46)*fill;
    let sharp = room*(1.-horizon)*(1.-0.80*flag*upper) + light*upper;
    let soft = mix(vec3f(0.22,0.18,0.16),vec3f(0.53,0.57,0.61),0.5+0.5*r.z);
    return mix(sharp,soft,smoothstep(0.11,1.1,blur));
}

// The shadow and contact passes only consume the original vertex fields.
struct MovingSurface {
    // Depth prepass and shading must agree even across pipeline optimizations.
    @invariant @builtin(position) clip:vec4f,
    @location(0) world:vec3f,
    @location(1) normal:vec3f,
    @location(2) color:vec4f,
    @location(3) light:vec4f,
    @location(4) thickness:f32,
    @location(5) @interpolate(linear,centroid) back:vec4f,
    @location(6) bary:vec4f,
}
@vertex fn movingVertex(v:Input, @location(4) back:vec4u, @builtin(vertex_index) index:u32)->MovingSurface {
    let p = vec4f(v.position,1.);
    var clip = u.camera*p;
    if FAST && enabled(FX_StrandWidth) && back.w>0u && back.w<0xff00u && v.thickness>0. {
        // Give subpixel threads continuous coverage at one sample per pixel.
        // The camera is orthographic. Keep actual thickness for transmission
        // and leave the shadow, coating and contact geometry alone.
        let pixel = 2./(TARGET_HEIGHT*length(transpose(u.camera)[1].xyz));
        let expand = max(0.,0.64*pixel-0.5*v.thickness);
        clip += u.camera*vec4f(v.normal*expand,0.);
    }
    // Shift alternate rows by two slots so any triangle in a sheet cell
    // uses distinct corners. Consecutive triples in the unindexed cheese
    // also work because a sheet row has a multiple of three vertices.
    let slot = (index + 2u*(index/SHEET_SIDE)) & 3u;
    let tagged = back.w==0u && back.x>0u && back.x<=4u && back.y==0u;
    let bary = corner(select(slot,back.x-1u,tagged));
    return MovingSurface(clip,v.position,v.normal,v.color,u.light*p,v.thickness,vec4f(back),bary);
}

struct Shaded { @location(0) color:vec4f, @location(1) motion:vec4u }
@fragment fn bowl_light(v:Output, @builtin(front_facing) front:bool,
    @location(5) @interpolate(linear,centroid) back:vec4f, @location(6) bary:vec4f)->Shaded {
    var rgb = shade(v,front);
    if u.reveal.table < 1. {
        rgb = opening(v, bary, rgb);
    }
    return Shaded(rgb,vec4u(round(back)));
}

// Keep the regular depth test so hidden triangle edges stay hidden.
fn opening(v:Output, bary:vec4f, lit:vec4f)->vec4f {
    let r = v.color.a;
    var weight = u.reveal.cheese;
    if r > 0.87 {
        weight = u.reveal.table;
    } else if r > 0.8 {
        weight = u.reveal.cork;
    } else if r > 0.6 {
        weight = u.reveal.iron;
    } else if r < 0.2 {
        weight = u.reveal.spoon;
    } else if r > 0.33 {
        weight = u.reveal.corn;
    }
    let white = select(wire(bary),0.,r>0.87);
    let ink = white*(1.-sqrt(weight));
    return vec4f(lit.rgb*weight+vec3f(ink*ink),1.);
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
    if cheese && enabled(FX_Grooves) {
        let grooves = 0.072*sin(10.*across)+0.031*sin(21.*across);
        n = normalize(n+cross(axis,n)*grooves*resolved*fiber);
    }
    var coverage = max(0.,-v.thickness)/0.00073;
    // Only hybrid corn carries the 0.38 material tag. Mesh film, bare
    // kernels, diagnostics, strands and steel retain their own shading.
    if hybrid && u.eye.w>0. {
        let film = screenFilm(v,n);
        if enabled(FX_ContactNormals) { n = film.xyz; }
        coverage = 1.-(1.-coverage)*(1.-film.w);
    }
    let reflection = reflect(-eye,n);
    let reflectionWidth = length(fwidth(reflection));
    let ndl = max(dot(n,l),0.);
    let visibility = lightVisibility(v.light.xyz/v.light.w,ndl);
    let highlights = select(0.,1.,enabled(FX_Specular));
    let reflections = select(0.,1.,enabled(FX_Reflections));
    let fresnel = select(0.,pow(1.-clamp(dot(n,eye),0.,1.),4.),enabled(FX_Fresnel));
    let softbox = reflections*smoothstep(0.60,0.94,reflection.z)*(1.-smoothstep(0.04,0.19,abs(reflection.x+0.32)));
    let strip = reflections*smoothstep(0.22,0.8,reflection.y)*(1.-smoothstep(0.07,0.14,abs(reflection.z-0.46)));
    let gloss = highlights*pow(max(dot(n,normalize(l+eye)),0.),mix(260.,10.,r));
    var albedo = v.color.rgb;
    let sky = smoothstep(-0.22,0.32,reflection.z);
    let top = max(n.z,0.);
    var ambient = vec3f(0.24,0.205,0.173)+vec3f(0.14,0.156,0.172)*top;
    var shine = 0.46*gloss*visibility+0.068*fresnel+0.116*softbox+0.058*strip;
    if r>0.8 {
        let mat = r<0.87;
        if enabled(FX_TableTexture) {
            if mat {
                let pixel = 2./(TARGET_HEIGHT*length(transpose(u.camera)[1].xyz));
                albedo *= cork(v.world,n,pixel/max(0.1,abs(dot(n,eye))));
            } else {
                albedo *= marble(v.world.xy);
            }
        }
        if !enabled(FX_Lighting) { return vec4f(albedo,1.); }
        if mat {
            let contact = select(1.,0.48+0.52*smoothstep(0.061,0.076,length(v.world.xy)),enabled(FX_Bowl));
            return vec4f(albedo*(0.38+0.88*ndl*visibility)*contact,1.);
        }
        // Outside the light frustum a clamped shadow sample can project
        // the edge of the map across the table in a low camera view.
        let edge = max(abs(v.light.x),abs(v.light.y))/v.light.w;
        let contact = 0.65+0.35*smoothstep(0.084,0.093,length(v.world.xy+vec2f(0.003,0.009)));
        let daylight = 1.-0.12*smoothstep(-0.06,0.16,v.world.x);
        let table = albedo*daylight*contact*(0.59+0.45*mix(visibility,1.,smoothstep(0.94,1.,edge)));
        // Fade into the camera clear color at grazing angles.
        return vec4f(mix(table,vec3f(0.018,0.025,0.032),smoothstep(0.24,0.75,length(v.world.xy))),1.);
    }
    if abs(r-0.68)<0.001 {
        return vec4f(castIron(v.world, n, v.color.rgb, eye, l, visibility),1.);
    }
    if r<0.2 {
        let environment = steelRoom(v.world,reflection,reflectionWidth)*(0.72+0.28*visibility);
        let resolve = 1.-smoothstep(0.07,0.55,reflectionWidth);
        let bright = select(albedo*(0.31+0.55*ndl*visibility),environment,enabled(FX_Reflections))+
                     vec3f((0.28*softbox+0.32*strip+0.58*gloss*visibility)*resolve+fresnel*0.21);
        // Roll off the peak instead of clipping the ridges to featureless white.
        let peak = max(bright.r,max(bright.g,bright.b));
        let excess = max(0.,peak-0.64);
        let bare = bright * ((peak-excess+excess/(1.+2.7*excess))/max(peak,0.001));
        let wet = smoothstep(0.00010,0.00061,v.thickness);
        if !enabled(FX_Lighting) { return vec4f(mix(albedo,vec3f(1.,0.945,0.80),wet),1.); }
        let sheen = highlights*pow(max(0.,dot(n,normalize(eye+vec3f(-0.5,-0.85,-0.2)))),32.);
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
        let scatter = select(0., 1., bulk && enabled(FX_Transmission))*(1.-smoothstep(0.005,0.010,v.thickness));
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
        shine = highlights*specular*visibility+reflections*mix(0.066,0.216,glaze)*window+
            (0.045+0.130*glaze)*fresnel*(0.38+0.62*sky);
        // The exposed skin has a tawny fringe around a deeper toasted
        // center. A strand emerging through it inherits the same pigment.
        let roast = select(0., clamp((r-0.24)/0.08, 0., 1.), cheese && enabled(FX_Browning));
        let golden = smoothstep(0.29, 0.48, roast);
        let browned = smoothstep(0.45, 0.80, roast);
        let crust = mix(vec3f(1.,0.59,0.055),vec3f(0.87,0.264,0.008),browned);
        albedo*=mix(vec3f(1.),crust,golden);
        if !enabled(FX_Lighting) { return vec4f(albedo,1.); }
        shine*=1.-0.44*golden;
        // Narrow wet surfaces reflect a streak of the same window. Only
        // the highlight is anisotropic. Absorption and shadows are shared.
        if enabled(FX_FiberGlints) && cheese && fiber>0. {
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
    if !enabled(FX_Lighting) { return vec4f(albedo,1.); }
    let direct = vec3f(0.81,0.77,0.70)*visibility*ndl;
    return vec4f(albedo*(ambient+direct)+vec3f(max(0.,shine)),1.);
}

// The pool sheet has no sides. Its parcels cast shadows from the light's
// perspective. The lifted mesh casts directly in the geometry pass.
struct SphereShadow {
    @builtin(position) position:vec4f,
    @location(0) radial:vec2f,
    @location(1) radius:f32,
}
@vertex fn sphereShadow(@location(0) sphere:vec4f, @builtin(vertex_index) i:u32)->SphereShadow {
    let j=select(i,6u-i,i>=3u);
    let corner=vec2f(f32(j&1u),f32(j>>1u))*2.-1.;
    let rows=transpose(u.light);
    let r=1.75*sphere.w;
    let xy=r*vec2f(length(rows[0].xyz),length(rows[1].xyz));
    let p=u.light*vec4f(sphere.xyz,1.);
    return SphereShadow(p+vec4f(xy*corner,0.,0.),corner,r*length(rows[2].xyz));
}
@fragment fn sphereDepth(s:SphereShadow)->@builtin(frag_depth) f32 {
    let d=1.-dot(s.radial,s.radial);
    if d<0. { discard; }
    return s.position.z-s.radius*sqrt(d);
}
