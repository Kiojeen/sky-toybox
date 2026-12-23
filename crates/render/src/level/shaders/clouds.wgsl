// Draws the clouds: the second of two passes, see `cloud_field.wgsl`. A live view traces one pixel
// in four, another one in each frame, and `cloud_join.wgsl` makes the picture of them.

const CLOUD_TILE: i32 = 8;

@group(2) @binding(0) var reach_tex: texture_2d<f32>;

struct CloudOut {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

// Colour and distance of the cloud seen through a pixel; the distance is 0 where there is none and
// -1 where something solid in front made looking for one needless. `px` is the middle of the pixel.
fn trace(px: vec2f) -> vec4f {
    // Where the first pass says this tile's rays may meet a cloud, and where they end.
    let tile = min(vec2i(px) / CLOUD_TILE, vec2i(textureDimensions(reach_tex)) - 1);
    let reach = textureLoad(reach_tex, tile, 0).xy;
    if reach.x >= reach.y {
        return vec4f(0.0, 0.0, 0.0, min(reach.y, 0.0));
    }
    let rd = view_dir(px * frame.viewport.zw);
    let ro = frame.eye.xyz;
    let tmax = reach.y;
    // Sphere trace; the hit tolerance grows with distance like a cone.
    let cone = CLOUD_CONE;
    let inside = reach.x < 0.0;
    let jitter = hash13(vec3f(px, frame.eye.w)) * 0.25;
    var t = select(reach.x - jitter, -1.0 - reach.x + jitter, inside);
    if inside {
        // A camera inside a cloud sees out of it (the game keeps the player out
        // of clouds; a free camera should not be blinded by one).
        for (var s = 0; s < 64; s++) {
            let d = cloud_distance(ro + rd * t);
            // Clear of the cloud by more than the trace below takes for a hit.
            if d > 2.0 * max(t * cone, 0.02) || t > tmax {
                break;
            }
            t += max(-d, 0.5);
        }
    }
    var hit = false;
    for (var s = 0; s < 160; s++) {
        if t > tmax {
            break;
        }
        let d = cloud_distance(ro + rd * t);
        if d <= max(t * cone, 0.02) {
            hit = true;
            break;
        }
        t += max(d, 0.05);
    }
    if !hit {
        return vec4f(0.0);
    }
    let p = ro + rd * t;

    // Baked cloud light at the hit (v_light0 / v_light1 encoding).
    let lg = (p - cloud.origin.xyz) / (cloud.size.w * vec3f(textureDimensions(light0_tex))) + 0.5 / vec3f(textureDimensions(light0_tex));
    let l0 = textureSampleLevel(light0_tex, clamp_samp, lg, 0.0);
    let l1 = textureSampleLevel(light1_tex, clamp_samp, lg, 0.0);
    let irr = (l0.rgb * l0.rgb) / max(l0.a, 1e-4);
    let sun_mix = l1.x;
    let sun_vis = l1.y * l1.y;
    let point = l1.w * exp2(255.0 * l1.z - 128.0);

    // Five distance samples towards the sun.
    let to_sun = -frame.sun_dir.xyz;
    let d1 = cloud_distance(p + to_sun * 0.3125);
    let d2 = cloud_distance(p + to_sun * 0.625);
    let d3 = cloud_distance(p + to_sun * 1.25);
    let d4 = cloud_distance(p + to_sun * 2.5);
    let d5 = cloud_distance(p + to_sun * 5.0);
    let k = abs(cloud.mat.w);
    let occ_sum = k * (max(0.05 - 0.35 * d1, 0.0) + max(0.05 - 0.7 * d2, 0.0) + max(0.05 - 0.7 * d3, 0.0)
        + max(0.05 - 0.7 * d4, 0.0) + max(0.05 - 0.7 * d5, 0.0));
    let shadow = exp2(-2.75 * sqrt(occ_sum));

    let q = p - cloud.wind.xyz;
    let mixf = pow(max(sun_mix, 1e-4), 1.0 + (noise(q * 1.845 * 0.09375) - 0.5) / (t * 0.03 + 1.5));
    let ambient = irr * mix(frame.sky_color.rgb, frame.sun_color.rgb, mixf) + frame.point_light.rgb * point;
    let detail = 0.5 * noise(q * 0.5 * 0.09375) + 0.5;
    let wisp = exp2(-0.65 * (cloud.wind.w * noise(q * 0.2345 * 0.09375) * 2.0 + 3.0));
    let inner = 5.0 * exp2(-3.0 * (1.0 + wisp) * detail);
    let lit = sun_vis * shadow;
    let g = mix(0.2, 0.005, lit);
    // Forward-scattering phase towards the sun.
    let phase = 5.0 * ((g / (g - (dot(rd, to_sun) - 1.0))) / (g * log(2.0 / g + 1.0))) * shadow;
    let sun = frame.sun_color.rgb;
    let body = ambient * mix(0.75, detail, 0.8 * sun_vis + 0.2) * (vec3f(1.5 * wisp * inner + 1.0) + sun * (0.5 * mixf * shadow))
        + sun * sun_vis * (shadow * inner + (0.5 * sun_vis + 0.5) * phase);
    let glow = (25.0 / max(4.0, t)) * (sun * (lit * phase) + ambient * (2.0 * wisp * wisp));
    let color = glow + cloud.mat.rgb * body;

    return vec4f(color, t);
}

// Every pixel, for pictures that are kept.
@fragment
fn fs_clouds(i: FsOut) -> CloudOut {
    let c = trace(i.clip.xy);
    if c.a <= 0.0 {
        discard;
    }
    var o: CloudOut;
    o.color = vec4f(c.rgb, 1.0);
    let clip = frame.view_proj * vec4f(frame.eye.xyz + view_dir(i.uv) * c.a, 1.0);
    o.depth = clip.z / clip.w;
    return o;
}

// One pixel of each two by two, into a picture half as wide and high.
@fragment
fn fs_quarter(i: FsOut) -> @location(0) vec4f {
    return trace(floor(i.clip.xy) * 2.0 + cloud.trace.xy + 0.5);
}
