//! Planning a shared memory: steps one after the other, each with a place, an emote and words.
//!
//! The first kid of the scene acts them out. While a step is selected the kid stands in for it:
//! moving the kid or picking an emote changes the step.

use super::super::studio::emotes::play_of;
use super::Ask;
use super::places::PlacePage;
use crate::core::project::Play;
use crate::core::{Action, Cx, Kid, Library, Scene};
use crate::stage::clips::{self, CLIP_RATE};
use crate::stage::gizmo::Lens;
use crate::stage::play::{Gait, RUN_CLIP_SPEED};
use crate::stage::view::ViewOpts;
use crate::stage::{Show, Stage};
use egui::{Align, Align2, Layout, Rect, Sense, Stroke, pos2, vec2};
use film::ClipRef;
use glam::Vec3;
use spaces::memory::PACE;
use spaces::message::About;
use spaces::{Memory, Step};
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, primary_button};
use ui::palette;
use ui::theme::{Type, height, space};
use ui::widgets::{ValueFormat, fold, hint, paint_text, property_with, row, scroll_body, slider_row};

const ROW: f32 = 46.0;

#[derive(Default)]
pub struct Memories {
    /// The scene and step the kid stands in for, and the history it was set from.
    shown: Option<(u64, usize, u64)>,
    /// The scene whose steps are shown.
    of: u64,
    selected: usize,
    /// Seconds into the memory while it plays.
    playing: Option<f32>,
    looping: bool,
    /// Where the kid was in the frame before.
    at: Vec3,
    list: PlacePage,
}

/// A step on its way to another place in the list.
struct Carried(usize);

pub fn steps_text(n: usize) -> String {
    if n == 1 { "1 step".into() } else { format!("{n} steps") }
}

fn refs(step: &Step) -> Vec<ClipRef> {
    step.clips.iter().map(|(pack, name)| ClipRef { pack: pack.clone(), name: name.clone() }).collect()
}

/// Puts the kid where the step has it, doing what the step says.
fn lend(kid: &mut Kid, step: &Step) {
    (kid.at.offset, kid.at.yaw_deg) = (step.at, step.yaw);
    let clips = refs(step);
    if kid.play.clips != clips || kid.play.label != step.emote {
        kid.play = play_of(&step.emote, clips, true, &Play::default());
    }
}

/// Notes what became of the kid in the step it stands in for.
fn note(step: &mut Step, kid: &Kid) {
    (step.at, step.yaw) = (kid.at.offset, kid.at.yaw_deg);
    if refs(step) != kid.play.clips {
        step.clips = kid.play.clips.iter().map(|c| (c.pack.clone(), c.name.clone())).collect();
    }
    if step.emote != kid.play.label {
        step.emote = if step.clips.is_empty() { String::new() } else { kid.play.label.clone() };
    }
}

fn name_of(step: &Step) -> &str {
    if step.emote.is_empty() { "Stands still" } else { &step.emote }
}

/// The plan as plain lines, to have beside the game while acting it out.
pub fn script(title: &str, m: &Memory) -> String {
    let mut out = format!("{title}\n");
    if !m.prompt.is_empty() {
        out += &format!("{}\n", m.prompt);
    }
    for (i, s) in m.steps.iter().enumerate() {
        out += &format!("\n{}. At {:.0} s: {}, for {:.0} s", i + 1, m.start_of(i), name_of(s).to_lowercase(), s.secs);
        if !s.say.trim().is_empty() {
            out += &format!("\n   Say: {}", s.say.trim());
        }
    }
    out + "\n"
}

impl Memories {
    /// Before anything is drawn: the kid takes the place of the selected step when another one
    /// was selected, or when undo changed the project.
    pub fn follow(&mut self, cx: &mut Cx, stage: &mut Stage) {
        let generation = cx.session.generation;
        let scene = cx.session.project.scene();
        let Some(m) = &scene.memory else { return };
        let opened = self.of != scene.id;
        if opened {
            (self.of, self.selected, self.playing) = (scene.id, 0, None);
        }
        self.selected = self.selected.min(m.steps.len().saturating_sub(1));
        let now = (scene.id, self.selected, generation);
        if self.shown == Some(now) {
            return;
        }
        let other = !opened && self.shown.is_none_or(|(_, i, _)| i != self.selected);
        self.shown = Some(now);
        cx.session.record();
        let scene = cx.session.project.scene_mut();
        let (Some(m), Some(kid)) = (&scene.memory, scene.kids.first_mut()) else { return };
        scene.active = kid.id;
        if let Some(step) = m.steps.get(self.selected) {
            lend(kid, step);
            stage.restart(kid.id);
            let at = Vec3::from(step.at);
            // While it plays, the camera goes along anyway.
            if other && self.playing.is_none() && !stage.sees(at + Vec3::Y * 7.0, 8.0) {
                stage.camera.target += at - self.at;
            }
        }
        cx.session.absorb();
    }

