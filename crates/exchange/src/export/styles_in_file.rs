//! A .blend holds every render style or only the scene's own, as the export was asked.

use super::blender::write_blender_script;
use super::*;
use crate::scene::*;
use data::look::RenderStyle;
use std::sync::Arc;

fn scratch(name: &str) -> PathBuf {
    let root = std::path::absolute(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    root.join("target/tests").join(format!("export {name}"))
}

fn scene(style: RenderStyle, styles: BlendStyles) -> ExportSceneData {
    let tex = Arc::new((2, 2, vec![200u8, 100, 50, 255, 40, 90, 200, 255, 200, 100, 50, 255, 90, 200, 40, 255]));
    ExportSceneData {
        meshes: vec![ExportMesh {
            name: "Body".into(),
            positions: vec![[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 16.0, 0.0], [-1.0, 16.0, 0.0]],
            normals: vec![[0.0, 0.0, -1.0]; 4],
            uvs: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            indices: vec![0, 2, 1, 0, 3, 2],
            base_color_rgba: [1.0; 4],
            diffuse_tex_name: "Tex".into(),
            diffuse_rgba: Some(tex),
            ..Default::default()
        }],
        render_style_id: style.id(),
        render_style_name: style.label().into(),
        blend_styles: styles,
        ..Default::default()
    }
}

/// The line of the script that holds the scene, as Blender reads it.
fn header(scene: &ExportSceneData, name: &str) -> String {
    let dir = scratch(name);
    fs::create_dir_all(&dir).unwrap();
    let py = dir.join("s.py");
    write_blender_script(&dir.join("s_for_blender.glb"), &py, scene).unwrap();
    let text = fs::read_to_string(&py).unwrap();
    let _ = fs::remove_dir_all(&dir);
    text.lines().nth(1).unwrap().to_string()
}

#[test]
fn the_script_is_told_which_styles_to_build() {
    let all = header(&scene(RenderStyle::Noir, BlendStyles::All), "styles all");
    assert!(all.contains("\"single_style\":false"), "{all}");
    for s in RenderStyle::ALL {
        assert!(all.contains(&format!("\"{}\"", s.name())), "{} is missing", s.name());
    }

    let one = header(&scene(RenderStyle::Noir, BlendStyles::Chosen), "styles one");
    assert!(one.contains("\"single_style\":true"), "{one}");
    assert!(one.contains(&format!("\"style\":{}", RenderStyle::Noir.id())), "{one}");
    for s in RenderStyle::ALL.into_iter().filter(|s| *s != RenderStyle::Noir) {
        assert!(!one.contains(&format!("\"{}\"", s.name())) && !one.contains(&format!("\"{}\"", s.label())), "{} is in the file", s.name());
    }
    assert!(one.contains("\"Noir\""));

    // A style the app does not know has nothing to keep alone.
    let odd = ExportSceneData { render_style_id: 4000, blend_styles: BlendStyles::Chosen, ..scene(RenderStyle::Noir, BlendStyles::Chosen) };
    assert!(header(&odd, "styles odd").contains("\"single_style\":false"));
}

/// What Blender finds in a saved file.
const INSPECT: &str = r#"
import bpy, json, sys
scene = bpy.context.scene
trees = list(bpy.data.node_groups) + [m.node_tree for m in bpy.data.materials if m.node_tree] + [w.node_tree for w in bpy.data.worlds if w.node_tree]
comp = scene.compositing_node_group
out = {
    'groups': sorted(g.name for g in bpy.data.node_groups),
    'property': 'toybox_style' in scene,
    'texts': [t.name for t in bpy.data.texts],
    'switches': sum(1 for t in trees for n in t.nodes if n.bl_idname == 'GeometryNodeIndexSwitch' or n.name == 'Chosen Style'),
    'blender_inputs': sum(1 for g in bpy.data.node_groups for n in g.interface.items_tree if n.item_type == 'SOCKET' and n.name == 'Blender Material'),
    'style_drivers': sum(1 for c in trees + list(bpy.data.lights) for f in (c.animation_data.drivers if c.animation_data else [])
                         for v in f.driver.variables if v.targets[0].data_path == '["toybox_style"]'),
    'bad_links': sum(1 for t in trees for l in t.links if not l.is_valid),
    'compositor': comp.name if comp else None,
    'picture_nodes': [n.node_tree.name for n in comp.nodes if n.bl_idname == 'CompositorNodeGroup'] if comp else [],
    'modifiers': sum(len(o.modifiers) for o in bpy.data.objects),
}
scene.render.resolution_x = scene.render.resolution_y = 48
scene.render.resolution_percentage = 100
scene.render.filepath = sys.argv[sys.argv.index('--') + 1]
scene.render.image_settings.file_format = 'PNG'
scene.eevee.taa_render_samples = 4
bpy.ops.render.render(write_still=True)
print('FOUND ' + json.dumps(out))
"#;

/// Builds a .blend from `scene` with the real Blender, and returns what is in it, its size in
/// bytes and the seconds the export and the opening took.
fn build_and_open(blender: &Path, scene: &ExportSceneData, name: &str) -> (serde_json::Value, u64, f32, f32) {
    let dir = scratch(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let target = dir.join("Kid.blend");
    let t0 = std::time::Instant::now();
    let done = export_scene_with(scene, ExportFormat::BlenderBundle, &target, true, || Some(blender.to_path_buf()), std::time::Duration::from_secs(600), &Progress::default())
        .unwrap_or_else(|e| panic!("{name}: {e:#}"));
    let build = t0.elapsed().as_secs_f32();
    assert!(done.note.is_none() && done.path == target, "{done:?}");
    let size = fs::metadata(&target).unwrap().len();
    let py = dir.join("inspect.py");
    fs::write(&py, INSPECT).unwrap();
    let shot = dir.join("shot.png");
    let t0 = std::time::Instant::now();
    let run = std::process::Command::new(blender)
        .args(["--background", "--factory-startup", "--disable-autoexec", "--python-exit-code", "1"])
        .arg(&target)
        .arg("--python")
        .arg(&py)
        .arg("--")
        .arg(&shot)
        .output()
        .unwrap();
    let open = t0.elapsed().as_secs_f32();
    let log = String::from_utf8_lossy(&run.stdout).into_owned() + &String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success() && !log.contains("Traceback"), "{name}: {log}");
    assert!(shot.is_file(), "{name} did not draw: {log}");
    let found = log.lines().find_map(|l| l.strip_prefix("FOUND ")).unwrap_or_else(|| panic!("{name}: {log}"));
    let found = serde_json::from_str(found).unwrap();
    eprintln!("{name}: {size} bytes, built in {build:.1} s, opened and drawn in {open:.1} s");
    let _ = fs::remove_dir_all(&dir);
    (found, size, build, open)
}

fn names(v: &serde_json::Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

/// All styles: every picture group and the switch. One style: its group, wired straight in, and
/// nothing that would switch it.
#[test]
fn a_blend_holds_every_style_or_only_the_chosen_one() {
    let Some(blender) = find_blender_executable() else {
        eprintln!("SKIPPED a_blend_holds_every_style_or_only_the_chosen_one: Blender not found");
        return;
    };
    let version = std::process::Command::new(&blender).arg("--version").output().unwrap();
    if String::from_utf8_lossy(&version.stdout).lines().next().is_some_and(|l| !l.contains("Blender 5")) {
        eprintln!("SKIPPED a_blend_holds_every_style_or_only_the_chosen_one: needs Blender 5");
        return;
    }
    let (all, all_size, ..) = build_and_open(&blender, &scene(RenderStyle::Noir, BlendStyles::All), "styles in file all");
    let groups = names(&all["groups"]);
    for s in RenderStyle::ALL {
        assert!(groups.contains(&format!("{} Picture", s.label())), "no picture group for {}", s.label());
        assert!(groups.contains(&s.label().to_string()), "no surface group for {}", s.label());
    }
    assert!(groups.contains(&"Toybox Style Compositor".to_string()) && groups.contains(&"Toybox Style".to_string()));
    assert_eq!(all["property"], true);
    assert!(all["switches"].as_u64().unwrap() > 0, "{all}");
    assert_eq!(names(&all["texts"]), ["toybox_style_panel.py"]);
    assert_eq!(all["picture_nodes"].as_array().unwrap().len(), RenderStyle::ALL.len());
    assert!(all["blender_inputs"].as_u64().unwrap() > 0, "Blender's own materials are still a choice");
    assert!(all["style_drivers"].as_u64().unwrap() > 0);
    assert!(groups.contains(&"Brush Strokes".to_string()));

    // One style that has no strokes, and Van Gogh, whose strokes are the one thing built differently.
    for style in [RenderStyle::Noir, RenderStyle::VanGogh] {
        let name = format!("styles in file one {}", style.name());
        let (one, size, ..) = build_and_open(&blender, &scene(style, BlendStyles::Chosen), &name);
        let groups = names(&one["groups"]);
        let pictures: Vec<&String> = groups.iter().filter(|g| g.ends_with(" Picture")).collect();
        assert_eq!(pictures, [&format!("{} Picture", style.label())], "{groups:?}");
        assert!(groups.contains(&style.label().to_string()), "{groups:?}");
        for s in RenderStyle::ALL.into_iter().filter(|s| *s != style) {
            assert!(!groups.contains(&s.label().to_string()), "{} is in the file", s.label());
        }
        assert_eq!(one["property"], false, "no property to switch");
        assert_eq!(one["switches"], 0, "no switch");
        assert_eq!(one["blender_inputs"], 0, "no Blender Lights to fall back on");
        assert_eq!(one["style_drivers"], 0, "nothing reads the style property");
        assert!(one["texts"].as_array().unwrap().is_empty(), "no panel text");
        assert_eq!(one["bad_links"], 0);
        assert_eq!(one["compositor"], "Toybox Style Compositor");
        assert_eq!(one["picture_nodes"].as_array().unwrap().len(), 1);
        // Strokes are built only for the style that shows them.
        assert_eq!(groups.contains(&"Brush Strokes".to_string()), style == RenderStyle::VanGogh, "{groups:?}");
        assert!(size < all_size, "{size} against {all_size} bytes");
    }
}
