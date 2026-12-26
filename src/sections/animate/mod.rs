//! Animate: the user's own movements, made of poses on a timeline.
//!
//! The kid in the middle is the selected kid of the open scene, at the playhead of the animation
//! that is open. Turning a joint there or in the Pose panel sets a pose at the playhead. Once it
//! is in the project an animation is an emote like any other: for kids, films and exports.

mod base;
mod files;
mod list;
#[cfg(test)]
mod tests;
mod timeline;

use super::studio::emotes::Emotes;
use super::studio::pose;
use super::{Pane, load_dock, store_dock};
use crate::core::prefs::Keys;
use crate::core::project::own_play;
use crate::core::{Action, Cx, Prefs};
use crate::stage::clips::{CLIP_RATE, Playing};
use crate::stage::{Stage, view::{Actor, ViewOpts}};
use data::kid::motion::{Key, Motion, Pose, RATE};
use data::kid::pose::CustomPoseState;
use egui::UiBuilder;
use serde::{Deserialize, Serialize};
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack};
use ui::icon::{Icon, primary_button};
use ui::theme::space;
use ui::widgets::{empty_state, hint, scroll_body};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Animations,
    Underneath,
    Pose,
    Timeline,
}

impl Panel for P {
    const ALL: &'static [Self] = &[P::Animations, P::Underneath, P::Pose, P::Timeline];

    fn title(self) -> &'static str {
        match self {
            P::Animations => "Animations",
            P::Underneath => "Start from",
            P::Pose => "Pose",
            P::Timeline => "Timeline",
        }
    }

    fn icon(self) -> Icon {
        match self {
            P::Animations => Icon::Folder,
            P::Underneath => Icon::Kid,
            P::Pose => Icon::Animate,
            P::Timeline => Icon::Key,
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Animations => "Your animations: make, import, use and export them",
            P::Underneath => "What the kid does where your poses do not change it: stand, or an emote",
            P::Pose => "The joints at the playhead",
            P::Timeline => "Poses over time",
        }
    }
}

fn home(p: P) -> Edge {
    match p {
        P::Animations | P::Underneath => Edge::Left,
        P::Pose => Edge::Right,
        P::Timeline => Edge::Bottom,
    }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(292.0, [Stack::new([P::Animations, P::Underneath])]),
        right: Side::new(312.0, [Stack::new([P::Pose])]),
        bottom: Side::new(236.0, [Stack::new([P::Timeline])]),
        floats: Vec::new(),
    }
}

pub struct Animate {
    dock: Dock<P>,
    /// Id of the animation that is open.
    open: u64,
    /// The playhead, in frames.
    at: u32,
    /// Where it runs while it plays.
    running: Option<f32>,
    /// Frames of the selected poses.
    sel: Vec<u32>,
    /// The joint being turned.
    joint: String,
    /// The other side follows.
    both: bool,
    copied: Option<Pose>,
    line: timeline::Timeline,
    emotes: Emotes,
    files: files::Files,
    naming: list::Naming,
}

