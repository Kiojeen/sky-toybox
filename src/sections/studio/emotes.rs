//! Emotes, stances and everything else a kid can do.

use super::emote_levels::{Families, Family, Pick};
use super::tiles::{self, Face, Tile};
use crate::core::project::Play;
use crate::core::{Cx, Library};
use crate::stage::{Stage, clips};
use crate::stage::place::Dragged;
use egui::Color32;
use data::kid::anim::{AnimBrowserItem, AnimCategory, own_id};
use film::ClipRef;
use ui::icon::Icon;
use ui::theme::{Type, space};
use ui::widgets::{empty_state, search_field_id};
use ui::palette;
use ui::widgets::segmented;
use std::collections::{BTreeSet, HashMap};

/// How the game sorts the emotes in its own menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Gesture,
    Somber,
    Cheerful,
    Performance,
    Dance,
    Together,
}

impl Kind {
    const ALL: [Kind; 6] = [Self::Gesture, Self::Somber, Self::Cheerful, Self::Performance, Self::Dance, Self::Together];

    /// The `emote_category` of `CollectibleDefs`.
    fn key(self) -> &'static str {
        match self {
            Self::Gesture => "gesture",
            Self::Somber => "somber",
            Self::Cheerful => "cheerful",
            Self::Performance => "performance",
            Self::Dance => "dance",
            Self::Together => "group",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Gesture => "Gestures",
            Self::Somber => "Somber",
            Self::Cheerful => "Cheerful",
            Self::Performance => "Performances",
            Self::Dance => "Dances",
            Self::Together => "Group emotes",
        }
    }
}

/// What the spirit that teaches a clip says about it.
struct Lesson {
    spirit: String,
    /// `emote_category`; empty for stances and the like.
    kind: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Favourites,
    Own,
    Emotes,
    /// An emote group of the game's: gestures, dances...
    Game(Kind),
    Of(AnimCategory),
    Everything,
}

/// The tabs along the top, as the game's own menu has emotes, stances and the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Emotes,
    Stances,
    More,
}

/// What More shows.
const MORE: [(Group, &str); 5] = [
    (Group::Of(AnimCategory::Action), "Actions"),
    (Group::Of(AnimCategory::Flight), "Flight"),
    (Group::Of(AnimCategory::Closet), "Closet poses"),
    (Group::Own, "Your own"),
    (Group::Everything, "Everything"),
];

/// Most emotes kept under Recent.
const RECENT: usize = 10;
/// Seconds a tile is held for each level above the first, chosen by feel.
const HOLD_STEP: f64 = 0.4;

/// One list of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum List {
    Recent,
    /// A few well-known ones, before anything was played.
    Known,
    Group(Group),
    /// Emotes no spirit teaches.
    Rest,
    Found,
}

/// What the lists of the menu depend on.
#[derive(Clone, Debug, Default, PartialEq)]
struct Asked {
    /// The game's tiles, by where they are and how many.
    items: (usize, usize),
    families: bool,
    teachers: bool,
    level: Option<u8>,
    favourites: BTreeSet<String>,
    recent: Vec<String>,
    text: String,
}

/// The lists as last worked out, as places in the game's tiles. There are thousands of tiles and
/// a dozen lists, so they are made when what they depend on changes and not for every frame.
#[derive(Default)]
struct Lists {
    of: Asked,
    made: Vec<(List, Vec<usize>)>,
}

impl Lists {
    /// Drops the lists when `now` is not what they were made for.
    fn follow(&mut self, now: Asked) {
        if self.of != now {
            (self.of, self.made) = (now, Vec::new());
        }
    }

    fn get(&mut self, list: List, make: impl FnOnce() -> Vec<usize>) -> Vec<usize> {
        if let Some((_, v)) = self.made.iter().find(|(l, _)| *l == list) {
            return v.clone();
        }
        let v = make();
        self.made.push((list, v.clone()));
        v
    }
}

#[derive(Default)]
pub struct Emotes {
    lists: Lists,
    tab: Tab,
    /// What More shows: one of [`MORE`].
    more: usize,
    text: String,
    /// Only the game's: an animation cannot start from itself.
    without_own: bool,
    /// The spirit that teaches each clip and what it teaches, by clip name.
    teachers: Option<HashMap<String, Lesson>>,
    /// Only the emotes that have this level, shown at it: 1 to 4.
    level: Option<u8>,
    /// The emotes that have levels, once the game's lists are there.
    families: Option<Families>,
}

