// Volumetric clouds: a port of Sky.exe's CloudFluffyUndulate fragment shader.
// The cloud surface is sphere-traced through a signed distance field. Each
// sample point is lifted by the undulation wave (u_cloudUndulationScale) and
// the distance is eroded by wind-scrolled 3D noise, which is what makes the
// clouds boil and drift like steam. Lighting uses the baked cloud light plus
// five distance samples towards the sun, with the game's constants.

struct CloudParams {
    origin: vec4f,  // xyz = world position of voxel (0,0,0), w = voxel size
    size: vec4f,    // xyz = world size of the grid, w = lighting voxel size
    wind: vec4f,    // xyz = noise scroll offset (u_cloudWindScrollSpace), w = noise strength (u_cloudWindMoveNoise.w)
    mat: vec4f,     // rgb = cloud colour (u_cloudMat), w = sun-shadow density
};

@group(1) @binding(0) var sdf_tex: texture_3d<f32>;
@group(1) @binding(1) var noise_tex: texture_3d<f32>;
@group(1) @binding(2) var light0_tex: texture_3d<f32>;
@group(1) @binding(3) var light1_tex: texture_3d<f32>;
@group(1) @binding(4) var clamp_samp: sampler;
@group(1) @binding(5) var repeat_samp: sampler;
@group(1) @binding(6) var<uniform> cloud: CloudParams;

struct FsOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> FsOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    var o: FsOut;
    o.clip = vec4f(p * 2.0 - vec2f(1.0), 0.0, 1.0);
    o.uv = vec2f(p.x, 1.0 - p.y);
    return o;
}

// u_sineLUT is a table of sin(2 pi u); the shader indexes it with radians / 2 pi.
fn sine_lut(a: vec2f) -> vec2f {
    return vec2f(sin(a.x), sin(a.y)) * 0.5 + vec2f(0.5);
}

fn noise(p: vec3f) -> f32 {
    return textureSampleLevel(noise_tex, repeat_samp, p, 0.0).x;
}

// The game's undulation: two sine-table lookups driven by time and position.
fn undulation_waves(p: vec3f) -> vec4f {
    let t = frame.eye.w;
    let a = sine_lut(vec2f(0.09325 * t + 0.13 * (0.2 * p.x + p.y), 0.1865 * t + 0.065 * (0.2 * p.y - p.z)));
    let b = sine_lut(vec2f(0.373 * t + 0.0325 * (0.2 * p.z - p.x), 1.352 * t + p.y * 0.2));
    return vec4f(a, b);
}

// Distance to the eroded, undulating cloud surface (CloudFluffyUndulate's map()).
fn cloud_distance(p_in: vec3f) -> f32 {
    let u = frame.misc.z;
    let w = undulation_waves(p_in);
    var p = p_in;
    p.y = p.y + u * ((0.25 * w.x + 0.5 * w.y + w.z) - 1.0) * 2.0;
    let g = (p - cloud.origin.xyz) / cloud.size.xyz + 0.5 * cloud.origin.w / cloud.size.xyz;
    if any(g < vec3f(0.0)) || any(g > vec3f(1.0)) {
        return 4.0 * cloud.origin.w;
    }
    let d = textureSampleLevel(sdf_tex, clamp_samp, g, 0.0).x;
    // Erosion: - strength * noise((p - wind) * 0.5 / 64 * 6) - 0.3 * undulation * wave.
    let n = noise((p - cloud.wind.xyz) * 0.046875);
    return d - cloud.wind.w * n - 0.3 * u * w.w;
}

