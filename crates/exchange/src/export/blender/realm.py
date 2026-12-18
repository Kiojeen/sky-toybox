# Realms.
#
# Sky's own levels carry baked light and stand in their own air: these are the app's level
# shaders. They work in the level's axes and units and in plain light, up to the tone curve.

REALM_GROUPS = {}
GROUND = ('Rock', 'Sand', 'Snow', 'Grass')
PAINTED = GROUND + ('Cloud', 'Lit', 'Unlit', 'Cutout', 'Translucent', 'UnlitCutout', 'UnlitAlpha', 'CloudCard', 'Water', 'Ooze')  # what Van Gogh covers in strokes
if not STROKES:
    PAINTED = ()
E = 2.718281828
PUFF = 8.0  # metres across a cloud's puffs


def exp2(x): return exp(val(x) * 0.69314718)
def log2(x): return V(node('ShaderNodeMath', {0: x, 1: 2.0}, operation='LOGARITHM').outputs[0])
def sign(x): return 1.0 - 2.0 * op('less', x, 0.0)
def to_realm(v): return vec3(-v.x, v.z, v.y)
def realm_luma(c): return dot(c, (0.2126, 0.7152, 0.0722))


def to_display(c):
    """The display value of linear light `c`."""
    c = clamp(c)
    return mix3(c * 12.92, power(c, 1.0 / 2.4) * 1.055 - 0.055, op('greater', c.x, 0.0031308), op('greater', c.y, 0.0031308),
                op('greater', c.z, 0.0031308))


def gradient(t):
    """The sky's colours at `t`, 0 at the bottom: each by a bell curve around its place."""
    t = clamp(t)
    total, weights = vec3(0.0), val(0.0)
    for i, places in enumerate(((-0.25, 0.0), (0.25,), (0.5,), (0.75,), (1.0, 1.25))):
        w = sum((exp((t - at) * (t - at) * -10.0) for at in places), val(0.0))
        total, weights = total + val(REALM['lut'][i]) * w, weights + w
    return total / weights


def painted_haze(way, dist, height):
    """The simpler haze of some realms: even between two distances, denser low down."""
    c = REALM['painted']
    dist = val(1e7) if dist is None else dist
    there = height + way.y * dist
    below = 1.0 - op('greater', height, c['height'])
    other = vmin(mix(there - c['height'], c['height'] - there, below), 0.0)
    under = below * (height + there - 2.0 * c['height']) - other * other / (vabs(height - there) + 0.001)
    hides = clamp(vmax((dist - c['near']) / max(c['far'] - c['near'], 0.1), 0.0)
                  + 1.0 - exp2(vmax(dist * under * (-0.5 * c['thick']), 0.0) * -0.25))
    mu, moon = dot(way, REALM['to_sun']), REALM['moon']
    up = power(vabs(way.y), (1.0 - 0.8 * REALM['to_sun'][1]) / (4.0 - 3.0 * mu))
    spread = power(63.0 * (1.0 - 0.001 * vmin(dist, min(c['far'], 1000.0))), 1.5) * 0.002
    mean = [sum(t[i] for t in REALM['lut']) / 5.0 for i in range(3)]
    colour = mix(gradient(sqrt(up)), mean, spread * spread / (spread * spread + 0.05))
    far = 1000.0 * (1.0 + 1000.0 * moon)
    b = mu * -far
    s = 1.0 / sqrt(vmax(far * far - b * b, 0.001))
    glow = vmax(s * (op('atan2', (dist + b) * s, 1.0) - op('atan2', b * s, 1.0)), 0.0)
    return colour * (glow * (40.0 - 30.0 * moon) + 1.0 - 0.5 * moon) * hides, hides


