//! Designs as files: what is shared with other players, and what comes from them.

use super::model;
use super::prefs::Mode;
use crate::core::{Cx, Pick, pick};
use egui::{Align, Layout as Arrange, Modal};
use spaces::{Design, Layout, Message, layout};
use std::path::{Path, PathBuf};
use ui::icon::{Icon, icon_button, icon_text_button, primary_button};
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, dialog_frame, hint, property, status_box};

const FILTER: pick::Filter = ("Design", &["json"]);

#[derive(Default)]
pub struct Files {
    /// The space whose way out is being chosen.
    sharing: Option<u64>,
    /// Text waiting for a file name.
    saving: Option<(String, Option<Pick>)>,
    opening: Option<Pick>,
    /// A file that came before the game was read.
    early: Option<PathBuf>,
    /// The scene a file was opened as.
    arrived: Option<u64>,
}

impl Files {
    /// Asks how to share a design, or where to save it when there is only one way.
    pub fn export(&mut self, cx: &mut Cx, id: u64) {
        let Some(scene) = cx.session.project.scene_by_id(id) else { return };
        if scene.space.is_some() && cx.prefs.spaces.mode == Mode::Spaces {
            self.sharing = Some(id);
        } else if let Some(d) = model::memory_design(scene) {
            self.save(cx, &d);
        } else {
            cx.notes.info("Open a space or a memory to share it");
        }
    }

    pub fn message(&mut self, cx: &mut Cx, m: &Message, title: &str) {
        let mut d = Design::new(title);
        d.level = m.level.clone();
        d.message = Some(Message { id: 0, ..m.clone() });
        self.save(cx, &d);
    }

    fn save(&mut self, cx: &mut Cx, d: &Design) {
        let name = data::paths::safe_file_name(&d.title);
        self.write(cx, &format!("{name}.{}", spaces::design::ENDING), d.to_text());
    }

    fn write(&mut self, cx: &mut Cx, name: &str, text: String) {
        let dir = cx.prefs.exports();
        let _ = std::fs::create_dir_all(&dir);
        self.saving = Some((text, Some(Pick::save(cx.ctx, &dir.join(name), "Save the design", Some(FILTER)))));
    }

    pub fn import(&mut self, cx: &mut Cx) {
        self.opening = Some(Pick::open(cx.ctx, &cx.prefs.exports(), "Open a design", Some(FILTER)));
    }

    /// Opens a design or a layout of the game's in the project.
    pub fn read(&mut self, cx: &mut Cx, path: &Path) {
        if cx.lib.items.is_none() || cx.lib.places.is_empty() {
            if cx.lib.root.is_none() {
                cx.notes.error("Designs need the game's own files. Choose the folder Sky is installed in first.");
            } else {
                self.early = Some(path.to_path_buf());
            }
            return;
        }
        match self.take_in(cx, path) {
            Ok(id) => self.arrived = id,
            Err(e) => cx.notes.error(format!("Could not open {}: {e:#}", path.file_name().unwrap_or_default().to_string_lossy())),
        }
    }

    fn take_in(&mut self, cx: &mut Cx, path: &Path) -> anyhow::Result<Option<u64>> {
        let size = std::fs::metadata(path)?.len();
        anyhow::ensure!(size <= layout::MAX_BYTES as u64, "the file is too large for a design");
        let text = std::fs::read_to_string(path)?;
        let Some(items) = cx.lib.items.clone() else { return Ok(None) };
        let (project, places) = (&mut cx.session.project, cx.lib.places.clone());
        if Design::is_one(&text) {
            let d = Design::parse(&text)?;
            if let Some(m) = d.message {
                let id = project.new_id();
                project.messages.push(Message { id, level: d.level, ..m });
                cx.prefs.spaces.mode = Mode::Messages;
                return Ok(None);
            }
            if d.memory.is_some() {
                cx.prefs.spaces.mode = Mode::Memories;
                return Ok(model::add_memory(project, d));
            }
            let id = model::add_design(project, &d, &places, &items, &cx.prefs.spaces)?;
            cx.prefs.spaces.mode = Mode::Spaces;
            let strange = d.items.iter().filter(|i| items.get(&i.item).is_none()).count();
            if strange > 0 {
                cx.notes.info(format!("{strange} of its items are not in this version of the game. They are listed under Check."));
            }
            return Ok(Some(id));
        }
        let Some(l) = Layout::parse(&text).map_err(|_| anyhow::anyhow!("it is neither a design nor a layout of the game"))? else {
            anyhow::bail!("there is no layout in it");
        };
        let Some(place) = places.iter().find(|p| p.level == l.level && p.stage == l.stage) else {
            anyhow::bail!("it is for a place this copy of the game does not have");
        };
        cx.prefs.spaces.mode = Mode::Spaces;
        let title = super::title_of(cx.lib, place);
        Ok(Some(model::add_layout(&mut cx.session.project, &l, place, &items, &title, &cx.prefs.spaces)))
    }

