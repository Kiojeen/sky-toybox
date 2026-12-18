# Sky and stand.


def backdrop(light, t):
    """The backdrop at height `t` of the picture (0 bottom, 1 top)."""
    if SKY['background'] in ('solid', 'gradient'):
        return mix(SKY['backdrop_bottom'], SKY['backdrop_top'], t)
    low = mix(light.ground * 0.85, light.sky_horizon, smoothstep(0.0, 0.42, t))
    return mix(low, light.sky_top, smoothstep(0.35, 1.0, t)) * light.exposure


def build_world(lights):
    world = bpy.data.worlds.new('SkyStudioWorld')
    bpy.context.scene.world = world
    if world.node_tree is None:
        world.use_nodes = True
    world.node_tree.nodes.clear()
    with Wiring(world.node_tree):
        end = CUR.tree.nodes.new('ShaderNodeOutputWorld')
        light = outs(use(lights))
        where = node('ShaderNodeTexCoord')
        seen = to_linear(backdrop(light, V(where.outputs['Window'], 3).y))
        # What lights the scene when Blender's own materials are chosen.
        up = V(where.outputs['Generated'], 3).z
        around = mix(light.ground, mix(light.sky_horizon, light.sky_top, smoothstep(0.0, 0.6, up)), smoothstep(-0.2, 0.1, up))
        if REALM:
            around = realm_backdrop(to_realm(V(where.outputs['Generated'], 3)))
        if REALM_SKY:
            seen = around
        mine = V(node('ShaderNodeLightPath').outputs['Is Camera Ray'])
        bg = node('ShaderNodeBackground', {'Color': mix(around, seen, mine), 'Strength': 1.0})
        CUR.tree.links.new(bg.outputs[0], end.inputs['Surface'])
        tidy(world.node_tree)


# The stand belongs to the backdrop: this pass tells the compositor where it is.
STAND_PASS = 'Stand'


def stand_color(light, r):
    """The stand `r` app units from its middle, with the soft shadow under the kid."""
    return mix(light.ground, light.sky_horizon * 0.65, 0.25) * (1.0 - exp(r * r * -0.24) * 0.45) * light.exposure


def build_stand(lights, look, strokes):
    """The studio's round stand."""
    place, turn, size = SKY['pedestal']
    rings = [(5.6, -0.18), (5.9, -0.4), (6.4, -0.4), (6.7, -0.75)]
    steps = 96
    verts = [(0.0, 0.0, rings[0][1] / UNITS)]
    for r, h in rings:
        verts += [(math.cos(i / steps * math.tau) * r / UNITS, math.sin(i / steps * math.tau) * r / UNITS, h / UNITS) for i in range(steps)]
    faces = [(0, 1 + i, 1 + (i + 1) % steps) for i in range(steps)]
    for k in range(len(rings) - 1):
        a = 1 + k * steps
        faces += [(a + i, a + i + steps, a + (i + 1) % steps + steps, a + (i + 1) % steps) for i in range(steps)]
    mesh = bpy.data.meshes.new('Stand')
    mesh.from_pydata(verts, [], faces)
    mat = bpy.data.materials.new('Stand')
    if mat.node_tree is None:
        mat.use_nodes = True
    mat.node_tree.nodes.clear()
    with Wiring(mat.node_tree):
        end = CUR.tree.nodes.new('ShaderNodeOutputMaterial')
        light = outs(use(lights))
        # It is slightly see-through: the pad, then the foot below it, then the sky.
        at = V(node('ShaderNodeTexCoord').outputs['Object'], 3) * UNITS
        way = V(node('ShaderNodeVectorTransform', {'Vector': V(node('ShaderNodeNewGeometry').outputs['Incoming'], 3)}, vector_type='VECTOR',
                     convert_from='WORLD', convert_to='OBJECT').outputs[0], 3)
        below = at - way * ((at.z + 0.75) / vmax(way.z, 0.02))
        r, r2 = length(at * (1.0, 1.0, 0.0)), length(below * (1.0, 1.0, 0.0))
        cover, cover2 = smoothstep(7.2, 6.7, r) * 0.82, smoothstep(7.2, 6.7, r2) * 0.82
        if SKY['background'] == 'transparent':
            c = mix(stand_color(light, r2), stand_color(light, r), cover)
            cover = 1.0 - (1.0 - cover) * (1.0 - cover2)
        else:
            sky = backdrop(light, V(node('ShaderNodeTexCoord').outputs['Window'], 3).y)
            c = mix(mix(sky, stand_color(light, r2), cover2), stand_color(light, r), cover)
            cover = val(1.0)
        grey = val(0.0)
        if SINGLE:
            grey = val(1.0 if CHOSEN in GREY else 0.0)
        else:
            chosen = style_index()
            for i, name, *_ in STYLES:
                if name in GREY:
                    grey = grey + op('less', vabs(chosen - i), 0.5)
        c = mix(c, vec3(luma(c)), grey)
        emit = node('ShaderNodeEmission', {'Color': to_linear(c), 'Strength': 1.0})
        shown = CUR.tree.nodes.new('ShaderNodeMixShader')
        put(shown.inputs[0], cover)
        CUR.tree.links.new(node('ShaderNodeBsdfTransparent').outputs[0], shown.inputs[1])
        CUR.tree.links.new(emit.outputs[0], shown.inputs[2])
        CUR.tree.links.new(shown.outputs[0], end.inputs['Surface'])
        mark = CUR.tree.nodes.new('ShaderNodeOutputAOV')
        mark.aov_name = STAND_PASS
        mark.inputs['Value'].default_value = 1.0
        tidy(mat.node_tree)
    mat.surface_render_method = 'DITHERED'
    mat.use_backface_culling = True
    mesh.materials.append(mat)
    obj = bpy.data.objects.new('Stand', mesh)
    obj.location = place
    obj.rotation_euler = (0.0, 0.0, math.radians(turn))
    obj.scale = (size,) * 3
    bpy.context.scene.collection.objects.link(obj)
    if ENV and STROKES:
        paint = painted_material('Painted Stand', look, lights, lambda light: stand_color(light, length(attribute('stroke_root') * (UNITS, UNITS, 0.0))))
        paint_on(obj, strokes, paint=paint)