def air(way, dist, height):
    """Light the air adds along `way`, and how much it hides at `dist` (None: the open sky)."""
    if REALM['painted']:
        return painted_haze(way, dist, height)
    far = dist is None
    reach = vmax(sqrt(height * height + height * 1280000.0), 15000.0) if far else dist
    rise = way.y * reach + reach * reach / 1280000.0
    if not far:
        rise = vmax(height + rise, 0.0) - height
    up = sign(rise) * vmax(vabs(rise), 0.1)
    run = way * (1.0, 0.0, 1.0) * (25000.0 if far else dist)
    slant = length(run + vec3(0.0, up, 0.0)) / up
    air_now = outs(use(REALM_GROUPS['realm']))

    def depth(density, k):
        e = exp2(-(k * height)) - exp2(-(k * (height + up)))
        return clamp(density * 0.000832548 / k * slant * e, 0.0, 64000.0)
    dr = depth(air_now.air_density, val(0.000901684))
    dm = depth(air_now.fog_density, 0.000901684 / air_now.fog_height)
    mu = dot(way, REALM['to_sun'])
    phase = mu * mu * 0.2 + mu * 0.4
    a_r, a_m = 1.0 - exp2(dr * -5.0), 1.0 - exp2(dm * -20.0)
    glow = REALM['moon']
    g = 1.0 / (2000.0 * glow + 200.0)
    tint = gradient(exp2((-0.4 - phase) * dr * (REALM['air_sample'] * 0.15)))
    rayleigh = tint * REALM['air_sun'] * (dr * (1.0 + mu * mu) * (phase + 0.4) * a_r)
    peak = dm * 3333.3 * (g / vmax(g + 1.0 - mu, 1e-5)) * (1.0 if far else vmin(dist * 3.90625e-6, 1.0))
    mie = (val(REALM['skybox']) * 3.0 + vec3(vmax(mu * mu * mu - glow, 0.0))) * air_now.sun_color * mix(vmin(peak, 6400.0), phase + 0.4, a_m)
    return mix(rayleigh, mie, a_m) * 0.5, a_r * (1.0 - a_m) + a_m


def build_realm():
    """The realm's numbers (change them to change its weather), its sky, haze and tone curve."""
    names = [('Sun Color', 'c', 'sun'), ('Sky Color', 'c', 'sky'), ('Air Density', 'f', 'air'), ('Fog Density', 'f', 'fog'),
             ('Fog Height', 'f', 'fog_height'), ('Exposure', 'f', 'exposure')]
    with Group(SH, 'Realm', [], [(n, t) for n, t, _ in names], "The realm's light, fog and exposure") as g:
        for n, _, key in names:
            g[n] = constant(n, REALM[key])
    REALM_GROUPS['realm'] = g
    with Group(SH, 'Realm Tone', [('Light', 'v', (0.0, 0.0, 0.0))], [('Color', 'c')], "The game's exposure and tone curve") as g:
        x = vmax(g['Light'] * outs(use(REALM_GROUPS['realm'])).exposure, 0.0)
        curve = (x * x * 2.4) / (x * (x * 2.35 + 1.2) + 0.1)
        t = clamp((x - 0.1) * 10.0)
        y = mix(curve, x, clamp(t * t * (3.0 - 2.0 * t) + 0.275))
        g['Color'] = vmin(y, 0.64) + 0.36 * (1.0 - power((E, E, E), vmax(y - 0.64, 0.0) / -0.36))
    REALM_GROUPS['tone'] = g
    with Group(SH, 'Realm Sky', [('Way', 'v', (0.0, 1.0, 0.0)), ('Height', 'f', 30.0)], [('Light', 'v')], 'The open sky in a direction') as g:
        g['Light'] = air(g['Way'], None, vmax(g['Height'], 0.5))[0]
    REALM_GROUPS['sky'] = g
    with Group(SH, 'Realm Haze', [('Light', 'v', (0.0, 0.0, 0.0)), ('Way', 'v', (0.0, 0.0, 1.0)), ('Distance', 'f', 1.0), ('Height', 'f', 2.0)],
               [('Light', 'v'), ('Clear', 'f')], 'What the air between does to a surface') as g:
        glow, hides = air(g['Way'], vmax(g['Distance'], 0.01), g['Height'])
        light = g['Light']
        # Lamps and glowing things cut through.
        bright = realm_luma(light) * (REALM['painted']['bright'] if REALM['painted'] else 0.002)
        left = vmax(hides - bright * bright, 0.0)
        g['Light'] = light * (1.0 - left) + (glow * (left / vmax(hides, 1e-4)) if REALM['painted'] else glow)
        g['Clear'] = 1.0 - hides
    REALM_GROUPS['haze'] = g


