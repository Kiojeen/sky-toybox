//! The pieces of a scene's level in the cast list, grouped by what they are: every rock of one
//! kind in one row that opens, so that a level of thousands of pieces can be gone through.

use super::cast::eye_row;
use crate::core::Cx;
use crate::stage::place::pretty_name;
use crate::stage::{Selection, Stage};
use data::scene::MapMeshPlacement;
use std::collections::BTreeSet;
use ui::icon::Icon;
use ui::theme::{height, space};
use ui::widgets::{fold, hint, search_field_id};

#[derive(Default)]
pub(super) struct Pieces {
    search: String,
    only_hidden: bool,
    only_moved: bool,
    /// Groups the user opened.
    open: BTreeSet<String>,
    /// The group and the name of each piece, for the list of the length and place it was made
    /// for. A level has thousands of pieces, so they are not worked out every frame.
    names: Option<(usize, usize, Vec<(String, String)>)>,
    /// The selected piece when the list last looked, so that one picked on the stage opens its
    /// group and is scrolled to, once.
    seen: Option<usize>,
}

/// One row of the list.
enum Line {
    Group { key: String, members: Vec<usize>, open: bool },
    Piece { i: usize, indent: bool },
}

/// The group a piece goes in: what it is without the number of its variant, so that
/// `AF_S27HouseLShape_01` and `_02` go together. Terrain and cloud banks have a label of their
/// own, whose first word is the group.
pub fn group_of(p: &MapMeshPlacement) -> String {
    if let Some(l) = &p.label {
        return l.split(" · ").next().unwrap_or(l).to_owned();
    }
    let raw = p.mesh_name.rsplit(['/', '\\']).next().unwrap_or(&p.mesh_name);
    let bare = raw.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['_', '-', ' ', '.']);
    pretty_name(if bare.is_empty() { raw } else { bare })
}

/// Groups of the level's own ground first, then the rest by name.
fn order(key: &str) -> (u8, String) {
    let first = match key {
        "Terrain" => 0,
        "Cloud banks" => 1,
        _ => 2,
    };
    (first, key.to_lowercase())
}

