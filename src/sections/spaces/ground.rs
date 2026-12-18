//! Where a space stands in its level, how full it is, and what is drawn and keyed over the stage while one is open.

use super::*;

/// What a layout of the game's for `place` is measured from, by how it stands on the ground of
/// `scene`, which is on the stage.
pub(super) fn fit(place: &Place, layout: &spaces::Layout, scene: &Scene, stage: &Stage) -> Option<Origin> {
    if !stage.is_set_up(scene) {
        return None;
    }
    let (mid, k) = (model::middle(scene), data::scene::LEVEL_SCALE);
    let skip: Vec<usize> = (0..scene.props.len()).collect();
    place.fit(layout, |x, z, y| stage.floor_without((x - mid.x) * k, (z - mid.z) * k, (y - mid.y) * k, &skip).map(|y| y / k + mid.y))
}

/// Finds out what a design loaded from the game is measured from, and remembers it for the place.
pub(super) fn find_origin(project: &mut crate::core::Project, stage: &Stage, prefs: &mut Prefs) {
    let scene = project.scene();
    let Some(sp) = scene.space.as_ref().filter(|s| s.from_game && s.origin.is_none()) else { return };
    let Some(layout) = sp.place.origins().first().and_then(|o| model::layout_of(scene, *o)) else { return };
    if let Some(o) = fit(&sp.place, &layout, scene, stage) {
        prefs.spaces.origins.insert(prefs::key(&sp.place), o);
        model::measure(project.scene_mut(), o);
    }
}

/// What the positions of a design are measured from in the game; `None` while that is not known.
/// A design from the game was built on one answer, so what was learnt since does not count for it.
pub(super) fn origin_of(sp: &Space, prefs: &Prefs) -> Option<Origin> {
    let known = sp.origin.or_else(|| prefs.spaces.origins.get(&prefs::key(&sp.place)).copied().filter(|_| !sp.from_game));
    known.or(match sp.place.origins()[..] {
        [only] => Some(only),
        _ => None,
    })
}

/// Points used, as a number and a bar that turns when there are too many.
pub(super) fn meter(ui: &mut egui::Ui, used: u32, limit: u32, width: f32) -> egui::Response {
    let p = palette();
    let (r, resp) = ui.allocate_exact_size(vec2(width, height::CONTROL), Sense::click());
    let share = used as f32 / limit.max(1) as f32;
    let color = if share > 1.0 { StatusKind::Error.color(p) } else if share > 0.9 { StatusKind::Warning.color(p) } else { p.accent };
    let text = format!("{used} / {limit}");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{used} of {limit} points")));
    let t = ui.painter().text(r.left_top() + vec2(0.0, 7.0), egui::Align2::LEFT_CENTER, "Points", Type::Caption.font(), p.text_weak);
    let _ = t;
    ui.painter().text(pos2(r.right(), r.top() + 7.0), egui::Align2::RIGHT_CENTER, text, Type::Caption.font(), if share > 1.0 { color } else { p.text });
    let bar = Rect::from_min_max(pos2(r.left(), r.bottom() - 7.0), pos2(r.right(), r.bottom() - 3.0));
    ui.painter().rect_filled(bar, 2.0, p.widget);
    ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * share.min(1.0), bar.height())), 2.0, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What people call a place: the level's name.
pub(super) fn title_of(lib: &Library, p: &Place) -> String {
    level_title(lib, &p.level)
}

pub fn level_title(lib: &Library, level: &str) -> String {
    let said = lib.world.as_ref().and_then(|w| w.strings.level_name(level));
    said.or_else(|| lib.level(level).map(|l| l.title.clone())).unwrap_or_else(|| level.to_owned())
}

