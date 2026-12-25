//! Ctrl+K: one field that finds commands and everything in the game and the project.

use super::guide::GUIDES;
use crate::app::App;
use crate::core::{Action, Example, Library, Section, Session};
use crate::sections::music::Music;
use crate::stage::level::is_backdrop;
use crate::stage::place::{group_of, pretty_name};
use crate::stage::{Stage, clips};
use std::collections::HashMap;
use egui::{Align2, Key, Modifiers, Rect, Sense, pos2, vec2};
use data::kid::anim::AnimBrowserItem;
use ui::icon::{Icon, paint_icon};
use ui::theme::{Type, space};
use ui::widgets::{floating_frame, search_field_id};
use ui::{palette, theme};

const WIDTH: f32 = 600.0;
const ROWS: f32 = 13.0;
/// Hits of one kind, so a common word does not bury the rest.
const PER_KIND: usize = 6;

struct Hit {
    icon: Icon,
    name: String,
    note: String,
    acts: Vec<Action>,
    /// Lower is better.
    rank: u32,
}

#[derive(Default)]
pub struct Search {
    open: bool,
    fresh: bool,
    text: String,
    hits: Vec<Hit>,
    at: usize,
    /// Kinds of thing in the level on the stage, as they were when the search opened.
    things: Vec<Thing>,
    /// Sheets and instruments there were; they are read when the search opens.
    music: (usize, usize),
}

/// Things of one kind in the open level.
struct Thing {
    name: String,
    mesh: String,
    count: usize,
    /// The one nearest to the kid.
    nearest: usize,
}

fn things_of(stage: &Stage, session: &Session) -> Vec<Thing> {
    if !stage.shows(session.project.scene()) {
        return Vec::new();
    }
    let from = session.project.kid().map_or(glam::Vec3::ZERO, |k| k.at.offset.into());
    let mut found: HashMap<String, (Thing, f32)> = HashMap::new();
    for (i, p) in stage.set().pieces().iter().enumerate().filter(|(_, p)| !is_backdrop(&p.mesh_name)) {
        let far = from.distance(p.offset.into());
        let name = group_of(p);
        let (t, best) = found.entry(name.clone()).or_insert_with(|| (Thing { name, mesh: p.mesh_name.clone(), count: 0, nearest: i }, far));
        t.count += 1;
        if far < *best {
            (t.nearest, *best) = (i, far);
        }
    }
    let mut out: Vec<Thing> = found.into_values().map(|(t, _)| t).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

impl Search {
    pub fn open(&mut self) {
        (self.open, self.fresh, self.at) = (true, true, 0);
        self.text.clear();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

pub fn show(app: &mut App, ctx: &egui::Context, body: Rect) {
    if !app.shell.search.open {
        return;
    }
    app.with_cx(ctx, 0.0, |cx, _, sections, _| sections.music.read_lists(cx));
    let music = &app.sections.music;
    let s = &mut app.shell.search;
    if s.fresh {
        s.things = things_of(&app.stage, &app.session);
    }
    let things = std::mem::take(&mut s.things);
    let now = (music.sheets().len(), music.instruments().len());
    if s.fresh || s.music != now {
        s.music = now;
        s.hits = find(&s.text, &app.lib, &app.session, music, &things);
        s.at = s.at.min(s.hits.len().saturating_sub(1));
    }
    let (down, up, enter, esc) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    let n = s.hits.len().max(1);
    if down {
        s.at = (s.at + 1) % n;
    }
    if up {
        s.at = (s.at + n - 1) % n;
    }
    let mut run = enter.then_some(s.at);
    let moved = up || down;
    let mut close = esc;
    // The frame has a margin and a line of its own.
    let frame = space::S + 1.0;
    let width = WIDTH.min(body.width() - 2.0 * (space::S + frame));
    let at = pos2(body.center().x - width * 0.5 - frame, body.top() + (body.height() * 0.1).min(72.0));
    let area = egui::Area::new(egui::Id::unique("search")).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
        floating_frame().inner_margin(space::S).shadow(ui.visuals().window_shadow).show(ui, |ui| {
            ui.set_width(width);
            let id = egui::Id::unique("search-text");
            let hint = "Find an outfit, emote, level, prop, texture, sound, sheet or command";
            if search_field_id(ui, &mut s.text, hint, Some(id), width) {
                s.hits = find(&s.text, &app.lib, &app.session, music, &things);
                s.at = 0;
            }
            if s.fresh {
                ui.memory_mut(|m| m.request_focus(id));
                s.fresh = false;
            }
            ui.add_space(space::XS);
            let tall = (ROWS * ui::theme::row()).min(body.height() - 160.0);
            egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if s.hits.is_empty() {
                    let word = if app.lib.is_loading() { "Nothing yet; the game is still being read" } else { "Nothing with that name" };
                    ui.add_space(space::M);
                    ui.vertical_centered(|ui| ui.label(Type::Body.weak(word)));
                    ui.add_space(space::M);
                }
                for (i, hit) in s.hits.iter().enumerate() {
                    let r = line(ui, hit, i == s.at);
                    if i == s.at && moved {
                        r.scroll_to_me(None);
                    }
                    // The pointer takes over only when it moves, so the list can scroll under it.
                    if r.hovered() && ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        s.at = i;
                    }
                    if r.clicked() {
                        run = Some(i);
                    }
                }
            });
        });
    });
    if area.response.clicked_elsewhere() && !s.fresh {
        close = true;
    }
    if let Some(i) = run
        && i < s.hits.len()
    {
        app.actions.extend(s.hits.swap_remove(i).acts);
        close = true;
    }
    s.things = things;
    if close {
        s.open = false;
        ctx.request_repaint();
    }
}

