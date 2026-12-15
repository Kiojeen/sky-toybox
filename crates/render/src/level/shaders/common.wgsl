// Shared declarations. Lighting terms follow the game's own shaders
// (MeshSh, RockFaceSh, SandSh, GrassSh, FogUpsample); comments name the
// game uniform each input corresponds to.

struct Frame {
    view_proj: mat4x4f,
    inv_view_proj: mat4x4f, // inverse of proj * view rotation: NDC -> eye-relative world
    eye: vec4f,            // xyz = u_eyePos, w = time (s)
    sun_dir: vec4f,        // xyz = u_sunDir (direction light travels), w = u_sunSizeIntMoonPhase.z
    sun_color: vec4f,      // u_sunColor
    sky_color: vec4f,      // u_averageSkyColor
    atmo_sun: vec4f,       // rgb = u_atmosphereSunColor, w = u_atmosphereSample
    skybox_color: vec4f,   // rgb = u_averageSkyboxColor, w = u_atmosphereDensity
    fog: vec4f,            // x = fog density, y = fog height, z = bright-pixel fog bypass, w = fog enabled
    point_light: vec4f,    // u_pointLight
    earth: vec4f,          // u_earthPosRad
    tints: array<vec4f, 5>, // atmosphere LUT, index 0 = bottom .. 4 = top
    viewport: vec4f,       // width, height, 1/width, 1/height
    misc: vec4f,           // x = exposure scale, y = night (0..1), z = cloud undulation, w = previous frame valid
    sun: vec4f,            // xy = u_sunSizeIntMoonPhase.xy (size, intensity), zw = u_sunAccess
    prev_view_proj: mat4x4f, // last frame's unjittered eye-relative view-projection (u_viewProjOld)
    taa: vec4f,            // xyz = eye - last eye, w = weight of this frame (1 = no history, < 0 = plain average)
};

struct Object {
    model: mat4x4f,
    params: vec4f,  // diffuse1 scale, normal scale, diffuse2 offset xy
    tint: vec4f,    // u_color (rgba)
    info: vec4u,    // x = family, y = flags (1 = selected), z = 1 for a CloudCard, 2 for a see-through shader, 3 for one with two textures, w = single-channel textures
    anim: vec4f,    // xy = u_uvScroll (per second), z = 1 - u_alphaFade
    fade: vec4f,    // x = u_scatter, y = softness against solid things (m, 0 = none), zw = clear and full distance (m)
    glow: vec4f,    // xyz = u_selfLit, w = power of a beam's fade along its length
    uv: vec4f,      // xy = scale, zw = offset (see-through shaders)
    uv2: vec4f,     // xy = offset of their second texture, zw = how far that moves per second
};

