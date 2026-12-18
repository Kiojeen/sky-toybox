struct FrameUniforms {
    view_proj: mat4x4<f32>,
    eye_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,         // rgb = key light (linear), w = exposure
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    ground_color: vec4<f32>,      // w = fill gain
    style_params: vec4<f32>,      // x = render style id, y = time_sec, z = fog_start, w = fog_end
    point_light_pos: vec4<f32>,   // xyz = world pos, w = radius
    point_light_color: vec4<f32>, // rgb = linear color, w = intensity
    rim_dir: vec4<f32>,           // xyz = toward the rim (back) light, w = pixel scale (render height / 1000)
    rim_color: vec4<f32>,         // rgb = rim light (linear, strength folded in), w = background mode
    bg_top: vec4<f32>,            // rgb = backdrop top / solid colour (display values), w = 1 while capturing
    bg_bottom: vec4<f32>,         // rgb = backdrop bottom colour
};

struct MaterialUniforms {
    model: mat4x4<f32>,
    tint_color: vec4<f32>,    // rgb=tint, a=alpha_mode (0=Opaque, 1=AlphaTest, 2=Blended)
    primary_dye: vec4<f32>,   // rgb + apply (w)
    secondary_dye: vec4<f32>, // rgb + apply (w)
    flags: vec4<f32>,         // x=has_mask, y=has_attrib (map: lift of the second colour), z=kind (0=avatar, 1=pedestal, 2=map), w=glow
    clip_origin_a: vec4<f32>, // xyz=world origin, w=radiusSq
    clip_normal_a: vec4<f32>, // xyz=world normal
    clip_origin_b: vec4<f32>, // xyz=world origin, w=radiusSq
    clip_normal_b: vec4<f32>, // xyz=world normal
    clip_origin_c: vec4<f32>, // xyz=world origin, w=radiusSq
    clip_normal_c: vec4<f32>, // xyz=world normal
    clip_params: vec4<f32>,   // x=invFalloff, y=aoFactor, z=clip_enabled, w=unused
    fx_params: vec4<f32>,     // x=glitter_intensity, y=glitter_scale, z=glitter_size, w=scroll_speed
};

@group(0) @binding(0)
var<uniform> studio: FrameUniforms;

@group(1) @binding(0)
var<uniform> mat: MaterialUniforms;
@group(1) @binding(1)
var tex_diffuse: texture_2d<f32>;
@group(1) @binding(2)
var tex_attrib: texture_2d<f32>;
@group(1) @binding(3)
var tex_mask: texture_2d<f32>;
@group(1) @binding(4)
var tex_sampler: sampler;

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv0: vec2<f32>,
    @location(3) uv1: vec2<f32>,
    @location(4) uv2: vec2<f32>,
    @location(5) ao: f32,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_norm: vec3<f32>,
    @location(2) uv0: vec2<f32>,
    @location(3) uv1: vec2<f32>,
    @location(4) uv2: vec2<f32>,
    @location(5) ao: f32,
    @location(6) clip_vals: vec3<f32>,
    @location(7) clip_dist_sq: vec3<f32>,
};

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    let wp = mat.model * vec4<f32>(in.pos, 1.0);
    out.clip_pos = studio.view_proj * wp;
    out.world_pos = wp.xyz;
    let wn = (mat.model * vec4<f32>(in.normal, 0.0)).xyz;
    let nlen = length(wn);
    out.world_norm = select(vec3<f32>(0.0, 1.0, 0.0), wn / nlen, nlen > 1e-5);
    out.uv0 = in.uv0;
    out.uv1 = in.uv1;
    out.uv2 = in.uv2;
    out.ao = in.ao;
    if (mat.clip_params.z > 0.5) {
        let da = wp.xyz - mat.clip_origin_a.xyz;
        let db = wp.xyz - mat.clip_origin_b.xyz;
        let dc = wp.xyz - mat.clip_origin_c.xyz;
        let na = mat.clip_normal_a.xyz;
        let nb = mat.clip_normal_b.xyz;
        let nc = mat.clip_normal_c.xyz;
        out.clip_vals = vec3<f32>(dot(na, da), dot(nb, db), dot(nc, dc));
        let ca = cross(da, na);
        let cb = cross(db, nb);
        let cc = cross(dc, nc);
        out.clip_dist_sq = vec3<f32>(dot(ca, ca), dot(cb, cb), dot(cc, cc));
    } else {
        out.clip_vals = vec3<f32>(0.0);
        out.clip_dist_sq = vec3<f32>(0.0);
    }
    return out;
}

