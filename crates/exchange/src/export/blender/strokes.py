# Van Gogh's strokes.
#
# Thick ribbons of paint over every surface, each in one colour taken from the texture under its
# root, cut to the outline of a brush mark and lit by its ridges.

VAN_GOGH = next((s[0] for s in STYLES if s[1] == 'VanGogh'), None)
STROKE_LOOK = None
GN = 'GeometryNodeTree'


def packed_picture(name, data):
    """A picture that is numbers rather than colours, from its PNG in text form."""
    img = bpy.data.images.new(name, 1, 1)
    raw = base64.b64decode(data)
    img.pack(data=raw, data_len=len(raw))
    img.source = 'FILE'
    img.colorspace_settings.name = 'Non-Color'
    img.alpha_mode = 'CHANNEL_PACKED'
    return img


def brush_picture():
    """The game's brush marks side by side: bristle slope in red and green, outline in blue."""
    data = SKY.get('brush')
    if not data:
        return None
    img = packed_picture('SkyBrushMarks', data)
    img.use_fake_user = True
    return img


def attribute(name):
    nd = node('ShaderNodeAttribute', attribute_name=name)
    return V(nd.outputs['Vector'], 3)


def build_stroke_look(brush, marks):
    """On a ribbon: its one colour, its cut-out and its ridges. Elsewhere it changes nothing."""
    inputs = [('Color', 'c', (0.8, 0.8, 0.8)), ('Alpha', 'f', 1.0), ('Glow', 'f', 0.0), ('Keep Glow', 'f', 0.0)]
    outputs = [('Color', 'c'), ('Alpha', 'f'), ('Paint', 'f'), ('Normal', 'v')]
    with Group(SH, 'Brush Stroke', inputs, outputs, 'The paint of one Van Gogh stroke') as g:
        paint = attribute('stroke_on').x
        rnd, at = attribute('stroke_rnd'), attribute('stroke_brush')
        geo = node('ShaderNodeNewGeometry')
        flat = V(geo.outputs['Normal'], 3)
        flip = vec3(step(0.5, rnd.x), step(0.5, rnd.y), 0.0)
        uv = mix(at, 1.0 - at, flip)
        if brush:
            tex = node('ShaderNodeTexImage', {0: vec2((floor(rnd.z * (marks - 0.001)) + clamp(uv.x, 0.01, 0.99)) / marks, uv.y)},
                       extension='EXTEND')
            tex.image = brush
            mark = V(tex.outputs['Color'], 3)
            cover, slope = step(0.5, mark.z), (mark * 2.0 - 1.0) * (1.0 - 2.0 * flip) * 1.5
        else:
            lane = uv.x * 9.0 + rnd.z * 20.0
            rag = sin(uv.x * 34.0 + rnd.z * 40.0) * 0.5 + sin(uv.x * 71.0 + rnd.x * 9.0) * 0.5
            cover = step(vabs(uv.y - 0.5) + rag * 0.035 + power(vabs(uv.x - 0.5) * 2.0, 4.0) * 0.12, 0.46) \
                * step(vabs(uv.x - 0.5) + sin(uv.y * 9.0 + rnd.y * 20.0) * 0.02, 0.45)
            slope = vec3(sin(lane * 10.0) * 0.45 + sin(lane * 4.3) * 0.25, 0.0, 0.0)

        def to_world(v):
            nd = node('ShaderNodeVectorTransform', {'Vector': v}, vector_type='NORMAL', convert_from='OBJECT', convert_to='WORLD')
            return V(nd.outputs[0], 3)
        n = normalize(to_world(attribute('stroke_n')))
        n = n * (1.0 - 2.0 * op('less', dot(n, V(geo.outputs['Incoming'], 3)), 0.0))
        along = normalize(to_world(attribute('stroke_dir')))
        ridged = normalize(normalize(cross(n, along)) * slope.x + along * slope.y + n)
        g['Normal'] = mix(flat, ridged, paint)
        g['Paint'] = paint
        g['Alpha'] = g['Alpha'] * mix(1.0, cover * (1.0 - g['Keep Glow'] * step(0.12, g['Glow'])), paint)
        # The paint is mixed a little differently for every stroke, in steps the eye finds equal.
        hsv = node('ShaderNodeHueSaturation', {0: 0.5 + (rnd.x - 0.5) * 0.05, 1: 1.08 + (rnd.y - 0.5) * 0.3,
                                               2: 1.0 + (rnd.z - 0.5) * 0.22, 3: 1.0, 4: power(g['Color'], 1.0 / 2.2)})
        g['Color'] = mix(g['Color'], power(V(hsv.outputs[0], 3), 2.2), paint)
    return g


