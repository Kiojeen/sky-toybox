//! The figure on the printer's plate: turned with the pointer, painted with the check results,
//! with its height, its balance and its cuts drawn over it.

use super::Print;
use super::gpu::{Bed, Look, Paint, TO_VIEW};
use crate::core::{Action, Cx, Section};
use crate::stage::Stage;
use crate::stage::gizmo::Lens;
use crate::stage::view::steer;
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Shape, Stroke, pos2, vec2};
use glam::{Mat4, Vec3};
use sky_print::{BEDS, CutAt, Figure, Report};
use sky_render::camera::OrbitCamera;
use sky_ui::icon::{Icon, icon_button, icon_toggle};
use sky_ui::palette;
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{StatusKind, empty_state, floating_frame, progress_bar, segmented, status_box};

/// How the pieces of a figure are laid out in the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spread {
    #[default]
    Together,
    Apart,
    /// As they are printed.
    Plate,
}

pub struct View {
    bed: Option<Bed>,
    pub(super) camera: OrbitCamera,
    pub paint: Paint,
    pub spread: Spread,
    pub ruler: bool,
    pub balance: bool,
    /// Frame the figure as soon as there is one.
    pub frame: bool,
    /// Size of the figure and layout the camera was set up for.
    framed: Option<(f32, Spread)>,
    /// The cut being dragged.
    held: Option<usize>,
    /// The mid-air spot looked at last.
    island: Option<(usize, usize)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            bed: None,
            camera: OrbitCamera::default(),
            paint: Paint::default(),
            spread: Spread::default(),
            ruler: true,
            balance: false,
            frame: false,
            framed: None,
            held: None,
            island: None,
        }
    }
}

/// Where each piece goes for a layout, in print space.
fn places(figure: &Figure, spread: Spread, bed: [f32; 2]) -> Vec<Mat4> {
    let boxes: Vec<(Vec3, Vec3)> = figure.pieces.iter().map(|p| p.mesh.bounds()).collect();
    match spread {
        Spread::Together => figure.pieces.iter().map(|p| p.place).collect(),
        Spread::Apart => {
            let tall = figure.assembled.bounds().1.z;
            // From the bottom up, each a little higher than the one below.
            let heights: Vec<f32> = figure.pieces.iter().zip(&boxes).map(|(p, (lo, hi))| p.place.transform_point3((*lo + *hi) * 0.5).z).collect();
            figure
                .pieces
                .iter()
                .zip(&heights)
                .map(|(p, h)| {
                    let below = heights.iter().filter(|o| **o < *h).count();
                    Mat4::from_translation(Vec3::Z * below as f32 * tall * 0.14) * p.place
                })
                .collect()
        }
        Spread::Plate => {
            let sizes: Vec<Vec3> = boxes.iter().map(|(lo, hi)| *hi - *lo).collect();
            let at = sky_print::arrange(&sizes, bed[0], bed[1]).or_else(|| sky_print::arrange(&sizes, f32::MAX, f32::MAX)).unwrap_or_default();
            at.iter().map(|p| Mat4::from_translation(p.extend(0.0))).collect()
        }
    }
}

/// Box around every placed piece, in print space.
fn bounds(figure: &Figure, places: &[Mat4]) -> (Vec3, Vec3) {
    let mut all = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for (p, m) in figure.pieces.iter().zip(places) {
        for v in p.mesh.positions.iter().step_by(3) {
            let v = m.transform_point3(*v);
            all = (all.0.min(v), all.1.max(v));
        }
    }
    all
}

impl View {
    /// Paints `p` on the figure, or its colours again. Overhangs are seen from below.
    pub fn show_paint(&mut self, p: Paint) {
        self.paint = if self.paint == p { Paint::Colours } else { p };
        if self.paint == Paint::Overhangs {
            self.camera.pitch = self.camera.pitch.min(-0.3);
        }
    }

