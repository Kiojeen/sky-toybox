// Screen-space pass of the render styles: it sees the whole frame (kid, loaded set and sky)
// and does what needs neighbouring pixels: outlines from the depth buffer, halftones, brush
// strokes, Kuwahara paint, paper, pixels, scanlines, glow and grading.
//
// `DEPTH_TEXTURE` is replaced by `texture_depth_multisampled_2d` or `texture_depth_2d` before
// compiling; `textureLoad(depth_tex, p, 0)` reads sample 0 or mip 0 in both.
//
// Colours in `scene_tex` are premultiplied (alpha is only below 1 with a transparent
// backdrop). Solid, gradient and transparent backdrops are never recoloured, so a green screen
// stays keyable; with the environment backdrop the sky (and a loaded set) is styled too.
// Screen patterns are laid out in whole-image pixels (`full_px`) scaled by `ps` (pixels per
// 1/1000 of the image height), so they line up across the tiles of a capture and keep their
// size when supersampled.

struct PostUniforms {
    size: vec4<f32>,    // w, h, 1/w, 1/h of the render target
    params: vec4<f32>,  // x = style id, y = time, z = pixel scale (image h / 1000), w = background mode
    depth: vec4<f32>,   // x = near, y = far, zw = size of this target within the whole image (0..1)
    extra: vec4<f32>,   // x = 1 while capturing, yz = this target's top-left within the whole image, w = 1 with a level loaded
};

@group(0) @binding(0) var<uniform> pu: PostUniforms;
@group(0) @binding(1) var scene_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: DEPTH_TEXTURE;
@group(0) @binding(3) var lin_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_post(@builtin(vertex_index) vid: u32) -> VsOut {
    var p = vec2<f32>(-1.0, -1.0);
    if (vid == 1u) { p = vec2<f32>(3.0, -1.0); }
    else if (vid == 2u) { p = vec2<f32>(-1.0, 3.0); }
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

const LUM: vec3<f32> = vec3<f32>(0.299, 0.587, 0.114);
const PAPER: vec3<f32> = vec3<f32>(0.955, 0.935, 0.885);
const INK: vec3<f32> = vec3<f32>(0.03, 0.03, 0.05);
const TAU: f32 = 6.2831853;

// ---------------------------------------------------------------- frame access

fn clamp_px(p: vec2<i32>) -> vec2<i32> {
    return clamp(p, vec2<i32>(0, 0), vec2<i32>(pu.size.xy) - vec2<i32>(1, 1));
}

/// Premultiplied colour.
fn col_at(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(scene_tex, clamp_px(p), 0);
}

/// Straight colour (black where nothing was drawn).
fn rgb_at(p: vec2<i32>) -> vec3<f32> {
    let c = col_at(p);
    return c.rgb / max(c.a, 1e-4);
}

/// Bilinear premultiplied colour at a pixel position (pixel centres at +0.5).
fn samp(pf: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(scene_tex, lin_samp, pf * pu.size.zw, 0.0);
}

fn raw_depth(p: vec2<i32>) -> f32 {
    return textureLoad(depth_tex, clamp_px(p), 0);
}

/// 1 / view distance: affine in screen space across any flat surface.
fn inv_depth(p: vec2<i32>) -> f32 {
    let n = pu.depth.x;
    let f = pu.depth.y;
    let d = raw_depth(p);
    return (f - d * (f - n)) / (n * f);
}

fn is_background(p: vec2<i32>) -> bool {
    return raw_depth(p) >= 0.999999;
}

/// Solid, gradient or transparent backdrop: left exactly as it is.
fn keep_backdrop() -> bool {
    return pu.params.w > 0.5;
}

fn level_loaded() -> bool {
    return pu.extra.w > 0.5;
}

// ---------------------------------------------------------------- noise

fn hash_u(x: u32) -> u32 {
    let v = x * 747796405u + 2891336453u;
    let w = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    return (w >> 22u) ^ w;
}

fn hash2(p: vec2<i32>) -> f32 {
    let h = hash_u(bitcast<u32>(p.x) * 1973u + hash_u(bitcast<u32>(p.y) * 9277u + 7u));
    return f32(h) / 4294967295.0;
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<i32>(1, 0));
    let c = hash2(i + vec2<i32>(0, 1));
    let d = hash2(i + vec2<i32>(1, 1));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    return (vnoise(p) * 0.5 + vnoise(p * 2.03 + vec2<f32>(5.2, 1.3)) * 0.25
        + vnoise(p * 4.07 + vec2<f32>(1.7, 9.2)) * 0.125) / 0.875;
}

fn rot2(v: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * v.x - s * v.y, s * v.x + c * v.y);
}

// ---------------------------------------------------------------- whole-image coordinates

// A tiled capture renders the image in pieces; these map a piece back to the whole image so
// image-wide effects (vignette, sky gradients, dot screens, curvature) line up across pieces.
fn win() -> vec2<f32> {
    return max(pu.depth.zw, vec2<f32>(1e-6));
}
fn full_uv(uv: vec2<f32>) -> vec2<f32> {
    return pu.extra.yz + uv * win();
}
fn full_aspect() -> f32 {
    let w = win();
    return (pu.size.x * w.y) / (pu.size.y * w.x);
}
fn full_px(pos: vec2<f32>) -> vec2<f32> {
    return pos + pu.extra.yz / win() * pu.size.xy;
}
/// Whole-image uv back to this target's pixel position.
fn tile_px(fuv: vec2<f32>) -> vec2<f32> {
    return (fuv - pu.extra.yz) / win() * pu.size.xy;
}

fn vignette(tile_uv: vec2<f32>, amount: f32) -> f32 {
    let uv = full_uv(tile_uv);
    let aspect = full_aspect();
    let q = (uv - vec2<f32>(0.5)) * vec2<f32>(aspect, 1.0);
    let r = length(q) / length(vec2<f32>(aspect, 1.0) * 0.5);
    return 1.0 - amount * smoothstep(0.35, 1.05, r);
}

// ---------------------------------------------------------------- colour helpers

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, LUM);
}

fn saturate_by(c: vec3<f32>, k: f32) -> vec3<f32> {
    let l = luma(c);
    return max(vec3<f32>(l) + (c - vec3<f32>(l)) * k, vec3<f32>(0.0));
}

/// Steps the brightness (max channel) into `n` levels with soft risers, keeping the hue.
fn posterize(c: vec3<f32>, n: f32, soft: f32) -> vec3<f32> {
    let peak = max(max(c.r, c.g), max(c.b, 1e-3));
    let x = peak * n;
    let f = fract(x);
    let stepped = (floor(x) + smoothstep(0.5 - soft, 0.5 + soft, f)) / n;
    return c * (max(stepped, 0.5 / n) / peak);
}

