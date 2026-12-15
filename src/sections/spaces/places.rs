//! Where to build: the page that opens first, and the list of designs in the project.

use super::super::studio::levels::Levels;
use super::super::studio::waiting;
use super::{Ask, level_title, model, title_of};
use crate::core::thumbs::{self, Thumbs, level_key};
use crate::core::{Cx, Project};
use crate::stage::Stage;
use egui::{Align, Color32, Layout, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use spaces::{Memory, Place, Step};
use ui::icon::{Icon, icon_button, icon_text_button, paint_icon};
use ui::palette;
use ui::theme::{self, Type, height, space};
use ui::widgets::{empty_state, hint, paint_text, progress_bar, row, scroll_body, search_field_id, section_label};

const CARD: egui::Vec2 = vec2(272.0, 72.0);
const WIDEST: f32 = 1140.0;

#[derive(Default)]
pub struct PlacePage {
    thumbs: Thumbs,
    text: String,
    levels: Levels,
    renaming: Option<(u64, String, bool)>,
}

/// One card: a picture, a name and a line or two about it.
struct Card {
    /// The level it has a picture of.
    level: String,
    title: String,
    about: String,
    note: String,
    icon: Icon,
}

impl PlacePage {
    fn card(&mut self, ui: &mut egui::Ui, size: egui::Vec2, c: &Card) -> egui::Response {
        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &c.title));
        if !ui.is_rect_visible(rect) {
            return r;
        }
        let p = palette();
        let fill = if r.hovered() { p.widget_hover } else { p.widget };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
        let pic = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2((size.y - 8.0) * 16.0 / 9.0, size.y - 8.0));
        match self.thumbs.get(ui.ctx(), &level_key(&c.level)) {
            Some(t) => {
                ui.painter().image(t.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => {
                ui.painter().rect_filled(pic, 3.0, p.inset);
                paint_icon(ui.painter(), Rect::from_center_size(pic.center(), vec2(22.0, 22.0)), c.icon, p.text_weak.gamma_multiply(0.7));
            }
        }
        let (x, w) = (pic.right() + 10.0, rect.right() - pic.right() - 18.0);
        paint_text(ui.painter(), pos2(x, rect.top() + 17.0), &c.title, Type::Strong.font(), p.text, w);
        paint_text(ui.painter(), pos2(x, rect.top() + 36.0), &c.about, Type::Caption.font(), p.text, w);
        paint_text(ui.painter(), pos2(x, rect.top() + 54.0), &c.note, Type::Caption.font(), p.text_weak, w);
        if r.has_focus() {
            ui.painter().rect_stroke(rect, theme::RADIUS, Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// Cards in as many columns as fit. Returns the number of the one that was clicked.
    fn cards<T>(&mut self, ui: &mut egui::Ui, list: &[T], mut of: impl FnMut(&T) -> Option<Card>) -> Option<usize> {
        let avail = ui.available_width();
        let cols = ((avail + space::S) / (CARD.x + space::S)).floor().max(1.0);
        let w = ((avail - space::S * (cols - 1.0)) / cols).floor();
        let mut hit = None;
        for (r, items) in list.chunks(cols as usize).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                for (k, t) in items.iter().enumerate() {
                    if of(t).is_some_and(|c| self.card(ui, vec2(w, CARD.y), &c).clicked()) {
                        hit = Some(r * cols as usize + k);
                    }
                }
            });
            ui.add_space(2.0);
        }
        hit
    }

    /// The page to choose a place for a space on.
    pub fn spaces(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) -> Option<Ask> {
        if cx.lib.items.is_none() || cx.lib.places.is_empty() {
            waiting(ui, cx);
            return None;
        }
        let places = cx.lib.places.clone();
        let mut ask = None;
        page(ui, "space-page", |ui| {
            ui.label(Type::Title.text("Build a shared space"));
            ui.add(egui::Label::new(Type::Body.weak("Pick where it should stand. You get the place as it is in the game, with every item the game lets you put there and the points it allows.")).wrap());
            ui.add_space(space::S);
            ui.horizontal_wrapped(|ui| {
                if icon_text_button(ui, Icon::Import, "Load from the game").on_hover_text("Start from what stands in one of your own spaces").clicked() {
                    ask = Some(Ask::Load(None));
                }
                if icon_text_button(ui, Icon::Open, "Open a design file").on_hover_text("One that a friend shared, or one of yours").clicked() {
                    ask = Some(Ask::Import);
                }
                self.pictures(ui, &places, stage);
            });
            let mine: Vec<u64> = cx.session.project.scenes.iter().filter(|s| s.space.is_some()).map(|s| s.id).collect();
            if !mine.is_empty() {
                section_label(ui, "In this project");
                let items = cx.lib.items.clone();
                let hit = self.cards(ui, &mine, |id| {
                    let s = cx.session.project.scene_by_id(*id)?;
                    let sp = s.space.as_ref()?;
                    let used = items.as_ref().map(|i| model::tally(s, sp, i)).map(|t| format!("{} of {} points", t.used, t.limit)).unwrap_or_default();
                    Some(Card { level: sp.place.level.clone(), title: s.name.clone(), about: title_of(cx.lib, &sp.place), note: used, icon: Icon::Cube })
                });
                ask = ask.take().or(hit.map(|i| Ask::Open(mine[i])));
            }
            let parts = [
                (true, true, "Your nests", ""),
                (false, true, "Shrines that are open", "Anyone can build at them; others find your space there."),
                (false, false, "Shrines that wait for an event or a quest", "Build here and share the design. The app does not post to them."),
            ];
            for (nest, open, head, about) in parts {
                let fits = |p: &Place| p.nest == nest && (nest || p.open == open);
                let list: Vec<&Place> = places.iter().filter(|p| fits(p) && cx.lib.level(&p.level).is_some()).collect();
                if list.is_empty() {
                    continue;
                }
                ui.add_space(space::S);
                section_label(ui, head);
                if !about.is_empty() {
                    hint(ui, about);
                    ui.add_space(space::XS);
                }
                let hit = self.cards(ui, &list, |p| {
                    let realm = cx.lib.level(&p.level).map_or("", |l| l.realm);
                    let icon = if p.nest { Icon::Home } else { Icon::World };
                    Some(Card { level: p.level.clone(), title: title_of(cx.lib, p), about: realm.to_owned(), note: format!("{} points", p.points), icon })
                });
                if let Some(i) = hit {
                    let name = title_of(cx.lib, list[i]);
                    ask = Some(Ask::Arrive(model::add_scene(&mut cx.session.project, list[i], &name, &cx.prefs.spaces)));
                }
            }
        });
        ask
    }

    /// Offers pictures of the places that have none, or says how far they are.
    fn pictures(&mut self, ui: &mut egui::Ui, places: &[Place], stage: &mut Stage) {
        if let Some((done, of)) = self.levels.touring() {
            ui.add_space(space::S);
            ui.label(Type::Caption.weak(format!("Picture {} of {of}", (done + 1).min(of))));
            progress_bar(ui, 120.0, Some(done as f32 / of.max(1) as f32));
            if icon_button(ui, Icon::Close, "Stop making pictures").clicked() {
                self.levels.stop_tour(stage);
            }
            return;
        }
        let missing: Vec<String> = places.iter().filter(|p| !thumbs::exists(&level_key(&p.level))).map(|p| p.level.clone()).collect();
        if missing.len() > 2 && icon_text_button(ui, Icon::Image, "Make pictures of the places").on_hover_text("Opens each place behind the scenes and keeps a small picture of it. This takes a few minutes; you can go on working.").clicked() {
            self.levels.start_tour(missing);
        }
    }

    /// The page to choose a level for a memory on.
    pub fn memories(&mut self, ui: &mut egui::Ui, cx: &mut Cx) -> Option<Ask> {
        if cx.lib.levels.is_empty() || cx.lib.world.is_none() {
            waiting(ui, cx);
            return None;
        }
        let mut ask = None;
        let levels = cx.lib.levels.clone();
        page(ui, "memory-page", |ui| {
            ui.label(Type::Title.text("Plan a shared memory"));
            ui.add(egui::Label::new(Type::Body.weak("A shared memory is a short scene that your kid acts out for others to find. Plan it here step by step: where the kid stands, what it does and what it says. Then act it out at a memory shrine in the game.")).wrap());
            ui.add_space(space::S);
            let project = &cx.session.project;
            let here = project.scene();
            ui.horizontal_wrapped(|ui| {
                if here.memory.is_none() && icon_text_button(ui, Icon::Plus, &format!("Use the scene that is open: {}", here.name)).on_hover_text("The memory plays in it, with everything that stands there").clicked() {
                    ask = Some(Ask::Open(0));
                }
                if icon_text_button(ui, Icon::Open, "Open a design file").clicked() {
                    ask = Some(Ask::Import);
                }
            });
            if matches!(ask, Some(Ask::Open(0))) {
                let scene = cx.session.project.scene_mut();
                let at = scene.active_kid().map(|k| (k.at.offset, k.at.yaw_deg)).unwrap_or_default();
                scene.memory = Some(Memory { steps: vec![Step { at: at.0, yaw: at.1, ..Step::default() }], ..Memory::default() });
                ask = Some(Ask::Open(scene.id));
            }
            let mine: Vec<u64> = cx.session.project.scenes.iter().filter(|s| s.memory.is_some()).map(|s| s.id).collect();
            if !mine.is_empty() {
                section_label(ui, "In this project");
                let hit = self.cards(ui, &mine, |id| {
                    let s = cx.session.project.scene_by_id(*id)?;
                    let m = s.memory.as_ref()?;
                    let level = s.level.as_ref().map(|l| l.id.clone()).unwrap_or_default();
                    let about = if level.is_empty() { "Studio".to_owned() } else { level_title(cx.lib, &level) };
                    let note = format!("{}, {:.0} s", super::memories::steps_text(m.steps.len()), m.secs());
                    Some(Card { level, title: s.name.clone(), about, note, icon: Icon::Film })
                });
                ask = ask.take().or(hit.map(|i| Ask::Open(mine[i])));
            }
            ui.add_space(space::S);
            section_label(ui, "In a level");
            let field = ui.scope(|ui| search_field_id(ui, &mut self.text, "Search levels and realms", Some(egui::Id::unique("memory-levels")), ui.available_width().min(360.0))).response.rect;
            // The page is as dark as a field, so the field needs an edge.
            ui.painter().rect_stroke(field, theme::RADIUS, Stroke::new(1.0, palette().hairline), egui::StrokeKind::Outside);
            ui.add_space(space::XS);
            let q = self.text.trim().to_lowercase();
            let list: Vec<_> = levels.iter().filter(|l| q.is_empty() || l.title.to_lowercase().contains(&q) || l.realm.to_lowercase().contains(&q) || l.id.to_lowercase().contains(&q)).collect();
            if list.is_empty() {
                hint(ui, "No level by that name.");
            }
            if let Some(i) = self.cards(ui, &list, |l| Some(Card { level: l.id.clone(), title: l.title.clone(), about: l.realm.to_owned(), note: l.id.clone(), icon: Icon::World })) {
                ask = Some(Ask::Open(add_memory(&mut cx.session.project, list[i].id.clone(), &format!("Memory in {}", list[i].title))));
            }
        });
        ask
    }

    /// The designs of this project, for the Designs panel.
    pub(super) fn designs(&mut self, ui: &mut egui::Ui, cx: &mut Cx, ask: &mut Option<Ask>) {
        let Some(items) = cx.lib.items.clone() else {
            waiting(ui, cx);
            return;
        };
        let list: Vec<(u64, String, String)> = cx
            .session
            .project
            .scenes
            .iter()
            .filter_map(|s| {
                let sp = s.space.as_ref()?;
                let t = model::tally(s, sp, &items);
                Some((s.id, s.name.clone(), format!("{}, {} of {} points", title_of(cx.lib, &sp.place), t.used, t.limit)))
            })
            .collect();
        self.scenes(ui, cx, &list, ask, "New space");
    }

    /// A list of scenes with their names, a line about each, and what can be done with them.
    pub(super) fn scenes(&mut self, ui: &mut egui::Ui, cx: &mut Cx, list: &[(u64, String, String)], ask: &mut Option<Ask>, new: &str) {
        egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 8, top: 6, bottom: 2 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                if icon_text_button(ui, Icon::Plus, new).clicked() {
                    *ask = Some(Ask::New);
                }
                if icon_button(ui, Icon::Open, "Open a design file").clicked() {
                    *ask = Some(Ask::Import);
                }
            });
        });
        if list.is_empty() {
            empty_state(ui, Icon::Cube, "None yet", "What you make is kept in the project and can be shared as a file.", None);
            return;
        }
        let open = cx.session.project.open;
        scroll_body(ui, "designs", |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (id, name, about) in list {
                if let Some((at, text, fresh)) = &mut self.renaming
                    && at == id
                {
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
                    if std::mem::take(fresh) {
                        r.request_focus();
                    }
                    if r.lost_focus() {
                        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && !text.trim().is_empty()
                            && let Some(s) = cx.session.project.scenes.iter_mut().find(|s| s.id == *id)
                        {
                            s.name = text.trim().to_owned();
                        }
                        self.renaming = None;
                    }
                    continue;
                }
                let (rect, r) = row(ui, *id == open, 42.0);
                let p = palette();
                let more = Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(height::CONTROL, height::CONTROL));
                let w = more.left() - rect.left() - space::M;
                paint_text(ui.painter(), pos2(rect.left() + space::S, rect.top() + 13.0), name, Type::Body.font(), p.text, w);
                paint_text(ui.painter(), pos2(rect.left() + space::S, rect.top() + 30.0), about, Type::Caption.font(), p.text_weak, w);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, *id == open, name));
                if r.clicked() && *id != open {
                    *ask = Some(Ask::Open(*id));
                }
                if r.double_clicked() {
                    self.renaming = Some((*id, name.clone(), true));
                }
                let mut c = ui.new_child(UiBuilder::new().id_salt(("more", *id)).max_rect(more).layout(Layout::left_to_right(Align::Center)));
                let button = icon_button(&mut c, Icon::More, "Rename, copy, share, delete");
                let mut menu = |ui: &mut egui::Ui| {
                    if ui.button("Rename").clicked() {
                        self.renaming = Some((*id, name.clone(), true));
                        ui.close();
                    }
                    if ui.button("Duplicate").clicked() {
                        if let Some(new) = duplicate(&mut cx.session.project, *id) {
                            *ask = Some(Ask::Open(new));
                        }
                        ui.close();
                    }
                    if ui.button("Share as a file…").clicked() {
                        *ask = Some(Ask::Export(*id));
                        ui.close();
                    }
                    ui.separator();
                    let last = cx.session.project.scenes.len() < 2;
                    if ui.add_enabled(!last, egui::Button::new("Delete")).on_disabled_hover_text("A project needs one scene").clicked() {
                        delete(&mut cx.session.project, *id);
                        ui.close();
                    }
                };
                egui::Popup::menu(&button).show(&mut menu);
                r.context_menu(menu);
            }
        });
    }

    /// Goes on making pictures, and keeps one of a place that was just opened. A place that
    /// somebody furnished makes no picture of the place.
    pub fn watch(&mut self, cx: &mut Cx, stage: &mut Stage) {
        if cx.session.project.scene().props.is_empty() {
            self.levels.watch(cx, stage);
        } else {
            self.levels.tour(cx, stage);
        }
    }
}

