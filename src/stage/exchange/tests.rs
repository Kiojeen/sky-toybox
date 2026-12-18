//! Exports a dressed, posed kid and a small level the way the Export dialog does, and checks the
//! files, the .blend inside Blender. Skipped without the game, a graphics device or Blender.
//!
//! Blender draws a few small pictures in a few styles. `TOYBOX_BLEND_STYLES=all` compares every
//! render style (slow: each compiles shaders), `TOYBOX_BLEND_OUT=<folder>` keeps the files and
//! pictures.

use super::*;
use crate::core::project::Kid;
use crate::stage::capture::Picture;
use crate::stage::tests::{Bench, bench};
use glam::{Vec3, vec3};
use data::game::Progress;
use data::kid::catalog::{OutfitItem, OutfitSlot};
use data::look::RenderStyle;
use exchange::BlendStyles;
use exchange::export::{ExportFormat, export_scene_to, find_blender_executable, prepare_export_scene};
use film::model::ClipRef;
use render::stage::realm::light_level;

const CHECK_BLEND: &str = include_str!("check_blend.py");
/// Side of the pictures, in pixels.
const SIZE: usize = 360;
/// Pictures are compared as the mean colours of this many cells a side.
const GRID: usize = 12;

/// A dyed cape, hair and a held umbrella, frozen in the middle of a wave.
fn dress_and_pose(b: &mut Bench) {
    let items = &b.lib.outfits.as_ref().unwrap().items;
    let find = |slot: OutfitSlot, want: &dyn Fn(&OutfitItem) -> bool| {
        items.iter().find(|it| it.slot == slot && !slot.is_none_item(it) && want(it)).map(|it| it.name.clone())
    };
    let kid: &mut Kid = b.project.kid_mut().unwrap();
    if let Some(cape) = find(OutfitSlot::Wing, &|it| !it.raw.mask_tex.is_empty() && it.name.contains("Cape")) {
        kid.outfit.items.insert(OutfitSlot::Wing, cape);
        kid.outfit.primary.insert(OutfitSlot::Wing, [0.9, 0.1, 0.1]);
        kid.outfit.secondary.insert(OutfitSlot::Wing, [0.1, 0.2, 0.9]);
    }
    if let Some(hair) = find(OutfitSlot::Hair, &|it| !it.raw.mask_tex.is_empty()) {
        kid.outfit.items.insert(OutfitSlot::Hair, hair);
        kid.outfit.primary.insert(OutfitSlot::Hair, [0.1, 0.8, 0.2]);
    }
    if let Some(umbrella) = find(OutfitSlot::Prop, &|it| it.name.contains("Umbrella")) {
        kid.outfit.items.insert(OutfitSlot::Prop, umbrella);
        kid.pose.prop_in_hand = true;
    }
    let anims = &b.lib.anims.as_ref().unwrap().all_entries;
    let wave = anims
        .iter()
        .find(|e| e.is_animated() && e.name == "armWaveEmoteLoopLv1")
        .or_else(|| anims.iter().find(|e| e.is_animated() && e.frame_count() > 20))
        .expect("a clip");
    kid.play.clips = vec![ClipRef { pack: wave.pack_name.clone(), name: wave.name.clone() }];
    kid.play.paused = Some(0.45);
}

/// The live view from in front of the kid, with everything that moves by itself held still.
fn front(b: &mut Bench) -> Show {
    // The first frame of a scene puts the camera where the scene keeps it.
    b.frame(0.016);
    let feet = Vec3::from(b.project.kid().unwrap().at.offset);
    let camera = &mut b.stage.camera;
    (camera.yaw, camera.pitch, camera.distance) = (0.2, 0.08, 34.0);
    camera.target = feet + Vec3::Y * 7.8;
    // Long enough for the emote to blend in and for the eye to get used to a level's light.
    for _ in 0..12 {
        b.frame(0.5);
    }
    let mut show = b.frame(0.016);
    show.kids.iter_mut().for_each(|k| (k.wind, k.fade) = (None, None));
    show
}

fn app_picture(b: &mut Bench, show: &Show, to: &Path) -> Vec<Vec3> {
    let px = b.stage.picture(&b.gpu, &mut b.lib, &b.project, b.project.scene(), show, Picture::new(SIZE as u32, SIZE as u32)).unwrap();
    data::image::write_png(to, SIZE as u32, SIZE as u32, &px).unwrap();
    cell_means(&px)
}