def field(name, vector=True):
    nd = node('GeometryNodeInputNamedAttribute', {0: name}, data_type='FLOAT_VECTOR' if vector else 'FLOAT')
    return V(nd.outputs[0], 3 if vector else 1)


def wire(kind, inputs=None, **props):
    """A geometry node; sockets given directly are linked as they are."""
    nd = CUR.tree.nodes.new(kind)
    for k, v in props.items():
        setattr(nd, k, v)
    for k, v in (inputs or {}).items():
        if isinstance(v, bpy.types.NodeSocket):
            CUR.tree.links.new(v, nd.inputs[k])
        elif isinstance(v, (str, bool)):
            nd.inputs[k].default_value = v
        else:
            put(nd.inputs[k], v)
    return nd


def store(geometry, name, v, domain='POINT'):
    v = val(v)
    kind = 'FLOAT_VECTOR' if v.n == 3 else 'FLOAT'
    return wire('GeometryNodeStoreNamedAttribute', {0: geometry, 2: name, 3: v}, data_type=kind, domain=domain).outputs[0]


def random3(seed):
    nd = node('FunctionNodeRandomValue', {0: (0.0, 0.0, 0.0), 1: (1.0, 1.0, 1.0), 'Seed': seed}, data_type='FLOAT_VECTOR')
    return V(nd.outputs[0], 3)


def position():
    return V(node('GeometryNodeInputPosition').outputs[0], 3)


def ribbons(points, material, segments, lift):
    """A strip for every point, along its `stroke_dir`, `stroke_size` = (length, width, bend)."""
    grid = wire('GeometryNodeMeshGrid', {0: 1.0, 1: 1.0, 2: 2, 3: segments + 1})
    strip = store(grid.outputs[0], 'stroke_brush', V(grid.outputs[1], 3))
    strip = wire('GeometryNodeInstanceOnPoints', {0: points, 2: strip}).outputs[0]
    strip = wire('GeometryNodeRealizeInstances', {0: strip}).outputs[0]
    at, size, n, along = field('stroke_brush'), field('stroke_size'), field('stroke_n'), field('stroke_dir')
    t = at.y
    side = cross(n, along)
    p = field('stroke_root') + along * size.x * (t - 0.5) + side * ((at.x - 0.5) * size.y + size.z * size.x * t * (1.0 - t))
    return strip, p, n * size.y * lift(t), material


def finish_ribbons(strip, p, material):
    strip = wire('GeometryNodeSetPosition', {0: strip, 2: p}).outputs[0]
    strip = wire('GeometryNodeSetShadeSmooth', {0: strip, 2: True}).outputs[0]
    strip = store(strip, 'stroke_on', 1.0)
    return wire('GeometryNodeSetMaterial', {0: strip, 2: material}).outputs[0]


def smooth_ground():
    """1 unless Van Gogh is shown: a number when the file holds one style, a node when it holds all."""
    if SINGLE:
        return 0.0 if CHOSEN == 'VanGogh' else 1.0
    return op('greater', vabs(style_index() - VAN_GOGH), 0.5)


def stroke_switch(plain, painted):
    """`painted` geometry while Van Gogh is the chosen style."""
    if SINGLE:
        # Van Gogh is the only style: the strokes are always there.
        CUR.tree.links.new(painted, CUR.sink.inputs['Geometry'])
        return
    on = vabs(style_index() - VAN_GOGH)
    nd = wire('GeometryNodeSwitch', {0: op('less', on, 0.5), 1: plain, 2: painted}, input_type='GEOMETRY')
    CUR.tree.links.new(nd.outputs[0], CUR.sink.inputs['Geometry'])


