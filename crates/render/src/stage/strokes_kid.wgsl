struct MaterialUniforms {
    model: mat4x4<f32>,
    tint_color: vec4<f32>,
    primary_dye: vec4<f32>,
    secondary_dye: vec4<f32>,
    flags: vec4<f32>,
    clip_origin_a: vec4<f32>,
    clip_normal_a: vec4<f32>,
    clip_origin_b: vec4<f32>,
    clip_normal_b: vec4<f32>,
    clip_origin_c: vec4<f32>,
    clip_normal_c: vec4<f32>,
    clip_params: vec4<f32>,
    fx_params: vec4<f32>,
};
@group(1) @binding(0) var<uniform> mat: MaterialUniforms;
@group(1) @binding(1) var tex_diffuse: texture_2d<f32>;
@group(1) @binding(2) var tex_attrib: texture_2d<f32>;
@group(1) @binding(3) var tex_mask: texture_2d<f32>;
@group(1) @binding(4) var tex_sampler: sampler;

struct KidStroke {
    @location(0) a: vec4<f32>,  // start, width
    @location(1) b: vec4<f32>,  // start tangent, random
    @location(2) c: vec4<f32>,  // end, flags: 1 = keep clear of glowing detail, 2 = lined, 4 = only on patterns
    @location(3) d: vec4<f32>,  // end tangent, ambient occlusion
    @location(4) n: vec4<f32>,  // normal, pull toward the eye
    @location(5) uv: vec4<f32>, // uv0, uv1
    @location(6) uv2: vec4<f32>, // uv2 at the start, at the end
    @location(7) uv_end: vec4<f32>, // uv0, uv1 at the end
    @location(8) uv_side: vec4<f32>, // uv0, uv1 a little to one side
};

/// The part's own colour (texture, tint and dyes) and opacity.
fn part_color(uv: vec4<f32>) -> vec4<f32> {
    let uv0 = uv.xy + vec2<f32>(0.0, frame.style_params.y * mat.fx_params.w);
    let diff = textureSampleLevel(tex_diffuse, tex_sampler, uv0, 0.0);
    var base = diff.rgb * mat.tint_color.rgb;
    if (mat.flags.x > 1.5) {
        // A placeable prop's second texture, as in avatar.wgsl.
        base *= textureSampleLevel(tex_mask, tex_sampler, uv.zw, 0.0).rgb;
        if (mat.flags.x > 2.5) {
            let lift = 4.0 / (1.0 + 3.0 * dot(base, vec3<f32>(0.2126, 0.7152, 0.0722)));
            base = min(base * lift, vec3<f32>(1.0));
        }
    } else if (mat.flags.x > 0.5) {
        let m = textureSampleLevel(tex_mask, tex_sampler, uv.zw, 0.0);
        base = mix(base, mat.primary_dye.rgb, clamp(m.r * mat.primary_dye.w, 0.0, 1.0));
        base = mix(base, mat.secondary_dye.rgb, clamp(m.g * mat.secondary_dye.w, 0.0, 1.0));
    }
    return vec4<f32>(base, diff.a);
}

/// How far apart two colours look, 0..1.
fn apart(a: vec3<f32>, b: vec3<f32>) -> f32 {
    let d = abs(pow(max(a, vec3<f32>(0.0)), vec3<f32>(0.45)) - pow(max(b, vec3<f32>(0.0)), vec3<f32>(0.45)));
    return max(d.r, max(d.g, d.b));
}

fn glow_at(uv: vec2<f32>) -> f32 {
    return pow(textureSampleLevel(tex_attrib, tex_sampler, uv, 0.0).b, 1.25) * mat.flags.w;
}

/// Hair under a hat is cut away where the hat's clip planes say (as in avatar.wgsl).
fn clipped(wp: vec3<f32>) -> bool {
    if (mat.clip_params.z < 0.5) {
        return false;
    }
    var o = array<vec4<f32>, 3>(mat.clip_origin_a, mat.clip_origin_b, mat.clip_origin_c);
    var n = array<vec4<f32>, 3>(mat.clip_normal_a, mat.clip_normal_b, mat.clip_normal_c);
    for (var i = 0; i < 3; i++) {
        let d = wp - o[i].xyz;
        let away = cross(d, n[i].xyz);
        if (dot(abs(n[i].xyz), vec3<f32>(1.0)) > 1e-4 && dot(n[i].xyz, d) <= 0.0 && dot(away, away) <= o[i].w) {
            return true;
        }
    }
    return false;
}

