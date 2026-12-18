# The surfaces: one node group per render style.

SURFACE_INPUTS = [('Base Color', 'c', (0.8, 0.8, 0.8)), ('Roughness', 'f', 0.72), ('Metallic', 'f', 0.02), ('Glow', 'f', 0.0),
                  ('Occlusion', 'f', 1.0), ('Glitter', 'v', (0.0, 1.0, 0.5)), ('UV', 'v', (0.0, 0.0, 0.0)), ('Worn', 'f', 1.0),
                  ('Paint', 'f', 0.0), ('Normal', 'v', (0.0, 0.0, 1.0))]
SH = 'ShaderNodeTree'


def constant(label, value):
    """A named, editable value in the current group."""
    nd = CUR.tree.nodes.new('ShaderNodeRGB' if isinstance(value, (tuple, list)) else 'ShaderNodeValue')
    nd.name = nd.label = label
    nd.outputs[0].default_value = (*value, 1.0) if isinstance(value, (tuple, list)) else value
    return val(nd.outputs[0])


def build_lights(key):
    """The app's lights. Turn, recolour or dim the KeyLight object to change them."""
    L = SKY['look']
    outputs = [('Sun Direction', 'v'), ('Sun Color', 'c'), ('Sky Top', 'c'), ('Sky Horizon', 'c'), ('Ground', 'c'),
               ('Rim Direction', 'v'), ('Rim Color', 'c'), ('Exposure', 'f'), ('Fill', 'f')]
    with Group(SH, 'Lights', [], outputs, 'The studio lights every style reads') as g:
        turn = CUR.tree.nodes.new('ShaderNodeVectorRotate')
        turn.rotation_type = 'EULER_XYZ'
        turn.inputs['Vector'].default_value = (0.0, 0.0, 1.0)
        for i in range(3):
            driven(turn.inputs['Rotation'], 'default_value', i, 'a', a=('OBJECT', key, 'rotation_euler[%d]' % i))
        sun = normalize(V(turn.outputs[0], 3))
        g['Sun Direction'] = sun
        tint = CUR.tree.nodes.new('ShaderNodeCombineXYZ')
        tint.name = tint.label = 'Sun Color'
        for i in range(3):
            base = key.data.color[i] * key.data.energy
            driven(tint.inputs[i], 'default_value', None, 'c * e * %.6f' % (L['sun'][i] / max(base, 1e-4)),
                   c=('LIGHT', key.data, 'color[%d]' % i), e=('LIGHT', key.data, 'energy'))
        g['Sun Color'] = V(tint.outputs[0], 3)
        g['Sky Top'] = constant('Sky Top', L['sky_top'])
        g['Sky Horizon'] = constant('Sky Horizon', L['sky_horizon'])
        g['Ground'] = constant('Ground', L['ground'])
        g['Rim Color'] = constant('Rim Color', L['rim'])
        g['Exposure'] = constant('Exposure', L['exposure'])
        g['Fill'] = constant('Fill', L['fill'])
        # The rim light stays behind the kid as the camera sees it, high and away from the sun.
        def from_camera(v):
            nd = node('ShaderNodeVectorTransform', {'Vector': v}, vector_type='VECTOR', convert_from='CAMERA', convert_to='WORLD')
            return V(nd.outputs[0], 3)
        ahead = from_camera((0.0, 0.0, 1.0)) * (1.0, 1.0, 0.0)
        right = from_camera((1.0, 0.0, 0.0))
        side = 1.0 - 2.0 * step(0.0, dot(sun, right))
        g['Rim Direction'] = normalize(normalize(ahead) + val((0.0, 0.0, 0.55)) + right * side * 0.55)
    return g


