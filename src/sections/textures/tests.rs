//! The section in a real window without a screen: pictures of every state, and the things a
//! user does most.

use super::atlas::jobs::Wants;
use super::{Mode, P, Textures};
use crate::core::{Action, Prefs, Section};
use crate::dev::{SIZES, Window};
use egui::{Key, Modifiers};
use data::game::texture::atlas::lua::parse_lua;
use std::path::PathBuf;

/// A folder of its own under `target/`, empty.
fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/texture-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// The section, with everything it reads at the start in place. Exports go to `name`'s folder.
fn open(name: &str, size: [f32; 2]) -> Option<Window> {
    let mut w = Window::open(name, size)?;
    let dir = folder(name);
    w.app.prefs.export_dir = Some(dir);
    w.app.actions.push(Action::Go(Section::Textures));
    w.frames(2);
    settle(&mut w);
    Some(w)
}

fn tex(w: &mut Window) -> &mut Textures {
    &mut w.app.sections.textures
}

/// Runs frames until nothing is read, decoded or packed any more.
fn settle(w: &mut Window) {
    let start = std::time::Instant::now();
    let mut quiet = 0;
    while quiet < 12 {
        w.settle();
        std::thread::sleep(std::time::Duration::from_millis(8));
        let t = tex(w);
        let busy = t.atlas.busy() || t.loads.as_ref().is_some_and(super::load::Loads::busy) || t.thumbs.as_ref().is_some_and(|t| !t.idle());
        quiet = if busy { 0 } else { quiet + 1 };
        assert!(start.elapsed().as_secs() < 120, "still busy");
    }
}

/// An outfit texture of moderate size that the game ships on its own.
fn outfit_texture(w: &mut Window) -> String {
    let items = tex(w).items.clone().expect("items");
    let it = items.items.iter().find(|it| {
        let e = &items.catalog.entries[it.entry];
        !it.is_sprite() && e.width() == 256 && e.height() == 256 && items.usage.has(&e.stem, data::game::texture::catalog::UsageKind::Outfit)
    });
    it.expect("an outfit texture").name.clone()
}

/// The game atlas with the most sprites.
fn open_big_atlas(w: &mut Window) {
    tex(w).mode = Mode::Atlas;
    settle(w);
    let stem = tex(w).atlas.game.as_ref().unwrap().list.iter().max_by_key(|a| a.sprites).unwrap().stem.clone();
    let ctx = w.ctx.clone();
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.textures.atlas.open_game(&stem, None, cx));
    settle(w);
}

#[test]
fn every_state_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("textures", size) else { return };
        w.app.prefs.export_dir = Some(folder("every-state"));
        w.app.actions.push(Action::Go(Section::Textures));
        w.frames(2);
        w.shot(&format!("textures-{tag}-0-loading"));
        settle(&mut w);
        w.shot(&format!("textures-{tag}-1-library"));
        let name = outfit_texture(&mut w);
        w.app.actions.push(Action::ShowTexture(name));
        w.frames(3);
        settle(&mut w);
        w.shot(&format!("textures-{tag}-2-viewer"));
        for (n, title) in [(3, "View"), (4, "Adjust"), (5, "Export"), (6, "Combine")] {
            w.tab(title);
            settle(&mut w);
            w.shot(&format!("textures-{tag}-{n}-{}", title.to_lowercase()));
        }
        w.tab("Info");
        tex(&mut w).mode = Mode::Atlas;
        settle(&mut w);
        w.shot(&format!("textures-{tag}-7-atlases"));
        open_big_atlas(&mut w);
        w.shot(&format!("textures-{tag}-7-atlas"));
        w.press(Key::CloseBracket, Modifiers::NONE);
        w.press(Key::CloseBracket, Modifiers::NONE);
        settle(&mut w);
        w.shot(&format!("textures-{tag}-8-sprite"));
        w.tab("Sheet");
        w.press(Key::U, Modifiers::NONE);
        w.press(Key::F, Modifiers::NONE);
        settle(&mut w);
        w.shot(&format!("textures-{tag}-9-sheet"));
        w.tab("Export");
        w.shot(&format!("textures-{tag}-10-atlas-export"));
    }
}

