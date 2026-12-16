// Seasoned sand-cast iron. All lengths are in metres. The pan is fixed in
// world space, so the same pores wrap across the lip and into the handle.
fn ironSeeds(k:vec4u)->vec4f {
    let a = (k ^ (k>>vec4u(16u))) * 0x7feb352du;
    let b = (a ^ (a>>vec4u(15u))) * 0x846ca68bu;
    return vec4f(b>>vec4u(8u)) * (1./16777216.);
}

// One sample yields the height and all three partial derivatives. Taking
// the gradient before projection keeps the relief stable at grazing angles.
fn casting(q:vec3f)->vec4f {
    let cell = bitcast<vec3u>(vec3i(floor(q)));
    let stride = vec3u(1597334677u,3812015801u,2798796415u);
    let base = cell.x*stride.x + cell.y*stride.y + cell.z*stride.z;
    let ids = base + vec4u(0u,stride.x,stride.y,stride.x+stride.y);
    let a = ironSeeds(ids);
    let b = ironSeeds(ids+stride.z);
    let f = fract(q);
    let t = f*f*(3.-2.*f);
    let xy = mix(a,b,t.z);
    let row = mix(xy.xz,xy.yw,t.x);
    let dz = b-a;
    let slope = vec3f(mix(xy.y-xy.x,xy.w-xy.z,t.y),row.y-row.x,
                      mix(mix(dz.x,dz.y,t.x),mix(dz.z,dz.w,t.x),t.y));
    return vec4f(slope*6.*f*(1.-f),mix(row.x,row.y,t.y));
}

// GGX with height-correlated Smith masking. Includes the incident cosine.
// Use a finite source width so the oil film never becomes a point mirror.
fn ironSpecular(nv:f32, nl:f32, nh:f32, rough:f32)->f32 {
    let a2 = rough*rough*rough*rough + 0.004;
    let d = 1.+nh*nh*(a2-1.);
    let mask = nl*sqrt(nv*nv*(1.-a2)+a2) + nv*sqrt(nl*nl*(1.-a2)+a2);
    return (0.5/3.141593)*nl*a2 / (d*d*max(mask,0.0001));
}

