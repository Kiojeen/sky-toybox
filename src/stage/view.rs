//! The 3D view: draws the stage into a part of the window and lets the user steer it.

use super::build::fresh;
use super::gizmo::{Drag, Lens, Spot};
use super::place::{Dragged, closet_prop, scenery};
use super::pose_gizmo::PoseDrag;
use super::clips::Playing;
use super::{Selection, Show, Stage};
use data::kid::pose::CustomPoseState;
use crate::core::{Action, Cx};
use crate::core::prefs::Keys;
use egui::{Align2, Color32, CursorIcon, PointerButton, Rect, Response, Sense, Stroke, pos2, vec2};
use glam::Vec3;
use render::camera::{CameraPreset, OrbitCamera, FOV_RANGE_DEG, focal_mm_to_fov, fov_to_focal_mm};
use ui::icon::{icon_button, icon_toggle, paint_icon};
use ui::theme::{Type, space};
use ui::widgets::{centered_card, empty_state, floating_frame, hint, key_hint, progress_bar, slider_row, toggle_row};
use ui::{Icon, palette};

/// Where a bar goes that lies below the tools and not at the bottom, among the thumbs.
const UNDER_TOOLS: egui::Vec2 = vec2(space::S, 48.0);

/// The same upright, where the tools are at the right.
fn under_tools(ctx: &egui::Context) -> egui::Vec2 {
    if ui::Form::now(ctx) == ui::Form::Tall { vec2(space::S, space::S) } else { UNDER_TOOLS }
}

/// Between two frames of a scene that moves by itself while another window has the keyboard.
const RESTING: std::time::Duration = std::time::Duration::from_millis(33);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Move,
    Turn,
    Size,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Self::Select, Self::Move, Self::Turn, Self::Size];

    fn icon(self) -> Icon {
        match self {
            Self::Select => Icon::Select,
            Self::Move => Icon::Move,
            Self::Turn => Icon::Rotate,
            Self::Size => Icon::Scale,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Move => "Move",
            Self::Turn => "Turn",
            Self::Size => "Size",
        }
    }

    fn key(self, k: &Keys) -> &str {
        match self {
            Self::Select => &k.select,
            Self::Move => &k.move_tool,
            Self::Turn => &k.turn,
            Self::Size => &k.size,
        }
    }
}

#[derive(Default)]
pub(super) struct ViewState {
    pub(super) drag: Option<Drag>,
    /// The rest of the selection as it was when the drag began.
    pub(super) others: Vec<(usize, Spot)>,
    pub(super) pose_drag: Option<PoseDrag>,
    /// The size the picture was last drawn at, in pixels.
    pixels: [u32; 2],
    pub(super) hover: super::gizmo::Hover,
    pub(super) opened: super::menu::Opened,
}

/// What a section wants from the view this frame.
pub struct ViewOpts {
    /// Tool strip, handles and picking.
    pub tools: bool,
    /// Joints instead of handles.
    pub pose: bool,
    /// The user may move the camera.
    pub steer: bool,
    /// The selected kid acts this instead of what the project has it do.
    pub actor: Option<Actor>,
    /// A frame to draw instead of the live scene.
    pub show: Option<(u64, Show)>,
}

impl Default for ViewOpts {
    fn default() -> Self {
        Self { tools: true, pose: false, steer: true, actor: None, show: None }
    }
}

/// A kid at a moment of an animation that is being made.
pub struct Actor {
    pub clip: Option<Playing>,
    /// The pose its joints are worked on in, when they are shown.
    pub joints: Option<CustomPoseState>,
}

pub struct ViewOut {
    pub rect: Rect,
    pub response: Response,
    /// The camera was moved by hand this frame.
    pub steered: bool,
    /// What the live view showed, for capturing the same moment.
    pub show: Option<Show>,
    /// The actor's pose after this frame, and whether a joint is held.
    pub joints: Option<(CustomPoseState, bool)>,
}