    /// After everything is drawn: the step takes what happened to the kid.
    fn settle(&mut self, cx: &mut Cx, stage: &mut Stage) {
        // An emote dropped on the kid would otherwise arrive a frame later, as a step of its own
        // in the history.
        let mut emote = None;
        cx.actions.retain(|a| match a {
            Action::Emote { label, clips, effects } => {
                emote = Some((label.clone(), clips.clone(), *effects));
                false
            }
            _ => true,
        });
        let scene = cx.session.project.scene_mut();
        let (Some(m), Some(kid)) = (&mut scene.memory, scene.kids.first_mut()) else { return };
        if let Some((label, clips, effects)) = emote {
            kid.play = play_of(&label, clips, effects, &kid.play);
            stage.restart(kid.id);
        }
        if self.shown.is_some_and(|(_, i, _)| i == self.selected)
            && let Some(step) = m.steps.get_mut(self.selected)
        {
            note(step, kid);
        }
        // Right after it stopped, the camera is still where the kid was shown.
        if self.playing.is_none() && self.shown.is_some() {
            self.at = kid.at.offset.into();
        }
    }

    pub fn stop(&mut self) {
        self.playing = None;
        self.shown = None;
    }

    /// Selects a step, and shows its moment when the memory is being played.
    fn select(&mut self, i: usize, m: &Memory) {
        self.selected = i;
        if self.playing.is_some() {
            self.playing = Some(m.start_of(i));
        }
    }