#[test]
fn dialogs_and_empty_states() {
    let Some(mut w) = open("dialogs", SIZES[1].1) else { return };
    tex(&mut w).filter.text = "nothing is called this".into();
    tex(&mut w).dirty = true;
    w.frames(4);
    w.shot("textures-x-nothing-found");
    tex(&mut w).filter.text = "cape".into();
    (tex(&mut w).dirty, w.app.prefs.textures.list) = (true, true);
    settle(&mut w);
    w.shot("textures-x-list");
    w.press(Key::B, Modifiers::COMMAND);
    w.frames(3);
    w.shot("textures-x-export-many");
    w.press(Key::Escape, Modifiers::NONE);
    tex(&mut w).mode = Mode::Viewer;
    w.frames(3);
    w.shot("textures-x-no-texture");
    tex(&mut w).mode = Mode::Atlas;
    settle(&mut w);
    w.shot("textures-x-no-atlas");
    tex(&mut w).atlas.show_pack();
    w.frames(3);
    w.shot("textures-x-pack-empty");
    w.press(Key::Escape, Modifiers::NONE);
    open_big_atlas(&mut w);
    w.hit("Find sprites\u{2026}");
    settle(&mut w);
    w.shot("textures-x-find-sprites");
    tex(&mut w).atlas.find_framed_too();
    settle(&mut w);
    w.shot("textures-x-found-sprites");
    w.press(Key::Escape, Modifiers::NONE);
    tex(&mut w).atlas.show_paste("resource \"ImageRegion\" \"One\" { image = \"Mine\", uv = { 0, 0, 0.5, 0.5 }, color = { 1, 0.5, 0 } }\nresource \"ImageRegion\" \"Two\" { image = \"Mine\" }");
    w.frames(3);
    w.shot("textures-x-paste");
}

/// The game's packed atlases are there to pick from, ready cut, and found by their sprites.
#[test]
fn the_games_atlases_open_from_their_pictures() {
    let Some(mut w) = open("gallery", SIZES[1].1) else { return };
    tex(&mut w).mode = Mode::Atlas;
    settle(&mut w);
    let game = tex(&mut w).atlas.game.clone().expect("the game's atlases");
    assert!(game.list.len() > 20 && game.list.iter().all(|a| a.sprites > 0));
    w.press(Key::F, Modifiers::COMMAND);
    w.frames(2);
    w.text("heart");
    settle(&mut w);
    w.shot("textures-x-atlas-search");
    let with = game.list.iter().find(|a| a.stem == "UIPackedAtlas1").expect("the first packed atlas");
    assert!(game.regions(&with.stem).any(|r| r.name.to_lowercase().contains("heart")));
    w.hit(&with.stem);
    settle(&mut w);
    let t = tex(&mut w);
    let sheet = t.atlas.project.sheet().expect("a sheet");
    assert_eq!((sheet.regions().len(), t.atlas.browsing()), (with.sprites, false));
    assert!(sheet.pixels().is_some());
    // Keys do nothing to the sheet while the gallery hides it.
    w.press(Key::A, Modifiers::COMMAND);
    w.press(Key::G, Modifiers::NONE);
    w.press(Key::Delete, Modifiers::NONE);
    w.frames(3);
    w.shot("textures-x-atlas-open");
    assert!(tex(&mut w).atlas.browsing());
    assert_eq!(tex(&mut w).atlas.project.sheet().unwrap().regions().len(), with.sprites);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!tex(&mut w).atlas.browsing() && tex(&mut w).mode == Mode::Atlas);
}

#[test]
fn opening_a_texture_with_the_keyboard() {
    let Some(mut w) = open("opening", SIZES[0].1) else { return };
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::ArrowRight, Modifiers::NONE);
    let picked = tex(&mut w).selected.expect("the arrows select");
    w.press(Key::Enter, Modifiers::NONE);
    settle(&mut w);
    let t = tex(&mut w);
    assert!(t.mode == Mode::Viewer && t.selected == Some(picked));
    assert_eq!(t.current.as_ref().map(|c| c.item), Some(picked), "{:?}", t.trouble);
    w.press(Key::ArrowDown, Modifiers::NONE);
    settle(&mut w);
    assert_ne!(tex(&mut w).current.as_ref().map(|c| c.item), Some(picked), "the next one is shown");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(tex(&mut w).mode == Mode::Library);
}