/// Whether a tile belongs under the group asked for, and, for one that is not an emote with levels,
/// under the level: its clips are those of set `level / 2` rounded up. `kind` is the game's group for
/// the emote, if a spirit teaches it.
fn shown(group: Group, level: Option<u8>, kind: Option<&str>, favourite: bool, i: &AnimBrowserItem) -> bool {
    let in_group = match group {
        Group::Favourites => favourite,
        Group::Own => false,
        Group::Everything => true,
        Group::Emotes => i.is_emote_anim(),
        Group::Game(k) => kind == Some(k.key()),
        Group::Of(c) => i.category() == c,
    };
    in_group && level.is_none_or(|l| i.level().is_none_or(|n| n == l.div_ceil(2)))
}

pub fn play_of(label: &str, clips: Vec<ClipRef>, effects: bool, was: &Play) -> Play {
    Play { label: label.into(), clips, looping: was.looping, speed: was.speed, paused: None, effects }
}

/// Whether two tiles are the same one.
fn same(a: &AnimBrowserItem, b: &AnimBrowserItem) -> bool {
    let (a, b) = (a.icon_entry(), b.icon_entry());
    a.pack_name == b.pack_name && a.name == b.name
}

/// Whether `item` is the tile an emote with levels shows in a list at `level`: one tile for the emote,
/// the one that plays that level, and none when it has no such level.
fn stands_for(f: Family<'_>, item: &AnimBrowserItem, level: Option<u8>) -> bool {
    let tile = match level {
        Some(l) => f.tile(l),
        None => f.first_tile(),
    };
    tile.is_some_and(|t| same(t, item))
}

pub fn clips_of(i: &AnimBrowserItem) -> Vec<ClipRef> {
    match i {
        AnimBrowserItem::Single(e) => vec![clips::of_entry(e)],
        AnimBrowserItem::Sequence(s) => clips::of_sequence(s),
    }
}

impl Emotes {
    pub fn without_own() -> Self {
        Self { without_own: true, ..Self::default() }
    }