impl Pieces {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(level) = &cx.session.project.scene().level else { return };
        let title = cx.lib.level(&level.id).map_or_else(|| level.id.clone(), |l| l.title.clone());
        let n = stage.set().pieces().len();
        ui.add_space(space::S);
        if let Some(level) = &mut cx.session.project.scene_mut().level {
            ui.checkbox(&mut level.icy, "Icy ground").on_hover_text("When walking as the kid, all the ground is ice, to try the slide anywhere. The game's own ice slides without this.");
        }
        let picked = match stage.selection {
            Selection::Piece(i) if i < n => Some(i),
            _ => None,
        };
        let fresh = picked.is_some() && picked != self.seen;
        let head = format!("{title} ({n} pieces)");
        if fresh {
            // A piece picked on the stage opens the list, so it can be seen where it is.
            let id = ui.make_persistent_id(("fold", head.as_str()));
            ui.data_mut(|d| d.insert_persisted(id, true));
        }
        self.seen = picked;
        fold(ui, &head, false, |ui| self.list(ui, cx, stage, picked.filter(|_| fresh)));
    }

    fn list(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, reveal: Option<usize>) {
        let pieces = stage.set().pieces();
        let n = pieces.len();
        if n == 0 {
            hint(ui, if stage.set().failed().is_some() { "The level did not load." } else { "Loading." });
            return;
        }
        let key = (pieces.as_ptr() as usize, n);
        if self.names.as_ref().is_none_or(|(p, l, _)| (*p, *l) != key) {
            let names = pieces.iter().map(|p| (group_of(p), p.label.clone().unwrap_or_else(|| pretty_name(&p.mesh_name)))).collect();
            self.names = Some((key.0, key.1, names));
        }
        search_field_id(ui, &mut self.search, "Search pieces", Some(egui::Id::unique("piece-search")), ui.available_width());
        ui.add_space(space::XS);
        let scene = cx.session.project.scene_mut();
        let Some(level) = &mut scene.level else { return };
        if level.hidden.is_empty() {
            self.only_hidden = false;
        }
        if level.moved.is_empty() {
            self.only_moved = false;
        }
        if !level.hidden.is_empty() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.only_hidden, format!("Only the {} hidden", level.hidden.len()));
                if ui.button("Show all").clicked() {
                    level.hidden.clear();
                    self.only_hidden = false;
                }
            });
        }
        if !level.moved.is_empty() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.only_moved, format!("Only the {} moved", level.moved.len()));
                if ui.button("Put all back").on_hover_text("Every piece goes back where the level has it").clicked() {
                    level.moved.clear();
                    self.only_moved = false;
                }
            });
        }
        let Some((_, _, names)) = &self.names else { return };
        let q = self.search.trim().to_lowercase();
        let searching = !q.is_empty();
        let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
        let mut at: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for (i, (group, name)) in names.iter().enumerate() {
            if (self.only_hidden && !level.hidden.contains(&i)) || (self.only_moved && !level.moved.contains_key(&i)) {
                continue;
            }
            if searching && !name.to_lowercase().contains(&q) && !group.to_lowercase().contains(&q) && !pieces[i].mesh_name.to_lowercase().contains(&q) {
                continue;
            }
            let g = *at.entry(group.as_str()).or_insert_with(|| {
                groups.push((group.as_str(), Vec::new()));
                groups.len() - 1
            });
            groups[g].1.push(i);
        }
        if groups.is_empty() {
            hint(ui, "No piece by that name.");
            return;
        }
        groups.sort_by_cached_key(|(k, _)| order(k));
        if let Some(i) = reveal {
            self.open.insert(names[i].0.clone());
        }
        // Pieces of one group with one name are told apart by their place in it.
        let mut nth: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        for (_, members) in &groups {
            if members.len() > 1 && members.iter().all(|&i| names[i].1 == names[members[0]].1) {
                nth.extend(members.iter().enumerate().map(|(k, &i)| (i, k + 1)));
            }
        }
        let mut lines = Vec::new();
        for (key, members) in groups {
            if members.len() == 1 {
                lines.push(Line::Piece { i: members[0], indent: false });
                continue;
            }
            let open = searching || self.open.contains(key);
            let shown: Vec<usize> = if open { members.clone() } else { Vec::new() };
            lines.push(Line::Group { key: key.to_owned(), members, open });
            lines.extend(shown.into_iter().map(|i| Line::Piece { i, indent: true }));
        }
        let groups_of = lines.iter().filter(|l| matches!(l, Line::Group { .. })).count();
        if groups_of > 0 {
            ui.label(ui::theme::Type::Caption.text(format!("{groups_of} groups of the same thing. Open one to pick a piece in it.")));
        }

        let row_h = height::ROW + ui.spacing().item_spacing.y;
        let h = (lines.len() as f32 * row_h).min(420.0);
        let mut area = egui::ScrollArea::vertical().id_salt("pieces").max_height(h).auto_shrink(false);
        if let Some(i) = reveal
            && let Some(k) = lines.iter().position(|l| matches!(l, Line::Piece { i: p, .. } if *p == i))
        {
            area = area.vertical_scroll_offset((k as f32 * row_h - h * 0.5 + row_h).max(0.0));
        }
        let mut asked: Option<Asked> = None;
        area.show_rows(ui, height::ROW, lines.len(), |ui, rows| {
            for k in rows {
                match &lines[k] {
                    Line::Group { key, members, open } => {
                        let hidden = members.iter().filter(|i| level.hidden.contains(i)).count();
                        let name = format!("{key} ({})", members.len());
                        let icon = if *open { Icon::ChevronDown } else { Icon::ChevronRight };
                        let (r, eye) = eye_row(ui, false, Some((icon, 0.0)), &name, Some(hidden < members.len()));
                        if eye {
                            asked = Some(Asked::GroupEye(members.clone(), hidden < members.len()));
                        } else if r.clicked() && !searching {
                            asked = Some(Asked::Open(key.clone()));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Look at all").clicked() {
                                asked = Some(Asked::Frame(members.clone()));
                            }
                            if ui.button(if hidden < members.len() { "Hide all" } else { "Show all" }).clicked() {
                                asked = Some(Asked::GroupEye(members.clone(), hidden < members.len()));
                            }
                            if members.iter().any(|i| level.moved.contains_key(i)) && ui.button("Put all back").clicked() {
                                asked = Some(Asked::PutBack(members.clone()));
                            }
                        });
                    }
                    &Line::Piece { i, indent } => {
                        let moved = level.moved.contains_key(&i);
                        let name = match nth.get(&i) {
                            Some(k) => format!("{} {k}", names[i].1),
                            None => names[i].1.clone(),
                        };
                        let name = if moved { format!("{name} · moved") } else { name };
                        let on = stage.selection == Selection::Piece(i);
                        let icon = Some((Icon::Cube, if indent { space::M } else { 0.0 }));
                        let (r, eye) = eye_row(ui, on, icon, &name, Some(!level.hidden.contains(&i)));
                        if eye {
                            asked = Some(Asked::Eye(i));
                        } else if r.double_clicked() {
                            asked = Some(Asked::Frame(vec![i]));
                        } else if r.clicked() {
                            asked = Some(Asked::Pick(i));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Look at").clicked() {
                                asked = Some(Asked::Frame(vec![i]));
                            }
                            if ui.button("Take the kid there").clicked() {
                                asked = Some(Asked::TakeKid(i));
                            }
                            if ui.button(if level.hidden.contains(&i) { "Show" } else { "Hide" }).clicked() {
                                asked = Some(Asked::Eye(i));
                            }
                            if moved && ui.button("Put back").clicked() {
                                asked = Some(Asked::PutBack(vec![i]));
                            }
                        });
                    }
                }
            }
        });
        let Some(asked) = asked else { return };
        match asked {
            Asked::Open(key) => {
                if !self.open.remove(&key) {
                    self.open.insert(key);
                }
            }
            Asked::Eye(i) => {
                if !level.hidden.remove(&i) {
                    level.hidden.insert(i);
                }
            }
            Asked::GroupEye(members, hide) => {
                for i in members {
                    if hide {
                        level.hidden.insert(i);
                    } else {
                        level.hidden.remove(&i);
                    }
                }
            }
            Asked::PutBack(members) => {
                for i in members {
                    level.moved.remove(&i);
                }
            }
            Asked::Pick(i) => {
                stage.selection = Selection::Piece(i);
                self.seen = Some(i);
            }
            Asked::Frame(members) => {
                if let [i] = members[..] {
                    stage.selection = Selection::Piece(i);
                    self.seen = Some(i);
                }
                stage.frame_pieces(&members);
            }
            Asked::TakeKid(i) => {
                level.hidden.remove(&i);
                stage.take_kid_to(&mut cx.session.project, i);
            }
        }
    }
}

