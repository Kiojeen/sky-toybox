// From the light of a scene to a picture: its exposure and the game's curve. Whoever includes this
// binds the adapted luminance as `lum_tex`.

fn exposed(hdr: vec3f) -> vec3f {
    let avg = clamp(exp2(textureLoad(lum_tex, vec2i(0, 0), 0).r), 0.004, 2.5);
    return max(hdr / avg, vec3f(0.0));
}

// What of the smaller picture goes into the larger.
const GATHER: f32 = 0.4906;

// The bloom of an even picture of this colour, for tiles that do not know their neighbours.
fn still_bloom(x: vec3f) -> vec3f {
    let l = log2(clamp(x, vec3f(1e-6), vec3f(1000.0)));
    var u = exp2(l * 1.9487);
    var share = array<f32, 6>(0.4286, 0.5676, 0.634, 0.672, 0.696, 0.7115);
    var power = 1.9487;
    for (var k = 0; k < 6; k++) {
        power /= 1.1;
        u = mix(exp2(l * power), u * GATHER, share[k]);
    }
    return min(u * GATHER, vec3f(1000.0));
}

fn tonemap_channel(x: f32) -> f32 {
    let white = 1.0;
    let lift = 0.0;
    let curve = max((x * x * 2.4) / (x * (x * (2.35 / white) + 1.2) + 0.1) + lift, 0.0);
    var y = mix(curve, x, clamp(smoothstep(0.1, 0.2, x) + 0.275, 0.0, 1.0) / white);
    // Exponential shoulder above the display cutoff.
    let cutoff = 0.8 * 0.8 * white;
    if y > cutoff {
        y = cutoff + (white - cutoff) * (1.0 - exp((cutoff - y) / (white - cutoff)));
    }
    return y;
}

// A picture's colour for the scene at its exposure and the bloom that lies over it.
fn developed(scene: vec3f, bloom: vec3f) -> vec3f {
    let x = max(scene * frame.post.x + bloom * frame.post.y * vec3f(2.2, 2.0, 1.8), vec3f(0.0)) * frame.misc.x;
    return vec3f(tonemap_channel(x.r), tonemap_channel(x.g), tonemap_channel(x.b));
}