/// Shadows toward `lo`, highlights toward `hi`, by luminance.
fn split_tone(c: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>, amount: f32) -> vec3<f32> {
    let l = luma(c);
    let t = mix(lo, hi, smoothstep(0.15, 0.75, l));
    return mix(c, c * t * 2.0, amount);
}

fn s_curve(c: vec3<f32>, k: f32) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let s = x * x * (3.0 - 2.0 * x);
    return mix(x, s, k);
}

// ---------------------------------------------------------------- edges

/// Ink on the near side of a depth step or a sharp convex fold, `r` pixels wide. Uses the
/// second difference of 1/z, which is zero across flat surfaces at any angle, so floors and
/// walls seen edge-on do not fill with lines.
fn depth_edge(p: vec2<i32>, r: i32, lo: f32, hi: f32) -> f32 {
    let wc = inv_depth(p);
    let wl = inv_depth(p + vec2<i32>(-r, 0));
    let wr = inv_depth(p + vec2<i32>(r, 0));
    let wu = inv_depth(p + vec2<i32>(0, -r));
    let wd = inv_depth(p + vec2<i32>(0, r));
    let lap_x = (wl + wr - 2.0 * wc) / wc;
    let lap_y = (wu + wd - 2.0 * wc) / wc;
    let e = max(-lap_x, -lap_y);
    return smoothstep(lo, hi, e);
}

/// Edges in the image itself (where colour changes sharply): folds, trims, faces.
fn color_edge(p: vec2<i32>, r: i32) -> f32 {
    let l = luma(col_at(p + vec2<i32>(-r, 0)).rgb);
    let rr = luma(col_at(p + vec2<i32>(r, 0)).rgb);
    let u = luma(col_at(p + vec2<i32>(0, -r)).rgb);
    let d = luma(col_at(p + vec2<i32>(0, r)).rgb);
    return max(abs(l - rr), abs(u - d));
}

/// Gradient of luminance (Sobel-ish, `r` pixels apart).
fn luma_grad(p: vec2<i32>, r: i32) -> vec2<f32> {
    let l = luma(col_at(p + vec2<i32>(-r, 0)).rgb);
    let rr = luma(col_at(p + vec2<i32>(r, 0)).rgb);
    let u = luma(col_at(p + vec2<i32>(0, -r)).rgb);
    let d = luma(col_at(p + vec2<i32>(0, r)).rgb);
    return vec2<f32>(rr - l, d - u);
}

/// Contours: depth steps plus strong colour changes. `w` in pixels.
fn contour(p: vec2<i32>, w: i32, color_lo: f32, color_hi: f32, color_amt: f32) -> f32 {
    let d = depth_edge(p, w, 0.01, 0.028);
    let c = smoothstep(color_lo, color_hi, color_edge(p, max(1, w / 2))) * color_amt;
    return max(d, c);
}

/// How near `p` is to a silhouette (0..1), from depth jumps at radius `r` in 8 directions.
fn near_silhouette(p: vec2<i32>, r: f32) -> f32 {
    let wc = inv_depth(p);
    var hits = 0.0;
    for (var i = 0; i < 8; i++) {
        let a = f32(i) * 0.7854 + 0.2;
        let q = p + vec2<i32>(round(vec2<f32>(cos(a), sin(a)) * r));
        let wq = inv_depth(q);
        hits += step(0.18, abs(wq - wc) / max(max(wq, wc), 1e-6));
    }
    return hits / 8.0;
}

// ---------------------------------------------------------------- filters

/// Bloom from the bright parts: two rings of linear taps.
fn bloom(pf: vec2<f32>, r: f32, thr: f32) -> vec3<f32> {
    var acc = vec3<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let a = f32(i) * 0.7854 + 0.39;
        let d = vec2<f32>(cos(a), sin(a));
        let s1 = samp(pf + d * r * 0.45).rgb;
        let s2 = samp(pf + rot2(d, 0.39) * r).rgb;
        acc += max(s1 - vec3<f32>(thr), vec3<f32>(0.0)) * 0.6 + max(s2 - vec3<f32>(thr), vec3<f32>(0.0)) * 0.4;
    }
    return acc / 8.0;
}

/// Small blur: centre plus 8 taps at radius `r`.
fn blur9(pf: vec2<f32>, r: f32) -> vec4<f32> {
    var acc = samp(pf) * 2.0;
    for (var i = 0; i < 8; i++) {
        let a = f32(i) * 0.7854;
        acc += samp(pf + vec2<f32>(cos(a), sin(a)) * r);
    }
    return acc / 10.0;
}

/// Kuwahara: the mean of whichever of four quadrants around `p` varies least, sampled on a
/// 3x3 grid `step` pixels apart, so the cost is fixed at any resolution. Paint dabs with sharp
/// edges between them.
fn kuwahara(p: vec2<i32>, step_px: i32) -> vec4<f32> {
    var best_mean = col_at(p);
    var best_var = 1e9;
    for (var q = 0; q < 4; q++) {
        let sx = select(-1, 1, (q & 1) == 1);
        let sy = select(-1, 1, (q & 2) == 2);
        var sum = vec4<f32>(0.0);
        var sum2 = vec3<f32>(0.0);
        for (var j = 0; j < 3; j++) {
            for (var i = 0; i < 3; i++) {
                let c = col_at(p + vec2<i32>(i * sx, j * sy) * step_px);
                sum += c;
                sum2 += c.rgb * c.rgb;
            }
        }
        let mean = sum / 9.0;
        let v = sum2 / 9.0 - mean.rgb * mean.rgb;
        let vs = v.r + v.g + v.b;
        if (vs < best_var) {
            best_var = vs;
            best_mean = mean;
        }
    }
    return best_mean;
}

/// Direction of the brush strokes (radians) at a whole-image pixel position.
fn flow_angle(fp: vec2<f32>, ps: f32, mode: i32) -> f32 {
    if (mode == 1) {
        // Van Gogh: big swirls plus small eddies.
        let q = fp / (260.0 * ps);
        return (vnoise(q) * 2.0 + vnoise(q * 3.1 + vec2<f32>(3.3, 7.1)) * 0.8) * TAU;
    }
    // Painterly: gentle, mostly diagonal strokes.
    let q = fp / (170.0 * ps);
    return 0.6 + (vnoise(q) - 0.5) * 2.4;
}

/// Line-integral smear along the angle field `flow_angle` (re-evaluated each step), 5 taps each
/// way, `step_len` pixels apart: paint dragged along a flow. Also leaves in `g_streak` the same
/// integral over white noise (cells `grain` ps-units wide), which reads as the bristle marks of
/// strokes following that flow (about 0.5 on average).
var<private> g_streak: f32;

