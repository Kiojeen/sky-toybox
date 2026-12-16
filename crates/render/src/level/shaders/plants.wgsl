// Grass blades and flowers, each an upright quad that faces the camera. The measures and the way
// blades catch light follow the game's GrassBladeNew.

struct PlantIn {
    @location(0) position: vec3f,
    @location(1) color: vec4f,  // square roots of the colour; w = rank, high ones go first
    @location(2) light0: vec4f,
    @location(3) light1: vec4f,
    @location(4) size: vec2f,   // x = length of a blade, or minus the width of a flower; y = growth
};

struct PlantOut {
    @builtin(position) clip: vec4f,
    @location(0) color: vec3f,
    @location(1) uv: vec2f,     // blade: y = 0 at the root, 1 at the tip. Flower: -1 to 1
    @location(2) @interpolate(flat) flower: u32,
};

const REACH: f32 = 64.0;

// The share of plants drawn at a distance. Matches `keep` in plants.rs.
fn keep(dist: f32) -> f32 {
    let t = clamp((dist - 12.0) / (REACH - 12.0), 0.0, 1.0);
    return (1.0 - t) * (1.0 - t);
}

// Gusts that cross the field, -1 to 1 on both axes.
fn gust(p: vec2f) -> vec2f {
    let t = frame.eye.w;
    let a = value_noise(vec3f(p * 0.35 + vec2f(t * 0.55, 0.0), t * 0.12));
    let b = value_noise(vec3f(p * 0.5 - vec2f(0.0, t * 0.45), 40.0 + t * 0.1));
    return vec2f(a, b) * 2.0 - vec2f(1.0);
}

@vertex
fn vs_main(v: PlantIn, @builtin(vertex_index) vertex: u32) -> PlantOut {
    var corners = array<vec2f, 6>(vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0), vec2f(0.0, 0.0), vec2f(1.0, 1.0), vec2f(0.0, 1.0));
    let uv = corners[vertex];
    var o: PlantOut;
    let to_eye = frame.eye.xyz - v.position;
    let dist = length(to_eye);
    let view = to_eye / max(dist, 1e-4);
    // A plant shrinks away over the last bit before its rank is dropped.
    let share = keep(dist);
    let shown = clamp((share - v.color.w) * 8.0, 0.0, 1.0) * v.size.y;
    let right = normalize(vec3f(view.z, 0.0, -view.x) + vec3f(1e-5, 0.0, 0.0));
    let up = cross(view, right);
    let wind = gust(v.position.xz);
    let to_sun = -frame.sun_dir.xyz;
    let light = decode_light0(v.light0, v.light1);
    let ambient = light.rgb + frame.point_light.rgb * light.w + flame_light(v.position, vec3f(0.0, 1.0, 0.0));
    let sun_vis = v.light1.y * v.light1.y;
    let albedo = v.color.rgb * v.color.rgb;
    // Fewer plants further out, so each one covers more.
    let wider = 1.0 + clamp((dist - 10.0) * 0.1, 0.0, 1.0);
    var world: vec3f;
    if v.size.x > 0.0 {
        let len = v.size.x;
        // Seen from above a blade leans up the screen, so that it never turns into a dot.
        let stem = vec3f(up.x * 0.25, up.y + 0.75, up.z * 0.25) * len;
        // Every blade leans its own way and bows with the gusts.
        let lean = vec2f(hash13(v.position * 37.0), hash13(v.position.zxy * 41.0)) * 1.8 - vec2f(0.9);
        let bow = (lean + wind * 1.1) * len;
        var tip = stem + vec3f(bow.x, 0.0, bow.y);
        tip *= min(1.0, len * 1.75 / max(length(tip), 1e-4));
        let blade = normalize(tip);
        let width = len * 0.1875 * wider * mix(1.0, 0.12, uv.y);
        world = v.position + (tip * uv.y + right * ((uv.x - 0.5) * width)) * shown;
        let along = dot(view, blade);
        let edge = pow(1.0 - abs(along), 4.0);
        let h = normalize(view + to_sun * 1.025);
        let glint = mix(0.01, 1.0, pow(clamp(1.0 - dot(view, h), 0.0, 1.0), 5.0));
        let through = frame.sun_color.rgb * 18.0 * glint * glint * pow(clamp(1.0 - along, 0.0, 1.0), 8.0);
        let lit = frame.sun_color.rgb * sun_vis * (vec3f(max(dot(blade, to_sun), 0.0)) + through) + ambient * (1.0 + 3.0 * edge);
        // Tips are half as bright again, before squaring.
        o.color = albedo * lit * mix(0.9, 2.25, uv.y);
        o.uv = uv;
        o.flower = 0u;
    } else {
        let width = -v.size.x * mix(1.0, wider, 0.2);
        let q = uv * 2.0 - vec2f(1.0);
        let sway = vec3f(wind.x, 0.0, wind.y) * 0.02;
        // Lies between facing up and facing the camera.
        let face = normalize(view + vec3f(0.0, 0.8, 0.0));
        let side = normalize(cross(face, vec3f(0.0, 1.0, 0.0)) + right * 0.001);
        let ahead = cross(side, face);
        world = v.position + sway + vec3f(0.0, width * 0.15, 0.0) + (side * q.x + ahead * q.y) * (width * 0.5 * shown);
        let lit = frame.sun_color.rgb * sun_vis * (0.35 + 0.65 * max(to_sun.y, 0.0)) + ambient;
        // Brighter on the side of the sky, as the tips of the blades are.
        o.color = albedo * lit * mix(1.15, 2.0, uv.y);
        let turn = hash13(v.position * 53.0) * 6.2832;
        o.uv = vec2f(q.x * cos(turn) - q.y * sin(turn), q.x * sin(turn) + q.y * cos(turn));
        o.flower = 1u;
    }
    o.clip = frame.view_proj * vec4f(world, 1.0);
    return o;
}

@fragment
fn fs_main(i: PlantOut) -> @location(0) vec4f {
    if i.flower == 0u {
        return vec4f(i.color, 1.0);
    }
    // Five round petals about a small dark middle.
    let r = length(i.uv);
    let petal = abs(cos(atan2(i.uv.y, i.uv.x) * 2.5));
    if r > 0.62 + 0.38 * sqrt(petal) {
        discard;
    }
    let fold = mix(0.72, 1.0, smoothstep(0.0, 0.5, petal + (0.45 - r)));
    let middle = mix(0.5, 1.0, smoothstep(0.16, 0.3, r));
    return vec4f(i.color * fold * middle, 1.0);
}
