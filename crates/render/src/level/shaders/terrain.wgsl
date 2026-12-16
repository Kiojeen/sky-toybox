// Terrain: RockFaceSh / SandSh / SnowSh / GrassSh, plus baked cloud banks.
// One draw per material layer; triangles shared by several materials are drawn
// once per material and blended by the per-vertex material weight, like the game.

@group(1) @binding(0) var tex_top: texture_2d<f32>;
@group(1) @binding(1) var tex_side: texture_2d<f32>;
@group(1) @binding(2) var tex_mask: texture_2d<f32>;

// Terrain shader family, fixed per pipeline: 0 rock, 1 sand, 2 snow, 3 grass, 4 cloud.
override KIND: u32 = 0u;

fn sample_top(l: Layer, uv: vec2f) -> vec4f {
    return spread(textureSample(tex_top, samp, uv), l.info.y, 0u);
}

fn sample_side(l: Layer, uv: vec2f) -> vec4f {
    return spread(textureSample(tex_side, samp, uv), l.info.y, 1u);
}

fn sample_mask(l: Layer, uv: vec2f) -> vec4f {
    return spread(textureSample(tex_mask, samp, uv), l.info.y, 2u);
}

struct TerrainIn {
    @location(0) position: vec3f,
    @location(1) normal: vec4f,
    @location(2) ids: vec4u,
    @location(3) weights: vec4f,
    @location(4) light0: vec4f,
    @location(5) light1: vec4f,
    @location(6) light2: vec4f,
};

// Both passes place vertices with this, so their depths agree.
fn world_position(position: vec3f, layer: u32) -> vec3f {
    return (layers[layer].moved * vec4f(position, 1.0)).xyz;
}

@vertex
fn vs_depth(v: TerrainIn, @builtin(instance_index) layer: u32) -> @builtin(position) @invariant vec4f {
    return frame.view_proj * vec4f(world_position(v.position, layer), 1.0);
}

@fragment
fn fs_depth_only() -> @location(0) vec4f {
    return vec4f(0.0);
}

struct TerrainOutInv {
    @builtin(position) @invariant clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) light0: vec4f,
    @location(3) sun_vis: f32,
    @location(4) light2: vec4f,
    @location(5) weight: f32,
    @location(6) @interpolate(flat) layer: u32,
};

@vertex
fn vs_main(v: TerrainIn, @builtin(instance_index) layer: u32) -> TerrainOutInv {
    var o: TerrainOutInv;
    let world = world_position(v.position, layer);
    o.clip = frame.view_proj * vec4f(world, 1.0);
    o.world = world;
    let m = layers[layer].moved;
    o.normal = mat3x3f(cross(m[1].xyz, m[2].xyz), cross(m[2].xyz, m[0].xyz), cross(m[0].xyz, m[1].xyz)) * v.normal.xyz;
    o.light0 = decode_light0(v.light0, v.light1);
    o.sun_vis = v.light1.y * v.light1.y;
    o.light2 = decode_light2(v.light2);
    let id = u32(layers[layer].pbr.w);
    var w = 0.0;
    for (var j = 0u; j < 4u; j++) {
        if v.ids[j] == id {
            w += v.weights[j];
        }
    }
    // Cloud geometry and single-material chunks carry no weights.
    if dot(v.weights, vec4f(1.0)) < 0.01 {
        w = 1.0;
    }
    o.weight = w;
    o.layer = layer;
    return o;
}

fn ambient_light(i: TerrainOutInv) -> vec3f {
    return i.light0.rgb + frame.point_light.rgb * i.light0.w;
}