/// The scrolling page in the middle of the section.
fn page(ui: &mut egui::Ui, salt: &str, add: impl FnOnce(&mut egui::Ui)) {
    let area = ui.max_rect();
    let width = (area.width() - 2.0 * space::XL).min(WIDEST);
    egui::ScrollArea::vertical().id_salt(salt).auto_shrink(false).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.add_space(((area.width() - width) * 0.5).round());
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(space::XL);
                add(ui);
                ui.add_space(space::XL);
            });
        });
    });
}

/// A scene with a memory of one step in a level. The kid steps onto its ground by itself.
pub fn add_memory(project: &mut Project, level: String, name: &str) -> u64 {
    let id = project.new_id();
    let mut kid = project.new_kid("Kid 1");
    if let Some(k) = project.kid() {
        kid.outfit = k.outfit.clone();
        (kid.height, kid.chibi) = (k.height, k.chibi);
    }
    project.scenes.push(crate::core::Scene {
        id,
        name: model::free_name(project, name),
        active: kid.id,
        kids: vec![kid],
        level: (!level.is_empty()).then(|| crate::core::project::LevelRef::new(level)),
        pedestal: false,
        memory: Some(Memory { steps: vec![Step::default()], ..Memory::default() }),
        ..Default::default()
    });
    project.open = id;
    id
}

