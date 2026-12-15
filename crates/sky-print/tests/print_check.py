"""Looks at files written by the print_check example in Blender.

blender -b --factory-startup --python crates/sky-print/tests/print_check.py -- \
    target/print_check/figure.3mf target/print_check/figure color front three face stand

Counts what Blender itself calls non-manifold and renders one PNG per view. `color` shows the
file's colours, `clay` one grey that brings out the shape.
"""

import sys
import xml.etree.ElementTree as ET
import zipfile

import bmesh
import bpy
from mathutils import Vector

src, out, mode, *views = sys.argv[sys.argv.index("--") + 1:]
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


def read_3mf(path):
    core = "{http://schemas.microsoft.com/3dmanufacturing/core/2015/02}"
    material = "{http://schemas.microsoft.com/3dmanufacturing/material/2015/02}"
    with zipfile.ZipFile(path) as z:
        assert z.testzip() is None
        root = ET.fromstring(z.read("3D/3dmodel.model"))
    assert root.get("unit") == "millimeter"
    colors = [c.get("color") for c in root.iter(material + "color")]
    colors += [c.get("displaycolor") for c in root.iter(core + "base")]
    linear = lambda v: v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
    colors = [[linear(int(c[i:i + 2], 16) / 255) for i in (1, 3, 5)] + [1] for c in colors]
    place = {i.get("objectid"): [float(v) for v in i.get("transform").split()] for i in root.iter(core + "item")}
    for obj in root.iter(core + "object"):
        x, y, z = place[obj.get("id")][9:]
        points = [(float(v.get("x")) + x, float(v.get("y")) + y, float(v.get("z")) + z) for v in obj.iter(core + "vertex")]
        tris = list(obj.iter(core + "triangle"))
        m = bpy.data.meshes.new(obj.get("name"))
        m.from_pydata(points, [], [[int(t.get(k)) for k in ("v1", "v2", "v3")] for t in tris])
        layer = m.color_attributes.new("Color", "FLOAT_COLOR", "CORNER")
        layer.data.foreach_set("color", [v for t in tris for _ in range(3) for v in colors[int(t.get("p1"))]])
        scene.collection.objects.link(bpy.data.objects.new(obj.get("name"), m))


if src.endswith(".3mf"):
    read_3mf(src)
elif src.endswith(".stl"):
    bpy.ops.wm.stl_import(filepath=src)
else:
    bpy.ops.wm.obj_import(filepath=src, up_axis="Z", forward_axis="Y")

lo, hi = Vector((1e9,) * 3), Vector((-1e9,) * 3)
for ob in [o for o in scene.objects if o.type == "MESH"]:
    m = ob.data
    bm = bmesh.new()
    bm.from_mesh(m)
    if src.endswith(".obj"):
        # Colour borders are written with doubled vertices.
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.0)
    edges = sum(not e.is_manifold for e in bm.edges)
    flipped = sum(not e.is_contiguous for e in bm.edges)
    verts = sum(not v.is_manifold for v in bm.verts)
    print(f"MESH {ob.name}: {len(bm.verts)} vertices, {len(bm.faces)} faces, non-manifold edges {edges},",
          f"vertices {verts}, flipped {flipped}, volume {bm.calc_volume(signed=True):.1f} mm3")
    bm.free()
    for v in m.vertices:
        w = ob.matrix_world @ v.co
        lo = Vector(map(min, lo, w))
        hi = Vector(map(max, hi, w))
    mat = bpy.data.materials.new("m")
    mat.use_nodes = True
    shader = mat.node_tree.nodes["Principled BSDF"]
    shader.inputs["Roughness"].default_value = 0.6
    if mode == "color" and m.color_attributes:
        node = mat.node_tree.nodes.new("ShaderNodeVertexColor")
        node.layer_name = m.color_attributes[0].name
        mat.node_tree.links.new(node.outputs["Color"], shader.inputs["Base Color"])
    else:
        shader.inputs["Base Color"].default_value = (0.62, 0.6, 0.57, 1)
    m.materials.clear()
    m.materials.append(mat)
print(f"BOUNDS {lo[:]} {hi[:]}")

scene.render.engine = "BLENDER_EEVEE"
scene.view_settings.view_transform = "Standard"
scene.render.resolution_x, scene.render.resolution_y = 900, 1000
scene.world = bpy.data.worlds.new("w")
scene.world.use_nodes = True
sky = scene.world.node_tree.nodes["Background"]
sky.inputs[0].default_value, sky.inputs[1].default_value = (0.35, 0.4, 0.5, 1), 0.5
for way, energy in [((0.6, 0.9, -0.8), 2.6), ((-0.9, 0.3, -0.3), 0.8)]:
    sun = bpy.data.lights.new("sun", "SUN")
    sun.energy, sun.angle = energy, 0.05
    ob = bpy.data.objects.new("sun", sun)
    ob.rotation_euler = Vector(way).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(ob)

camera = bpy.data.cameras.new("camera")
camera.type, camera.clip_end = "ORTHO", 5000
eye = scene.camera = bpy.data.objects.new("camera", camera)
scene.collection.objects.link(eye)
middle, size = (lo + hi) / 2, hi - lo
at = lambda share: Vector((middle.x, middle.y, lo.z + size.z * share))
# Direction to the camera, what it looks at, share of the figure in view.
VIEWS = {
    "front": ((0, -1, 0.12), middle, 1.05),
    "three": ((-0.7, -1, 0.35), middle, 1.05),
    "back": ((0.5, 1, 0.25), middle, 1.05),
    "side": ((1, 0, 0.1), middle, 1.05),
    "top": ((0, -0.3, 1), middle, 1.05),
    "below": ((0.3, -1, -0.7), middle, 1.05),
    "face": ((-0.25, -1, 0.05), at(0.84), 0.36),
    "feet": ((-0.3, -1, 0.5), at(0.08), 0.42),
    "stand": ((-0.15, -1, 0.55), at(0.08), 0.56),
}
for view in views:
    way, target, share = VIEWS[view]
    way = Vector(way).normalized()
    eye.location = target + way * size.length * 2
    eye.rotation_euler = (-way).to_track_quat("-Z", "Y").to_euler()
    camera.ortho_scale = max(size) * 1.08 * share
    scene.render.filepath = f"{out}_{view}.png"
    bpy.ops.render.render(write_still=True)