/// Drag turns, right or middle drag slides, the wheel zooms; two fingers slide and zoom.
pub fn steer(camera: &mut OrbitCamera, ui: &egui::Ui, r: &Response, may_slide: bool) -> bool {
    // Two fingers slide and zoom at once; the first of them is also egui's pointer, which must not
    // turn the view meanwhile.
    if let Some(two) = ui.input(|i| i.multi_touch()) {
        if !r.rect.contains(two.center_pos) {
            return false;
        }
        let k = 900.0 / r.rect.height().max(1.0);
        if may_slide {
            camera.pan(two.translation_delta.x * k, two.translation_delta.y * k);
        }
        camera.distance = (camera.distance / two.zoom_delta.max(0.1)).clamp(2.5, 600.0);
        return true;
    }
    let mut moved = false;
    let delta = ui.input(|i| i.pointer.delta());
    if delta != egui::Vec2::ZERO {
        let slide = r.dragged_by(PointerButton::Secondary)
            || r.dragged_by(PointerButton::Middle)
            || (r.dragged_by(PointerButton::Primary) && ui.input(|i| i.modifiers.shift));
        if slide && may_slide {
            // Keeps the point under the pointer there, whatever the view's height.
            let k = 900.0 / r.rect.height().max(1.0);
            camera.pan(delta.x * k, delta.y * k);
            moved = true;
        } else if r.dragged_by(PointerButton::Primary) || slide {
            camera.auto_rotate = false;
            camera.orbit(delta.x, delta.y);
            moved = true;
        }
    }
    if r.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
    if r.contains_pointer() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        if scroll.abs() > 0.01 {
            camera.zoom(scroll * 1.15);
            moved = true;
        }
        if pinch != 1.0 {
            camera.distance = (camera.distance / pinch).clamp(2.5, 600.0);
            moved = true;
        }
    }
    moved
}

