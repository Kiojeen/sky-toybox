# The picture, made in the compositor.
#
# What needs neighbouring pixels: ink lines from the depth, halftones, paint, paper, glow and
# grading. `fs` is the place in the picture in 1/1000s of its height, from the top left.

CP = 'CompositorNodeTree'
PAPER = (0.955, 0.935, 0.885)
INK = (0.03, 0.03, 0.05)
NOISE = {}


def vnoise(p):
    nd = use(NOISE['value'], P=p)
    return V(nd.outputs[0])


def fbm(p):
    nd = use(NOISE['cloudy'], P=p)
    return V(nd.outputs[0])


def build_noise():
    with Group(CP, 'Noise', [('P', 'v', (0.0, 0.0, 0.0))], [('Value', 'f')], 'Soft random patches') as g:
        p = g['P'] * (1.0, 1.0, 0.0)
        i, f = floor(p), fract(p)
        u = f * f * (3.0 - 2.0 * f)
        a, b, c, d = (white(i + val(o))[0] for o in ((0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0)))
        g['Value'] = mix(mix(a, b, u.x), mix(c, d, u.x), u.y)
    NOISE['value'] = g
    with Group(CP, 'Cloudy Noise', [('P', 'v', (0.0, 0.0, 0.0))], [('Value', 'f')], 'Three sizes of soft patches') as g:
        p = g['P'] * (1.0, 1.0, 0.0)
        g['Value'] = (vnoise(p) * 0.5 + vnoise(p * 2.03 + vec2(5.2, 1.3)) * 0.25 + vnoise(p * 4.07 + vec2(1.7, 9.2)) * 0.125) / 0.875
    NOISE['cloudy'] = g


def rot2(v, a):
    a = val(a)
    c, s = (V(const=math.cos(a.const)), V(const=math.sin(a.const))) if a.sock is None else (cos(a), sin(a))
    return vec2(c * v.x - s * v.y, s * v.x + c * v.y)


class Picture:
    """The frame inside a style's compositor group."""

    def __init__(self, g):
        self.image = g.source.outputs['Image']
        self.near_img = g.source.outputs['Nearness']
        size = V(wire_c('CompositorNodeImageInfo', {0: self.image}).outputs['Dimensions'], 3)
        self.w, self.h = size.x, size.y
        at = V(wire_c('CompositorNodeImageCoordinates', {0: self.image}).outputs['Normalized'], 3)
        self.uv = vec2(at.x, 1.0 - at.y)
        self.st = at.y
        self.aspect = self.w / self.h
        self.fs = vec2(at.x * self.aspect, 1.0 - at.y) * 1000.0
        self.ps = vmax(self.h / 1000.0, 0.25)
        self.pf = vec2(at.x * self.w, (1.0 - at.y) * self.h)
        self.rgb = V(self.image, 3)
        self.alpha = g['Alpha']
        self.near = V(self.near_img)
        self.bg = op('less', self.near, 1e-5)
        # With a solid or clear backdrop, what is behind the kid keeps its colour.
        self.sky = self.bg if not LEVEL else val(0.0)

    def px(self, n, least=1.0):
        """`n` thousandths of the picture's height as a whole number of pixels."""
        return vmax(rounded(val(n) * self.ps), least)

    def look(self, image, pf, smooth=True):
        """`image` at pixel place `pf` (from the top left)."""
        pf = val(pf)
        nd = wire_c('CompositorNodeMapUV', {0: image, 1: vec3(pf.x / self.w, 1.0 - pf.y / self.h, 1.0), 'Interpolation': 'Bilinear' if smooth else 'Nearest',
                                             'Extension X': 'Extend', 'Extension Y': 'Extend'})
        return nd.outputs[0]

    def samp(self, pf):
        return V(self.look(self.image, pf), 3)

    def depth_at(self, pf):
        return V(self.look(self.near_img, pf, smooth=False))

    def blur(self, r, image=None):
        nd = wire_c('CompositorNodeBlur', {0: image or self.image, 1: vec2(r, r), 'Type': 'Gaussian'})
        return V(nd.outputs[0], 3)

    def soft(self, r):
        return self.blur(val(r) * self.ps * 1.8)

    def bloom(self, r, floor_at):
        bright = vmax(self.rgb - floor_at, 0.0)
        return self.blur(val(r) * self.ps * 1.6, bright.sock)

    def paint(self, r):
        nd = wire_c('CompositorNodeKuwahara', {0: self.image, 'Size': self.px(r) * 2.0, 'Type': 'Classic'})
        return V(nd.outputs[0], 3)

    def vignette(self, amount):
        q = (self.uv - val((0.5, 0.5, 0.0))) * vec3(self.aspect, 1.0, 0.0)
        r = length(q) / length(vec2(self.aspect * 0.5, 0.5))
        return 1.0 - amount * smoothstep(0.35, 1.05, r)

    def depth_edge(self, r, lo, hi, at=None):
        """Ink on the near side of a step in depth: the second difference of 1/distance."""
        at = self.pf if at is None else at
        c = self.depth_at(at)
        w = vmax(c, 1e-6)
        x = self.depth_at(at - vec2(r, 0.0)) + self.depth_at(at + vec2(r, 0.0))
        y = self.depth_at(at - vec2(0.0, r)) + self.depth_at(at + vec2(0.0, r))
        return smoothstep(lo, hi, vmax(c * 2.0 - x, c * 2.0 - y) / w)

    def color_edge(self, r, at=None):
        at = self.pf if at is None else at
        a, b = luma(self.samp(at - vec2(r, 0.0))), luma(self.samp(at + vec2(r, 0.0)))
        c, d = luma(self.samp(at - vec2(0.0, r))), luma(self.samp(at + vec2(0.0, r)))
        return vmax(vabs(a - b), vabs(c - d))

    def contour(self, w, lo, hi, amount):
        return vmax(self.depth_edge(w, 0.01, 0.028), smoothstep(lo, hi, self.color_edge(vmax(floor(w * 0.5), 1.0))) * amount)

    def near_silhouette(self, r):
        hits = val(0.0)
        for i in range(8):
            a = i * 0.7854 + 0.2
            q = self.depth_at(self.pf + vec2(math.cos(a) * r, math.sin(a) * r))
            hits = hits + step(0.18, vabs(q - self.near) / vmax(vmax(q, self.near), 1e-6))
        return hits / 8.0