impl Animate {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            dock: load_dock(prefs, "animate", layout()),
            open: 0,
            at: 0,
            running: None,
            sel: Vec::new(),
            joint: "R_armRoot".into(),
            both: false,
            copied: None,
            line: Default::default(),
            emotes: Emotes::without_own(),
            files: Default::default(),
            naming: Default::default(),
        }
    }

    fn motion<'a>(&self, cx: &'a Cx) -> Option<&'a Motion> {
        cx.session.project.animation(self.open)
    }

    /// Opens an animation at its start.
    fn show_animation(&mut self, id: u64) {
        (self.open, self.at, self.running) = (id, 0, None);
        self.sel.clear();
        self.line.fit();
    }

    /// A new one, with the kid as it stands for its first pose.
    fn make(&mut self, cx: &mut Cx) {
        let id = cx.session.project.add_animation(Motion { keys: vec![Key::default()], ..Motion::default() });
        self.show_animation(id);
    }

    /// Keeps what is open, where the playhead is and what is selected inside the project, as
    /// after undo.
    fn check(&mut self, cx: &Cx) {
        let project = &cx.session.project;
        if project.animation(self.open).is_none() {
            let id = project.animations.last().map_or(0, |a| a.id);
            self.show_animation(id);
        }
        let Some(m) = project.animation(self.open) else { return };
        self.at = self.at.min(m.frames);
        self.sel.retain(|f| m.key_at(*f).is_some());
    }

    fn seek(&mut self, frame: u32, cx: &Cx) {
        self.running = None;
        self.at = frame.min(self.motion(cx).map_or(0, |m| m.frames));
        cx.ctx.request_repaint();
    }

    fn toggle(&mut self, cx: &Cx) {
        let Some(m) = self.motion(cx) else { return };
        match self.running.take() {
            Some(f) => self.at = (f.round() as u32).min(m.frames),
            None => self.running = Some(if self.at >= m.frames { 0.0 } else { self.at as f32 }),
        }
        cx.ctx.request_repaint();
    }

    /// Moves the playhead on while it plays, as long as a round of the clip takes.
    fn run(&mut self, cx: &mut Cx) {
        let (Some(f), Some(m)) = (self.running, self.motion(cx)) else { return };
        let (frames, looping) = (m.frames as f32, m.looping);
        let round = self.clip(cx, looping).and_then(|c| Some(cx.lib.anims.as_mut()?.pass_secs(&c.entry, looping) / CLIP_RATE * RATE)).unwrap_or(frames);
        let next = f + cx.dt * RATE;
        self.running = if looping { Some(next.rem_euclid(round.max(1.0))) } else { (next < frames).then_some(next) };
        self.at = self.running.map_or(frames as u32, |f| (f as u32).min(frames as u32));
        cx.ctx.request_repaint();
    }

    /// The open animation as a clip at the playhead.
    fn clip(&self, cx: &Cx, looping: bool) -> Option<Playing> {
        let entry = cx.lib.clip(own_play(self.open).first()?)?.clone();
        Some(Playing { entry, secs: self.running.unwrap_or(self.at as f32) / RATE * CLIP_RATE, looping, effects: true })
    }

    /// The selected poses, or the one at the playhead.
    fn chosen(&self, m: &Motion) -> Vec<u32> {
        if !self.sel.is_empty() {
            return self.sel.clone();
        }
        m.key_at(self.at).map(|_| self.at).into_iter().collect()
    }

    /// Sets `pose` at the playhead.
    fn put(&mut self, cx: &mut Cx, pose: Pose) {
        self.stop(cx);
        let at = self.at;
        if let Some(m) = cx.session.project.animation_mut(self.open) {
            m.set_key(at, pose);
            self.sel = vec![at];
        }
    }

    /// Keeps what the kid shows at the playhead as a pose of its own.
    fn key(&mut self, cx: &mut Cx) {
        self.stop(cx);
        if let Some(pose) = self.motion(cx).map(|m| m.pose(self.at)) {
            self.put(cx, pose);
        }
    }

    fn stop(&mut self, cx: &Cx) {
        if self.running.is_some() {
            self.toggle(cx);
        }
    }

    fn copy(&mut self, cx: &mut Cx) {
        self.stop(cx);
        self.copied = self.motion(cx).map(|m| m.pose(self.at));
        cx.notes.info("The pose is copied. Move the playhead and paste it");
    }

    fn paste(&mut self, cx: &mut Cx, mirrored: bool) {
        match self.copied.clone() {
            Some(p) => self.put(cx, if mirrored { p.mirrored() } else { p }),
            None => cx.notes.info("Copy a pose first"),
        }
    }

    fn delete(&mut self, cx: &mut Cx) {
        let Some(gone) = self.motion(cx).map(|m| self.chosen(m)) else { return };
        if let Some(m) = cx.session.project.animation_mut(self.open) {
            m.keys.retain(|k| !gone.contains(&k.frame));
        }
        self.sel.clear();
    }

    /// The frame of the pose before or after the playhead.
    fn neighbour(&self, m: &Motion, after: bool) -> Option<u32> {
        let mut frames = m.keys.iter().map(|k| k.frame);
        if after { frames.find(|f| *f > self.at) } else { frames.rfind(|f| *f < self.at) }
    }

    fn step(&mut self, cx: &Cx, after: bool) {
        let end = self.motion(cx).map_or(0, |m| m.frames);
        let to = self.motion(cx).and_then(|m| self.neighbour(m, after)).unwrap_or(if after { end } else { 0 });
        self.sel.clear();
        self.seek(to, cx);
    }

    fn keys(&mut self, cx: &mut Cx) {
        let k = cx.prefs.keys.clone();
        let ctx = cx.ctx;
        if self.motion(cx).is_none() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let hit = |k: egui::Key| ctx.input(|i| i.modifiers.is_none() && i.key_pressed(k));
        if Keys::hit(ctx, &k.play) {
            self.toggle(cx);
        }
        if hit(egui::Key::ArrowLeft) {
            self.seek(self.at.saturating_sub(1), cx);
        }
        if hit(egui::Key::ArrowRight) {
            self.seek(self.at + 1, cx);
        }
        if hit(egui::Key::ArrowUp) {
            self.step(cx, false);
        }
        if hit(egui::Key::ArrowDown) {
            self.step(cx, true);
        }
        if hit(egui::Key::Home) {
            self.seek(0, cx);
        }
        if hit(egui::Key::End) {
            self.seek(u32::MAX, cx);
        }
        if Keys::hit(ctx, &k.key_frame) {
            self.key(cx);
        }
        if Keys::hit(ctx, "Delete") || Keys::hit(ctx, "Backspace") {
            self.delete(cx);
        }
        if hit(egui::Key::Escape) {
            self.sel.clear();
        }
        // The system turns Ctrl+C and Ctrl+V into events of their own.
        let (copy, paste, all) = ctx.input_mut(|i| {
            let copy = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
            let paste = i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::V);
            (copy || i.consume_key(egui::Modifiers::COMMAND, egui::Key::C), paste, i.consume_key(egui::Modifiers::COMMAND, egui::Key::A))
        });
        if copy {
            self.copy(cx);
        }
        if paste {
            self.paste(cx, false);
        }
        if all {
            self.sel = self.motion(cx).map(|m| m.keys.iter().map(|k| k.frame).collect()).unwrap_or_default();
        }
    }

    fn panel(&mut self, ui: &mut egui::Ui, p: P, cx: &mut Cx) {
        match p {
            P::Animations => self.animations(ui, cx),
            P::Underneath => self.underneath(ui, cx),
            P::Pose => self.pose(ui, cx),
            P::Timeline => self.timeline(ui, cx),
        }
    }

    /// The joints at the playhead as the posing tools take them.
    fn in_hand(&self, m: &Motion) -> CustomPoseState {
        let pose = m.pose(self.at);
        CustomPoseState { enabled: true, selected_bone: self.joint.clone(), hip_offset: pose.shift, bone_euler_deg: pose.turns.into_iter().collect(), ..Default::default() }
    }

    /// Takes back what the posing tools made of it.
    fn take_hand(&mut self, cx: &mut Cx, was: &CustomPoseState, now: CustomPoseState) {
        if now.hip_offset != was.hip_offset || now.bone_euler_deg != was.bone_euler_deg {
            let mut pose = Pose { shift: now.hip_offset, ..Pose::default() };
            for (b, e) in &now.bone_euler_deg {
                pose.set(b, *e);
            }
            self.put(cx, pose);
        }
        self.joint = now.selected_bone;
    }

    fn pose(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(m) = self.motion(cx) else {
            empty_state(ui, Icon::Kid, "Nothing to pose", "Make or open an animation first.", None);
            return;
        };
        let was = self.in_hand(m);
        let on_key = m.key_at(self.at).is_some();
        let mut now = was.clone();
        let mut both = self.both;
        scroll_body(ui, "animate-pose", |ui| {
            pose::joints(ui, &mut now, &mut both);
            ui.add_space(space::S);
            ui.horizontal(|ui| {
                if ui.add_enabled(now.has_any_edit(), egui::Button::new("Clear the pose")).on_hover_text("Back to what lies underneath, at this moment").clicked() {
                    now.clear_all();
                }
            });
            hint(ui, if on_key { "You are changing the pose at the playhead." } else { "Turning a joint adds a pose at the playhead." });
        });
        self.both = both;
        self.take_hand(cx, &was, now);
    }

    /// The kid in the middle.
    fn picture(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        if cx.session.project.kid().is_none() {
            if empty_state(ui, Icon::Kid, "Nobody to animate", "Add a kid to the scene to try your animation on.", Some("Add a kid")) {
                stage.add_kid(&mut cx.session.project, false, None);
            }
            return;
        }
        // What the panels changed is in this very picture.
        cx.lib.follow_animations(&cx.session.project.animations);
        let was = self.motion(cx).map(|m| self.in_hand(m));
        let joints = was.clone().filter(|_| self.running.is_none());
        let looping = self.running.is_some() && self.motion(cx).is_some_and(|m| m.looping);
        let actor = was.is_some().then(|| Actor { clip: self.clip(cx, looping), joints });
        let opts = ViewOpts { tools: !self.files.is_busy(), actor, ..ViewOpts::default() };
        // What stands in the scene is moved in World.
        stage.few_tools = true;
        let out = stage.view(ui, cx, opts);
        if let (Some(was), Some((now, _))) = (was, out.joints) {
            self.take_hand(cx, &was, now);
        }
    }
}


