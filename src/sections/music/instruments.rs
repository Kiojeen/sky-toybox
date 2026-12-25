//! The instruments of the install, to choose what the selected layer sounds like.

use super::{Room, part};
use crate::core::{Action, Cx, Section};
use audio::bank::AudioIndex;
use egui::{Align, Layout, Rect, Sense, Stroke, pos2, vec2};
use music::{Instrument, Pad};
use ui::icon::{Icon, icon_button, icon_text_button, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, empty_state, hint, paint_text, progress_bar, row, scroll_body, search_field, section_label, status_box};

#[derive(Default)]
pub struct Chooser {
    search: String,
}

/// The kinds the list is divided into.
fn kind(i: &Instrument) -> &'static str {
    match (i.looks.is_empty(), i.pad, i.sustain, i.program) {
        (true, ..) => "Not in anybody's hands",
        (_, Pad::Fifteen, _, 56..=79 | 22) => "Wind",
        (_, Pad::Fifteen, _, 32 | 40..=43 | 53) => "Strings and voice",
        (_, Pad::Fifteen, ..) => "Keys and plucked",
        _ => "Drums and bells",
    }
}

/// Height of the strip below the list.
const FOOT: f32 = 44.0;

const KINDS: [&str; 5] = ["Keys and plucked", "Strings and voice", "Wind", "Drums and bells", "Not in anybody's hands"];

impl Room {
    /// An instrument's picture from the game, or a note where it has none.
    pub fn instrument_icon(ui: &egui::Ui, cx: &mut Cx, i: &Instrument, at: Rect, strong: bool) {
        let p = palette();
        let ink = if strong { p.text } else { p.text_weak.lerp_to_gamma(p.text, 0.4) };
        let name = i.looks.first().map_or("", |l| l.icon.as_str());
        match cx.lib.icons.get(ui.ctx(), name, at.width()) {
            Some(icon) => icon.paint(ui.painter(), at, ink),
            None => paint_icon(ui.painter(), at.shrink(at.width() * 0.18), Icon::Music, ink),
        }
    }