def build_shading(lights):
    """What several styles share: angles to the lights, ambient light and the game's own shading."""
    outputs = [('Base', 'c'), ('N', 'v'), ('View', 'v'), ('Sun', 'v'), ('NdotL', 'f'), ('NdotV', 'f'), ('NdotH', 'f'),
               ('Hemi', 'f'), ('Edge', 'f'), ('AO', 'f'), ('Ambient', 'c'), ('Rim L', 'f'), ('Rim Soft', 'f'), ('Rim Col', 'c'),
               ('Rim On', 'f'), ('Sun Col', 'c'), ('Top', 'c'), ('Horizon', 'c'), ('Ground', 'c'), ('Game', 'c'), ('P', 'v')]
    with Group(SH, 'Shading', SURFACE_INPUTS, outputs, 'Angles and light shared by the styles') as g:
        base, rough, metal, glow = g['Base Color'], g['Roughness'], g['Metallic'], g['Glow']
        light = outs(use(lights))
        geo = node('ShaderNodeNewGeometry')
        n = normalize(g['Normal'])
        v = normalize(V(geo.outputs['Incoming'], 3))
        l = light.sun_direction
        h = normalize(l + v)
        ndotl = dot(n, l)
        ndotv = clamp(dot(n, v))
        ndoth = vmax(dot(n, h), 0.0)
        hemi = n.z * 0.5 + 0.5
        edge = 1.0 - ndotv
        ao = mix(0.68, 1.0, g['Occlusion'])
        ambient = mix(light.ground, light.sky_top, hemi) * 0.85 + vec3(ndotv * 0.16)
        rim_l = vmax(dot(n, light.rim_direction), 0.0)
        rim_soft = rim_l * power(edge, 1.6)
        rim = light.rim_color
        wrap = clamp((ndotl + 0.48) / 1.48)
        spec = power(ndoth, mix(84.0, 10.0, rough)) * mix(0.14, 0.58, metal)
        game = (base * (ambient * 0.64 + light.sun_color * wrap * 0.92) + mix(vec3(1.0), base, metal) * spec * light.sun_color
                + light.sky_horizon * power(edge, 3.2) * 0.30) * ao + base * glow \
            + rim * rim_soft * mix(vec3(0.4), base + 0.3, 0.5) * 1.2
        p = V(geo.outputs['Position'], 3)
        for name, x in {'Base': base, 'N': n, 'View': v, 'Sun': l, 'NdotL': ndotl, 'NdotV': ndotv, 'NdotH': ndoth, 'Hemi': hemi,
                        'Edge': edge, 'AO': ao, 'Ambient': ambient, 'Rim L': rim_l, 'Rim Soft': rim_soft, 'Rim Col': rim,
                        'Rim On': step(1e-4, dot(rim, (1.0, 1.0, 1.0))), 'Sun Col': light.sun_color, 'Top': light.sky_top,
                        'Horizon': light.sky_horizon, 'Ground': light.ground, 'Game': game,
                        # The app's own axes and units, for patterns tied to the place.
                        'P': vec3(p.x * -UNITS, p.z * UNITS, p.y * UNITS)}.items():
            g[name] = x
    return g


def build_finish(lights):
    """Fill light, glitter, distance haze, exposure and the gentle film curve."""
    inputs = [('Lit', 'c')] + SURFACE_INPUTS + [('Ambient', 'c'), ('AO', 'f'), ('N', 'v'), ('View', 'v'), ('P', 'v'),
                                                ('Fill Amount', 'f', 1.0), ('Glitter Amount', 'f', 1.0), ('Grey', 'f', 0.0),
                                                ('Film', 'f', 1.0)]
    with Group(SH, 'Finish', inputs, [('Color', 'c')], 'The last steps of every style') as g:
        light = outs(use(lights))
        base, lit, n, v, p = g['Base Color'], g['Lit'], g['N'], g['View'], g['P']
        lit = vmax(lit + base * g['Ambient'] * ((light.fill - 1.0) * 0.6 * g['Fill Amount']) * g['AO'], 0.0)
        # Sparkles that come and go with the view and the frame.
        strength, scale, size = g['Glitter'].x, g['Glitter'].y, g['Glitter'].z
        cell_uv = g['UV'] * (1.0, 1.0, 0.0) * (vmax(scale, 0.25) * 85.0) + vec2(p.x, p.y) * 1.4
        _, h = white(floor(cell_uv))
        spot_at = fract(cell_uv) - val((0.5, 0.5, 0.0)) - (h - 0.5) * (0.55, 0.55, 0.0)
        spot = smoothstep(mix(0.14, 0.34, clamp(size, 0.12, 1.5) * 0.65), 0.0, length(spot_at * (1.0, 1.0, 0.0)))
        facet = normalize(n + (h - 0.5) * 1.15)
        glint = power(vmax(dot(reflect(-v, facet), light.sun_direction), vmax(dot(facet, v), 0.0) * 0.85), 14.0)
        clock = CUR.tree.nodes.new('ShaderNodeValue')
        clock.name = clock.label = 'Seconds'
        driven(clock.outputs[0], 'default_value', None, 'frame / fps', frame=('SCENE', bpy.context.scene, 'frame_current'),
               fps=('SCENE', bpy.context.scene, 'render.fps'))
        twinkle = 0.55 + 0.45 * sin(V(clock.outputs[0]) * (3.2 + h.z * 5.0) + h.x * 18.0)
        sparkle = spot * glint * twinkle * strength * 0.95 * step(0.38, h.z) * g['Glitter Amount']
        lit = lit + mix(val((1.0, 0.98, 0.92)), base, 0.30) * sparkle
        # Sets fade into the horizon with distance.
        far = V(node('ShaderNodeCameraData').outputs['View Distance']) * UNITS
        haze = mix(lit * 0.88, light.sky_horizon, smoothstep(65.0, 320.0, far) * 0.78)
        lit = mix(haze, lit, g['Worn'])
        lit = mix(lit, vec3(luma(lit)), g['Grey']) * light.exposure
        film = mix(lit, lit / (lit + 0.68) * 1.42, 0.42)
        g['Color'] = to_linear(mix(lit, film, g['Film']))
    return g


