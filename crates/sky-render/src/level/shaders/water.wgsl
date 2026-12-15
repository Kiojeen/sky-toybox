// Water surfaces and the open ocean: a port of the game's OceanMesh shader.
//
// Left out, because they need data only the running game has: the reflection
// probe cube (the sky stands in for it), screen-space reflections of the
// scene, the avatar's ripple simulation, point lights, the "blue tear" glow
// and the small vertex swell within 40 m of the camera. `u_specScale` is never
// set for these draws in Sky.exe, so the broad specular term is zero and the
// sun shows up through the sharp sun-disc reflection only.

@group(1) @binding(0) var ocean_normal: texture_2d<f32>; // OceanNormal (Ocean1_N)

struct WaterOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
};

@vertex
fn vs_main(@location(0) position: vec3f) -> WaterOut {
    var o: WaterOut;
    o.clip = frame.view_proj * vec4f(position, 1.0);
    o.world = position;
    return o;
}

// u_windScroll0..2 advance by these many texture repeats per second
// (Sky.exe, with no wind; u_rippleSpeedScale = 1, u_rippleAngle = 0).
const SCROLL0: vec2f = vec2f(0.0150391, 0.0);
const SCROLL1: vec2f = vec2f(-0.0288013, -0.0501275);
const SCROLL2: vec2f = vec2f(-0.0101747, 0.0175805);

// What the reflection probe would hold in that direction: the sky.
fn probe(dir: vec3f) -> vec3f {
    return atmosphere(dir, 1.0e7).inscatter;
}

@fragment
fn fs_main(i: WaterOut) -> @location(0) vec4f {
    let v = normalize(frame.eye.xyz - i.world);
    let t = frame.eye.w;
    let p = i.world.xz;

    // Three scales of the ripple normal map, scrolling at their own speeds.
    let ripple = (textureSample(ocean_normal, samp, p * (77.0 / 2048.0) + fract(SCROLL0 * t)).xy
        + textureSample(ocean_normal, samp, p * (296.0 / 512.0) + fract(SCROLL1 * t)).xy
        + textureSample(ocean_normal, samp, p * (104.0 / 1024.0) + fract(SCROLL2 * t)).xy) / 3.0 - vec2f(0.5);

    // v_earthnorm and v_norm: the surface normal leaned onto the curved earth.
    let earth_up = normalize(i.world - frame.earth.xyz);
    let geo = normalize(normalize(vec3f(0.0, 3.0, 0.0) + earth_up) + earth_up);
    let n = normalize(vec3f(geo.x + ripple.x, geo.y, geo.z + ripple.y));

    var r = reflect(-v, n);
    r.y = abs(r.y);
    let s = frame.sun_dir.xyz;   // u_sunDir: the direction sunlight travels
    let to_sun = -s;
    let c = dot(s, v);

    // Sun disc seen in the water.
    let size = frame.sun.x;
    let intensity = frame.sun.y;
    let access = frame.sun.z;
    let disc = frame.sun.w;
    let edge = disc * clamp(0.999 - 0.99 * (1.0 - c * c * c), 0.0, 1.0);
    let sun_glint = frame.sun_color.rgb
        * ((50.0 - 40.0 * pow(1.0 - abs(s.y), 4.0)) * intensity)
        * (pow(smoothstep(edge, disc, dot(to_sun, r)), c * 70.0 + 100.0) * size)
        * access; // / u_oceanBlendPow (1 outside the Golden Wasteland)

    // v_waterTint = u_averageSkyColor * u_averageProbeColor.w * 0.001; the
    // probe's average luminance is taken from the average sky colour.
    let water_tint = frame.sky_color.rgb * luminance(frame.sky_color.rgb) * 0.001;
    let body = frame.sun_color.rgb * (max(dot(earth_up, to_sun) + 0.5, 0.0) * 0.6666667) * water_tint;

    let reflectance = mix(0.01, 0.6, pow(clamp(1.0 - dot(v, n), 0.0, 1.0), 3.0));
    let color = mix(body, probe(r) + sun_glint, vec3f(reflectance));
    return vec4f(color, 1.0);
}