fn blender_picture(out: &Path, style: RenderStyle) -> Vec<Vec3> {
    let png = std::fs::read(out.join(format!("style {:02} blender.png", style.id()))).unwrap();
    let (w, h, px) = data::image::decode_png_rgba(&png).unwrap();
    assert_eq!((w as usize, h as usize), (SIZE, SIZE));
    cell_means(&px)
}

fn cell_means(px: &[u8]) -> Vec<Vec3> {
    let mut sum = vec![Vec3::ZERO; GRID * GRID];
    for (i, p) in px.as_chunks::<4>().0.iter().enumerate() {
        sum[(i / SIZE) * GRID / SIZE * GRID + (i % SIZE) * GRID / SIZE] += vec3(p[0] as f32, p[1] as f32, p[2] as f32);
    }
    let per = (SIZE / GRID * (SIZE / GRID)) as f32;
    sum.into_iter().map(|c| c / per).collect()
}

/// Mean difference of two pictures, out of 255.
fn apart(a: &[Vec3], b: &[Vec3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (*a - *b).abs().element_sum() / 3.0).sum::<f32>() / a.len() as f32
}

/// Saves every format into `out`, as the dialog's worker does. Returns what the .blend holds.
fn export_all(b: &Bench, show: &Show, scenery: bool, styles: BlendStyles, out: &Path) -> ExportSceneData {
    let what = ExportParts { scenery, ..Default::default() };
    let gather = |blend: bool| {
        let mut scene = b.stage.export_scene(&b.lib, b.project.scene(), show, what).unwrap();
        if let Some(level) = b.stage.level_source(&b.gpu, &b.lib, b.project.scene(), show, what) {
            light_level(&mut scene, &level, blend, &Progress::default()).expect("the level's light");
        }
        scene
    };
    let (plain, mut full) = (gather(false), gather(true));
    full.blend_styles = styles;
    for format in ExportFormat::ALL {
        let scene = if format == ExportFormat::BlenderBundle { &full } else { &plain };
        let to = out.join(format!("Scene.{}", format.extension()));
        let done = export_scene_to(scene, format, &to, true).unwrap_or_else(|e| panic!("{format:?}: {e:#}"));
        assert!(done.note.is_none() && done.path == to && to.is_file(), "{done:?}");
    }
    full
}

/// Opens the .blend with scripts switched off, as Blender does with a file from elsewhere, and
/// returns what `check_blend.py` found.
fn check_blend(blender: &Path, out: &Path, styles: &[RenderStyle]) -> serde_json::Value {
    let py = out.join("check_blend.py");
    std::fs::write(&py, CHECK_BLEND).unwrap();
    let ids: Vec<String> = styles.iter().map(|s| s.id().to_string()).collect();
    let run = std::process::Command::new(blender)
        .args(["--background", "--factory-startup", "--disable-autoexec", "--python-exit-code", "1"])
        .arg(out.join("Scene.blend"))
        .arg("--python")
        .arg(&py)
        .arg("--")
        .arg(out)
        .args([SIZE.to_string(), ids.join(",")])
        .output()
        .expect("run blender");
    let log = String::from_utf8_lossy(&run.stdout).into_owned() + &String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success() && !log.contains("Error"), "{log}");
    serde_json::from_slice(&std::fs::read(out.join("found.json")).unwrap()).unwrap()
}

/// Where a test keeps its files, and whether they stay.
fn folder(name: &str) -> (PathBuf, bool) {
    let kept = std::env::var_os("TOYBOX_BLEND_OUT").map(PathBuf::from);
    let root = kept.clone().unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests"));
    let out = root.join(name);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    (out, kept.is_some())
}

/// The share of a mesh's area whose corner normals are on the side its triangles face.
fn agree(positions: &[Vec3], normals: &[Vec3], indices: &[u32]) -> f32 {
    let (mut good, mut total) = (0.0, 0.0);
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        let face = (b - a).cross(c - a);
        for i in t {
            total += face.length();
            good += if face.dot(normals[*i as usize]) > 0.0 { face.length() } else { 0.0 };
        }
    }
    if total > 0.0 { good / total } else { 1.0 }
}