def vivid_of(k, amount, top):
    return clamp(mix(vec3(luma(k.base)), k.base, amount), 0.0, top)


def toybox_original(k):
    return k.game


def cel_toon(k):
    s1 = smoothstep(-0.12, -0.04, k.ndotl)
    s2 = smoothstep(0.32, 0.40, k.ndotl)
    toon = mix(0.42, mix(0.78, 1.1, s2), s1)
    band = smoothstep(0.30, 0.36, k.rim_l * k.edge) * k.rim_on
    return (k.base * (k.ambient * 0.45 + k.sun_col * toon * 0.85)) * mix(0.85, 1.0, k.ao) \
        + k.rim_col * band * 0.8 + vec3(smoothstep(0.62, 0.7, k.edge) * 0.10 * s1) + k.base * k.glow


def soft_pastel(k):
    wrap = clamp((k.ndotl + 0.65) / 1.65)
    fill = mix(k.horizon, k.top, k.hemi) * 0.7 + val((0.12, 0.1, 0.14))
    pastel = mix(k.base, (0.96, 0.9, 0.95), 0.3)
    return (pastel * (fill + k.sun_col * wrap * 0.62) + val((1.0, 0.9, 0.96)) * (power(k.edge, 2.5) * 0.3)) * mix(0.8, 1.0, k.ao) \
        + k.rim_col * k.rim_soft * 0.5 + pastel * k.glow


def studio_pbr(k):
    diff = vmax(k.ndotl, 0.0)
    wrap = clamp((k.ndotl + 0.15) / 1.15)
    spec = power(k.ndoth, mix(128.0, 12.0, k.rough)) * mix(0.3, 0.95, k.metal)
    amb = mix(k.ambient, vec3(luma(k.ambient)), 0.8) * 0.36
    key = k.base * (amb + k.sun_col * mix(wrap, diff, 0.6) * 1.2)
    return (key + mix(vec3(1.0), k.base, k.metal) * spec * k.sun_col) * k.ao \
        + (k.rim_col + val((0.25, 0.3, 0.38))) * k.rim_l * power(k.edge, 2.2) * 1.4 + k.base * k.glow


def golden_rim(k):
    wrap = clamp((k.ndotl + 0.25) / 1.25)
    back = clamp(0.4 - k.ndotl)
    rim = val((1.5, 0.82, 0.32)) * (power(k.edge, 2.0) * (0.5 + 0.7 * back) + smoothstep(0.45, 0.75, k.rim_l * k.edge) * 0.8)
    shade = mix((0.22, 0.14, 0.24), (1.1, 0.86, 0.62), wrap)
    return (k.base * (k.ambient * 0.25 + shade * 0.95) + rim) * k.ao + k.base * k.glow


def spirit_glow(k):
    core = val((0.32, 0.66, 1.0))
    tint = mix(core, (1.0, 0.84, 0.48), smoothstep(0.45, 0.85, luma(k.base)))
    wrap = clamp((k.ndotl + 0.5) / 1.5)
    body = mix(k.base, tint, mix(0.25, 0.72, k.worn))
    around = mix(mix(k.ambient, (0.6, 0.7, 1.0), 0.6), vec3(1.0), k.worn)
    return body * (0.45 + 0.55 * wrap) * around + core * (power(k.edge, 1.8) * mix(0.3, 1.3, k.worn)) + body * k.glow