def wire_c(kind, inputs):
    """A compositor node whose image inputs are sockets."""
    key = (kind, tuple((k, V(v).key() if isinstance(v, bpy.types.NodeSocket) else v if isinstance(v, str) else val(v).key()) for k, v in inputs.items()))
    if key not in CUR.cache:
        CUR.cache[key] = wire(kind, inputs)
    return CUR.cache[key]


def saturate_by(c, k):
    l = vec3(luma(c))
    return vmax(l + (c - l) * k, 0.0)


def posterize(c, n, soft):
    peak = vmax(vmax(c.r, c.g), vmax(c.b, 1e-3))
    x = peak * n
    # Without a soft riser the app's steps round up.
    stepped = (floor(x) + (smoothstep(0.5 - soft, 0.5 + soft, fract(x)) if soft else 1.0)) / n
    return c * (vmax(stepped, 0.5 / n) / peak)


def split_tone(c, lo, hi, amount):
    return mix(c, c * mix(lo, hi, smoothstep(0.15, 0.75, luma(c))) * 2.0, amount)


def s_curve(c, k):
    x = clamp(c)
    return mix(x, x * x * (3.0 - 2.0 * x), k)


def clouds(fp, scale, cover):
    q = fp / scale * (0.6, 1.0, 0.0)
    n = fbm(q) * 0.7 + fbm(q * 2.3 + vec2(4.0, 1.0)) * 0.3
    return smoothstep(cover, val(cover) + 0.12, n)


def stripes(x, lo, hi):
    """Lines one unit apart."""
    return 1.0 - smoothstep(lo, hi, vabs(fract(x) - 0.5))


def unstyled(f):
    return f.rgb


def post_cel(f):
    c = posterize(saturate_by(f.rgb, 1.2), 4.0, 0.06)
    ink = f.contour(f.px(2.0), 0.22, 0.36, 0.7) * (1.0 - f.bg)
    return mix(c, saturate_by(c, 1.4) * 0.2 + val((0.02, 0.02, 0.06)), ink)


def post_pastel(f):
    sky = mix((1.0, 0.86, 0.8), (0.72, 0.78, 0.98), smoothstep(0.15, 0.9, f.st))
    c = mix(f.rgb, sky, f.sky * 0.7)
    c = mix(c, f.soft(2.5), 0.35)
    c = saturate_by(c, 0.78) * 0.8 + val((0.2, 0.17, 0.2)) + f.bloom(14.0, 0.6) * (1.0, 0.9, 0.95)
    return mix(c, c * (1.04, 0.97, 1.05), 0.6)


def post_studio(f):
    d = length((f.uv - val((0.5, 0.4, 0.0))) * vec3(f.aspect, 1.0, 0.0))
    sweep = mix((0.25, 0.26, 0.28), (0.035, 0.037, 0.045), smoothstep(0.0, 0.75, d)) + (f.rgb - vec3(luma(f.rgb))) * 0.08
    crisp = vmax(f.rgb + (f.rgb - f.soft(2.5)) * 0.7, 0.0)
    c = mix(mix(crisp, f.rgb, f.bg), sweep, f.sky)
    return s_curve(c * 1.04, 0.45) * f.vignette(0.35)


