// Puts clouds that were traced for one pixel in four into the picture: the third pass of a live
// view, see `clouds.wgsl`. A cloud is a surface with a place of its own, so each pixel takes the
// colour and the distance of the traced pixels around it that lie on the same cloud, and what is
// solid still hides it pixel by pixel.

@group(2) @binding(0) var traced: texture_2d<f32>;

struct CloudOut {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

// Traced pixels whose distances differ by more than this share lie on different clouds.
const SAME: f32 = 0.08;

@fragment
fn fs_join(i: FsOut) -> CloudOut {
    let at = (floor(i.clip.xy) - cloud.trace.xy) * 0.5;
    let base = floor(at);
    let f = at - base;
    let last = vec2i(textureDimensions(traced)) - 1;
    var around: array<vec4f, 4>;
    var weights: array<f32, 4>;
    var known = 0.0;
    var hit = 0.0;
    var best = 0.0;
    var near = 0.0;
    for (var k = 0; k < 4; k++) {
        let step = vec2f(f32(k & 1), f32(k >> 1));
        let s = textureLoad(traced, clamp(vec2i(base + step), vec2i(0), last), 0);
        let part = mix(vec2f(1.0) - f, f, step);
        let w = part.x * part.y;
        around[k] = s;
        weights[k] = w;
        // Below zero: nobody looked, since something solid is in front there.
        known += select(0.0, w, s.a >= 0.0);
        if s.a > 0.0 {
            hit += w;
            if w > best {
                best = w;
                near = s.a;
            }
        }
    }
    if hit <= 0.0 || hit < 0.499 * known {
        discard;
    }
    var sum = vec4f(0.0);
    var share = 0.0;
    for (var k = 0; k < 4; k++) {
        let s = around[k];
        if s.a > 0.0 && abs(s.a - near) <= SAME * near {
            sum += s * weights[k];
            share += weights[k];
        }
    }
    sum /= share;
    var o: CloudOut;
    o.color = vec4f(sum.rgb, 1.0);
    let clip = frame.view_proj * vec4f(frame.eye.xyz + view_dir(i.uv) * sum.a, 1.0);
    o.depth = clip.z / clip.w;
    return o;
}