    pub fn steps(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(m) = cx.session.project.scene().memory.clone() else { return };
        egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 8, top: 6, bottom: 4 }).show(ui, |ui| {
            self.transport(ui, &m, stage, cx);
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                if icon_text_button(ui, Icon::Plus, "Add step").on_hover_text("Another step after the selected one, at the same spot").clicked() {
                    self.add(cx, &m);
                }
                if icon_text_button(ui, Icon::Copy, "Copy as text").on_hover_text("The steps as plain lines, to have at hand while you act them out in the game").clicked() {
                    cx.ctx.copy_text(script(&cx.session.project.scene().name, &m));
                    cx.notes.info("Copied the steps");
                }
            });
        });
        let mut todo: Option<Todo> = None;
        scroll_body(ui, "steps", |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let now = self.playing.and_then(|t| m.at(t)).map(|m| m.step);
            for (i, s) in m.steps.iter().enumerate() {
                let on = now.unwrap_or(self.selected) == i;
                let (rect, r) = row(ui, on, ROW);
                let r = r.interact(Sense::click_and_drag());
                let p = palette();
                let badge = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(22.0, 22.0));
                ui.painter().circle_filled(badge.center(), 11.0, if on { p.accent } else { p.widget });
                ui.painter().text(badge.center(), Align2::CENTER_CENTER, (i + 1).to_string(), Type::Caption.font(), if on { p.on_accent() } else { p.text });
                let more = Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(height::CONTROL, height::CONTROL));
                let secs = ui.painter().text(pos2(more.left() - 4.0, rect.top() + 15.0), Align2::RIGHT_CENTER, format!("{:.1} s", s.secs), Type::Caption.font(), p.text_weak);
                let x = badge.right() + space::S;
                paint_text(ui.painter(), pos2(x, rect.top() + 15.0), name_of(s), Type::Body.font(), p.text, secs.left() - x - space::S);
                let say = s.say.trim().lines().next().unwrap_or_default();
                let under = if say.is_empty() { "Says nothing".to_owned() } else { format!("\u{201c}{say}\u{201d}") };
                paint_text(ui.painter(), pos2(x, rect.top() + 32.0), &under, Type::Caption.font(), p.text_weak, more.left() - x - 4.0);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, format!("Step {}: {}", i + 1, name_of(s))));
                r.dnd_set_drag_payload(Carried(i));
                if r.clicked() {
                    self.select(i, &m);
                }
                if r.dnd_hover_payload::<Carried>().is_some_and(|c| c.0 != i) {
                    let down = r.dnd_hover_payload::<Carried>().is_some_and(|c| c.0 < i);
                    let y = if down { rect.bottom() + 1.0 } else { rect.top() - 1.0 };
                    ui.painter().hline(rect.x_range(), y, Stroke::new(2.0, p.accent));
                }
                if let Some(c) = r.dnd_release_payload::<Carried>() {
                    todo = Some(Todo::Move(c.0, i));
                }
                let mut c = ui.new_child(egui::UiBuilder::new().id_salt(("step", i)).max_rect(more).layout(Layout::left_to_right(Align::Center)));
                let button = icon_button(&mut c, Icon::More, "Duplicate, move, delete");
                let mut menu = |ui: &mut egui::Ui| {
                    let mut ask = |ui: &mut egui::Ui, fine: bool, text: &str, what: Todo| {
                        if ui.add_enabled(fine, egui::Button::new(text)).clicked() {
                            todo = Some(what);
                            ui.close();
                        }
                    };
                    ask(ui, true, "Duplicate", Todo::Copy(i));
                    ask(ui, i > 0, "Move up", Todo::Move(i, i.saturating_sub(1)));
                    ask(ui, i + 1 < m.steps.len(), "Move down", Todo::Move(i, i + 1));
                    ui.separator();
                    ask(ui, m.steps.len() > 1, "Delete", Todo::Delete(i));
                };
                egui::Popup::menu(&button).show(&mut menu);
                r.context_menu(menu);
            }
        });
        if let Some(t) = todo
            && let Some(m) = &mut cx.session.project.scene_mut().memory
        {
            self.selected = t.run(&mut m.steps);
            self.shown = None;
        }
    }

    fn add(&mut self, cx: &mut Cx, m: &Memory) {
        let new = m.steps.get(self.selected).map(|s| Step { at: s.at, yaw: s.yaw, ..Step::default() }).unwrap_or_default();
        let at = (self.selected + 1).min(m.steps.len());
        if let Some(m) = &mut cx.session.project.scene_mut().memory {
            m.steps.insert(at, new);
        }
        self.selected = at;
        self.shown = None;
    }

    fn transport(&mut self, ui: &mut egui::Ui, m: &Memory, stage: &mut Stage, cx: &mut Cx) {
        let total = m.secs();
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::ToStart, "Back to the first step").clicked() {
                self.selected = 0;
                self.playing = self.playing.map(|_| 0.0);
            }
            let on = self.playing.is_some();
            let text = if on { "Stop" } else { "Play" };
            if primary_button(ui, if on { Icon::Stop } else { Icon::Play }, text).on_hover_text("Act out the whole memory").clicked() {
                stage.stop_walk(&mut cx.session.project);
                self.playing = (!on).then(|| m.start_of(self.selected));
                if !on && self.selected + 1 == m.steps.len() {
                    self.playing = Some(0.0);
                }
                self.shown = None;
            }
            if icon_toggle(ui, self.looping, Icon::Loop, "Start again at the end").clicked() {
                self.looping = !self.looping;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let at = self.playing.unwrap_or_else(|| m.start_of(self.selected));
                ui.label(Type::Body.weak(format!("{at:.1} of {total:.1} s")));
            });
        });
        // The whole memory as a bar: one part for each step, as long as it takes.
        let p = palette();
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::click_and_drag());
        let x = |t: f32| rect.left() + rect.width() * (t / total.max(0.01)).clamp(0.0, 1.0);
        for i in 0..m.steps.len() {
            let part = Rect::from_x_y_ranges(x(m.start_of(i))..=(x(m.start_of(i + 1)) - 1.0), rect.top() + 4.0..=rect.bottom() - 4.0);
            ui.painter().rect_filled(part, 2.0, if i == self.selected { p.accent.gamma_multiply(0.55) } else { p.widget_hover });
        }
        if let Some(t) = self.playing {
            ui.painter().vline(x(t), rect.y_range(), Stroke::new(2.0, p.text));
        }
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Place in the memory"));
        if let Some(at) = r.interact_pointer_pos().filter(|_| r.clicked() || r.dragged()) {
            let t = ((at.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0) * total;
            if self.playing.is_some() {
                self.playing = Some(t);
            }
            self.selected = m.at(t).map_or(0, |m| m.step);
        }
        r.on_hover_text("Click to go to a moment");
    }

    /// The memories of this project.
    pub fn list(&mut self, ui: &mut egui::Ui, cx: &mut Cx, ask: &mut Option<Ask>) {
        let of = |s: &Scene| {
            let m = s.memory.as_ref()?;
            let at = s.level.as_ref().map_or_else(|| "Studio".to_owned(), |l| super::level_title(cx.lib, &l.id));
            Some((s.id, s.name.clone(), format!("{at}, {}, {:.0} s", steps_text(m.steps.len()), m.secs())))
        };
        let list: Vec<_> = cx.session.project.scenes.iter().filter_map(of).collect();
        self.list.scenes(ui, cx, &list, ask, "New memory");
    }

    pub fn step(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(mut m) = cx.session.project.scene().memory.clone() else { return };
        let before = m.clone();
        let i = self.selected.min(m.steps.len().saturating_sub(1));
        let earlier = i.checked_sub(1).and_then(|i| m.steps.get(i)).map(|s| (s.at, s.yaw));
        scroll_body(ui, "step", |ui| {
            let Some(s) = m.steps.get_mut(i) else { return };
            ui.label(Type::Strong.text(format!("Step {}", i + 1)));
            ui.add_space(space::XS);
            property_with(ui, "Emote", |ui| {
                ui.add(egui::Label::new(name_of(s)).truncate());
                if !s.emote.is_empty() && icon_button(ui, Icon::Close, "Stand still instead").clicked()
                    && let Some(k) = cx.session.project.scene_mut().kids.first_mut()
                {
                    k.play = Play::default();
                }
            });
            slider_row(ui, "Takes", &mut s.secs, 0.5..=30.0, 4.0, ValueFormat::unit(1, " s"));
            if !s.clips.is_empty() {
                let whole = clips::emote_secs(&refs(s), false, 1.0, cx.lib).clamp(0.5, 120.0);
                if ui.add_enabled((whole - s.secs).abs() > 0.05, egui::Button::new(format!("As long as the emote, {whole:.1} s"))).clicked() {
                    s.secs = whole;
                }
            }
            ui.add_space(space::S);
            ui.label("Words over the kid");
            ui.add(egui::TextEdit::multiline(&mut s.say).desired_rows(2).desired_width(f32::INFINITY).char_limit(1000).hint_text("Nothing is said"));
            ui.add_space(space::S);
            ui.horizontal_wrapped(|ui| {
                let walk = stage.walk.is_some();
                if icon_text_button(ui, Icon::Walk, if walk { "Stop here" } else { "Walk to the spot" }).on_hover_text("Steer the kid with W A S D to where this step happens").clicked() {
                    self.playing = None;
                    stage.toggle_walk(&mut cx.session.project);
                }
                if let Some((at, yaw)) = earlier
                    && ui.button("Same spot as before").on_hover_text("Where the step before this one happens").clicked()
                    && let Some(k) = cx.session.project.scene_mut().kids.first_mut()
                {
                    (k.at.offset, k.at.yaw_deg) = (at, yaw);
                }
            });

            fold(ui, "About this memory", true, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    let themes: Vec<_> = cx.lib.prompts.iter().filter(|p| p.about == About::Memory).collect();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(!themes.is_empty(), |ui| {
                            egui::ComboBox::from_id_salt("themes").selected_text("From the game").height(320.0).show_ui(ui, |ui| {
                                for t in themes {
                                    if ui.selectable_label(m.prompt == t.text, &t.text).clicked() {
                                        m.prompt = t.text.clone();
                                    }
                                }
                            });
                        });
                    });
                });
                ui.add(egui::TextEdit::multiline(&mut m.prompt).desired_rows(2).desired_width(f32::INFINITY).char_limit(500).hint_text("What the memory shrine asks for"));
                ui.add_space(space::XS);
                ui.label("Notes");
                ui.add(egui::TextEdit::multiline(&mut m.notes).desired_rows(3).desired_width(f32::INFINITY).char_limit(20_000).hint_text("Props to bring, when to start"));
            });
            fold(ui, "How it gets into the game", false, |ui| {
                ui.add(egui::Label::new("Go to a memory shrine, start the recording and act the steps out. The game records how you move, many times a second, and shows it to others for 14 days.").wrap());
                ui.add_space(space::XS);
                hint(ui, "The app does not post memories. Placing one takes a spell or candles, which the app never touches, and how the game stores movement is only partly known. How long a recording may be is not in the game's files either; the shrine shows it.");
            });
        });
        if m != before {
            // The kid is the judge of place and emote; the rest is written here.
            cx.session.project.scene_mut().memory = Some(m);
        }
    }

    pub fn view(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let fresh = cx.session.project.scene().level.as_ref().is_some_and(|l| l.origin.is_none());
        let mut opts = ViewOpts::default();
        if let Some(t) = self.playing {
            opts.tools = false;
            opts.show = self.moment(cx, stage, t);
            ui.ctx().request_repaint();
        }
        let out = stage.view(ui, cx, opts);
        if stage.set().is_ready() || cx.session.project.scene().level.is_none() {
            self.marks(ui, out.rect, cx, stage);
        }
        self.settle(cx, stage);
        let scene = cx.session.project.scene();
        if fresh && scene.level.as_ref().is_some_and(|l| l.origin.is_some()) {
            // The kid was put on the ground of a level that just loaded. That is nobody's edit.
            cx.session.absorb();
        }
    }

    /// The scene `t` seconds into the memory, and the clock moved on.
    fn moment(&mut self, cx: &mut Cx, stage: &mut Stage, t: f32) -> Option<(u64, Show)> {
        let scene = cx.session.project.scene();
        let m = scene.memory.as_ref()?;
        let now = m.at(t)?;
        self.selected = now.step;
        stage.camera.target += Vec3::from(now.at) - self.at;
        self.at = now.at.into();
        let mut show = stage.live(scene, cx.lib, cx.dt);
        if let (Some(k), Some(step)) = (show.kids.first_mut(), m.steps.get(now.step)) {
            (k.at.offset, k.at.yaw_deg) = (now.at, now.yaw);
            k.clip = if now.walking { running(now.secs, cx.lib) } else { acting(step, now.secs, cx.lib) };
            k.fade = None;
        }
        let next = t + cx.dt;
        let end = m.secs();
        self.playing = if next < end { Some(next) } else { self.looping.then_some(0.0) };
        if self.playing.is_none() {
            self.shown = None;
        }
        Some((scene.id, show))
    }

    /// Words over the kid, and where the steps are.
    fn marks(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx, stage: &Stage) {
        let Some(m) = cx.session.project.scene().memory.clone() else { return };
        let p = palette();
        let painter = ui.painter_at(rect);
        let lens = Lens::new(&stage.camera, rect, ui, false, false);
        let now = self.playing.and_then(|t| m.at(t));
        let mut to = None;
        if stage.overlays && now.is_none() && m.steps.len() > 1 {
            let feet: Vec<_> = m.steps.iter().map(|s| lens.screen(Vec3::from(s.at) + Vec3::Y * 0.2)).collect();
            for w in feet.windows(2) {
                if let [Some(a), Some(b)] = w {
                    painter.add(egui::Shape::dashed_line(&[*a, *b], Stroke::new(1.5, p.accent.gamma_multiply(0.8)), 6.0, 5.0));
                }
            }
            for (i, at) in feet.iter().enumerate() {
                // The handles of the kid are at the selected one.
                let Some(at) = at.filter(|_| i != self.selected) else { continue };
                // Steps at one spot share a mark, the one of the first of them.
                if m.steps[..i].iter().any(|s| Vec3::from(s.at).distance(Vec3::from(m.steps[i].at)) < 0.5) {
                    continue;
                }
                let dot = Rect::from_center_size(at, vec2(20.0, 20.0));
                // A mark behind a side panel is neither drawn nor clicked.
                if !ui.clip_rect().contains_rect(dot) {
                    continue;
                }
                let r = ui.interact(dot, ui.scope_id().with(("spot", i)), Sense::click());
                painter.circle(at, 10.0, if r.hovered() { p.widget_hover } else { p.region }, Stroke::new(1.5, p.accent));
                painter.text(at, Align2::CENTER_CENTER, (i + 1).to_string(), Type::Caption.font(), p.text);
                if r.on_hover_text(format!("Step {}: {}", i + 1, name_of(&m.steps[i]))).clicked() {
                    to = Some(i);
                }
            }
        }
        if let Some(i) = to {
            self.select(i, &m);
        }
        let (step, at) = match now {
            Some(n) if n.walking => return,
            Some(n) => (n.step, n.at),
            None => (self.selected, m.steps.get(self.selected).map(|s| s.at).unwrap_or_default()),
        };
        let say = m.steps.get(step).map(|s| s.say.trim()).unwrap_or_default();
        if say.is_empty() {
            return;
        }
        let tall = cx.session.project.scene().kids.first().map_or(1.0, |k| k.at.scale) * 17.5;
        let Some(tip) = lens.screen(Vec3::from(at) + Vec3::Y * tall) else { return };
        bubble(&painter, rect, tip, say);
    }
}