/// A dressed kid in every format. In the .blend every mesh, material, texture, weight and normal
/// is sound, all render styles are there under their names, and changing the style changes the
/// picture into one like the app's.
#[test]
fn a_dressed_kid_exports_and_blender_draws_it_in_every_style() {
    let Some(mut b) = bench("kid export") else { return };
    let Some(blender) = find_blender_executable() else {
        eprintln!("SKIPPED kid export: Blender not found");
        return;
    };
    let (out, kept) = folder("kid export");
    dress_and_pose(&mut b);
    let mut show = front(&mut b);
    let mut styles = match std::env::var("TOYBOX_BLEND_STYLES").as_deref() {
        Ok("all") => RenderStyle::ALL.to_vec(),
        _ => vec![RenderStyle::Original, RenderStyle::CelToon, RenderStyle::Noir],
    };
    styles.sort_by_key(|s| s.id());
    let mut in_app = Vec::new();
    for s in &styles {
        show.style = *s;
        in_app.push(app_picture(&mut b, &show, &out.join(format!("style {:02} app.png", s.id()))));
    }

    show.style = RenderStyle::Noir;
    let scene = export_all(&b, &show, false, BlendStyles::All, &out);
    assert!(scene.look.pedestal.is_some(), "the studio's stand comes along");
    let ready = prepare_export_scene(&scene);
    let found = check_blend(&blender, &out, &styles);

    // Every style is there by name, and the file opens in the one picked in the app.
    assert_eq!(found["autorun"], false, "the file must work, and not complain, with scripts off");
    assert_eq!(found["style"], RenderStyle::Noir.id());
    let groups: Vec<&str> = found["groups"].as_array().unwrap().iter().map(|g| g.as_str().unwrap()).collect();
    for s in RenderStyle::ALL {
        assert!(groups.contains(&s.label()), "no material group for {}: {groups:?}", s.label());
        assert!(groups.contains(&format!("{} Picture", s.label()).as_str()), "no picture group for {}", s.label());
        let choice = serde_json::json!([s.name(), s.label(), s.id()]);
        assert!(found["choices"].as_array().unwrap().contains(&choice), "{choice} is not in the list");
    }
    assert_eq!(found["bad_drivers"], serde_json::json!([]));
    assert!(found["compositor"].is_string());
    assert_eq!(found["engine_lines"], false, "no Freestyle lines over everything");

    // Textures are inside the file and readable.
    let images = found["images"].as_array().unwrap();
    assert!(images.len() > 2);
    for i in images {
        assert!(i[1].as_u64().unwrap() > 0 && i[2].as_u64().unwrap() > 0 && i[3] == true, "image {i}");
    }

    // Some of the game's own meshes (the umbrella's ribs) have normals that face inwards: no part
    // may have more of them than its source.
    let catalog = b.lib.outfits.clone().unwrap();
    let game_normals = |part: &str| {
        let item = catalog.items.iter().find(|i| i.name == part || i.raw.mesh == part)?;
        let mesh = data::game::mesh::load_mesh_file(catalog.resolve_mesh_path(&item.raw.mesh)?).ok()?;
        Some(agree(&mesh.positions, &mesh.normals, &mesh.indices))
    };

    // One object and one styled material per exported part, the size and place it had here.
    let meshes = found["meshes"].as_object().unwrap();
    assert_eq!(meshes.len(), ready.meshes.len(), "{:?}", meshes.keys());
    assert!(found["bone_scale"].as_f64().unwrap() < 1e-3, "Blender bones can't hold a scale");
    let mut tris = 0;
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for (name, m) in meshes {
        tris += m["tris"].as_u64().unwrap() as usize;
        assert_eq!(m["finite"], true, "{name} has NaN");
        assert_eq!(m["materials"].as_array().unwrap().len(), 1, "{name}: {}", m["materials"]);
        assert_eq!(m["styled"], true, "{name} does not follow the style");
        assert!(m["textures"].as_array().unwrap().iter().all(|t| t.is_string()), "{name}: {}", m["textures"]);
        assert!(m["influences"].as_u64().unwrap() <= 4 && m["weight_error"].as_f64().unwrap() < 1e-3, "{name} weights: {m}");
        let want = game_normals(name).unwrap_or_else(|| panic!("{name} is not one of the game's meshes"));
        let got = m["normals_agree"].as_f64().unwrap() as f32;
        assert!(got > want - 0.02, "{name}: normals point into the surface: {got:.3}, {want:.3} in the game");
        let v = |k: &str| Vec3::from_array(std::array::from_fn(|i| m[k][i].as_f64().unwrap() as f32));
        lo = lo.min(v("lo"));
        hi = hi.max(v("hi"));
    }
    assert_eq!(tris, ready.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>());
    let (mut want_lo, mut want_hi) = (Vec3::MAX, Vec3::MIN);
    for m in &ready.meshes {
        for i in &m.indices {
            // Y up to Blender's Z up.
            let [x, y, z] = m.positions[*i as usize];
            want_lo = want_lo.min(vec3(x, -z, y));
            want_hi = want_hi.max(vec3(x, -z, y));
        }
    }
    let off = (lo - want_lo).abs().max((hi - want_hi).abs()).max_element();
    assert!(off < 0.02, "posed kid spans {lo}..{hi} in Blender, {want_lo}..{want_hi} in the app");

    // Each style looks like the app's, and more like it than any other style does.
    let in_blender: Vec<Vec<Vec3>> = styles.iter().map(|s| blender_picture(&out, *s)).collect();
    for (i, s) in styles.iter().enumerate() {
        // Painted clouds have other shapes in Blender, whose nodes lack the app's whole-number
        // noise: there only the middle of the picture, where the kid stands, is compared.
        let cloudy = matches!(s, RenderStyle::FortniteHero | RenderStyle::AnimeCel | RenderStyle::GhibliGouache);
        let middle = |c: &[Vec3]| {
            let kid = |k: usize| (5..7).contains(&(k % GRID)) && (3..9).contains(&(k / GRID));
            c.iter().enumerate().filter(|(k, _)| kid(*k)).map(|(_, c)| *c).collect::<Vec<_>>()
        };
        let own = if cloudy { apart(&middle(&in_app[i]), &middle(&in_blender[i])) } else { apart(&in_app[i], &in_blender[i]) };
        let (other, which) = (0..styles.len())
            .filter(|j| *j != i)
            .map(|j| (apart(&in_app[i], &in_blender[j]), styles[j]))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        eprintln!("{:<20} {own:5.2}/255 from the app; nearest other style {other:5.2} ({})", s.label(), which.label());
        assert!(own < 9.0, "{} is {own:.1}/255 away from the app's picture", s.label());
        if styles.len() < 10 {
            assert!(own < other, "{} looks more like {} in Blender", s.label(), which.label());
        }
    }
    if !kept {
        let _ = std::fs::remove_dir_all(&out);
    }
}

