// A kid or a prop that stands in a level takes its light: sun, baked light, flames, haze, exposure.
// Goes between the level renderer's `common.wgsl` and `avatar.wgsl`.

struct Place {
    to_level: mat4x4f, // from the studio to the level's metres
    sky: vec4f,    // rgb = baked light in shares of the sky's colour, w = how much of the sun gets here
    sun: vec4f,    // rgb = baked light in shares of the sun's colour, w = strength of the lamps
    side: vec4f,   // xyz = where most of the light comes from, w = 1 in a level, 0 in the studio
    ground: vec4f, // colour of the ground
    rig: vec4f,    // the user's own say: x = sun, y = light around, z = edges
    tint: vec4f,   // and the colour of the sun
    heart: vec4f,  // xyz = where a kid's heart is, in the level's metres, w = 1 for a kid
};

@group(2) @binding(0) var<uniform> frame: Frame;
@group(2) @binding(1) var lum_tex: texture_2d<f32>;
@group(2) @binding(2) var<uniform> place: Place;

fn in_level() -> bool {
    return place.side.w > 0.5;
}

fn level_sun() -> vec3f {
    return frame.sun_color.rgb * place.tint.rgb * (place.sky.w * place.rig.x);
}

// The light from all sides that a floor here gets.
fn level_around() -> vec3f {
    return (place.sky.rgb * frame.sky_color.rgb + place.sun.rgb * frame.sun_color.rgb + frame.point_light.rgb * place.sun.w) * place.rig.y;
}

// What comes from direction `d`: the baked light from where it mostly comes, and from the other side
// what the ground throws back. (The game asks a small picture of the surroundings.)
fn light_from(d: vec3f, sharp: f32) -> vec3f {
    let above = level_around();
    let below = place.ground.rgb * (above + level_sun() * max(-frame.sun_dir.y, 0.0));
    let side = dot(d, normalize(place.side.xyz + vec3f(0.0, 0.35, 0.0)));
    return mix(below, above, smoothstep(-sharp, sharp, side));
}

// The skin, hair and cloth of a kid. `open` is how open the place on the body is, 0 to 1.
fn level_kid(albedo: vec3f, rough_in: f32, metal: f32, glow: f32, open: f32, n: vec3f, v: vec3f, p: vec3f, to_sun: vec3f, edge: f32) -> vec3f {
    // The game works out per corner how much sun and sky get there and how thick the body is;
    // the files only have one number for all of it. These ranges, and PROBE, were set by holding
    // pictures against the game's.
    let shut = -4.0 * log2(vec3f(mix(0.9, 0.96, open), mix(0.8, 0.95, open), mix(0.6, 0.8, open)));
    let rough = clamp(rough_in, 0.05, 1.0);
    let here = light_from(n, 1.0) + flame_light(p, n);
    let behind = light_from(normalize(-v - 0.25 * n), 1.0);
    let mirrored = light_from(reflect(-v, n), mix(0.3, 1.0, rough));
    let c = kid_look(albedo, rough, metal, shut, 1.0 / (albedo + 0.12), n, v, to_sun, level_sun(), here, behind, mirrored, edge, place.rig.z);
    return c + c * glow * albedo + heart_within(p - place.heart.xyz, v) * place.heart.w;
}

fn level_prop(albedo: vec3f, open: f32, n: vec3f, p: vec3f, to_sun: vec3f) -> vec3f {
    let left = left_by_casters(p, n);
    return albedo * (level_sun() * (left.x * max(dot(n, to_sun), 0.0)) + (light_from(n, 1.0) + flame_light(p, n) + hearts_light(p, n)) * (open * left.y));
}

// What the studio's lights are in a drawing style, whose colours lie between 0 and 1 and want a
// light of about 1: the level's in hue and proportion, and dimmer where the level's picture is dark.
struct Lights {
    key: vec3f,
    top: vec3f,
    horizon: vec3f,
    ground: vec3f,
};

fn level_lights() -> Lights {
    let sun = level_sun();
    let above = level_around();
    let all = above + sun * 0.6;
    let card = exposed(0.22 * all);
    let seen = sqrt(luminance(developed(card, still_bloom(card))));
    let gain = 1.25 * clamp(seen / 0.5, 0.3, 1.3) / max(luminance(all), 1e-6);
    var o: Lights;
    o.key = min(sun * gain, vec3f(1.6));
    o.top = min(above * gain, vec3f(1.6));
    o.horizon = min(light_from(vec3f(1.0, 0.0, 0.0), 1.0) * gain, vec3f(1.6));
    o.ground = min(light_from(vec3f(0.0, -1.0, 0.0), 1.0) * gain, vec3f(1.6));
    return o;
}

// The level's picture of this light, as the screen takes it.
fn level_picture(scene: vec3f) -> vec3f {
    let x = exposed(scene);
    let c = clamp(developed(x, still_bloom(x)), vec3f(0.0), vec3f(1.0));
    return select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308));
}
