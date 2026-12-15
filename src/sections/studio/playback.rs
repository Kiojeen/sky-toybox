//! The strip under the view: play, scrub and compare what every kid in the scene does.

use crate::core::project::Kid;
use crate::core::{Cx, Library};
use crate::stage::Stage;
use crate::stage::clips::CLIP_RATE;
use egui::{Align, Align2, CursorIcon, Layout, Rect, Sense, Stroke, pos2, vec2};
use film::ClipRef;
use ui::icon::{Icon, icon_button, icon_toggle};
use ui::theme::{Type, space};
use ui::widgets::{empty_state, paint_text, segmented};
use ui::palette;

const NAME: f32 = 124.0;
const TRACK: f32 = 30.0;
const SPEEDS: [(f32, &str); 5] = [(0.25, "0.25x"), (0.5, "0.5x"), (1.0, "1x"), (1.5, "1.5x"), (2.0, "2x")];

/// Stops at the moment shown, or goes on from it.
pub fn toggle(kid: &mut Kid, stage: &mut Stage, lib: &mut Library) {
    let (at, _) = stage.progress(kid, lib);
    match kid.play.paused.take() {
        Some(place) => {
            // Held at the very end of something that plays once: start again.
            let place = if !kid.play.looping && place > 0.995 { 0.0 } else { place };
            let play = kid.play.clone();
            stage.clock_mut(kid.id).seek(&play, place, lib);
        }
        None => kid.play.paused = Some(at),
    }
}

pub fn show(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
    let Cx { session, lib, .. } = cx;
    let scene = session.project.scene_mut();
    if scene.kids.is_empty() {
        empty_state(ui, Icon::Play, "Nobody to animate", "Add a kid to play emotes here.", None);
        return;
    }
    transport(ui, scene, stage, lib);
    ui.add_space(space::XS);
    let active = scene.active_kid().map(|k| k.id);
    let mut select = None;
    egui::ScrollArea::vertical().id_salt("tracks").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for kid in &mut scene.kids {
            if track(ui, kid, active == Some(kid.id), stage, lib) {
                select = Some(kid.id);
            }
        }
    });
    if let Some(id) = select {
        scene.active = id;
    }
}

fn transport(ui: &mut egui::Ui, scene: &mut crate::core::Scene, stage: &mut Stage, lib: &mut Library) {
    let Some(kid) = scene.active_kid_mut() else { return };
    ui.horizontal(|ui| {
        let still = kid.play.clips.is_empty();
        let playing = kid.play.paused.is_none() && !still;
        ui.add_enabled_ui(!still, |ui| {
            if icon_button(ui, if playing { Icon::Pause } else { Icon::Play }, if playing { "Pause  Space" } else { "Play  Space" }).clicked() {
                toggle(kid, stage, lib);
            }
            if icon_button(ui, Icon::ToStart, "From the start").clicked() {
                if kid.play.paused.is_some() {
                    kid.play.paused = Some(0.0);
                }
                stage.restart(kid.id);
            }
            if icon_toggle(ui, kid.play.looping, Icon::Loop, "Repeat").clicked() {
                kid.play.looping = !kid.play.looping;
            }
        });
        ui.add_space(space::S);
        segmented(ui, &mut kid.play.speed, &SPEEDS);
        ui.add_space(space::S);
        let (at, secs) = stage.progress(kid, lib);
        let label = if still { "Standing" } else { kid.play.label.as_str() };
        ui.label(Type::Strong.text(label));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !still && icon_button(ui, Icon::Stop, "Stop and stand").clicked() {
                let speed = kid.play.speed;
                kid.play = crate::core::Play { speed, ..Default::default() };
                return;
            }
            if !still && secs > 0.0 {
                ui.label(Type::Caption.weak(format!("{:.2} / {:.2} s", at * secs, secs)).monospace());
            }
        });
    });
}