fn shade_rock(i: TerrainOutInv, l: Layer) -> vec4f {
    let n0 = normalize(i.normal);
    let p = i.world * l.color.w;
    // Triplanar weights: |n|^4, normalised.
    let n2 = n0 * n0;
    let n4 = n2 * n2;
    let tw = n4 / (n4.x + n4.y + n4.z + 0.001);
    let uv_x = p.zy * vec2f(-sign(n0.x), -1.0);
    let uv_y = p.xz * vec2f(sign(n0.y), 1.0);
    let uv_z = p.xy * vec2f(sign(n0.z), -1.0) + vec2f(0.0, 0.5);
    let off = vec4f(-0.50195, -0.50195, 0.0, 0.0);
    let t = (sample_side(l, uv_x) + off) * tw.x
        + (sample_top(l, uv_y) + off) * tw.y
        + (sample_side(l, uv_z) + off) * tw.z;
    let tn = unpack_normal(t.xy + vec2f(0.50195));
    let tangent = vec3f(sign(n0.z) * tw.z + sign(n0.y) * tw.y, 0.0, -sign(n0.x) * tw.x);
    let n = normalize(mat3x3f(tangent, cross(n0, tangent), n0) * tn);
    let occ = t.z;
    let albedo = l.color.rgb;
    let metal = l.pbr.x;
    let rough = max(0.03, t.w * l.pbr.y);
    let spec_color = mix(albedo * 0.015 + vec3f(0.035), albedo, metal);
    let v = normalize(frame.eye.xyz - i.world);
    let sun = frame.sun_color.rgb * (i.sun_vis * occ) * sun_term(albedo, metal, spec_color, n, v, rough);
    let amb = ambient_light(i) * ambient_term(albedo, metal, spec_color, n, v, i.light2, occ, rough);
    return vec4f(sun + amb, smoothstep(0.1, 0.5, i.weight));
}

// SandSh and SnowSh: rippled normal, sun sparkle and a soft view-dependent sheen.
fn shade_sand(i: TerrainOutInv, l: Layer, snow: bool) -> vec4f {
    let p = i.world.xz * l.color.w;
    let m = sample_mask(l, p * 1.2 * 2.0);
    var a = 1.0;
    if i.weight < 1.0 {
        a = pow(smoothstep(0.0, 0.65, i.weight), m.x * 4.0 + 0.75);
    }
    let n0 = normalize(i.normal);
    var ripple_uv = p * 2.0;
    if snow {
        ripple_uv = p * vec2f(1.0, 0.5);
    }
    let nt = sample_top(l, ripple_uv).xyz * 2.0 - vec3f(1.0);
    let ripple = vec3f(nt.x, 0.0, nt.y);
    let ripple2 = ripple * 2.0;
    let to_eye = frame.eye.xyz - i.world;
    let dist = length(to_eye);
    let v = to_eye / max(dist, 1e-4);
    let n = mix(normalize(n0 * 6.0 + ripple), n0, clamp(dist * 0.005, 0.0, 1.0));
    let l_sun = -frame.sun_dir.xyz;
    let h1 = normalize(v + l_sun * 1.025);
    let s = max(dot(normalize(n0 * 0.4 + ripple2), h1), 0.0);
    let s2 = s * s;
    let q = 1.0 - 0.99609375 * s2;
    let sparkle = (0.00390625 / (PI * q * q + 0.001)) * (0.94 * pow(1.051 - max(dot(l_sun, h1), 0.0), 5.0) + 0.06)
        / (s2 * 0.985375 + 0.015625);
    let sun = frame.sun_color.rgb * i.sun_vis * max(dot(n, l_sun), 0.0) * (1.0 + sparkle);
    let r = 0.3 + 0.35 * min(log2(dist / 30.0 + 1.0), 1.0);
    let r2 = r * r;
    let nv = max(dot(n, v), 0.0);
    let h2 = max(dot(normalize(n0 * 1.5 + ripple2), normalize(v + normalize(i.light2.xyz + l_sun * 0.01) * 1.025)), 0.0);
    let h2s = h2 * h2;
    let d2 = h2s * (r2 * r2 - 1.0) + 1.0;
    let sheen = (nv + ((r2 * r2) / (PI * d2 * d2 + 0.001)) * (0.8 * pow(1.051 - nv, 5.0) + 0.2)
        / (h2s * (1.001 - r2 * 0.25) + r2 * 0.25)) / (max(dot(n0 * 5.0 + ripple, v), 0.0) * 0.2 + 0.06);
    var color = (sun + ambient_light(i) * sheen) * l.color.rgb;
    if snow {
        // Soft light wrapping through the snow surface.
        color += l.color.rgb * ambient_light(i) * 0.8 * max(1.0 - dot(v, n0), 0.0);
    }
    return vec4f(color, a);
}