/// Asked for the scene's own style only, the .blend holds that style and nothing to switch, and
/// Blender still draws the app's picture from it.
#[test]
fn a_blend_made_for_one_style_holds_only_that_style() {
    let Some(mut b) = bench("one style export") else { return };
    let Some(blender) = find_blender_executable() else {
        eprintln!("SKIPPED one style export: Blender not found");
        return;
    };
    let (out, kept) = folder("one style export");
    dress_and_pose(&mut b);
    let mut show = front(&mut b);
    show.style = RenderStyle::Noir;
    let in_app = app_picture(&mut b, &show, &out.join("style 15 app.png"));
    export_all(&b, &show, false, BlendStyles::Chosen, &out);
    let found = check_blend(&blender, &out, &[RenderStyle::Noir]);

    assert_eq!(found["autorun"], false);
    assert!(found["style"].is_null() && found["choices"] == serde_json::json!([]), "nothing to switch: {found}");
    assert_eq!(found["texts"], serde_json::json!([]), "no panel to switch with");
    let groups: Vec<&str> = found["groups"].as_array().unwrap().iter().map(|g| g.as_str().unwrap()).collect();
    let pictures: Vec<&&str> = groups.iter().filter(|g| g.ends_with(" Picture")).collect();
    assert_eq!(pictures, [&format!("{} Picture", RenderStyle::Noir.label()).as_str()], "{groups:?}");
    assert!(groups.contains(&RenderStyle::Noir.label()) && !groups.contains(&RenderStyle::CelToon.label()), "{groups:?}");
    assert_eq!(found["bad_drivers"], serde_json::json!([]));
    assert!(found["compositor"].is_string());
    for (name, m) in found["meshes"].as_object().unwrap() {
        assert!(m["finite"] == true && m["styled"] == true, "{name}: {m}");
    }
    let own = apart(&in_app, &blender_picture(&out, RenderStyle::Noir));
    eprintln!("one style: {own:.2}/255 from the app");
    assert!(own < 9.0, "{own}");
    if !kept {
        let _ = std::fs::remove_dir_all(&out);
    }
}