#[test]
fn a_repaint_is_undone_and_put_back() {
    let Some(mut w) = open("repaint", SIZES[1].1) else { return };
    let name = outfit_texture(&mut w);
    w.app.actions.push(Action::ShowTexture(name.clone()));
    w.frames(3);
    settle(&mut w);
    w.tab("Adjust");
    let before = tex(&mut w).current.as_ref().unwrap().shown().px.clone();
    tex(&mut w).edits.brightness = 0.3;
    let ctx = w.ctx.clone();
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.textures.adjust(cx));
    settle(&mut w);
    w.hit("Use as a repaint");
    settle(&mut w);
    let file = w.app.session.project.repaints.get(&name).cloned().expect("the project has the picture");
    assert!(file.exists() && file.starts_with(w.app.prefs.exports()));
    assert!(tex(&mut w).repainted.iter().any(|k| k.ends_with(&name)));
    assert!(tex(&mut w).current.as_ref().unwrap().shown().px != before, "the viewer shows the repaint");
    w.shot("textures-x-repainted");
    tex(&mut w).mode = Mode::Library;
    settle(&mut w);
    w.shot("textures-x-repainted-library");
    tex(&mut w).mode = Mode::Viewer;
    w.press(Key::Z, Modifiers::COMMAND);
    settle(&mut w);
    assert!(w.app.session.project.repaints.is_empty(), "undone");
    assert!(tex(&mut w).current.as_ref().unwrap().shown().px == before, "the game's picture is shown again");
    w.press(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    settle(&mut w);
    assert_eq!(w.app.session.project.repaints.get(&name), Some(&file), "done again");
    w.hit("Put back");
    settle(&mut w);
    assert!(w.app.session.project.repaints.is_empty() && file.exists());
}

#[test]
fn a_region_is_dragged_nudged_and_undone() {
    let Some(mut w) = open("region", SIZES[1].1) else { return };
    open_big_atlas(&mut w);
    // The first sprite of that sheet is a single pixel, so the second.
    w.press(Key::CloseBracket, Modifiers::NONE);
    w.press(Key::CloseBracket, Modifiers::NONE);
    settle(&mut w);
    let place = |w: &mut Window| {
        let a = &mut tex(w).atlas;
        let s = a.project.sheet().unwrap();
        s.rect(a.primary().unwrap())
    };
    let was = place(&mut w);
    let from = tex(&mut w).atlas.on_screen().expect("the selected sprite is in view");
    let zoom = tex(&mut w).atlas.zoom();
    // Towards the middle of the sheet, so its edge does not stop it.
    let size = tex(&mut w).atlas.project.sheet().unwrap().size;
    let by = if was.x + was.w + 40 < size.0 { 12.0 } else { -12.0 };
    w.drag(from, from + egui::vec2(by * zoom, 0.0));
    assert_eq!(i64::from(place(&mut w).x), i64::from(was.x) + by as i64, "dragged by whole pixels");
    w.press(Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(place(&mut w).y, was.y + 10, "nudged");
    assert!(tex(&mut w).atlas.project.unsaved());
    w.press(Key::Z, Modifiers::COMMAND);
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(place(&mut w), was);
    assert!(!w.app.session.can_undo().is_some_and(|l| l.contains("sprite")), "the project's history is its own");
    let n = tex(&mut w).atlas.project.sheet().unwrap().regions().len();
    w.press(Key::Delete, Modifiers::NONE);
    assert_eq!(tex(&mut w).atlas.project.sheet().unwrap().regions().len(), n - 1);
    // Leaving with that edit asks first.
    w.app.actions.push(Action::Go(Section::Home));
    w.app.actions.push(Action::Quit);
    w.frames(4);
    assert!(w.app.section == Section::Textures && w.find("Do not save").is_some());
    w.shot("textures-x-unsaved");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.find("Do not save").is_none());
    w.press(Key::Z, Modifiers::COMMAND);
    assert!(!tex(&mut w).atlas.project.unsaved());
}

