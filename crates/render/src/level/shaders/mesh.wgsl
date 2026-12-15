// Placed objects: a port of the game's MeshSh lighting model, used for every
// lit shader family, with unlit, cut-out, translucent and glow variants.

@group(1) @binding(0) var tex_diffuse1: texture_2d<f32>;
@group(1) @binding(1) var tex_diffuse2: texture_2d<f32>;
@group(1) @binding(2) var tex_normal: texture_2d<f32>;
@group(1) @binding(3) var tex_light: texture_2d<f32>;
// The depth of everything solid, for the blended passes.
@group(2) @binding(0) var solid_depth: texture_depth_2d;

// 0 opaque lit, 1 cut-out, 2 translucent, 3 glow (additive), 4 unlit, 5 spirit.
override MODE: u32 = 0u;

const FAMILY_UNLIT: u32 = 4u;
// What `Object.info.z` says of an object that is not an ordinary mesh.
const CLOUD_CARD: u32 = 1u;
const SEE_THROUGH: u32 = 2u;
const SEE_THROUGH_DUAL: u32 = 3u;

struct MeshIn {
    @location(0) position: vec3f,
    @location(1) normal: vec4f,
    @location(2) color: vec4f,
    @location(3) uv0: vec2f,
    @location(4) uv1: vec2f,
    @location(5) uv3: vec2f,
    @location(6) light0: vec4f,
    @location(7) light1: vec4f,
    @location(8) light2: vec4f,
};

struct MeshOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec4f,
    @location(3) uv01: vec4f,
    @location(4) uv3: vec2f,
    @location(5) light0: vec4f,
    @location(6) sun_vis: f32,
    @location(7) light2: vec4f,
    @location(8) @interpolate(flat) object: u32,
};

@vertex
fn vs_main(v: MeshIn, @builtin(instance_index) object: u32) -> MeshOut {
    let m = objects[object].model;
    let world = m * vec4f(v.position, 1.0);
    // Normal matrix from cross products, as the game does (handles mirroring).
    let nm = mat3x3f(cross(m[1].xyz, m[2].xyz), cross(m[2].xyz, m[0].xyz), cross(m[0].xyz, m[1].xyz));
    var o: MeshOut;
    o.clip = frame.view_proj * world;
    o.world = world.xyz;
    o.normal = normalize(nm * v.normal.xyz);
    o.color = v.color;
    o.uv01 = vec4f(v.uv0, v.uv1);
    o.uv3 = v.uv3;
    o.light0 = decode_light0(v.light0, v.light1);
    o.sun_vis = v.light1.y * v.light1.y;
    o.light2 = decode_light2(v.light2);
    o.object = object;
    return o;
}

struct Surface {
    color: vec3f,
    alpha: f32,
};