    /// Looks at the next spot that starts printing in mid-air.
    pub fn next_island(&mut self, report: &Report) {
        let all: Vec<(usize, usize)> = report.pieces.iter().enumerate().flat_map(|(i, p)| (0..p.islands.len()).map(move |k| (i, k))).collect();
        let next = self.island.and_then(|now| all.iter().position(|a| *a == now)).map_or(0, |i| (i + 1) % all.len().max(1));
        self.island = all.get(next).copied();
        self.camera.pitch = self.camera.pitch.min(-0.2);
    }

    fn look_at(&mut self, (lo, hi): (Vec3, Vec3), spread: Spread) {
        let mid = TO_VIEW.transform_point3((lo + hi) * 0.5);
        let r = (hi - lo).length() * 0.5;
        let half = (self.camera.fov_deg.to_radians() * 0.5).sin();
        self.camera.target = mid;
        self.camera.distance = (r / half * 0.98).clamp(10.0, 600.0);
        if self.framed.is_none() {
            (self.camera.yaw, self.camera.pitch) = (0.42, 0.24);
        }
        if spread == Spread::Plate && self.framed.is_none_or(|f| f.1 != spread) {
            // Seen from above, as one looks at a printer.
            self.camera.pitch = self.camera.pitch.max(0.55);
        }
        self.framed = Some((hi.z - lo.z, spread));
    }
}