#[test]
fn packed_pictures_come_back_from_their_lua() {
    let Some(mut w) = open("packing", SIZES[1].1) else { return };
    let dir = w.app.prefs.exports();
    let files: Vec<PathBuf> = [("Sun", 40u32, 24u32, [250u8, 200, 60]), ("Moon", 16, 48, [150, 170, 230]), ("Star", 30, 30, [240, 240, 250])]
        .into_iter()
        .map(|(name, x, y, [r, g, b])| {
            let f = dir.join(format!("{name}.png"));
            data::image::write_png(&f, x, y, &[r, g, b, 255].repeat((x * y) as usize)).unwrap();
            f
        })
        .collect();
    tex(&mut w).mode = Mode::Atlas;
    settle(&mut w);
    tex(&mut w).atlas.show_pack();
    let ctx = w.ctx.clone();
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.textures.atlas.read_pack_images(files, cx));
    settle(&mut w);
    w.shot("textures-x-pack");
    w.hit("Make the sheet");
    settle(&mut w);
    w.shot("textures-x-packed");
    let sheet = |w: &mut Window| {
        let s = tex(w).atlas.project.sheet().unwrap();
        let mut l: Vec<_> = s.regions().iter().map(|r| (r.def.name.clone(), s.rect(r))).collect();
        l.sort_by(|a, b| a.0.cmp(&b.0));
        (s.size, l)
    };
    let (size, packed) = sheet(&mut w);
    assert_eq!(packed.iter().map(|(n, r)| (n.as_str(), r.w, r.h)).collect::<Vec<_>>(), [("Moon", 16, 48), ("Star", 30, 30), ("Sun", 40, 24)]);
    let out = dir.join("Packed.png");
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.textures.atlas.picked(Wants::SaveBoth, vec![out.clone()], cx));
    settle(&mut w);
    let lua = std::fs::read_to_string(dir.join("Packed.lua")).unwrap();
    let read = parse_lua(&lua);
    assert!(read.issues.is_empty(), "{:?}", read.issues);
    let mut again: Vec<_> = read.regions.iter().map(|r| (r.name.clone(), r.pixel_rect(size.0, size.1))).collect();
    again.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(again, packed);
    let (pw, ph, px) = data::image::decode_png_rgba(&std::fs::read(&out).unwrap()).unwrap();
    let sun = packed.iter().find(|(n, _)| n == "Sun").unwrap().1;
    assert_eq!((pw, ph), size);
    assert_eq!(px[((sun.y * pw + sun.x) * 4) as usize..][..4], [250, 200, 60, 255]);
    // Opened again by its Lua, it finds the picture beside it.
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.textures.atlas.open_files(vec![out, dir.join("Packed.lua")], cx));
    settle(&mut w);
    assert_eq!(sheet(&mut w), (size, packed));
}

#[test]
fn textures_are_compared_and_combined() {
    use super::load::{CompareMode, CompareSource};
    let Some(mut w) = open("combine", SIZES[1].1) else { return };
    let name = outfit_texture(&mut w);
    w.app.actions.push(Action::ShowTexture(name.clone()));
    w.frames(3);
    settle(&mut w);
    let t = tex(&mut w);
    let mine = t.selected.unwrap();
    let other = t.items.as_ref().unwrap().items.iter().position(|i| i.name == "Caustics2Normal").unwrap_or(0);
    for (mode, shot) in [(CompareMode::SideBySide, "textures-x-side-by-side"), (CompareMode::Swipe, "textures-x-swipe")] {
        tex(&mut w).set_compare(mode, CompareSource::Item(other));
        settle(&mut w);
        assert!(tex(&mut w).compare.is_some());
        w.shot(shot);
    }
    tex(&mut w).set_compare(CompareMode::Off, CompareSource::Original);

    // Red from the open texture, the other channels one value: what is saved says so.
    w.tab("Combine");
    tex(&mut w).combine.take_red(mine);
    w.hit("Save the picture");
    while tex(&mut w).out.job.is_some() {
        w.frames(2);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let made = w.app.prefs.exports().join(format!("{name} combined.png"));
    let (_, _, px) = data::image::decode_png_rgba(&std::fs::read(made).unwrap()).unwrap();
    let shown = tex(&mut w).current.as_ref().unwrap().shown().px.clone();
    assert!(px.chunks(4).zip(shown.chunks(4)).all(|(a, b)| a == [b[0], 0, 0, 255]));
}

/// The pictures in a folder by name, with their sizes.
fn pictures(dir: &std::path::Path) -> Vec<(String, u32, u32)> {
    let mut l: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == "png"))
        .map(|f| {
            let (w, h, _) = data::image::decode_png_rgba(&std::fs::read(&f).unwrap()).unwrap();
            (f.file_stem().unwrap().to_string_lossy().into_owned(), w, h)
        })
        .collect();
    l.sort();
    l
}