def clay_sculpt(k):
    clay = k.filled = mix(k.base, (0.70, 0.62, 0.56), k.worn)
    wrap = clamp((k.ndotl + 0.4) / 1.4)
    amb = mix(k.ambient, vec3(luma(k.ambient)), 0.7)
    sheen = power(k.edge, 3.0) * 0.12 + power(k.ndoth, 24.0) * 0.08
    return (clay * (amb * 0.7 + k.sun_col * wrap * 0.95) + vec3(sheen)) * mix(0.45, 1.0, clamp(k.occlusion)) \
        + k.rim_col * k.rim_soft * 0.8


def fortnite_hero(k):
    sat = vivid_of(k, 1.35, 1.3)
    b1 = smoothstep(-0.06, 0.0, k.ndotl)
    b2 = smoothstep(0.45, 0.51, k.ndotl)
    tone = mix(0.5, mix(0.88, 1.12, b2), b1)
    warm = mix((1.08, 1.0, 0.9), k.sun_col, 0.5)
    light = mix(val((0.52 * 0.85, 0.56 * 0.85, 0.95 * 0.85)), warm, b1) * tone
    hi = smoothstep(0.7, 0.75, power(k.ndoth, mix(70.0, 16.0, k.rough))) * b1 * 0.35
    band = smoothstep(0.5, 0.56, k.edge) * (0.55 + 0.45 * k.rim_on)
    tint = mix((0.6, 0.92, 1.25), k.rim_col + 0.3, 0.35 * k.rim_on)
    return (sat * (light + k.ambient * 0.12) + vec3(hi)) * mix(0.8, 1.0, k.ao) + tint * band * 0.55 + sat * k.glow


def arcane_painterly(k):
    a = sin(k.p.y * 19.0 + k.uv.x * 24.0 + k.p.x * 7.0)
    b = cos(k.p.x * 23.0 - k.uv.y * 21.0 + k.p.z * 11.0)
    brush = (a * 0.6 + b * 0.4) * 0.07
    nd = k.ndotl + brush
    plane = mix(0.24, mix(0.56, mix(0.9, 1.12, smoothstep(0.6, 0.76, nd)), smoothstep(0.2, 0.38, nd)), smoothstep(-0.2, -0.02, nd))
    light = mix((1.12, 0.92, 0.74), k.sun_col, 0.4)
    lit = mix((0.16, 0.26, 0.34), light, plane)
    spec = smoothstep(0.68, 0.82, power(k.ndoth, 20.0) + brush * 1.2) * mix(0.14, 0.6, k.metal)
    rim = val((0.95, 0.5, 0.36)) * (smoothstep(0.62, 0.8, k.edge) * 0.45 * (0.4 + 0.6 * k.rim_on))
    vivid = vivid_of(k, 1.15, 1.2)
    return (vivid * lit + light * spec + rim) * mix(0.55, 1.0, k.ao) + vivid * k.glow


def spider_verse_ink(k):
    sat = vivid_of(k, 1.4, 1.3)
    b1 = smoothstep(-0.05, 0.03, k.ndotl)
    b2 = smoothstep(0.42, 0.5, k.ndotl)
    shade = mix(0.42, mix(0.86, 1.15, b2), b1)
    tint = mix((0.62, 0.42, 0.95), vec3(1.0), b1)
    rim = val((0.06, 0.51, 0.6)) * (smoothstep(0.55, 0.62, k.edge) * (1.0 - b1 * 0.5))
    return (sat * k.sun_col * shade * tint + rim) * mix(0.85, 1.0, k.ao) + sat * k.glow


def anime(k):
    cel = smoothstep(-0.04, 0.02, k.ndotl)
    warm = exp(vabs(k.ndotl) * -12.0) * 0.3
    shadow = mix((0.62, 0.6, 0.82), k.top * 0.8 + 0.2, 0.3)
    light = mix(shadow, k.sun_col * 1.06 + 0.04, cel) + val((1.0, 0.5, 0.38)) * warm
    spec = smoothstep(0.6, 0.66, power(k.ndoth, mix(42.0, 16.0, k.rough))) * mix(0.25, 0.6, k.metal) * cel
    band = smoothstep(0.6, 0.66, k.edge) * (0.5 + 0.5 * cel)
    rim = mix((1.0, 0.96, 0.92), k.rim_col + 0.4, 0.4 * k.rim_on)
    return (k.base * light * 1.05 + vec3(spec)) * mix(0.86, 1.0, k.ao) + rim * band * 0.35 + k.base * k.glow