def post_golden(f):
    sky = mix((1.0, 0.62, 0.28), (0.32, 0.18, 0.4), smoothstep(0.2, 0.95, f.st))
    away = length((f.uv - val((0.5, 0.62, 0.0))) * vec3(f.aspect, 1.0, 0.0)) * 3.0
    sky = mix(sky, (1.0, 0.86, 0.55), exp(away * away * -1.0) * 0.8) * mix(0.8, 1.05, luma(f.rgb))
    c = split_tone(mix(f.rgb, sky, f.sky), (0.42, 0.32, 0.52), (0.62, 0.5, 0.34), 0.7)
    c = c + f.bloom(16.0, 0.55) * (1.82, 1.05, 0.42)
    return s_curve(c, 0.3) * f.vignette(0.4)


def post_spirit(f):
    l = luma(f.rgb)
    night = mix(vec3(l), f.rgb, 0.3) * (0.279, 0.3844, 0.651)
    night = mix(night, mix((0.08, 0.14, 0.3), (0.015, 0.03, 0.09), smoothstep(0.1, 0.95, f.st)), f.sky)
    at = f.fs / 9.0
    star = step(0.985, white(floor(at))[0]) * smoothstep(0.22, 0.0, length(fract(at) - val((0.5, 0.5, 0.0)))) * f.st * f.bg
    night = night + val((0.8, 0.9, 1.0)) * star
    night = mix(night, f.rgb, smoothstep(0.35, 0.75, l) * (0.5 if LEVEL else 0.85) * (1.0 - f.bg))
    glow = f.bloom(18.0, 0.6 if LEVEL else 0.35) * (0.9, 1.6, 2.8)
    return night + glow + val((0.0875, 0.1925, 0.35)) * (f.near_silhouette(f.ps * 6.0) * f.bg)


def post_clay(f):
    sky = mix((0.78, 0.76, 0.74), (0.52, 0.54, 0.58), smoothstep(0.1, 0.95, f.st))
    l = luma(f.rgb)
    if LEVEL:
        sky = mix(f.rgb, val((0.95, 0.97, 1.05)) * l, 0.75)
    clay = mix(f.rgb, val((0.78, 0.68, 0.6)) * (l * 1.35 + 0.08), 0.88 if LEVEL else 0.5)
    return mix(clay, sky, f.bg) * f.vignette(0.2)


def post_fortnite(f):
    c = f.rgb
    if not LEVEL:
        sky = mix((0.62, 0.86, 1.0), (0.12, 0.42, 0.95), smoothstep(0.25, 0.95, f.st))
        shade = smoothstep(0.55, 0.75, fbm(f.fs / 120.0 + vec2(0.0, 0.4)))
        c = mix(c, mix(sky, mix(vec3(1.0), (0.78, 0.84, 1.0), shade), clouds(f.fs, 220.0, 0.55) * 0.95), f.sky)
    c = s_curve(saturate_by(c, 1.35) * 1.06, 0.25)
    c = mix(c, (0.04, 0.05, 0.16), f.contour(f.px(2.4), 0.3, 0.45, 0.45) * (1.0 - f.bg))
    return c + f.bloom(10.0, 0.75) * 0.6


def flow_smear(f, reach, grain):
    """Paint dragged along gentle diagonal strokes, and the bristle marks that go with it."""
    a = 0.6 + (vnoise(f.fs / 170.0) - 0.5) * 2.4
    way = vec2(cos(a), sin(a))
    paint, marks, total = f.rgb, white(floor(f.fs / grain))[0], 1.0
    for side in (-1.0, 1.0):
        for i in range(1, 6):
            w = 1.0 - i / 6.5
            off = way * reach * (i * side)
            paint = paint + f.samp(f.pf + off * f.ps) * w
            marks = marks + white(floor((f.fs + off) / grain))[0] * w
            total += w
    return paint / total, marks / total


def post_arcane(f):
    c, marks = flow_smear(f, mix(0.9, 3.5, f.bg), mix(2.2, 4.0, f.bg))
    c = mix(c, c * (1.18, 0.96, 0.84), smoothstep(0.65, 0.1, f.st) * f.bg)
    l = luma(c)
    c = mix(c, posterize(c, 5.0, 0.18), 0.5) * (1.0 + (marks - 0.5) * 0.32 * (0.4 + 0.6 * smoothstep(0.05, 0.4, l)))
    c = split_tone(saturate_by(c, 1.15), (0.24, 0.46, 0.54), (0.66, 0.5, 0.36), 0.7)
    ink = f.contour(f.px(1.4 + 1.4 * vnoise(f.fs / 25.0)), 0.2, 0.36, 0.55) * (0.6 + 0.4 * vnoise(f.fs / 9.0))
    c = mix(c, (0.1, 0.05, 0.1), ink * (1.0 - f.bg))
    weave = sin(f.fs.x * 2.2) * sin(f.fs.y * 2.2) * 0.025
    return s_curve(c, 0.25) * (1.0 + weave) * f.vignette(0.3)


