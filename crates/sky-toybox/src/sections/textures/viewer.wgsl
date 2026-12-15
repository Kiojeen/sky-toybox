// Texture viewer: one full-rect triangle; every fragment maps its screen
// position to a texel of image A (or B when comparing), fetches it with
// textureLoad from the right mip, then applies the view settings.

struct U {
    // Callback rect in framebuffer pixels: min.xy, size.zw.
    rect: vec4<f32>,
    // Texel at the rect centre (x, y), zoom (framebuffer px per texel), mip levels of A.
    view: vec4<f32>,
    // Image A size (w, h), image B size (w, h).
    sizes: vec4<f32>,
    // Channel mask r, g, b, a (1 = shown).
    channels: vec4<f32>,
    // Background colour (display space), checker cell size in px (0 = solid).
    bg: vec4<f32>,
    // Exposure multiplier, gamma, invert, linear (1 = data is linear: encode for display).
    tone: vec4<f32>,
    // Alpha mode (0 straight, 1 premultiplied, 2 ignore), false colour, normal mode (0 off, 1 rebuilt Z, 2 lit),
    // single channel (0 no, 1 as grey, 2 as alpha over white).
    mode: vec4<f32>,
    // Light direction xyz, flip green.
    light: vec4<f32>,
    // Tile 3x3, pixel grid, swipe x in framebuffer px (< 0: off), which image (0 A, 1 B).
    extra: vec4<f32>,
    // Smooth (bilinear) magnification, target is sRGB, mip levels of B, show tile seams.
    extra2: vec4<f32>,
    // Checker shades: light, dark.
    checker: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex_a: texture_2d<f32>;
@group(0) @binding(2) var tex_b: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let c2 = max(c, vec3<f32>(0.0));
    let lo = c2 * 12.92;
    let hi = 1.055 * pow(c2, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c2 <= vec3<f32>(0.0031308));
}

