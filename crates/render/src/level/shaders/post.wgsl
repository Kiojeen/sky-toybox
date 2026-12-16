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
        scene += frame.sun_color.rgb * smoothstep(0.99996, 0.99999, mu) * 40.0 * min(frame.sun.x, 1.0);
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
    let inscatter = a.inscatter * select(1.0, alpha / max(a.alpha, 1e-4), frame.cheap.w > 0.5);
    return vec4f(scene * (1.0 - alpha) + inscatter, 1.0);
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

// --- Bloom ----------------------------------------------------------------
// The scene at its exposure, halved seven times and gathered up again. Each step down raises what
// is brighter than the average and lowers the rest, so there is no threshold.

@group(1) @binding(0) var bloom_tex: texture_2d<f32>;
@group(1) @binding(6) var bloom_samp: sampler;
@group(2) @binding(0) var spread_tex: texture_2d<f32>;

// Red spreads a little less than blue.
const FRINGE: vec3f = vec3f(0.99707, 1.0, 1.00293);

fn exposed(hdr: vec3f) -> vec3f {
    let avg = clamp(exp2(textureLoad(lum_tex, vec2i(0, 0), 0).r), 0.004, 2.5);
    return max(hdr / avg, vec3f(0.0));
}

fn smaller(around: vec3f, centre: vec3f) -> vec3f {
    return pow(clamp(around * 2.0 * FRINGE - centre / FRINGE, vec3f(0.0), vec3f(1000.0)), vec3f(1.1));
}

fn corners(tex: texture_2d<f32>, s: sampler, uv: vec2f, reach: f32) -> vec3f {
    let o = reach / vec2f(textureDimensions(tex));
    return (textureSampleLevel(tex, s, uv + o, 0.0).rgb + textureSampleLevel(tex, s, uv - o, 0.0).rgb
        + textureSampleLevel(tex, s, uv + vec2f(o.x, -o.y), 0.0).rgb + textureSampleLevel(tex, s, uv + vec2f(-o.x, o.y), 0.0).rgb) * 0.25;
}

@fragment
fn fs_bloom_start(i: FsOut) -> @location(0) vec4f {
    let centre = textureSampleLevel(hdr_tex, bloom_samp, i.uv, 0.0).rgb;
    return vec4f(smaller(exposed(corners(hdr_tex, bloom_samp, i.uv, 0.648)), exposed(centre)), 1.0);
}

@fragment
fn fs_bloom_down(i: FsOut) -> @location(0) vec4f {
    let centre = textureSampleLevel(bloom_tex, bloom_samp, i.uv, 0.0).rgb;
    return vec4f(smaller(corners(bloom_tex, bloom_samp, i.uv, 0.648), centre), 1.0);
}

// What of the smaller picture goes into the larger.
const GATHER: f32 = 0.4906;

@fragment
fn fs_bloom_up(i: FsOut) -> @location(0) vec4f {
    return vec4f(corners(bloom_tex, bloom_samp, i.uv, 0.6) * GATHER * FRINGE, 1.0);
}

// The bloom of an even picture of this colour, for tiles that do not know their neighbours.
fn still_bloom(x: vec3f) -> vec3f {
    let l = log2(clamp(x, vec3f(1e-6), vec3f(1000.0)));
    var u = exp2(l * 1.9487);
    var share = array<f32, 6>(0.4286, 0.5676, 0.634, 0.672, 0.696, 0.7115);
    var power = 1.9487;
    for (var k = 0; k < 6; k++) {
        power /= 1.1;
        u = mix(exp2(l * power), u * GATHER, share[k]);
    }
    return min(u * GATHER, vec3f(1000.0));
}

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
    // As in the game, the scene over its adapted average luminance, with the bloom taking the
    // place of a part of it, times the level's exposure.
    let scene = exposed(textureSampleLevel(hdr_tex, bloom_samp, i.uv, 0.0).rgb);
    var bloom: vec3f;
    if frame.post.w > 0.5 {
        bloom = corners(spread_tex, bloom_samp, i.uv, 0.6) * GATHER;
    } else {
        bloom = still_bloom(scene);
    }
    let x = max(scene * frame.post.x + bloom * frame.post.y * vec3f(2.2, 2.0, 1.8), vec3f(0.0)) * frame.misc.x;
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