def realm_tone(light): return V(use(REALM_GROUPS['tone'], Light=light).outputs[0], 3)
def realm_sky(way, height): return V(use(REALM_GROUPS['sky'], Way=way, Height=height).outputs[0], 3)


def realm_backdrop(way):
    """The sky seen along `way`, with its sun and stars."""
    height = (val(SKY['eye']).z - REALM['zero'][2]) / REALM['unit']
    c = realm_sky(way, height)
    mu = dot(way, REALM['to_sun'])
    c = c + val(REALM['sun']) * (smoothstep(0.99996, 0.99999, mu) * 40.0 * min(REALM['sun_size'], 1.0))
    if REALM['night'] > 0.0:
        p = way * 380.0
        there, spot = white(floor(p))
        star = smoothstep(0.35, 0.0, length(fract(p) - 0.5 - (spot - 0.5) * 0.6)) * vmax(there - 0.9965, 0.0) * 300.0
        c = c + val((0.8, 0.88, 1.0)) * val(REALM['sky']) * (star * vmax(way.y, 0.0) * REALM['night'] * 40.0)
    return realm_tone(c)


def ground_picture(name):
    """One of the ground's textures: bumps in red and green, openness in blue, roughness in alpha."""
    img = bpy.data.images.get('Ground ' + name)
    if img or name not in REALM['textures']:
        return img
    img = packed_picture('Ground ' + name, REALM['textures'][name])
    return img


def ground(name, u, v):
    """That texture at (u, v), counted from the top as the game does."""
    img = ground_picture(name)
    if not img:
        return V(const=(0.5, 0.5, 1.0), n=3), V(const=1.0)
    nd = node('ShaderNodeTexImage', {0: vec3(u, -v, 0.0)}, image=img)
    return V(nd.outputs['Color'], 3), V(nd.outputs['Alpha'])


def unpacked(xy):
    t = xy * 2.0078125 - 1.0078125
    d = t.x * t.x + t.y * t.y
    return vec3(t.x, t.y, sqrt(vmax(1.0 - d, 0.002)))


def fresnel(spec, vh): return mix(spec, (1.0, 1.0, 1.0), power(clamp(1.0 - vh, 0.0, 0.999), 5.0))


def ggx(nh, nv, nl, rough):
    a2 = rough * rough
    d = nh * nh * (a2 - 1.0) + 1.0
    see_v = nv + sqrt((nv - nv * a2) * nv + a2)
    see_l = nl + sqrt((nl - nl * a2) * nl + a2)
    return nl * (a2 / (d * d)) / vmax(see_v * see_l, 1e-5)


def sun_term(albedo, metal, spec, n, v, rough):
    l = val(REALM['to_sun'])
    nl = vmax(dot(n, l), 0.0)
    h = normalize(v + l)
    return albedo * ((1.0 - metal) * nl) + fresnel(spec, dot(v, h)) * ggx(vmax(dot(n, h), 0.0), vmax(dot(n, v), 0.0), nl, rough)


def around_term(albedo, metal, spec, n, v, bounce, through, rough):
    """What the light from all around, which mostly comes along `bounce`, gives back."""
    k = power(clamp((length(bounce) - 0.6) * 2.5), 4.0)
    ld = normalize(bounce + n * 0.1)
    nv = vmax(dot(n, v), 0.0)
    smooth = 1.0 - rough
    a = smooth * 1.0416666 * vmin(smooth * 0.475, exp2(nv * -9.28)) + smooth * 0.018229166 - 0.015625
    sheen = clamp(vec3(a) + spec * (smooth * 0.25 + 0.75 - a))
    h = normalize(v + ld)
    glint = fresnel(spec, dot(v, h)) * ggx(vmax(dot(n, h), 0.0), nv, vmax(dot(n, ld), 0.0), vmin(0.2 * (1.0 - k) + rough, 1.0))
    l = val(REALM['to_sun'])
    back = albedo * (5.0 * power(vmax(-dot(v, l), 0.0), 8.0) * vmax(-dot(n, l), 0.0))
    return albedo * (1.0 - metal) + mix(mix(sheen, glint, k), back, through)


