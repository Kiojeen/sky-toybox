# The file: model, lights, camera, styles.

PANEL = '''# Optional: press Run Script for the style list in the 3D view's sidebar (N) > Sky.
# The same list is always under Scene > Custom Properties.
import bpy


class SKY_PT_style(bpy.types.Panel):
    bl_label = 'Render Style'
    bl_space_type = 'VIEW_3D'
    bl_region_type = 'UI'
    bl_category = 'Sky'

    def draw(self, context):
        if 'toybox_style' in context.scene:
            self.layout.prop(context.scene, '["toybox_style"]', text='')


def register():
    bpy.utils.register_class(SKY_PT_style)


def unregister():
    bpy.utils.unregister_class(SKY_PT_style)


if __name__ == '__main__':
    register()
'''


def add_sun(name, toward, color, energy):
    data = bpy.data.lights.new(name, type='SUN')
    data.color = color
    data.energy = energy
    data.angle = math.radians(8.0)
    obj = bpy.data.objects.new(name, data)
    # A sun shines down its local -Z: point +Z at the light.
    obj.rotation_euler = Vector(toward).normalized().to_track_quat('Z', 'Y').to_euler('XYZ')
    bpy.context.scene.collection.objects.link(obj)
    return obj


def add_camera():
    scene = bpy.context.scene
    target = bpy.data.objects.new('CameraTarget', None)
    target.location = SKY['target']
    target.empty_display_size = 0.1
    scene.collection.objects.link(target)
    data = bpy.data.cameras.new('ToyboxCamera')
    # The app's field of view is vertical: fit the sensor to the height so it matches.
    data.sensor_fit = 'VERTICAL'
    data.lens_unit = 'FOV'
    data.angle_y = SKY['fov']
    # A realm's clouds hang kilometres away.
    corners = [o.matrix_world @ Vector(c) for o in scene.objects if o.type == 'MESH' for c in o.bound_box]
    far = max([(c - Vector(SKY['eye'])).length for c in corners], default=0.0)
    data.clip_start = 0.05
    data.clip_end = min(max(far * 1.25, 500.0), 400000.0)
    cam = bpy.data.objects.new('ToyboxCamera', data)
    cam.location = SKY['eye']
    scene.collection.objects.link(cam)
    track = cam.constraints.new(type='TRACK_TO')
    track.target = target
    track.track_axis = 'TRACK_NEGATIVE_Z'
    track.up_axis = 'UP_Y'
    scene.camera = cam


def build_file(styled):
    global STROKE_LOOK
    bpy.ops.wm.read_factory_settings(use_empty=True)
    # Without this the importer adds a ball to the file and draws every bone as one.
    plain_bones = 'disable_bone_shape' in bpy.ops.import_scene.gltf.get_rna_type().properties
    result = bpy.ops.import_scene.gltf(filepath=GLB, **({'disable_bone_shape': True} if plain_bones else {}))
    if 'FINISHED' not in result:
        raise RuntimeError('glTF import failed: %s' % (result,))
    scene = bpy.context.scene
    for engine in ('BLENDER_EEVEE', 'BLENDER_EEVEE_NEXT'):
        try:
            scene.render.engine = engine
            break
        except TypeError:
            pass
    scene.unit_settings.system = 'METRIC'
    scene.unit_settings.scale_length = 1.0
    # The app shows colours as they are, without a filmic curve.
    scene.view_settings.view_transform = 'Standard'
    scene.view_settings.look = 'None'
    scene.render.film_transparent = SKY['background'] == 'transparent'
    if hasattr(scene.eevee, 'taa_render_samples'):
        scene.eevee.taa_render_samples = 32
    for obj in list(scene.objects):
        if obj.type in ('CAMERA', 'LIGHT'):
            bpy.data.objects.remove(obj, do_unlink=True)
    for rig in scene.objects:
        if rig.type == 'ARMATURE':
            rig.data.display_type = 'STICK'
    add_camera()
    suns = [add_sun(*s) for s in SKY['suns']]

    meshes = [o for o in scene.objects if o.type == 'MESH']
    if styled:
        if not SINGLE:
            scene['toybox_style'] = STYLE_ID
            items = [(name, label, about, '', i) for i, name, label, about in STYLES]
            items.append(('Blender', 'Blender Lights', "Blender's own materials, lit by the lights in the file", '', PLAIN))
            scene.id_properties_ui('toybox_style').update(items=items, default=STYLE_ID, description="The app's render style")
        lights = build_lights(suns[0])
        if STROKES:
            STROKE_LOOK = build_stroke_look(brush_picture(), SKY.get('brush_marks', 1))
        style = build_surfaces(lights)
        strokes = build_kid_strokes() if STROKES else None
        over_set = build_set_strokes() if STROKES else None
        over_sea = build_set_strokes(sea=True) if STROKES and REALM else None
        if REALM:
            build_realm()
        ready = set()
        for obj in meshes:
            for mat in obj.data.materials:
                if mat in ready:
                    continue
                ready.add(mat)
                if mat.get('skyLevel') and REALM:
                    realm_material(mat)
                else:
                    style_material(mat, obj.data, style)
            if not STROKES or not obj.data.materials:
                continue
            kind = obj.data.materials[0].get('skyLevel') if REALM else None
            if kind and kind not in PAINTED:
                continue
            if obj.data.materials[0].get('skyWorn'):
                paint_on(obj, strokes, obj.data.materials[0].get('skyStroke') or 0.04)
            else:
                paint_on(obj, over_sea if kind == 'Water' else over_set)
        # Only Blender's own lights cast shadows; a realm would fill the shadow memory for nothing.
        # One sun's shadows fit there; three overflow it.
        for sun in suns[1:]:
            sun.data.use_shadow = False
        for sun in suns[:1]:
            if SINGLE:
                sun.data.use_shadow = False
            else:
                driven(sun.data, 'use_shadow', None, 'style > %.1f' % (PLAIN - 0.5), style=('SCENE', scene, '["toybox_style"]'))
        build_world(lights)
        if SKY['pedestal']:
            build_stand(lights, STROKE_LOOK, over_set)
        if STROKES and (ENV or REALM_SKY):
            build_sky_strokes(STROKE_LOOK, lights)
        build_compositor()
        if not SINGLE:
            text = bpy.data.texts.new('toybox_style_panel.py')
            text.write(PANEL)
    else:
        world = bpy.data.worlds.new('SkyStudioWorld')
        scene.world = world
        world.color = SKY['look']['sky_horizon']

    for screen in bpy.data.screens:
        for area in screen.areas:
            if area.type == 'VIEW_3D':
                for space in area.spaces:
                    if space.type == 'VIEW_3D':
                        space.shading.type = 'RENDERED'
                        if hasattr(space.shading, 'use_compositor'):
                            space.shading.use_compositor = 'ALWAYS'
                        space.clip_start, space.clip_end = 0.05, scene.camera.data.clip_end
                        if space.region_3d:
                            space.region_3d.view_perspective = 'CAMERA'
    bpy.ops.wm.save_as_mainfile(filepath=OUT, check_existing=False)
    print('Saved', OUT)


def main():
    # The app shows a line that starts with TOYBOX_NOTE to the user.
    if not STYLED:
        print("TOYBOX_NOTE The render styles need Blender 5.0 or newer (this is %s), so the file has plain materials." % bpy.app.version_string)
        return build_file(False)
    try:
        build_file(True)
    except Exception:
        import traceback
        traceback.print_exc()
        print("TOYBOX_NOTE The render styles could not be built in Blender %s, so the file has plain materials." % bpy.app.version_string)
        build_file(False)


main()