/// What a row of the list was asked to do, done once the list is drawn.
enum Asked {
    Open(String),
    Pick(usize),
    Eye(usize),
    GroupEye(Vec<usize>, bool),
    Frame(Vec<usize>),
    TakeKid(usize),
    PutBack(Vec<usize>),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(mesh: &str, label: Option<&str>) -> MapMeshPlacement {
        MapMeshPlacement { mesh_name: mesh.into(), label: label.map(str::to_owned), ..Default::default() }
    }

    #[test]
    fn variants_of_one_thing_go_in_one_group() {
        assert_eq!(group_of(&piece("AF_S27HouseLShape_01", None)), group_of(&piece("AF_S27HouseLShape_02", None)));
        assert_eq!(group_of(&piece("AF_S27HouseLShape_01", None)), "House L Shape, S27");
        assert_ne!(group_of(&piece("RockA", None)), group_of(&piece("RockB", None)));
        assert_eq!(group_of(&piece("terrain:Prairie:22", Some("Terrain · Snow 22"))), "Terrain");
        assert_eq!(group_of(&piece("clouds:Prairie", Some("Cloud banks"))), "Cloud banks");
        // A name that is only a number keeps it.
        assert_eq!(group_of(&piece("01", None)), pretty_name("01"));
        assert!(order("Terrain") < order("Apple") && order("Cloud banks") < order("Apple"));
    }
}