def shade_rock(k, names):
    n0, p = k.n, k.p * k.scale
    n4 = n0 * n0 * n0 * n0
    w = n4 / (n4.x + n4.y + n4.z + 1e-4)
    sx, sy, sz = sign(n0.x), sign(n0.y), sign(n0.z)
    parts = [ground(names[1], -p.z * sx, -p.y), ground(names[0], p.x * sy, p.z), ground(names[1], p.x * sz, 0.5 - p.y)]
    t = parts[0][0] * w.x + parts[1][0] * w.y + parts[2][0] * w.z
    rough = vmax(0.03, (parts[0][1] * w.x + parts[1][1] * w.y + parts[2][1] * w.z) * k.rough)
    tn = unpacked(t)
    tangent = vec3(sz * w.z + sy * w.y, 0.0, -sx * w.x)
    n = normalize(tangent * tn.x + cross(n0, tangent) * tn.y + n0 * tn.z)
    spec = mix(k.paint * 0.015 + 0.035, k.paint, k.metal)
    c = k.sun_color * (k.sunlit * t.z) * sun_term(k.paint, k.metal, spec, n, k.v, rough)
    c = c + k.light * around_term(k.paint, k.metal, spec, n, k.v, k.bounce * t.z, k.through, rough)
    return c, smoothstep(0.1, 0.5, k.weight)


def sun_glint(s, l_dot_h):
    s2 = s * s
    q = 1.0 - s2 * 0.99609375
    return (0.00390625 / (q * q * math.pi + 0.001)) * (0.94 * power(1.051 - l_dot_h, 5.0) + 0.06) / (s2 * 0.985375 + 0.015625)


def shade_sand(k, names):
    p, n0, v, l = k.p * k.scale, k.n, k.v, val(REALM['to_sun'])
    mask = ground(names[2], p.x * 2.4, p.z * 2.4)[0].x
    cover = mix(power(smoothstep(0.0, 0.65, k.weight), mask * 4.0 + 0.75), 1.0, step(0.999, k.weight))
    nt = ground(names[0], p.x * 2.0, p.z * 2.0)[0] * 2.0 - 1.0
    # Single glinting grains have no place in a painting: a stroke on one would be all white.
    ripple = vec3(nt.x, 0.0, nt.y) * mix(0.12, 1.0, smooth_ground())
    n = normalize(mix(normalize(n0 * 6.0 + ripple), n0, clamp(k.dist * 0.005)))
    h1 = normalize(v + l * 1.025)
    sparkle = sun_glint(vmax(dot(normalize(n0 * 0.4 + ripple * 2.0), h1), 0.0), vmax(dot(l, h1), 0.0))
    sun = k.sun_color * (k.sunlit * vmax(dot(n, l), 0.0) * (1.0 + sparkle))
    r2 = 0.3 + 0.35 * vmin(log2(k.dist / 30.0 + 1.0), 1.0)
    r2 = r2 * r2
    nv = vmax(dot(n, v), 0.0)
    h2 = vmax(dot(normalize(n0 * 1.5 + ripple * 2.0), normalize(v + normalize(k.bounce + l * 0.01) * 1.025)), 0.0)
    h2 = h2 * h2
    d2 = h2 * (r2 * r2 - 1.0) + 1.0
    sheen = ((r2 * r2) / (d2 * d2 * math.pi + 0.001)) * (0.8 * power(1.051 - nv, 5.0) + 0.2) / (h2 * (1.001 - r2 * 0.25) + r2 * 0.25)
    sheen = (nv + sheen) / (vmax(dot(n0 * 5.0 + ripple, v), 0.0) * 0.2 + 0.06)
    return (sun + k.light * sheen) * k.paint, cover