fn shade_grass(i: TerrainOutInv, l: Layer) -> vec4f {
    let xz = i.world.xz * l.color.w;
    let t = frame.eye.w;
    // Two wide waves of wind cross each other: xy bends the blades, z is how far they stand up.
    let w1 = sample_side(l, xz / 18.0 + vec2f(t * 0.004, 0.0));
    let w2 = sample_side(l, xz / 28.8 + vec2f(0.0, t * 0.003)).xy * 2.0 - vec2f(1.0);
    let wind = (w1.xy - vec2f(0.5)) * w2 + vec2f(0.5);
    let stand = w1.z;
    let m1 = sample_mask(l, xz * 0.17);
    let m2 = sample_top(l, xz * vec2f(0.39, 0.25) - wind * 0.01);
    let m3 = sample_top(l, xz - wind * 0.125 + m2.xy * 0.03);
    let a = clamp((smoothstep(0.0, 0.75, i.weight) * 2.0 + m1.z * 0.5 + m2.z - 1.5) * 2.0, 0.0, 1.0);
    let rough = l.pbr.y;
    let to_eye = frame.eye.xyz - i.world;
    let dist = length(to_eye);
    let v = to_eye / max(dist, 1e-4);
    // From a hand's breadth away the pattern would look like ripples on water.
    let near = smoothstep(0.5, 8.0, dist) * 0.75 + 0.25;
    let tilt = near * ((mix(m2.xy, m3.xy, vec2f(stand)) * 2.0 - vec2f(1.0)) * (3.0 - 2.0 * rough)
        + (wind * 2.0 - vec2f(1.0)) * stand * 0.5) * stand * (m1.y * 2.0 + 0.25);
    let n0 = normalize(i.normal);
    let n1 = n0 + vec3f(tilt.x, 0.0, tilt.y) * 0.5;
    let n2 = n0 + vec3f(tilt.x, 0.0, tilt.y) * 1.25;
    let l_sun = -frame.sun_dir.xyz;
    let albedo = l.color.rgb;
    let metal = l.pbr.x;
    let spec_color = mix(albedo * 0.015 + vec3f(0.035), albedo, metal);
    let h = normalize(v + l_sun);
    let spec = fresnel(spec_color, dot(v, h)) * ggx(max(dot(n1, h), 0.0), max(dot(n1, v), 0.0), max(dot(n1, l_sun), 0.0), rough);
    let sun = frame.sun_color.rgb * i.sun_vis * (albedo * (1.0 - metal) * max(dot(n2, l_sun), 0.0) + spec);
    let amb = ambient_light(i) * albedo * (3.0 * exp2(-(10.0 - 4.0 * rough) * max(dot(n2, v), 0.0)) + (1.0 - metal));
    let c = sun + amb;
    return vec4f(c + c * (a * (a - 1.0)), a);
}

// CloudSh: soft baked banks with a touch of moving noise.
fn shade_cloud(i: TerrainOutInv, l: Layer) -> vec4f {
    let p = i.world * 0.02 + vec3f(frame.eye.w * 0.01, 0.0, 0.0);
    let detail = value_noise(p) * 0.6 + value_noise(p * 2.7) * 0.4;
    let l0 = pow(max(i.light0.rgb, vec3f(0.0)), vec3f(0.4545));
    let ambient = l0 * l0;
    let sun = frame.sun_color.rgb * pow(i.sun_vis, mix(0.6, 1.4, detail));
    let c = (ambient + sun * 0.35) * mix(0.75, 1.0, detail);
    return vec4f(c, 1.0);
}

fn shade(i: TerrainOutInv, l: Layer) -> vec4f {
    switch KIND {
        case 1u: { return shade_sand(i, l, false); }
        case 2u: { return shade_sand(i, l, true); }
        case 3u: { return shade_grass(i, l); }
        case 4u: { return shade_cloud(i, l); }
        default: { return shade_rock(i, l); }
    }
}

@fragment
fn fs_main(i: TerrainOutInv) -> @location(0) vec4f {
    let l = layers[i.layer];
    let c = shade(i, l);
    // The layers fade out through alpha. Discarding here, not inside the functions, is what
    // DirectX's shader compiler accepts.
    if c.a < 0.001 {
        discard;
    }
    if (l.info.x & FLAG_SELECTED) != 0u {
        return vec4f(highlight(c.rgb), c.a);
    }
    return c;
}