    /// Goes on with whatever is open. Returns a scene that was just made from a file.
    pub fn work(&mut self, cx: &mut Cx) -> Option<u64> {
        if let Some(p) = pick::chosen(&mut self.opening) {
            self.read(cx, &p);
        }
        if cx.lib.items.is_some() && !cx.lib.places.is_empty()
            && let Some(p) = self.early.take()
        {
            self.read(cx, &p);
        }
        if let Some((text, slot)) = &mut self.saving {
            let to = pick::chosen(slot);
            if let Some(to) = to {
                match std::fs::write(&to, text.as_bytes()) {
                    Ok(()) => cx.notes.saved(format!("Saved {}", to.file_name().unwrap_or_default().to_string_lossy()), to),
                    Err(e) => cx.notes.error(format!("Could not save it: {e}")),
                }
            }
            if slot.is_none() {
                self.saving = None;
            }
        }
        self.ask(cx);
        self.arrived.take()
    }

    /// The two ways a space leaves the app as a file.
    fn ask(&mut self, cx: &mut Cx) {
        let Some(id) = self.sharing else { return };
        let Some(items) = cx.lib.items.clone() else { return };
        let found = cx.session.project.scene_by_id(id).and_then(|s| Some((s, model::design_of(s, &items)?)));
        let Some((scene, (design, left))) = found else {
            self.sharing = None;
            return;
        };
        let space = scene.space.as_ref();
        let origin = space.and_then(|s| super::origin_of(s, cx.prefs)).or_else(|| space.and_then(|s| s.place.origins().first().copied()));
        let sure = space.is_some_and(|s| super::origin_of(s, cx.prefs).is_some());
        let layout = origin.and_then(|o| model::layout_of(scene, o));
        let (mut close, mut own, mut theirs) = (false, false, false);
        let m = Modal::new(egui::Id::unique("share-space")).frame(dialog_frame()).show(cx.ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.label(Type::Title.text("Share this space"));
                ui.with_layout(Arrange::right_to_left(Align::Center), |ui| close = icon_button(ui, Icon::Close, "Close  Esc").clicked());
            });
            ui.add_space(space::S);
            property(ui, "Name", &design.title);
            property(ui, "Items", design.items.len().to_string());
            ui.add_space(space::S);
            ui.add(egui::Label::new("A design file is small text that anyone with Sky Toybox can open: the items, where they stand, their groups and your notes. Nothing in it says who you are.").wrap());
            if left > 0 {
                ui.add_space(space::S);
                let what = if left == 1 { "One thing is".to_owned() } else { format!("{left} things are") };
                status_box(ui, StatusKind::Warning, &format!("{what} not items of the game, such as scenery or your own models. They stay behind."));
            }
            ui.add_space(space::M);
            own = primary_button(ui, Icon::Save, "Save a design file").clicked();
            ui.add_space(space::L);
            ui.separator();
            ui.add_space(space::XS);
            hint(ui, "The game's own form lists names and positions as the game stores them, for use with other tools. Groups, notes and hidden items are not part of it.");
            if !sure {
                hint(ui, "What the game measures this place from is not known for certain yet, so the positions may be off.");
            }
            ui.add_space(space::XS);
            theirs = ui.add_enabled_ui(layout.is_some(), |ui| icon_text_button(ui, Icon::Export, "Save the game's form").clicked()).inner;
        });
        if own {
            self.save(cx, &design);
        }
        if theirs && let Some(l) = layout {
            let name = data::paths::safe_file_name(&design.title);
            let text = serde_json::to_string_pretty(&l.to_json()).unwrap_or_default();
            self.write(cx, &format!("{name}.layout.json"), text);
        }
        if close || own || theirs || m.should_close() {
            self.sharing = None;
        }
    }
}
