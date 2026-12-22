//! Cut scenes: the open level's timelines, to watch on the stage and to make into a film.
//! `docs/timelines.md` says what of them is followed.

mod film;
mod music;
pub mod pieces;
mod names;
pub mod plan;
pub mod play;
#[cfg(test)]
mod tests;
pub mod words;

use crate::core::{Cx, Section};
use crate::stage::Stage;
use data::game::timeline::{Holds, Timeline};
use plan::{Ground, Kit, Plan};
use play::Player;
use ui::icon::{Icon, icon_button, icon_text_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{fold, hint, paint_text, progress_bar, row, scroll_body, search_field, toggle_row};

const ROW: f32 = 40.0;

#[derive(Default)]
pub struct CutScenes {
    player: Option<Player>,
    /// The level listed, and its timelines in the order they are listed.
    list: Option<(String, Vec<Entry>)>,
    /// Index into the level's timelines.
    chosen: Option<usize>,
    find: String,
    /// Also those that only switch things the stage does not show.
    all: bool,
    kit: Option<Kit>,
}

struct Entry {
    index: usize,
    name: String,
    secs: f32,
    holds: String,
    worth: bool,
}

impl CutScenes {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(level) = cx.session.project.scene().level.as_ref().map(|l| l.id.clone()) else {
            ui.add_space(space::S);
            hint(ui, "Open a level in Levels to watch its cut scenes, spirits coming in and gates lighting up.");
            return;
        };
        if stage.render.level.loaded().is_none_or(|(id, _)| id != level) {
            ui.add_space(space::S);
            ui.vertical_centered(|ui| {
                ui.label(Type::Body.weak("Reading the level"));
                ui.add_space(space::S);
                progress_bar(ui, 120.0, None);
            });
            return;
        }
        if self.list.as_ref().is_none_or(|(id, _)| *id != level) {
            self.list = Some((level.clone(), entries(stage.render.level.timelines())));
            self.chosen = None;
        }
        let Some((_, list)) = &self.list else { return };
        if list.is_empty() {
            ui.add_space(space::S);
            hint(ui, "This level has no timelines.");
            return;
        }
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            if let Some(i) = self.chosen {
                self.controls(ui, cx, stage, i);
                ui.add_space(space::S);
                ui.separator();
            }
            search_field(ui, &mut self.find, "Find a timeline");
            toggle_row(ui, "Also those with nothing to see", &mut self.all);
        });
        let Some((_, list)) = &self.list else { return };
        let words: Vec<String> = self.find.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let shown: Vec<&Entry> = list.iter().filter(|e| (self.all || e.worth) && words.iter().all(|w| e.name.to_lowercase().contains(w))).collect();
        let hidden = list.iter().filter(|e| !e.worth).count();
        let mut pick = None;
        scroll_body(ui, "cut-scenes", |ui| {
            if shown.is_empty() {
                hint(ui, "No timeline goes by that name.");
            }
            for e in &shown {
                if entry_row(ui, e, self.chosen == Some(e.index)).clicked() {
                    pick = Some(e.index);
                }
            }
            if !self.all && hidden > 0 {
                ui.add_space(space::S);
                hint(ui, format!("{hidden} more only switch things this app does not draw."));
            }
        });
        if let Some(i) = pick
            && self.chosen != Some(i)
        {
            self.stop(cx, stage);
            self.chosen = Some(i);
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, i: usize) {
        let Some(t) = stage.render.level.timelines().get(i).cloned() else { return };
        let name = self.list.as_ref().and_then(|(_, l)| l.iter().find(|e| e.index == i)).map_or_else(|| t.name.clone(), |e| e.name.clone());
        ui.label(Type::Strong.text(&name));
        let mut about = vec![format!("{:.1} s", t.secs)];
        if t.cutscene {
            about.push("cut scene".into());
        }
        if t.looping {
            about.push("repeats".into());
        }
        if !t.id.is_empty() && t.id != name {
            about.push(t.id.clone());
        }
        ui.label(Type::Caption.weak(about.join(", ")));
        ui.add_space(space::XS);
        let playing = self.player.as_ref().is_some_and(|p| p.playing);
        ui.horizontal(|ui| {
            if icon_button(ui, if playing { Icon::Pause } else { Icon::Play }, if playing { "Pause" } else { "Play" }).clicked() {
                if playing {
                    if let Some(p) = &mut self.player {
                        p.pause(cx);
                    }
                } else {
                    self.start(cx, stage, &t).play();
                }
            }
            if icon_button(ui, Icon::ToStart, "From the start").clicked() {
                self.start(cx, stage, &t).seek(0.0);
            }
            ui.add_enabled_ui(self.player.is_some(), |ui| {
                if icon_button(ui, Icon::Stop, "Stop and give the level and the camera back").clicked() {
                    self.stop(cx, stage);
                }
            });
            let at = self.player.as_ref().map_or(0.0, |p| p.t);
            ui.label(Type::Caption.weak(format!("{at:.1} / {:.1} s", t.secs)).monospace());
        });
        let mut at = self.player.as_ref().map_or(0.0, |p| p.t);
        ui.spacing_mut().slider_width = ui.available_width();
        let r = ui.add(egui::Slider::new(&mut at, 0.0..=t.secs.max(0.01)).show_value(false));
        if r.changed() {
            self.start(cx, stage, &t).seek(at);
        }
        r.on_hover_text("Drag to go through the timeline");
        if icon_text_button(ui, Icon::Film, "Make a film").on_hover_text("Adds its cameras, the kid's emotes and its sounds to the film as shots").clicked() {
            self.make_film(cx, stage, &t);
        }
        if let Some(p) = &self.player {
            music(ui, &p.plan);
            left_out(ui, &p.plan);
        }
    }

    /// The player for `t`, made when there is none yet.
    fn start(&mut self, cx: &mut Cx, stage: &mut Stage, t: &Timeline) -> &mut Player {
        if self.player.as_ref().is_some_and(|p| p.plan.timeline.node != t.node) {
            self.stop(cx, stage);
        }
        if self.player.is_none() {
            let plan = self.plan_for(t, cx, stage);
            self.player = Some(Player::new(plan, cx, stage));
        }
        self.player.as_mut().expect("made above")
    }

    fn make_film(&mut self, cx: &mut Cx, stage: &mut Stage, t: &Timeline) {
        let plan = match self.player.take() {
            Some(p) if p.plan.timeline.node == t.node => p.stop(cx, stage),
            other => {
                if let Some(p) = other {
                    p.stop(cx, stage);
                }
                self.plan_for(t, cx, stage)
            }
        };
        let scene = cx.session.project.scene();
        let set = film::Set { scene: scene.id, kid: scene.active_kid().map(|k| (k.id, k.at)), view: stage.camera.clone() };
        let project = &mut cx.session.project;
        let before = project.film.shots.len();
        if film::append(&plan, &set, &mut project.film).is_none() {
            cx.notes.info("This timeline has nothing to film");
            return;
        }
        project.film_open = true;
        let n = project.film.shots.len() - before;
        cx.notes.info(format!("{} added to the film as {n} shot{}", plan.timeline.name.trim(), if n == 1 { "" } else { "s" }));
        cx.go(Section::Film);
    }

    /// Call every frame the World section is on screen, before the stage is drawn.
    pub fn follow(&mut self, cx: &mut Cx, stage: &mut Stage) {
        let Some(p) = &mut self.player else { return };
        let level = &p.plan.level;
        let here = cx.session.project.scene().level.as_ref().is_some_and(|l| l.id == *level) && stage.render.level.loaded().is_some_and(|(id, _)| id == level);
        if !here {
            self.stop(cx, stage);
            return;
        }
        p.frame(cx, stage);
    }

    /// Gives the stage back, if a timeline had it.
    pub fn stop(&mut self, cx: &Cx, stage: &mut Stage) {
        if let Some(p) = self.player.take() {
            p.stop(cx, stage);
        }
    }

    pub fn is_on(&self) -> bool {
        self.player.is_some()
    }

    /// The timeline's camera has the picture now.
    pub fn holds_view(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.holds_view)
    }

    pub fn is_playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.playing)
    }

    pub fn is_chosen(&self) -> bool {
        self.chosen.is_some()
    }

    pub fn overlay(&self, ui: &egui::Ui, rect: egui::Rect, camera: &render::camera::OrbitCamera) {
        if let Some(p) = &self.player {
            p.overlay(ui, rect, camera);
        }
    }

    /// A timeline plays music of its own, so the level's own should keep quiet.
    pub fn has_music(&self) -> bool {
        self.player.as_ref().is_some_and(Player::has_music)
    }
}