def post_spider(f):
    off = vec2(f.ps * 2.2, f.ps * 1.2)
    c = vec3(f.samp(f.pf + off).r, f.rgb.g, f.samp(f.pf - off).b)
    pink = posterize(mix(c, (0.95, 0.35, 0.7), smoothstep(0.2, 0.9, f.st) * 0.25), 4.0, 0.02)
    c = saturate_by(mix(c, pink, f.sky), 1.45)
    l = luma(c)
    middle = val((0.5, 0.5, 0.0))
    size = mix(0.42, 0.06, smoothstep(0.08, 0.75, l))
    dots = smoothstep(size + 0.05, size - 0.03, length(fract(rot2(f.fs, 0.2618) / 7.5) - middle))
    c = mix(c, mix(c * 0.35 + val((0.08, 0.0, 0.12)), (0.95, 0.2, 0.55), f.sky), dots * mix(0.85, 0.35, f.sky))
    dots = smoothstep(0.2, 0.12, length(fract(rot2(f.fs, 1.309) / 6.0) - middle)) * smoothstep(0.55, 0.85, l)
    c = mix(c, c * (1.05, 1.0, 0.55), dots * 0.5)
    hatch = smoothstep(0.32, 0.18, vabs(fract((f.fs.x + f.fs.y) / 5.0) - 0.5)) * smoothstep(0.22, 0.06, l)
    c = mix(c, INK, hatch * 0.8)
    return mix(c, INK, f.contour(f.px(2.8, 2.0), 0.22, 0.36, 0.85) * (1.0 - f.bg))


def post_anime(f):
    c = f.rgb
    if not LEVEL:
        sky = mix((0.86, 0.95, 1.0), (0.24, 0.55, 0.96), smoothstep(0.1, 0.9, f.st))
        band = smoothstep(0.05, 0.3, f.st) * smoothstep(0.75, 0.4, f.st)
        cl = clouds(f.fs * (0.8, 1.4, 0.0), 150.0, 0.62 - band * 0.12) * band
        under = smoothstep(0.5, 0.75, fbm(f.fs / 70.0 + vec2(0.0, 0.35)))
        c = mix(c, mix(sky, mix(vec3(1.0), (0.78, 0.84, 0.98), under), cl), f.sky)
    c = saturate_by(c, 1.15) * 1.04 + val((0.02, 0.015, 0.03))
    c = mix(c, c * 0.3 + val((0.06, 0.03, 0.06)), f.contour(f.px(1.2), 0.18, 0.32, 0.6) * (1.0 - f.bg))
    return c + f.bloom(12.0, 0.68) * (1.4, 1.33, 1.26)


def post_ghibli(f):
    c = f.paint(2.0)
    if not LEVEL:
        sky = mix((0.8, 0.9, 0.9), (0.3, 0.56, 0.84), smoothstep(0.1, 0.85, f.st))
        band = smoothstep(0.0, 0.25, f.st) * smoothstep(0.85, 0.45, f.st)
        cl = clouds(f.fs * (0.9, 1.1, 0.0), 200.0, 0.6 - band * 0.1) * band
        shade = smoothstep(0.45, 0.8, fbm(f.fs / 60.0 + vec2(2.0, 7.4)))
        c = mix(c, mix(sky, mix((1.0, 0.98, 0.92), (0.7, 0.74, 0.88), shade), cl), f.sky)
    c = split_tone(c, (0.4, 0.5, 0.58), (0.6, 0.53, 0.42), 0.55)
    c = posterize(saturate_by(c, 1.12), 7.0, 0.22) * 0.92 + val((0.06, 0.055, 0.035))
    c = mix(c, c * 0.42 + val((0.07, 0.045, 0.02)), f.contour(f.px(1.3), 0.3, 0.5, 0.3) * 0.65 * (1.0 - f.bg))
    return c * (0.94 + 0.08 * fbm(f.fs / 2.5))


def post_cartoon(f):
    c = posterize(saturate_by(f.rgb, 1.25), 4.0, 0.0)
    return mix(c, (0.01, 0.01, 0.02), f.contour(f.px(3.4, 2.0), 0.3, 0.42, 0.9) * (1.0 - f.bg))


def shaky(f, amount):
    """A place next to this pixel, as an unsteady hand finds it."""
    wob = vec2(vnoise(f.fs / 25.0), vnoise(f.fs / 25.0 + vec2(9.1, 3.7))) - val((0.5, 0.5, 0.0))
    return f.pf + wob * f.ps * amount


