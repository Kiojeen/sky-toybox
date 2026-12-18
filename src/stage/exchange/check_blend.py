"""Looks over the .blend it is started with: writes what it finds as JSON, then draws it in some
render styles (in the one it holds, when it was made for one style only).

    blender --background Kid.blend --python check_blend.py -- <out folder> <size> <style ids>
"""
import bpy, sys, json, math, os
out, size, styles = sys.argv[sys.argv.index("--") + 1:][:3]
size = int(size)
scene = bpy.context.scene
dg = bpy.context.evaluated_depsgraph_get()
r = {"autorun": bpy.app.autoexec_fail or bpy.context.preferences.filepaths.use_scripts_auto_execute}
# A file made for one style has no property to switch it.
switch = "toybox_style" in scene
r["style"] = scene["toybox_style"] if switch else None
r["choices"] = [[i[0], i[1], i[4]] for i in scene.id_properties_ui("toybox_style").as_dict()["items"]] if switch else []
r["texts"] = [t.name for t in bpy.data.texts]
r["groups"] = [g.name for g in bpy.data.node_groups]
r["bad_drivers"] = [[o.name, f.data_path] for c in (bpy.data.node_groups, bpy.data.objects, bpy.data.materials, bpy.data.worlds)
                    for o in c if o.animation_data for f in o.animation_data.drivers if not f.driver.is_valid or not f.is_valid]
r["compositor"] = scene.compositing_node_group.name if scene.compositing_node_group else None
r["images"] = [[i.name, i.size[0], i.size[1], i.packed_file is not None] for i in bpy.data.images if i.type == 'IMAGE']
r["bone_scale"] = max((abs(s - 1.0) for a in bpy.data.objects if a.type == 'ARMATURE' for b in a.pose.bones for s in b.matrix.to_scale()), default=0.0)
r["engine_lines"] = scene.render.use_freestyle
r["meshes"] = {}
for o in scene.objects:
    if o.type != 'MESH' or o.name.startswith(('Stand', 'PaintedSky')):
        continue
    mods = [m for m in o.modifiers if m.type == 'NODES']
    for m in mods:
        m.show_viewport = False
    dg.update()
    e = o.evaluated_get(dg)
    me = e.to_mesh()
    mw = e.matrix_world
    at = [mw @ v.co for v in me.vertices]
    turn = mw.to_3x3()
    good = total = 0.0
    corner = me.corner_normals
    for p in me.polygons:
        fn = turn @ p.normal
        for l in p.loop_indices:
            total += p.area
            good += p.area if fn.dot(turn @ corner[l].vector) > 0.0 else 0.0
    sums = [[g.weight for g in v.groups if g.weight > 0.0] for v in o.data.vertices] if o.vertex_groups else []
    mats = [s.material for s in o.material_slots]
    r["meshes"][o.name] = {
        "tris": len(me.loop_triangles) or sum(len(p.vertices) - 2 for p in me.polygons),
        "finite": all(math.isfinite(c) for v in at for c in v) and all(math.isfinite(c) for l in corner for c in l.vector),
        "lo": [min(v[i] for v in at) for i in range(3)], "hi": [max(v[i] for v in at) for i in range(3)],
        "normals_agree": good / total if total else 1.0,
        "influences": max((len(s) for s in sums), default=0),
        "weight_error": max((abs(sum(s) - 1.0) for s in sums), default=0.0),
        "materials": [m.name if m else None for m in mats],
        "styled": all(m and any(n.type == 'GROUP' and n.node_tree and n.node_tree.name.startswith(('Toybox Style', 'Realm')) for n in m.node_tree.nodes) for m in mats),
        "textures": [n.image.name if n.image else None for m in mats if m for n in m.node_tree.nodes if n.type == 'TEX_IMAGE'],
    }
    e.to_mesh_clear()
    for m in mods:
        m.show_viewport = True
scene.render.resolution_x = scene.render.resolution_y = size
scene.render.resolution_percentage = 100
scene.render.image_settings.file_format = 'PNG'
scene.eevee.taa_render_samples = 16
for s in [int(x) for x in styles.split(',')]:
    if switch:
        scene["toybox_style"] = s
    scene.update_tag()
    scene.render.filepath = os.path.join(out, "style %02d blender.png" % s)
    bpy.ops.render.render(write_still=True)
with open(os.path.join(out, "found.json"), "w") as f:
    json.dump(r, f)