def ghibli_gouache(k):
    paper = sin(k.p.x * 31.0 + k.p.z * 27.0) * cos(k.p.y * 29.0) * 0.04
    wrap = clamp((k.ndotl + 0.58 + paper) / 1.58)
    edge = mix(1.0, 0.85, smoothstep(0.55, 0.90, k.edge))
    sun = mix(val((0.464, 0.544, 0.688)), (1.12, 1.0, 0.8), smoothstep(0.25, 0.65, wrap))
    soft = mix(k.base, vec3(luma(k.base)), -0.12) * 0.92 + val((0.05, 0.045, 0.03))
    return (soft * sun * edge + k.ground * soft * 0.14) * mix(0.8, 1.0, k.ao) + k.rim_col * k.rim_soft * 0.35 + soft * k.glow


def cartoon_2d(k):
    gamma = power(vivid_of(k, 1.3, 1.0), 1.0 / 2.2)
    peak = vmax(vmax(gamma.r, gamma.g), vmax(gamma.b, 0.02))
    stepped = vmax(floor(peak * 5.0 + 0.5) / 5.0, 0.2)
    flat = power(gamma * (stepped / peak), 2.2)
    tone = mix((0.55, 0.55, 0.75), vec3(1.08), smoothstep(-0.01, 0.02, k.ndotl))
    return flat * tone + flat * vmin(k.glow, 2.5)


def grey_tone(k):
    light = clamp((k.ndotl + 0.35) / 1.35)
    tone = mix(sqrt(luma(k.base)), 0.5, 0.3)
    g = clamp(0.04 + tone * 0.55 + light * 0.5) * mix(0.8, 1.0, k.ao)
    return vec3(g + k.rim_soft * luma(k.rim_col) * 0.3) + k.base * k.glow * 0.25


def sketch_color(k):
    vivid = vivid_of(k, 1.2, 1.1)
    return vivid * mix((0.6, 0.6, 0.72), (1.08, 1.04, 1.0), smoothstep(-0.15, 0.25, k.ndotl)) + vivid * k.glow * 0.4


def noir(k):
    shade = smoothstep(-0.04, 0.12, k.ndotl)
    spec = smoothstep(0.5, 0.7, power(k.ndoth, mix(70.0, 16.0, k.rough))) * 0.35
    l = luma(k.base)
    g = mix(0.03, 0.95, shade) * (0.2 + 0.9 * l) + spec * shade
    rim = smoothstep(0.18, 0.4, k.rim_l * k.edge) * (0.5 + 0.5 * luma(k.rim_col)) * k.rim_on
    return vec3(g + rim * 0.9 + k.glow * l * 0.6)


def neon_pop(k):
    pop = vivid_of(k, 1.8, 1.4)
    hue = normalize(vmax(pop, 0.02) + val((0.05, 0.0, 0.12))) * 1.2
    cel = smoothstep(-0.02, 0.08, k.ndotl)
    tint = mix((0.2, 0.95, 1.2), (1.2, 0.25, 0.95), smoothstep(-0.3, 0.3, k.ndotl))
    neon = mix(tint, hue, 0.35) * smoothstep(0.45, 0.8, k.edge)
    return pop * mix((0.08, 0.06, 0.16), k.sun_col * 0.55, cel) + neon * 1.1 + pop * k.glow * 1.5


def watercolor(k):
    grain = sin(k.p.x * 37.0 + k.p.y * 23.0) * sin(k.p.z * 31.0 - k.p.y * 17.0) * 0.05
    wrap = clamp((k.ndotl + 0.7 + grain) / 1.7)
    wash = mix(k.base, vec3(luma(k.base)), -0.15)
    light = mix(val((0.4464, 0.504, 0.6336)), (1.08, 1.0, 0.90), smoothstep(0.15, 0.85, wrap))
    pool = mix(1.0, 0.78, smoothstep(0.45, 0.95, k.edge))
    return (wash * light * pool + wash * k.ambient * 0.12) * mix(0.8, 1.0, k.ao) \
        + k.rim_col * k.rim_soft * 0.5 + wash * k.glow * 0.5


def pixel_art(k):
    band = floor(clamp(k.ndotl * 0.5 + 0.6, 0.0, 0.999) * 3.0) / 2.0
    vivid = vivid_of(k, 1.25, 1.1)
    return vivid * (mix((0.32, 0.34, 0.5), k.sun_col * 1.05, band) + k.ambient * 0.25) \
        + k.rim_col * (step(0.3, k.rim_l * k.edge) * k.rim_on * 0.7) + vivid * k.glow * 0.6