fn duplicate(project: &mut Project, id: u64) -> Option<u64> {
    let mut s = project.scene_by_id(id)?.clone();
    s.name = model::free_name(project, &s.name);
    s.id = project.new_id();
    for k in 0..s.kids.len() {
        let new = project.new_id();
        if s.active == s.kids[k].id {
            s.active = new;
        }
        s.kids[k].id = new;
    }
    let new = s.id;
    project.scenes.push(s);
    Some(new)
}

fn delete(project: &mut Project, id: u64) {
    if project.scenes.len() < 2 {
        return;
    }
    let next = project.scenes.iter().find(|s| s.id != id && s.space.is_some()).or(project.scenes.iter().find(|s| s.id != id)).map(|s| s.id);
    project.scenes.retain(|s| s.id != id);
    if project.open == id {
        project.open = next.unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn designs_are_copied_with_ids_of_their_own_and_deleted() {
        let mut p = Project::starter();
        let id = add_memory(&mut p, "Dawn".into(), "One");
        let copy = duplicate(&mut p, id).unwrap();
        let mut ids: Vec<u64> = p.scenes.iter().flat_map(|s| s.kids.iter().map(|k| k.id).chain([s.id])).collect();
        ids.sort();
        ids.dedup();
        assert_eq!((ids.len(), p.scene_by_id(copy).unwrap().name.as_str()), (6, "One 2"));
        for id in [id, copy, 1] {
            delete(&mut p, id);
            assert!(p.scene_by_id(p.open).is_some());
        }
        assert_eq!(p.scenes.len(), 1, "the last scene stays");
    }
}