def downhill(n, p, seed):
    """Strokes run down the cloth, wandering to either side."""
    down = val((0.0, 0.0, -1.0)) - n * (n.z * -1.0)
    q = p * UNITS * 0.55
    wander = sin(q.x * 0.83 + sin(q.z * 0.61) * 1.7) + sin(q.z * 0.47 + q.y * 0.9 + cos(q.x * 0.5))
    turn = wander * 0.55 + (seed - 0.5) * 0.5
    down = normalize(down + val((1e-4, 0.0, 0.0)))
    return normalize(down * cos(turn) + cross(n, down) * sin(turn))


def build_kid_strokes():
    """Strokes over a worn part. They sit on the posed mesh and move with it."""
    with Group(GN, 'Brush Strokes', [('Geometry', 'g'), ('Width', 'f', 0.04)], [('Geometry', 'g')],
               'Van Gogh: ribbons of paint over the surface') as g:
        s = g.tree.interface.new_socket('Material', in_out='INPUT', socket_type='NodeSocketMaterial')
        mesh, material = CUR.source.outputs['Geometry'], CUR.source.outputs['Material']
        width = vmax(g['Width'], 0.002)
        n = V(node('GeometryNodeInputNormal').outputs[0], 3)
        # A single sheet is painted on both sides; a closed or lined one only outside.
        behind = wire('GeometryNodeRaycast', {0: mesh, 3: position() - n * width * 0.02, 4: -n, 5: 10.0})
        closed = op('mul', V(behind.outputs[0]), op('less', dot(V(behind.outputs[2], 3), n), 0.0))
        painted = []
        for seed, facing in ((3, 1.0), (8, -1.0)):
            where = {0: mesh, 4: 3.4 / (width * width * 3.6), 6: seed}
            if facing < 0.0:
                where[1] = op('less', closed, 0.5)
            spread = wire('GeometryNodeDistributePointsOnFaces', where)
            rnd = random3(seed + 20)
            out = V(spread.outputs[1], 3) * facing
            w = width * (0.75 + 0.5 * rnd.x)
            pts = store(spread.outputs[0], 'stroke_n', out)
            pts = store(pts, 'stroke_root', position())
            pts = store(pts, 'stroke_rnd', random3(seed + 40))
            pts = store(pts, 'stroke_dir', downhill(field('stroke_n'), position(), rnd.y))
            pts = store(pts, 'stroke_size', vec3(w * 3.6 * (0.75 + 0.5 * rnd.z), w, (rnd.y - 0.5) * 0.5))
            painted.append(pts)
        every = wire('GeometryNodeJoinGeometry')
        for pts in painted:
            CUR.tree.links.new(pts, every.inputs[0])
        rnd = field('stroke_rnd')
        # The tail end is lifted, so strokes overlap like shingles.
        strip, p, up, material = ribbons(every.outputs[0], material, 6, lambda t: 0.05 + (0.06 + 0.1 * rnd.x) * t)
        snug = wire('GeometryNodeProximity', {0: mesh, 2: p}, target_element='FACES')
        strip = finish_ribbons(strip, V(snug.outputs[0], 3) + up, material)
        both = wire('GeometryNodeJoinGeometry')
        CUR.tree.links.new(strip, both.inputs[0])
        CUR.tree.links.new(mesh, both.inputs[0])
        stroke_switch(mesh, both.outputs[0])
    return g


def camera_view(p):
    """`p` as the camera sees it: x right, y up (in half picture heights), z distance ahead."""
    cam = wire('GeometryNodeObjectInfo', {0: wire('GeometryNodeInputActiveCamera').outputs[0]}, transform_space='RELATIVE')
    undo = wire('FunctionNodeInvertRotation', {0: cam.outputs[2]})
    seen = V(wire('FunctionNodeRotateVector', {0: p - V(cam.outputs[1], 3), 1: undo.outputs[0]}).outputs[0], 3)
    lens = math.tan(bpy.context.scene.camera.data.angle_y * 0.5)
    ahead = -seen.z
    far = vmax(ahead, 1e-4) * lens
    return vec3(seen.x / far, seen.y / far, ahead), V(cam.outputs[1], 3), lens


