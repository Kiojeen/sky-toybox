// Volumetric clouds: a port of Sky.exe's CloudFluffyUndulate fragment shader.
// The cloud surface is sphere-traced through a signed distance field. Each
// sample point is lifted by the undulation wave (u_cloudUndulationScale) and
// the distance is eroded by wind-scrolled 3D noise, which is what makes the
// clouds boil and drift like steam. Lighting uses the baked cloud light plus
// five distance samples towards the sun, with the game's constants.
//
// This part is the cloud itself, shared by the two passes over it: `cloud_reach.wgsl` finds
// where the rays of a tile of pixels may first touch it, `clouds.wgsl` draws it from there.

// How far from the surface a ray counts as touching a cloud, per unit of distance: about three
// pixels of a picture 720 high. The same at every size, so clouds are as big in a large export or
// a tile of one as in a small view.
const CLOUD_CONE: f32 = 3.0 / 720.0;

struct CloudParams {
    origin: vec4f,  // xyz = world position of voxel (0,0,0), w = voxel size
    size: vec4f,    // xyz = world size of the grid, w = lighting voxel size
    wind: vec4f,    // xyz = noise scroll offset (u_cloudWindScrollSpace), w = noise strength (u_cloudWindMoveNoise.w)
    mat: vec4f,     // rgb = cloud colour (u_cloudMat), w = sun-shadow density
    trace: vec4f,   // xy = which pixel of each two by two is traced in this frame, when not all are
};

@group(1) @binding(0) var sdf_tex: texture_3d<f32>;
@group(1) @binding(1) var noise_tex: texture_3d<f32>;
@group(1) @binding(2) var light0_tex: texture_3d<f32>;
@group(1) @binding(3) var light1_tex: texture_3d<f32>;
@group(1) @binding(4) var clamp_samp: sampler;
@group(1) @binding(5) var repeat_samp: sampler;
@group(1) @binding(6) var<uniform> cloud: CloudParams;

struct FsOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> FsOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    var o: FsOut;
    o.clip = vec4f(p * 2.0 - vec2f(1.0), 0.0, 1.0);
    o.uv = vec2f(p.x, 1.0 - p.y);
    return o;
}

// u_sineLUT is a table of sin(2 pi u); the shader indexes it with radians / 2 pi.
fn sine_lut(a: vec2f) -> vec2f {
    return vec2f(sin(a.x), sin(a.y)) * 0.5 + vec2f(0.5);
}

fn noise(p: vec3f) -> f32 {
    return textureSampleLevel(noise_tex, repeat_samp, p, 0.0).x;
}

// The game's undulation: two sine-table lookups driven by time and position.
fn undulation_waves(p: vec3f) -> vec4f {
    let t = frame.eye.w;
    let a = sine_lut(vec2f(0.09325 * t + 0.13 * (0.2 * p.x + p.y), 0.1865 * t + 0.065 * (0.2 * p.y - p.z)));
    let b = sine_lut(vec2f(0.373 * t + 0.0325 * (0.2 * p.z - p.x), 1.352 * t + p.y * 0.2));
    return vec4f(a, b);
}

// Distance to the eroded, undulating cloud surface (CloudFluffyUndulate's map()).
fn cloud_distance(p_in: vec3f) -> f32 {
    let u = frame.misc.z;
    let w = undulation_waves(p_in);
    var p = p_in;
    p.y = p.y + u * ((0.25 * w.x + 0.5 * w.y + w.z) - 1.0) * 2.0;
    let g = (p - cloud.origin.xyz) / cloud.size.xyz + 0.5 * cloud.origin.w / cloud.size.xyz;
    if any(g < vec3f(0.0)) || any(g > vec3f(1.0)) {
        return 4.0 * cloud.origin.w;
    }
    let d = textureSampleLevel(sdf_tex, clamp_samp, g, 0.0).x;
    // Erosion: - strength * noise((p - wind) * 0.5 / 64 * 6) - 0.3 * undulation * wave.
    let n = noise((p - cloud.wind.xyz) * 0.046875);
    return d - cloud.wind.w * n - 0.3 * u * w.w;
}

fn view_dir(uv: vec2f) -> vec3f {
    let h = frame.inv_view_proj * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0);
    return normalize(h.xyz / h.w);
}

// Where a ray from the eye is inside the volume's box: from x to y, empty when x >= y.
fn cloud_span(rd: vec3f) -> vec2f {
    let lo = cloud.origin.xyz - vec3f(cloud.origin.w);
    let hi = lo + cloud.size.xyz + vec3f(cloud.origin.w);
    let inv = 1.0 / rd;
    let t0 = (lo - frame.eye.xyz) * inv;
    let t1 = (hi - frame.eye.xyz) * inv;
    return vec2f(
        max(max(min(t0.x, t1.x), min(t0.y, t1.y)), max(min(t0.z, t1.z), 0.0)),
        min(min(max(t0.x, t1.x), max(t0.y, t1.y)), max(t0.z, t1.z)),
    );
}