    /// Returns an emote that was picked: its name and clips.
    /// `now` is what plays, and whether its effects are shown.
    ///
    /// Laid out as the game's own emote menu: emotes, stances and the rest in tabs, the emotes
    /// last played in a row of their own, then the game's groups, each of which folds.
    pub fn browse(&mut self, ui: &mut egui::Ui, cx: &mut Cx, now: &[ClipRef], effects: bool) -> Option<Pick> {
        if cx.lib.anims.is_none() {
            super::waiting(ui, cx);
            return None;
        }
        search_field_id(ui, &mut self.text, "Search emotes and spirits", Some(egui::Id::unique("emote-search")), ui.available_width());
        ui.add_space(space::XS);
        let searching = !self.text.trim().is_empty();
        if !searching {
            segmented(ui, &mut self.tab, &[(Tab::Emotes, "Emotes"), (Tab::Stances, "Stances"), (Tab::More, "More")]);
            if self.tab == Tab::More {
                ui.horizontal_wrapped(|ui| {
                    for (k, (g, label)) in MORE.iter().enumerate() {
                        if self.without_own && *g == Group::Own {
                            continue;
                        }
                        if ui.selectable_label(self.more == k, *label).clicked() {
                            self.more = k;
                        }
                    }
                });
            }
            ui.add_space(space::XS);
        }
        // Stances have no levels.
        if self.tab == Tab::Stances && !searching {
            self.level = None;
        } else {
            self.level_row(ui, cx);
        }
        if self.families.is_none() {
            self.families = Families::build(cx.lib);
        }
        let mut out = None;
        let strip = self.families.as_ref().and_then(|f| f.of_clip(&now.last()?.pack, &now.last()?.name));
        if let Some(f) = strip {
            let at = f.level_of(now, effects).map(|l| l.number);
            ui.horizontal(|ui| {
                ui.label(Type::Caption.weak(format!("{} at", f.label())));
                for l in f.levels() {
                    if ui.selectable_label(at == Some(l.number), l.number.to_string()).on_hover_text(l.describe()).clicked() && at != Some(l.number) {
                        out = f.pick(l.number);
                    }
                }
            });
        }
        ui.add_space(space::XS);
        if self.teachers.is_none()
            && let (Some(w), Some(a)) = (&cx.lib.world, &cx.lib.anims)
        {
            let mut t = HashMap::new();
            for s in w.spirits.iter().filter(|s| s.named) {
                if let Some(l) = &s.teaches {
                    for e in a.all_entries.iter().filter(|e| l.uses_clip(&e.name)) {
                        t.entry(e.name.clone()).or_insert_with(|| Lesson { spirit: s.name.clone(), kind: l.category.clone() });
                    }
                }
            }
            self.teachers = Some(t);
        }
        let mine: Vec<(String, ClipRef)> = if self.without_own { Vec::new() } else { cx.lib.own().map(|(n, c)| (n.to_owned(), c)).collect() };
        let anims = cx.lib.anims.take()?;
        let q = self.text.trim().to_lowercase();
        let mut look = Look {
            lib: &mut *cx.lib,
            prefs: &mut *cx.prefs,
            actions: &mut cx.actions,
            families: self.families.as_ref(),
            teachers: self.teachers.as_ref(),
            level: self.level,
            now,
            effects,
        };
        let items = &anims.browser_items;
        self.lists.follow(Asked {
            items: (items.as_ptr() as usize, items.len()),
            families: look.families.is_some(),
            teachers: look.teachers.is_some(),
            level: look.level,
            favourites: look.prefs.favourite_emotes.clone(),
            recent: look.prefs.recent_emotes.clone(),
            text: q.clone(),
        });
        let lists = &mut self.lists;
        let mut of = |look: &Look, list: List| -> Vec<&AnimBrowserItem> {
            let at = lists.get(list, || look.find(list, items, &anims.curated_browser_items, &q));
            let from = if list == List::Known { &anims.curated_browser_items } else { items };
            at.into_iter().filter_map(|i| from.get(i)).collect()
        };
        let footer = ui::theme::control();
        let mut list = |ui: &mut egui::Ui| {
            if searching {
                let found = of(&look, List::Found);
                let mine: Vec<&(String, ClipRef)> = mine.iter().filter(|(n, _)| n.to_lowercase().contains(&q)).collect();
                if found.is_empty() && mine.is_empty() {
                    empty_state(ui, Icon::Search, "Nothing matches", "No emote, stance or spirit has that name.", None);
                }
                out = out.take().or(look.own_tiles(ui, &mine)).or(look.tiles(ui, &found, None));
                return;
            }
            match self.tab {
                Tab::Emotes => {
                    let recent = of(&look, List::Recent);
                    if !recent.is_empty() {
                        heading(ui, "Recent");
                        out = out.take().or(look.tiles(ui, &recent, Some(Icon::Clock)));
                    } else {
                        // Before anything was played, a few well-known ones stand where recent ones go.
                        let known = of(&look, List::Known);
                        if !known.is_empty() {
                            heading(ui, "Well known");
                            out = out.take().or(look.tiles(ui, &known, None));
                        }
                    }
                    let favourites = of(&look, List::Group(Group::Favourites));
                    if !favourites.is_empty() {
                        heading(ui, "Favourites");
                        out = out.take().or(look.tiles(ui, &favourites, None));
                    }
                    if !mine.is_empty() {
                        heading(ui, "Your own");
                        let mine: Vec<&(String, ClipRef)> = mine.iter().collect();
                        out = out.take().or(look.own_tiles(ui, &mine));
                    }
                    for k in Kind::ALL {
                        let items = of(&look, List::Group(Group::Game(k)));
                        if !items.is_empty() && fold_heading(ui, k.label(), items.len(), true) {
                            out = out.take().or(look.tiles(ui, &items, None));
                        }
                    }
                    let rest = of(&look, List::Rest);
                    if !rest.is_empty() && fold_heading(ui, "Other emotes", rest.len(), false) {
                        out = out.take().or(look.tiles(ui, &rest, None));
                    }
                }
                Tab::Stances => {
                    let items = of(&look, List::Group(Group::Of(AnimCategory::Stance)));
                    out = out.take().or(look.tiles(ui, &items, None));
                }
                Tab::More => {
                    let group = MORE.get(self.more).map_or(Group::Everything, |m| m.0);
                    if group == Group::Own {
                        if mine.is_empty() {
                            if empty_state(ui, Icon::Animate, "No animations yet", "Make your own movements from poses.", Some("Make one")) {
                                look.actions.push(crate::core::Action::Go(crate::core::Section::Animate));
                            }
                        } else {
                            let mine: Vec<&(String, ClipRef)> = mine.iter().collect();
                            out = out.take().or(look.own_tiles(ui, &mine));
                        }
                    } else {
                        let items = of(&look, List::Group(group));
                        out = out.take().or(look.tiles(ui, &items, None));
                    }
                }
            }
        };
        if ui::form::flows() {
            list(ui);
        } else {
            egui::ScrollArea::vertical().id_salt("emote-menu").auto_shrink(false).max_height((ui.available_height() - footer).max(80.0)).show(ui, list);
        }
        ui.label(Type::Caption.weak("Hold a tile for a higher level")).on_hover_text("Click a tile to play it, or hold it to go up a level at a time. Right-click it to keep it as a favourite. Drag it onto the picture, or onto a shot in Film.");
        cx.lib.anims = Some(anims);
        if let Some(p) = &out {
            let recent = &mut cx.prefs.recent_emotes;
            recent.retain(|n| *n != p.label);
            recent.insert(0, p.label.clone());
            recent.truncate(RECENT * 2);
        }
        out
    }