@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let kind = mat.flags.z;
    var lights = Lights(studio.sun_color.rgb, studio.sky_top.rgb, studio.sky_horizon.rgb, studio.ground_color.rgb);
    if (in_level()) {
        lights = level_lights();
    }
    let key = lights.key;
    let turn = max(fwidth(dot(normalize(in.world_norm), normalize(studio.eye_pos.xyz - in.world_pos))), 1e-4);
    let spin_x = dpdx(in.world_norm);
    let spin_y = dpdy(in.world_norm);
    if (kind > 0.5 && kind < 1.5) {
        // Soft studio pedestal disc with radial contact shadow under Sky Kid
        // Measured from the stand, which moves and grows with the group on it.
        let r = length(in.world_pos.xz - mat.model[3].xz) / max(length(mat.model[0].xyz), 1e-3);
        let disc = smoothstep(7.2, 6.7, r);
        let shadow = exp(-r * r * 0.24) * 0.45;
        let base_col = mix(lights.ground, lights.horizon * 0.65, 0.25);
        var col = base_col * (1.0 - shadow);
        let ped_style = i32(studio.style_params.x + 0.5);
        if (ped_style == 13 || ped_style == 15 || ped_style == 20) {
            col = vec3<f32>(dot(col, vec3<f32>(0.299, 0.587, 0.114)));
        }
        return vec4<f32>(col * studio.sun_color.w, disc * 0.82);
    }

    var clip_ao_mult = 1.0;
    if (kind < 0.5 && mat.clip_params.z > 0.5) {
        let radii_sq = vec3<f32>(mat.clip_origin_a.w, mat.clip_origin_b.w, mat.clip_origin_c.w);
        let has_plane = vec3<f32>(
            step(1e-4, dot(abs(mat.clip_normal_a.xyz), vec3<f32>(1.0))),
            step(1e-4, dot(abs(mat.clip_normal_b.xyz), vec3<f32>(1.0))),
            step(1e-4, dot(abs(mat.clip_normal_c.xyz), vec3<f32>(1.0))),
        );
        let in_plane = step(vec3<f32>(0.0), -in.clip_vals);
        let in_rad = step(in.clip_dist_sq, radii_sq);
        if (any((in_plane * in_rad * has_plane) > vec3<f32>(0.0))) {
            discard;
        }
        let inv_falloff = mat.clip_params.x;
        let has_falloff = step(1e-4, inv_falloff);
        let plane_fade = clamp(in.clip_vals * inv_falloff, vec3<f32>(0.0), vec3<f32>(1.0));
        let rad_fade = vec3<f32>(1.0) - clamp((in.clip_dist_sq - radii_sq) * inv_falloff, vec3<f32>(0.0), vec3<f32>(1.0));
        var clip_w = mix(vec3<f32>(1.0), plane_fade, rad_fade);
        clip_w = mix(vec3<f32>(1.0), clip_w, has_plane * has_falloff);
        let clip_scalar = clip_w.x * clip_w.y * clip_w.z;
        clip_ao_mult = mix(clamp(mat.clip_params.y, 0.05, 1.0), 1.0, clip_scalar);
    }

    let uv_scroll = vec2<f32>(0.0, studio.style_params.y * mat.fx_params.w);
    let diff_sample = textureSample(tex_diffuse, tex_sampler, in.uv0 + uv_scroll);
    let alpha_mode = mat.tint_color.a;
    if (alpha_mode > 0.5 && alpha_mode < 1.5 && diff_sample.a < 0.42) {
        discard;
    } else if (alpha_mode > 1.5 && alpha_mode < 2.5 && (diff_sample.a >= 0.88 || diff_sample.a < 0.01)) {
        discard;
    } else if (alpha_mode > 2.5 && alpha_mode < 3.5 && diff_sample.a < 0.88) {
        discard;
    } else if (alpha_mode > 3.5 && diff_sample.a < 0.02) {
        discard;
    }

    var base_rgb = diff_sample.rgb * mat.tint_color.rgb;
    if (mat.flags.y > 0.5 && kind > 1.5) {
        // Scenery that has its colours in a second texture.
        base_rgb *= textureSample(tex_attrib, tex_sampler, in.uv2).rgb;
        // Lifts what is dark by up to that factor and leaves white white.
        let lift = mat.flags.y / (1.0 + (mat.flags.y - 1.0) * dot(base_rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
        base_rgb = min(base_rgb * lift, vec3<f32>(1.0));
    }
    if (mat.flags.x > 1.5 && kind < 0.5) {
        // A placeable prop: its second texture colours the first, read at the mesh's fourth UV
        // set (which rides in the second). Stone and wood under it come out dark, so lift them.
        base_rgb *= textureSample(tex_mask, tex_sampler, in.uv1).rgb;
        if (mat.flags.x > 2.5) {
            let lift = 4.0 / (1.0 + 3.0 * dot(base_rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
            base_rgb = min(base_rgb * lift, vec3<f32>(1.0));
        }
    } else if (mat.flags.x > 0.5 && kind < 0.5) {
        let mask_sample = textureSample(tex_mask, tex_sampler, in.uv1);
        base_rgb = mix(base_rgb, mat.primary_dye.rgb, clamp(mask_sample.r * mat.primary_dye.w, 0.0, 1.0));
        base_rgb = mix(base_rgb, mat.secondary_dye.rgb, clamp(mask_sample.g * mat.secondary_dye.w, 0.0, 1.0));
    }

    var roughness = 0.72;
    var metallic = 0.02;
    var emissive = 0.0;
    if (mat.flags.y > 0.5 && kind < 0.5) {
        // Sky Attrib textures encode: R = roughness, G = metallic, B = emission mask
        let attr = textureSample(tex_attrib, tex_sampler, in.uv2);
        roughness = clamp(attr.r, 0.08, 0.96);
        metallic = clamp(attr.g, 0.0, 0.88);
        // Avatar.frag: emission = attrib.b * u_emissionScale, added as lit * emission * albedo.
        emissive = pow(attr.b, 1.25) * mat.flags.w;
    }

    let n_len = length(in.world_norm);
    var n = select(vec3<f32>(0.0, 1.0, 0.0), in.world_norm / max(n_len, 1e-5), n_len > 1e-5);
    if (!front_facing) {
        n = -n;
    }
    let view_vec = studio.eye_pos.xyz - in.world_pos;
    let dist = length(view_vec);
    let v = view_vec / max(dist, 0.001);
    let l = normalize(studio.sun_dir.xyz);
    let h = normalize(l + v);

    let ndotl_raw = dot(n, l);
    let ndotv = clamp(dot(n, v), 0.0, 1.0);
    let ndoth = max(dot(n, h), 0.0);
    let hemi = n.y * 0.5 + 0.5;
    let cam_fill = ndotv * 0.16;
    let ao_factor = mix(0.68, 1.0, clamp(in.ao, 0.0, 1.0)) * clip_ao_mult;
    let style = i32(studio.style_params.x + 0.5);
    let is_avatar = kind < 0.5;

    // Clay Sculpt replaces every material with one matte sculpting clay.
    if (style == 6 && is_avatar) {
        base_rgb = vec3<f32>(0.70, 0.62, 0.56);
        metallic = 0.0;
        roughness = 0.62;
        emissive = 0.0;
    }

    var lit = vec3<f32>(0.0);
    let ambient_base = mix(lights.ground, lights.top, hemi) * 0.85 + vec3<f32>(cam_fill);
    let luma_base = dot(base_rgb, vec3<f32>(0.299, 0.587, 0.114));
    let lum_w = vec3<f32>(0.299, 0.587, 0.114);

    // Rim (back) light: catches the edges that turn toward the light behind the kid.
    let rim_l = max(dot(n, normalize(studio.rim_dir.xyz + vec3<f32>(0.0, 1e-4, 0.0))), 0.0);
    let edge = 1.0 - ndotv;
    let rim_soft = rim_l * pow(edge, 1.6);
    let rim_col = studio.rim_color.rgb;
    let rim_on = step(1e-4, dot(rim_col, vec3<f32>(1.0)));
    let rim_lum = dot(rim_col, lum_w);

    // The game's own shading, the base of several styles.
    let wrap_diff = clamp((ndotl_raw + 0.48) / 1.48, 0.0, 1.0);
    let spec_pow = mix(84.0, 10.0, roughness);
    let spec = pow(ndoth, spec_pow) * mix(0.14, 0.58, metallic);
    let fresnel = pow(edge, 3.2);
    let sky_lit = (base_rgb * (ambient_base * 0.64 + key * wrap_diff * 0.92)
        + mix(vec3<f32>(1.0), base_rgb, metallic) * spec * key
        + fresnel * lights.horizon * 0.30) * ao_factor + base_rgb * emissive
        + rim_col * rim_soft * mix(vec3<f32>(0.4), base_rgb + vec3<f32>(0.3), 0.5) * 1.2;

    if (style == 1) {
        // Cel / Toon: a crisp three-tone ramp and a bright rim band.
        let s1 = smoothstep(-0.12, -0.04, ndotl_raw);
        let s2 = smoothstep(0.32, 0.40, ndotl_raw);
        let toon = mix(0.42, mix(0.78, 1.1, s2), s1);
        let band = smoothstep(0.30, 0.36, rim_l * edge) * rim_on;
        let fill = ambient_base * 0.45;
        lit = (base_rgb * (fill + key * toon * 0.85)) * mix(0.85, 1.0, ao_factor)
            + rim_col * band * 0.8 + vec3<f32>(smoothstep(0.62, 0.7, edge) * 0.10 * s1) + base_rgb * emissive;
    } else if (style == 2) {
        // Soft Pastel: lifted shadows, a dreamy sky wrap and a soft sheen.
        let wrap = clamp((ndotl_raw + 0.65) / 1.65, 0.0, 1.0);
        let fill = mix(lights.horizon, lights.top, hemi) * 0.7 + vec3<f32>(0.12, 0.1, 0.14);
        let pastel_base = mix(base_rgb, vec3<f32>(0.96, 0.9, 0.95), 0.3);
        lit = (pastel_base * (fill + key * wrap * 0.62)
            + pow(edge, 2.5) * vec3<f32>(1.0, 0.9, 0.96) * 0.3) * mix(0.8, 1.0, ao_factor)
            + rim_col * rim_soft * 0.5 + pastel_base * emissive;
    } else if (style == 3) {
        // Studio PBR: hard key, deep fill falloff, a tight specular and a strong cool rim.
        let diff = max(ndotl_raw, 0.0);
        let wrap = clamp((ndotl_raw + 0.15) / 1.15, 0.0, 1.0);
        let spec_p = pow(ndoth, mix(128.0, 12.0, roughness)) * mix(0.3, 0.95, metallic);
        let amb_l = dot(ambient_base, lum_w);
        let amb = mix(ambient_base, vec3<f32>(amb_l), 0.8) * 0.36;
        let key_lit = base_rgb * (amb + key * mix(wrap, diff, 0.6) * 1.2);
        let spec_col = mix(vec3<f32>(1.0), base_rgb, metallic) * spec_p * key;
        lit = (key_lit + spec_col) * ao_factor
            + (rim_col + vec3<f32>(0.25, 0.3, 0.38)) * rim_l * pow(edge, 2.2) * 1.4 + base_rgb * emissive;
    } else if (style == 4) {
        // Golden Rim: a low sun behind the kid; a hot golden rim and deep warm-violet shadows.
        let wrap = clamp((ndotl_raw + 0.25) / 1.25, 0.0, 1.0);
        let back = clamp(-ndotl_raw + 0.4, 0.0, 1.0);
        let gold = vec3<f32>(1.5, 0.82, 0.32);
        let rim = gold * (pow(edge, 2.0) * (0.5 + 0.7 * back) + smoothstep(0.45, 0.75, rim_l * edge) * 0.8);
        let shade = mix(vec3<f32>(0.22, 0.14, 0.24), vec3<f32>(1.1, 0.86, 0.62), wrap);
        lit = (base_rgb * (ambient_base * 0.25 + shade * 0.95) + rim) * ao_factor + base_rgb * emissive;
    } else if (style == 5) {
        // Spirit Glow: a luminous azure-and-gold spirit, brightest at the silhouette.
        let core = vec3<f32>(0.32, 0.66, 1.0);
        let gold = vec3<f32>(1.0, 0.84, 0.48);
        let tint_sp = mix(core, gold, smoothstep(0.45, 0.85, luma_base));
        let wrap = clamp((ndotl_raw + 0.5) / 1.5, 0.0, 1.0);
        let body = mix(base_rgb, tint_sp, select(0.25, 0.72, is_avatar));
        lit = body * (0.45 + 0.55 * wrap) * select(mix(ambient_base, vec3<f32>(0.6, 0.7, 1.0), 0.6), vec3<f32>(1.0), is_avatar)
            + core * pow(edge, 1.8) * select(0.3, 1.3, is_avatar) + body * emissive;
    } else if (style == 6) {
        // Clay Sculpt: matte wrap light, soft sheen, ambient occlusion pushed so folds read.
        let wrap = clamp((ndotl_raw + 0.4) / 1.4, 0.0, 1.0);
        let amb_l = dot(ambient_base, lum_w);
        let amb = mix(ambient_base, vec3<f32>(amb_l), 0.7);
        let sheen = pow(edge, 3.0) * 0.12 + pow(ndoth, 24.0) * 0.08;
        let cavity = mix(0.45, 1.0, clamp(in.ao, 0.0, 1.0)) * clip_ao_mult;
        lit = (base_rgb * (amb * 0.7 + key * wrap * 0.95) + vec3<f32>(sheen)) * cavity
            + rim_col * rim_soft * 0.8;
    } else if (style == 7) {
        // Fortnite Hero: saturated three-band cel, cool indigo shadows, a thick bright rim.
        let sat_rgb = clamp(mix(vec3<f32>(luma_base), base_rgb, 1.35), vec3<f32>(0.0), vec3<f32>(1.3));
        let b1 = smoothstep(-0.06, 0.0, ndotl_raw);
        let b2 = smoothstep(0.45, 0.51, ndotl_raw);
        let tone = mix(0.5, mix(0.88, 1.12, b2), b1);
        let cool_shadow = vec3<f32>(0.52, 0.56, 0.95);
        let warm_key = mix(vec3<f32>(1.08, 1.0, 0.9), key, 0.5);
        let light = mix(cool_shadow * 0.85, warm_key, b1) * tone;
        let hi = smoothstep(0.7, 0.75, pow(ndoth, mix(70.0, 16.0, roughness))) * b1 * 0.35;
        let rim_band = smoothstep(0.5, 0.56, edge) * (0.55 + 0.45 * rim_on);
        let rim_tint = mix(vec3<f32>(0.6, 0.92, 1.25), rim_col + vec3<f32>(0.3), 0.35 * rim_on);
        lit = (sat_rgb * (light + ambient_base * 0.12) + vec3<f32>(hi)) * mix(0.8, 1.0, ao_factor)
            + rim_tint * rim_band * 0.55 + sat_rgb * emissive;
    } else if (style == 8) {
        // Arcane Painterly: sculpted paint planes, warm light against teal-violet shadow.
        let stroke_a = sin(in.world_pos.y * 19.0 + in.uv0.x * 24.0 + in.world_pos.x * 7.0);
        let stroke_b = cos(in.world_pos.x * 23.0 - in.uv0.y * 21.0 + in.world_pos.z * 11.0);
        let brush = (stroke_a * 0.6 + stroke_b * 0.4) * 0.07;
        let nd_paint = ndotl_raw + brush;
        let p1 = smoothstep(-0.2, -0.02, nd_paint);
        let p2 = smoothstep(0.2, 0.38, nd_paint);
        let p3 = smoothstep(0.6, 0.76, nd_paint);
        let plane = mix(0.24, mix(0.56, mix(0.9, 1.12, p3), p2), p1);
        let shadow_tint = vec3<f32>(0.16, 0.26, 0.34);
        let light_tint = mix(vec3<f32>(1.12, 0.92, 0.74), key, 0.4);
        let paint_lit = mix(shadow_tint, light_tint, plane);
        let painted_spec = smoothstep(0.68, 0.82, pow(ndoth, 20.0) + brush * 1.2) * mix(0.14, 0.6, metallic);
        let edge_rim = smoothstep(0.62, 0.8, edge) * vec3<f32>(0.95, 0.5, 0.36) * 0.45 * (0.4 + 0.6 * rim_on);
        let vivid = clamp(mix(vec3<f32>(luma_base), base_rgb, 1.15), vec3<f32>(0.0), vec3<f32>(1.2));
        lit = (vivid * paint_lit + painted_spec * light_tint + edge_rim) * mix(0.55, 1.0, ao_factor)
            + vivid * emissive;
    } else if (style == 9) {
        // Spider-Verse Ink: punchy comic bands with magenta-violet shadows and a cyan rim kick
        // (the post pass adds the dots, misprint and ink).
        let sat_rgb = clamp(mix(vec3<f32>(luma_base), base_rgb, 1.4), vec3<f32>(0.0), vec3<f32>(1.3));
        let band1 = smoothstep(-0.05, 0.03, ndotl_raw);
        let band2 = smoothstep(0.42, 0.5, ndotl_raw);
        let shade = mix(0.42, mix(0.86, 1.15, band2), band1);
        let shadow_tint = mix(vec3<f32>(0.62, 0.42, 0.95), vec3<f32>(1.0), band1);
        let cyan_rim = smoothstep(0.55, 0.62, edge) * vec3<f32>(0.1, 0.85, 1.0) * 0.6 * (1.0 - band1 * 0.5);
        lit = (sat_rgb * key * shade * shadow_tint + cyan_rim) * mix(0.85, 1.0, ao_factor)
            + sat_rgb * emissive;
    } else if (style == 10) {
        // Anime / Genshin: clean two-step cel, a warm glow along the terminator, crisp spec, rim.
        let cel = smoothstep(-0.04, 0.02, ndotl_raw);
        let sss_band = exp(-abs(ndotl_raw) * 12.0) * 0.3;
        let shadow_col = mix(vec3<f32>(0.62, 0.6, 0.82), lights.top * 0.8 + vec3<f32>(0.2), 0.3);
        let light_col = mix(shadow_col, key * 1.06 + vec3<f32>(0.04), cel)
            + vec3<f32>(1.0, 0.5, 0.38) * sss_band;
        let hair_spec = smoothstep(0.6, 0.66, pow(ndoth, mix(42.0, 16.0, roughness))) * mix(0.25, 0.6, metallic) * cel;
        let rim_band = smoothstep(0.6, 0.66, edge) * (0.5 + 0.5 * cel);
        let rim_c = mix(vec3<f32>(1.0, 0.96, 0.92), rim_col + vec3<f32>(0.4), 0.4 * rim_on);
        lit = (base_rgb * light_col * 1.05 + vec3<f32>(hair_spec)) * mix(0.86, 1.0, ao_factor)
            + rim_c * rim_band * 0.35 + base_rgb * emissive;
    } else if (style == 11) {
        // Ghibli Gouache: soft pigment, warm storybook light and airy blue shadows.
        let paper = (sin(in.world_pos.x * 31.0 + in.world_pos.z * 27.0) * cos(in.world_pos.y * 29.0)) * 0.04;
        let wrap = clamp((ndotl_raw + 0.58 + paper) / 1.58, 0.0, 1.0);
        let pigment_edge = mix(1.0, 0.85, smoothstep(0.55, 0.90, edge));
        let warm_sun = mix(vec3<f32>(0.58, 0.68, 0.86) * 0.8, vec3<f32>(1.12, 1.0, 0.8), smoothstep(0.25, 0.65, wrap));
        let soft_base = mix(base_rgb, vec3<f32>(luma_base), -0.12) * 0.92 + vec3<f32>(0.05, 0.045, 0.03);
        lit = (soft_base * warm_sun * pigment_edge + lights.ground * soft_base * 0.14)
            * mix(0.8, 1.0, ao_factor) + rim_col * rim_soft * 0.35 + soft_base * emissive;
    } else if (style == 12) {
        // Cartoon 2D: flat posterized colour and one hard shadow shape.
        let vivid = clamp(mix(vec3<f32>(luma_base), base_rgb, 1.3), vec3<f32>(0.0), vec3<f32>(1.0));
        // Step the brightness only, so a posterized colour keeps its hue.
        let gamma_rgb = pow(vivid, vec3<f32>(1.0 / 2.2));
        let peak = max(max(gamma_rgb.r, gamma_rgb.g), max(gamma_rgb.b, 0.02));
        let stepped = max(floor(peak * 5.0 + 0.5) / 5.0, 0.2);
        let flat_rgb = pow(gamma_rgb * (stepped / peak), vec3<f32>(2.2));
        let shade = smoothstep(-0.01, 0.02, ndotl_raw);
        let tone = mix(vec3<f32>(0.55, 0.55, 0.75), vec3<f32>(1.08), shade);
        lit = flat_rgb * tone + flat_rgb * min(emissive, 2.5);
    } else if (style == 13 || style == 20) {
        // Sketch / Ink Wash: a smooth grey tone by light (the post pass hatches or washes it).
        let light = clamp((ndotl_raw + 0.35) / 1.35, 0.0, 1.0);
        let tone = mix(sqrt(luma_base), 0.5, 0.3);
        let g = clamp(0.04 + tone * 0.55 + light * 0.5, 0.0, 1.0) * mix(0.8, 1.0, ao_factor);
        lit = vec3<f32>(g + rim_soft * rim_lum * 0.3) + base_rgb * emissive * 0.25;
    } else if (style == 14) {
        // Sketch Color: bright flat local colour with one soft shadow step.
        let vivid = clamp(mix(vec3<f32>(luma_base), base_rgb, 1.2), vec3<f32>(0.0), vec3<f32>(1.1));
        let shade = smoothstep(-0.15, 0.25, ndotl_raw);
        lit = vivid * mix(vec3<f32>(0.6, 0.6, 0.72), vec3<f32>(1.08, 1.04, 1.0), shade) + vivid * emissive * 0.4;
    } else if (style == 15) {
        // Noir: hard key, deep shadows, a white rim.
        let shade = smoothstep(-0.04, 0.12, ndotl_raw);
        let spec_n = smoothstep(0.5, 0.7, pow(ndoth, mix(70.0, 16.0, roughness))) * 0.35;
        let g = mix(0.03, 0.95, shade) * (0.2 + 0.9 * luma_base) + spec_n * shade;
        let rim_g = smoothstep(0.18, 0.4, rim_l * edge) * (0.5 + 0.5 * rim_lum) * rim_on;
        lit = vec3<f32>(g + rim_g * 0.9) + vec3<f32>(emissive * luma_base * 0.6);
    } else if (style == 16) {
        // Neon Pop: dark, saturated bodies with an electric fresnel in the surface's own hue.
        let pop = clamp(mix(vec3<f32>(luma_base), base_rgb, 1.8), vec3<f32>(0.0), vec3<f32>(1.4));
        let hue = normalize(max(pop, vec3<f32>(0.02)) + vec3<f32>(0.05, 0.0, 0.12)) * 1.2;
        let cel = smoothstep(-0.02, 0.08, ndotl_raw);
        let neon_c = mix(vec3<f32>(0.2, 0.95, 1.2), vec3<f32>(1.2, 0.25, 0.95), smoothstep(-0.3, 0.3, ndotl_raw));
        let neon = smoothstep(0.45, 0.8, edge) * mix(neon_c, hue, 0.35);
        lit = pop * mix(vec3<f32>(0.08, 0.06, 0.16), key * 0.55, cel) + neon * 1.1
            + pop * emissive * 1.5;
    } else if (style == 17) {
        // Watercolor: soft wrap, lifted shadows, granulated pigment, darker pooled rims.
        let grain = (sin(in.world_pos.x * 37.0 + in.world_pos.y * 23.0) * sin(in.world_pos.z * 31.0 - in.world_pos.y * 17.0)) * 0.05;
        let wrap = clamp((ndotl_raw + 0.7 + grain) / 1.7, 0.0, 1.0);
        let wash_base = mix(base_rgb, vec3<f32>(luma_base), -0.15);
        let cool = vec3<f32>(0.62, 0.70, 0.88);
        let warm = vec3<f32>(1.08, 1.0, 0.90);
        let light = mix(cool * 0.72, warm, smoothstep(0.15, 0.85, wrap));
        let pool = mix(1.0, 0.78, smoothstep(0.45, 0.95, edge));
        lit = (wash_base * light * pool + wash_base * ambient_base * 0.12) * mix(0.8, 1.0, ao_factor)
            + rim_col * rim_soft * 0.5 + wash_base * emissive * 0.5;
    } else if (style == 18) {
        // Pixel Art: three hard light bands and a rim band (the post pass pixelates and outlines).
        let band = floor(clamp(ndotl_raw * 0.5 + 0.6, 0.0, 0.999) * 3.0) / 2.0;
        let vivid = clamp(mix(vec3<f32>(luma_base), base_rgb, 1.25), vec3<f32>(0.0), vec3<f32>(1.1));
        let rim_band = step(0.3, rim_l * edge) * rim_on;
        lit = vivid * (mix(vec3<f32>(0.32, 0.34, 0.5), key * 1.05, band) + ambient_base * 0.25)
            + rim_col * rim_band * 0.7 + vivid * emissive * 0.6;
    } else if (style == 19) {
        // Oil Paint: rich warm light against cool coloured shadow (the post pass lays the paint on).
        let wrap = clamp((ndotl_raw + 0.4) / 1.4, 0.0, 1.0);
        let sat_rgb = clamp(mix(vec3<f32>(luma_base), base_rgb, 1.15), vec3<f32>(0.0), vec3<f32>(1.3));
        let spec_o = pow(ndoth, mix(48.0, 10.0, roughness)) * 0.25 * wrap;
        lit = (sat_rgb * (mix(vec3<f32>(0.3, 0.34, 0.5), vec3<f32>(1.1, 0.98, 0.84), wrap) * key * 0.95
            + ambient_base * 0.3) + vec3<f32>(spec_o)) * mix(0.7, 1.0, ao_factor) + rim_col * rim_soft * 0.7 + sat_rgb * emissive;
    } else if (style == 22 && is_avatar) {
        // Van Gogh: the ground coat seen between the strokes (strokes_kid.wgsl), a shade deeper.
        let wrap = clamp((ndotl_raw + 0.6) * 0.625, 0.0, 1.0);
        lit = base_rgb * (key * wrap * 0.95 + ambient_base * 0.6) * mix(0.65, 0.95, ao_factor)
            + base_rgb * emissive;
    } else if (style == 21) {
        // Retro CRT: the game's shading, a little hotter (the post pass makes the tube).
        lit = clamp(mix(vec3<f32>(dot(sky_lit, lum_w)), sky_lit, 1.25), vec3<f32>(0.0), vec3<f32>(4.0)) * 1.08;
    } else if (style == 23) {
        // Soft Studio: soft key, neutral (not sky-tinted) fill, satin spec, strong rim.
        let wrap = clamp((ndotl_raw + 0.55) / 1.55, 0.0, 1.0);
        let key = key * (wrap * wrap * 0.6 + wrap * 0.4);
        let amb_l = dot(ambient_base, lum_w);
        let amb = mix(ambient_base, vec3<f32>(amb_l), 0.65) * 0.95 + vec3<f32>(0.08);
        let spec_s = pow(ndoth, mix(64.0, 10.0, roughness)) * mix(0.18, 0.55, metallic)
            + pow(ndoth, 6.0) * 0.05;
        lit = (base_rgb * (amb * 0.95 + key * 0.95)
            + mix(vec3<f32>(1.0), base_rgb, metallic) * spec_s * key) * ao_factor
            + rim_col * rim_soft * mix(vec3<f32>(0.55), base_rgb + vec3<f32>(0.35), 0.5) * 1.6
            + base_rgb * emissive;
    } else if (style == 24) {
        // Ink Outline: lit side keeps the game's colours, the shadow side fills with black ink.
        let lit_side = smoothstep(-0.02, 0.04, ndotl_raw + (in.ao - 1.0) * 0.25);
        let flat_lit = base_rgb * (ambient_base * 0.35 + key * 0.95) + base_rgb * emissive;
        let ink = vec3<f32>(0.025, 0.025, 0.04) + rim_col * smoothstep(0.35, 0.42, rim_l * edge) * 0.8;
        lit = mix(ink + base_rgb * emissive, flat_lit, lit_side);
    } else if (style == 25) {
        // Dreamy Glow: pastel colours, very soft light, a warm glowing rim and fresnel haze.
        let pastel = mix(base_rgb, vec3<f32>(0.92, 0.88, 0.95), 0.28);
        let wrap = clamp((ndotl_raw + 0.8) / 1.8, 0.0, 1.0);
        let fill = mix(lights.horizon, lights.top, hemi) * 0.5 + vec3<f32>(0.22, 0.2, 0.26);
        let haze = pow(edge, 2.4) * vec3<f32>(1.0, 0.86, 0.92) * 0.45;
        let glow_rim = rim_col * rim_l * pow(edge, 1.2) * 2.2 + vec3<f32>(1.0, 0.78, 0.52) * pow(edge, 3.0) * 0.35;
        lit = pastel * (fill + key * wrap * 0.7) * mix(0.85, 1.0, ao_factor)
            + haze + glow_rim + pastel * emissive * 1.2;
    } else {
        // 0: Sky Original
        lit = sky_lit;
    }

    // Viewport light rig: extra (or reduced) sky and ground fill on every style.
    let fill_gain = studio.ground_color.w - 1.0;
    if (abs(fill_gain) > 0.001) {
        let flat_fill = select(1.0, 0.6, style == 12 || style == 24);
        lit = max(lit + base_rgb * ambient_base * (fill_gain * 0.6 * flat_fill) * ao_factor, vec3<f32>(0.0));
    }

    // Light of the outfit's own, on top of what falls on it.
    var extra = vec3<f32>(0.0);

    // View-dependent glitter sparkles (glitter_intensity / glitter_scale / glitter_size)
    if (kind < 0.5 && mat.fx_params.x > 0.001 && style != 6 && style != 13 && style != 15 && style != 20) {
        let g_scale = max(mat.fx_params.y, 0.25) * 85.0;
        let g_size = clamp(mat.fx_params.z, 0.12, 1.5);
        let cell_uv = in.uv0 * g_scale + vec2<f32>(in.world_pos.x, in.world_pos.y) * 1.4;
        let cell = floor(cell_uv);
        let local_uv = fract(cell_uv) - vec2<f32>(0.5);
        let h1 = fract(sin(dot(cell, vec2<f32>(127.1, 311.7))) * 43758.5453);
        let h2 = fract(sin(dot(cell, vec2<f32>(269.5, 183.3))) * 24634.6345);
        let h3 = fract(sin(dot(cell, vec2<f32>(419.2, 371.9))) * 18943.7123);
        let offset = (vec2<f32>(h1, h2) - vec2<f32>(0.5)) * 0.55;
        let spark_dist = length(local_uv - offset);
        let radius = mix(0.14, 0.34, g_size * 0.65);
        let spot = smoothstep(radius, 0.0, spark_dist);
        let facet = normalize(n + vec3<f32>(h1 - 0.5, h2 - 0.5, h3 - 0.5) * 1.15);
        let glint = pow(max(dot(reflect(-v, facet), l), max(dot(facet, v), 0.0) * 0.85), 14.0);
        let twinkle = 0.55 + 0.45 * sin(studio.style_params.y * (3.2 + h3 * 5.0) + h1 * 18.0);
        let sparkle = spot * glint * twinkle * mat.fx_params.x * 0.95 * step(0.38, h3);
        let spark = mix(vec3<f32>(1.0, 0.98, 0.92), base_rgb, 0.30) * sparkle;
        lit += spark;
        extra += spark;
    }

    // Dynamic point light from glowing props, outfit orbs, or emote particles
    if (studio.point_light_color.w > 0.001) {
        let to_light = studio.point_light_pos.xyz - in.world_pos;
        let d = length(to_light);
        let rad = max(studio.point_light_pos.w, 1.0);
        let atten = clamp(1.0 - d / rad, 0.0, 1.0);
        let smooth_atten = atten * atten;
        let p_dir = to_light / max(d, 0.001);
        let p_ndotl = clamp(dot(n, p_dir) * 0.75 + 0.25, 0.0, 1.0);
        let glow = base_rgb * studio.point_light_color.rgb * (studio.point_light_color.w * smooth_atten * p_ndotl);
        lit += glow;
        extra += glow;
    }

    if (in_level()) {
        let at = (place.to_level * vec4<f32>(in.world_pos, 1.0)).xyz;
        let alpha_out = select(1.0, diff_sample.a, (alpha_mode > 1.5 && alpha_mode < 2.5) || alpha_mode > 3.5);
        if (style == 0) {
            var c: vec3<f32>;
            if (is_avatar) {
                let curve = pow(clamp(max(dot(spin_x, spin_x), dot(spin_y, spin_y)), 0.0, 1.0), 0.333);
                c = level_kid(base_rgb, max(roughness, curve), metallic, emissive, clamp(in.ao, 0.0, 1.0) * clip_ao_mult, n, v, at, l, turn);
            } else {
                c = level_prop(base_rgb, ao_factor, n, at, l);
            }
            // Sparks and lamps of the outfit are as bright as the picture asks for.
            c += extra * max(exp2(textureLoad(lum_tex, vec2<i32>(0, 0), 0).r), 0.004) * 2.0;
            return vec4<f32>(level_picture(apply_fog(c, at)), alpha_out);
        }
        if (frame.fog.w > 0.5) {
            let to = at - frame.eye.xyz;
            let air = atmosphere(to / max(length(to), 1e-4), length(to));
            var haze = level_picture(air.inscatter / max(air.alpha, 1e-3));
            if (style == 13 || style == 15 || style == 20) {
                haze = vec3<f32>(dot(haze, lum_w));
            }
            lit = mix(lit, haze, air.alpha);
        }
    } else if (kind > 1.5) {
        // Map geometry blends smoothly with Sky horizon fog by distance
        let fog_start = studio.style_params.z;
        let fog_end = studio.style_params.w;
        let fog_t = smoothstep(fog_start, fog_end, dist) * 0.78;
        lit = mix(lit * 0.88, lights.horizon, fog_t);
    }

    // Black-and-white styles stay grey under coloured point lights and fog.
    if (style == 13 || style == 15 || style == 20) {
        lit = vec3<f32>(dot(lit, lum_w));
    }

    lit = lit * studio.sun_color.w;

    // Gentle filmic curve preserving saturation (the flat cartoon look keeps its exact colors)
    let mapped = lit / (lit + vec3<f32>(0.68));
    let final_rgb = select(mix(lit, mapped * 1.42, 0.42), lit, style == 12 || style == 13 || style == 20 || style == 24);
    let out_alpha = select(1.0, diff_sample.a, (alpha_mode > 1.5 && alpha_mode < 2.5) || alpha_mode > 3.5);
    return vec4<f32>(clamp(final_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), out_alpha);
}