fn castIron(p:vec3f, normal:vec3f, mask:vec3f, eye:vec3f, l:vec3f, visibility:f32)->vec3f {
    let inside = mask.y;
    let grip = mask.z;
    let pixel = 2./(TARGET_HEIGHT*length(transpose(u.camera)[1].xyz));
    let view = -normalize(transpose(u.camera)[2].xyz);
    let footprint = pixel/max(0.10,abs(dot(view,normal)));
    var patina = 0.5;
    var wear = 0.;
    var pits = 0.;
    var grain = 0.;
    var slope = vec3f(0.);
    var unresolved = 0.;
    if enabled(FX_CastIron) {
        // Uneven seasoning at centimetre scale over a sand mould imprint.
        // Rotate the fine octave so the foundry grains have no shared axes.
        let clouds = casting(p*94.).w;
        let sand = casting(p*1480.);
        let rotation = mat3x3f(vec3f(2.,2.,-1.),vec3f(-1.,2.,2.),vec3f(2.,-1.,2.))*(1./3.);
        let tooth = casting(rotation*p*3450.);
        let coarse = 1.-smoothstep(0.00028,0.00098,footprint);
        let fine = 1.-smoothstep(0.00012,0.00047,footprint);
        unresolved = 1.-0.4*coarse-0.6*fine;
        grain = 0.61*(sand.w-0.5)*coarse + 0.80*(tooth.w-0.5)*fine;
        pits = (1.-smoothstep(0.02,0.22,tooth.w+0.12*sand.w))*fine;
        slope = 0.085*coarse*sand.xyz + (0.11+0.18*pits)*fine*(transpose(rotation)*tooth.xyz);
        patina = smoothstep(0.1,0.93,clouds+0.18*grain);
        // The high points of the rolled edge lose their seasoning first.
        wear = mask.x*smoothstep(0.15,0.96,0.25+grain+0.46*(1.-patina));
    }

    // A thin baked oil coat darkens the iron. Handling burnishes the top
    // of the grip, while repeated frying fills the pores in the cooking face.
    let rubbed = grip*smoothstep(0.078,0.118,length(p.xy))*max(normal.z,0.);
    let oil = clamp(0.08+0.21*patina+0.60*inside+0.19*rubbed-0.19*pits,0.,1.);
    let rough = clamp(0.71-0.38*oil-0.38*wear-0.11*rubbed+0.11*unresolved-0.06*grain,0.26,0.86);
    let micro = slope-normal*dot(normal,slope);
    let n = normalize(normal-micro*(1.-0.36*rubbed-0.48*wear));
    let cavity = (1.-0.41*pits)*(1.+0.36*grain);
    let black = mix(vec3f(0.033,0.028,0.027),vec3f(0.019,0.014,0.012),patina);
    let oxide = mix(black,vec3f(0.023,0.022,0.027),grip*0.7);
    let base = mix(oxide,vec3f(0.076,0.072,0.066),wear)*cavity;
    if !enabled(FX_Lighting) { return base; }

    let nv = clamp(dot(n,eye),0.035,1.);
    let nl = max(0.,dot(n,l));
    let h = normalize(eye+l);
    let nh = clamp(dot(n,h),0.,1.);
    let grazing = select(0.,pow(1.-nv,5.),enabled(FX_Fresnel));
    let f0 = mix(vec3f(0.033),vec3f(0.29,0.276,0.26),wear);
    let contact = smoothstep(-0.005,0.006,p.z);
    let side = 1.-abs(normal.z);
    let facing = smoothstep(-0.64,0.85,dot(n.xy,normalize(l.xy)));
    let corkLight = vec3f(0.036,0.013,0.003)*side*(1.-grip)*(1.-inside)*(0.19+0.94*facing);
    let cornLight = vec3f(0.026,0.012,0.003)*inside*(0.40+0.60*side);
    let ambient = vec3f(0.30,0.275,0.26)+vec3f(0.16,0.18,0.23)*max(0.,n.z);
    var color = base*(ambient+vec3f(0.77,0.73,0.69)*visibility*nl);
    color += (corkLight+cornLight)*cavity*(0.66+0.34*patina);

    if enabled(FX_Specular) {
        let key = ironSpecular(nv,nl,nh,rough);
        color += vec3f(1.,0.96,0.90)*f0*(1.65*key*visibility*cavity);
    }
    if enabled(FX_Reflections) {
        // A cool strip of sky above the counter, and the bright reflection
        // of the counter itself across the far, oily inner wall.
        let r = reflect(-eye,n);
        let blur = rough*rough;
        let window = pow(max(0.,dot(r,normalize(vec3f(-0.73,0.41,0.55)))),8./blur);
        let strip = pow(max(0.,dot(r,normalize(vec3f(0.38,0.91,0.18)))),4./blur);
        let counter = pow(max(0.,dot(r,normalize(vec3f(-0.39,-0.83,-0.41)))),5./blur);
        let edge = pow(max(0.,dot(r,normalize(vec3f(-0.82,-0.07,-0.57)))),14./blur);
        let room = vec3f(0.048,0.045,0.047)+vec3f(0.08,0.09,0.12)*smoothstep(-0.4,0.8,r.z);
        let sky = vec3f(0.82,0.90,1.)*(2.35*window+0.83*strip);
        let bounce = vec3f(1.,0.96,0.90)*((0.2+14.*inside)*counter + 1.87*edge);
        let reflection = room + (sky+bounce)*(1.-0.84*blur);
        let fresnel = f0+(1.-f0)*grazing*(1.-rough);
        color += fresnel*reflection*cavity*(0.57+0.43*visibility);
    }
    return color*(0.39+0.61*contact);
}