    /// The level to show emotes at, and whether their sounds play.
    fn level_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui.horizontal(|ui| {
            ui.label(Type::Caption.weak("Level"));
            let mut at = self.level.unwrap_or(0);
            segmented(ui, &mut at, &[(0, "All"), (1, "1"), (2, "2"), (3, "3"), (4, "4")]);
            self.level = (at != 0).then_some(at);
            ui.add_space(space::S);
            ui.checkbox(&mut cx.prefs.emote_sounds, "Sounds").on_hover_text("Play the sounds an emote has with it, in the Avatar section and in films");
        })
        .response
        .on_hover_text("Levels 1 and 3 are animations of their own. Levels 2 and 4 are the same with particle effects. An emote with fewer levels only shows at its own");
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let (now, effects) = cx.session.project.kid().map(|k| (k.play.clips.clone(), k.play.effects)).unwrap_or_default();
        if let Some(pick) = self.browse(ui, cx, &now, effects)
            && let Some(kid) = cx.session.project.kid_mut()
        {
            kid.play = play_of(&pick.label, pick.clips, pick.effects, &kid.play);
            stage.restart(kid.id);
        }
    }
}

/// What drawing the tiles of the menu needs, for one frame.
struct Look<'a> {
    lib: &'a mut Library,
    prefs: &'a mut crate::core::prefs::Prefs,
    actions: &'a mut Vec<crate::core::Action>,
    families: Option<&'a Families>,
    teachers: Option<&'a HashMap<String, Lesson>>,
    level: Option<u8>,
    now: &'a [ClipRef],
    effects: bool,
}

fn look_teacher<'a>(teachers: Option<&'a HashMap<String, Lesson>>, i: &AnimBrowserItem) -> Option<&'a Lesson> {
    teachers.and_then(|t| t.get(&i.icon_entry().name))
}