fn flow_smear(pf: vec2<f32>, ps: f32, mode: i32, step_len: f32, grain: f32) -> vec4<f32> {
    var acc = samp(pf);
    let cell = grain * ps;
    var streak = hash2(vec2<i32>(floor(full_px(pf) / cell)));
    var wsum = 1.0;
    for (var dir = -1; dir <= 1; dir += 2) {
        var q = pf;
        for (var i = 1; i <= 5; i++) {
            let a = flow_angle(full_px(q), ps, mode);
            q += vec2<f32>(cos(a), sin(a)) * step_len * f32(dir);
            let w = 1.0 - f32(i) / 6.5;
            acc += samp(q) * w;
            streak += hash2(vec2<i32>(floor(full_px(q) / cell))) * w;
            wsum += w;
        }
    }
    g_streak = streak / wsum;
    return acc / wsum;
}

/// Stroke texture across the flow: ridges `width` units wide (in ps units) that break every
/// `len` units along it. Returns -1..1.
fn stroke_tex(fp: vec2<f32>, ang: f32, width: f32, len: f32) -> f32 {
    let r = rot2(fp, -ang);
    let lane = floor(r.y / width);
    let along = r.x / len + hash2(vec2<i32>(i32(lane), 17)) * 7.0;
    let seg = floor(along);
    let shade = hash2(vec2<i32>(i32(lane), i32(seg))) * 2.0 - 1.0;
    let across = fract(r.y / width);
    let ridge = sin(across * 3.14159);
    return shade * 0.6 + (ridge - 0.64) * 0.9;
}

// ---------------------------------------------------------------- skies (environment backdrop)

/// Height in the whole image, 1 at the top.
fn sky_t(uv: vec2<f32>) -> f32 {
    return 1.0 - full_uv(uv).y;
}

/// Soft cumulus clouds (0..1) in whole-image space.
fn clouds(fp: vec2<f32>, ps: f32, scale: f32, cover: f32) -> f32 {
    let q = fp / (scale * ps) * vec2<f32>(0.6, 1.0);
    let n = fbm(q) * 0.7 + fbm(q * 2.3 + vec2<f32>(4.0, 1.0)) * 0.3;
    return smoothstep(cover, cover + 0.12, n);
}

// ---------------------------------------------------------------- pixel art

/// 4x4 ordered-dither threshold in [-0.5, 0.5).
fn bayer4(q: vec2<i32>) -> f32 {
    let x = u32(q.x & 3);
    let y = u32(q.y & 3);
    var m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    return m[y * 4u + x] / 16.0 - 0.469;
}

fn pixelate(pos: vec2<f32>, ps: f32) -> vec4<f32> {
    let b = max(2.0, round(4.6 * ps));
    // Blocks on the whole-image grid, so tiles of a capture line up.
    let fp = full_px(pos);
    let cell_f = floor(fp / b);
    let cell = vec2<i32>(cell_f);
    let origin = vec2<i32>(round(cell_f * b - (fp - pos)));
    let bi = i32(b);
    let q1 = max(bi / 4, 0);
    let q3 = max((3 * bi) / 4, 1);
    let c = (col_at(origin + vec2<i32>(q1, q1)) + col_at(origin + vec2<i32>(q3, q1))
        + col_at(origin + vec2<i32>(q1, q3)) + col_at(origin + vec2<i32>(q3, q3))) * 0.25;
    let centre = origin + vec2<i32>(bi / 2, bi / 2);
    // Solid, gradient and transparent backdrops keep their colours (just blocky).
    if (keep_backdrop() && is_background(centre)) {
        return c;
    }
    let a = select(0.0, 1.0, c.a > 0.5);
    var rgb = c.rgb / max(c.a, 1e-4);
    // Small palette: brightness in 8 dithered steps, colour offset in coarse steps. Quantizing
    // brightness and colour separately keeps dark hues (brown stays brown, not red).
    let l = luma(rgb);
    let chroma = (rgb - vec3<f32>(l)) * mix(1.0, 1.25, smoothstep(0.12, 0.45, l));
    let lq = clamp(floor(l * 8.0 + 0.5 + bayer4(cell) * 0.55) / 8.0, 0.0, 1.0);
    let cq = floor(chroma * 10.0 + vec3<f32>(0.5)) / 10.0;
    rgb = clamp(vec3<f32>(lq) + cq, vec3<f32>(0.0), vec3<f32>(1.0));
    // One block of dark outline around shapes.
    if (!is_background(centre)) {
        let ink = depth_edge(centre, bi, 0.02, 0.05);
        rgb = mix(rgb, rgb * 0.28 + vec3<f32>(0.02, 0.02, 0.05), ink);
    }
    return vec4<f32>(rgb * a, a);
}

// ---------------------------------------------------------------- retro CRT

fn crt(pos: vec2<f32>, uv: vec2<f32>, ps: f32) -> vec4<f32> {
    let curved = !keep_backdrop();
    var fuv = full_uv(uv);
    var inside = 1.0;
    if (curved) {
        // Barrel distortion of the whole image, with a rounded black bezel.
        let aspect = full_aspect();
        let cc = (fuv - vec2<f32>(0.5)) * 2.0;
        let k = vec2<f32>(0.045 * aspect, 0.06);
        let warped = cc * (vec2<f32>(1.0) + k * vec2<f32>(cc.y * cc.y, cc.x * cc.x) * vec2<f32>(1.0 / aspect, aspect) * 1.2);
        fuv = warped * 0.5 + vec2<f32>(0.5);
        // Rounded-rectangle tube face: 1 inside, fading to the black bezel.
        let e = max(abs(warped) - vec2<f32>(0.9), vec2<f32>(0.0)) / 0.1;
        inside = 1.0 - smoothstep(0.85, 1.0, length(e));
    }
    let sp = tile_px(fuv);
    let p = vec2<i32>(floor(sp));
    let centre = col_at(p);
    if (!curved && is_background(p)) {
        return centre;
    }
    // Colour fringes grow toward the edges of the tube.
    let off = (fuv.x - 0.5) * 2.4 * ps + 0.8 * ps;
    let r = samp(sp + vec2<f32>(off, 0.0));
    let g = samp(sp);
    let b = samp(sp - vec2<f32>(off, 0.0));
    var rgb = vec3<f32>(r.r, g.g, b.b);
    let a = g.a;
    // Bloom: the phosphor glow.
    rgb += bloom(sp, 9.0 * ps, 0.45) * 1.3 + blur9(sp, 2.2 * ps).rgb * 0.18;
    // Scanlines on the whole-image grid, and an aperture-grille RGB mask.
    let fp = fuv / win() * pu.size.xy / max(ps, 0.25);
    let period = 3.4;
    let scan = 0.62 + 0.38 * pow(sin(fp.y / period * 3.14159), 2.0);
    let lum_b = luma(rgb);
    let scan_l = mix(scan, 1.0, smoothstep(0.6, 1.2, lum_b) * 0.5);
    let col_i = i32(floor(fuv.x / win().x * pu.size.x / max(1.0, round(ps)))) % 3;
    var mask = vec3<f32>(0.78);
    if (col_i == 0) { mask.r = 1.15; } else if (col_i == 1) { mask.g = 1.15; } else { mask.b = 1.15; }
    rgb = rgb * scan_l * mask * 1.12;
    // Slight green-blue phosphor cast and a vignette.
    rgb = s_curve(rgb * vec3<f32>(0.96, 1.02, 1.0), 0.25);
    if (curved) {
        let v = vignette(uv, 0.45);
        rgb = rgb * v * inside;
        return vec4<f32>(rgb, 1.0);
    }
    return vec4<f32>(rgb * a, a);
}