fn turbo(x0: f32) -> vec3<f32> {
    let x = clamp(x0, 0.0, 1.0);
    let r4 = vec4<f32>(0.13572138, 4.61539260, -42.66032258, 132.13108234);
    let g4 = vec4<f32>(0.09140261, 2.19418839, 4.84296658, -14.18503333);
    let b4 = vec4<f32>(0.10667330, 12.64194608, -60.58204836, 110.36276771);
    let r2 = vec2<f32>(-152.94239396, 59.28637943);
    let g2 = vec2<f32>(4.27729857, 2.82956604);
    let b2 = vec2<f32>(-89.90310912, 27.34824973);
    let v4 = vec4<f32>(1.0, x, x * x, x * x * x);
    let v2 = v4.zw * v4.z;
    return clamp(vec3<f32>(dot(v4, r4) + dot(v2, r2), dot(v4, g4) + dot(v2, g2), dot(v4, b4) + dot(v2, b2)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn load_a(p: vec2<i32>, lod: i32) -> vec4<f32> {
    let s = vec2<i32>(textureDimensions(tex_a, lod));
    return textureLoad(tex_a, clamp(p, vec2<i32>(0), s - 1), lod);
}

fn load_b(p: vec2<i32>, lod: i32) -> vec4<f32> {
    let s = vec2<i32>(textureDimensions(tex_b, lod));
    return textureLoad(tex_b, clamp(p, vec2<i32>(0), s - 1), lod);
}

fn fetch(use_b: bool, texel: vec2<f32>, lod: i32, smooth_mag: bool) -> vec4<f32> {
    let scale = f32(1 << u32(lod));
    let t = texel / scale;
    if (smooth_mag && lod == 0) {
        let q = t - 0.5;
        let i = vec2<i32>(floor(q));
        let f = fract(q);
        var c00: vec4<f32>;
        var c10: vec4<f32>;
        var c01: vec4<f32>;
        var c11: vec4<f32>;
        if (use_b) {
            c00 = load_b(i, 0);
            c10 = load_b(i + vec2<i32>(1, 0), 0);
            c01 = load_b(i + vec2<i32>(0, 1), 0);
            c11 = load_b(i + vec2<i32>(1, 1), 0);
        } else {
            c00 = load_a(i, 0);
            c10 = load_a(i + vec2<i32>(1, 0), 0);
            c01 = load_a(i + vec2<i32>(0, 1), 0);
            c11 = load_a(i + vec2<i32>(1, 1), 0);
        }
        return mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
    }
    let p = vec2<i32>(floor(t));
    if (use_b) {
        return load_b(p, lod);
    }
    return load_a(p, lod);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = frag.xy;
    let local = p - (u.rect.xy + u.rect.zw * 0.5);
    let zoom = max(u.view.z, 1e-6);
    let texel_a = u.view.xy + local / zoom;
    let size_a = max(u.sizes.xy, vec2<f32>(1.0));
    let size_b = max(u.sizes.zw, vec2<f32>(1.0));

    var use_b = u.extra.w > 0.5;
    if (u.extra.z >= 0.0 && p.x >= u.extra.z) {
        use_b = true;
    }
    var size = size_a;
    var levels = u.view.w;
    if (use_b) {
        size = size_b;
        levels = u.extra2.z;
    }
    // Both images share UV space so different sizes line up.
    var uv = texel_a / size_a;

    // Background: checker or solid.
    var bg = u.bg.rgb;
    if (u.bg.w > 0.5) {
        let cell = vec2<i32>(floor((p - u.rect.xy) / u.bg.w));
        let odd = ((cell.x + cell.y) & 1) == 1;
        bg = select(vec3<f32>(u.checker.x), vec3<f32>(u.checker.y), odd);
    }

    let tile = u.extra.x > 0.5;
    var inside = all(uv >= vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0));
    if (tile) {
        inside = all(uv >= vec2<f32>(-1.0)) && all(uv < vec2<f32>(2.0));
        uv = fract(uv);
    }
    if (!inside) {
        // Outside the image: the viewport's own dark backdrop.
        var out_c = vec3<f32>(0.035, 0.04, 0.05);
        if (u.extra2.y > 0.5) {
            out_c = srgb_to_linear(out_c);
        }
        return vec4<f32>(out_c, 1.0);
    }
    let texel = uv * size;

    // Mip for minification: one texel per screen pixel or more.
    var texel_zoom = zoom;
    if (use_b) {
        texel_zoom = zoom * size_a.x / size.x;
    }
    let lod = clamp(i32(floor(log2(max(1.0 / texel_zoom, 1.0)))), 0, i32(max(levels, 1.0)) - 1);
    var c = fetch(use_b, texel, lod, u.extra2.x > 0.5 && texel_zoom > 1.0);

    // One-channel data: grey, or white with the value as alpha (UI masks).
    if (u.mode.w > 1.5) {
        c = vec4<f32>(1.0, 1.0, 1.0, c.r);
    } else if (u.mode.w > 0.5) {
        c = vec4<f32>(c.r, c.r, c.r, 1.0);
    }

    // Normal maps: rebuild Z from XY, or light them.
    let nmode = i32(u.mode.z + 0.5);
    if (nmode > 0) {
        var n = c.xy * 2.0 - 1.0;
        if (u.light.w > 0.5) {
            n.y = -n.y;
        }
        let z = sqrt(max(1.0 - dot(n, n), 0.0));
        let nn = normalize(vec3<f32>(n, z));
        if (nmode == 1) {
            c = vec4<f32>(nn * 0.5 + 0.5, 1.0);
        } else {
            let l = normalize(u.light.xyz);
            let d = max(dot(nn, l), 0.0);
            let h = normalize(l + vec3<f32>(0.0, 0.0, 1.0));
            let s = pow(max(dot(nn, h), 0.0), 40.0) * 0.25;
            let v = 0.12 + 0.88 * d + s;
            c = vec4<f32>(vec3<f32>(v), 1.0);
        }
    }

    // Channel isolation.
    let m = u.channels;
    let count = m.r + m.g + m.b + m.a;
    var single = false;
    var value = 0.0;
    if (count < 1.5) {
        single = true;
        value = dot(c, m);
        c = vec4<f32>(value, value, value, 1.0);
    } else {
        c = vec4<f32>(c.rgb * m.rgb, select(1.0, c.a, m.a > 0.5));
    }

    if (u.tone.z > 0.5) {
        c = vec4<f32>(1.0 - c.rgb, c.a);
        value = 1.0 - value;
    }

    // Tone: work in linear light, then back to display.
    var rgb: vec3<f32>;
    if (single && u.mode.y > 0.5) {
        let v = pow(max(value * u.tone.x, 0.0), 1.0 / max(u.tone.y, 0.01));
        rgb = turbo(v);
    } else {
        var lin = c.rgb;
        if (u.tone.w < 0.5) {
            lin = srgb_to_linear(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
        }
        lin = pow(max(lin * u.tone.x, vec3<f32>(0.0)), vec3<f32>(1.0 / max(u.tone.y, 0.01)));
        rgb = linear_to_srgb(lin);
    }

    // Alpha over the background.
    let a = clamp(c.a, 0.0, 1.0);
    let amode = i32(u.mode.x + 0.5);
    if (amode == 0) {
        rgb = rgb * a + bg * (1.0 - a);
    } else if (amode == 1) {
        rgb = rgb + bg * (1.0 - a);
    }

    // Pixel grid at high zoom.
    if (u.extra.y > 0.5 && texel_zoom >= 8.0) {
        let f = fract(texel);
        let edge = min(f.x, f.y) * texel_zoom;
        if (edge < 1.0) {
            let lum = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
            rgb = select(rgb * 0.55, rgb * 0.6 + 0.4, lum < 0.3);
        }
    }
    // Tile seams.
    if (tile && u.extra2.w > 0.5) {
        let g = texel_a / size_a;
        let fx = abs(g - round(g)) * size_a * zoom;
        if (min(fx.x, fx.y) < 1.0) {
            rgb = mix(rgb, vec3<f32>(1.0, 0.75, 0.2), 0.6);
        }
    }
    // Swipe divider.
    if (u.extra.z >= 0.0 && abs(p.x - u.extra.z) < 1.0) {
        rgb = vec3<f32>(1.0);
    }
    if (u.extra2.y > 0.5) {
        rgb = srgb_to_linear(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    return vec4<f32>(rgb, 1.0);
}