    pub fn instruments_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(all) = self.stand.all.clone() else {
            if let Some(why) = &self.stand.problem {
                empty_state(ui, Icon::Warning, "The instruments could not be read", why, None);
            } else if cx.lib.root.is_none() {
                if empty_state(ui, Icon::Music, "Sky was not found", "The instruments play with the recordings of your own copy of the game.", Some(crate::shell::FIND_GAME)) {
                    cx.act(Action::ChooseGameFolder);
                }
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.35);
                    progress_bar(ui, 120.0, None);
                    ui.add_space(space::S);
                    ui.label(Type::Body.weak("Reading the instruments"));
                });
            }
            return;
        };
        egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 8, bottom: 4 }).show(ui, |ui| {
            search_field(ui, &mut self.chooser.search, "Search instruments and seasons");
        });
        let words: Vec<String> = self.chooser.search.split_whitespace().map(str::to_lowercase).collect();
        let fits = |i: &Instrument| {
            let also = i.looks.iter().map(|l| format!("{} {}", l.name, l.season)).collect::<Vec<_>>().join(" ");
            let text = format!("{} {also}", i.title).to_lowercase();
            words.iter().all(|w| text.contains(w))
        };
        let layer = self.desk.now().instrument.clone();
        let chosen = self.stand.instrument(&layer).cloned();
        let now = chosen.as_ref().map(|i| i.id.clone());
        if let Some(i) = &chosen {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| {
                if i.id != layer {
                    status_box(ui, StatusKind::Warning, &format!("This sheet asks for \u{201c}{layer}\u{201d}, which your copy of the game does not have. {} plays instead.", i.title));
                }
                if let Some(why) = self.stand.failed.get(&i.id) {
                    status_box(ui, StatusKind::Error, why);
                }
            });
        }
        // What can be done with the chosen one stays in view below the list.
        let mut list = ui.available_rect_before_wrap();
        if ui::form::flows() {
            if let Some(i) = &chosen {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), FOOT), Sense::hover());
                self.foot(&mut part(ui, "chosen", r), cx, i);
            }
            list = ui.available_rect_before_wrap();
        } else if let Some(i) = chosen.filter(|_| list.height() > 4.0 * FOOT) {
            let foot;
            (list, foot) = list.split_top_bottom_at_y(list.bottom() - FOOT);
            self.foot(&mut part(ui, "chosen", foot), cx, &i);
        }
        // In a list that scrolls as a whole the rows have to take their room from it.
        let mut own;
        let ui = if ui::form::flows() {
            ui
        } else {
            own = part(ui, "list", list);
            &mut own
        };
        let mut pick = None;
        scroll_body(ui, "instruments", |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut none = true;
            for k in KINDS {
                let mut list = all.list.iter().filter(|i| kind(i) == k && fits(i)).peekable();
                if list.peek().is_none() {
                    continue;
                }
                none = false;
                section_label(ui, k);
                for i in list {
                    let on = now.as_ref() == Some(&i.id);
                    let (r, resp) = row(ui, on, 36.0);
                    if ui.is_rect_visible(r) {
                        let p = palette();
                        Self::instrument_icon(ui, cx, i, Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(26.0, 26.0)), on);
                        let x = r.left() + 42.0;
                        let failed = self.stand.failed.contains_key(&i.id);
                        let note = if failed { "cannot be read" } else if i.sustain { "sustains" } else { "" };
                        let w = ui.painter().layout_no_wrap(note.to_owned(), Type::Caption.font(), p.text_weak).size().x;
                        paint_text(ui.painter(), pos2(r.right() - space::S - w, r.center().y), note, Type::Caption.font(), p.text_weak, w + 1.0);
                        paint_text(ui.painter(), pos2(x, r.center().y), &i.title, Type::Body.font(), p.text, r.right() - x - w - space::L);
                    }
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, &i.title));
                    if resp.on_hover_ui(|ui| about(ui, i)).clicked() && !on {
                        pick = Some(i.id.clone());
                    }
                }
            }
            if none {
                hint(ui, "No instrument has these words.");
            }
        });
        if let Some(id) = pick {
            self.choose(cx, &id);
        }
    }

    /// Gives the selected layer another instrument. Notes keep their keys.
    pub fn choose(&mut self, cx: &mut Cx, id: &str) {
        self.lift_all(cx);
        let layer = self.desk.layer;
        let keys = self.stand.pad(id).keys() as u8;
        self.desk.edit("instrument", |s| {
            let l = &mut s.layers[layer];
            l.instrument = id.to_owned();
            // Keys the new one does not have wrap round to those it has.
            l.notes.iter_mut().for_each(|n| n.key %= keys);
            l.settle();
        });
    }

    #[cfg(test)]
    pub fn choose_for_test(&mut self, id: &str) {
        let layer = self.desk.layer;
        self.desk.edit("instrument", |s| s.layers[layer].instrument = id.to_owned());
    }

    /// What can be done with the instrument that is chosen.
    fn foot(&mut self, ui: &mut egui::Ui, cx: &mut Cx, i: &Instrument) {
        let r = ui.max_rect();
        ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, palette().hairline));
        let mut ui = part(ui, "row", r.shrink2(vec2(space::S, 0.0)));
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            let what = format!("Opens the recording of the {} key you played last, to hear it alone, change it or save it", i.title);
            if icon_text_button(ui, Icon::Sound, "Show in Audio").on_hover_text(what).clicked() {
                self.show_in_audio(cx);
            }
            let give = |ui: &mut egui::Ui| if r.width() < 264.0 { icon_button(ui, Icon::Kid, "Give to the kid") } else { icon_text_button(ui, Icon::Kid, "Give to the kid") };
            if let Some(l) = i.looks.first()
                && give(ui).on_hover_text(format!("{} goes into the hands of the kid in Avatar", l.name)).clicked()
            {
                cx.act(Action::Wear(l.outfit.clone()));
                cx.go(Section::Avatar);
            }
        });
    }

    fn show_in_audio(&mut self, cx: &mut Cx) {
        let Some(all) = &self.stand.all else { return };
        let id = self.stand.instrument(&self.desk.now().instrument).map_or("", |i| i.id.as_str());
        let key = usize::from(self.pad.last.unwrap_or(0));
        let tonic = usize::from(self.desk.sheet().tonic);
        let Some(s) = all.sound(id, key, tonic).or_else(|| all.sounds(id).first().copied()) else { return };
        let sound = &all.index().sounds[s];
        let bank = all.index().groups[sound.group].name.clone();
        cx.act(Action::ShowSound { bank, name: key_of(all.index(), s) });
    }

    /// What to say while the selected instrument cannot sound yet.
    pub fn loading_note(&self) -> Option<&'static str> {
        self.stand.is_loading(&self.desk.now().instrument).then_some("Reading its recordings")
    }
}

/// What [`AudioIndex::find`] takes to find exactly this sound: its place in its bank.
fn key_of(index: &AudioIndex, sound: usize) -> String {
    let bank = |i: usize| index.groups[index.sounds[i].group].name.to_lowercase();
    let mine = bank(sound);
    format!("#{}", (0..sound).filter(|i| bank(*i) == mine).count())
}

/// Where it comes from and how it plays.
fn about(ui: &mut egui::Ui, i: &Instrument) {
    let mut from: Vec<String> = Vec::new();
    for l in &i.looks {
        let s = if l.season.is_empty() { l.name.clone() } else { format!("{}, {}", l.name, l.season) };
        if !from.contains(&s) {
            from.push(s);
        }
    }
    if from.is_empty() {
        hint(ui, "Its recordings are in the game, but nothing a kid can hold plays them.");
    } else {
        hint(ui, from.join("\n"));
    }
    hint(ui, match (i.pad, i.sustain) {
        (Pad::Fifteen, true) => "Fifteen keys. Sounds for as long as a key is held",
        (Pad::Fifteen, false) => "Fifteen keys. Every note rings out by itself",
        (Pad::Eight, _) => "Eight keys",
        (Pad::Four, _) => "Four keys",
    });
}
