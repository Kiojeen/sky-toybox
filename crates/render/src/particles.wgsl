struct FrameUniforms {
    view_proj: mat4x4<f32>,
    eye_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    ground_color: vec4<f32>,
    style_params: vec4<f32>,
    point_light_pos: vec4<f32>,
    point_light_color: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(1) @binding(0)
var tex_atlas: texture_2d<f32>;
@group(1) @binding(1)
var tex_sampler: sampler;

struct ParticleIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct ParticleOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_particle(in: ParticleIn) -> ParticleOut {
    var out: ParticleOut;
    out.clip_pos = frame.view_proj * vec4<f32>(in.pos, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_particle(in: ParticleOut) -> @location(0) vec4<f32> {
    let tex = textureSample(tex_atlas, tex_sampler, in.uv);
    let lum = max(tex.a, dot(tex.rgb, vec3<f32>(0.299, 0.587, 0.114)));
    // The game's particle pictures keep their shape in the alpha and are black in the colour, and
    // the colour of a particle is the one it is given; multiplying them would paint it black.
    let col = in.color.rgb;
    let alpha = clamp(tex.a * in.color.a, 0.0, 1.0);
    if (lum < 0.01 || alpha < 0.01) {
        discard;
    }
    return vec4<f32>(col, alpha);
}
