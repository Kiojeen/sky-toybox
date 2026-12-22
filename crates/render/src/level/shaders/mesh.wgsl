// Placed objects: a port of the game's MeshSh lighting model, used for every
// lit shader family, with unlit, cut-out, translucent and glow variants.

@group(1) @binding(0) var tex_diffuse1: texture_2d<f32>;
@group(1) @binding(1) var tex_diffuse2: texture_2d<f32>;
@group(1) @binding(2) var tex_normal: texture_2d<f32>;
@group(1) @binding(3) var tex_light: texture_2d<f32>;
@group(1) @binding(4) var tex_cham: texture_2d<f32>;
@group(1) @binding(5) var tex_noise: texture_2d<f32>;
// The depth of everything solid, for the blended passes.
@group(2) @binding(0) var solid_depth: texture_depth_2d;

// 0 opaque lit, 1 cut-out, 2 translucent, 3 glow (additive), 4 unlit, 5 spirit.
override MODE: u32 = 0u;

const FAMILY_UNLIT: u32 = 4u;
// What `Object.info.z` says of an object that is not an ordinary mesh.
const CLOUD_CARD: u32 = 1u;
const SEE_THROUGH: u32 = 2u;
// Things of the running game that no texture says the look of.
const KID: u32 = 8u;
const BEAM: u32 = 9u;
const FLAME: u32 = 10u;
const AURA: u32 = 11u;
const PORTAL: u32 = 12u;
const TRAIL: u32 = 13u;
const EMBER: u32 = 14u;
// Their colour has its opacity in it.
const FLAME_CARD: u32 = 15u;
const FLAG_READY: u32 = 2u;
const SEE_THROUGH_DUAL: u32 = 3u;
// Its bright parts glow (`SELF_LIT`), and it is one of `Mesh.frag`'s, whose glowing vertices shine.
const FLAG_SELF_LIT: u32 = 4u;
const FLAG_MESH_GLOW: u32 = 8u;
// It turns into a picture of its own (`DAZZLECHAM`).
const FLAG_CHAM: u32 = 16u;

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
    var world = m * vec4f(v.position, 1.0);
    if objects[object].info.z == FLAME_CARD {
        // Upright, and turned to the camera.
        let at = m[3].xyz;
        let side = normalize(cross(vec3f(0.0, 1.0, 0.0), frame.eye.xyz - at) + vec3f(1e-5, 0.0, 0.0));
        world = vec4f(at + (side * v.position.x + vec3f(0.0, v.position.y, 0.0)) * length(m[1].xyz), 1.0);
    }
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

fn speckle(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.547);
}

// Smooth noise, 0 to 1, in four layers.
fn wisps(at: vec2f) -> f32 {
    var p = at;
    var sum = 0.0;
    var part = 0.5;
    for (var n = 0; n < 4; n++) {
        let c = floor(p);
        let f = smoothstep(vec2f(0.0), vec2f(1.0), p - c);
        let low = mix(speckle(c), speckle(c + vec2f(1.0, 0.0)), f.x);
        let high = mix(speckle(c + vec2f(0.0, 1.0)), speckle(c + 1.0), f.x);
        sum += part * mix(low, high, f.y);
        part *= 0.5;
        p = p * 2.03 + 17.0;
    }
    return sum / 0.9375;
}

// `at`: across and up from the foot of the flame; `v`: 0 at the foot, 1 at the tip.
fn flame(at: vec2f, v: f32, props: vec4f, outer: vec3f, inner: vec3f) -> Surface {
    let n = wisps(at * (1.5 + props.y) * 1.1 - vec2f(0.0, props.w * 100.0 + frame.eye.w * 3.0));
    let body = max(length(at * vec2f(1.8 + 1.5 * at.y, 0.75)) - n * max(at.y + 0.25, 0.0), 0.0);
    let shape = 1.0 - 16.0 * pow(body, 1.2);
    let core = clamp(n * shape * (1.5 - 2.0 * v * v), 0.0, 1.0);
    // Narrow towards the tip, so that no wisp is cut by the edge of the card.
    let inside = 1.0 - smoothstep(0.45, 0.95, abs(at.x) / mix(0.2, 0.06, clamp(v, 0.0, 1.0)));
    let alpha = clamp(shape * (1.0 - pow(max(v, 0.0), 0.3)), 0.0, 1.0) * inside;
    // The foot of it is blue, around the wick.
    let foot = (at + vec2f(0.0, 0.08)) * 10.0;
    let wick = min(pow(dot(foot, foot), 2.0), 1.0);
    let hot = mix(outer, inner, alpha) + vec3f(2.0, 2.0, 1.2) * core * core * core;
    let c = (hot + mix(vec3f(0.2, 0.2, 2.9), vec3f(0.0), wick)) * alpha * wick * 3.0;
    return Surface(c * props.x, alpha);
}

