//! What the open sound is, and where Sky uses it.

use super::deck::{Deck, Item};
use ui::widgets::count;
use super::names::{Named, Names, category_name, leaf, readable};
use super::{size, time};
use crate::core::{Action, Cx, Section};
use audio::bank::AudioIndex;
use ui::icon::{Icon, icon_text_button};
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, empty_state, hint, property, scroll_body, section_label, status_box, text_row};

/// Returns what to search for when the user wants to see an event's other sounds.
pub fn show(ui: &mut egui::Ui, cx: &mut Cx, deck: &Deck, game: Option<(&AudioIndex, &Names)>) -> Option<String> {
    let Some(item) = deck.item().cloned() else {
        empty_state(ui, Icon::Info, "Nothing is open", "Pick a sound to see what it is and where the game plays it.", None);
        return None;
    };
    let mut search = None;
    scroll_body(ui, "about", |ui| match (item, game) {
        (Item::Game(i), Some((index, names))) if i < names.sounds.len() => search = of_game(ui, cx, deck, index, names, i),
        (Item::File(path), _) => {
            section_label(ui, "Your file");
            property(ui, "Name", path.file_name().unwrap_or_default().to_string_lossy());
            property(ui, "Folder", path.parent().unwrap_or(&path).display().to_string());
            if let Some(o) = &deck.open {
                let pcm = &o.sound.pcm;
                property(ui, "Length", time(o.secs(), 2));
                property(ui, "Sound", format!("{}, {}", kilohertz(pcm.sample_rate), channels(pcm.channels)));
                loudness(ui, deck);
            }
        }
        _ => {}
    });
    search
}

fn of_game(ui: &mut egui::Ui, cx: &mut Cx, deck: &Deck, index: &AudioIndex, names: &Names, i: usize) -> Option<String> {
    let (s, n) = (&index.sounds[i], &names.sounds[i]);
    let bank = &names.banks[s.group];
    let mut search = None;
    if let Some(why) = &s.unsupported {
        status_box(ui, StatusKind::Warning, &format!("This sound cannot be played or exported: {why}."));
    }
    section_label(ui, "In the game");
    property(ui, "Name", &s.info.name);
    property(ui, "Bank", format!("{}, {}", bank.title, index.groups[s.group].name));
    property(ui, "Realm", bank.realm);
    property(ui, "Kind", category_name(s.category));
    if let Some(season) = &n.season {
        property(ui, "Season", season);
    }
    if n.key.starts_with('#') {
        property(ui, "Number", n.key.trim_start_matches('#'));
        hint(ui, "Others in this bank share its name.");
    }

    if on_pad(n) {
        ui.add_space(space::XS);
        if icon_text_button(ui, Icon::Music, "Play on the pad").on_hover_text("This is a note of an instrument. Takes the instrument up in Music").clicked() {
            cx.act(Action::PlayOnPad { bank: index.groups[s.group].name.clone(), name: n.key.clone() });
        }
    }
    if !n.emotes.is_empty() {
        section_label(ui, if n.emotes.len() == 1 { "Heard in this emote" } else { "Heard in these emotes" });
        for &e in n.emotes.iter().take(MOST) {
            let e = &names.emotes[e as usize];
            let teacher = if n.emotes.len() <= 4 { n.spirits.first().map_or("", String::as_str) } else { "" };
            let r = text_row(ui, false, Some(Icon::Kid), &e.name, teacher);
            if r.on_hover_text("Play it on your kid").clicked() {
                cx.act(Action::Emote { label: e.name.clone(), clips: e.clips.clone(), effects: true });
                cx.go(Section::Avatar);
            }
        }
        more(ui, n.emotes.len());
    } else if !n.spirits.is_empty() {
        section_label(ui, "Call");
        hint(ui, format!("Taught by {}.", n.spirits.join(", ")));
    }
    if !n.levels.is_empty() {
        section_label(ui, if n.levels.len() == 1 { "Heard in this level" } else { "Heard in these levels" });
        for id in n.levels.iter().take(MOST) {
            let (title, realm) = cx.lib.level(id).map_or((id.clone(), String::new()), |l| (l.title.clone(), l.realm.to_string()));
            let r = text_row(ui, false, Some(Icon::World), &title, if realm == title { "" } else { &realm });
            if r.on_hover_text("Open the level").clicked() {
                cx.act(Action::UseLevel(id.clone()));
                cx.go(Section::World);
            }
        }
        more(ui, n.levels.len());
    }
    if !n.events.is_empty() {
        section_label(ui, if n.events.len() == 1 { "Played by this event" } else { "Played by these events" });
        for e in n.events.iter().take(MOST) {
            let r = text_row(ui, false, Some(Icon::Search), &readable(leaf(e)), "");
            if r.on_hover_text(format!("{e}\nShow every sound of this event")).clicked() {
                search = Some(leaf(e).to_owned());
            }
        }
        more(ui, n.events.len());
        if s.events.is_empty() {
            hint(ui, "Matched by name; the bank itself does not link it.");
        }
    }

    section_label(ui, "Recording");
    property(ui, "Length", time(s.info.duration_secs(), 2));
    property(ui, "Sound", format!("{}, {}", kilohertz(s.info.sample_rate), channels(s.info.channels)));
    property(ui, "Samples", count(s.info.samples as usize));
    property(ui, "Stored as", format!("{}, {}", s.codec.label(), size(s.info.data_size)));
    if let Some((a, b)) = s.info.loop_points {
        let rate = f64::from(s.info.sample_rate.max(1));
        property(ui, "Loop", format!("{} to {}", time(f64::from(a) / rate, 2), time(f64::from(b) / rate, 2)));
    }
    if deck.open.as_ref().is_some_and(|o| o.item == Item::Game(i)) {
        loudness(ui, deck);
    }
    ui.add_space(space::S);
    if let Some(part) = index.file_of(i) {
        ui.label(Type::Caption.weak(format!("From {}", part.path.file_name().unwrap_or_default().to_string_lossy())));
    }
    search
}

/// Whether the sound is one of an instrument's, which Music can play.
pub fn on_pad(n: &Named) -> bool {
    n.events.iter().any(|e| music::instrument::of_event(e).is_some())
}

/// Lists longer than this are cut; a footstep is in hundreds of clips.
const MOST: usize = 12;

fn more(ui: &mut egui::Ui, n: usize) {
    if n > MOST {
        hint(ui, format!("And {} more.", n - MOST));
    }
}

fn loudness(ui: &mut egui::Ui, deck: &Deck) {
    let Some(o) = &deck.open else { return };
    let (peaks, n) = (&o.sound.peaks, o.sound.pcm.frames());
    let rms = (0..peaks.channels).map(|c| peaks.summary(c, 0, n).rms).fold(0.0, f32::max);
    let db = |v: f32| if v < 1e-5 { "silent".to_owned() } else { format!("{:.1} dB", 20.0 * v.log10()) };
    property(ui, "Loudest", db(peaks.peak()));
    property(ui, "On average", db(rms));
    if o.changes > 0 {
        property(ui, "Changed", if o.changes == 1 { "Once".to_owned() } else { format!("{} times", o.changes) });
    }
}

pub fn kilohertz(hz: u32) -> String {
    let k = format!("{:.2}", f64::from(hz) / 1000.0);
    format!("{} kHz", k.trim_end_matches('0').trim_end_matches('.'))
}

pub fn channels(n: u16) -> String {
    match n {
        0 | 1 => "mono".into(),
        2 => "stereo".into(),
        n => format!("{n} channels"),
    }
}