def post_sketch(f):
    q = shaky(f, 3.0)
    tooth = 0.93 + 0.09 * fbm(f.fs / 1.6)
    dark = 1.0 - smoothstep(0.08, 0.8, luma(f.rgb))
    jitter = 0.8 + 0.4 * vnoise(f.fs / 6.0)
    one = stripes((f.fs.x + f.fs.y) / 5.0, 0.1, 0.22) * smoothstep(0.2, 0.55, dark) * 0.65 * jitter
    two = stripes((f.fs.x - f.fs.y) / 4.0, 0.1, 0.22) * smoothstep(0.55, 0.85, dark) * 0.6 * jitter
    ink = vmax(f.depth_edge(f.px(1.8), 0.01, 0.03, q), smoothstep(0.12, 0.26, f.color_edge(f.px(1.0), q)) * 0.7)
    c = mix(val(PAPER) * mix(1.0, 0.82, dark * 0.6), (0.16, 0.16, 0.18), vmax(vmax(one, two), ink * (0.75 + 0.25 * vnoise(f.fs / 3.0))))
    return mix(c, val(PAPER), f.bg) * tooth


def post_pencils(f):
    tooth = fbm(f.fs / 1.4)
    r = rot2(f.fs, -0.95)
    lane = floor(r.y / 1.9)
    in_lane = 1.0 - smoothstep(0.25, 0.5, vabs(fract(r.y / 1.9) - 0.5))
    pressure = vnoise(vec2(r.x / 16.0 + white(vec2(lane, 3.0))[0] * 40.0, lane * 0.31))
    strokes = in_lane * (0.45 + 0.55 * pressure) * 0.7 + tooth * 0.3
    c = posterize(saturate_by(f.rgb, 1.25), 6.0, 0.2)
    wash = val(tuple(p * 0.82 + 0.05 for p in PAPER)) + (c - vec3(luma(c))) * 0.6
    c = mix(c, wash, f.bg)
    l = luma(c)
    cover = smoothstep(0.2, 0.9, (1.0 - l) * 0.9 + strokes * 0.8 - 0.18)
    c = mix(PAPER, c, mix(0.15, 1.0, cover))
    hatch = stripes((f.fs.x - f.fs.y) / 4.5, 0.08, 0.2) * smoothstep(0.5, 0.12, l) * (0.6 + 0.4 * vnoise(f.fs / 5.0))
    c = mix(c, c * 0.5, hatch)
    q = shaky(f, 2.5)
    ink = vmax(f.depth_edge(f.px(1.6), 0.01, 0.03, q), smoothstep(0.15, 0.3, f.color_edge(f.px(1.0), q)) * 0.6)
    return mix(c, (0.14, 0.12, 0.14), ink * 0.85 * (1.0 - f.bg)) * (0.95 + 0.06 * tooth)


def frame_number():
    nd = CUR.tree.nodes.new('ShaderNodeValue')
    nd.name = nd.label = 'Frame'
    driven(nd.outputs[0], 'default_value', None, 'frame', frame=('SCENE', bpy.context.scene, 'frame_current'))
    return V(nd.outputs[0])


def post_noir(f):
    l = luma(f.rgb)
    g = mix(smoothstep(0.02, 0.95, l), l * 0.55, f.bg)
    grain = (white(floor(f.fs * 1.5) * (1.0, 1.0, 0.0) + val((0.0, 0.0, 1.0)) * frame_number())[0] - 0.5) * 0.09
    return vec3(vmax((g + grain) * f.vignette(0.55), 0.0))


def post_neon(f):
    base = saturate_by(f.rgb, 1.6) * 0.28
    if not LEVEL:
        sky = mix((0.12, 0.02, 0.18), (0.01, 0.0, 0.04), smoothstep(0.0, 0.8, f.st))
        deep = vmax((f.uv.y - 0.62) * 4.0, 0.16)
        gx = vabs(fract((f.uv.x - 0.5) * f.aspect * 9.0 / deep) - 0.5)
        gy = vabs(fract(4.0 / deep) - 0.5)
        grid = vmax(smoothstep(0.06, 0.0, gx * 1.5 / deep), smoothstep(0.05, 0.0, gy)) * step(0.66, f.uv.y)
        sky = sky + val((0.6, 0.09, 0.48)) * grid * smoothstep(0.66, 0.9, f.uv.y) \
            + val((0.5, 0.15, 0.3)) * exp(vabs(f.uv.y - 0.66) * -60.0)
        base = mix(base, sky, f.sky)
    own = normalize(vmax(saturate_by(f.rgb, 2.0), 0.01) + 0.05)
    place = mix((0.1, 0.95, 1.0), (1.0, 0.15, 0.85), smoothstep(0.2, 0.8, f.uv.x + 0.2 * sin(f.fs.y / 90.0)))
    neon = normalize(mix(place, own, 0.45)) * 1.5
    e = f.contour(f.px(1.6), 0.15, 0.3, 0.7) * (1.0 - f.bg)
    halo = f.near_silhouette(f.ps * 4.0) * 0.6 + f.near_silhouette(f.ps * 10.0) * 0.35
    return base + neon * (e * 1.1 + halo * 0.55) + f.bloom(10.0, 0.5) * 0.8