@vertex
fn vs_kid(@builtin(vertex_index) vid: u32, s: KidStroke) -> Stroke {
    let flags = u32(s.c.w + 0.5);
    let m3 = mat3x3<f32>(mat.model[0].xyz, mat.model[1].xyz, mat.model[2].xyz);
    let begin = (mat.model * vec4<f32>(s.a.xyz, 1.0)).xyz;
    let to = (mat.model * vec4<f32>(s.c.xyz, 1.0)).xyz;
    let to_eye = frame.eye_pos.xyz - (begin + to) * 0.5;
    var r: Ribbon;
    r.n = normalize(m3 * s.n.xyz + vec3<f32>(0.0, 1e-6, 0.0));
    // Capes and hair are single sheets: paint the side that is seen.
    if (dot(r.n, to_eye) < 0.0) {
        if ((flags & 2u) == 2u) {
            return hidden();
        }
        r.n = -r.n;
    }
    let here = part_color(s.uv);
    if (mat.tint_color.a > 0.5 && here.a < 0.42) {
        return hidden();
    }
    // Patterns and edges get smaller strokes, laid last, the way a painter adds them.
    let change = apart(part_color(s.uv_end).rgb, here.rgb);
    let detail = smoothstep(0.08, 0.2, max(apart(part_color(s.uv_side).rgb, here.rgb), change));
    if ((flags & 4u) == 4u && detail < 0.5) {
        return hidden();
    }
    var base = here.rgb;
    if (mat.flags.y > 0.5) {
        let glow = glow_at(s.uv2.xy);
        // Lit eyes and trim stay as they are drawn, or the face would be painted over.
        if ((flags & 1u) == 1u
            && max(glow, max(glow_at(mix(s.uv2.xy, s.uv2.zw, 0.5)), glow_at(s.uv2.zw))) > 0.12) {
            return hidden();
        }
        base *= 1.0 + min(glow, 2.0);
    }
    // Markings on a face are too small to repaint: leave them clear, the coat underneath has them.
    if ((flags & 1u) == 1u && change > 0.3) {
        return hidden();
    }
    // A stroke stops short where the colour under it changes, so patterns keep their edges.
    let reach = (1.0 - 0.6 * smoothstep(0.12, 0.3, change)) * mix(1.0, 0.7, detail);

    r.p0 = begin;
    r.p1 = mix(begin, to, reach);
    r.t0 = m3 * s.b.xyz * reach;
    r.t1 = m3 * s.d.xyz * reach;
    let scale = length(mat.model[1].xyz);
    r.w = s.a.w * scale * mix(0.7, 1.0, reach);
    if (clipped((r.p0 + r.p1) * 0.5)) {
        return hidden();
    }
    let rnd = hash4(vec3<f32>(s.b.w * 971.0, s.b.w * 313.0 + 7.0, 3.0));
    var o = lay(r, vid, r.w * (0.06 + 0.1 * rnd.w));
    var on_top = detail * s.a.w * scale * 0.3;
    if ((flags & 4u) == 4u) {
        on_top = s.a.w * scale * 0.8;
    }
    // Ease each stroke toward the eye so curved surfaces do not swallow its flat middle.
    let d = length(to_eye);
    let pull = min(r.w * (0.14 + 0.1 * rnd.w) + on_top + s.n.w, d * 0.5);
    let near = frame.view_proj * vec4<f32>(o.world + normalize(frame.eye_pos.xyz - o.world) * pull, 1.0);
    o.pos = frame.view_proj * vec4<f32>(o.world, 1.0);
    o.pos.z = near.z / max(near.w, 1e-5) * o.pos.w;
    o.color = mix_paint(base, rnd, 1.0) * mix(0.7, 1.0, clamp(s.d.w, 0.0, 1.0));
    o.rnd = rnd.wzyx;
    return o;
}

@fragment
fn fs_kid(in: Stroke) -> Painted {
    let mark = brush_mark(in, 1.5);
    if (mark.cover < 0.1) {
        discard;
    }
    let n = mark.n;
    let l = normalize(frame.sun_dir.xyz);
    let v = normalize(frame.eye_pos.xyz - in.world);
    let sun = frame.sun_color.rgb;
    // The season's own light: a wide wrap, a soft sky fill and a wet highlight on the ridges.
    let wrap = max((dot(n, l) + 0.6) * 0.625, 0.0);
    let facing = clamp(dot(normalize(in.n), v), 0.0, 1.0);
    let sky = mix(frame.ground_color.rgb, frame.sky_top.rgb, n.y * 0.5 + 0.5) + vec3<f32>(0.4 * facing);
    let h = max(dot(n, normalize(l + v)), 0.0);
    // Wet paint: a broad sheen so ridges read even in the darkest colours, and a tight glint.
    let wet = (pow(h, 7.0) * 0.05 + pow(h, 42.0) * 0.22) * (0.25 + 0.75 * wrap);
    let sheen = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 2.0) * 0.12;
    let edge = 1.0 - facing;
    let rim = max(dot(n, normalize(frame.rim_dir.xyz + vec3<f32>(0.0, 1e-4, 0.0))), 0.0) * edge * edge;
    var lit = in.color * (sun * wrap * 1.15 + sky * 0.75) + sun * wet + frame.sky_horizon.rgb * sheen
        + frame.rim_color.rgb * rim * (in.color + 0.15) * 0.8;
    if (frame.point_light_color.w > 0.001) {
        let to = frame.point_light_pos.xyz - in.world;
        let d = length(to);
        let fall = clamp(1.0 - d / max(frame.point_light_pos.w, 1.0), 0.0, 1.0);
        lit += in.color * frame.point_light_color.rgb * frame.point_light_color.w * fall * fall
            * clamp(dot(n, to / max(d, 1e-3)) * 0.75 + 0.25, 0.0, 1.0);
    }
    lit *= frame.sun_color.w;
    let mapped = lit / (lit + vec3<f32>(0.68));
    var o: Painted;
    o.color = vec4<f32>(clamp(mix(lit, mapped * 1.42, 0.42), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    o.cover = samples_of(mark.cover);
    return o;
}
