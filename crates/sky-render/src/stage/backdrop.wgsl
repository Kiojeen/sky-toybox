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
    rim_dir: vec4<f32>,
    rim_color: vec4<f32>,
    bg_top: vec4<f32>,
    bg_bottom: vec4<f32>,
};
@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_bg(@builtin(vertex_index) vid: u32) -> VsOut {
    var p = vec2<f32>(-1.0, -1.0);
    if (vid == 1u) { p = vec2<f32>(3.0, -1.0); }
    else if (vid == 2u) { p = vec2<f32>(-1.0, 3.0); }
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.9999, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_bg(in: VsOut) -> @location(0) vec4<f32> {
    let mode = frame.rim_color.w;
    // sky_top.w / bg_bottom.w place this frame within the whole image (tiled captures).
    let t = clamp(1.0 - (frame.bg_bottom.w + in.uv.y * frame.sky_top.w), 0.0, 1.0);
    if (mode > 2.5) {
        // Transparent: a checkerboard in the viewport (captures skip this pass).
        let cell = vec2<i32>(floor(in.pos.xy / (14.0 * max(frame.rim_dir.w, 0.5))));
        let odd = ((cell.x + cell.y) & 1) == 1;
        return vec4<f32>(vec3<f32>(select(0.20, 0.27, odd)), 1.0);
    }
    if (mode > 1.5) {
        return vec4<f32>(mix(frame.bg_bottom.rgb, frame.bg_top.rgb, t), 1.0);
    }
    if (mode > 0.5) {
        return vec4<f32>(frame.bg_top.rgb, 1.0);
    }
    let low = mix(frame.ground_color.rgb * 0.85, frame.sky_horizon.rgb, smoothstep(0.0, 0.42, t));
    let sky = mix(low, frame.sky_top.rgb, smoothstep(0.35, 1.0, t)) * frame.sun_color.w;
    return vec4<f32>(sky, 1.0);
}
