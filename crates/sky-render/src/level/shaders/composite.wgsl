// Writes a finished level frame into a host app's targets: the tonemapped
// colour as is, and the level's depth re-expressed in the host's projection
// and units (see `host_depth` / `view_distance` in host.rs).

struct Params {
    level: vec4f, // level projection [m22, m32, m23, m33]
    host: vec4f,  // host projection [m22, m32, m23, m33]
    scale: vec4f, // x = host units per level unit, y = transparent sky, z = deepest surface depth, w = encoded output
    shift: vec4f, // xy = pixels the depth buffer is shifted by (anti-aliasing jitter)
};

@group(0) @binding(0) var color_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var<uniform> params: Params;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - vec2f(1.0), 0.0, 1.0);
}

fn depth_at(p: vec2i) -> f32 {
    return textureLoad(depth_tex, clamp(p, vec2i(0), vec2i(textureDimensions(depth_tex)) - 1), 0);
}

// The slope between two one-sided differences: the smaller, so an edge is not smeared.
fn slope(back: f32, ahead: f32) -> f32 {
    return select(ahead, back, abs(back) < abs(ahead));
}

// The depth the pixel would have without the jitter. A plane's depth value is linear across the
// screen, so following the slope of the surface is exact on flat ground.
fn steady_depth(p: vec2i) -> f32 {
    let d = depth_at(p);
    if d <= 0.0 || all(params.shift.xy == vec2f(0.0)) {
        return d;
    }
    let dx = slope(d - depth_at(p - vec2i(1, 0)), depth_at(p + vec2i(1, 0)) - d);
    let dy = slope(d - depth_at(p - vec2i(0, 1)), depth_at(p + vec2i(0, 1)) - d);
    return clamp(d + dx * params.shift.x + dy * params.shift.y, d * 0.5, d * 2.0);
}

struct Out {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(@builtin(position) pos: vec4f) -> Out {
    let px = vec2i(pos.xy);
    var o: Out;
    var rgb = textureLoad(color_tex, px, 0).rgb;
    if params.scale.w > 0.5 {
        // The host stores what it is given and shows it as is: hand it the encoded value.
        rgb = select(1.055 * pow(rgb, vec3f(1.0 / 2.4)) - 0.055, rgb * 12.92, rgb <= vec3f(0.0031308));
    }
    o.color = vec4f(rgb, 1.0);
    let d = steady_depth(px);
    let l = params.level;
    let h = params.host;
    var depth: f32;
    // View-space z of the level surface (negative in front of the eye).
    let den = d * l.z - l.x;
    var z = 1.0;
    if abs(den) > 1e-20 {
        z = (l.y - d * l.w) / den;
    }
    if z < 0.0 {
        let zh = z * params.scale.x;
        depth = min((h.x * zh + h.y) / (h.z * zh + h.w), params.scale.z);
    } else if abs(h.z) > 1e-12 {
        // Nothing drawn (sky): the host projection's far limit.
        depth = h.x / h.z;
    } else {
        depth = 1.0;
    }
    if z >= 0.0 && params.scale.y > 0.5 {
        o.color = vec4f(0.0);
    }
    o.depth = clamp(depth, 0.0, 1.0);
    return o;
}
