struct SceneUniforms {
    inv_view_proj: mat4x4<f32>,
    size: vec4<f32>, // target width, height, pixels per 1/1000 of the image height, 1 = paint the sky
    grid: vec4<f32>, // columns, rows, cell pixels, sky strokes
};
@group(1) @binding(0) var<uniform> su: SceneUniforms;
@group(1) @binding(1) var scene_tex: texture_2d<f32>;
@group(1) @binding(2) var depth_tex: DEPTH_TEXTURE;
@group(1) @binding(3) var scene_samp: sampler;

/// Depth past which nothing but sky was drawn (level surfaces stop at 0.99985).
const SKY_DEPTH: f32 = 0.99988;

fn depth_at(px: vec2<f32>) -> f32 {
    let p = clamp(vec2<i32>(px), vec2<i32>(0), vec2<i32>(su.size.xy) - vec2<i32>(1));
    return textureLoad(depth_tex, p, 0);
}

fn world_at(px: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec2<f32>(px.x / su.size.x * 2.0 - 1.0, 1.0 - px.y / su.size.y * 2.0);
    let w = su.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
    return w.xyz / w.w;
}

fn pixel_of(p: vec3<f32>) -> vec3<f32> {
    let c = frame.view_proj * vec4<f32>(p, 1.0);
    let ndc = c.xyz / max(c.w, 1e-5);
    return vec3<f32>((ndc.x * 0.5 + 0.5) * su.size.x, (0.5 - ndc.y * 0.5) * su.size.y, c.w);
}

fn scene_color(px: vec2<f32>) -> vec3<f32> {
    // A few taps, so a stroke takes the local colour and not one noisy pixel.
    let r = 2.5 * su.size.z;
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let off = vec2<f32>(f32(i & 1) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0) * r;
        sum += textureSampleLevel(scene_tex, scene_samp, (px + off) / su.size.xy, 0.0);
    }
    return sum.rgb / max(sum.a, 1e-4);
}

/// Steps from `px` to a neighbour in the flatter of two directions, as a world vector.
fn slope(px: vec2<f32>, d: f32, p: vec3<f32>, step_px: vec2<f32>) -> vec3<f32> {
    let da = depth_at(px + step_px);
    let db = depth_at(px - step_px);
    if (abs(da - d) < abs(db - d)) {
        return world_at(px + step_px, da) - p;
    }
    return p - world_at(px - step_px, db);
}