impl CutScenes {
    fn plan_for(&mut self, t: &Timeline, cx: &mut Cx, stage: &Stage) -> Plan {
        let (level, origin) = stage.render.level.loaded().map(|(id, o)| (id.to_owned(), glam::Vec3::from(o))).unwrap_or_default();
        let characters = stage.render.level.characters().to_vec();
        let player = cx.session.project.scene().active_kid().cloned();
        let ground = Ground { level: &level, origin, characters: &characters, player: player.as_ref() };
        if self.kit.as_ref().is_none_or(|k| k.is_behind(cx.lib)) {
            self.kit = Some(Kit::new(cx.lib));
        }
        let kit = self.kit.as_ref().expect("made above");
        Plan::new(t, &ground, kit, cx.lib)
    }
}

/// The level's timelines, those with something to see first, then the game's cut scenes, then by
/// name; those with no name last.
fn entries(all: &[Timeline]) -> Vec<Entry> {
    let mut out: Vec<Entry> = all
        .iter()
        .enumerate()
        .map(|(index, t)| Entry {
            index,
            name: if t.name.is_empty() { format!("Timeline {}", index + 1) } else { t.name.clone() },
            secs: t.secs,
            holds: holds(&t.holds()),
            worth: t.is_worth_watching(),
        })
        .collect();
    let named = |i: usize| !all[i].name.is_empty();
    out.sort_by(|a, b| {
        (!a.worth, !all[a.index].cutscene, !named(a.index), a.name.to_lowercase(), a.index).cmp(&(!b.worth, !all[b.index].cutscene, !named(b.index), b.name.to_lowercase(), b.index))
    });
    out
}