// How much of the light around comes from a direction of this height; the ground gives back a little.
fn from_side(up: f32) -> f32 {
    return mix(0.3, 1.0, smoothstep(-1.0, 1.0, up));
}

fn kid(i: MeshOut, front: bool) -> Surface {
    let obj = objects[i.object];
    let dx = dpdx(i.normal);
    let dy = dpdy(i.normal);
    let edge = max(fwidth(dot(normalize(i.normal), normalize(frame.eye.xyz - i.world))), 1e-4);
    let base = spread(textureSample(tex_diffuse1, samp, i.uv01.xy), obj.info.w, 0u);
    let dyed = spread(textureSample(tex_diffuse2, samp, i.uv01.zw), obj.info.w, 1u);
    var about = textureSample(tex_light, samp, i.uv3).xyz;
    about = select(vec3f(0.8, 0.0, 0.0), about, obj.anim.w > 0.5);
    var albedo = base.rgb * obj.tint.rgb;
    albedo = mix(albedo, obj.glow.rgb, clamp(dyed.x * obj.glow.w, 0.0, 1.0));
    albedo = mix(albedo, obj.uv.rgb, clamp(dyed.y * obj.uv.w, 0.0, 1.0));
    albedo += dyed.x * obj.uv2.x + dyed.y * obj.uv2.y;
    albedo = max(mix(albedo, vec3f(dot(albedo, vec3f(0.15, 0.3, 0.5))), clamp(obj.uv2.z, 0.0, 1.0)), vec3f(0.0));

    var n = normalize(i.normal);
    if !front {
        n = -n;
    }
    let v = normalize(frame.eye.xyz - i.world);
    let to_sun = -frame.sun_dir.xyz;
    // The three numbers of a vertex: how open it is to the sun and to the sky, and how thick.
    let shut = max(-4.0 * log2(clamp(i.color.xzy, vec3f(0.01), vec3f(0.99))), vec3f(0.0));
    let rough = clamp(max(about.x, pow(clamp(max(dot(dx, dx), dot(dy, dy)), 0.0, 1.0), 0.333)), 0.05, 1.0);
    let around = i.light0.rgb + frame.point_light.rgb * i.light0.w;
    let here = around * from_side(n.y) + flame_light(i.world, n);
    let behind = around * from_side(-v.y - 0.25 * n.y);
    let mirrored = around * from_side(reflect(-v, n).y);
    var c = kid_look(albedo, rough, about.y, shut, 1.0 / max(albedo, vec3f(1e-3)), n, v, to_sun, frame.sun_color.rgb * i.sun_vis, here, behind, mirrored, edge, 1.0);
    c += c * albedo * about.z * obj.uv2.w;
    // The light in the chest shines through the cloth around it.
    c += heart_within(i.world - obj.fade.xyz, v) * obj.fade.w;
    return Surface(c, base.a * obj.tint.a * obj.anim.z);
}

// The portals of a level stand on a card of the level's own making, so the picture has to fill
// the gate: the world beyond ripples slowly, its rim shines and sparkles, and the stones that
// stand in front of the card's edges do the rest of the shaping. `obj.fade`: where the picture is
// on its sheet (left, top, size) and the card's width over its height.
fn portal_card(i: MeshOut) -> Surface {
    let obj = objects[i.object];
    let time = frame.eye.w;
    let part = obj.fade;
    // Across and up the card, from -1 to 1.
    let p = vec2f(i.uv01.x * 2.0 - 1.0, 1.0 - i.uv01.y * 2.0);
    // The picture is square and the gate is not: show the middle of it, as the gate frames it.
    let crop = vec2f(min(part.w, 1.0), min(1.0 / max(part.w, 0.05), 1.0)) * 0.9;
    let swirl = vec2f(sin(time * 1.3 + p.y * 5.0), cos(time * 1.1 + p.x * 4.0 + p.y * 2.0)) * 0.012;
    let at = clamp(vec2f(0.5) + (vec2f(p.x, -p.y) * 0.5 + swirl) * crop, vec2f(0.02), vec2f(0.98));
    let place = textureSampleLevel(tex_diffuse1, samp, part.xy + at * part.z, 0.0).rgb;
    // 0 in the middle, 1 at the edge, a rounded box rather than an oval.
    let q = pow(abs(p), vec2f(4.0));
    let box = pow(q.x + q.y, 0.25);
    let ragged = wisps(p * 3.0 + vec2f(0.0, -time * 0.4)) - 0.5;
    let alpha = smoothstep(0.0, 0.22, 1.0 - box + ragged * 0.1);
    let rim = pow(box, 4.0);
    let sparkle = pow(wisps(p * 14.0 + vec2f(0.0, -time * 0.5)), 6.0) * (0.25 + rim);
    var c = place * max(1.75 + 0.25 * sin(time * 2.0 + p.y * 3.0), 1.0) * obj.glow.x * sqrt(max(luminance(frame.sky_color.rgb), 0.02));
    c *= 1.0 + rim * obj.glow.y * 2.5;
    c += vec3f(sparkle * 0.4 * obj.glow.x);
    return Surface(clamp(c, vec3f(0.0), vec3f(1.0)), alpha);
}

