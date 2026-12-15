// The print bed: the figure as plastic under soft studio light, with the check results painted
// on when asked. World space is millimetres, Y up.

struct Frame {
    view_proj: mat4x4f,
    light_proj: mat4x4f,
    eye: vec4f,
    // Direction to the light; w: depth bias of the shadow map.
    sun: vec4f,
    // Half width, half depth, corner radius, 1 when the plate is drawn.
    bed: vec4f,
    plate: vec4f,
    line: vec4f,
    sky: vec4f,
    floor: vec4f,
    warn: vec4f,
    bad: vec4f,
    // What is painted (0 colours, 1 plain, 2 overhangs, 3 walls), overhang limit and the
    // thinnest wall, both as shares of what the vertex marks hold.
    mode: vec4f,
}

struct Piece {
    model: mat4x4f,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_cmp: sampler_comparison;
@group(1) @binding(0) var<uniform> piece: Piece;

struct Out {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) marks: vec4f,
}

@vertex
fn vs_figure(@location(0) pos: vec3f, @location(1) normal: vec4f, @location(2) color: vec4f, @location(3) marks: vec4f) -> Out {
    var out: Out;
    let world = piece.model * vec4f(pos, 1.0);
    out.clip = frame.view_proj * world;
    out.world = world.xyz;
    out.normal = (piece.model * vec4f(normal.xyz, 0.0)).xyz;
    out.color = color.rgb;
    out.marks = marks;
    return out;
}

@vertex
fn vs_shadow(@location(0) pos: vec3f) -> @builtin(position) vec4f {
    return frame.light_proj * (piece.model * vec4f(pos, 1.0));
}

fn to_linear(c: vec3f) -> vec3f {
    return pow(max(c, vec3f(0.0)), vec3f(2.2));
}

fn to_screen(c: vec3f) -> vec3f {
    return pow(max(c, vec3f(0.0)), vec3f(1.0 / 2.2));
}

// How much light reaches a point, from nine taps.
fn lit(world: vec3f, normal: vec3f) -> f32 {
    let p = frame.light_proj * vec4f(world + normal * 0.35, 1.0);
    let uv = vec2f(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) {
        return 1.0;
    }
    let texel = 1.6 / f32(textureDimensions(shadow_map).x);
    var sum = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = uv + vec2f(f32(x), f32(y)) * texel;
            sum += textureSampleCompareLevel(shadow_map, shadow_cmp, at, p.z - frame.sun.w);
        }
    }
    return sum / 9.0;
}

@fragment
fn fs_figure(in: Out) -> @location(0) vec4f {
    let n = normalize(in.normal);
    let v = normalize(frame.eye.xyz - in.world);
    let clay = vec3f(0.70, 0.69, 0.68);
    var base = to_linear(in.color);
    let kind = i32(frame.mode.x + 0.5);
    if kind != 0 {
        base = to_linear(clay);
    }
    if kind == 2 {
        let a = in.marks.x;
        let near = smoothstep(frame.mode.y - 0.14, frame.mode.y, a);
        let over = smoothstep(frame.mode.y, frame.mode.y + 0.10, a);
        base = mix(mix(base, to_linear(frame.warn.rgb), near * 0.9), to_linear(frame.bad.rgb), over);
    }
    if kind == 3 {
        let t = in.marks.y;
        let near = 1.0 - smoothstep(frame.mode.z * 1.1, frame.mode.z * 1.6, t);
        let thin = 1.0 - smoothstep(frame.mode.z * 0.96, frame.mode.z * 1.02, t);
        base = mix(mix(base, to_linear(frame.warn.rgb), near * 0.9), to_linear(frame.bad.rgb), thin);
    }
    let sun = frame.sun.xyz;
    let shade = lit(in.world, n);
    let key = max(dot(n, sun), 0.0) * shade;
    let up = n.y * 0.5 + 0.5;
    let around = mix(vec3f(0.20, 0.19, 0.19), vec3f(0.42, 0.44, 0.48), up);
    // A second, weaker light from the camera's side keeps the far side readable.
    let fill = max(dot(n, normalize(v + vec3f(0.0, 0.25, 0.0))), 0.0) * 0.20;
    let edge = pow(1.0 - max(dot(n, v), 0.0), 4.0) * 0.10;
    let h = normalize(v + sun);
    let gloss = pow(max(dot(n, h), 0.0), 36.0) * 0.10 * shade;
    var c = base * (around + vec3f(0.78, 0.75, 0.70) * key + fill) + edge * up + gloss;
    return vec4f(to_screen(c), 1.0);
}

struct Flat {
    @builtin(position) clip: vec4f,
    @location(0) at: vec2f,
}

@vertex
fn vs_plate(@builtin(vertex_index) i: u32) -> Flat {
    let k = array<vec2f, 6>(vec2f(-1.0, -1.0), vec2f(-1.0, 1.0), vec2f(1.0, 1.0), vec2f(-1.0, -1.0), vec2f(1.0, 1.0), vec2f(1.0, -1.0))[i];
    var out: Flat;
    out.at = k * (frame.bed.xy + 4.0);
    // A hair below the figure, which stands on exactly zero.
    out.clip = frame.view_proj * vec4f(out.at.x, -0.05, out.at.y, 1.0);
    return out;
}

// Covered share of the pixel by lines every `step` millimetres.
fn grid(at: vec2f, step: f32, width: f32) -> f32 {
    let g = at / step;
    let w = max(fwidth(g), vec2f(1e-5));
    let d = abs(fract(g - 0.5) - 0.5) / w;
    let l = 1.0 - min(min(d.x, d.y) / width, 1.0);
    // Lines closer together than a pixel would shimmer.
    return l * clamp(1.0 - max(w.x, w.y) * 2.5, 0.0, 1.0);
}

@fragment
fn fs_plate(in: Flat) -> @location(0) vec4f {
    let q = abs(in.at) - frame.bed.xy + frame.bed.z;
    let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - frame.bed.z;
    let aa = max(fwidth(d), 1e-4);
    let inside = clamp(0.5 - d / aa, 0.0, 1.0);
    let border = clamp(1.0 - abs(d + aa) / (aa * 1.2), 0.0, 1.0);
    let shade = lit(vec3f(in.at.x, 0.0, in.at.y), vec3f(0.0, 1.0, 0.0));
    var c = frame.plate.rgb;
    c = mix(c, frame.line.rgb, grid(in.at, 10.0, 1.0) * 0.35);
    c = mix(c, frame.line.rgb, grid(in.at, 50.0, 1.4) * 0.65);
    c = mix(c, frame.line.rgb, border);
    c *= mix(0.62, 1.0, shade);
    return vec4f(c, inside);
}

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> Flat {
    var out: Flat;
    let k = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    out.clip = vec4f(k * 2.0 - 1.0, 1.0, 1.0);
    out.at = k;
    return out;
}

@fragment
fn fs_sky(in: Flat) -> @location(0) vec4f {
    let t = smoothstep(0.0, 1.0, in.at.y);
    // Half a step of noise hides the bands of a gradient this quiet.
    let noise = fract(sin(dot(in.clip.xy, vec2f(12.9898, 78.233))) * 43758.5453) - 0.5;
    return vec4f(mix(frame.floor.rgb, frame.sky.rgb, t) + noise / 255.0, 1.0);
}