fn line(ui: &mut egui::Ui, hit: &Hit, on: bool) -> egui::Response {
    let p = palette();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ui::theme::row()), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &hit.name));
    if on {
        ui.painter().rect_filled(r, theme::radius(), p.select_bg);
    }
    paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(16.0, 16.0)), hit.icon, if on { p.text } else { p.text_weak });
    let note = ui.painter().text(pos2(r.right() - space::S, r.center().y), Align2::RIGHT_CENTER, &hit.note, Type::Caption.font(), p.text_weak);
    let room = note.left() - r.left() - 32.0 - space::S;
    ui::widgets::paint_text(ui.painter(), pos2(r.left() + 32.0, r.center().y), &hit.name, Type::Body.font(), p.text, room);
    resp
}

/// How well `name` answers the words asked for; `None` when one is missing.
fn rank(name: &str, also: &str, words: &[String]) -> Option<u32> {
    let name = name.to_lowercase();
    let mut r = 0;
    for w in words {
        r += if name == *w {
            0
        } else if name.starts_with(w.as_str()) {
            1
        } else if name.split([' ', '_', '-', '(']).any(|part| part.starts_with(w.as_str())) {
            2
        } else if name.contains(w.as_str()) {
            4
        } else if also.to_lowercase().contains(w.as_str()) {
            6
        } else {
            return None;
        };
    }
    Some(r * 100 + name.len().min(99) as u32)
}