def swirl(p, n):
    """Direction on the plane `n` that winds around the eddies of a noise."""
    def noise(q):
        return V(node('ShaderNodeTexNoise', {'Vector': q, 'Scale': 1.0, 'Detail': 0.0}, noise_dimensions='3D').outputs[0])
    here = noise(p)
    slope = vec3(noise(p + val((0.08, 0.0, 0.0))) - here, noise(p + val((0.0, 0.08, 0.0))) - here, noise(p + val((0.0, 0.0, 0.08))) - here)
    return cross(n, slope / 0.08)


def build_set_strokes(sea=False):
    """Strokes over scenery: as big in the picture near the camera as far away. `sea` is for
    endless flat sheets, whose few corners can't say where strokes are needed."""
    with Group(GN, 'Sea Strokes' if sea else 'Set Strokes', [('Geometry', 'g')], [('Geometry', 'g')], 'Van Gogh: paint over the set') as g:
        g.tree.interface.new_socket('Material', in_out='INPUT', socket_type='NodeSocketMaterial')
        mesh, material = CUR.source.outputs['Geometry'], CUR.source.outputs['Material']

        def stroke_length(p, eye, lens):
            size = vmax(length(p - eye), 0.3) * lens * 2.0 * 0.062
            return power(2.0, floor(op('div', V(node('ShaderNodeMath', {0: size, 1: 2.0}, operation='LOGARITHM').outputs[0]), 1.0) + 0.5))
        seen, eye, lens = camera_view(position())
        long = stroke_length(position(), eye, lens)
        toward = normalize(eye - position())
        if sea:
            at = random3(12)
            pts = wire('GeometryNodePoints', {0: 6000}).outputs[0]
            cam = wire('GeometryNodeObjectInfo', {0: wire('GeometryNodeInputActiveCamera').outputs[0]}, transform_space='RELATIVE')
            ray = vec3((at.x * 2.0 - 1.0) * 2.28 * lens, (at.y * 2.0 - 1.0) * 1.25 * lens, -1.0)
            ray = V(wire('FunctionNodeRotateVector', {0: ray, 1: cam.outputs[2]}).outputs[0], 3)
            hit = wire('GeometryNodeRaycast', {0: mesh, 3: eye, 4: ray, 5: 1.0e5})
            pts = store(pts, 'stroke_hit', V(hit.outputs[0]))
            pts = store(pts, 'stroke_n', V(hit.outputs[2], 3))
            pts = wire('GeometryNodeSetPosition', {0: pts, 2: V(hit.outputs[1], 3)}).outputs[0]
            n = field('stroke_n')
            hidden = step(field('stroke_hit', False), 0.5)
        else:
            close = step(0.0, seen.z + long * 2.0) * step(seen.z, 1.0e5)
            spread = wire('GeometryNodeDistributePointsOnFaces', {0: mesh, 4: vmin(4.2 / (long * long * 0.32), 4000.0) * close, 6: 5})
            pts = store(spread.outputs[0], 'stroke_n', V(spread.outputs[1], 3))
            n = field('stroke_n')
            hidden = vmax(vmax(step(1.9, vabs(seen.x) / 1.2), step(1.25, vabs(seen.y))), vmax(step(seen.z, 0.0), step(vabs(dot(n, toward)), 0.02)))
            # Nor what the thing itself hides: those strokes would stick out behind its edges.
            over = wire('GeometryNodeRaycast', {0: mesh, 3: position() + toward * long * 0.35, 4: toward, 5: length(eye - position())})
            hidden = vmax(hidden, op('mul', V(over.outputs[0]), 1.0))
        pts = wire('GeometryNodeDeleteGeometry', {0: pts, 1: hidden}, domain='POINT').outputs[0]
        rnd = random3(31)
        # Almost edge-on ground would show strokes as slivers: they turn a little to the eye.
        facing = n * (1.0 - 2.0 * op('less', dot(n, toward), 0.0))
        pts = store(pts, 'stroke_n', normalize(facing + toward * 0.25))
        pts = store(pts, 'stroke_root', position())
        pts = store(pts, 'stroke_rnd', random3(32))
        level = normalize(cross((0.0, 0.0, 1.0), n) + val((1e-3, 1e-3, 0.0)))
        run = swirl(position() / (long * 4.5), n) * 2.0 + level * 0.45 + cross(n, level) * ((rnd.x - 0.5) * 0.35)
        pts = store(pts, 'stroke_dir', normalize(run - n * dot(run, n) + val((1e-5, 0.0, 0.0))))
        # A stroke on ground that runs away from the eye is as broad in the picture as any other.
        along = field('stroke_dir')

        def flat(d):
            c = dot(d, toward)
            return vmax(sqrt(vmax(1.0 - c * c, 0.0)), 0.02 if sea else 0.5)
        pts = store(pts, 'stroke_size', vec3(long / flat(along), long * (0.27 + 0.1 * rnd.y) / flat(cross(n, along)), (rnd.z - 0.5) * 0.5))
        strip, p, up, material = ribbons(pts, material, 3, lambda t: 0.08 + 0.12 * t)
        # Nearer to the eye along its line of sight, so the ground's humps never swallow a stroke.
        p = p + up
        there = length(p - eye)
        p = eye + (p - eye) * (1.0 - vmin(field('stroke_size').x * 0.1 / vmax(there, 1e-3), 0.5))
        strip = finish_ribbons(strip, p, material)
        both = wire('GeometryNodeJoinGeometry')
        CUR.tree.links.new(strip, both.inputs[0])
        CUR.tree.links.new(mesh, both.inputs[0])
        stroke_switch(mesh, both.outputs[0])
    return g


