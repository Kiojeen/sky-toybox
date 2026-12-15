// The "Dear Van Gogh" look: the frame is built from separate strokes of thick paint, the way
// the season's levels are. Every stroke is a ribbon along a cubic curve that lies on the
// surface, takes one colour from what is under its middle, is cut to the shape of a real
// brush mark and catches the light on its bristle ridges.
//
// `KID` strokes hang on a worn part and move with it. `SCENE` strokes cover everything drawn
// before the kids: they sit on the surfaces found in the depth buffer, snapped to a grid in the
// world so they stay put as the camera moves, and on a sphere of directions for the sky.

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    eye_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    ground_color: vec4<f32>,
    style_params: vec4<f32>,
    point_light_pos: vec4<f32>,
    point_light_color: vec4<f32>,
    rim_dir: vec4<f32>,
    rim_color: vec4<f32>,
    bg_top: vec4<f32>,
    bg_bottom: vec4<f32>,
};
@group(0) @binding(0) var<uniform> frame: FrameUniforms;

// x, y = bristle normal, z = stroke mask; one layer per brush mark.
@group(2) @binding(0) var brush_tex: texture_2d_array<f32>;
@group(2) @binding(1) var brush_samp: sampler;

/// Pieces along a stroke; a triangle strip of (SEGMENTS + 1) * 2 corners.
const SEGMENTS: f32 = 6.0;
const TAU: f32 = 6.2831853;

struct Stroke {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec3<f32>,
    @location(2) n: vec3<f32>,
    @location(3) along: vec3<f32>,
    @location(4) world: vec3<f32>,
    @location(5) @interpolate(flat) rnd: vec4<f32>,
};

struct Painted {
    @location(0) color: vec4<f32>,
    @builtin(sample_mask) cover: u32,
};

fn hidden() -> Stroke {
    var o: Stroke;
    o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    return o;
}

fn hash4(p: vec3<f32>) -> vec4<f32> {
    var q = fract(p.xyzx * vec4<f32>(0.1031, 0.1030, 0.0973, 0.1099));
    q += dot(q, q.wzxy + 33.33);
    return fract((q.xxyz + q.yzzw) * q.zywx);
}

fn vnoise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let x00 = mix(hash4(i).x, hash4(i + vec3<f32>(1.0, 0.0, 0.0)).x, u.x);
    let x10 = mix(hash4(i + vec3<f32>(0.0, 1.0, 0.0)).x, hash4(i + vec3<f32>(1.0, 1.0, 0.0)).x, u.x);
    let x01 = mix(hash4(i + vec3<f32>(0.0, 0.0, 1.0)).x, hash4(i + vec3<f32>(1.0, 0.0, 1.0)).x, u.x);
    let x11 = mix(hash4(i + vec3<f32>(0.0, 1.0, 1.0)).x, hash4(i + vec3<f32>(1.0, 1.0, 1.0)).x, u.x);
    return mix(mix(x00, x10, u.y), mix(x01, x11, u.y), u.z);
}

/// Direction on the plane `n` that circles the hills and hollows of a noise field, so strokes
/// wind around eddies.
fn swirl(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let e = 0.08;
    let c = vnoise3(p);
    let g = vec3<f32>(
        vnoise3(p + vec3<f32>(e, 0.0, 0.0)) - c,
        vnoise3(p + vec3<f32>(0.0, e, 0.0)) - c,
        vnoise3(p + vec3<f32>(0.0, 0.0, e)) - c,
    ) / e;
    return cross(n, g);
}

fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
    let hi = max(c.r, max(c.g, c.b));
    let d = hi - min(c.r, min(c.g, c.b));
    if (d < 1e-5) {
        return vec3<f32>(0.0, 0.0, hi);
    }
    var h = (c.r - c.g) / d + 4.0;
    if (hi == c.r) {
        h = (c.g - c.b) / d;
    } else if (hi == c.g) {
        h = (c.b - c.r) / d + 2.0;
    }
    return vec3<f32>(fract(h / 6.0), d / hi, hi);
}