def post_watercolor(f):
    wob = (vec2(fbm(f.fs / 60.0), fbm(f.fs / 60.0 + vec2(17.3, 4.1))) - val((0.5, 0.5, 0.0))) * f.ps * 6.0
    q = f.pf + wob
    behind = op('less', f.depth_at(q), 1e-5)
    wash = mix(PAPER, f.samp(q) * 0.85 + val(PAPER) * 0.25, 0.42 + 0.18 * fbm(f.fs / 140.0))
    o = f.ps * 1.6
    s = V(f.look(f.paint(1.4).sock, q), 3) * 0.5
    for x, y in ((1, 0), (-1, 0), (0, 1), (0, -1)):
        s = s + f.samp(q + vec2(o * x, o * y)) * 0.125
    pool = smoothstep(0.04, 0.2, f.color_edge(f.px(2.0), q))
    c = mix(saturate_by(s, 0.95), PAPER, 0.22 + 0.1 * fbm(f.fs / 30.0)) * (1.0 - pool * 0.38) * (0.88 + 0.2 * fbm(f.fs / 2.2))
    c = mix(c, c * 0.45, f.depth_edge(f.px(1.2), 0.02, 0.06, q) * 0.75)
    return mix(c, wash, behind) * (0.94 + 0.08 * fbm(f.fs / 6.0))


def post_pixels(f):
    block = vmax(rounded(f.ps * 4.6), 2.0)
    cell = floor(f.pf / block)
    corner = cell * block
    q1, q3 = floor(block / 4.0) + 0.5, floor(block * 0.75) + 0.5
    c = val((0.0, 0.0, 0.0))
    for x in (q1, q3):
        for y in (q1, q3):
            c = c + V(f.look(f.image, corner + vec2(x, y), smooth=False), 3) * 0.25
    middle = corner + (floor(block / 2.0) + 0.5) * val((1.0, 1.0, 0.0))
    l = luma(c)
    chroma = (c - vec3(l)) * mix(1.0, 1.25, smoothstep(0.12, 0.45, l))
    # The 4x4 ordered dither, built from the bits of the cell's place.
    def bit(x, size):
        return floor(fract(x / (size * 2.0)) * 2.0 + 1e-3)
    x0, y0, x1, y1 = bit(cell.x, 1.0), bit(cell.y, 1.0), bit(cell.x, 2.0), bit(cell.y, 2.0)
    order = vabs(x0 - y0) * 8.0 + y0 * 4.0 + vabs(x1 - y1) * 2.0 + y1
    level = clamp(floor(l * 8.0 + 0.5 + (order / 16.0 - 0.469) * 0.55) / 8.0)
    out = clamp(vec3(level) + floor(chroma * 10.0 + 0.5) / 10.0)
    behind = op('less', f.depth_at(middle), 1e-5)
    ink = f.depth_edge(block, 0.02, 0.05, middle) * (1.0 - behind)
    out = mix(out, out * 0.28 + val((0.02, 0.02, 0.05)), ink)
    return out if ENV else mix(out, c, behind)


def post_oil(f):
    c = f.paint(5.0)
    r = f.px(3.0)
    gx = luma(f.samp(f.pf + vec2(r, 0.0))) - luma(f.samp(f.pf - vec2(r, 0.0)))
    gy = luma(f.samp(f.pf + vec2(0.0, r))) - luma(f.samp(f.pf - vec2(0.0, r)))
    ang = op('atan2', gy, gx) + 1.5708 + (vnoise(f.fs / 45.0) - 0.5) * 1.6
    along = rot2(f.fs, ang * -1.0)
    lane = floor(along.y / 5.0)
    seg = floor(along.x / 16.0 + white(vec2(lane, 17.0))[0] * 7.0)
    stroke = (white(vec2(lane, seg))[0] * 2.0 - 1.0) * 0.6 + (sin(fract(along.y / 5.0) * 3.14159) - 0.64) * 0.9
    bristle = vnoise(along * (0.08, 1.4, 0.0)) - 0.5
    g = vec2(gx, gy)
    ridge = stroke * 0.14 + bristle * 0.16 + dot(normalize(g + val((1e-4, 1e-4, 0.0))), (-0.7, -0.7, 0.0)) * vmin(length(g) * 2.5, 1.0) * 0.12
    c = saturate_by(c, 1.3) * (1.0 + ridge)
    weave = (sin(f.fs.x * 2.6) + sin(f.fs.y * 2.6)) * 0.0175
    return s_curve(c * 1.05, 0.35) * (1.0 + weave) * f.vignette(0.3)