def oil_paint(k):
    wrap = clamp((k.ndotl + 0.4) / 1.4)
    sat = vivid_of(k, 1.15, 1.3)
    spec = power(k.ndoth, mix(48.0, 10.0, k.rough)) * 0.25 * wrap
    return (sat * (mix((0.3, 0.34, 0.5), (1.1, 0.98, 0.84), wrap) * k.sun_col * 0.95 + k.ambient * 0.3) + vec3(spec)) \
        * mix(0.7, 1.0, k.ao) + k.rim_col * k.rim_soft * 0.7 + sat * k.glow


def retro_crt(k):
    return clamp(mix(vec3(luma(k.game)), k.game, 1.25), 0.0, 4.0) * 1.08


def van_gogh(k):
    # The ground coat between the strokes, and the strokes: a wide wrap and wet ridges.
    coat = k.base * (k.sun_col * clamp((k.ndotl + 0.6) * 0.625) * 0.95 + k.ambient * 0.6) * mix(0.65, 0.95, k.ao) + k.base * k.glow
    coat = mix(k.game, coat, k.worn)
    wrap = vmax((k.ndotl + 0.6) * 0.625, 0.0)
    sky = mix(k.ground, k.top, k.hemi) + vec3(k.ndotv * 0.4)
    wet = (power(k.ndoth, 7.0) * 0.05 + power(k.ndoth, 42.0) * 0.22) * (0.25 + 0.75 * wrap)
    colour = k.base * mix(0.7, 1.0, clamp(k.occlusion))
    paint = colour * (k.sun_col * wrap * 1.15 + sky * 0.75) + k.sun_col * wet + k.horizon * (power(k.edge, 2.0) * 0.12) \
        + k.rim_col * (colour + 0.15) * (k.rim_l * k.edge * k.edge * 0.8) + k.base * k.glow
    return mix(coat, paint, k.paint)


def soft_studio(k):
    wrap = clamp((k.ndotl + 0.55) / 1.55)
    key = k.sun_col * (wrap * wrap * 0.6 + wrap * 0.4)
    amb = mix(k.ambient, vec3(luma(k.ambient)), 0.65) * 0.95 + 0.08
    spec = power(k.ndoth, mix(64.0, 10.0, k.rough)) * mix(0.18, 0.55, k.metal) + power(k.ndoth, 6.0) * 0.05
    return (k.base * (amb * 0.95 + key * 0.95) + mix(vec3(1.0), k.base, k.metal) * spec * k.sun_col) * k.ao \
        + k.rim_col * k.rim_soft * mix(vec3(0.55), k.base + 0.35, 0.5) * 1.6 + k.base * k.glow


def ink_outline(k):
    lit_side = smoothstep(-0.02, 0.04, k.ndotl + (k.occlusion - 1.0) * 0.25)
    flat = k.base * (k.ambient * 0.35 + k.sun_col * 0.95) + k.base * k.glow
    ink = val((0.025, 0.025, 0.04)) + k.rim_col * (smoothstep(0.35, 0.42, k.rim_l * k.edge) * 0.8)
    return mix(ink + k.base * k.glow, flat, lit_side)


def dreamy_glow(k):
    pastel = mix(k.base, (0.92, 0.88, 0.95), 0.28)
    wrap = clamp((k.ndotl + 0.8) / 1.8)
    fill = mix(k.horizon, k.top, k.hemi) * 0.5 + val((0.22, 0.2, 0.26))
    haze = val((0.45, 0.387, 0.414)) * power(k.edge, 2.4)
    rim = k.rim_col * (k.rim_l * power(k.edge, 1.2) * 2.2) + val((0.35, 0.273, 0.182)) * power(k.edge, 3.0)
    return pastel * (fill + k.sun_col * wrap * 0.7) * mix(0.85, 1.0, k.ao) + haze + rim + pastel * k.glow * 1.2


