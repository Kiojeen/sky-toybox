// Full-screen passes: atmosphere composite, luminance adaptation, tonemap.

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

@group(1) @binding(0) var scene_tex: texture_2d<f32>;
@group(1) @binding(1) var depth_tex: texture_depth_2d;

fn view_ray(uv: vec2f) -> vec3f {
    let ndc = vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0);
    let w = frame.inv_view_proj * ndc;
    return normalize(w.xyz / w.w);
}

fn stars(dir: vec3f) -> vec3f {
    let p = dir * 380.0;
    let cell = floor(p);
    let h = hash13(cell);
    if h < 0.9965 {
        return vec3f(0.0);
    }
    let center = cell + vec3f(0.5) + (vec3f(hash13(cell + 1.7), hash13(cell + 3.1), hash13(cell + 5.3)) - 0.5) * 0.6;
    let d = length(p - center);
    let twinkle = 0.75 + 0.25 * sin(frame.eye.w * (1.0 + h * 40.0) + h * 100.0);
    return vec3f(0.8, 0.88, 1.0) * smoothstep(0.35, 0.0, d) * (h - 0.9965) * 300.0 * twinkle;
}

@fragment
fn fs_atmosphere(i: FsOut) -> @location(0) vec4f {
    let px = vec2i(i.clip.xy);
    var scene = textureLoad(scene_tex, px, 0).rgb;
    let depth = textureLoad(depth_tex, px, 0);
    let dir = view_ray(i.uv);
    var dist: f32;
    if depth <= 0.0 {
        dist = 1.0e7;
        // Space behind the atmosphere: a quiet star field at night.
        scene = stars(dir) * frame.misc.y * frame.sky_color.rgb * 40.0 * max(dir.y, 0.0);
        let mu = dot(dir, -frame.sun_dir.xyz);
        scene += frame.sun_color.rgb * smoothstep(0.99996, 0.99999, mu) * 40.0;
    } else {
        let ndc = vec4f(i.uv.x * 2.0 - 1.0, 1.0 - i.uv.y * 2.0, depth, 1.0);
        let w = frame.inv_view_proj * ndc;
        dist = length(w.xyz / w.w);
    }
    if frame.fog.w < 0.5 && depth > 0.0 {
        return vec4f(scene, 1.0);
    }
    let a = atmosphere(dir, dist);
    // Bright surfaces (lamps, glowing props) cut through the haze.
    let bright = luminance(scene) * frame.fog.z;
    let alpha = max(a.alpha - bright * bright, 0.0);
    return vec4f(scene * (1.0 - alpha) + a.inscatter, 1.0);
}

// Saves the depth buffer for the next frame's water reflections.
@fragment
fn fs_copy_depth(i: FsOut) -> @location(0) vec4f {
    return vec4f(textureLoad(depth_tex, vec2i(i.clip.xy), 0), 0.0, 0.0, 1.0);
}

// --- Exposure -------------------------------------------------------------

@group(1) @binding(2) var hdr_tex: texture_2d<f32>;

// Ported from the game's LumFeedback pass: centre-weighted samples, each
// weighted by luminance^0.25 so bright areas count more, averaged in log2.
@fragment
fn fs_luminance(i: FsOut) -> @location(0) vec4f {
    var sum = 0.0;
    var wsum = 0.0;
    for (var y = 0; y < 8; y++) {
        for (var x = 0; x < 8; x++) {
            let uv = (floor(i.clip.xy) + (vec2f(f32(x), f32(y)) + 0.5) * 0.125) / 16.0;
            let lum = luminance(textureSampleLevel(hdr_tex, samp, uv, 0.0).rgb);
            if lum == lum {
                let l = clamp(lum, 0.00390625, 200.0);
                let o = uv - 0.5;
                let w = max(1.0 - dot(o, o), 0.0) * pow(l, 0.25);
                sum += log2(l) * w;
                wsum += w;
            }
        }
    }
    return vec4f(sum, wsum, 0.0, 1.0);
}

struct AdaptParams {
    rate: f32,
};

@group(1) @binding(3) var<uniform> adapt: AdaptParams;

@fragment
fn fs_adapt(i: FsOut) -> @location(0) vec4f {
    var sum = vec2f(0.0);
    for (var y = 0; y < 16; y++) {
        for (var x = 0; x < 16; x++) {
            sum += textureLoad(hdr_tex, vec2i(x, y), 0).rg;
        }
    }
    // log2 of the scene's average luminance, limited as in the game.
    let avg = clamp(sum.x / max(sum.y, 1e-6), -8.0, 7.643856);
    return vec4f(avg, 0.0, 0.0, adapt.rate);
}