def shade_snow(k, names):
    """Without the app's flashing grains, which change with every pixel."""
    p, n0, v, l = k.p * k.scale, k.n, k.v, val(REALM['to_sun'])
    mask = ground(names[2], p.x * 2.4, p.z * 2.4)[0].x
    cover = mix(power(smoothstep(0.0, 0.65, k.weight), mask * 4.0 + 0.75), 1.0, step(0.999, k.weight))
    wave = ground(names[1], p.x, p.z * 0.5)[0] * 2.0 - 1.0
    grain = ground(names[0], p.x, p.z * 0.5)[0] * 2.0 - 1.0
    ripple = vec3(wave.x, 0.0, wave.y) * mix(0.12, 1.0, smooth_ground())
    n = normalize(n0 * 6.0 + ripple)
    sunward = vmax(dot(n0, l), 0.0)
    h = normalize(v + l * 1.025)
    glint = sun_glint(vmax(dot(normalize(n0 * 0.4 + ripple * 2.0), h), 0.0), vmax(dot(l, h), 0.0))
    sun = k.sun_color * (k.sunlit * (vmax(dot(n, l), 0.0) + sunward) * (1.0 + glint))
    soft = vabs(dot(grain, n0)) * 1.5 * vmax(n0.y * 0.3 + 0.7, 0.0)
    r2 = 0.3 + 0.35 * vmin(log2(k.dist / 30.0 + 1.0), 1.0)
    r2 = r2 * r2
    nv = vmax(dot(n, v), 0.0)
    d = 0.01 * (r2 * r2 - 1.0) + 1.0
    shine = (r2 * r2) / (d * d * math.pi + 0.001) * (0.16 * power(1.051 - nv, 5.0) + 0.2) / (0.01 * (1.001 - r2 * 0.25) + r2 * 0.25)
    sheen = (0.3 * sunward + nv + 0.5 * shine) / (0.2 * vmax(dot(n0 * 5.0 + ripple, v), 0.0) + 0.06)
    below = k.paint * 0.5 * (k.light + k.sun_color * (k.sunlit * sunward))
    lit = 0.35 * k.sunlit + 0.05
    through = below * ((2.0 - lit) * (soft * lit + 0.8) * vmax(1.0 - dot(v, n0), 0.0))
    return (sun + k.light * sheen + through) * k.paint, cover


def shade_grass(k, names):
    x, z, n0, v, l = k.p.x * k.scale, k.p.z * k.scale, k.n, k.v, val(REALM['to_sun'])
    g1 = ground(names[0], x * 0.17, z * 0.17)[0]
    g2 = ground(names[0], x * 0.39, z * 0.25)[0] * 2.0 - 1.0
    n12 = (g1 - 0.5) * g2 + 0.5
    blade = g1.z
    m1 = ground(names[2], x / 18.0, z / 18.0)[0]
    m2 = ground(names[1], x / 28.8 - n12.x * 0.01, z / 28.8 - n12.y * 0.01)[0]
    m3 = ground(names[1], x * 0.3267974 - n12.x * 0.125 + m2.x * 0.03, z * 0.3267974 - n12.y * 0.125 + m2.y * 0.03)[0]
    cover = clamp((smoothstep(0.0, 0.75, k.weight) * 2.0 + m1.z * 0.5 + m2.z - 1.5) * 2.0)
    tilt = ((mix(m2, m3, blade) * 2.0 - 1.0) * (3.0 - 2.0 * k.rough) + (n12 * 2.0 - 1.0) * (blade * 0.5)) * (blade * (m1.y * 2.0 + 0.25))
    lean = vec3(tilt.x, 0.0, tilt.y)
    n1, n2 = n0 + lean * 0.5, n0 + lean * 1.25
    spec = mix(k.paint * 0.015 + 0.035, k.paint, k.metal)
    h = normalize(v + l)
    shine = fresnel(spec, dot(v, h)) * ggx(vmax(dot(n1, h), 0.0), vmax(dot(n1, v), 0.0), vmax(dot(n1, l), 0.0), k.rough)
    c = k.sun_color * k.sunlit * (k.paint * ((1.0 - k.metal) * vmax(dot(n2, l), 0.0)) + shine)
    c = c + k.light * k.paint * (3.0 * exp2((4.0 * k.rough - 10.0) * vmax(dot(n2, v), 0.0)) + 1.0 - k.metal)
    return c * (1.0 + cover * (cover - 1.0)), cover


CLOUD_DENSITY = 0.015  # as the app's clouds