// ---------------------------------------------------------------- main

@fragment
fn fs_post(in: VsOut) -> @location(0) vec4<f32> {
    let p = vec2<i32>(floor(in.pos.xy));
    let pf = in.pos.xy;
    let style = i32(pu.params.x + 0.5);
    let ps = max(pu.params.z, 0.25);
    let env_bg = !keep_backdrop();
    let time = pu.params.y;
    let fp = full_px(pf);
    let fs = fp / ps; // whole-image position in 1/1000s of the image height
    let pre = col_at(p);
    let bg = is_background(p);
    let lvl = level_loaded();
    // The studio sky (no set loaded) may be replaced by a painted or styled sky.
    let studio_sky = bg && env_bg && !lvl;
    let st = sky_t(in.uv);

    if (style == 18) {
        return pixelate(pf, ps);
    }
    if (style == 21) {
        return clamp(crt(pf, in.uv, ps), vec4<f32>(0.0), vec4<f32>(1.0));
    }
    // Solid, gradient and transparent backdrops are left exactly as they are.
    if (bg && !env_bg) {
        return pre;
    }

    let a = pre.a;
    var rgb = pre.rgb / max(a, 1e-4);
    var out_a = a;

    if (style == 1) {
        // Cel / Toon: the frame in flat bands, firm lines in a darker shade of the colour.
        rgb = posterize(saturate_by(rgb, 1.2), 4.0, 0.06);
        if (!bg) {
            let w = max(1, i32(round(2.0 * ps)));
            let ink = contour(p, w, 0.22, 0.36, 0.7);
            rgb = mix(rgb, saturate_by(rgb, 1.4) * 0.2 + vec3<f32>(0.02, 0.02, 0.06), ink);
        }
    } else if (style == 2) {
        // Soft Pastel: lifted, milky colours, a lavender-to-peach sky and a soft glow.
        if (studio_sky) {
            let sky = mix(vec3<f32>(1.0, 0.86, 0.8), vec3<f32>(0.72, 0.78, 0.98), smoothstep(0.15, 0.9, st));
            rgb = mix(rgb, sky, 0.7);
        }
        let soft = blur9(pf, 2.5 * ps).rgb;
        rgb = mix(rgb, soft, 0.35);
        rgb = saturate_by(rgb, 0.78);
        rgb = rgb * 0.8 + vec3<f32>(0.2, 0.17, 0.2);
        rgb += bloom(pf, 14.0 * ps, 0.6) * vec3<f32>(1.0, 0.9, 0.95);
        rgb = mix(rgb, rgb * vec3<f32>(1.04, 0.97, 1.05), 0.6);
    } else if (style == 3) {
        // Studio PBR: a dark charcoal sweep with a soft spot behind the kid, contrast, vignette.
        if (studio_sky) {
            let aspect = full_aspect();
            let d = length((full_uv(in.uv) - vec2<f32>(0.5, 0.4)) * vec2<f32>(aspect, 1.0));
            let sweep = mix(vec3<f32>(0.25, 0.26, 0.28), vec3<f32>(0.035, 0.037, 0.045), smoothstep(0.0, 0.75, d));
            rgb = sweep + (rgb - vec3<f32>(luma(rgb))) * 0.08;
        }
        if (!bg) {
            // Clarity: a light unsharp mask, so surfaces read crisp.
            let soft = blur9(pf, 2.5 * ps);
            rgb = max(rgb + (rgb - soft.rgb / max(soft.a, 1e-4)) * 0.7, vec3<f32>(0.0));
        }
        rgb = s_curve(rgb * 1.04, 0.45);
        rgb = rgb * vignette(in.uv, 0.35);
    } else if (style == 4) {
        // Golden Rim: golden-hour grade, warm glow, a sunset sky behind.
        if (studio_sky) {
            let sky = mix(vec3<f32>(1.0, 0.62, 0.28), vec3<f32>(0.32, 0.18, 0.4), smoothstep(0.2, 0.95, st));
            let sun = exp(-pow(length((full_uv(in.uv) - vec2<f32>(0.5, 0.62)) * vec2<f32>(full_aspect(), 1.0)) * 3.0, 2.0));
            rgb = mix(sky, vec3<f32>(1.0, 0.86, 0.55), sun * 0.8) * mix(0.8, 1.05, luma(rgb));
        }
        rgb = split_tone(rgb, vec3<f32>(0.42, 0.32, 0.52), vec3<f32>(0.62, 0.5, 0.34), 0.7);
        rgb += bloom(pf, 16.0 * ps, 0.55) * vec3<f32>(1.3, 0.75, 0.3) * 1.4;
        rgb = s_curve(rgb, 0.3) * vignette(in.uv, 0.4);
    } else if (style == 5) {
        // Spirit Glow: a moonlit blue frame, the spirit's blue glow bleeding out, star motes.
        let l = luma(rgb);
        var night = mix(vec3<f32>(l), rgb, 0.3) * vec3<f32>(0.45, 0.62, 1.05) * 0.62;
        if (studio_sky) {
            let sky = mix(vec3<f32>(0.08, 0.14, 0.3), vec3<f32>(0.015, 0.03, 0.09), smoothstep(0.1, 0.95, st));
            night = sky;
        }
        if (bg && env_bg) {
            let star_cell = vec2<i32>(floor(fs / 9.0));
            let h = hash2(star_cell);
            let star = step(0.985, h) * smoothstep(0.22, 0.0, length(fract(fs / 9.0) - vec2<f32>(0.5)));
            night += vec3<f32>(0.8, 0.9, 1.0) * star * st;
        }
        if (!bg) {
            // Bright surfaces (the spirit) stay bright; the set sinks into moonlight.
            night = mix(night, rgb, smoothstep(0.35, 0.75, l) * select(0.85, 0.5, lvl));
        }
        let glow = bloom(pf, 18.0 * ps, select(0.35, 0.6, lvl)) * vec3<f32>(0.45, 0.8, 1.4) * 2.0;
        let near = near_silhouette(p, 6.0 * ps) * select(0.0, 1.0, bg);
        rgb = night + glow + vec3<f32>(0.25, 0.55, 1.0) * near * 0.35;
        out_a = max(a, min(luma(glow) * 2.0, 1.0));
    } else if (style == 6) {
        // Clay Sculpt: the whole set in clay too; a soft neutral studio sky.
        if (studio_sky) {
            rgb = mix(vec3<f32>(0.78, 0.76, 0.74), vec3<f32>(0.52, 0.54, 0.58), smoothstep(0.1, 0.95, st));
        } else if (bg) {
            rgb = mix(rgb, vec3<f32>(luma(rgb)) * vec3<f32>(0.95, 0.97, 1.05), 0.75);
        } else {
            let l = luma(rgb);
            let clay = vec3<f32>(0.78, 0.68, 0.6) * (l * 1.35 + 0.08);
            rgb = mix(rgb, clay, select(0.5, 0.88, lvl));
        }
        rgb = rgb * vignette(in.uv, 0.2);
    } else if (style == 7) {
        // Fortnite Hero: vivid colour, chunky navy outlines, a bright cartoon sky with toon clouds.
        if (studio_sky) {
            let sky = mix(vec3<f32>(0.62, 0.86, 1.0), vec3<f32>(0.12, 0.42, 0.95), smoothstep(0.25, 0.95, st));
            let cl = clouds(fs, 1.0, 220.0, 0.55);
            let shade = smoothstep(0.55, 0.75, fbm(fs / 120.0 + vec2<f32>(0.0, 0.4)));
            rgb = mix(sky, mix(vec3<f32>(1.0), vec3<f32>(0.78, 0.84, 1.0), shade), cl * 0.95);
        }
        rgb = s_curve(saturate_by(rgb, 1.35) * 1.06, 0.25);
        if (!bg) {
            let w = max(1, i32(round(2.4 * ps)));
            let ink = contour(p, w, 0.3, 0.45, 0.45);
            rgb = mix(rgb, vec3<f32>(0.04, 0.05, 0.16), ink);
        }
        rgb += bloom(pf, 10.0 * ps, 0.75) * 0.6;
    } else if (style == 8) {
        // Arcane Painterly: paint dragged along gentle strokes with bristle marks, warm/teal
        // split toning, ink contours that swell and taper, canvas.
        let smear = flow_smear(pf, ps, 0, select(0.9, 3.5, bg) * ps, select(2.2, 4.0, bg));
        var c = smear.rgb / max(smear.a, 1e-4);
        let bristle = (g_streak - 0.5) * 2.0;
        if (bg) {
            // A painted sky, warmer toward the horizon.
            c = mix(c, c * vec3<f32>(1.18, 0.96, 0.84), smoothstep(0.65, 0.1, st));
        }
        let l0 = luma(c);
        // Flat paint planes: soften the tones into a few broad values.
        c = mix(c, posterize(c, 5.0, 0.18), 0.5);
        c = c * (1.0 + bristle * 0.16 * (0.4 + 0.6 * smoothstep(0.05, 0.4, l0)));
        c = split_tone(saturate_by(c, 1.15), vec3<f32>(0.24, 0.46, 0.54), vec3<f32>(0.66, 0.5, 0.36), 0.7);
        if (!bg) {
            let w = max(1, i32(round((1.4 + 1.4 * vnoise(fs / 25.0)) * ps)));
            let ink = contour(p, w, 0.2, 0.36, 0.55) * (0.6 + 0.4 * vnoise(fs / 9.0));
            c = mix(c, vec3<f32>(0.1, 0.05, 0.1), ink);
        }
        let weave = (sin(fs.x * 2.2) * sin(fs.y * 2.2)) * 0.025;
        rgb = s_curve(c, 0.25) * (1.0 + weave) * vignette(in.uv, 0.3);
    } else if (style == 9) {
        // Spider-Verse Ink: misprinted colour plates, Ben-Day dots, hatched shadows, bold ink.
        let mis = vec2<f32>(2.2, 1.2) * ps;
        let cr = samp(pf + mis);
        let cb = samp(pf - mis);
        var c = vec3<f32>(cr.r / max(cr.a, 1e-4), rgb.g, cb.b / max(cb.a, 1e-4));
        if (bg && !lvl) {
            // Comic sky: the sky's colour pushed toward magenta-blue, in flat bands.
            c = posterize(mix(c, vec3<f32>(0.95, 0.35, 0.7), 0.25 * smoothstep(0.2, 0.9, st)), 4.0, 0.02);
        }
        c = saturate_by(c, 1.45);
        let l = luma(c);
        // Ben-Day dots: a rotated dot screen, dots growing in the darker tones.
        let rs = rot2(fs, 0.2618) / 7.5;
        let cell = fract(rs) - vec2<f32>(0.5);
        let dot_r = mix(0.42, 0.06, smoothstep(0.08, 0.75, l));
        let dots = smoothstep(dot_r + 0.05, dot_r - 0.03, length(cell));
        let dot_col = select(c * 0.35 + vec3<f32>(0.08, 0.0, 0.12), vec3<f32>(0.95, 0.2, 0.55), bg && !lvl);
        c = mix(c, dot_col, dots * select(0.85, 0.35, bg && !lvl));
        // Second, yellow screen in the highlights.
        let rs2 = rot2(fs, 1.309) / 6.0;
        let dots2 = smoothstep(0.2, 0.12, length(fract(rs2) - vec2<f32>(0.5))) * smoothstep(0.55, 0.85, l);
        c = mix(c, c * vec3<f32>(1.05, 1.0, 0.55), dots2 * 0.5);
        // Hatching in the deep shadows.
        let hatch = smoothstep(0.32, 0.18, abs(fract((fs.x + fs.y) / 5.0) - 0.5)) * smoothstep(0.22, 0.06, l);
        c = mix(c, INK, hatch * 0.8);
        if (!bg) {
            let w = max(2, i32(round(2.8 * ps)));
            let ink = contour(p, w, 0.22, 0.36, 0.85);
            c = mix(c, INK, ink);
        }
        rgb = c;
    } else if (style == 10) {
        // Anime / Genshin: fine lines, a clean bright sky with soft clouds, glowing highlights.
        if (studio_sky) {
            let sky = mix(vec3<f32>(0.86, 0.95, 1.0), vec3<f32>(0.24, 0.55, 0.96), smoothstep(0.1, 0.9, st));
            // Clouds gather in a band low in the frame.
            let band = smoothstep(0.05, 0.3, st) * smoothstep(0.75, 0.4, st);
            let cl = clouds(fs * vec2<f32>(0.8, 1.4), 1.0, 150.0, 0.62 - band * 0.12) * band;
            let under = smoothstep(0.5, 0.75, fbm(fs / 70.0 + vec2<f32>(0.0, 0.35)));
            rgb = mix(sky, mix(vec3<f32>(1.0), vec3<f32>(0.78, 0.84, 0.98), under), cl);
        }
        rgb = saturate_by(rgb, 1.15) * 1.04 + vec3<f32>(0.02, 0.015, 0.03);
        if (!bg) {
            let w = max(1, i32(round(1.2 * ps)));
            let ink = contour(p, w, 0.18, 0.32, 0.6);
            rgb = mix(rgb, rgb * 0.3 + vec3<f32>(0.06, 0.03, 0.06), ink);
        }
        rgb += bloom(pf, 12.0 * ps, 0.68) * vec3<f32>(1.0, 0.95, 0.9) * 1.4;
    } else if (style == 11) {
        // Ghibli Gouache: flattened opaque brushwork, warm pastel grade, painted clouds, paper.
        let k = kuwahara(p, max(1, i32(round(2.0 * ps))));
        var c = k.rgb / max(k.a, 1e-4);
        if (studio_sky) {
            let sky = mix(vec3<f32>(0.8, 0.9, 0.9), vec3<f32>(0.3, 0.56, 0.84), smoothstep(0.1, 0.85, st));
            // Tall summer cumulus rising from low in the frame.
            let band = smoothstep(0.0, 0.25, st) * smoothstep(0.85, 0.45, st);
            let cl = clouds(fs * vec2<f32>(0.9, 1.1), 1.0, 200.0, 0.6 - band * 0.1) * band;
            let shade = smoothstep(0.45, 0.8, fbm(fs / 60.0 + vec2<f32>(2.0, 7.4)));
            c = mix(sky, mix(vec3<f32>(1.0, 0.98, 0.92), vec3<f32>(0.7, 0.74, 0.88), shade), cl);
        }
        c = split_tone(c, vec3<f32>(0.4, 0.5, 0.58), vec3<f32>(0.6, 0.53, 0.42), 0.55);
        c = posterize(saturate_by(c, 1.12), 7.0, 0.22) * 0.92 + vec3<f32>(0.06, 0.055, 0.035);
        if (!bg) {
            let ink = contour(p, max(1, i32(round(1.3 * ps))), 0.3, 0.5, 0.3);
            c = mix(c, c * 0.42 + vec3<f32>(0.07, 0.045, 0.02), ink * 0.65);
        }
        let grain = 0.94 + 0.08 * fbm(fs / 2.5);
        rgb = c * grain;
    } else if (style == 12) {
        // Cartoon 2D: hard flat fills and thick black outlines; the sky in flat bands.
        rgb = posterize(saturate_by(rgb, 1.25), 4.0, 0.0);
        if (!bg) {
            let w = max(2, i32(round(3.4 * ps)));
            let ink = contour(p, w, 0.3, 0.42, 0.9);
            rgb = mix(rgb, vec3<f32>(0.01, 0.01, 0.02), ink);
        }
    } else if (style == 13) {
        // Sketch: graphite tone hatched in two directions, shaky contours, toothy paper.
        let wob = (vec2<f32>(vnoise(fs / 25.0), vnoise(fs / 25.0 + vec2<f32>(9.1, 3.7))) - vec2<f32>(0.5)) * 3.0 * ps;
        let q = p + vec2<i32>(round(wob));
        let tooth = 0.93 + 0.09 * fbm(fs / 1.6);
        if (bg) {
            rgb = PAPER * tooth;
            out_a = 1.0;
        } else {
            let l = luma(rgb);
            let dark = 1.0 - smoothstep(0.08, 0.8, l);
            let h1 = abs(fract((fs.x + fs.y) / 5.0) - 0.5);
            let h2 = abs(fract((fs.x - fs.y) / 4.0) - 0.5);
            let jitter = 0.8 + 0.4 * vnoise(fs / 6.0);
            let line1 = (1.0 - smoothstep(0.1, 0.22, h1)) * smoothstep(0.2, 0.55, dark) * 0.65 * jitter;
            let line2 = (1.0 - smoothstep(0.1, 0.22, h2)) * smoothstep(0.55, 0.85, dark) * 0.6 * jitter;
            let w = max(1, i32(round(1.8 * ps)));
            let ink = max(depth_edge(q, w, 0.01, 0.03),
                smoothstep(0.12, 0.26, color_edge(q, max(1, i32(round(ps))))) * 0.7);
            let tone = mix(1.0, 0.82, dark * 0.6);
            let graphite = vec3<f32>(0.16, 0.16, 0.18);
            var g = PAPER * tone;
            g = mix(g, graphite, max(max(line1, line2), ink * (0.75 + 0.25 * vnoise(fs / 3.0))));
            rgb = g * tooth;
        }
    } else if (style == 14) {
        // Sketch Color: coloured pencil on paper (paper shows between the strokes, more in the
        // lights), hatched shadows and graphite contours.
        let tooth = fbm(fs / 1.4);
        // Straight parallel pencil strokes with uneven pressure, broken into lengths.
        let r = rot2(fs, -0.95);
        let lane = floor(r.y / 1.9);
        let in_lane = 1.0 - smoothstep(0.25, 0.5, abs(fract(r.y / 1.9) - 0.5));
        let pressure = vnoise(vec2<f32>(r.x / 16.0 + hash2(vec2<i32>(i32(lane), 3)) * 40.0, lane * 0.31));
        let strokes = in_lane * (0.45 + 0.55 * pressure) * 0.7 + tooth * 0.3;
        var c = posterize(saturate_by(rgb, 1.25), 6.0, 0.2);
        if (bg) {
            // The sky: a light wash of its own hue on paper.
            let hue = c - vec3<f32>(luma(c));
            c = PAPER * 0.82 + hue * 0.6 + vec3<f32>(0.05);
        }
        let l = luma(c);
        // Coverage: dark colours fill the tooth, light ones leave paper showing.
        let cover = smoothstep(0.2, 0.9, (1.0 - l) * 0.9 + strokes * 0.8 - 0.18);
        c = mix(PAPER, c, mix(0.15, 1.0, cover));
        let h1 = abs(fract((fs.x - fs.y) / 4.5) - 0.5);
        let hatch = (1.0 - smoothstep(0.08, 0.2, h1)) * smoothstep(0.5, 0.12, l) * (0.6 + 0.4 * vnoise(fs / 5.0));
        c = mix(c, c * 0.5, hatch);
        if (!bg) {
            let wob = (vec2<f32>(vnoise(fs / 25.0), vnoise(fs / 25.0 + vec2<f32>(9.1, 3.7))) - vec2<f32>(0.5)) * 2.5 * ps;
            let q = p + vec2<i32>(round(wob));
            let ink = max(depth_edge(q, max(1, i32(round(1.6 * ps))), 0.01, 0.03),
                smoothstep(0.15, 0.3, color_edge(q, max(1, i32(round(ps))))) * 0.6);
            c = mix(c, vec3<f32>(0.14, 0.12, 0.14), ink * 0.85);
        }
        rgb = c * (0.95 + 0.06 * tooth);
        out_a = select(a, 1.0, bg);
    } else if (style == 15) {
        // Noir: crushed contrast, grain and a heavy vignette.
        var g = luma(rgb);
        if (bg) {
            g = g * 0.55;
        } else {
            g = smoothstep(0.02, 0.95, g);
        }
        let frame_n = i32(floor(time * 24.0)) * (1 - i32(pu.extra.x));
        let grain = (hash2(vec2<i32>(fs * 1.5) + vec2<i32>(frame_n * 131, frame_n * 71)) - 0.5) * 0.09;
        g = (g + grain) * vignette(in.uv, 0.55);
        rgb = vec3<f32>(max(g, 0.0));
    } else if (style == 16) {
        // Neon Pop: the frame sinks into the dark; every edge glows in neon.
        var base = saturate_by(rgb, 1.6) * 0.28;
        if (studio_sky) {
            base = mix(vec3<f32>(0.12, 0.02, 0.18), vec3<f32>(0.01, 0.0, 0.04), smoothstep(0.0, 0.8, st));
            // A neon floor grid below the horizon.
            let fuv = full_uv(in.uv);
            if (fuv.y > 0.66) {
                let depth_t = (fuv.y - 0.62) * 4.0;
                let gx = abs(fract((fuv.x - 0.5) * full_aspect() * 9.0 / depth_t) - 0.5);
                let gy = abs(fract(4.0 / depth_t) - 0.5);
                let grid = max(smoothstep(0.06, 0.0, gx * 0.5 / depth_t * 3.0), smoothstep(0.05, 0.0, gy));
                base += vec3<f32>(1.0, 0.15, 0.8) * grid * 0.6 * smoothstep(0.66, 0.9, fuv.y);
            }
            base += vec3<f32>(1.0, 0.3, 0.6) * exp(-abs(fuv.y - 0.66) * 60.0) * 0.5;
        }
        let hue_src = normalize(max(saturate_by(rgb, 2.0), vec3<f32>(0.01)) + vec3<f32>(0.05));
        let pos_hue = mix(vec3<f32>(0.1, 0.95, 1.0), vec3<f32>(1.0, 0.15, 0.85), smoothstep(0.2, 0.8, full_uv(in.uv).x + 0.2 * sin(fs.y / 90.0)));
        let neon = normalize(mix(pos_hue, hue_src, 0.45)) * 1.5;
        var e = 0.0;
        if (!bg) {
            e = contour(p, max(1, i32(round(1.6 * ps))), 0.15, 0.3, 0.7);
        }
        let halo = near_silhouette(p, 4.0 * ps) * 0.6 + near_silhouette(p, 10.0 * ps) * 0.35;
        rgb = base + neon * (e * 1.1 + halo * 0.55);
        rgb += bloom(pf, 10.0 * ps, 0.5) * 0.8;
        out_a = max(a, min(halo, 1.0));
    } else if (style == 17) {
        // Watercolor: wobbly edges, soft bleed, flat washes that pool dark at their edges,
        // granulation and paper; the sky a pale wash.
        let wob = (vec2<f32>(fbm(fs / 60.0), fbm(fs / 60.0 + vec2<f32>(17.3, 4.1))) - vec2<f32>(0.5)) * 6.0 * ps;
        let q = p + vec2<i32>(round(wob));
        let qbg = is_background(q);
        if (qbg) {
            let sky = rgb_at(q);
            rgb = mix(PAPER, sky * 0.85 + PAPER * 0.25, 0.42 + 0.18 * fbm(fs / 140.0));
            out_a = 1.0;
        } else {
            let k = kuwahara(q, max(1, i32(round(1.4 * ps))));
            let o = 1.6 * ps;
            let qf = pf + wob;
            var s = k * 0.5;
            s += samp(qf + vec2<f32>(o, 0.0)) * 0.125;
            s += samp(qf - vec2<f32>(o, 0.0)) * 0.125;
            s += samp(qf + vec2<f32>(0.0, o)) * 0.125;
            s += samp(qf - vec2<f32>(0.0, o)) * 0.125;
            let pool = smoothstep(0.04, 0.2, color_edge(q, max(1, i32(round(2.0 * ps)))));
            let gran = fbm(fs / 2.2);
            var c = s.rgb / max(s.a, 1e-4);
            // Transparent pigment: lighter, a little desaturated, paper glowing through.
            c = mix(saturate_by(c, 0.95), PAPER, 0.22 + 0.1 * fbm(fs / 30.0)) * (1.0 - pool * 0.38) * (0.88 + 0.2 * gran);
            let line = depth_edge(q, max(1, i32(round(1.2 * ps))), 0.02, 0.06);
            rgb = mix(c, c * 0.45, line * 0.75);
            out_a = max(s.a, a);
        }
        rgb = rgb * (0.94 + 0.08 * fbm(fs / 6.0));
    } else if (style == 19) {
        // Oil Paint: Kuwahara dabs, bristle strokes across the form, impasto ridges lit from the
        // upper left, canvas weave.
        let k = kuwahara(p, max(1, i32(round(5.0 * ps))));
        var c = k.rgb / max(k.a, 1e-4);
        let g = luma_grad(p, max(1, i32(round(3.0 * ps))));
        let ang = atan2(g.y, g.x) + 1.5708 + (vnoise(fs / 45.0) - 0.5) * 1.6;
        let stroke = stroke_tex(fs, ang, 5.0, 16.0);
        let bristle = (vnoise(rot2(fs, -ang) * vec2<f32>(0.08, 1.4)) - 0.5);
        let ridge_light = stroke * 0.14 + bristle * 0.16
            + dot(normalize(g + vec2<f32>(1e-4)), vec2<f32>(-0.7, -0.7)) * min(length(g) * 2.5, 1.0) * 0.12;
        c = saturate_by(c, 1.3) * (1.0 + ridge_light);
        let weave = (sin(fs.x * 2.6) * 0.5 + sin(fs.y * 2.6) * 0.5) * 0.035;
        rgb = s_curve(c * 1.05, 0.35) * (1.0 + weave) * vignette(in.uv, 0.3);
    } else if (style == 20) {
        // Ink Wash: grey ink bleeding into rice paper, brush contours, washed sky.
        let fib = fbm(fs / 3.0) * 0.6 + fbm(fs * vec2<f32>(0.08, 0.6)) * 0.4;
        let paper = vec3<f32>(0.93, 0.9, 0.84) * (0.95 + 0.06 * fib);
        let bleed = (vec2<f32>(fbm(fs / 18.0), fbm(fs / 18.0 + vec2<f32>(4.0, 9.0))) - vec2<f32>(0.5)) * 7.0 * ps;
        let s = blur9(pf + bleed, 3.0 * ps);
        let l = luma(s.rgb / max(s.a, 1e-4));
        if (bg) {
            // Sky: paper with a soft wash at the top and faint far hills of ink.
            let wash = smoothstep(0.5, 1.0, st) * 0.18 + (1.0 - smoothstep(0.0, 0.25, st)) * 0.1;
            let hills = smoothstep(0.02, 0.0, full_uv(in.uv).y - 0.72 - 0.08 * fbm(vec2<f32>(fs.x / 220.0, 3.0))) * 0.12;
            rgb = paper * (1.0 - wash - hills * select(1.0, 0.0, lvl));
            if (lvl) {
                rgb = mix(rgb, paper * (0.4 + 0.6 * l), 0.4);
            }
            out_a = 1.0;
        } else {
            let ink_amt = pow(1.0 - l, 1.3);
            let levels = floor(ink_amt * 4.0 + (fbm(fs / 45.0) - 0.5) * 0.6 + 0.5) / 4.0;
            var c = paper * (1.0 - clamp(mix(ink_amt, levels, 0.5), 0.0, 0.95));
            let w = max(1, i32(round((1.4 + 1.6 * vnoise(fs / 30.0)) * ps)));
            let ink = contour(p, w, 0.2, 0.36, 0.5) * (0.55 + 0.45 * vnoise(fs / 7.0));
            c = mix(c, vec3<f32>(0.06, 0.06, 0.07), ink);
            rgb = c;
            out_a = max(s.a, a);
        }
    } else if (style == 22) {
        // Van Gogh: thick strokes swirling along a flow field, ultramarine and chrome yellow.
        let sm = flow_smear(pf, ps, 1, select(1.5, 3.0, bg) * ps, select(2.4, 3.2, bg));
        var c = sm.rgb / max(sm.a, 1e-4);
        let streak = (g_streak - 0.5) * 2.0;
        var l = luma(c);
        if (bg) {
            // Swirling sky: the sky's brightness re-painted in ultramarine, cobalt, pale blue and
            // yellow-white eddies, all in strokes.
            let swirl = vnoise(fs / 160.0) * 0.6 + vnoise(fs / 70.0 + vec2<f32>(4.0, 2.0)) * 0.4;
            let t = clamp(l * 0.9 + (swirl - 0.5) * 0.7 + streak * 0.12, 0.0, 1.0);
            let deep = vec3<f32>(0.06, 0.12, 0.42);
            let cobalt = vec3<f32>(0.16, 0.36, 0.78);
            let pale = vec3<f32>(0.55, 0.74, 0.92);
            let gold = vec3<f32>(0.98, 0.88, 0.45);
            c = mix(mix(deep, cobalt, smoothstep(0.0, 0.4, t)), mix(pale, gold, smoothstep(0.75, 0.95, t)), smoothstep(0.35, 0.75, t));
            if (lvl) {
                c = mix(c, sm.rgb / max(sm.a, 1e-4), 0.35);
            }
        } else {
            // Palette pull: darks to ultramarine, lights to chrome yellow.
            c = mix(c, c * vec3<f32>(0.6, 0.75, 1.6) + vec3<f32>(0.0, 0.02, 0.08), (1.0 - smoothstep(0.15, 0.5, l)) * 0.7);
            c = mix(c, c * vec3<f32>(1.25, 1.1, 0.55), smoothstep(0.5, 0.85, l) * 0.6);
            c = saturate_by(c, 1.4);
        }
        c = c * (1.0 + streak * 0.3);
        if (!bg) {
            let ink = contour(p, max(1, i32(round(2.0 * ps))), 0.25, 0.4, 0.5);
            c = mix(c, vec3<f32>(0.05, 0.08, 0.3), ink * 0.85);
        }
        rgb = c;
    } else if (style == 23) {
        // Soft Studio: the sky becomes a seamless photo-studio sweep lit from the front, with a
        // touch of the sky's own hue; everything gets a gentle vignette.
        if (studio_sky) {
            let sky_l = luma(rgb);
            let tint = (rgb - vec3<f32>(sky_l)) * 0.35;
            let aspect = full_aspect();
            let d = length((full_uv(in.uv) - vec2<f32>(0.5, 0.42)) * vec2<f32>(aspect, 1.0));
            let sweep = mix(vec3<f32>(0.93, 0.92, 0.90), vec3<f32>(0.60, 0.61, 0.64), smoothstep(0.05, 0.85, d));
            rgb = sweep + tint;
        } else if (lvl) {
            // A clean, softly lit set: colour cast eased toward neutral, shadows lifted.
            let l = luma(rgb);
            rgb = mix(rgb, vec3<f32>(l) * vec3<f32>(1.02, 1.0, 0.98), 0.25) * 0.86 + vec3<f32>(0.1);
        }
        rgb = rgb * vignette(in.uv, 0.22);
    } else if (style == 24) {
        // Ink Outline: bold black contours; the set's shadows fill with ink; a flat banded sky.
        if (bg) {
            let l = max(luma(rgb), 1e-3);
            let lq = (floor(l * 4.0) + 0.5) / 4.0;
            rgb = rgb * (lq / l);
        } else {
            if (lvl) {
                let l = luma(rgb);
                rgb = mix(INK, rgb * 1.15, smoothstep(0.14, 0.2, l + (vnoise(fs / 4.0) - 0.5) * 0.04));
            }
            let w = max(2, i32(round(3.0 * ps)));
            let ink = contour(p, w, 0.22, 0.38, 0.8);
            rgb = mix(rgb, INK, ink);
        }
        rgb = rgb * vignette(in.uv, 0.2);
    } else if (style == 25) {
        // Dreamy Glow: bloom from the bright parts, lifted blacks, soft vignette.
        let b = bloom(pf, 17.0 * ps, 0.47);
        var c = rgb + b * vec3<f32>(1.0, 0.9, 0.82) * 1.6;
        c = c * 0.92 + vec3<f32>(0.06, 0.05, 0.08);
        rgb = c * vignette(in.uv, 0.18);
        out_a = max(a, min(luma(b) * 2.0, 1.0));
    }

    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb * out_a, out_a);
}