struct Layer {
    color: vec4f,   // rgb = u_matColor, w = u_matUvScale
    pbr: vec4f,     // x = metalness, y = roughness, z = kind, w = material id
    info: vec4u,    // x = flags (1 = selected), y = single-channel textures
    moved: mat4x4f, // from where the vertices were baked to where they are now
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<storage, read> objects: array<Object>;
@group(0) @binding(3) var<storage, read> layers: array<Layer>;

const PI: f32 = 3.14159265;
const FLAG_SELECTED: u32 = 1u;

// A texel of material texture `index`; `single` has a bit for each one that stores a single
// channel, which stands for all four.
fn spread(texel: vec4f, single: u32, index: u32) -> vec4f {
    return select(texel, texel.rrrr, ((single >> index) & 1u) != 0u);
}

// A lit colour with the selection's slow blue pulse over it.
fn highlight(color: vec3f) -> vec3f {
    let pulse = 0.5 + 0.5 * sin(frame.eye.w * 5.0);
    let blue = vec3f(0.35, 0.75, 1.0) * max(luminance(frame.sky_color.rgb + frame.sun_color.rgb), 0.05) * 2.0;
    return mix(color, blue, 0.35 + 0.25 * pulse);
}

fn decode_light0(l0: vec4f, l1: vec4f) -> vec4f {
    // v_light0: baked irradiance, sky/sun mix and point-light intensity.
    let irr = (l0.rgb * l0.rgb) / max(l0.a, 1e-4) * mix(frame.sky_color.rgb, frame.sun_color.rgb, l1.x);
    return vec4f(irr, l1.w * exp2(255.0 * l1.z - 128.0));
}

fn decode_light2(l2: vec4f) -> vec4f {
    return vec4f(l2.xyz * 2.007874 - vec3f(1.007874), l2.w);
}

fn luminance(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

fn fresnel(spec: vec3f, v_dot_h: f32) -> vec3f {
    return mix(spec, vec3f(1.0), pow(clamp(1.0 - v_dot_h, 0.0, 0.999), 5.0));
}

// The game's GGX distribution * height-correlated visibility (alpha = roughness).
fn ggx(n_dot_h: f32, n_dot_v: f32, n_dot_l: f32, r: f32) -> f32 {
    let a2 = r * r;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    let vis_v = n_dot_v + sqrt((n_dot_v - n_dot_v * a2) * n_dot_v + a2);
    let vis_l = n_dot_l + sqrt((n_dot_l - n_dot_l * a2) * n_dot_l + a2);
    return n_dot_l * (a2 / (d * d)) / max(vis_v * vis_l, 1e-5);
}

// Unpacks the game's two-channel tangent normals.
fn unpack_normal(xy: vec2f) -> vec3f {
    let t = xy * 2.0078125 - vec2f(1.0078125);
    let d = dot(t, t);
    if d <= 0.9975586 {
        return vec3f(t, sqrt(1.0 - d));
    }
    return vec3f(t * (0.9985352 * inverseSqrt(d)), 0.0447);
}

// Ambient + directional baked lighting shared by MeshSh and RockFaceSh.
// Returns the term multiplied by (light0 + point light).
fn ambient_term(albedo: vec3f, metal: f32, spec_color: vec3f, n: vec3f, v: vec3f, l2: vec4f, occ: f32, rough: f32) -> vec3f {
    let to_sun = -frame.sun_dir.xyz;
    let dir_light = l2.xyz * occ;
    let k = pow(clamp((length(dir_light) - 0.6) * 2.5, 0.0, 1.0), 4.0);
    let ld = normalize(dir_light + n * 0.1);
    let n_dot_v = max(dot(n, v), 0.0);
    // Environment BRDF approximation (game constants).
    let c = vec4f(1.0416666, 0.475, 0.018229166, 0.25) * (1.0 - rough);
    let ab = c.zw + vec2f(-0.015625, 0.75);
    let a = c.x * min(c.y, exp2(-9.28 * n_dot_v)) + ab.x;
    let env_spec = clamp(vec3f(a) + spec_color * (ab.y - a), vec3f(0.0), vec3f(1.0));
    let r2 = min(0.2 * (1.0 - k) + rough, 1.0);
    let h2 = normalize(v + ld);
    let dir_spec = fresnel(spec_color, dot(v, h2)) * ggx(max(dot(n, h2), 0.0), n_dot_v, max(dot(n, ld), 0.0), r2);
    let back = albedo * 5.0 * pow(max(dot(-v, to_sun), 0.0), 8.0) * max(dot(-n, to_sun), 0.0);
    return albedo * (1.0 - metal) + mix(mix(env_spec, dir_spec, k), back, l2.w);
}

fn sun_term(albedo: vec3f, metal: f32, spec_color: vec3f, n: vec3f, v: vec3f, rough: f32) -> vec3f {
    let l = -frame.sun_dir.xyz;
    let n_dot_l = max(dot(n, l), 0.0);
    let h = normalize(v + l);
    let spec = fresnel(spec_color, dot(v, h)) * ggx(max(dot(n, h), 0.0), max(dot(n, v), 0.0), n_dot_l, rough);
    return albedo * (1.0 - metal) * n_dot_l + spec;
}

// ---------------------------------------------------------------------------
// Atmosphere (port of FogUpsample's analytic scattering).

fn atmosphere_lut(t: f32) -> vec3f {
    let x = clamp(t, 0.0, 1.0) * 4.0;
    let i = min(u32(x), 3u);
    return mix(frame.tints[i].rgb, frame.tints[i + 1u].rgb, x - f32(i));
}

struct Atmo {
    inscatter: vec3f,
    alpha: f32,
};

// dir: normalized view ray; dist: distance to the surface (>= 256000 = sky).
// frame.fog.x is already the game's uniform value (EnvNode fogDensity * 0.01).
fn atmosphere(dir: vec3f, dist: f32) -> Atmo {
    let eye = frame.eye.xyz;
    var p: vec3f;
    if dist >= 256000.0 {
        let to_earth = length(frame.earth.xyz - eye);
        p = eye + dir * 25000.0;
        let far = eye + dir * max(15000.0, sqrt(max(to_earth * to_earth - frame.earth.w * frame.earth.w, 0.0)));
        p.y = length(far - frame.earth.xyz) - frame.earth.w;
    } else {
        p = eye + dir * dist;
        p.y = max(distance(p, frame.earth.xyz) - frame.earth.w, 0.0);
    }
    let k = vec2f(0.000901684) / vec2f(1.0, frame.fog.y);
    var d = p - eye;
    let s = select(1.0, -1.0, d.y < 0.0);
    let dy = s * max(0.1, abs(d.y));
    d.y = dy;
    let e = exp2(-vec4f(k * eye.y, k * (eye.y + dy)));
    let depth = min(vec2f(64000.0),
        (vec2f(frame.skybox_color.w, frame.fog.x) * 0.000832548 / k) * (length(d) / dy) * vec2f(e.x - e.z, e.y - e.w));
    let dr = max(depth.x, 0.0);
    let dm = max(depth.y, 0.0);

    let mu = dot(dir, -frame.sun_dir.xyz);
    let phase = 0.2 * mu * mu + 0.4 * mu;
    let p4 = phase + 0.4;
    let a_r = 1.0 - exp2(-5.0 * dr);
    let t_m = exp2(-20.0 * dm);
    let a_m = 1.0 - t_m;
    let g = 1.0 / (2000.0 * frame.sun_dir.w + 200.0);
    let dist_frac = min(dist * 3.90625e-6, 1.0);

    let rayleigh = frame.atmo_sun.rgb * atmosphere_lut(exp2((-0.4 - phase) * dr * frame.atmo_sun.w * 0.15))
        * (dr * (1.0 + mu * mu) * p4 * a_r);
    let mie = (frame.skybox_color.rgb * 3.0 + vec3f(max(mu * mu * mu - frame.sun_dir.w, 0.0))) * frame.sun_color.rgb
        * mix(min(6400.0, 3333.3 * dm * (g / max(1e-5, g - (mu - 1.0))) * dist_frac), p4, a_m);
    var out: Atmo;
    out.inscatter = mix(rayleigh, mie, vec3f(a_m)) * 0.5;
    out.alpha = a_r * t_m + a_m;
    return out;
}

// Applies the atmosphere to a lit surface colour (used by blended objects).
fn apply_fog(color: vec3f, world: vec3f) -> vec3f {
    if frame.fog.w < 0.5 {
        return color;
    }
    let to = world - frame.eye.xyz;
    let dist = length(to);
    let a = atmosphere(to / max(dist, 1e-4), dist);
    return color * (1.0 - a.alpha) + a.inscatter;
}

fn fog_transmittance(world: vec3f) -> f32 {
    if frame.fog.w < 0.5 {
        return 1.0;
    }
    let to = world - frame.eye.xyz;
    let dist = length(to);
    return 1.0 - atmosphere(to / max(dist, 1e-4), dist).alpha;
}

fn hash13(p3_in: vec3f) -> f32 {
    var p3 = fract(p3_in * 0.1031);
    p3 += dot(p3, p3.zyx + 31.32);
    return fract((p3.x + p3.y) * p3.z);
}

fn value_noise(p: vec3f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(mix(hash13(i), hash13(i + vec3f(1.0, 0.0, 0.0)), u.x),
            mix(hash13(i + vec3f(0.0, 1.0, 0.0)), hash13(i + vec3f(1.0, 1.0, 0.0)), u.x), u.y),
        mix(mix(hash13(i + vec3f(0.0, 0.0, 1.0)), hash13(i + vec3f(1.0, 0.0, 1.0)), u.x),
            mix(hash13(i + vec3f(0.0, 1.0, 1.0)), hash13(i + vec3f(1.0)), u.x), u.y),
        u.z);
}