/// What a timeline holds, in a few words.
pub fn holds(h: &Holds) -> String {
    let n = |count: usize, one: &str, many: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        c => Some(format!("{c} {many}")),
    };
    let parts: Vec<String> = [
        n(h.cameras, "camera", "cameras"),
        n(h.emotes, "emote", "emotes"),
        n(h.npc, "step of characters", "steps of characters"),
        n(h.shown, "change to the level", "changes to the level"),
        n(h.music, "piece of music", "pieces of music"),
        n(h.sounds, "sound", "sounds"),
        n(h.texts, "line of words", "lines of words"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() { "Nothing this app shows".into() } else { parts.join(", ") }
}

fn entry_row(ui: &mut egui::Ui, e: &Entry, on: bool) -> egui::Response {
    let (rect, r) = row(ui, on, ROW);
    if ui.is_rect_visible(rect) {
        let p = palette();
        let x = rect.left() + space::S;
        let secs = format!("{:.0} s", e.secs.max(0.0));
        let w = ui.painter().layout_no_wrap(secs.clone(), Type::Caption.font(), p.text_weak).size().x;
        let right = rect.right() - space::S;
        paint_text(ui.painter(), egui::pos2(right - w, rect.top() + 12.0), &secs, Type::Caption.font(), p.text_weak, w + 1.0);
        paint_text(ui.painter(), egui::pos2(x, rect.top() + 12.0), &e.name, Type::Body.font(), if e.worth { p.text } else { p.text_weak }, right - w - space::S - x);
        paint_text(ui.painter(), egui::pos2(x, rect.bottom() - 11.0), &e.holds, Type::Caption.font(), p.text_weak, right - x);
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, &e.name));
    r.on_hover_text(&e.holds)
}

/// The music the timeline starts, by name, and when.
fn music(ui: &mut egui::Ui, plan: &Plan) {
    for m in &plan.music {
        let line = match &m.found {
            Some((_, label)) => format!("Music at {:.1} s: {label}", m.at),
            None => format!("Music at {:.1} s: {}, which the game's banks do not have", m.at, m.name),
        };
        ui.label(Type::Caption.weak(line));
    }
}

/// What the stage does not show of the playing timeline, said plainly.
fn left_out(ui: &mut egui::Ui, plan: &Plan) {
    let mut lines = Vec::new();
    let plain = plan.guests.iter().filter(|g| !g.dressed).count();
    if !plan.guests.is_empty() {
        let names: Vec<&str> = plan.guests.iter().map(|g| g.name.as_str()).collect();
        lines.push(format!("Kids stand in for {}.", names.join(", ")));
    }
    if plain > 0 {
        lines.push(format!("{plain} of them the level does not dress, so they wear the closet's first outfit."));
    }
    let more = plan.left_out.lines();
    if lines.is_empty() && more.is_empty() {
        return;
    }
    ui.add_space(space::XS);
    fold(ui, "What is not shown", false, |ui| {
        for l in &lines {
            hint(ui, l);
        }
        if !more.is_empty() {
            hint(ui, "Left out:");
            for l in more {
                hint(ui, format!("  {l}"));
            }
        }
    });
}