/// A kid standing in a small level, in every format. The level brings its baked light and own
/// textures, and Blender's picture of the .blend is close to the app's.
#[test]
fn a_level_exports_with_its_own_light() {
    let Some(mut b) = bench("level export") else { return };
    let Some(blender) = find_blender_executable() else {
        eprintln!("SKIPPED level export: Blender not found");
        return;
    };
    let (out, kept) = folder("level export");
    b.frame(0.016);
    b.load_level("CandleSpace");
    let mut show = front(&mut b);
    show.style = RenderStyle::Original;
    let in_app = app_picture(&mut b, &show, &out.join("style 00 app.png"));
    let scene = export_all(&b, &show, true, BlendStyles::All, &out);

    let realm = scene.look.realm.as_ref().expect("the level's sky and air");
    assert!(realm.exposure.is_finite() && realm.exposure > 0.0);
    assert!(scene.look.pedestal.is_none(), "a level has no stand");
    let lit = scene.meshes.iter().filter(|m| m.surface.level.is_some()).count();
    let pieces = scene.meshes.iter().filter(|m| m.surface.piece.is_some()).count();
    eprintln!("{lit} parts with baked light, {pieces} level pieces, {} in all", scene.meshes.len());
    assert!(lit > 10 && lit * 10 >= pieces * 9);
    assert!(!scene.meshes.iter().any(|m| m.name.contains("LightShaft")), "the light shafts are faded out here");
    for m in &scene.meshes {
        // Water is lit in its material.
        if let Some(s) = m.surface.level.as_ref().filter(|s| !matches!(s.kind, "Water" | "Ooze")) {
            assert_eq!(s.light.len(), m.positions.len(), "{}", m.name);
        }
    }

    let found = check_blend(&blender, &out, &[RenderStyle::Original]);
    assert_eq!(found["bad_drivers"], serde_json::json!([]));
    for (name, m) in found["meshes"].as_object().unwrap() {
        assert!(m["finite"] == true && m["styled"] == true, "{name}: {m}");
    }
    let off = apart(&in_app, &blender_picture(&out, RenderStyle::Original));
    eprintln!("the level is {off:.2}/255 from the app's picture");
    // Home's portals are cards with a shader of their own, which Blender has no way to show: they
    // fill their arches now, so that is a larger share of the picture than it was (11.2 before).
    assert!(off < 13.0, "{off}");
    if !kept {
        let _ = std::fs::remove_dir_all(&out);
    }
}

/// A texture the user painted over goes into the file instead of the game's.
#[test]
fn repaints_are_exported() {
    let Some(mut b) = bench("repaint export") else { return };
    let (out, _) = folder("repaint export");
    let show = b.frame(0.016);
    let export = |b: &Bench, show: &Show| b.stage.export_scene(&b.lib, b.project.scene(), show, ExportParts::default()).unwrap();
    let before = export(&b, &show);
    let part = before.meshes.iter().position(|m| m.diffuse_rgba.is_some() && m.dye.is_none()).expect("a textured part");
    let name = before.meshes[part].diffuse_tex_name.clone();
    let paint = out.join("paint.png");
    data::image::write_png(&paint, 4, 4, &[200, 30, 90, 255].repeat(16)).unwrap();
    b.project.repaints.insert(name, paint);
    let show = b.frame(0.016);
    let after = export(&b, &show);
    let px = &after.meshes[part].diffuse_rgba.as_ref().unwrap().2;
    assert!(px.as_chunks::<4>().0.iter().all(|p| p[..3] == [200, 30, 90]), "{:?}", &px[..4]);
    let _ = std::fs::remove_dir_all(&out);
}