fn find(text: &str, lib: &Library, session: &Session, music: &Music, things: &[Thing]) -> Vec<Hit> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let mut all: Vec<Hit> = Vec::new();
    let mut group = |list: &mut dyn Iterator<Item = (Icon, String, String, String, Vec<Action>)>, most: usize| {
        let mut hits: Vec<Hit> = list
            .filter_map(|(icon, name, note, also, acts)| Some(Hit { rank: rank(&name, &also, &words)?, icon, name, note, acts }))
            .collect();
        hits.sort_by_key(|a| a.rank);
        hits.truncate(most);
        all.extend(hits);
    };
    let sections = Section::ALL.into_iter().filter(|s| s.is_here()).map(|s| (s.icon(), format!("Go to {}", s.title()), "Section".into(), s.purpose().into(), vec![Action::Go(s)]));
    // Keys say nothing where there are none.
    let key = |note: &str| phone::HERE && (note == "F1" || note.contains('+'));
    let cmd = |icon, name: &str, note: &str, also: &str, a: Action| (icon, name.to_owned(), if key(note) { "" } else { note }.to_owned(), also.to_owned(), vec![a]);
    let commands = vec![
        cmd(Icon::New, "New project", "Ctrl+N", "", Action::NewProject),
        cmd(Icon::Open, "Open a project", "Ctrl+O", "load", Action::OpenDialog),
        cmd(Icon::Save, "Save", "Ctrl+S", "", Action::Save { as_new: false }),
        cmd(Icon::Save, "Save as", "Ctrl+Shift+S", "copy rename", Action::Save { as_new: true }),
        cmd(Icon::Export, "Export", "Ctrl+E", "film video picture model figure write file", Action::Export),
        cmd(Icon::Undo, "Undo", "Ctrl+Z", "", Action::Undo),
        cmd(Icon::Redo, "Redo", "Ctrl+Shift+Z", "", Action::Redo),
        cmd(Icon::Plus, "New scene", "", "", Action::NewScene),
        cmd(Icon::Film, "New shot from this view", "Film", "", Action::ShotFromView),
        cmd(Icon::Settings, "Preferences", "Ctrl+,", "settings options theme keys detail graphics speed slow lag", Action::Preferences),
        cmd(Icon::Help, "Tutorials", "Help", "", Action::Tutorials),
        cmd(Icon::Film, "Example film: Two travellers", "Film", "", Action::ExampleFilm(Example::Travellers)),
        cmd(Icon::Film, "Example film: The One Who Carried Me", "Film", "", Action::ExampleFilm(Example::Carried)),
        cmd(Icon::Film, "Example film: Without a word", "Film", "", Action::ExampleFilm(Example::Wordless)),
        cmd(Icon::Key, "Shortcuts", "F1", "keys keyboard", Action::Shortcuts),
        cmd(Icon::Help, "About Sky Toybox", "Help", "version licence credits", Action::About),
        cmd(Icon::Eye, "Hide the interface", "", "clean view full screen", Action::HideUi),
        cmd(Icon::Folder, super::FIND_GAME, "", "game install path", Action::ChooseGameFolder),
        cmd(Icon::Close, "Quit", "Ctrl+Q", "exit close", Action::Quit),
    ];
    let commands = commands.into_iter().filter(|c| !(phone::HERE && c.4.iter().any(|a| matches!(a, Action::Quit))));
    let guides = GUIDES.iter().filter(|g| g.section.is_here()).map(|g| (Icon::Help, g.title.to_owned(), "Tutorial".to_owned(), format!("tutorial help how {}", g.about), vec![Action::Guide(g.id)]));
    let commands = commands.chain(guides.filter(|_| !words.is_empty()));
    group(&mut sections.chain(commands), if words.is_empty() { 20 } else { PER_KIND });
    let project = &session.project;
    group(
        &mut project.scenes.iter().flat_map(|s| {
            let scene = (Icon::Layers, s.name.clone(), "Scene".to_owned(), String::new(), vec![Action::OpenScene(s.id)]);
            std::iter::once(scene)
                .chain(s.kids.iter().map(|k| (Icon::Kid, k.name.clone(), format!("Kid in {}", s.name), String::new(), vec![Action::SelectKid(k.id), Action::Go(Section::Avatar)])))
        }),
        PER_KIND,
    );
    group(&mut project.animations.iter().map(|a| (Icon::Animate, a.name.clone(), "Your animation".to_owned(), String::new(), vec![Action::OpenAnimation(a.id)])), PER_KIND);
    if words.is_empty() {
        return all;
    }
    group(
        &mut things.iter().map(|t| {
            let note = if t.count > 1 { format!("In this level, nearest of {}", t.count) } else { "In this level".to_owned() };
            (Icon::Cube, t.name.clone(), note, t.mesh.clone(), vec![Action::Go(Section::World), Action::ShowPiece(t.nearest)])
        }),
        PER_KIND,
    );
    let mine = music.sheets().iter().map(|s| (s.name.clone(), s.note.clone(), Action::OpenSheet(s.path.clone())));
    let shared = project.sheets.iter().map(|s| (s.sheet.name.clone(), "in the project".to_owned(), Action::OpenProjectSheet(s.id)));
    group(&mut shared.chain(mine).map(|(name, note, open)| (Icon::Music, name, format!("Sheet, {note}"), String::new(), vec![open])), PER_KIND);
    group(
        &mut music.instruments().iter().map(|i| {
            let seasons = i.looks.iter().map(|l| l.season.as_str()).collect::<Vec<_>>().join(" ");
            (Icon::Piano, i.title.clone(), "Instrument".to_owned(), format!("instrument {seasons}"), vec![Action::Instrument(i.id.clone())])
        }),
        PER_KIND,
    );
    group(
        &mut lib.levels.iter().map(|l| (Icon::World, l.title.clone(), format!("Level in {}", l.realm), l.id.clone(), vec![Action::UseLevel(l.id.clone()), Action::Go(Section::World)])),
        PER_KIND,
    );
    if let Some(c) = &lib.outfits {
        group(
            &mut c.items.iter().map(|i| (Icon::Kid, i.display_name.clone(), format!("{}, {}", i.slot.label(), i.season_label), i.name.clone(), vec![Action::Wear(i.name.clone()), Action::Go(Section::Avatar)])),
            PER_KIND,
        );
    }
    if let Some(a) = &lib.anims {
        group(
            &mut a.browser_items.iter().map(|i| {
                let (label, clips) = match i {
                    AnimBrowserItem::Single(e) => (e.display_name.clone(), vec![clips::of_entry(e)]),
                    AnimBrowserItem::Sequence(s) => (s.display_name.clone(), clips::of_sequence(s)),
                };
                (Icon::Play, label.clone(), "Emote".into(), String::new(), vec![Action::Emote { label, clips, effects: i.level().is_none() }, Action::Go(Section::Avatar)])
            }),
            PER_KIND,
        );
    }
    group(
        &mut lib.stage_meshes.iter().map(|m| (Icon::Cube, pretty_name(&m.name), "Prop".into(), m.name.clone(), vec![Action::PlaceProp(m.name.clone()), Action::Go(Section::World)])),
        PER_KIND,
    );
    if let Some(i) = &lib.items {
        group(
            &mut i.all().iter().map(|i| (Icon::Nest, i.title.clone(), format!("Item, {}", i.shelf.label().to_lowercase()), i.def.clone(), vec![Action::PlaceItem(i.id.clone()), Action::Go(Section::World)])),
            PER_KIND,
        );
    }
    if let Some(t) = &lib.textures {
        group(&mut t.entries.iter().map(|e| (Icon::Image, e.stem.clone(), format!("Texture, {}", e.category.label()), e.names.join(" "), vec![Action::ShowTexture(e.stem.clone())])), PER_KIND);
    }
    if let Some(a) = &lib.sounds {
        group(
            &mut a.sounds.iter().map(|s| {
                let bank = a.groups.get(s.group).map(|g| g.name.clone()).unwrap_or_default();
                (Icon::Sound, s.info.name.clone(), format!("{}, {bank}", s.category.label()), String::new(), vec![Action::ShowSound { bank, name: s.info.name.clone() }])
            }),
            PER_KIND,
        );
    }
    all.sort_by_key(|h| h.rank / 100);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_come_before_parts_and_every_word_counts() {
        let w = |s: &str| s.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let r = |name: &str, words: &str| rank(name, "", &w(words));
        assert!(r("Bow", "bow") < r("Rainbow Cape", "bow"));
        assert!(r("Red Bow", "bow") < r("Rainbow Cape", "bow"));
        assert_eq!(r("Red Bow", "bow hat"), None);
        assert!(r("Red Bow", "red bow").is_some());
        assert!(rank("Home", "CandleSpace", &w("candle")).is_some());
    }
}