@vertex
fn vs_surface(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> Stroke {
    let cols = u32(su.grid.x);
    let cell = vec2<f32>(f32(iid % cols), f32((iid / cols) % u32(su.grid.y)));
    let layer = f32(iid / (cols * u32(su.grid.y)));
    let ps = su.size.z;
    let jitter = hash4(vec3<f32>(cell, layer)).xy;
    let px = (cell + jitter) * su.grid.z;
    let d = depth_at(px);
    if (d >= SKY_DEPTH || px.x >= su.size.x || px.y >= su.size.y) {
        return hidden();
    }
    let p = world_at(px, d);
    var n = cross(slope(px, d, p, vec2<f32>(0.0, 2.0)), slope(px, d, p, vec2<f32>(2.0, 0.0)));
    let nl = length(n);
    let to_eye = normalize(frame.eye_pos.xyz - p);
    n = select(to_eye, n / max(nl, 1e-12), nl > 1e-12);
    if (dot(n, to_eye) < 0.0) {
        n = -n;
    }
    // Almost edge-on surfaces would show strokes as slivers: turn them a little to the eye.
    n = normalize(n + to_eye * 0.25);

    // Stroke size in the world: a fixed share of the picture, in steps so it holds still.
    let per_px = length(world_at(px + vec2<f32>(1.0, 0.0), d) - p);
    let len = exp2(floor(log2(per_px * 62.0 * ps) + 0.5));
    let pitch = len * 0.3;
    // Snap to the world: the same spot gives the same stroke from any camera.
    let lattice = floor(p / pitch + layer * 0.5);
    let r = hash4(lattice + vec3<f32>(layer * 17.0));
    let knot = (lattice + 0.5 - layer * 0.5 + (r.xyz - 0.5) * 0.9) * pitch;
    let q = knot - n * dot(knot - p, n);

    var at = pixel_of(q);
    if (at.x < 0.0 || at.y < 0.0 || at.x >= su.size.x || at.y >= su.size.y || distance(world_at(at.xy, depth_at(at.xy)), q) > len * 0.5) {
        at = vec3<f32>(px, 1.0);
    }
    let level = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), n) + vec3<f32>(1e-3, 0.0, 1e-3));
    var dir = swirl(q / (len * 4.5), n) * 0.7 + level * 0.45 + (r.w - 0.5) * 0.35 * cross(n, level);
    dir = normalize(dir - n * dot(dir, n) + vec3<f32>(1e-5, 0.0, 0.0));
    let bend = cross(n, dir) * (r.x - 0.5) * 0.5;
    var rb: Ribbon;
    rb.p0 = q - dir * len * 0.5;
    rb.p1 = q + dir * len * 0.5;
    rb.t0 = (dir + bend) * len;
    rb.t1 = (dir - bend) * len;
    rb.n = n;
    rb.w = len * (0.27 + 0.1 * r.y);
    var o = lay(rb, vid, 0.0);
    o.pos = frame.view_proj * vec4<f32>(o.world, 1.0);
    let near = frame.view_proj * vec4<f32>(o.world + normalize(frame.eye_pos.xyz - o.world) * len * 0.35, 1.0);
    o.pos.z = near.z / max(near.w, 1e-5) * o.pos.w;
    o.color = mix_paint(scene_color(at.xy), r, 1.0);
    o.rnd = r.wzyx;
    return o;
}

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> Stroke {
    let count = su.grid.w;
    let r = hash4(vec3<f32>(f32(iid), 11.0, 5.0));
    // An even scatter over the whole sphere, in shuffled order so overlaps have no pattern.
    let k = (f32((iid * 7919u) % u32(count)) + 0.5) / count;
    let y = 1.0 - 2.0 * k;
    let a = f32((iid * 7919u) % u32(count)) * 2.3999632;
    let ring = sqrt(max(1.0 - y * y, 0.0));
    let dir = vec3<f32>(cos(a) * ring, y, sin(a) * ring);
    let reach = 1500.0;
    let mid = frame.eye_pos.xyz + dir * reach;
    let at = pixel_of(mid);
    if (at.z <= 0.0) {
        return hidden();
    }
    let px = clamp(at.xy, vec2<f32>(1.0), su.size.xy - vec2<f32>(2.0));
    if (distance(px, at.xy) > 160.0 * su.size.z) {
        return hidden();
    }
    let n = -dir;
    let east = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), n) + vec3<f32>(1e-4, 0.0, 0.0));
    var flow = swirl(dir * 3.1 + vec3<f32>(4.0), n) + swirl(dir * 7.0, n) * 0.25 + east * 0.4;
    flow = normalize(flow - n * dot(flow, n) + vec3<f32>(1e-5, 0.0, 0.0));
    let len = reach * (0.062 + 0.026 * r.w);
    let ahead = swirl((dir + flow * 0.05) * 3.1 + vec3<f32>(4.0), n) + east * 0.4;
    let on = normalize(ahead - n * dot(ahead, n) + vec3<f32>(1e-5, 0.0, 0.0));
    var rb: Ribbon;
    rb.p0 = mid - flow * len * 0.5;
    rb.p1 = mid + normalize(flow + on) * len * 0.5;
    rb.t0 = flow * len;
    rb.t1 = on * len;
    rb.n = n;
    rb.w = reach * (0.0175 + 0.006 * r.y);
    var o = lay(rb, vid, 0.0);
    o.pos = frame.view_proj * vec4<f32>(o.world, 1.0);
    o.pos.z = o.pos.w * 0.99992;
    o.color = mix_paint(scene_color(px), r, 1.35);
    o.rnd = r.wzyx;
    return o;
}

@fragment
fn fs_scene(in: Stroke) -> Painted {
    let mark = brush_mark(in, 1.6);
    if (mark.cover < 0.1) {
        discard;
    }
    let l = normalize(frame.sun_dir.xyz + vec3<f32>(0.0, 1e-4, 0.0));
    let v = normalize(frame.eye_pos.xyz - in.world);
    let flat_n = normalize(in.n);
    // The scene is already lit; only the ridges add light and shade of their own. Seen from
    // straight behind the light they would vanish, so the light is leaned to one side.
    let rake = normalize(l + cross(v, vec3<f32>(0.0, 1.0, 0.0)) * 0.6 + vec3<f32>(0.0, 0.5, 0.0));
    let relief = dot(mark.n, rake) - dot(flat_n, rake);
    let wet = pow(max(dot(mark.n, normalize(rake + v)), 0.0), 40.0) * 0.1;
    var o: Painted;
    let lum = dot(in.color, vec3<f32>(0.299, 0.587, 0.114));
    o.color = vec4<f32>(clamp(in.color * (1.0 + relief * 0.85) + wet * (lum + 0.05), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    o.cover = samples_of(mark.cover);
    return o;
}