/// The edge of the area and the items that are outside it.
pub(super) fn marks(ui: &egui::Ui, rect: Rect, cx: &Cx, stage: &Stage) {
    if !stage.overlays || stage.walk.is_some() || !stage.set().is_ready() {
        return;
    }
    let scene = cx.session.project.scene();
    let Some(sp) = &scene.space else { return };
    let painter = ui.painter_at(rect);
    let lens = Lens::new(&stage.camera, rect, ui, false, false);
    let mid = model::middle(scene);
    if let Some(a) = sp.place.area {
        let c = a.corners().map(|c| (c - mid) * data::scene::LEVEL_SCALE);
        Stage::draw_box(&painter, &lens, &c, palette().accent.gamma_multiply(0.9));
    }
    let Some(items) = &cx.lib.items else { return };
    let warn = StatusKind::Warning.color(palette());
    for p in model::tally(scene, sp, items).problems {
        if let (true, Some(i)) = (p.stops(), p.index())
            && let Some(at) = scene.props.get(i).and_then(|p| lens.screen(Vec3::from(p.offset)))
        {
            painter.circle(at, 8.0, palette().region, Stroke::new(1.5, warn));
            ui::icon::paint_icon(&painter, Rect::from_center_size(at - vec2(0.0, 1.0), vec2(10.0, 10.0)), Icon::Warning, warn);
        }
    }
}

/// Offers to take away walls that hide the room the camera looks into, and to put them back.
pub(super) fn see_in(ui: &egui::Ui, rect: Rect, cx: &mut Cx, stage: &mut Stage) {
    if stage.walk.is_some() || stage.fly {
        return;
    }
    let scene = cx.session.project.scene();
    let pieces = stage.in_the_way(scene).to_vec();
    let hidden = scene.level.as_ref().map_or(0, |l| l.hidden.len());
    if pieces.is_empty() && hidden == 0 {
        return;
    }
    egui::Area::new(egui::Id::unique("see-in")).order(egui::Order::Middle).fixed_pos(rect.left_top() + vec2(space::S, 50.0)).constrain_to(rect).show(ui.ctx(), |ui| {
        floating_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let Some(level) = &mut cx.session.project.scene_mut().level else { return };
                if !pieces.is_empty() && icon_text_button(ui, Icon::EyeClosed, "Hide what is in the way").on_hover_text("Takes the walls or ceiling between you and the room out of the picture. Only here, not in the game").clicked() {
                    level.hidden.extend(pieces);
                }
                if hidden > 0 && icon_text_button(ui, Icon::Eye, "Show all walls").on_hover_text(format!("Pieces of the level that are hidden: {hidden}")).clicked() {
                    level.hidden.clear();
                }
            });
        });
    });
}

/// Keys for building, beside those of the stage.
pub(super) fn keys(cx: &mut Cx, stage: &mut Stage) {
    let dialog = cx.ctx.memory(|m| m.top_modal_layer().is_some());
    if dialog || stage.walk.is_some() || stage.fly || cx.ctx.egui_wants_keyboard_input() {
        return;
    }
    let hit = |m: Modifiers, k: Key| cx.ctx.input_mut(|i| i.consume_key(m, k));
    if hit(Modifiers::COMMAND, Key::A) {
        let all: Vec<usize> = (0..cx.session.project.scene().props.len()).collect();
        stage.choose(&all);
    }
    let scene = cx.session.project.scene_mut();
    if hit(Modifiers::COMMAND, Key::G) {
        layout::group(scene, stage);
    }
    if stage.selection != crate::stage::Selection::Kid && hit(Modifiers::NONE, Key::Escape) {
        stage.choose(&[]);
    }
    let (right, _, back) = stage.camera.basis();
    let axis = |v: Vec3| if v.x.abs() > v.z.abs() { Vec3::X * v.x.signum() } else { Vec3::Z * v.z.signum() };
    let moves = [
        (Key::ArrowRight, axis(right)),
        (Key::ArrowLeft, -axis(right)),
        (Key::ArrowUp, -axis(back)),
        (Key::ArrowDown, axis(back)),
        (Key::PageUp, Vec3::Y),
        (Key::PageDown, -Vec3::Y),
    ];
    for (k, by) in moves {
        if hit(Modifiers::NONE, k) {
            selected::shift(scene, stage, by * crate::stage::build::STEP);
        }
    }
    for (k, by) in [(Key::Comma, 1.0), (Key::Period, -1.0)] {
        if hit(Modifiers::NONE, k) {
            selected::turn(scene, stage, by * crate::stage::build::TURN);
        }
    }
}