impl Look<'_> {
    /// The tiles of a list, as places in `items` (in `known` for [`List::Known`]). An emote with
    /// levels is one tile; the others go by the level of their clips.
    fn find(&self, list: List, items: &[AnimBrowserItem], known: &[AnimBrowserItem], q: &str) -> Vec<usize> {
        let first = |i: &AnimBrowserItem| self.families.and_then(|f| f.of(i)).is_none_or(|f| stands_for(f, i, None));
        let group = match list {
            List::Recent => {
                let at = |n: &String| items.iter().position(|i| i.display_name() == n && first(i));
                return self.prefs.recent_emotes.iter().filter_map(at).take(RECENT).collect();
            }
            List::Known => {
                let keeps = |i: &AnimBrowserItem| i.category() == AnimCategory::Emote && first(i);
                return known.iter().enumerate().filter(|(_, i)| keeps(i)).map(|(k, _)| k).collect();
            }
            List::Group(g) => g,
            List::Rest => Group::Emotes,
            List::Found => Group::Everything,
        };
        let keeps = |i: &AnimBrowserItem| {
            let also = match list {
                List::Rest => self.kind(i).is_none(),
                List::Found => i.matches_search(q) || look_teacher(self.teachers, i).is_some_and(|t| t.spirit.to_lowercase().contains(q)),
                _ => true,
            };
            if !also {
                return false;
            }
            let family = self.families.and_then(|f| f.of(i));
            let fav = self.prefs.favourite_emotes.contains(i.display_name());
            shown(group, self.level.filter(|_| family.is_none()), self.kind(i), fav, i) && family.is_none_or(|f| stands_for(f, i, self.level))
        };
        items.iter().enumerate().filter(|(_, i)| keeps(i)).map(|(k, _)| k).collect()
    }

    /// The game's group of an emote a spirit teaches.
    fn kind(&self, i: &AnimBrowserItem) -> Option<&str> {
        look_teacher(self.teachers, i).map(|t| t.kind.as_str())
    }

    /// The game's tiles; returns the one clicked. `badge` marks each, as the clock marks a recent one.
    fn tiles(&mut self, ui: &mut egui::Ui, items: &[&AnimBrowserItem], badge: Option<Icon>) -> Option<Pick> {
        let mut out = None;
        tiles::flow(ui, items.len(), 66.0, 1.0, |ui, k, size| {
            if let Some(p) = self.tile(ui, size, items[k], badge) {
                out = Some(p);
            }
        });
        out
    }

    fn tile(&mut self, ui: &mut egui::Ui, size: egui::Vec2, item: &AnimBrowserItem, badge: Option<Icon>) -> Option<Pick> {
        let mut out = None;
        let fav = self.prefs.favourite_emotes.contains(item.display_name());
        let family = self.families.and_then(|f| f.of(item));
        let playing = family.and_then(|f| f.level_of(self.now, self.effects));
        let on = match family {
            Some(_) => playing.is_some(),
            None => self.now.last().is_some_and(|c| item.contains_clip(&c.pack, &c.name)),
        };
        // What a click plays: the level asked for, or the lowest the emote has. Anything else
        // is the clip as it is, with the effects it lists.
        let first = family.and_then(|f| f.levels().first().map(|l| l.number));
        let pick = family
            .and_then(|f| f.pick(self.level.or(first)?))
            .unwrap_or_else(|| Pick { label: item.display_name().to_owned(), clips: clips_of(item), effects: true });
        let t = Tile {
            name: item.display_name(),
            face: face(ui.ctx(), self.lib, item, size.x),
            on,
            dot: None,
            mark: if fav { Some(Icon::StarFilled) } else { item.is_sequence().then_some(Icon::Loop) },
        };
        let r = tiles::tile(ui, size, &t);
        // As in the game, holding a tile goes up a level for each HOLD_STEP it is held, and
        // letting go plays the level reached. A press that moves is a drag instead.
        let moved = ui.input(|i| i.pointer.press_origin().zip(i.pointer.latest_pos()).is_some_and(|(a, b)| a.distance(b) > 6.0));
        let since_id = r.id.with("held-since");
        let since: Option<f64> = ui.data(|d| d.get_temp(since_id));
        let time = ui.input(|i| i.time);
        let held = if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) && !moved {
            ui.ctx().request_repaint();
            let s = since.unwrap_or_else(|| {
                ui.data_mut(|d| d.insert_temp(since_id, time));
                time
            });
            Some(((time - s) / HOLD_STEP) as usize)
        } else {
            None
        };
        let released = since.is_some() && held.is_none();
        if released {
            ui.data_mut(|d| d.remove::<f64>(since_id));
        }
        let let_go = released && !moved && ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| r.rect.contains(p));
        if let Some(f) = family {
            // As many dots as the emote has levels, lit up to the one it plays at, or while held,
            // to the one it will play at.
            let levels = f.levels();
            let start = self.level.or(first).and_then(|n| levels.iter().position(|l| l.number == n)).unwrap_or(0);
            let reached = |up: usize| (start + up).min(levels.len().saturating_sub(1));
            // Each level reached is felt, since the finger covers the dots.
            let felt_id = r.id.with("held-felt");
            let felt = held.map(reached);
            if felt != ui.data(|d| d.get_temp::<Option<usize>>(felt_id)).flatten() {
                if felt.is_some_and(|n| n > start) {
                    phone::feel(phone::Touch::Hold);
                }
                ui.data_mut(|d| d.insert_temp(felt_id, felt));
            }
            let at = playing.map(|l| l.number).or(self.level).or(first);
            let lit = match held {
                Some(up) => reached(up) + 1,
                None => at.and_then(|n| levels.iter().position(|l| l.number == n)).map_or(0, |k| k + 1),
            };
            let numbers: Vec<u8> = levels.iter().map(|l| l.number).collect();
            if let Some(n) = tiles::level_dots(ui, r.rect, item.display_name(), &numbers, lit) {
                out = f.pick(n);
            }
            if let_go && !levels.is_empty() {
                let up = since.map_or(0, |s| ((time - s) / HOLD_STEP) as usize);
                out = out.or_else(|| f.pick(levels[reached(up)].number));
            }
        } else if let_go {
            out = out.or(Some(pick.clone()));
        }
        if let Some(b) = badge {
            tiles::badge(ui, r.rect, b);
        }
        if moved {
            r.dnd_set_drag_payload(Dragged::Emote { label: pick.label.clone(), clips: pick.clips.clone(), effects: pick.effects });
        }
        r.context_menu(|ui| {
            if ui.button(if fav { "Remove from favourites" } else { "Add to favourites" }).clicked() {
                if !self.prefs.favourite_emotes.remove(item.display_name()) {
                    self.prefs.favourite_emotes.insert(item.display_name().into());
                }
                ui.close();
            }
        });
        r.on_hover_ui(|ui| {
            ui.label(Type::Strong.text(item.display_name()));
            if let Some(t) = look_teacher(self.teachers, item) {
                ui.label(format!("Taught by {}", t.spirit));
                if let Some(k) = Kind::ALL.into_iter().find(|k| k.key() == t.kind) {
                    ui.label(Type::Body.weak(k.label().trim_end_matches('s')));
                }
            }
            if let Some(f) = family {
                ui.label(Type::Body.weak(format!("Levels {}. Hold for a higher one", f.describe())));
            }
            let kind = if !item.is_animated() {
                "A still pose"
            } else if item.is_sequence() {
                "Starts, then repeats"
            } else {
                "Moves"
            };
            ui.label(Type::Body.weak(kind));
        });
        out
    }

    /// The user's own animations; returns the one clicked.
    fn own_tiles(&mut self, ui: &mut egui::Ui, mine: &[&(String, ClipRef)]) -> Option<Pick> {
        let mut out = None;
        tiles::flow(ui, mine.len(), 66.0, 1.0, |ui, k, size| {
            let (name, clip) = mine[k];
            let t = Tile { name, face: Face::Icon(None, Color32::WHITE), on: self.now.last() == Some(clip), dot: None, mark: Some(Icon::Animate) };
            let r = tiles::tile(ui, size, &t);
            r.dnd_set_drag_payload(Dragged::Emote { label: name.clone(), clips: vec![clip.clone()], effects: true });
            if r.clicked() {
                out = Some(Pick { label: name.clone(), clips: vec![clip.clone()], effects: true });
            }
            let actions = &mut *self.actions;
            r.context_menu(|ui| {
                if ui.button("Change it in Animate").clicked() {
                    if let Some(id) = own_id(&clip.pack) {
                        actions.push(crate::core::Action::OpenAnimation(id));
                    }
                    ui.close();
                }
            });
            r.on_hover_text("Your own animation");
        });
        out
    }
}