impl Stage {
    /// Fills the space left in `ui` with the stage.
    pub fn view(&mut self, ui: &mut egui::Ui, cx: &mut Cx, opts: ViewOpts) -> ViewOut {
        let size = ui.available_size().max(vec2(64.0, 64.0));
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let tall = ui::Form::now(ui.ctx()) == ui::Form::Tall;
        let room = self.room.take().filter(|_| tall).unwrap_or(rect);
        let mut out = ViewOut { rect, response, steered: false, show: None, joints: None };
        if cx.lib.outfits.is_none() || !self.render.is_ready() {
            self.waiting(ui, rect, cx);
            return out;
        }
        self.follow(&cx.session.project);
        (self.items, self.grid) = (cx.lib.items.clone(), cx.prefs.grid);
        let ctx = ui.ctx().clone();

        // Walking and flying, the fingers have places of their own on the view.
        let hands = (self.walk.is_some() || self.fly) && opts.steer && opts.show.is_none() && ui::form::touch(&ctx);
        let all_buttons = self.fly || self.walk.as_ref().is_some_and(|w| w.flying());
        // Not where a swipe is the phone's own.
        let reach = rect.with_max_y(rect.bottom().min(ctx.content_rect().bottom()));
        if hands {
            self.fingers.follow(&ctx, ui.layer_id(), reach, all_buttons);
        } else {
            self.fingers.let_go();
        }
        // The camera moves before the frame is drawn, so the picture never trails the hand.
        let holding = self.view.drag.is_some() || self.view.pose_drag.is_some();
        if opts.steer && !holding {
            out.steered = if hands && ui.input(|i| i.any_touches()) { self.steer_by_hand() } else { self.steer(ui, &out.response) };
        }
        if opts.steer && opts.show.is_none() {
            let before = self.camera.target;
            self.step_moves(cx, &ctx);
            out.steered |= before != self.camera.target;
        }

        let ppp = ctx.pixels_per_point();
        self.view.pixels = [
            ((rect.width() * ppp).round() as u32).clamp(64, 3840),
            ((rect.height() * ppp).round() as u32).clamp(64, 2400),
        ];
        let live = opts.show.is_none();
        let moving = live && self.is_moving(cx.session.project.scene());
        // A window behind others, with nobody at its keys, needs no more than a calm picture.
        let resting = moving && self.walk.is_none() && self.acting.is_empty() && !ctx.input(|i| i.focused);
        let drawn = if live { self.drawn_size(self.view.pixels, cx.prefs.detail, cx.dt, moving && !resting) } else { self.view.pixels };
        self.render.ensure_size(cx.gpu, drawn);
        let project = &cx.session.project;
        let (scene, show) = match opts.show {
            Some((id, show)) => (project.scene_by_id(id).unwrap_or(project.scene()), show),
            None => {
                let scene = project.scene();
                let mut show = self.live(scene, cx.lib, cx.dt);
                if let Some(a) = &opts.actor
                    && let Some(kid) = show.kids.get_mut(show.active)
                {
                    (kid.visible, kid.clip, kid.fade) = (true, a.clip.clone(), None);
                    let in_hand = scene.active_kid().is_some_and(|k| k.pose.prop_in_hand);
                    kid.pose = Some(CustomPoseState { prop_in_hand: in_hand, ..Default::default() });
                }
                (scene, show)
            }
        };
        self.draw(cx.gpu, cx.lib, project, scene, &show, &ctx, cx.jobs);
        if live && self.is_moving(scene) {
            if resting {
                ctx.request_repaint_after(RESTING);
            } else {
                ctx.request_repaint();
            }
        }
        let painter = ui.painter_at(rect);
        painter.image(self.render.texture_id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        shade_the_clock(&painter, rect, ctx.content_rect().top());

        if live && self.set.is_ready() {
            cx.session.record();
            if self.settle_level(&mut cx.session.project) {
                cx.session.absorb();
                ctx.request_repaint();
            }
        }

        if live {
            self.take_drop(ui, &out.response, rect, cx);
        }
        let acting = opts.actor.is_some();
        let posing = opts.pose || acting;
        if opts.tools && self.walk.is_none() {
            let lens = Lens::new(&self.camera, rect, ui, out.response.contains_pointer(), holding);
            let held = if !self.overlays {
                false
            } else if let Some(a) = opts.actor {
                let at = cx.session.project.kid().map(|k| k.at).unwrap_or_default();
                a.joints.is_some_and(|mut pose| {
                    let held = self.pose_handles(&painter, &lens, &mut pose, at);
                    out.joints = Some((pose, held));
                    held
                })
            } else if opts.pose {
                cx.session.project.kid_mut().is_some_and(|k| self.pose_handles(&painter, &lens, &mut k.pose, k.at))
            } else {
                self.handles(&painter, &lens, &mut cx.session.project)
            };
            if !held && !posing && self.overlays {
                let now = ui.input(|i| i.time);
                let scene = cx.session.project.scene();
                if self.hover(&painter, &lens, scene, now) {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(0.09));
                }
                if self.view.hover.layer.is_some() && self.tool == super::Tool::Select {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
            }
            if !held && !hands && out.response.clicked() && !posing
                && let Some(p) = out.response.interact_pointer_pos()
            {
                self.touched = self.pick_at(&lens, p, &mut cx.session.project);
            }
            if !posing && self.overlays {
                self.picture_menu(&out.response, &lens, cx);
            }
            if out.response.double_clicked() {
                self.frame_selection(cx.session.project.scene());
            }
        }
        if hands {
            let up = if self.fly || all_buttons { Icon::ChevronUp } else { Icon::Jump };
            self.fingers.draw(&painter, reach, all_buttons, [up, Icon::ChevronDown, Icon::Fast]);
        }
        if opts.tools {
            if tall {
                self.hand_tools(ui, room, cx, !acting, posing);
                if !posing {
                    self.offer(ui, room, cx);
                }
            } else {
                self.tool_strip(ui, rect, cx, !acting);
            }
            if !ui::Form::now(&ctx).is_small() {
                self.compass(ui, rect);
            }
            if self.walk.is_some() {
                self.walk_bar(ui, room, cx);
            } else if self.fly {
                self.fly_bar(ui, room, cx);
            }
        }
        self.level_card(ui, room, cx);
        out.show = live.then_some(show);
        out
    }

    pub(crate) fn steer(&mut self, ui: &egui::Ui, r: &Response) -> bool {
        let (yaw, pitch) = (self.camera.yaw, self.camera.pitch);
        let moved = steer(&mut self.camera, ui, r, self.walk.is_none());
        // Turned by hand, the view stays where the user put it for a moment.
        if let Some(w) = &mut self.walk
            && (yaw, pitch) != (self.camera.yaw, self.camera.pitch)
        {
            w.looked = 0.0;
        }
        moved
    }

    /// Turns and zooms by the fingers that are on no stick or button.
    fn steer_by_hand(&mut self) -> bool {
        let hand = self.fingers.asked;
        if hand.look != egui::Vec2::ZERO {
            self.camera.auto_rotate = false;
            self.camera.orbit(hand.look.x, hand.look.y);
            if let Some(w) = &mut self.walk {
                w.looked = 0.0;
            }
        }
        if hand.pinch != 0.0 {
            self.camera.zoom(hand.pinch * 1.5);
        }
        hand.look != egui::Vec2::ZERO || hand.pinch != 0.0
    }

    /// The ground under a point of the view, at the height of the selected kid.
    pub fn ground_at(&self, lens: &Lens, p: egui::Pos2, y: f32) -> [f32; 3] {
        let (from, dir) = lens.ray(p);
        // What the pointer is on, when that is something to stand on.
        if let Some((_, t)) = self.render.pick(from, dir) {
            let hit = from + dir * t;
            if let Some(fy) = self.floor(hit.x, hit.z, hit.y + 1.0).filter(|fy| (fy - hit.y).abs() < 2.0) {
                return [hit.x, fy, hit.z];
            }
        }
        let hit = lens.on_ground(p, y).filter(|h| h.distance(self.camera.target) < 400.0).unwrap_or(self.camera.target);
        [hit.x, self.floor(hit.x, hit.z, y + 12.0).unwrap_or(y), hit.z]
    }

    /// Follows something dragged from a list, and takes it when it is let go.
    fn take_drop(&mut self, ui: &egui::Ui, r: &Response, rect: Rect, cx: &mut Cx) {
        let over = r.dnd_hover_payload::<Dragged>();
        let dropped = r.dnd_release_payload::<Dragged>();
        self.ghost = None;
        let Some(what) = dropped.clone().or(over) else { return };
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else { return };
        let lens = Lens::new(&self.camera, rect, ui, true, false);
        let y = cx.session.project.kid().map_or(0.0, |k| k.at.offset[1]);
        let at = self.ground_at(&lens, p, y);
        if dropped.is_some() {
            match &*what {
                Dragged::Scenery(n) | Dragged::Prop(n) => {
                    let at = self.beside(at).to_array();
                    self.add_prop(&mut cx.session.project, cx.lib, n, Some(at));
                }
                Dragged::Item(n) => {
                    self.pick_kid(&lens, p, cx);
                    cx.act(Action::Wear(n.clone()));
                }
                Dragged::Emote { label, clips, effects } => {
                    self.pick_kid(&lens, p, cx);
                    cx.act(Action::Emote { label: label.clone(), clips: clips.clone(), effects: *effects });
                }
                Dragged::Placeable(n) => {
                    let items = cx.lib.items.clone();
                    if let Some(it) = items.as_ref().and_then(|i| i.get(n)) {
                        let at = self.spot_for(it, &lens, p, at);
                        self.place_item(&mut cx.session.project, it, Some(at));
                    }
                }
                Dragged::Set(i) => {
                    if let Some(s) = items::sets::SETS.get(*i) {
                        let at = self.beside(at);
                        self.place_set(&mut cx.session.project, cx.lib, s, Some(at));
                    }
                }
                Dragged::Level(id) => cx.act(Action::UseLevel(id.clone())),
                Dragged::Sound { .. } => {}
            }
            return;
        }
        let takes = !matches!(&*what, Dragged::Sound { .. });
        ui.ctx().set_cursor_icon(if takes { CursorIcon::Grabbing } else { CursorIcon::NoDrop });
        let on_ground = matches!(&*what, Dragged::Scenery(_) | Dragged::Prop(_) | Dragged::Placeable(_) | Dragged::Set(_));
        let mut at = if on_ground { self.beside(at).to_array() } else { at };
        if on_ground {
            self.ghost = match &*what {
                Dragged::Scenery(n) => cx.lib.stage_meshes.iter().find(|m| m.name == *n).map(|e| scenery(e, &cx.lib.world_textures, at)),
                Dragged::Prop(n) => cx.lib.outfits.as_ref().and_then(|c| closet_prop(n, c, at)),
                Dragged::Placeable(n) => cx.lib.items.as_ref().and_then(|i| i.get(n)).map(|it| {
                    let (spot, turn) = self.spot_for(it, &lens, p, at);
                    at = spot.to_array();
                    fresh(it, spot, turn)
                }),
                _ => None,
            };
            let painter = ui.painter_at(rect);
            let pts = super::gizmo::ring(&lens, Vec3::from(at) + Vec3::Y * 0.05, Vec3::Y, 2.6);
            super::gizmo::draw_ring(&painter, &pts, palette().accent);
        }
        ui.ctx().request_repaint();
    }

    /// Makes the kid under the pointer the selected one.
    fn pick_kid(&mut self, lens: &Lens, p: egui::Pos2, cx: &mut Cx) {
        let before = cx.session.project.scene().active;
        self.pick_at(lens, p, &mut cx.session.project);
        if self.selection != Selection::Kid {
            self.selection = Selection::Kid;
            cx.session.project.scene_mut().active = before;
        }
    }

    fn tool_strip(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx, may_go: bool) {
        let keys = cx.prefs.keys.clone();
        let mut walk = false;
        let small = ui::Form::now(ui.ctx()).is_small();
        // Dressing a kid on a phone, one looks and walks. What moves things is in World, and here
        // while joints are posed.
        let few = small && self.few_tools && may_go;
        if few {
            self.tool = Tool::Select;
        }
        egui::Area::new(egui::Id::unique("stage-tools"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.left_top() + vec2(space::S, space::S))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| {
                    // In a second row where an open panel leaves the view of a phone too narrow.
                    ui.set_max_width(rect.width() - 4.0 * space::S);
                    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
                    let row = egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(small);
                    ui.allocate_ui_with_layout(size, row, |ui| {
                        // The larger faces of a phone's buttons need the gaps' room.
                        ui.spacing_mut().item_spacing.x = if small { 0.0 } else { 2.0 };
                        for t in Tool::ALL.into_iter().filter(|_| !few) {
                            // Joints have one size.
                            if t == Tool::Size && !may_go {
                                continue;
                            }
                            let on = self.tool == t && !self.fly && self.walk.is_none();
                            if icon_toggle(ui, on, t.icon(), &format!("{} ({})", t.label(), t.key(&keys))).clicked() {
                                self.tool = t;
                                self.fly = false;
                            }
                        }
                        // Lines between them would cost a phone the room of a button.
                        let line = |ui: &mut egui::Ui| if !small {
                            ui.separator();
                        };
                        line(ui);
                        if may_go {
                            if icon_toggle(ui, self.walk.is_some(), Icon::Walk, &format!("Walk and fly as the kid ({})", keys.walk)).clicked() {
                                walk = true;
                            }
                            if icon_toggle(ui, self.fly, Icon::Fly, &format!("Fly the camera alone with W A S D, Q and E; the kid stays where it is ({})", keys.fly)).clicked() {
                                self.fly = !self.fly;
                            }
                            line(ui);
                        }
                        if may_go && !few {
                            let grid = &mut cx.prefs.grid;
                            if icon_toggle(ui, *grid, Icon::Magnet, "Keep to a grid: things move and turn in steps. Hold Ctrl for the opposite").clicked() {
                                *grid = !*grid;
                            }
                        }
                        if icon_toggle(ui, false, Icon::Focus, &format!("Frame the selection ({})", keys.frame)).clicked() {
                            self.frame_selection(cx.session.project.scene());
                        }
                        let camera = icon_toggle(ui, false, Icon::Aperture, "Camera angles and lens");
                        egui::Popup::menu(&camera)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| self.camera_menu(ui, cx));
                        if icon_toggle(ui, self.overlays, Icon::Eye, "Show handles and marks").clicked() {
                            self.overlays = !self.overlays;
                        }
                    });
                });
            });
        if walk {
            self.toggle_walk(&mut cx.session.project);
        }
    }

    pub(super) fn camera_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui.set_width(236.0);
        hint(ui, "Look at the kid from");
        ui.columns(2, |cols| {
            for (i, p) in CameraPreset::ALL.into_iter().enumerate() {
                if cols[i % 2].button(preset_label(p)).clicked() {
                    self.use_angle(p, cx.session.project.scene());
                }
            }
        });
        ui.add_space(space::S);
        self.lens_rows(ui);
        toggle_row(ui, "Turn slowly by itself", &mut self.camera.auto_rotate);
    }

    /// Focal length and tilt of the live camera.
    pub fn lens_rows(&mut self, ui: &mut egui::Ui) {
        let mut mm = fov_to_focal_mm(self.camera.fov_deg);
        let widest = fov_to_focal_mm(*FOV_RANGE_DEG.end()).ceil();
        let longest = fov_to_focal_mm(*FOV_RANGE_DEG.start()).floor();
        if slider_row(ui, "Lens", &mut mm, widest..=longest, 35.0, ui::widgets::ValueFormat::unit(0, " mm")) {
            // The subject keeps its size, so a long lens flattens instead of zooming in.
            self.camera.set_fov(focal_mm_to_fov(mm), true);
        }
        slider_row(ui, "Tilt", &mut self.camera.roll_deg, -45.0..=45.0, 0.0, ui::widgets::ValueFormat::unit(0, "°"));
    }

    /// One of the ready-made angles, around the selected kid and turned with it.
    pub fn use_angle(&mut self, p: CameraPreset, scene: &crate::core::project::Scene) {
        self.camera.auto_rotate = false;
        self.camera.apply_preset(p);
        if let Some(k) = scene.active_kid() {
            let turn = glam::Quat::from_rotation_y(k.at.yaw_deg.to_radians());
            self.camera.target = Vec3::from(k.at.offset) + turn * self.camera.target * k.at.scale;
            self.camera.yaw -= k.at.yaw_deg.to_radians();
            self.camera.distance *= k.at.scale.max(0.3);
        }
    }

    /// The axes at the top right: click one to look along it, drag to turn.
    fn compass(&mut self, ui: &mut egui::Ui, rect: Rect) {
        const SIZE: f32 = 68.0;
        const TOOLS: f32 = 268.0;
        // Beside the tools, or under them where the view is too narrow for both.
        let down = if rect.width() < TOOLS + SIZE + 2.0 * space::M { 40.0 } else { 0.0 };
        let area = Rect::from_min_size(pos2(rect.right() - SIZE - space::M, rect.top() + space::M + down), vec2(SIZE, SIZE));
        let r = ui.interact(area, ui.scope_id().with("compass"), Sense::click_and_drag());
        let painter = ui.painter_at(area);
        let c = area.center();
        if r.hovered() || r.dragged() {
            painter.circle_filled(c, SIZE * 0.5, Color32::from_black_alpha(90));
        }
        if r.dragged() {
            let d = ui.input(|i| i.pointer.delta());
            self.camera.orbit(d.x, d.y);
        }
        let (right, up, back) = self.camera.basis();
        let mut ends: Vec<(Vec3, usize, bool)> =
            super::gizmo::AXES.iter().enumerate().flat_map(|(i, (a, _))| [(*a, i, true), (-*a, i, false)]).collect();
        ends.sort_by(|a, b| a.0.dot(back).total_cmp(&b.0.dot(back)));
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|_| r.hovered());
        let mut over = None;
        for (dir, axis, plus) in ends {
            let p = c + vec2(dir.dot(right), -dir.dot(up)) * SIZE * 0.36;
            let depth = 0.6 + 0.4 * (dir.dot(back) * 0.5 + 0.5);
            let color = super::gizmo::AXES[axis].1.gamma_multiply(if plus { depth } else { depth * 0.55 });
            let radius = if plus { 7.0 } else { 4.0 };
            if pointer.is_some_and(|q| q.distance(p) < radius + 3.0) {
                over = Some(dir);
            }
            if plus {
                painter.line_segment([c, p], Stroke::new(1.5, color));
            }
            painter.circle_filled(p, radius, if over == Some(dir) { Color32::WHITE } else { color });
            if plus {
                painter.text(p, Align2::CENTER_CENTER, ["X", "Y", "Z"][axis], Type::Caption.font(), Color32::from_black_alpha(220));
            }
        }
        if r.clicked()
            && let Some(dir) = over
        {
            self.camera.snap_to_axis(dir);
        }
        r.on_hover_text("Click an axis to look along it, drag to turn");
    }

    /// The bar under a walking kid: the cape's light, the speaker and the keys; and the card of
    /// the keys, which can be closed.
    /// While the camera flies by itself: how fast, and which keys move it. The wheel still zooms,
    /// and the speed grows with the zoom, so the slider is a share of that.
    fn fly_bar(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx) {
        let prefs = &mut *cx.prefs;
        let touch = ui::form::touch(ui.ctx());
        egui::Area::new(egui::Id::unique("fly-bar"))
            .order(egui::Order::Middle)
            .pivot(if touch { Align2::LEFT_TOP } else { Align2::CENTER_BOTTOM })
            .fixed_pos(if touch { rect.left_top() + under_tools(ui.ctx()) } else { rect.center_bottom() - vec2(0.0, space::M) })
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(Type::Caption.weak(if touch { "Speed" } else { "Camera speed" }));
                        let (lo, hi) = super::play::CAMERA_SPEEDS;
                        ui.add(egui::Slider::new(&mut prefs.camera_speed, lo..=hi).logarithmic(true).max_decimals(2).suffix("\u{d7}"))
                            .on_hover_text("How fast W A S D, Q and E move the camera. Shift is four times as fast.");
                        if !touch && ui.add_enabled(prefs.camera_speed != 1.0, egui::Button::new("Usual")).on_hover_text("Back to the usual speed").clicked() {
                            prefs.camera_speed = 1.0;
                        }
                        if touch {
                            return;
                        }
                        ui.separator();
                        ui.label(Type::Caption.weak("W A S D move, Q and E down and up, Shift faster"));
                    });
                });
            });
    }

    fn walk_bar(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx) {
        let Some(w) = &self.walk else { return };
        let (left, most) = (w.wing_energy, w.max_wing_energy);
        let prefs = &mut *cx.prefs;
        // Thumbs are where the bar would be, and they need no list of keys.
        let touch = ui::form::touch(ui.ctx());
        let bar = egui::Area::new(egui::Id::unique("walk-bar"))
            .order(egui::Order::Middle)
            .pivot(if touch { Align2::LEFT_TOP } else { Align2::CENTER_BOTTOM })
            .fixed_pos(if touch { rect.left_top() + under_tools(ui.ctx()) } else { rect.center_bottom() - vec2(0.0, space::M) })
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // The cape's light: one mark per flap left.
                        let p = palette();
                        ui.add_space(space::XS);
                        for i in 0..most as usize {
                            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            let full = (left - i as f32).clamp(0.0, 1.0);
                            ui.painter().circle_filled(r.center(), 3.5, p.widget.lerp_to_gamma(p.accent, full));
                        }
                        ui.separator();
                        let on = prefs.movement_sounds;
                        let (icon, tip) = if on { (Icon::Speaker, "Mute movement sounds") } else { (Icon::Mute, "Play movement sounds") };
                        if icon_toggle(ui, false, icon, tip).clicked() {
                            prefs.movement_sounds = !on;
                        }
                        if !touch && icon_toggle(ui, prefs.walk_keys, Icon::Help, "Show the keys").clicked() {
                            prefs.walk_keys = !prefs.walk_keys;
                        }
                    });
                });
            })
            .response
            .rect;
        if !prefs.walk_keys || touch {
            return;
        }
        // Beside the bar where there is room, above it where there is not. The card's width is
        // last frame's; on the first frame it is guessed.
        let id = egui::Id::unique("walk-keys");
        let wide = ui.ctx().memory(|m| m.area_rect(id)).map_or(260.0, |r| r.width());
        let beside = rect.left() + space::M + wide + space::S <= bar.left();
        let bottom = if beside { rect.bottom() - space::M } else { bar.top() - space::S };
        egui::Area::new(id)
            .order(egui::Order::Middle)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(egui::pos2(rect.left() + space::M, bottom))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| {
                    // A set width: the close button, laid out from the right, would take all there is.
                    ui.set_width(230.0);
                    ui.horizontal(|ui| {
                        ui.label(Type::Strong.text("Keys"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, Icon::Close, "Close the keys").clicked() {
                                prefs.walk_keys = false;
                            }
                        });
                    });
                    let stop = (prefs.keys.walk.as_str(), "stop walking");
                    egui::Grid::new("walk-keys-grid").num_columns(2).spacing(vec2(space::S, space::XS)).show(ui, |ui| {
                        for (keys, what) in super::play::KEYS.into_iter().chain([stop]) {
                            key_hint(ui, keys);
                            ui.label(Type::Caption.weak(what));
                            ui.end_row();
                        }
                    });
                });
            });
    }

    /// Progress while a level loads, or why it did not.
    fn level_card(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx) {
        if let Some((at, doing)) = self.set.loading() {
            let title = cx.session.project.scene().level.as_ref().and_then(|l| cx.lib.level(&l.id)).map_or("the level".to_owned(), |l| l.title.clone());
            centered_card(ui, rect, "level-loading", |ui| {
                ui.set_width(280.0);
                ui.label(Type::Strong.text(format!("Loading {title}")));
                ui.add_space(space::S);
                progress_bar(ui, 280.0, (at > 0.0).then_some(at));
                ui.add_space(space::XS);
                ui.horizontal(|ui| {
                    hint(ui, if doing.is_empty() { "Starting".to_owned() } else { doing });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Stop").clicked() {
                            self.set.cancel_loading();
                        }
                    });
                });
            });
        } else if let Some(why) = self.set.failed().map(str::to_owned) {
            centered_card(ui, rect, "level-failed", |ui| {
                ui.set_width(300.0);
                ui.label(Type::Strong.text("The level is not loaded"));
                ui.add_space(space::XS);
                ui.label(Type::Body.weak(why));
                ui.add_space(space::S);
                ui.horizontal(|ui| {
                    if ui.button("Try again").clicked() {
                        self.retry_level();
                    }
                    if ui.button("Go without it").clicked() {
                        cx.session.project.scene_mut().level = None;
                    }
                });
            });
        }
    }

    /// Before the game's files are in.
    pub(crate) fn waiting(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx) {
        ui.painter().rect_filled(rect, 0.0, palette().window);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        if let Some(e) = &cx.lib.error {
            if empty_state(&mut child, Icon::Warning, "Sky's files could not be read", e, Some(if phone::HERE { crate::shell::FIND_GAME } else { "Choose the game's folder" })) {
                cx.act(Action::ChooseGameFolder);
            }
        } else if cx.lib.root.is_none() {
            if empty_state(
                &mut child,
                Icon::Folder,
                "Where is Sky installed?",
                "Outfits, levels, textures and sounds are read from your own copy of the game.",
                Some(if phone::HERE { crate::shell::FIND_GAME } else { "Choose the game's folder" }),
            ) {
                cx.act(Action::ChooseGameFolder);
            }
        } else {
            let p = palette();
            let t = ui.input(|i| i.time) as f32;
            let c = rect.center();
            paint_icon(ui.painter(), Rect::from_center_size(c - vec2(0.0, 16.0), vec2(28.0, 28.0)), Icon::Kid, p.text_weak.gamma_multiply(0.55 + 0.35 * (t * 2.2).sin()));
            ui.painter().text(c + vec2(0.0, 14.0), Align2::CENTER_TOP, "Opening the closet", Type::Body.font(), p.text_weak);
            ui.ctx().request_repaint();
        }
    }

    /// Single keys of the view.
    pub fn keys(&mut self, cx: &mut Cx) {
        let k = cx.prefs.keys.clone();
        let ctx = cx.ctx;
        // Delete in a dialog is not meant for the scene behind it.
        if ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        if Keys::hit(ctx, &k.walk) {
            self.toggle_walk(&mut cx.session.project);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.walk.is_some() {
            self.stop_walk(&mut cx.session.project);
        }
        if self.walk.is_some() {
            return;
        }
        if Keys::hit(ctx, &k.fly) {
            self.fly = !self.fly;
        }
        // Flying uses letters that are tools otherwise.
        if !self.fly {
            for t in Tool::ALL {
                if Keys::hit(ctx, t.key(&k)) {
                    self.tool = t;
                }
            }
        }
        if Keys::hit(ctx, &k.frame) {
            self.frame_selection(cx.session.project.scene());
        }
        if Keys::hit(ctx, "Delete") {
            self.delete_selection(&mut cx.session.project);
        }
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)) {
            self.duplicate_selection(&mut cx.session.project);
        }
    }
}

/// A phone writes its clock on the picture, in white: behind it the picture is darker.
fn shade_the_clock(painter: &egui::Painter, rect: Rect, clear: f32) {
    if clear <= rect.top() + 1.0 {
        return;
    }
    let to = rect.with_max_y(clear + 22.0);
    let (dark, none) = (Color32::from_black_alpha(120), Color32::TRANSPARENT);
    let mut m = egui::Mesh::default();
    for (at, c) in [(to.left_top(), dark), (to.right_top(), dark), (to.right_bottom(), none), (to.left_bottom(), none)] {
        m.colored_vertex(at, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    painter.add(m);
}

pub fn preset_label(p: CameraPreset) -> &'static str {
    match p {
        CameraPreset::FullFront => "Front",
        CameraPreset::ThreeQuarter => "Three-quarter",
        CameraPreset::BackCape => "Back and cape",
        CameraPreset::FaceCloseup => "Face",
        CameraPreset::LowHero => "From below",
        CameraPreset::HighTop => "From above",
        CameraPreset::SideProfile => "Side",
        CameraPreset::WideEstablishing => "Wide",
        CameraPreset::OverShoulder => "Over the shoulder",
    }
}