/// Words in a rounded card with its point at `tip`, kept inside the view.
fn bubble(painter: &egui::Painter, view: Rect, tip: egui::Pos2, text: &str) {
    if !view.expand(80.0).contains(tip) {
        return;
    }
    let p = palette();
    let g = painter.layout(text.to_owned(), Type::Body.font(), p.text, 240.0);
    let size = g.size() + vec2(20.0, 14.0);
    let half = size.x * 0.5 + 8.0;
    let x = if view.width() > 2.0 * half { tip.x.clamp(view.left() + half, view.right() - half) } else { view.center().x };
    let card = Rect::from_center_size(pos2(x, (tip.y - 12.0 - size.y * 0.5).max(view.top() + size.y * 0.5 + 8.0)), size);
    let base = tip.x.clamp(card.left() + 14.0, card.right() - 14.0);
    painter.add(egui::Shape::convex_polygon(vec![pos2(base - 7.0, card.bottom() - 1.0), pos2(base + 7.0, card.bottom() - 1.0), pos2(base, card.bottom() + 8.0)], p.region, Stroke::NONE));
    painter.rect_filled(card, 8.0, p.region);
    painter.galley(card.min + vec2(10.0, 7.0), g, p.text);
}

fn acting(step: &Step, secs: f32, lib: &mut Library) -> Option<clips::Playing> {
    let play = Play { clips: refs(step), ..Play::default() };
    let clips = lib.clips_of(&play);
    clips::at(&clips, secs * CLIP_RATE, true, lib)
}