/// The name of a row of the menu.
fn heading(ui: &mut egui::Ui, title: &str) {
    ui.add_space(space::S);
    ui.label(Type::Strong.text(title));
    ui.add_space(space::XS);
}

/// A group's name with a line after it, as the game draws them, that folds the group away when
/// clicked. Returns whether it is open.
fn fold_heading(ui: &mut egui::Ui, title: &str, n: usize, open_at_first: bool) -> bool {
    let p = palette();
    let id = ui.make_persistent_id(("emote-group", title));
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, open_at_first));
    ui.add_space(space::S);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ui::theme::control()), egui::Sense::click());
    let name = format!("{title} ({n})");
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, &name));
    if r.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    let text = ui.painter().layout_no_wrap(name, Type::Strong.font(), if r.hovered() { p.text } else { p.text.gamma_multiply(0.9) });
    let tw = text.size().x;
    ui.painter().galley(egui::pos2(rect.left(), rect.center().y - text.size().y * 0.5), text, p.text);
    let chev = egui::Rect::from_center_size(egui::pos2(rect.right() - 8.0, rect.center().y), egui::vec2(12.0, 12.0));
    let line_y = rect.center().y;
    if chev.left() - 6.0 > rect.left() + tw + 8.0 {
        ui.painter().line_segment([egui::pos2(rect.left() + tw + 8.0, line_y), egui::pos2(chev.left() - 6.0, line_y)], egui::Stroke::new(1.0, p.text_weak.gamma_multiply(0.45)));
    }
    ui::icon::paint_icon(ui.painter(), chev, if open { Icon::ChevronDown } else { Icon::ChevronRight }, p.text_weak);
    if open {
        ui.add_space(space::XS);
    }
    open
}