def shade_bank(k, names):
    """The app's cloud volume, lit where the baked surface is: the volume itself is not exported."""
    def soft(p): return V(node('ShaderNodeTexNoise', {'Vector': p, 'Scale': 1.0, 'Detail': 0.0}).outputs[0])
    grain, to_sun = soft(k.p * 0.19), val(REALM['to_sun'])
    detail = grain * 0.5 + 0.5
    wisp = exp2((soft(k.p * 0.09) * 3.0 + 3.0) * -0.65)
    inner = 5.0 * exp2((wisp + 1.0) * detail * -3.0)
    # Five steps toward the sun: how far each is inside a puff under the baked surface. Being
    # round, it lets the sun through at its rim.
    facing = dot(k.n, to_sun)
    steps = ((0.3125, 0.35), (0.625, 0.7), (1.25, 0.7), (2.5, 0.7), (5.0, 0.7))
    inside = sum(vmax(0.05 - much * (facing * step + step * step / PUFF), 0.0) for step, much in steps)
    shadow = exp2(power(inside * CLOUD_DENSITY, 0.5) * -2.75)
    by_sun = power(vmax(k.rough, 1e-4), (grain - 0.5) / (k.dist * 0.03 + 1.5) + 1.0)
    lit = k.sunlit * shadow
    g = mix(0.2, 0.005, lit)
    phase = 5.0 * (g / (g - (-dot(k.v, to_sun) - 1.0))) / (g * log2(2.0 / g + 1.0) * 0.69314718) * shadow
    body = k.light * mix(0.75, detail, 0.8 * k.sunlit + 0.2) * (k.sun_color * (0.5 * by_sun * shadow) + 1.5 * wisp * inner + 1.0)
    body = body + k.sun_color * (k.sunlit * (shadow * inner + (0.5 * k.sunlit + 0.5) * phase))
    near = (k.sun_color * (lit * phase) + k.light * (2.0 * wisp * wisp)) * (25.0 / vmax(4.0, k.dist))
    return body + near, V(const=1.0)


def shade_object(k, names):
    albedo = k.paint * vmin(k.own * 2.0, 1.0)
    glow = 2.0 * vmax(k.own - 0.51, 0.0)
    spec = mix(k.paint * 0.015 + 0.035, k.paint, k.metal)
    c = k.sun_color * k.sunlit * sun_term(albedo, k.metal, spec, k.n, k.v, k.rough)
    c = c + k.light * around_term(albedo, k.metal, spec, k.n, k.v, k.bounce, k.through, k.rough)
    return c + albedo * (glow * glow * math.pi * REALM['around']), k.alpha


def shade_card(k, names):
    return k.paint * vmax(1.0, 8.0 * vmax(k.own - 0.51, 0.0)), k.alpha


def shade_cloud_card(k, names):
    """Thin where it is seen edge-on or from a few metres away."""
    near = clamp((k.dist - 2.0) * 0.1)
    return shade_object(k, names)[0], 1.0 - exp2(k.alpha * vabs(dot(k.n, k.v)) * near * -3.0)


def shade_water(k, names, ooze=False):
    x, z, v = k.p.x, k.p.z, k.v
    ripple = (ground('OceanNormal', x * 0.03759766, z * 0.03759766)[0] + ground('OceanNormal', x * 0.578125, z * 0.578125)[0]
              + ground('OceanNormal', x * 0.1015625, z * 0.1015625)[0]) / 3.0 - 0.5
    n = normalize(vec3(ripple.x, 1.0, ripple.y))
    r = reflect(-v, n)
    r = vec3(r.x, vabs(r.y), r.z)
    to_sun = val(REALM['to_sun'])
    c = -dot(to_sun, v)
    disc = REALM['sun_disc']
    edge = clamp(0.999 - 0.99 * (1.0 - c * c * c)) * disc
    hit = clamp((dot(to_sun, r) - edge) / vmax(disc - edge, 1e-6))
    hit = hit * hit * (3.0 - 2.0 * hit)
    size = (50.0 - 40.0 * (1.0 - abs(REALM['to_sun'][1])) ** 4) * REALM['sun_intensity'] * REALM['sun_size']
    glint = k.sun_color * (power(hit, c * 70.0 + 100.0) * size)
    tint = val(REALM['sky']) * (REALM['around'] * 0.001)
    body = k.sun_color * tint * (max(REALM['to_sun'][1] + 0.5, 0.0) * 0.6666667)
    shiny = mix(0.01, 0.6, power(clamp(1.0 - dot(v, n)), 3.0))
    if ooze:
        return mix(body * 0.01, realm_sky(r, k.height) * 0.5 + glint, shiny), V(const=1.0)
    return mix(body, realm_sky(r, k.height) + glint, shiny), V(const=1.0)