/// One kid's bar: its clips end to end, with the place it is at. Returns true when selected.
fn track(ui: &mut egui::Ui, kid: &mut Kid, on: bool, stage: &mut Stage, lib: &mut Library) -> bool {
    let p = palette();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), TRACK), Sense::hover());
    let head = Rect::from_min_size(r.min, vec2(NAME, TRACK));
    let resp = ui.interact(head, ui.scope_id().with(("track", kid.id)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, &kid.name));
    if on || resp.hovered() {
        ui.painter().rect_filled(head, 3.0, if on { p.select_bg } else { p.widget });
    }
    paint_text(ui.painter(), head.left_center() + vec2(space::S, 0.0), &kid.name, Type::Body.font(), p.text, NAME - 2.0 * space::S);
    let bar = Rect::from_min_max(pos2(head.right() + space::S, r.top() + 2.0), pos2(r.right(), r.bottom() - 2.0));
    ui.painter().rect_filled(bar, 3.0, p.inset);
    let (at, secs) = stage.progress(kid, lib);
    let still = kid.play.clips.is_empty();
    if still || secs <= 0.0 {
        let what = if still { "Standing" } else { "Holds a pose" };
        ui.painter().text(bar.left_center() + vec2(space::S, 0.0), Align2::LEFT_CENTER, what, Type::Caption.font(), p.text_weak);
        return resp.clicked();
    }
    let lens = crate::stage::clips::lengths(&kid.play.clips, kid.play.looping, lib);
    let total: f32 = lens.iter().sum::<f32>().max(1e-3);
    let mut x = bar.left();
    for (i, (c, len)) in kid.play.clips.iter().zip(&lens).enumerate() {
        let w = bar.width() * len / total;
        let seg = Rect::from_min_size(pos2(x, bar.top()), vec2(w, bar.height())).shrink2(vec2(1.0, 0.0));
        let last = i + 1 == lens.len();
        ui.painter().rect_filled(seg, 3.0, if last { p.widget_active } else { p.widget });
        let room = seg.width() - 12.0;
        if room > 24.0 {
            let name = part_name(c, i, lens.len(), &kid.play.label, kid.play.looping);
            paint_text(&ui.painter().with_clip_rect(seg), seg.left_center() + vec2(space::S, 0.0), &name, Type::Caption.font(), p.text_weak, room);
        }
        x += w;
    }
    ticks(ui, bar, secs);
    let head_x = bar.left() + at * bar.width();
    ui.painter().vline(head_x, bar.y_range(), Stroke::new(2.0, if on { p.accent } else { p.text_weak }));
    let scrub = ui.interact(bar, ui.scope_id().with(("scrub", kid.id)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
    if let Some(q) = scrub.interact_pointer_pos() {
        let place = ((q.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        if kid.play.paused.is_some() {
            kid.play.paused = Some(place);
        } else {
            let play = kid.play.clone();
            stage.clock_mut(kid.id).seek(&play, place, lib);
        }
        ui.ctx().request_repaint();
    }
    resp.clicked() || scrub.clicked()
}

fn part_name(_: &ClipRef, i: usize, n: usize, label: &str, looping: bool) -> String {
    match (i + 1 == n, n) {
        (true, 1) => label.to_owned(),
        (true, _) if looping => "Repeats".into(),
        (true, _) => "Plays once".into(),
        _ => "Starts".into(),
    }
}

/// Seconds along the bar, and frames of the game's clips when there is room for them.
fn ticks(ui: &egui::Ui, bar: Rect, secs: f32) {
    let p = palette();
    let per = bar.width() / secs;
    let step = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0].into_iter().find(|s| s * per > 8.0).unwrap_or(120.0);
    let mut t = step;
    while t < secs {
        let whole = (t / 1.0 - (t / 1.0).round()).abs() < 1e-3;
        let h = if whole { 6.0 } else { 3.0 };
        let x = bar.left() + t * per;
        ui.painter().vline(x, bar.bottom() - h..=bar.bottom(), Stroke::new(1.0, p.outline));
        t += step;
    }
}

/// How long one round of a kid's emote takes to watch, for recordings that loop.
pub fn round_secs(kid: &Kid, lib: &mut Library) -> f32 {
    let lens = crate::stage::clips::lengths(&lib.clips_of(&kid.play), kid.play.looping, lib);
    let secs = if kid.play.looping { lens.last().copied().unwrap_or(0.0) } else { lens.iter().sum() };
    secs / (CLIP_RATE * kid.play.speed.max(0.05))
}