fn face(ctx: &egui::Context, lib: &mut Library, i: &AnimBrowserItem, points: f32) -> Face<'static> {
    let name = lib.outfits.as_ref().and_then(|c| c.emote_icons.resolve(&i.icon_entry().name, i.display_name()));
    let Some(name) = name else { return Face::Icon(None, Color32::WHITE) };
    let tint = lib.icons.authored_tint(&name).map_or(palette().text, tiles::readable);
    Face::Icon(lib.icons.get(ctx, &name, points), tint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::kid::anim::AnimEntryMeta;

    fn tile(name: &str) -> AnimBrowserItem {
        AnimBrowserItem::Single(AnimEntryMeta {
            pack_name: "CharKidAnimEmote_A".into(),
            name: name.into(),
            display_name: name.into(),
            category: AnimCategory::Emote,
            start_frame: 1,
            end_frame: 40,
            is_loop: true,
            speed: 1.0,
            particle_events: Vec::new(),
        })
    }

    #[test]
    fn groups_and_levels_sort_the_tiles() {
        let (one, two, none) = (tile("hopLoopLv1"), tile("hopLoopLv2"), tile("sitDown"));
        // The game's groups take what a spirit teaches under that name.
        assert!(shown(Group::Game(Kind::Dance), None, Some("dance"), false, &one));
        assert!(!shown(Group::Game(Kind::Dance), None, Some("gesture"), false, &one));
        assert!(!shown(Group::Game(Kind::Dance), None, None, false, &one));
        // A level picks the clips of its set (levels 3 and 4 are set 2) and keeps what has none.
        assert!(shown(Group::Everything, Some(4), None, false, &two));
        assert!(shown(Group::Everything, Some(3), None, false, &two));
        assert!(!shown(Group::Everything, Some(2), None, false, &two));
        assert!(shown(Group::Everything, Some(2), None, false, &one));
        assert!(shown(Group::Everything, Some(1), None, false, &none));
        assert!(shown(Group::Everything, None, None, false, &one));
        assert!(shown(Group::Favourites, None, None, true, &one) && !shown(Group::Favourites, None, None, false, &one));
        assert_eq!(Kind::ALL.map(Kind::key), ["gesture", "somber", "cheerful", "performance", "dance", "group"]);
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;
    use data::kid::anim::AnimEntryMeta;
    use data::world::spirits::{Lesson, LessonKind};

    fn tile(name: &str) -> AnimBrowserItem {
        AnimBrowserItem::Single(AnimEntryMeta {
            pack_name: "CharKidAnimEmote_B".into(),
            name: name.into(),
            display_name: name.into(),
            category: AnimCategory::Emote,
            start_frame: 1,
            end_frame: 40,
            is_loop: true,
            speed: 1.0,
            particle_events: Vec::new(),
        })
    }

    #[test]
    fn an_emote_with_levels_is_one_tile_that_changes_with_the_level() {
        let items = [tile("shrugEmoteLv1"), tile("shrugEmoteLv2"), tile("nodEmoteLv1")];
        let l = |id: &str, param: &str, max| Lesson { id: id.into(), kind: LessonKind::Emote, param: param.into(), icon: String::new(), level: String::new(), max_level: max, category: "gesture".into() };
        let (shrug, nod) = (l("shrug", "ShrugEmote", 4), l("nod", "NodEmote", 2));
        let all = Families::from(&items, &[&shrug, &nod]);
        let (s, n) = (all.of(&items[0]).unwrap(), all.of(&items[2]).unwrap());
        // All levels: the lowest one stands for each.
        assert!(stands_for(s, &items[0], None) && !stands_for(s, &items[1], None));
        // Level 3 or 4: the second set stands for shrug, and nod has no such level, so it is gone.
        assert!(stands_for(s, &items[1], Some(3)) && stands_for(s, &items[1], Some(4)) && !stands_for(s, &items[0], Some(4)));
        assert!(!stands_for(n, &items[2], Some(3)));
        assert!(stands_for(n, &items[2], Some(2)));
    }
}