SURFACES = {
    'Original': toybox_original, 'CelToon': cel_toon, 'SoftPastel': soft_pastel, 'StudioPbr': studio_pbr, 'GoldenRim': golden_rim,
    'SpiritGlow': spirit_glow, 'ClaySculpt': clay_sculpt, 'FortniteHero': fortnite_hero, 'ArcanePainterly': arcane_painterly,
    'SpiderVerseComic': spider_verse_ink, 'AnimeCel': anime, 'GhibliGouache': ghibli_gouache, 'Cartoon2D': cartoon_2d,
    'Sketch': grey_tone, 'SketchColor': sketch_color, 'Noir': noir, 'NeonPop': neon_pop, 'Watercolor': watercolor,
    'PixelArt': pixel_art, 'OilPaint': oil_paint, 'InkWash': grey_tone, 'RetroCrt': retro_crt, 'VanGogh': van_gogh,
    'SoftStudio': soft_studio, 'InkOutline': ink_outline, 'DreamyGlow': dreamy_glow,
}
GREY = ('Sketch', 'Noir', 'InkWash')
NO_FILM = ('Cartoon2D', 'Sketch', 'InkWash', 'InkOutline')
NO_GLITTER = ('ClaySculpt',) + GREY
LESS_FILL = ('Cartoon2D', 'InkOutline')


def build_surfaces(lights):
    """"Toybox Style": takes a part's textures, gives the chosen style's surface."""
    shading, finish = build_shading(lights), build_finish(lights)
    groups = []
    for _, name, label, about in STYLES:
        with Group(SH, label, SURFACE_INPUTS, [('Color', 'c')], about) as g:
            own = {n: g[n] for n, *_ in SURFACE_INPUTS}
            sh = use(shading)
            for n, x in own.items():
                put(sh.inputs[n], x)
            k = outs(sh)
            k.rough, k.metal, k.glow = own['Roughness'], own['Metallic'], own['Glow']
            k.occlusion, k.uv, k.worn, k.paint = own['Occlusion'], own['UV'], own['Worn'], own['Paint']
            end = use(finish, Lit=SURFACES[name](k), Fill_Amount=0.6 if name in LESS_FILL else 1.0, Grey=float(name in GREY),
                      Film=float(name not in NO_FILM), Glitter_Amount=float(name not in NO_GLITTER))
            for n, x in dict(own, **{'Base Color': getattr(k, 'filled', own['Base Color'])}).items():
                put(end.inputs[n], x)
            for n, x in (('Ambient', k.ambient), ('AO', k.ao), ('N', k.n), ('View', k.view), ('P', k.p)):
                put(end.inputs[n], x)
            g['Color'] = outs(end).color
        groups.append(g)
    extra = [('Alpha', 'f', 1.0)] + ([] if SINGLE else [('Blender Material', 's')])
    about = 'The %s style' % STYLES[0][2] if SINGLE else 'Every render style; scene["toybox_style"] picks one'
    with Group(SH, 'Toybox Style', SURFACE_INPUTS + extra, [('Surface', 's')], about) as g:
        own = {n: g[n] for n, *_ in SURFACE_INPUTS}
        chosen = None if SINGLE else style_index()
        looks = []
        for sub in groups:
            nd = use(sub)
            for n, x in own.items():
                put(nd.inputs[n], x)
            looks.append(V(nd.outputs[0], 3))
        emit = node('ShaderNodeEmission', {'Color': looks[0] if SINGLE else pick(chosen, looks + [looks[0]]), 'Strength': 1.0})
        clear = node('ShaderNodeBsdfTransparent')
        shown = CUR.tree.nodes.new('ShaderNodeMixShader')
        put(shown.inputs[0], g['Alpha'])
        CUR.tree.links.new(clear.outputs[0], shown.inputs[1])
        CUR.tree.links.new(emit.outputs[0], shown.inputs[2])
        if SINGLE:
            CUR.tree.links.new(shown.outputs[0], CUR.sink.inputs['Surface'])
        else:
            either = CUR.tree.nodes.new('ShaderNodeMixShader')
            put(either.inputs[0], op('greater', chosen, PLAIN - 0.5))
            CUR.tree.links.new(shown.outputs[0], either.inputs[1])
            CUR.tree.links.new(CUR.source.outputs['Blender Material'], either.inputs[2])
            CUR.tree.links.new(either.outputs[0], CUR.sink.inputs['Surface'])
    return g