def shade_ooze(k, names):
    return shade_water(k, names, ooze=True)


REALM_SHADES = {'Rock': shade_rock, 'Sand': shade_sand, 'Snow': shade_snow, 'Grass': shade_grass, 'Cloud': shade_bank,
                'Lit': shade_object, 'Cutout': shade_object, 'Translucent': shade_object, 'Spirit': shade_object,
                'Glow': shade_card, 'Unlit': shade_card, 'UnlitCutout': shade_card, 'UnlitAlpha': shade_card,
                'CloudCard': shade_cloud_card, 'Water': shade_water, 'Ooze': shade_ooze}
CUT = ('Cutout', 'UnlitCutout')
SEE_THROUGH = ('Translucent', 'UnlitAlpha', 'CloudCard')


def realm_shade(kind, names, scale):
    """The group that draws one kind of level surface."""
    key = (kind, tuple(names), scale)
    if key in REALM_GROUPS:
        return REALM_GROUPS[key]
    label = 'Realm ' + (kind if kind not in GROUND or kind == 'Grass' else '%s %s' % (kind, names[0]))
    ins = [('Base Color', 'c', (1.0, 1.0, 1.0)), ('Alpha', 'f', 1.0)] + ([] if SINGLE else [('Blender Material', 's')])
    with Group(SH, label, ins, [('Surface', 's')], "The app's level shader for this kind of surface") as g:
        k = SimpleNamespace(scale=scale, alpha=g['Alpha'])
        geo = node('ShaderNodeNewGeometry')
        back = V(geo.outputs['Incoming'], 3)
        # A Van Gogh stroke has one colour: that of the ground under its root.
        painted = attribute('stroke_on').x if kind in PAINTED else val(0.0)
        spot, up = V(geo.outputs['Position'], 3), V(geo.outputs['Normal'], 3)
        if kind in PAINTED:
            spot, up = mix(spot, placed(attribute('stroke_root'), 'POINT'), painted), mix(up, placed(attribute('stroke_n'), 'NORMAL'), painted)
        k.p = to_realm(spot - val(REALM['zero'])) / REALM['unit']
        k.n, k.v = normalize(to_realm(up)), to_realm(back)
        k.dist = V(node('ShaderNodeCameraData').outputs['View Distance']) / REALM['unit']
        if kind in PAINTED:
            eye = to_realm(V(geo.outputs['Position'], 3) - val(REALM['zero'])) / REALM['unit'] + k.v * k.dist
            k.height, k.dist = eye.y, length(eye - k.p)
            k.v = (eye - k.p) / vmax(k.dist, 1e-4)
        else:
            k.height = k.p.y + k.v.y * k.dist
        k.light, k.bounce = attribute('_KID_LIGHT'), attribute('_KID_BOUNCE')
        k.paint = attribute('_KID_PAINT') * g['Base Color'] if kind not in GROUND and kind != 'Cloud' else attribute('_KID_PAINT')
        matter, sun = attribute('_KID_MATTER'), attribute('_KID_SUN')
        k.rough, k.metal, k.weight = matter.x, matter.y, matter.z
        k.sunlit, k.own, k.through = sun.x, sun.y, sun.z
        k.sun_color = outs(use(REALM_GROUPS['realm'])).sun_color
        light, alpha = REALM_SHADES[kind](k, names)
        if kind in CUT:
            alpha = op('greater', alpha, 0.5)
        elif kind in ('Lit', 'Unlit'):
            alpha = V(const=1.0)
        if kind in ('Glow', 'Spirit'):
            if kind == 'Spirit':
                light = val((0.55, 0.75, 1.0)) * (realm_luma(light) * 0.6) + light * alpha * 0.2
            else:
                light = light * alpha
            clear = V(use(REALM_GROUPS['haze'], Way=-k.v, Distance=k.dist, Height=k.height).outputs['Clear'])
            emit = node('ShaderNodeEmission', {'Color': realm_tone(light * clear), 'Strength': 1.0})
            shown = CUR.tree.nodes.new('ShaderNodeAddShader')
            CUR.tree.links.new(node('ShaderNodeBsdfTransparent').outputs[0], shown.inputs[0])
            CUR.tree.links.new(emit.outputs[0], shown.inputs[1])
        else:
            hazy = use(REALM_GROUPS['haze'], Light=light, Way=-k.v, Distance=k.dist, Height=k.height)
            seen = realm_tone(V(hazy.outputs['Light'], 3))
            if kind in PAINTED:
                coat = outside(STROKE_LOOK)
                put(coat.inputs['Color'], to_display(seen))
                # A stroke is there or not, also on a cloud that fades out.
                put(coat.inputs['Alpha'], mix(alpha, step(0.4, alpha), painted) if kind in SEE_THROUGH else alpha)
                alpha = V(coat.outputs['Alpha'])
                x, y, z = REALM['to_sun']
                paint = relief(V(coat.outputs['Color'], 3), V(coat.outputs['Normal'], 3), (-x, z, y))
                seen = mix(seen, to_linear(clamp(paint)), painted)
            emit = node('ShaderNodeEmission', {'Color': seen, 'Strength': 1.0})
            shown = CUR.tree.nodes.new('ShaderNodeMixShader')
            put(shown.inputs[0], clamp(alpha))
            CUR.tree.links.new(node('ShaderNodeBsdfTransparent').outputs[0], shown.inputs[1])
            CUR.tree.links.new(emit.outputs[0], shown.inputs[2])
        if SINGLE:
            CUR.tree.links.new(shown.outputs[0], CUR.sink.inputs['Surface'])
        else:
            either = CUR.tree.nodes.new('ShaderNodeMixShader')
            put(either.inputs[0], op('greater', style_index(), PLAIN - 0.5))
            CUR.tree.links.new(shown.outputs[0], either.inputs[1])
            CUR.tree.links.new(CUR.source.outputs['Blender Material'], either.inputs[2])
            CUR.tree.links.new(either.outputs[0], CUR.sink.inputs['Surface'])
    REALM_GROUPS[key] = g
    return g