#[test]
fn one_several_and_all_sprites_are_exported() {
    let Some(mut w) = open("exports", SIZES[1].1) else { return };
    let name = outfit_texture(&mut w);
    w.app.actions.push(Action::ShowTexture(name.clone()));
    w.frames(3);
    settle(&mut w);
    let exports = |w: &mut Window, dir: &str| {
        let dir = folder(dir);
        w.app.prefs.export_dir = Some(dir.clone());
        dir
    };
    let finish = |w: &mut Window| {
        w.frames(2);
        while tex(w).out.job.is_some() {
            w.frames(2);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        settle(w);
    };
    let dir = exports(&mut w, "export-one");
    w.press(Key::E, Modifiers::COMMAND);
    finish(&mut w);
    assert_eq!(pictures(&dir), [(name, 256, 256)]);

    let dir = exports(&mut w, "export-several");
    tex(&mut w).filter.text = "CharRampEvents".into();
    (tex(&mut w).dirty, tex(&mut w).mode) = (true, Mode::Library);
    settle(&mut w);
    w.press(Key::B, Modifiers::COMMAND);
    w.frames(3);
    let ctx = w.ctx.clone();
    let listed = w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.textures.listed(cx).len());
    assert!((2..50).contains(&listed), "{listed}");
    w.hit(&format!("Export {listed}"));
    finish(&mut w);
    let made = pictures(&dir);
    assert!(made.len() == listed && made.iter().all(|(n, ..)| n.starts_with("CharRampEvents")), "{made:?}");

    let dir = exports(&mut w, "export-sprites");
    open_big_atlas(&mut w);
    w.tab("Export");
    let sheet = tex(&mut w).atlas.project.sheet().unwrap();
    let mut sizes: Vec<_> = sheet.regions().iter().map(|r| (r.def.name.clone(), sheet.rect(r).w, sheet.rect(r).h)).collect();
    sizes.sort();
    w.hit(&format!("Export {} sprites", sizes.len()));
    settle(&mut w);
    assert_eq!(pictures(&dir), sizes, "every sprite at its own size");
}

#[test]
fn who_uses_it_leads_to_the_closet_and_the_level() {
    use data::game::texture::catalog::UsageKind;
    let Some(mut w) = open("uses", SIZES[1].1) else { return };
    // Which levels use what is read in the background and arrives with a new list.
    let start = std::time::Instant::now();
    while !tex(&mut w).levels_known {
        settle(&mut w);
        assert!(start.elapsed().as_secs() < 300, "still reading the levels");
    }
    let used = |w: &mut Window, kind: UsageKind| {
        let items = tex(w).items.clone().unwrap();
        // One user and no other kind of use, so there is one button.
        let user = |stem: &str| {
            let uses = items.usage.get(stem);
            let one = uses.first().filter(|u| uses.iter().all(|o| o.kind == kind && o.owner == u.owner));
            one.map(|u| u.owner.clone())
        };
        let found = items.items.iter().filter(|i| !i.is_sprite()).find_map(|i| Some((i.name.clone(), user(&items.catalog.entries[i.entry].stem)?)));
        found.expect("a texture with one user")
    };
    let (texture, piece) = used(&mut w, UsageKind::Outfit);
    w.app.actions.push(Action::ShowTexture(texture));
    w.frames(3);
    settle(&mut w);
    w.hit("Wear");
    w.frames(3);
    assert!(w.app.section == Section::Avatar);
    assert!(w.app.session.project.kid_mut().unwrap().outfit.items.values().any(|n| *n == piece), "{piece} is worn");

    let (texture, level) = used(&mut w, UsageKind::Level);
    w.app.actions.push(Action::ShowTexture(texture));
    w.frames(3);
    settle(&mut w);
    w.hit("Open the level");
    w.frames(3);
    assert!(w.app.section == Section::World);
    assert_eq!(w.app.session.project.scene_mut().level.as_ref().map(|l| l.id.clone()), Some(level));
}

#[test]
fn an_atlas_project_is_saved_and_opened() {
    let Some(mut w) = open("project", SIZES[1].1) else { return };
    open_big_atlas(&mut w);
    let ctx = w.ctx.clone();
    w.press(Key::CloseBracket, Modifiers::NONE);
    w.press(Key::CloseBracket, Modifiers::NONE);
    w.press(Key::Delete, Modifiers::NONE);
    let names = |w: &mut Window| tex(w).atlas.project.sheet().unwrap().regions().iter().map(|r| r.def.name.clone()).collect::<Vec<_>>();
    let left = names(&mut w);
    let file = w.app.prefs.exports().join("Mine.skyatlas");
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.textures.atlas.save_to(&file, cx));
    settle(&mut w);
    assert!(file.exists() && !tex(&mut w).atlas.project.unsaved());
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.textures.atlas.open_files(vec![file], cx));
    settle(&mut w);
    assert_eq!(names(&mut w), left);
}

#[test]
fn panels_and_preferences_are_remembered() {
    let mut prefs = Prefs::default();
    let mut t = Textures::new(&prefs);
    t.dock.reveal(P::Combine, ui::dock::Edge::Left);
    t.dock.mark_changed();
    crate::sections::Pane::store(&mut t, &mut prefs);
    assert!(prefs.docks.contains_key("textures"));
    prefs.textures.atlas.names = true;
    let read: Prefs = serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
    assert!(read == prefs);
}