fn shade(i: MeshOut, front: bool) -> Surface {
    let obj = objects[i.object];
    let uvn = i.uv01.xy * obj.params.y;
    // Derivatives first: they must be taken in uniform control flow.
    let duv_dx = dpdx(uvn);
    let duv_dy = dpdy(uvn);
    let dp_dx = dpdx(-i.world);
    let dp_dy = dpdy(-i.world);
    let dn_dx = dpdx(i.normal);
    let dn_dy = dpdy(i.normal);

    let single = obj.info.w;
    let ntex = spread(textureSample(tex_normal, samp, uvn), single, 2u);
    let scroll = fract(obj.anim.xy * frame.eye.w);
    let uv = select(i.uv01.xy * obj.params.x, i.uv01.xy * obj.uv.xy + obj.uv.zw, obj.info.z >= SEE_THROUGH);
    let d1 = spread(textureSample(tex_diffuse1, samp, uv + scroll), single, 0u);
    let dual = obj.info.z == SEE_THROUGH_DUAL;
    let uv2 = select(i.uv3 + obj.params.zw, i.uv01.zw + obj.uv2.xy + fract(obj.uv2.zw * frame.eye.w), dual);
    let t2 = spread(textureSample(tex_diffuse2, samp, uv2), single, 1u);
    // The second texture of a see-through shader only thins it.
    let d2 = select(t2, vec4f(1.0, 1.0, 1.0, t2.a), dual);
    let lt = spread(textureSample(tex_light, samp, i.uv01.zw), single, 3u);

    var n0 = normalize(i.normal);
    if !front {
        n0 = -n0;
    }
    // Derivative-based tangent frame (MeshSh).
    var n = n0;
    let r1 = cross(n0, dp_dx);
    let r2 = cross(dp_dy, n0);
    let b = r2 * duv_dx.y + r1 * duv_dy.y;
    let t = r2 * duv_dx.x + r1 * duv_dy.x;
    if dot(b, b) > 1e-14 && dot(t, t) > 1e-14 && dot(duv_dx, duv_dx) > 1e-14 {
        let tbn = mat3x3f(-normalize(t), normalize(b), n0);
        n = normalize(tbn * unpack_normal(ntex.xy));
    }

    var tint = obj.tint;
    let albedo = d1.rgb * d2.rgb * tint.rgb;
    var alpha = d1.a * tint.a * obj.anim.z;
    if obj.info.z == CLOUD_CARD {
        // CloudCard: alpha = 1 - 2^(-3 * a * |n.v| * near fade), the card
        // thinning edge-on and within a few metres of the camera.
        let dist = length(frame.eye.xyz - i.world);
        let edge = abs(dot(n0, normalize(frame.eye.xyz - i.world)));
        alpha = 1.0 - exp2(-3.0 * d1.a * edge * clamp((dist - 2.0) * 0.1, 0.0, 1.0));
    }
    if obj.info.z >= SEE_THROUGH {
        let facing = abs(dot(n0, normalize(frame.eye.xyz - i.world)));
        let scatter = obj.fade.x;
        alpha *= select(1.0, d2.a, dual) * i.color.w * mix(1.0, pow(select(1.01 - facing, facing, scatter >= 0.0), 3.0), abs(scatter));
        if obj.fade.w != obj.fade.z {
            let far = clamp((length(frame.eye.xyz - i.world) - obj.fade.z) / (obj.fade.w - obj.fade.z), 0.0, 1.0);
            alpha *= far * far;
        }
        if obj.glow.w > 0.0 {
            alpha *= pow(clamp(1.0 - uv.y, 0.0, 1.0), obj.glow.w);
        }
    }
    let c = i.color;
    let albedo_s = albedo * min(c.z * 2.0, 1.0);
    let emissive = 2.0 * max(c.z - 0.51, 0.0);
    let metal = c.y;
    let spec_aa = pow(clamp(max(dot(dn_dx, dn_dx), dot(dn_dy, dn_dy)), 0.0, 1.0), 0.333);
    let rough = max(max(0.03, c.x * ntex.w), spec_aa);
    let spec_color = mix(albedo * 0.015 + vec3f(0.035), albedo, metal);
    let v = normalize(frame.eye.xyz - i.world);
    let occ = ntex.z;

    var color: vec3f;
    if obj.info.x == FAMILY_UNLIT && obj.info.z >= SEE_THROUGH {
        color = albedo;
    } else if obj.info.x == FAMILY_UNLIT || MODE == 3u || MODE == 4u {
        color = albedo * max(1.0, emissive * 4.0);
    } else {
        let sun = frame.sun_color.rgb * (i.sun_vis * occ) * lt.y * sun_term(albedo_s, metal, spec_color, n, v, rough);
        let amb = (i.light0.rgb + frame.point_light.rgb * i.light0.w)
            * ambient_term(albedo_s, metal, spec_color, n, v, i.light2, occ, rough) * lt.x;
        color = sun + amb + albedo_s * (PI * emissive * emissive) * (frame.sky_color.rgb + frame.sun_color.rgb) * 0.5;
    }
    if obj.info.z >= SEE_THROUGH && obj.glow.x > 0.0 {
        // Bright parts glow; how far down from white counts as bright is the first number.
        let above = max(luminance(albedo) - 1.0 + obj.glow.x, 0.0) / obj.glow.x;
        color += albedo * obj.glow.y * above * (1.0 + obj.glow.z);
    }
    if (obj.info.y & FLAG_SELECTED) != 0u {
        color = highlight(color);
    }
    return Surface(color, alpha);
}

@fragment
fn fs_opaque(i: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let s = shade(i, front);
    if MODE == 1u && s.alpha < 0.5 {
        discard;
    }
    return vec4f(s.color, 1.0);
}

// How much of a soft surface is left where it nears what is solid behind it.
fn softened(i: MeshOut) -> f32 {
    let soft = objects[i.object].fade.y;
    let depth = textureLoad(solid_depth, vec2i(i.clip.xy), 0);
    if soft <= 0.0 || depth <= 0.0 {
        return 1.0;
    }
    let ndc = vec2f(i.clip.x * frame.viewport.z * 2.0 - 1.0, 1.0 - i.clip.y * frame.viewport.w * 2.0);
    let solid = frame.inv_view_proj * vec4f(ndc, depth, 1.0);
    return clamp(distance(solid.xyz / solid.w, i.world - frame.eye.xyz) / soft, 0.0, 1.0);
}

// Blended objects are drawn after the atmosphere pass, so they fog themselves.
@fragment
fn fs_blend(i: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    var s = shade(i, front);
    s.alpha *= softened(i);
    if MODE == 2u {
        let a = clamp(s.alpha, 0.0, 1.0);
        return vec4f(apply_fog(s.color, i.world) * a, a);
    }
    // Additive glow and spirit props.
    var c = s.color * s.alpha;
    if MODE == 5u {
        c = vec3f(0.55, 0.75, 1.0) * luminance(s.color) * 0.6 + c * 0.2;
    }
    return vec4f(c * fog_transmittance(i.world), 0.0);
}