impl Pane for Animate {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        self.check(cx);
        self.keys(cx);
        self.run(cx);
        let area = ui.max_rect();
        let mut dock = std::mem::replace(&mut self.dock, Dock::new(DockLayout { floats: Vec::new(), ..layout() }));
        let centre = dock.show(ui, area, &mut |ui, p| self.panel(ui, p, cx));
        let mut view = ui.new_child(UiBuilder::new().id_salt("animate-view").max_rect(centre));
        view.set_clip_rect(centre);
        self.picture(&mut view, cx, stage);
        dock.show_floats(ui, area, &mut |ui, p| self.panel(ui, p, cx));
        self.dock = dock;
        for id in self.files.follow(cx, stage, self.open) {
            self.show_animation(id);
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        ui.add_enabled_ui(self.motion(cx).is_some(), |ui| {
            if primary_button(ui, Icon::Export, "Export animation").on_hover_text("Write it as a file  Ctrl+E").on_disabled_hover_text("Make an animation first").clicked() {
                self.files.ask();
            }
        });
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, _cx: &mut Cx, _stage: &mut Stage) {
        crate::sections::dock_menu(ui, &mut self.dock, home, || Dock::new(layout()));
    }

    fn shortcuts(&self, k: &Keys) -> Vec<(String, &'static str)> {
        super::keys_and_moves(&[
            (&k.play, "Play or pause"),
            ("Left and Right", "One frame back or on"),
            ("Up and Down", "To the pose before or after"),
            ("Home and End", "To the start or the end"),
            (&k.key_frame, "Keep the pose at the playhead"),
            ("Ctrl+C and Ctrl+V", "Copy and paste a pose"),
            ("Ctrl+A", "Select every pose"),
            ("Delete", "Remove the selected poses"),
            (&k.turn, "Turn joints in the picture"),
            (&k.move_tool, "Move the hips in the picture"),
            ("Shift", "Select more poses, or stretch them with the end"),
            ("Ctrl+wheel", "Zoom the timeline"),
        ])
    }

    fn export(&mut self, cx: &mut Cx) {
        if self.motion(cx).is_some() {
            self.files.ask();
        }
    }

    fn hint(&self, cx: &Cx, _stage: &Stage) -> String {
        if self.motion(cx).is_none() {
            return "Make an animation, or drop a .toyanim, .glb or .bvh file here".into();
        }
        format!("Move the playhead, click a joint and drag its rings. {} plays, {} keeps a pose", cx.prefs.keys.play, cx.prefs.keys.key_frame)
    }

    fn act(&mut self, action: Action, _cx: &mut Cx, _stage: &mut Stage) {
        if let Action::OpenAnimation(id) = action {
            self.show_animation(id);
        }
    }

    fn leave(&mut self, cx: &mut Cx, _stage: &mut Stage) {
        self.stop(cx);
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, "animate", &mut self.dock);
    }
}
