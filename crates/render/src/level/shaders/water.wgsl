// Water surfaces and the open ocean: ports of the game's OceanMesh shader and,
// for ooze (the Golden Wasteland's dark water), OceanDarkMesh.
//
// Reflections are the game's: the probe direction (the sky stands in for the
// probe cube), then a five-step march along the reflected ray against the
// previous frame's depth and colour. Left out, because they need data only
// the running game has: the avatar's ripple simulation, point lights, the
// "blue tear" glow and the small vertex swell within 40 m of the camera. `u_specScale` is never
// set for these draws in Sky.exe, so the broad specular term is zero and the
// sun shows up through the sharp sun-disc reflection only.

@group(1) @binding(0) var ocean_normal: texture_2d<f32>; // OceanNormal (Ocean1_N)
@group(2) @binding(0) var prev_color: texture_2d<f32>;   // last frame, before tonemapping
@group(2) @binding(1) var prev_depth: texture_2d<f32>;   // last frame's depth (reverse Z)
@group(2) @binding(2) var prev_samp: sampler;

struct WaterOut {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(flat) corner: vec3f,
    @location(1) ooze: f32,
    @location(2) @interpolate(flat) up: vec3f,
};

@vertex
fn vs_main(@location(0) position: vec3f, @location(1) ooze: f32, @location(2) up: vec3f) -> WaterOut {
    var o: WaterOut;
    o.clip = frame.view_proj * vec4f(position, 1.0);
    o.corner = position;
    o.up = up;
    o.ooze = ooze;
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

// Screen position (uv), depth and w of a world point in the previous frame.
fn prev_project(p: vec3f) -> vec4f {
    let c = frame.prev_view_proj * vec4f(p - frame.eye.xyz + frame.taa.xyz, 1.0);
    return vec4f(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5, c.z / c.w, c.w);
}

// OceanMesh's screen-space reflection: points 1000, 100, 10, 1 and 0.1 m
// along the ray; where the scene lies in front of a point (but behind the
// water) that pixel is reflected, nearer points winning, faded at the edges.
fn screen_reflection(world: vec3f, r: vec3f, base: vec3f) -> vec3f {
    var color = base;
    if frame.misc.w < 0.5 {
        return color;
    }
    let own = prev_project(world);
    let size = vec2f(textureDimensions(prev_depth));
    var dist = 1000.0;
    for (var k = 0; k < 5; k++) {
        let s = prev_project(world + r * dist);
        dist *= 0.1;
        if s.w <= 0.0 || any(s.xy < vec2f(0.0)) || any(s.xy > vec2f(1.0)) {
            continue;
        }
        let d = textureLoad(prev_depth, vec2i(min(s.xy * size, size - 1.0)), 0).x;
        if d > s.z && d < own.z {
            let fade = clamp(4.0 * min(min(s.x, s.y), 1.0 - max(s.x, s.y)), 0.0, 1.0);
            color = mix(color, textureSampleLevel(prev_color, prev_samp, s.xy, 0.0).rgb, fade);
        }
    }
    return color;
}

// Where the surface is at a pixel. The sea is two triangles of 10 km: a graphics card blends
// their corners in steps of several centimetres, which reflections show as blocks on the water.
// The pixel's own ray meets the plane exactly.
fn surface(i: WaterOut) -> vec3f {
    let at = i.clip.xy * frame.viewport.zw;
    let far = frame.inv_view_proj * vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 1.0, 1.0);
    let ray = normalize(far.xyz / far.w);
    let slope = dot(ray, i.up);
    let off = dot(i.corner - frame.eye.xyz, i.up) / select(slope, 1e-5, abs(slope) < 1e-5);
    return frame.eye.xyz + ray * clamp(off, 0.0, 2e4);
}

@fragment
fn fs_main(i: WaterOut) -> @location(0) vec4f {
    let world = surface(i);
    let v = normalize(frame.eye.xyz - world);
    let t = frame.eye.w;
    let p = world.xz;

    // Three scales of the ripple normal map, scrolling at their own speeds.
    let ripple = (textureSample(ocean_normal, samp, p * (77.0 / 2048.0) + fract(SCROLL0 * t)).xy
        + textureSample(ocean_normal, samp, p * (296.0 / 512.0) + fract(SCROLL1 * t)).xy
        + textureSample(ocean_normal, samp, p * (104.0 / 1024.0) + fract(SCROLL2 * t)).xy) / 3.0 - vec2f(0.5);

    // v_earthnorm and v_norm: the surface normal leaned onto the curved earth.
    let earth_up = normalize(world - frame.earth.xyz);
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

    // v_waterTint = u_averageSkyColor * u_averageProbeColor.w * 0.001.
    let water_tint = frame.sky_color.rgb * frame.post.z * 0.001;
    let body = frame.sun_color.rgb * (max(dot(earth_up, to_sun) + 0.5, 0.0) * 0.6666667) * water_tint;

    let reflectance = mix(0.01, 0.6, pow(clamp(1.0 - dot(v, n), 0.0, 1.0), 3.0));
    if i.ooze > 0.5 {
        // OceanDarkMesh: no screen reflections, half the probe, a hundredth of
        // the body colour, and an oily thin-film shimmer that fades with
        // distance (wavelengths 700, 550 and 400 nm over a noise thickness).
        let refl = probe(r) * 0.5 + sun_glint;
        let dist = length(frame.eye.xyz - world);
        let film_uv = (world.xz + n.xz) * 0.1 + ripple * 0.02;
        let thickness = max(value_noise(vec3f(film_uv * 4.0, 0.0)) * 500.0 - 200.0, 0.0);
        let film = sin(vec3f(1.0 / 700.0, 1.0 / 550.0, 1.0 / 400.0) * (6.2831853 * thickness) / max(dot(geo, v), 0.05));
        let oily = max(refl / max(dist, 1.0) * film + refl, vec3f(0.0));
        return vec4f(mix(body * 0.01, oily, vec3f(reflectance)), 1.0);
    }
    let reflected = screen_reflection(world, r, probe(r));
    let color = mix(body, reflected + sun_glint, vec3f(reflectance));
    return vec4f(color, 1.0);
}