def style_material(mat, mesh, style):
    """Puts the "Toybox Style" group between a material's textures and its output."""
    tree = mat.node_tree
    end = next((n for n in tree.nodes if n.bl_idname == 'ShaderNodeOutputMaterial'), None)
    plain = next((n for n in tree.nodes if n.bl_idname == 'ShaderNodeBsdfPrincipled'), None)
    if not end or not plain:
        return
    own = {k: mat.get(k) for k in ('skyGlow', 'skyGlitter', 'skyWorn', 'skySurface', 'skyAlpha')}
    with Wiring(tree):
        nd = CUR.tree.nodes.new('ShaderNodeGroup')
        nd.node_tree = style.tree
        nd.name = nd.label = 'Toybox Style'
        nd.width = 220.0
        nd.location = (end.location.x - 20.0, end.location.y - 260.0)
        end.location.x += 260.0
        colour = plain.inputs['Base Color']
        put(nd.inputs['Base Color'], V(colour.links[0].from_socket, 3) if colour.is_linked else tuple(colour.default_value)[:3])
        picture = next((n for n in tree.nodes if n.bl_idname == 'ShaderNodeTexImage' and n.image and not n.image.name.endswith(('_Surface', '_Glow'))), None)
        names = {a.name for a in mesh.attributes}
        uvs = [u.name for u in mesh.uv_layers]

        def column(made, x, y):
            made.location = (nd.location.x + x, nd.location.y + y)
            return made

        uv = None
        if uvs:
            uv = column(node('ShaderNodeUVMap', uv_map=uvs[0]), -260.0, -420.0)
            put(nd.inputs['UV'], V(uv.outputs[0], 3))
        if '_KID_AO' in names:
            ao = column(node('ShaderNodeAttribute', attribute_name='_KID_AO'), -260.0, -260.0)
            put(nd.inputs['Occlusion'], V(ao.outputs['Fac'] if 'Fac' in ao.outputs else ao.outputs['Factor']))
        nd.inputs['Worn'].default_value = 1.0 if own['skyWorn'] else 0.0
        if own['skyGlitter']:
            nd.inputs['Glitter'].default_value = tuple(own['skyGlitter'])
        surface = next((n for n in tree.nodes if n.bl_idname == 'ShaderNodeTexImage' and n.image and n.image.name.endswith('_Surface')), None)
        glow = V(const=0.0)
        if own['skySurface'] and surface:
            part = column(node('ShaderNodeSeparateColor', {0: V(surface.outputs['Color'], 3)}), -260.0, -80.0)
            put(nd.inputs['Roughness'], V(part.outputs[1]))
            put(nd.inputs['Metallic'], V(part.outputs[2]))
            glow = column(node('ShaderNodeMath', {0: V(part.outputs[0]), 1: 1.25}, operation='POWER'), -90.0, -80.0)
            glow = column(node('ShaderNodeMath', {0: V(glow.outputs[0]), 1: float(own['skyGlow'])}, operation='MULTIPLY'), -90.0, -240.0)
            glow = V(glow.outputs[0])
            put(nd.inputs['Glow'], glow)
        alpha = V(const=1.0)
        if picture and own['skyAlpha'] == 'MASK':
            alpha = V(column(node('ShaderNodeMath', {0: V(picture.outputs['Alpha']), 1: 0.42}, operation='GREATER_THAN'), -90.0, -560.0).outputs[0])
        elif picture and own['skyAlpha'] == 'BLEND':
            alpha = V(picture.outputs['Alpha'])
        coat = STROKE_LOOK
        if coat and len(uvs) > 0:
            paint = column(outside(coat), -480.0, -700.0)
            put(nd.inputs['Paint'], V(paint.outputs['Paint']))
            put(nd.inputs['Normal'], V(paint.outputs['Normal'], 3))
            put(paint.inputs['Glow'], glow)
            paint.inputs['Keep Glow'].default_value = 1.0 if mat.get('skyKeepGlow') else 0.0
            put(paint.inputs['Alpha'], alpha)
            put(paint.inputs['Color'], V(colour.links[0].from_socket, 3) if colour.is_linked else tuple(colour.default_value)[:3])
            put(nd.inputs['Base Color'], V(paint.outputs['Color'], 3))
            alpha = V(paint.outputs['Alpha'])
        else:
            geo = column(node('ShaderNodeNewGeometry'), -260.0, -700.0)
            put(nd.inputs['Normal'], V(geo.outputs['Normal'], 3))
        put(nd.inputs['Alpha'], alpha)
        if not SINGLE:
            tree.links.new(plain.outputs[0], nd.inputs['Blender Material'])
        tree.links.new(nd.outputs[0], end.inputs['Surface'])
    mat.use_backface_culling = False
    # Each pixel is either drawn or not, so see-through layers never sort wrongly.
    mat.surface_render_method = 'DITHERED'


def outside(group):
    nd = CUR.tree.nodes.new('ShaderNodeGroup')
    nd.node_tree = group.tree
    nd.name = nd.label = group.tree.name
    return nd