// --- Tonemap (Tonemap_rec709_sRGB curve) ----------------------------------

@group(1) @binding(4) var lum_tex: texture_2d<f32>;

const MIDDLE_GREY: f32 = 0.18;

fn tonemap_channel(x: f32) -> f32 {
    let white = 1.0;
    let lift = 0.0;
    let curve = max((x * x * 2.4) / (x * (x * (2.35 / white) + 1.2) + 0.1) + lift, 0.0);
    var y = mix(curve, x, clamp(smoothstep(0.1, 0.2, x) + 0.275, 0.0, 1.0) / white);
    // Exponential shoulder above the display cutoff.
    let cutoff = 0.8 * 0.8 * white;
    if y > cutoff {
        y = cutoff + (white - cutoff) * (1.0 - exp((cutoff - y) / (white - cutoff)));
    }
    return y;
}

@fragment
fn fs_tonemap(i: FsOut) -> @location(0) vec4f {
    let hdr = textureSampleLevel(hdr_tex, samp, i.uv, 0.0).rgb;
    // As in the game, the adapted average luminance is clamped to [0.004, 2.5]
    // and the scene is divided by it, times the level's exposure. The key the
    // game maps that average to was not recovered from Sky.exe; 0.18 is the
    // standard photographic middle grey.
    let avg = clamp(exp2(textureLoad(lum_tex, vec2i(0, 0), 0).r), 0.004, 2.5);
    let exposure = MIDDLE_GREY * frame.misc.x / avg;
    let x = max(hdr * exposure, vec3f(0.0));
    let c = vec3f(tonemap_channel(x.r), tonemap_channel(x.g), tonemap_channel(x.b));
    // Tiny dither to avoid banding in the sky.
    let n = fract(dot(vec2f(171.0, 231.0), i.clip.xy) * vec3f(0.0097087, 0.0140845, 0.0103093)) - 0.5;
    return vec4f(max(c + n / 255.0 * 0.5, vec3f(0.0)), 1.0);
}

// Temporal anti-aliasing: blend this (jittered) frame with last frame's
// result, reprojected through the depth buffer and clamped to the colours
// around the pixel so moving things do not smear.
@group(1) @binding(5) var history_tex: texture_2d<f32>;
@group(1) @binding(6) var history_samp: sampler;

// Colours are compared and blended after a soft tonemap, so single very
// bright pixels (sun glints) cannot dominate.
fn taa_compress(c: vec3f) -> vec3f {
    return c / (1.0 + luminance(c));
}

fn taa_expand(c: vec3f) -> vec3f {
    return c / max(1.0 - luminance(c), 1e-4);
}

@fragment
fn fs_taa(i: FsOut) -> @location(0) vec4f {
    let size = vec2i(textureDimensions(scene_tex));
    let p = vec2i(i.clip.xy);
    let current = taa_compress(textureLoad(scene_tex, p, 0).rgb);
    if frame.taa.w >= 1.0 {
        return vec4f(taa_expand(current), 1.0);
    }
    if frame.taa.w < 0.0 {
        // A still: the camera stands, so the passes simply average.
        let so_far = taa_compress(textureLoad(history_tex, p, 0).rgb);
        return vec4f(taa_expand(mix(so_far, current, -frame.taa.w)), 1.0);
    }
    var lo = current;
    var hi = current;
    var closest = textureLoad(depth_tex, p, 0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(p + vec2i(x, y), vec2i(0), size - 1);
            let c = taa_compress(textureLoad(scene_tex, q, 0).rgb);
            lo = min(lo, c);
            hi = max(hi, c);
            // Reverse-Z: the nearest surface has the largest depth.
            closest = max(closest, textureLoad(depth_tex, q, 0));
        }
    }
    // Where was this surface last frame?
    let ndc = vec4f(i.uv.x * 2.0 - 1.0, 1.0 - i.uv.y * 2.0, closest, 1.0);
    let h = frame.inv_view_proj * ndc;
    let prev = frame.prev_view_proj * vec4f(h.xyz + frame.taa.xyz * h.w, h.w);
    let prev_uv = vec2f(prev.x / prev.w * 0.5 + 0.5, 0.5 - prev.y / prev.w * 0.5);
    if prev.w <= 0.0 || any(prev_uv < vec2f(0.0)) || any(prev_uv > vec2f(1.0)) {
        return vec4f(taa_expand(current), 1.0);
    }
    let history = clamp(taa_compress(textureSampleLevel(history_tex, history_samp, prev_uv, 0.0).rgb), lo, hi);
    return vec4f(taa_expand(mix(history, current, frame.taa.w)), 1.0);
}