def placed(v, kind):
    """`v` of the object in the world."""
    nd = node('ShaderNodeVectorTransform', {'Vector': v}, vector_type=kind, convert_from='OBJECT', convert_to='WORLD')
    return V(nd.outputs[0], 3)


def relief(c, ridge, toward):
    """Paint of colour `c` with its ridges lit from the side of the light."""
    view = V(node('ShaderNodeNewGeometry').outputs['Incoming'], 3)
    rake = normalize(val(toward) + cross((0.0, 0.0, 1.0), view) * 0.6 + val((0.0, 0.0, 0.5)))
    lit = dot(ridge, rake) - dot(normalize(attribute('stroke_n')), rake)
    wet = power(vmax(dot(ridge, normalize(rake + view)), 0.0), 40.0) * 0.1
    return c * (1.0 + lit * 0.85) + vec3(wet * (luma(c) + 0.05))


def painted_material(name, look, lights, colour):
    """Paint for what has no texture of its own: `colour` gives each stroke's colour."""
    mat = bpy.data.materials.new(name)
    if mat.node_tree is None:
        mat.use_nodes = True
    mat.node_tree.nodes.clear()
    with Wiring(mat.node_tree):
        end = CUR.tree.nodes.new('ShaderNodeOutputMaterial')
        light = outs(use(lights))
        paint = outside(look)
        put(paint.inputs['Color'], colour(light))
        c = relief(V(paint.outputs['Color'], 3), V(paint.outputs['Normal'], 3), light.sun_direction)
        emit = node('ShaderNodeEmission', {'Color': to_linear(c), 'Strength': 1.0})
        shown = CUR.tree.nodes.new('ShaderNodeMixShader')
        put(shown.inputs[0], V(paint.outputs['Alpha']))
        CUR.tree.links.new(node('ShaderNodeBsdfTransparent').outputs[0], shown.inputs[1])
        CUR.tree.links.new(emit.outputs[0], shown.inputs[2])
        CUR.tree.links.new(shown.outputs[0], end.inputs['Surface'])
        tidy(mat.node_tree)
    mat.surface_render_method = 'DITHERED'
    return mat