fn portal(i: MeshOut) -> Surface {
    let obj = objects[i.object];
    if obj.fade.z > 0.0 {
        return portal_card(i);
    }
    let time = frame.eye.w;
    let place = textureSampleLevel(tex_diffuse1, samp, i.uv01.zw, 0.0).rgb;
    let p = i.uv01.xy * 2.0 - 1.0;
    let r2 = dot(p, p);
    let around = atan2(p.y, p.x);
    let waves = wisps(vec2f(sqrt(r2) * 2.0 - time * 0.2, around * 2.5 + r2) + 40.0);
    var c = place * max(1.75 + 0.25 * sin(time * 2.0), 1.0) * obj.glow.x * sqrt(max(luminance(frame.sky_color.rgb), 0.02));
    c *= 1.0 + pow(r2, 3.0) * obj.glow.y;
    let alpha = pow(clamp(waves + 1.0 - pow(r2, 1.5), 0.0, 1.0), max(r2 * 25.0, 0.01)) * step(r2, 1.6);
    return Surface(clamp(c, vec3f(0.0), vec3f(1.0)), alpha);
}

fn special(i: MeshOut, front: bool) -> Surface {
    let obj = objects[i.object];
    let time = frame.eye.w;
    let uv = i.uv01.xy;
    switch obj.info.z {
        case KID: {
            return kid(i, front);
        }
        case BEAM: {
            // Two bright threads wind up a soft column that ends in a point at its foot.
            let x = (uv.x - 0.5) * 0.12 * (uv.y + 1.0);
            let turn = uv.y * 10.0 - time * 5.0;
            let thread = 1.0 - smoothstep(0.8, 1.2, abs(x - sin(turn) * 0.05) / (0.0015 * (cos(turn) + 2.5)));
            let dust = wisps(vec2f(x * 60.0, uv.y * 3.0 - time * 1.5)) * (1.0 - sqrt(clamp(abs(uv.x - 0.5) * 2.0, 0.0, 1.0)));
            let d = vec2f(0.5 - uv.x, (0.05 - uv.y) * select(10.0, 0.55, uv.y > 0.05));
            let alpha = i.color.a * max(dust, thread) * max(1.0 - 4.0 * dot(d, d), 0.0);
            return Surface(i.color.rgb * luminance(frame.sky_color.rgb) * 144.0, alpha);
        }
        case FLAME: {
            return flame(i.uv01.zw, uv.y, i.color, obj.glow.rgb, obj.uv.rgb);
        }
        case FLAME_CARD: {
            // As bright as the surroundings ask for, so that it glows by day and by night.
            let beat = fract(f32(i.object) * 0.618);
            let s = flame(i.uv01.zw, uv.y, vec4f(i.color.xyz, beat), obj.glow.rgb, obj.uv.rgb);
            return Surface(s.color * max(frame.post.z, 0.004) * 4.0, s.alpha);
        }
        case AURA: {
            let p = uv * 1.1 + vec2f(0.0, 0.35);
            let wide = p.y * 0.6 + 0.4;
            let t = min(select(dot(p, p) - 0.81, 0.0, wide < 0.0) / max(0.88 * wide, 0.01), 1.0);
            let ring = 1.0 - 4.0 * (t - 0.5) * (t - 0.5);
            let q = uv + vec2f(0.0, 1.0);
            let ray = fract((time * 0.1 + atan2(q.y, q.x)) / 0.0209439509) * 0.0209439509;
            let rays = 0.25 + 0.75 * step(ray, 0.02 / max(length(q), 1e-3));
            let hue = (vec3f(-0.25, -0.5, -0.75) + t * t) * 2.5;
            return Surface(max(1.0 - hue * hue, vec3f(0.0)) * i.color.rgb * 1.75, max(ring, 0.0) * rays * i.color.a * 1.75);
        }
        case PORTAL: {
            return portal(i);
        }
        case TRAIL: {
            let c = i.color * i.color;
            return Surface(c.rgb * 16.0, c.a * max(1.0 - uv.x * uv.x, 0.0));
        }
        default: {
            let t = textureSampleLevel(tex_diffuse1, samp, uv, 0.0);
            let spark = max(t.r, max(t.g, t.b));
            let dim = 0.05 * i.color.a;
            return Surface(vec3f(0.5, 0.1 * spark * spark, 0.0) * spark * 60.0, clamp(spark * 60.0, 0.0, 1.0) * dim);
        }
    }
}

