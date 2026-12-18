// The finishing pass of a film frame: lens blur, then grade, then dissolve and dip.
// `DEPTH_TEXTURE` becomes the multisampled or plain depth type before compiling.
// Colours in the pictures are premultiplied display values.

struct Finish {
    size: vec4<f32>,    // w, h, 1/w, 1/h
    window: vec4<f32>,  // left, top, width, height of this target in the whole image
    lens: vec4<f32>,    // near, far, focus distance, blur radius (px) at infinity
    zone: vec4<f32>,    // nearest and farthest distance kept sharp, unused, unused
    grade: vec4<f32>,   // exposure stops, contrast, saturation, warmth
    film: vec4<f32>,    // vignette, grain, time, px per 1/1000 height
    mixes: vec4<f32>,   // share of the kept picture, dip grey, dip amount, largest blur (px)
};

@group(0) @binding(0) var<uniform> u: Finish;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: DEPTH_TEXTURE;
@group(0) @binding(3) var kept: texture_2d<f32>;
@group(0) @binding(4) var samp: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// Distance from the camera plane, in studio units.
fn distance_at(p: vec2<i32>) -> f32 {
    let q = clamp(p, vec2<i32>(0), vec2<i32>(u.size.xy) - vec2<i32>(1));
    let d = textureLoad(depth_tex, q, 0);
    let n = u.lens.x;
    let f = u.lens.y;
    return n * f / max(f - d * (f - n), 1e-4);
}

// Blur radius in pixels: negative in front of the sharp zone, positive behind it, 0 within. Each
// side blurs as a lens focused on that edge of the zone would.
fn blur_at(dist: f32) -> f32 {
    let d = max(dist, 0.05);
    let edge = clamp(d, u.zone.x, u.zone.y);
    let r = (1.0 - edge / d) * u.lens.w;
    return clamp(r, -u.mixes.w, u.mixes.w);
}

fn dither(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

const TAPS: i32 = 72;
const LOOKS: i32 = 16;

fn lens_blur(px: vec2<f32>) -> vec4<f32> {
    let centre = textureLoad(picture, vec2<i32>(px), 0);
    if (u.lens.w <= 0.0) {
        return centre;
    }
    let own = blur_at(distance_at(vec2<i32>(px)));
    let turn = dither(px) * 6.2831853;
    // The taps cover this pixel's own blur, or more where something blurred in front of it
    // reaches over it; so small blurs are as smooth as large ones.
    var reach = abs(own);
    for (var i = 0; i < LOOKS; i++) {
        let r = (f32(i) + 0.5) / f32(LOOKS) * u.mixes.w;
        let a = f32(i) * 2.3999632 + turn;
        let theirs = blur_at(distance_at(vec2<i32>(px + vec2<f32>(cos(a), sin(a)) * r)));
        if (theirs < own && -theirs >= r) {
            reach = max(reach, -theirs);
        }
    }
    if (reach < 0.5) {
        return centre;
    }
    var sum = centre;
    var weight = 1.0;
    for (var i = 1; i <= TAPS; i++) {
        // An even disc of taps, turned per pixel.
        let r = sqrt((f32(i) - 0.5) / f32(TAPS)) * reach;
        let a = f32(i) * 2.3999632 + turn;
        let at = px + vec2<f32>(cos(a), sin(a)) * r;
        let theirs = blur_at(distance_at(vec2<i32>(at)));
        // Something behind this pixel spreads no farther than the pixel itself is blurred, so
        // a blurred background never bleeds over a sharp kid.
        let size = select(abs(theirs), min(abs(theirs), abs(own)), theirs > own);
        let w = smoothstep(r - 1.0, r + 1.0, size);
        // Bright points make discs, as through a real lens.
        let c = textureSampleLevel(picture, samp, at * u.size.zw, 0.0);
        let glint = 1.0 + 2.5 * smoothstep(0.75, 1.0, max(c.r, max(c.g, c.b)));
        sum += c * w * glint;
        weight += w * glint;
    }
    return sum / weight;
}

fn grade(c: vec3<f32>, full_uv: vec2<f32>, px: vec2<f32>) -> vec3<f32> {
    // Exposure and warmth act on light, so undo the display curve first.
    var v = pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)) * exp2(u.grade.x);
    let w = u.grade.w;
    v *= vec3<f32>(1.0 + 0.22 * w, 1.0 + 0.03 * w, 1.0 - 0.24 * w);
    v = pow(v, vec3<f32>(1.0 / 2.2));
    if (u.grade.x > 0.0) {
        // Roll highlights off instead of clipping them.
        let knee = vec3<f32>(0.8);
        v = select(v, knee + (1.0 - knee) * (1.0 - exp(-(v - knee) / (1.0 - knee))), v > knee);
    }
    let k = u.grade.y;
    let s = clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
    // An S-curve to add contrast, a straight squeeze toward mid grey to take it away.
    v = select(mix(v, vec3<f32>(0.46), -k * 0.75), mix(s, s * s * (3.0 - 2.0 * s), k), k > 0.0);
    let grey = dot(v, vec3<f32>(0.2126, 0.7152, 0.0722));
    v = mix(vec3<f32>(grey), v, 1.0 + u.grade.z);
    let d = (full_uv - 0.5) * 1.4142;
    v *= 1.0 - u.film.x * 0.75 * smoothstep(0.35, 1.05, length(d));
    if (u.film.y > 0.0) {
        // Grain is as coarse as 1/900 of the picture, and strongest in the mid tones.
        let cell = floor(px / max(u.film.w * 1.1, 1.0));
        let t = fract(u.film.z * 7.13) * 91.0;
        let n = fract(sin(dot(cell + t, vec2<f32>(12.9898, 78.233))) * 43758.547) - 0.5;
        let m = clamp(grey, 0.0, 1.0);
        v += n * u.film.y * 0.16 * (0.35 + 2.6 * m * (1.0 - m));
    }
    return clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = lens_blur(pos.xy);
    let full_uv = u.window.xy + pos.xy * u.size.zw * u.window.zw;
    let full_px = full_uv * u.size.xy / max(u.window.zw, vec2<f32>(1e-4));
    var out = vec4<f32>(grade(c.rgb / max(c.a, 1e-4), full_uv, full_px) * c.a, c.a);
    if (u.mixes.x > 0.0) {
        out = mix(out, textureLoad(kept, vec2<i32>(pos.xy), 0), u.mixes.x);
    }
    return mix(out, vec4<f32>(vec3<f32>(u.mixes.y), 1.0), u.mixes.z);
}