def post_ink_wash(f):
    paper = val((0.93, 0.9, 0.84)) * (0.95 + 0.06 * (fbm(f.fs / 3.0) * 0.6 + fbm(f.fs * (0.08, 0.6, 0.0)) * 0.4))
    bleed = (vec2(fbm(f.fs / 18.0), fbm(f.fs / 18.0 + vec2(4.0, 9.0))) - val((0.5, 0.5, 0.0))) * f.ps * 7.0
    l = luma(V(f.look(f.soft(3.0).sock, f.pf + bleed), 3))
    wash = smoothstep(0.5, 1.0, f.st) * 0.18 + (1.0 - smoothstep(0.0, 0.25, f.st)) * 0.1
    if LEVEL:
        sky = mix(paper * (1.0 - wash), paper * (0.4 + 0.6 * l), 0.4)
    else:
        hills = smoothstep(0.02, 0.0, f.uv.y - 0.72 - 0.08 * fbm(vec2(f.fs.x / 220.0, 3.0))) * 0.12
        sky = paper * (1.0 - wash - hills)
    amount = power(vmax(1.0 - l, 0.0), 1.3)
    levels = floor(amount * 4.0 + (fbm(f.fs / 45.0) - 0.5) * 0.6 + 0.5) / 4.0
    c = paper * (1.0 - clamp(mix(amount, levels, 0.5), 0.0, 0.95))
    ink = f.contour(f.px(1.4 + 1.6 * vnoise(f.fs / 30.0)), 0.2, 0.36, 0.5) * (0.55 + 0.45 * vnoise(f.fs / 7.0))
    return mix(mix(c, (0.06, 0.06, 0.07), ink), sky, f.bg)


def post_crt(f):
    uv, inside = f.uv, val(1.0)
    if ENV:
        cc = (f.uv - val((0.5, 0.5, 0.0))) * 2.0
        warped = vec2(cc.x * (1.0 + cc.y * cc.y * 0.054), cc.y * (1.0 + cc.x * cc.x * 0.072 * f.aspect))
        uv = warped * 0.5 + val((0.5, 0.5, 0.0))
        corner = vmax(vabs(warped) - val((0.9, 0.9, 0.0)), 0.0) / 0.1
        inside = 1.0 - smoothstep(0.85, 1.0, length(corner * (1.0, 1.0, 0.0)))
    sp = uv * vec3(f.w, f.h, 0.0)
    off = vec2((uv.x - 0.5) * f.ps * 2.4 + f.ps * 0.8, 0.0)
    c = vec3(f.samp(sp + off).r, f.samp(sp).g, f.samp(sp - off).b)
    c = c + V(f.look(f.bloom(9.0, 0.45).sock, sp), 3) * 1.3 + V(f.look(f.soft(2.2).sock, sp), 3) * 0.18
    beam = sin(sp.y / f.ps / 3.4 * 3.14159)
    scan = mix(0.62 + 0.38 * beam * beam, 1.0, smoothstep(0.6, 1.2, luma(c)) * 0.5)
    third = fract(floor(sp.x / vmax(rounded(f.ps), 1.0)) / 3.0)
    red, green = op('less', third, 0.2), op('less', vabs(third - 0.3333), 0.2)
    mask = vec3(red, green, 1.0 - red - green) * 0.37 + 0.78
    c = s_curve(c * scan * mask * val((0.96 * 1.12, 1.02 * 1.12, 1.12)), 0.25)
    return c * f.vignette(0.45) * inside if ENV else mix(c, f.rgb, f.bg)


def post_van_gogh(f):
    weave = sin(f.fs.x * 1.9) * sin(f.fs.y * 1.9)
    return saturate_by(f.rgb, 1.1) * (1.0 + weave * 0.018)


def post_soft_studio(f):
    l = luma(f.rgb)
    if LEVEL:
        c = mix(f.rgb, val((1.02, 1.0, 0.98)) * l, 0.25) * 0.86 + 0.1
    else:
        d = length((f.uv - val((0.5, 0.42, 0.0))) * vec3(f.aspect, 1.0, 0.0))
        c = mix(f.rgb, mix((0.93, 0.92, 0.90), (0.60, 0.61, 0.64), smoothstep(0.05, 0.85, d)) + (f.rgb - vec3(l)) * 0.35, f.sky)
    return c * f.vignette(0.22)