impl Print {
    pub(super) fn bed(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, palette().window);
        if cx.lib.outfits.is_none() {
            stage.waiting(ui, rect, cx);
            return;
        }
        if super::subject::kid(&cx.session.project).is_none() {
            if empty_state(ui, Icon::Kid, "Nobody to print", "This scene has no kid. Add one in Avatar, then put it on the stand.", Some("Go to Avatar")) {
                cx.act(Action::Go(Section::Avatar));
            }
            return;
        }
        if let Some(e) = self.subject.error.clone().or(self.press.error.clone()).filter(|_| self.press.made.is_none()) {
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(rect.center(), vec2(380.0, 160.0))));
            status_box(&mut inner, StatusKind::Error, &format!("The figure could not be made: {e}"));
            inner.add_space(space::S);
            if inner.button("Try again").clicked() {
                self.press.retry();
            }
            return;
        }
        let r = ui.interact(rect, ui.scope_id().with("bed"), Sense::click_and_drag());
        if self.view.held.is_none() {
            steer(&mut self.view.camera, ui, &r, true);
        }
        let bed = BEDS[cx.prefs.print.bed()].size;
        let mut placed = None;
        if let Some(made) = &self.press.made {
            if made.figure.pieces.len() < 2 && self.view.spread == Spread::Apart {
                self.view.spread = Spread::Together;
            }
            let spread = self.view.spread;
            let places = places(&made.figure, spread, [bed[0], bed[1]]);
            let all = bounds(&made.figure, &places);
            match self.view.framed {
                _ if std::mem::take(&mut self.view.frame) => self.view.look_at(all, spread),
                None => self.view.look_at(all, spread),
                Some((_, was)) if was != spread => self.view.look_at(all, spread),
                // Another height: the figure keeps its size in the view and the plate's grid
                // tells the change.
                Some((tall, _)) if (tall - (all.1.z - all.0.z)).abs() > 0.01 => {
                    let k = (all.1.z - all.0.z) / tall.max(1.0);
                    self.view.camera.distance = (self.view.camera.distance * k).clamp(2.5, 600.0);
                    self.view.camera.target *= k;
                    self.view.framed = Some((all.1.z - all.0.z, spread));
                }
                _ => {}
            }
            if r.double_clicked() {
                self.view.look_at(all, spread);
            }
            placed = Some((places, all));
        }

        let ppp = ui.ctx().pixels_per_point();
        let size = [(rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32].map(|v| v.clamp(16, 4096));
        let p = palette();
        let mut look = Look {
            view_proj: Mat4::IDENTITY,
            eye: Vec3::ZERO,
            size,
            paint: self.view.paint,
            bed: [bed[0], bed[1]],
            places: Vec::new(),
            round: (Vec3::ZERO, 100.0),
            overhang_limit: cx.prefs.print.overhang,
            inks: plate_inks(),
            version: self.press.made.as_ref().map_or(0, |m| m.version),
        };
        look.camera(&self.view.camera);
        if let Some((places, (lo, hi))) = &placed {
            look.places = places.clone();
            look.round = (TO_VIEW.transform_point3((*lo + *hi) * 0.5), (*hi - *lo).length() * 0.5);
        }
        let b = self.view.bed.get_or_insert_with(|| Bed::new(cx.gpu));
        b.draw(cx.gpu, &look, self.press.made.as_ref().map_or(&[], |m| m.pieces.as_slice()));
        if let Some(t) = b.texture {
            ui.painter().image(t, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }

        let painter = ui.painter_at(rect);
        let lens = Lens::new(&self.view.camera, rect, ui, r.contains_pointer(), self.view.held.is_some());
        let at = |q: Vec3| lens.screen(TO_VIEW.transform_point3(q));
        if let Some((places, all)) = &placed {
            if self.view.ruler {
                self.height_line(&painter, &lens, *all);
            }
            if self.view.balance && self.view.spread == Spread::Together {
                self.balance_point(&painter, &at);
            }
            self.mid_air(&painter, &at, places);
            self.cut_lines(ui, &painter, &lens, &r, cx, *all);
        }
        self.tools(ui, rect);
        self.legend(ui, rect, cx);
        self.working(ui, rect);
        if self.press.made.is_none() && self.press.busy().is_none() && self.press.error.is_none() {
            painter.text(rect.center(), Align2::CENTER_CENTER, "Posing the kid", Type::Body.font(), p.text_weak);
        }
    }

    fn height_line(&self, painter: &egui::Painter, lens: &Lens, (lo, hi): (Vec3, Vec3)) {
        let p = palette();
        let (right, ..) = self.view.camera.basis();
        let mid = (lo + hi) * 0.5;
        let half = vec2(hi.x - lo.x, hi.y - lo.y).length() * 0.5;
        let foot = TO_VIEW.transform_point3(mid.with_z(lo.z)) + right * (half + 6.0);
        let top = foot + Vec3::Y * (hi.z - lo.z);
        let (Some(a), Some(b)) = (lens.screen(foot), lens.screen(top)) else { return };
        let line = Stroke::new(1.0, p.text_weak);
        painter.line_segment([a, b], line);
        for q in [a, b] {
            painter.line_segment([q - vec2(5.0, 0.0), q + vec2(5.0, 0.0)], line);
        }
        let at = a.lerp(b, 0.5);
        let (by, side) = if at.x + 70.0 < painter.clip_rect().right() { (9.0, Align2::LEFT_CENTER) } else { (-9.0, Align2::RIGHT_CENTER) };
        painter.text(at + vec2(by, 0.0), side, format!("{:.0} mm", hi.z - lo.z), Type::Body.font(), p.text);
    }

    /// The outline it stands on, its centre of mass and where that meets the ground.
    fn balance_point(&self, painter: &egui::Painter, at: &impl Fn(Vec3) -> Option<egui::Pos2>) {
        let Some(made) = &self.press.made else { return };
        let b = &made.report.balance;
        let p = palette();
        let ink = if b.margin_mm > 0.0 { p.success() } else { p.error() };
        let ring: Vec<_> = b.footprint.iter().filter_map(|q| at(q.extend(0.1))).collect();
        painter.add(Shape::closed_line(ring, Stroke::new(2.0, ink)));
        if let (Some(c), Some(g)) = (at(b.centre_of_mass), at(b.centre_of_mass.with_z(0.0))) {
            painter.extend(Shape::dashed_line(&[c, g], Stroke::new(1.5, ink), 5.0, 4.0));
            painter.circle(c, 6.0, ink, Stroke::new(1.5, Color32::WHITE));
            painter.circle_filled(g, 3.5, ink);
        }
    }

    /// Spots that begin in mid-air, while overhangs are shown or one is looked at.
    fn mid_air(&mut self, painter: &egui::Painter, at: &impl Fn(Vec3) -> Option<egui::Pos2>, places: &[Mat4]) {
        let Some(made) = &self.press.made else { return };
        if self.view.island.is_some_and(|(i, k)| made.report.pieces.get(i).is_none_or(|p| k >= p.islands.len())) {
            self.view.island = None;
        }
        if self.view.paint != Paint::Overhangs && self.view.island.is_none() {
            return;
        }
        let p = palette();
        for (i, (piece, m)) in made.report.pieces.iter().zip(places).enumerate() {
            for (k, spot) in piece.islands.iter().enumerate() {
                let Some(q) = at(m.transform_point3(spot.at)) else { continue };
                if self.view.island == Some((i, k)) {
                    painter.circle_stroke(q, 12.0, Stroke::new(2.5, p.accent));
                } else {
                    painter.circle(q, 2.5, p.accent, Stroke::new(1.0, p.window));
                }
            }
        }
    }

    /// Cuts at a height: a line across the figure with a handle to drag.
    fn cut_lines(&mut self, ui: &egui::Ui, painter: &egui::Painter, lens: &Lens, r: &egui::Response, cx: &mut Cx, (lo, hi): (Vec3, Vec3)) {
        let split = &mut cx.session.project.print.settings.split;
        if !split.enabled || self.view.spread != Spread::Together {
            self.view.held = None;
            return;
        }
        let p = palette();
        let (right, ..) = self.view.camera.basis();
        let half = vec2(hi.x - lo.x, hi.y - lo.y).length() * 0.5 + 4.0;
        let mid = TO_VIEW.transform_point3(((lo + hi) * 0.5).with_z(0.0));
        let released = ui.input(|i| !i.pointer.primary_down());
        for (i, c) in split.cuts.iter_mut().enumerate() {
            let CutAt::Height(z) = c else { continue };
            let (a, b) = (mid - right * half + Vec3::Y * *z, mid + right * half + Vec3::Y * *z);
            let (Some(a), Some(b)) = (lens.screen(a), lens.screen(b)) else { continue };
            let hot = self.view.held == Some(i) || (self.view.held.is_none() && lens.near(a, 12.0));
            let ink = if hot { p.focus } else { p.accent };
            painter.extend(Shape::dashed_line(&[a, b], Stroke::new(1.5, ink), 6.0, 4.0));
            painter.circle(a, 6.0, ink, Stroke::new(1.5, p.window));
            painter.text(a - vec2(12.0, 0.0), Align2::RIGHT_CENTER, format!("{z:.0} mm"), Type::Caption.font(), p.text);
            if hot {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                if lens.pressed && r.contains_pointer() {
                    self.view.held = Some(i);
                }
            }
            if self.view.held == Some(i) {
                // Millimetres under the pointer's movement, along the upright.
                let up = lens.screen(mid + Vec3::Y * (*z + 10.0)).zip(lens.screen(mid + Vec3::Y * *z)).map_or(1.0, |(u, d)| (d.y - u.y) / 10.0);
                if up.abs() > 0.05 {
                    *z = (*z - lens.delta.y / up).clamp(2.0, hi.z - 1.0);
                }
            }
        }
        if released {
            self.view.held = None;
        }
    }

    fn tools(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let many = self.press.made.as_ref().is_some_and(|m| m.figure.pieces.len() > 1);
        let strip = |ui: &mut egui::Ui, id: &str, at: egui::Pos2, pivot: Align2, add: &mut dyn FnMut(&mut egui::Ui)| {
            egui::Area::new(ui.scope_id().with(id)).fixed_pos(at).pivot(pivot).order(egui::Order::Middle).constrain_to(rect).show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| ui.horizontal(|ui| add(ui)));
            });
        };
        let v = &mut self.view;
        strip(ui, "paint", rect.left_top() + vec2(space::S, space::S), Align2::LEFT_TOP, &mut |ui| {
            segmented(ui, &mut v.paint, &[(Paint::Colours, "Colours"), (Paint::Plain, "Plain"), (Paint::Overhangs, "Overhangs"), (Paint::Walls, "Walls")]);
        });
        // Under the first strip where there is not room beside it.
        let down = if rect.width() < if many { 520.0 } else { 350.0 } { 42.0 } else { 0.0 };
        strip(ui, "spread", rect.right_top() + vec2(-space::S, space::S + down), Align2::RIGHT_TOP, &mut |ui| {
            let all = [(Spread::Together, "Figure"), (Spread::Apart, "Apart"), (Spread::Plate, "Plate")];
            if many {
                segmented(ui, &mut v.spread, &all);
            }
            if icon_toggle(ui, v.ruler, Icon::Ruler, "Height").clicked() {
                v.ruler = !v.ruler;
            }
            if icon_button(ui, Icon::Focus, "Frame the figure").clicked() {
                v.frame = true;
                ui.ctx().request_repaint();
            }
        });
    }

    /// What the painted colours mean.
    fn legend(&self, ui: &mut egui::Ui, rect: Rect, cx: &Cx) {
        let l = &cx.prefs.print;
        let p = palette();
        let rows: [(Color32, String); 2] = match self.view.paint {
            Paint::Overhangs => [(p.error(), format!("Leans out over {:.0}\u{b0}, needs support", l.overhang)), (p.warn(), "Close to it".into())],
            Paint::Walls if self.press.made.as_ref().is_some_and(|m| m.checked) => {
                [(p.error(), format!("Thinner than {:.1} mm", l.thin)), (p.warn(), format!("Up to {:.1} mm", l.thin * 1.5))]
            }
            Paint::Walls => [(p.text_weak, "Still measuring the walls".into()), (Color32::TRANSPARENT, String::new())],
            _ => return,
        };
        let painter = ui.painter_at(rect);
        let rows: Vec<_> = rows.into_iter().filter(|r| !r.1.is_empty()).map(|(c, t)| (c, painter.layout_no_wrap(t, Type::Caption.font(), p.text))).collect();
        let w = rows.iter().map(|r| r.1.size().x).fold(0.0, f32::max) + 34.0;
        let h = rows.len() as f32 * 18.0 + 10.0;
        let card = Rect::from_min_size(rect.left_bottom() + vec2(space::S, -space::S - h), vec2(w, h));
        painter.rect(card, 6.0, p.region.gamma_multiply(0.92), Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
        for (i, (c, text)) in rows.into_iter().enumerate() {
            let y = card.top() + 14.0 + i as f32 * 18.0;
            painter.rect_filled(Rect::from_center_size(pos2(card.left() + 15.0, y), vec2(10.0, 10.0)), 2.0, c);
            painter.galley(pos2(card.left() + 26.0, y - text.size().y * 0.5), text, p.text);
        }
    }

    /// What is being made, without covering the figure before it.
    fn working(&self, ui: &mut egui::Ui, rect: Rect) {
        let busy = self.press.busy().map(|(l, p)| (l, Some(p.fraction())));
        let Some((label, part)) = busy.or(self.press.is_checking().then(|| ("Measuring walls".to_owned(), None))) else { return };
        let at = rect.center_bottom() - vec2(0.0, space::M);
        egui::Area::new(ui.scope_id().with("working")).fixed_pos(at).pivot(Align2::CENTER_BOTTOM).order(egui::Order::Middle).interactable(false).show(ui.ctx(), |ui| {
            floating_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(space::XS);
                    let g = ui.painter().layout_no_wrap(label, Type::Caption.font(), palette().text);
                    let (r, _) = ui.allocate_exact_size(vec2(130.0, 18.0), Sense::hover());
                    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y * 0.5), g, palette().text);
                    progress_bar(ui, 120.0, part);
                    ui.add_space(space::XS);
                });
            });
        });
    }
}

/// Plate, its lines, top and bottom of the background, near a limit and past it.
fn plate_inks() -> [Color32; 6] {
    let p = palette();
    let lift = |c: Color32, k: f32| if p.is_light() { c.lerp_to_gamma(Color32::BLACK, k) } else { c.lerp_to_gamma(Color32::WHITE, k) };
    [lift(p.window, 0.055), lift(p.window, 0.24), p.window, lift(p.window, 0.035), p.warn(), p.error()]
}
