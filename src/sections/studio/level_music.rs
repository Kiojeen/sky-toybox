//! The music of the open level in the list of levels: on or off, which track, pause, loudness.

use crate::core::Cx;
use crate::core::level_music::{Order, State, View};
use ui::icon::{Icon, icon_button};
use ui::theme::{Type, space};
use ui::widgets::{ValueFormat, hint, slider_row, toggle_row};

/// Above the list. Without a level it is the switch alone.
pub fn card(ui: &mut egui::Ui, cx: &mut Cx) {
    let view = cx.audio.level_music.view();
    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 2)).show(ui, |ui| {
        let mut on = cx.prefs.level_music.on;
        if toggle_row(ui, "Level music", &mut on) {
            cx.prefs.level_music.on = on;
        }
        if !on {
            return;
        }
        if view.level.is_some() {
            tracks(ui, cx, &view);
        } else {
            hint(ui, "A level plays its own music while it is open, as it does in the game.");
        }
        slider_row(ui, "Volume", &mut cx.prefs.level_music.volume, 0.0..=1.0, 0.6, ValueFormat::PERCENT);
        if cx.prefs.volume <= 0.0 {
            hint(ui, "The app is muted. Raise its volume in Audio to hear it.");
        }
    });
    ui.add_space(space::XS);
}

fn tracks(ui: &mut egui::Ui, cx: &Cx, view: &View) {
    if view.tracks.is_empty() {
        ui.label(Type::Caption.weak("This level has no music of its own to play"));
        return;
    }
    let order = |o| cx.audio.level_music.order(o);
    ui.horizontal(|ui| {
        let paused = view.state == State::Paused;
        let (icon, tip) = if paused { (Icon::Play, "Play the music") } else { (Icon::Pause, "Pause the music") };
        if ui.add_enabled_ui(view.chosen.is_some(), |ui| icon_button(ui, icon, tip)).inner.clicked() {
            order(if paused { Order::Play } else { Order::Pause });
        }
        let name = |i: usize| {
            let t = &view.tracks[i];
            format!("{} ({})", t.label, t.kind.label().to_lowercase())
        };
        let shown = view.chosen.map_or("No theme to play".to_owned(), name);
        egui::ComboBox::from_id_salt("level-track").width(ui.available_width()).height(320.0).selected_text(shown).show_ui(ui, |ui| {
            for i in 0..view.tracks.len() {
                let r = ui.selectable_label(view.chosen == Some(i), name(i));
                let r = if view.tracks[i].auto { r.on_hover_text("The level starts this one by itself") } else { r };
                if r.clicked() {
                    order(Order::Pick(i));
                }
            }
        });
    });
    let mut line = view.state.label().to_owned();
    if let (Some((at, length)), State::Playing | State::Ducked) = (view.at, view.state) {
        line = format!("{line}, {} of {}", clock(at), clock(length));
    }
    if let Some(why) = &view.problem {
        line = format!("{line}: {why}");
    }
    ui.label(Type::Caption.weak(line));
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