def realm_material(mat):
    """Puts a level surface's shader between its texture and the output."""
    tree = mat.node_tree
    end = next(n for n in tree.nodes if n.bl_idname == 'ShaderNodeOutputMaterial')
    plain = next((n for n in tree.nodes if n.bl_idname == 'ShaderNodeBsdfPrincipled'), None)
    kind = mat['skyLevel']
    group = realm_shade(kind, mat['skyGround'].split(','), mat['skyGroundScale'])
    with Wiring(tree):
        nd = outside(group)
        nd.width = 220.0
        nd.location = (end.location.x - 20.0, end.location.y - 260.0)
        end.location.x += 260.0
        if plain:
            colour, alpha = plain.inputs['Base Color'], plain.inputs['Alpha']
            put(nd.inputs['Base Color'], V(colour.links[0].from_socket, 3) if colour.is_linked else tuple(colour.default_value)[:3])
            picture = next((n for n in tree.nodes if n.bl_idname == 'ShaderNodeTexImage' and n.image), None)
            if kind in CUT and picture:
                put(nd.inputs['Alpha'], V(picture.outputs['Alpha']))
            else:
                put(nd.inputs['Alpha'], V(alpha.links[0].from_socket) if alpha.is_linked else alpha.default_value)
            if not SINGLE:
                tree.links.new(plain.outputs[0], nd.inputs['Blender Material'])
        tree.links.new(nd.outputs[0], end.inputs['Surface'])
    mat.use_backface_culling = False
    # Cloud cards and glows are big and soft: blended back to front, as the app draws them.
    mat.surface_render_method = 'BLENDED' if kind in SEE_THROUGH + ('Glow', 'Spirit') else 'DITHERED'
