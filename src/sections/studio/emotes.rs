//! Emotes, stances and everything else a kid can do.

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
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Group {
    Favourites,
    Own,
    #[default]
    Picks,
    Emotes,
    Of(AnimCategory),
    Everything,
}

impl Group {
    const ALL: [Group; 9] = [
        Self::Favourites,
        Self::Own,
        Self::Picks,
        Self::Emotes,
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
    /// The spirit that teaches each clip, by clip name.
    teachers: Option<HashMap<String, String>>,
}

pub fn play_of(label: &str, clips: Vec<ClipRef>, was: &Play) -> Play {
    Play { label: label.into(), clips, looping: was.looping, speed: was.speed, paused: None }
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
    pub fn browse(&mut self, ui: &mut egui::Ui, cx: &mut Cx, now: &[ClipRef]) -> Option<(String, Vec<ClipRef>)> {
        if cx.lib.anims.is_none() {
            super::waiting(ui, cx);
            return None;
        }
        ui.horizontal(|ui| {
            let w = ui.available_width() - 132.0;
            search_field_id(ui, &mut self.text, "Search", Some(egui::Id::unique("emote-search")), w);
            egui::ComboBox::from_id_salt("emote-group").width(124.0).height(400.0).selected_text(self.group.label()).show_ui(ui, |ui| {
                for g in Group::ALL.into_iter().filter(|g| !(self.without_own && *g == Group::Own)) {
                    ui.selectable_value(&mut self.group, g, g.label());
                }
            });
        });
        ui.add_space(space::XS);
        if self.teachers.is_none()
            && let (Some(w), Some(a)) = (&cx.lib.world, &cx.lib.anims)
        {
            let mut t = HashMap::new();
            for s in w.spirits.iter().filter(|s| s.named) {
                if let Some(l) = &s.teaches {
                    for e in a.all_entries.iter().filter(|e| l.uses_clip(&e.name)) {
                        t.entry(e.name.clone()).or_insert_with(|| s.name.clone());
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
        let base = if self.group == Group::Picks && q.is_empty() { &anims.curated_browser_items } else { &anims.browser_items };
        let found: Vec<&AnimBrowserItem> = base
            .iter()
            .filter(|i| match self.group {
                Group::Favourites => cx.prefs.favourite_emotes.contains(i.display_name()),
                Group::Own => false,
                Group::Picks | Group::Everything => true,
                Group::Emotes => i.is_emote_anim(),
                Group::Of(c) => i.category() == c,
            })
            .filter(|i| q.is_empty() || i.matches_search(&q) || teacher(i).is_some_and(|t| t.to_lowercase().contains(&q)))
            .collect();
        // The user's own come first wherever emotes are.
        let mine: Vec<&(String, ClipRef)> = mine
            .iter()
            .filter(|_| matches!(self.group, Group::Own | Group::Picks | Group::Emotes | Group::Everything))
            .filter(|(n, _)| q.is_empty() || n.to_lowercase().contains(&q))
            .collect();
        let mut out = None;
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
                r.dnd_set_drag_payload(Dragged::Emote { label: name.clone(), clips: vec![clip.clone()] });
                if r.clicked() {
                    out = Some((name.clone(), vec![clip.clone()]));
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
            let on = now.last().is_some_and(|c| item.contains_clip(&c.pack, &c.name));
            let t = Tile {
                name: item.display_name(),
                face: face(ui.ctx(), lib, item, size.x),
                on,
                dot: None,
                mark: if fav { Some(Icon::StarFilled) } else { item.is_sequence().then_some(Icon::Loop) },
            };
            let r = tiles::tile(ui, size, &t);
            r.dnd_set_drag_payload(Dragged::Emote { label: item.display_name().into(), clips: clips_of(item) });
            if r.clicked() {
                out = Some((item.display_name().to_owned(), clips_of(item)));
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
                    ui.label(format!("Taught by {t}"));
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
        let now = cx.session.project.kid().map(|k| k.play.clips.clone()).unwrap_or_default();
        if let Some((label, clips)) = self.browse(ui, cx, &now)
            && let Some(kid) = cx.session.project.kid_mut()
        {
            kid.play = play_of(&label, clips, &kid.play);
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