// A `DAZZLECHAM` surface turns into its picture where the fourth coordinates' v (from 0.1 to 0.9)
// is below how far it has turned, frayed by the noise, with a band of colour where it turns. The
// alpha turns too, so a surface whose picture is clear is gone until a script of the game turns it
// back; the band keeps the surface's own alpha.
fn turned(obj: Object, own: vec4f, picture: vec4f, noise: f32, v: f32) -> vec4f {
    var t = 0.0;
    if v >= 0.1 && v <= 0.9 {
        t = smoothstep(0.0, 0.2, clamp(1.2 * clamp(obj.cham.w - v, 0.0, 1.0) - 0.2 * noise, 0.0, 1.0));
    }
    let band = pow(1.0 - 2.0 * abs(t - 0.5), 2.0);
    let surface = mix(own, vec4f(picture.rgb * obj.cham_tex.x, picture.a), t);
    return mix(surface, vec4f(obj.cham.rgb, own.a), band);
}

// The glow of a self-lit surface, as the game's Mesh and DirectionalLighting shaders add it: what is
// brighter than `1 - glow.x` shines by how far it is over, and so do the vertices marked as
// glowing (`glowing`, the square of how much), ten times as strongly.
fn self_glow(obj: Object, albedo: vec3f, glowing: f32) -> vec3f {
    let bright = dot(albedo, vec3f(0.299, 0.587, 0.114));
    let over = bright - 1.0 + obj.glow.x;
    if !((obj.glow.x > 0.0 && over > 0.0) || glowing > 0.0) {
        return vec3f(0.0);
    }
    let own = dot(obj.shine.rgb, obj.shine.rgb) > 0.0 && glowing > 0.0;
    let colour = select(albedo, normalize(obj.shine.rgb), own);
    let used_to = clamp(exp2(textureLoad(adapted, vec2i(0), 0).r), 0.004, 2.5);
    let strength = obj.glow.y + obj.shine.w * used_to;
    return colour * strength * max(10.0 * glowing, over / max(obj.glow.x, 1e-4)) * (1.0 + obj.glow.z);
}

fn shade(baked: MeshOut, front: bool) -> Surface {
    var i = baked;
    let obj = objects[i.object];
    if obj.info.z >= KID {
        return special(i, front);
    }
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
    let picture = spread(textureSample(tex_cham, samp, i.uv01.xy), single, 4u);
    let noise = spread(textureSample(tex_noise, samp, i.uv3), single, 5u);

    var n0 = normalize(i.normal);
    if !front {
        n0 = -n0;
    }
    let left = left_by_casters(i.world, n0);
    i.sun_vis *= left.x;
    i.light0 *= left.y;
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
    var own = vec4f(d1.rgb * d2.rgb, d1.a);
    if (obj.info.y & FLAG_CHAM) != 0u {
        own = turned(obj, own, picture, noise.x, i.uv3.y);
    }
    let albedo = own.rgb * tint.rgb;
    var alpha = own.a * tint.a * obj.anim.z;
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
    // A see-through surface that is clear here adds nothing: the lighting is not worked out.
    if MODE == 2u && alpha < 0.0005 && (obj.info.y & FLAG_READY) == 0u {
        return Surface(vec3f(0.0), 0.0);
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
        let amb = (i.light0.rgb + frame.point_light.rgb * i.light0.w + flame_light(i.world, n) + hearts_light(i.world, n))
            * ambient_term(albedo_s, metal, spec_color, n, v, i.light2, occ, rough) * lt.x;
        color = sun + amb + albedo_s * (PI * emissive * emissive) * frame.post.z;
    }
    if (obj.info.y & FLAG_SELF_LIT) != 0u {
        let mesh = (obj.info.y & FLAG_MESH_GLOW) != 0u;
        color += self_glow(obj, select(albedo, albedo_s, mesh), select(0.0, emissive * emissive, mesh));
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
    let ready = (objects[i.object].info.y & FLAG_READY) != 0u;
    if MODE == 2u {
        let a = clamp(s.alpha, 0.0, 1.0);
        if ready {
            return vec4f(apply_fog(s.color / max(a, 0.01), i.world) * a, a);
        }
        return vec4f(apply_fog(s.color, i.world) * a, a);
    }
    // Additive glow and spirit props.
    var c = select(s.color * s.alpha, s.color, ready);
    if MODE == 5u {
        c = vec3f(0.55, 0.75, 1.0) * luminance(s.color) * 0.6 + c * 0.2;
    }
    return vec4f(c * fog_transmittance(i.world), 0.0);
}
