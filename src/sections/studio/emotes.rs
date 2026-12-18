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
use std::collections::HashMap;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Group {
    Favourites,
    Own,
    #[default]
    Picks,
    Emotes,
    /// An emote group of the game's: gestures, dances...
    Game(Kind),
    Of(AnimCategory),
    Everything,
}

impl Group {
    const ALL: [Group; 15] = [
        Self::Favourites,
        Self::Own,
        Self::Picks,
        Self::Emotes,
        Self::Game(Kind::Gesture),
        Self::Game(Kind::Somber),
        Self::Game(Kind::Cheerful),
        Self::Game(Kind::Performance),
        Self::Game(Kind::Dance),
        Self::Game(Kind::Together),
        Self::Of(AnimCategory::Stance),
        Self::Of(AnimCategory::Action),
        Self::Of(AnimCategory::Flight),
        Self::Of(AnimCategory::Closet),
        Self::Everything,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Favourites => "Favourites",
            Self::Own => "Your own",
            Self::Picks => "Best known",
            Self::Emotes => "Emotes",
            Self::Game(k) => k.label(),
            Self::Of(AnimCategory::Closet) => "Closet poses",
            Self::Of(c) => c.label(),
            Self::Everything => "Everything",
        }
    }
}

#[derive(Default)]
pub struct Emotes {
    group: Group,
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
        Group::Picks | Group::Everything => true,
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
    pub fn browse(&mut self, ui: &mut egui::Ui, cx: &mut Cx, now: &[ClipRef], effects: bool) -> Option<Pick> {
        if cx.lib.anims.is_none() {
            super::waiting(ui, cx);
            return None;
        }
        ui.horizontal(|ui| {
            let w = ui.available_width() - 132.0;
            search_field_id(ui, &mut self.text, "Search", Some(egui::Id::unique("emote-search")), w);
            egui::ComboBox::from_id_salt("emote-group").width(124.0).height(400.0).selected_text(self.group.label()).show_ui(ui, |ui| {
                for g in Group::ALL.into_iter().filter(|g| !(self.without_own && *g == Group::Own)) {
                    if g == Group::Game(Kind::Gesture) || g == Group::Of(AnimCategory::Stance) {
                        ui.separator();
                    }
                    let tip = if matches!(g, Group::Game(_)) { "As Sky's own emote menu groups it" } else { "" };
                    ui.selectable_value(&mut self.group, g, g.label()).on_hover_text(tip);
                }
            });
        });
        ui.add_space(space::XS);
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
        if self.families.is_none() {
            self.families = Families::build(cx.lib);
        }
        let mut out = None;
        let strip = self.families.as_ref().and_then(|f| f.of_clip(&now.last()?.pack, &now.last()?.name)).filter(|_| self.group != Group::Own);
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
        let lib = &mut *cx.lib;
        let anims = lib.anims.take()?;
        let q = self.text.trim().to_lowercase();
        let teacher = |i: &AnimBrowserItem| self.teachers.as_ref().and_then(|t| t.get(&i.icon_entry().name));
        let level = self.level;
        let families = self.families.as_ref();
        let base = if self.group == Group::Picks && q.is_empty() { &anims.curated_browser_items } else { &anims.browser_items };
        let found: Vec<&AnimBrowserItem> = base
            .iter()
            .filter(|i| {
                // An emote with levels is one tile; the others go by the level of their clips.
                let family = families.and_then(|f| f.of(i));
                shown(self.group, level.filter(|_| family.is_none()), teacher(i).map(|t| t.kind.as_str()), cx.prefs.favourite_emotes.contains(i.display_name()), i)
                    && family.is_none_or(|f| stands_for(f, i, level))
            })
            .filter(|i| q.is_empty() || i.matches_search(&q) || teacher(i).is_some_and(|t| t.spirit.to_lowercase().contains(&q)))
            .collect();
        // The user's own come first wherever emotes are.
        let mine: Vec<&(String, ClipRef)> = mine
            .iter()
            .filter(|_| matches!(self.group, Group::Own | Group::Picks | Group::Emotes | Group::Everything))
            .filter(|(n, _)| q.is_empty() || n.to_lowercase().contains(&q))
            .collect();
        if found.is_empty() && mine.is_empty() {
            if self.group == Group::Own && q.is_empty() {
                if empty_state(ui, Icon::Animate, "No animations yet", "Make your own movements from poses.", Some("Make one")) {
                    cx.actions.push(crate::core::Action::Go(crate::core::Section::Animate));
                }
            } else if self.group == Group::Favourites && q.is_empty() {
                empty_state(ui, Icon::Star, "No favourites yet", "Right-click an emote to keep it here.", None);
            } else if empty_state(ui, Icon::Search, "Nothing matches", "No emote in this group has that name.", Some("Search everything")) {
                self.group = Group::Everything;
            }
        }
        tiles::grid(ui, "emotes", mine.len() + found.len(), 66.0, 1.0, |ui, i, size| {
            let Some(item) = i.checked_sub(mine.len()).map(|i| found[i]) else {
                let (name, clip) = mine[i];
                let t = Tile { name, face: Face::Icon(None, Color32::WHITE), on: now.last() == Some(clip), dot: None, mark: Some(Icon::Animate) };
                let r = tiles::tile(ui, size, &t);
                r.dnd_set_drag_payload(Dragged::Emote { label: name.clone(), clips: vec![clip.clone()], effects: true });
                if r.clicked() {
                    out = Some(Pick { label: name.clone(), clips: vec![clip.clone()], effects: true });
                }
                r.context_menu(|ui| {
                    if ui.button("Change it in Animate").clicked() {
                        if let Some(id) = own_id(&clip.pack) {
                            cx.actions.push(crate::core::Action::OpenAnimation(id));
                        }
                        ui.close();
                    }
                });
                r.on_hover_text("Your own animation");
                return;
            };
            let fav = cx.prefs.favourite_emotes.contains(item.display_name());
            let family = families.and_then(|f| f.of(item));
            let on = match family {
                Some(f) => f.level_of(now, effects).is_some(),
                None => now.last().is_some_and(|c| item.contains_clip(&c.pack, &c.name)),
            };
            // What a click plays: the level asked for, or the lowest the emote has. Anything else
            // is the clip as it is, with the effects it lists.
            let pick = family
                .and_then(|f| f.pick(level.or(f.levels().first().map(|l| l.number))?))
                .unwrap_or_else(|| Pick { label: item.display_name().to_owned(), clips: clips_of(item), effects: true });
            let t = Tile {
                name: item.display_name(),
                face: face(ui.ctx(), lib, item, size.x),
                on,
                dot: None,
                mark: if fav { Some(Icon::StarFilled) } else { item.is_sequence().then_some(Icon::Loop) },
            };
            let r = tiles::tile(ui, size, &t);
            r.dnd_set_drag_payload(Dragged::Emote { label: pick.label.clone(), clips: pick.clips.clone(), effects: pick.effects });
            if r.clicked() {
                out = Some(pick);
            }
            r.context_menu(|ui| {
                if ui.button(if fav { "Remove from favourites" } else { "Add to favourites" }).clicked() {
                    if !cx.prefs.favourite_emotes.remove(item.display_name()) {
                        cx.prefs.favourite_emotes.insert(item.display_name().into());
                    }
                    ui.close();
                }
            });
            r.on_hover_ui(|ui| {
                ui.label(Type::Strong.text(item.display_name()));
                if let Some(t) = teacher(item) {
                    ui.label(format!("Taught by {}", t.spirit));
                    if let Some(k) = Kind::ALL.into_iter().find(|k| k.key() == t.kind) {
                        ui.label(Type::Body.weak(k.label().trim_end_matches('s')));
                    }
                }
                if let Some(f) = family {
                    ui.label(Type::Body.weak(format!("Levels {}", f.describe())));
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
        });
        lib.anims = Some(anims);
        out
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