fn hsv_to_rgb(c: vec3<f32>) -> vec3<f32> {
    let k = abs(fract(c.xxx + vec3<f32>(1.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0);
    return c.z * mix(vec3<f32>(1.0), clamp(k - 1.0, vec3<f32>(0.0), vec3<f32>(1.0)), c.y);
}

/// One stroke's paint: the colour underneath, mixed a little differently each time.
fn mix_paint(c: vec3<f32>, r: vec4<f32>, spread: f32) -> vec3<f32> {
    // Brightness is varied in display space, where equal steps look equal.
    var h = rgb_to_hsv(pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)));
    h.x = fract(h.x + (r.x - 0.5) * 0.05 * spread + 1.0);
    h.y = clamp(h.y * (1.08 + (r.y - 0.5) * 0.3 * spread), 0.0, 1.0);
    h.z = h.z * (1.0 + (r.z - 0.5) * 0.22 * spread);
    return pow(hsv_to_rgb(h), vec3<f32>(2.2));
}

struct Ribbon { p0: vec3<f32>, t0: vec3<f32>, p1: vec3<f32>, t1: vec3<f32>, n: vec3<f32>, w: f32 };

/// Places corner `vid` of a stroke. `lift` raises the tail end off the surface so strokes
/// overlap like shingles.
fn lay(r: Ribbon, vid: u32, lift: f32) -> Stroke {
    let side = f32(vid & 1u) * 2.0 - 1.0;
    let t = f32(vid >> 1u) / SEGMENTS;
    let t2 = t * t;
    let t3 = t2 * t;
    let mid = r.p0 * (2.0 * t3 - 3.0 * t2 + 1.0) + r.t0 * (t3 - 2.0 * t2 + t)
        + r.p1 * (3.0 * t2 - 2.0 * t3) + r.t1 * (t3 - t2);
    let vel = r.p0 * (6.0 * t2 - 6.0 * t) + r.t0 * (3.0 * t2 - 4.0 * t + 1.0)
        + r.p1 * (6.0 * t - 6.0 * t2) + r.t1 * (3.0 * t2 - 2.0 * t);
    let along = normalize(vel + vec3<f32>(1e-6, 0.0, 0.0));
    let across = normalize(cross(r.n, along));
    var o: Stroke;
    o.world = mid + across * side * r.w * 0.5 + r.n * lift * t;
    o.uv = vec2<f32>(side * 0.5 + 0.5, t);
    o.n = r.n;
    o.along = along;
    return o;
}

struct Mark { n: vec3<f32>, cover: f32 };

/// Cuts the ribbon to a brush mark and tips the normal over its ridges.
fn brush_mark(in: Stroke, relief: f32) -> Mark {
    let flip = step(vec2<f32>(0.5), in.rnd.xy);
    let uv = mix(in.uv, vec2<f32>(1.0) - in.uv, flip);
    let layer = i32(min(in.rnd.z * f32(textureNumLayers(brush_tex)), f32(textureNumLayers(brush_tex)) - 1.0));
    let s = textureSample(brush_tex, brush_samp, uv, layer);
    let width = max(fwidth(s.z), 1e-3);
    var m: Mark;
    m.cover = clamp((s.z - 0.5) / width + 0.5, 0.0, 1.0);
    let t = (s.xy * 2.0 - 1.0) * (1.0 - 2.0 * flip) * relief;
    let along = normalize(in.along);
    let n = normalize(in.n);
    let across = normalize(cross(n, along));
    m.n = normalize(across * t.x + along * t.y + n);
    return m;
}

/// Which of the pixel's samples the paint covers (keeps edges smooth without blending).
fn samples_of(cover: f32) -> u32 {
    let k = u32(cover * f32(SAMPLES) + 0.5);
    return (1u << k) - 1u;
}