/// The run between two steps, by ground covered so that the feet stay planted.
fn running(secs: f32, lib: &mut Library) -> Option<clips::Playing> {
    let clip = lib.gaits.clip(Gait::Run)?.clone();
    clips::at(std::slice::from_ref(&clip), secs * PACE / RUN_CLIP_SPEED, true, lib)
}

#[derive(Clone, Copy, PartialEq)]
enum Todo {
    Copy(usize),
    Move(usize, usize),
    Delete(usize),
}

impl Todo {
    /// Returns the step to select.
    fn run(self, steps: &mut Vec<Step>) -> usize {
        match self {
            Self::Copy(i) if i < steps.len() => {
                steps.insert(i + 1, steps[i].clone());
                i + 1
            }
            Self::Move(a, b) if a < steps.len() && b < steps.len() => {
                let s = steps.remove(a);
                steps.insert(b, s);
                b
            }
            Self::Delete(i) if i < steps.len() && steps.len() > 1 => {
                steps.remove(i);
                i.min(steps.len() - 1)
            }
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_copied_moved_and_deleted() {
        let step = |s: &str| Step { emote: s.into(), ..Step::default() };
        let mut v = vec![step("a"), step("b"), step("c")];
        let names = |v: &[Step]| v.iter().map(|s| s.emote.clone()).collect::<String>();
        assert_eq!((Todo::Move(0, 2).run(&mut v), names(&v)), (2, "bca".into()));
        assert_eq!((Todo::Copy(1).run(&mut v), names(&v)), (2, "bcca".into()));
        assert_eq!((Todo::Delete(3).run(&mut v), names(&v)), (2, "bcc".into()));
        for _ in 0..5 {
            Todo::Delete(0).run(&mut v);
        }
        assert_eq!(names(&v), "c", "the last step stays");
    }

    #[test]
    fn the_script_reads_like_stage_directions() {
        let m = Memory { prompt: "A farewell".into(), steps: vec![Step { emote: "Wave".into(), secs: 3.0, say: "Goodbye".into(), ..Step::default() }, Step::default()], ..Memory::default() };
        assert_eq!(script("Harbour", &m), "Harbour\nA farewell\n\n1. At 0 s: wave, for 3 s\n   Say: Goodbye\n2. At 3 s: stands still, for 4 s\n");
    }
}