def post_ink_outline(f):
    l = vmax(luma(f.rgb), 1e-3)
    sky = f.rgb * ((floor(l * 4.0) + 0.5) / 4.0 / l)
    c = f.rgb
    if LEVEL:
        c = mix(INK, c * 1.15, smoothstep(0.14, 0.2, l + (vnoise(f.fs / 4.0) - 0.5) * 0.04))
    c = mix(c, INK, f.contour(f.px(3.0, 2.0), 0.22, 0.38, 0.8))
    return mix(c, sky, f.bg) * f.vignette(0.2)


def post_dreamy(f):
    c = f.rgb + f.bloom(17.0, 0.47) * (1.6, 1.44, 1.312)
    return (c * 0.92 + val((0.06, 0.05, 0.08))) * f.vignette(0.18)


PICTURES = {
    'Original': unstyled, 'CelToon': post_cel, 'SoftPastel': post_pastel, 'StudioPbr': post_studio, 'GoldenRim': post_golden,
    'SpiritGlow': post_spirit, 'ClaySculpt': post_clay, 'FortniteHero': post_fortnite, 'ArcanePainterly': post_arcane,
    'SpiderVerseComic': post_spider, 'AnimeCel': post_anime, 'GhibliGouache': post_ghibli, 'Cartoon2D': post_cartoon,
    'Sketch': post_sketch, 'SketchColor': post_pencils, 'Noir': post_noir, 'NeonPop': post_neon, 'Watercolor': post_watercolor,
    'PixelArt': post_pixels, 'OilPaint': post_oil, 'InkWash': post_ink_wash, 'RetroCrt': post_crt, 'VanGogh': post_van_gogh,
    'SoftStudio': post_soft_studio, 'InkOutline': post_ink_outline, 'DreamyGlow': post_dreamy,
}
# Lines found in the depth have hard steps; these get a last smoothing.
INKED = ('CelToon', 'FortniteHero', 'ArcanePainterly', 'SpiderVerseComic', 'AnimeCel', 'GhibliGouache', 'Cartoon2D', 'Sketch',
         'SketchColor', 'NeonPop', 'Watercolor', 'InkWash', 'InkOutline')


def convert(image, start, end):
    nd = wire('CompositorNodeConvertColorSpace', {0: image})
    nd.from_color_space, nd.to_color_space = start, end
    return nd.outputs[0]


def build_compositor():
    build_noise()
    groups = []
    inputs = [('Image', 'c', (0.0, 0.0, 0.0)), ('Nearness', 'f', 0.0), ('Alpha', 'f', 1.0)]
    for _, name, label, about in STYLES:
        with Group(CP, label + ' Picture', inputs, [('Image', 'c')], about) as g:
            c = clamp(PICTURES[name](Picture(g)))
            if name in INKED:
                c = V(wire('CompositorNodeAntiAliasing', {0: c}).outputs[0], 3)
            g['Image'] = c
        groups.append(g)
    scene = bpy.context.scene
    scene.view_layers[0].use_pass_z = True
    if SKY['pedestal']:
        aov = scene.view_layers[0].aovs.add()
        aov.name, aov.type = STAND_PASS, 'VALUE'
    about = 'The picture side of the %s style' % STYLES[0][2] if SINGLE else 'The picture side of every style; scene["toybox_style"] picks one'
    with Group(CP, 'Toybox Style Compositor', [], [('Image', 'c')], about) as g:
        layers = CUR.tree.nodes.new('CompositorNodeRLayers')
        shown = convert(layers.outputs['Image'], 'Linear Rec.709', 'sRGB')
        depth = next(s for s in layers.outputs if s.name in ('Depth', 'Z'))
        near = 1.0 / vmax(V(depth), 1e-4)
        if SKY['pedestal']:
            near = near * op('less', V(layers.outputs[STAND_PASS]), 0.5)
        looks = []
        for sub in groups:
            nd = use(sub, Nearness=near, Alpha=V(layers.outputs['Alpha']))
            CUR.tree.links.new(shown, nd.inputs['Image'])
            looks.append(V(nd.outputs[0], 3))
        c = looks[0] if SINGLE else pick(style_index(), looks + [V(shown, 3)])
        if not ENV:
            # A plain backdrop stays as it is, so a green screen can still be keyed.
            c = mix(V(shown, 3), c, V(layers.outputs['Alpha']) * (1.0 - op('less', near, 1e-5)))
        c = convert(put_through(c), 'sRGB', 'Linear Rec.709')
        done = wire('CompositorNodeSetAlpha', {0: c, 1: V(layers.outputs['Alpha']), 2: 'Replace Alpha'})
        CUR.tree.links.new(done.outputs[0], CUR.sink.inputs['Image'])
    scene.compositing_node_group = g.tree
    scene.render.use_compositing = True


def put_through(v):
    return v.sock