struct CloudOut {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_clouds(i: FsOut) -> CloudOut {
    let ndc = vec4f(i.uv.x * 2.0 - 1.0, 1.0 - i.uv.y * 2.0, 1.0, 1.0);
    let h = frame.inv_view_proj * ndc;
    let rd = normalize(h.xyz / h.w);
    let ro = frame.eye.xyz;
    // Ray against the volume's box.
    let lo = cloud.origin.xyz - vec3f(cloud.origin.w);
    let hi = lo + cloud.size.xyz + vec3f(cloud.origin.w);
    let inv = 1.0 / rd;
    let t0 = (lo - ro) * inv;
    let t1 = (hi - ro) * inv;
    let tmin = max(max(min(t0.x, t1.x), min(t0.y, t1.y)), max(min(t0.z, t1.z), 0.0));
    let tmax = min(min(max(t0.x, t1.x), max(t0.y, t1.y)), max(t0.z, t1.z));
    if tmin >= tmax {
        discard;
    }
    // Sphere trace; the hit tolerance grows with distance like a pixel cone.
    let cone = 1.5 * frame.viewport.w * 2.0;
    var t = tmin + hash13(vec3f(i.clip.xy, frame.eye.w)) * 0.25;
    // A camera inside a cloud sees out of it (the game keeps the player out
    // of clouds; a free camera should not be blinded by one).
    for (var s = 0; s < 64; s++) {
        let d = cloud_distance(ro + rd * t);
        if d > 0.0 || t > tmax {
            break;
        }
        t += max(-d, 0.5);
    }
    var hit = false;
    for (var s = 0; s < 160; s++) {
        if t > tmax {
            break;
        }
        let d = cloud_distance(ro + rd * t);
        if d <= max(t * cone, 0.02) {
            hit = true;
            break;
        }
        t += max(d, 0.05);
    }
    if !hit {
        discard;
    }
    let p = ro + rd * t;

    // Baked cloud light at the hit (v_light0 / v_light1 encoding).
    let lg = (p - cloud.origin.xyz) / (cloud.size.w * vec3f(textureDimensions(light0_tex))) + 0.5 / vec3f(textureDimensions(light0_tex));
    let l0 = textureSampleLevel(light0_tex, clamp_samp, lg, 0.0);
    let l1 = textureSampleLevel(light1_tex, clamp_samp, lg, 0.0);
    let irr = (l0.rgb * l0.rgb) / max(l0.a, 1e-4);
    let sun_mix = l1.x;
    let sun_vis = l1.y * l1.y;
    let point = l1.w * exp2(255.0 * l1.z - 128.0);

    // Five distance samples towards the sun.
    let to_sun = -frame.sun_dir.xyz;
    let d1 = cloud_distance(p + to_sun * 0.3125);
    let d2 = cloud_distance(p + to_sun * 0.625);
    let d3 = cloud_distance(p + to_sun * 1.25);
    let d4 = cloud_distance(p + to_sun * 2.5);
    let d5 = cloud_distance(p + to_sun * 5.0);
    let k = abs(cloud.mat.w);
    let occ_sum = k * (max(0.05 - 0.35 * d1, 0.0) + max(0.05 - 0.7 * d2, 0.0) + max(0.05 - 0.7 * d3, 0.0)
        + max(0.05 - 0.7 * d4, 0.0) + max(0.05 - 0.7 * d5, 0.0));
    let shadow = exp2(-2.75 * sqrt(occ_sum));

    let q = p - cloud.wind.xyz;
    let mixf = pow(max(sun_mix, 1e-4), 1.0 + (noise(q * 1.845 * 0.09375) - 0.5) / (t * 0.03 + 1.5));
    let ambient = irr * mix(frame.sky_color.rgb, frame.sun_color.rgb, mixf) + frame.point_light.rgb * point;
    let detail = 0.5 * noise(q * 0.5 * 0.09375) + 0.5;
    let wisp = exp2(-0.65 * (cloud.wind.w * noise(q * 0.2345 * 0.09375) * 2.0 + 3.0));
    let inner = 5.0 * exp2(-3.0 * (1.0 + wisp) * detail);
    let lit = sun_vis * shadow;
    let g = mix(0.2, 0.005, lit);
    // Forward-scattering phase towards the sun.
    let phase = 5.0 * ((g / (g - (dot(rd, to_sun) - 1.0))) / (g * log(2.0 / g + 1.0))) * shadow;
    let sun = frame.sun_color.rgb;
    let body = ambient * mix(0.75, detail, 0.8 * sun_vis + 0.2) * (vec3f(1.5 * wisp * inner + 1.0) + sun * (0.5 * mixf * shadow))
        + sun * sun_vis * (shadow * inner + (0.5 * sun_vis + 0.5) * phase);
    let glow = (25.0 / max(4.0, t)) * (sun * (lit * phase) + ambient * (2.0 * wisp * wisp));
    let color = glow + cloud.mat.rgb * body;

    var o: CloudOut;
    o.color = vec4f(color, 1.0);
    let clip = frame.view_proj * vec4f(p, 1.0);
    o.depth = clip.z / clip.w;
    return o;
}