def build_sky_strokes(look, lights):
    """A sky of swirling strokes around the camera, coloured by the backdrop behind each."""
    def colour(light):
        if REALM_SKY:
            return to_display(realm_backdrop(to_realm(normalize(attribute('stroke_root') - val(SKY['eye'])))))
        return backdrop(light, attribute('stroke_height').x)
    mat = painted_material('Painted Sky', look, lights, colour)
    # Behind everything: a realm's cloud banks hang far away.
    reach, count = bpy.context.scene.camera.data.clip_end * 0.9 if REALM_SKY else 80.0, 20000
    with Group(GN, 'Painted Sky', [('Geometry', 'g')], [('Geometry', 'g')], 'Van Gogh: a sky of swirling strokes') as g:
        k = (V(node('GeometryNodeInputIndex').outputs[0]) + 0.5) / count
        z = 1.0 - 2.0 * k
        a = V(node('GeometryNodeInputIndex').outputs[0]) * 2.3999632
        ring = sqrt(vmax(1.0 - z * z, 0.0))
        way = vec3(cos(a) * ring, sin(a) * ring, z)
        pts = wire('GeometryNodePoints', {0: count, 1: way * reach}).outputs[0]
        seen, eye, _ = camera_view(position() + camera_spot())
        hidden = vmax(vmax(step(1.9, vabs(seen.x) / 1.2), step(1.3, vabs(seen.y))), step(seen.z, 0.0))
        pts = store(pts, 'stroke_height', clamp(seen.y * 0.5 + 0.5))
        pts = wire('GeometryNodeDeleteGeometry', {0: pts, 1: hidden}, domain='POINT').outputs[0]
        way = normalize(position())
        pts = store(pts, 'stroke_n', -way)
        pts = store(pts, 'stroke_rnd', random3(52))
        n, rnd = -way, random3(51)
        east = normalize(cross((0.0, 0.0, 1.0), n) + val((1e-4, 0.0, 0.0)))
        run = swirl(way * 3.1 + 4.0, n) * 2.4 + swirl(way * 7.0, n) * 0.6 + east * 0.4
        pts = store(pts, 'stroke_dir', normalize(run - n * dot(run, n) + val((1e-5, 0.0, 0.0))))
        pts = store(pts, 'stroke_size', vec3((0.062 + 0.026 * rnd.x) * reach, (0.0175 + 0.006 * rnd.y) * reach, (rnd.z - 0.5) * 0.35))
        pts = store(pts, 'stroke_root', position() * (1.0 + 0.02 * (rnd.z - 0.5)) + camera_spot())
        mine = CUR.tree.nodes.new('GeometryNodeSetMaterial')
        strip, p, up, _ = ribbons(pts, None, 3, lambda t: 0.0)
        strip = wire('GeometryNodeSetPosition', {0: strip, 2: p}).outputs[0]
        strip = store(strip, 'stroke_on', 1.0)
        CUR.tree.links.new(strip, mine.inputs[0])
        mine.inputs[2].default_value = mat
        stroke_switch(CUR.source.outputs['Geometry'], mine.outputs[0])
    mesh = bpy.data.meshes.new('PaintedSky')
    mesh.materials.append(mat)
    obj = bpy.data.objects.new('PaintedSky', mesh)
    obj.hide_select = True
    bpy.context.scene.collection.objects.link(obj)
    obj.modifiers.new('Painted Sky', 'NODES').node_group = g.tree
    return obj


def camera_spot():
    cam = node('GeometryNodeObjectInfo', transform_space='RELATIVE')
    if not cam.inputs[0].is_linked:
        CUR.tree.links.new(CUR.tree.nodes.new('GeometryNodeInputActiveCamera').outputs[0], cam.inputs[0])
    return V(cam.outputs[1], 3)


def paint_on(obj, group, width=None, paint=None):
    """Adds the strokes to an object; they show in the Van Gogh style only."""
    mod = obj.modifiers.new(group.tree.name, 'NODES')
    mod.node_group = group.tree
    ids = {i.name: i.identifier for i in group.tree.interface.items_tree if getattr(i, 'in_out', '') == 'INPUT'}
    values = {'Material': paint or obj.data.materials[0], **({'Width': width} if width else {})}
    for name, value in values.items():
        if hasattr(mod, 'properties'):
            getattr(mod.properties.inputs, ids[name]).value = value
        else:
            mod[ids[name]] = value
    mod.show_expanded = False
