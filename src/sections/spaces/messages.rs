//! Writing messages: a list of them, the one that is open, and the questions the game asks.

use super::transfer::Transfer;
use super::{files::Files, level_title};
use crate::core::{Cx, Library, Prefs};
use crate::sections::{load_dock, store_dock};
use egui::{Align, Layout, Rect, UiBuilder, pos2, vec2};
use serde::{Deserialize, Serialize};
use spaces::message::{About, length};
use spaces::{Message, Paper};
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack, panels_menu};
use ui::icon::{Icon, icon_button, icon_text_button, primary_button};
use ui::palette;
use ui::theme::{self, Type, height, space};
use ui::widgets::{empty_state, fold, hint, paint_text, property_with, row, scroll_body, search_field_id};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum W {
    Messages,
    Questions,
}

impl Panel for W {
    const ALL: &'static [W] = &[W::Messages, W::Questions];

    fn title(self) -> &'static str {
        match self {
            W::Messages => "Messages",
            W::Questions => "Questions",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            W::Messages => "What you wrote in this project",
            W::Questions => "What the game asks at its shrines, to start from",
        }
    }
}

const DOCK: &str = "messages-1";
const WIDEST: f32 = 620.0;

fn layout() -> DockLayout<W> {
    DockLayout {
        left: Side::new(300.0, [Stack::new([W::Messages])]),
        right: Side::new(316.0, [Stack::new([W::Questions])]),
        bottom: Side { collapsed: true, ..Side::new(132.0, []) },
        floats: Vec::new(),
    }
}

pub struct Messages {
    dock: Dock<W>,
    open: u64,
    question: String,
    levels: String,
    /// Put the cursor into the text.
    focus: bool,
}

impl Messages {
    pub fn new(prefs: &Prefs) -> Self {
        Self { dock: load_dock(prefs, DOCK, layout()), open: 0, question: String::new(), levels: String::new(), focus: false }
    }

    pub fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, DOCK, &mut self.dock);
    }

    pub fn view_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Panels", |ui| panels_menu(ui, &mut self.dock, |w| if w == W::Messages { Edge::Left } else { Edge::Right }));
        if ui.button("Put panels back").on_hover_text("The arrangement this section came with").clicked() {
            self.dock = Dock::new(layout());
            self.dock.mark_changed();
        }
    }

    /// Adds a message and opens it.
    pub fn add(&mut self, cx: &mut Cx, m: Message) {
        let project = &mut cx.session.project;
        let id = project.new_id();
        project.messages.push(Message { id, ..m });
        self.open = id;
        self.focus = true;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, transfer: &mut Transfer) {
        let all = &cx.session.project.messages;
        if !all.iter().any(|m| m.id == self.open) {
            self.open = all.last().map_or(0, |m| m.id);
        }
        let area = ui.max_rect();
        let mut dock = std::mem::replace(&mut self.dock, Dock::new(layout()));
        let mut draw = |ui: &mut egui::Ui, w: W, cx: &mut Cx| match w {
            W::Messages => self.list(ui, cx, transfer),
            W::Questions => self.questions(ui, cx),
        };
        let centre = dock.show(ui, area, &mut |ui, w| draw(ui, w, cx));
        dock.show_floats(ui, area, &mut |ui, w| draw(ui, w, cx));
        self.dock = dock;
        ui.painter().rect_filled(centre, 0.0, palette().window);
        let mut c = ui.new_child(UiBuilder::new().id_salt("message").max_rect(centre));
        c.set_clip_rect(centre);
        self.editor(&mut c, cx, centre);
    }

    fn list(&mut self, ui: &mut egui::Ui, cx: &mut Cx, transfer: &mut Transfer) {
        egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 8, top: 6, bottom: 2 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                if icon_text_button(ui, Icon::Plus, "New message").clicked() {
                    self.add(cx, Message::default());
                }
                if icon_button(ui, Icon::Import, "Read the boats you left in a level of the game").clicked() {
                    transfer.ask_notes();
                }
            });
        });
        if cx.session.project.messages.is_empty() {
            empty_state(ui, Icon::Text, "Nothing written yet", "Messages are kept in the project until you put them up in the game.", None);
            return;
        }
        let mut gone = None;
        scroll_body(ui, "messages", |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for m in &cx.session.project.messages {
                let (rect, r) = row(ui, m.id == self.open, 42.0);
                let p = palette();
                let more = Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(height::CONTROL, height::CONTROL));
                let w = more.left() - rect.left() - space::M;
                let at = if m.level.is_empty() { "No place chosen".to_owned() } else { level_title(cx.lib, &m.level) };
                paint_text(ui.painter(), pos2(rect.left() + space::S, rect.top() + 13.0), &m.title(), Type::Body.font(), p.text, w);
                paint_text(ui.painter(), pos2(rect.left() + space::S, rect.top() + 30.0), &format!("{}, {at}", m.paper.label()), Type::Caption.font(), p.text_weak, w);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, m.id == self.open, m.title()));
                if r.clicked() {
                    self.open = m.id;
                }
                let mut c = ui.new_child(UiBuilder::new().id_salt(("gone", m.id)).max_rect(more).layout(Layout::left_to_right(Align::Center)));
                if icon_button(&mut c, Icon::Trash, "Delete this message").clicked() {
                    gone = Some(m.id);
                }
            }
        });
        if let Some(id) = gone {
            cx.session.project.messages.retain(|m| m.id != id);
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        let Some(at) = cx.session.project.messages.iter().position(|m| m.id == self.open) else {
            let body = "Write to whoever finds it: a boat on the water, a candle at a message shrine, a lantern at an event.";
            if empty_state(ui, Icon::Text, "Write a message", body, Some("New message")) {
                self.add(cx, Message::default());
            }
            return;
        };
        let mut m = cx.session.project.messages[at].clone();
        let width = (area.width() - 2.0 * space::XL).min(WIDEST);
        egui::ScrollArea::vertical().id_salt("writing").auto_shrink(false).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(((area.width() - width) * 0.5).round());
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(space::XL);
                    self.write(ui, cx, &mut m);
                    ui.add_space(space::XL);
                });
            });
        });
        if let Some(to) = cx.session.project.messages.iter_mut().find(|x| x.id == m.id)
            && *to != m
        {
            *to = m;
        }
    }

    fn write(&mut self, ui: &mut egui::Ui, cx: &mut Cx, m: &mut Message) {
        let p = palette();
        property_with(ui, "Sent as", |ui| {
            egui::ComboBox::from_id_salt("paper").width(200.0).selected_text(m.paper.label()).show_ui(ui, |ui| {
                for k in Paper::ALL {
                    ui.selectable_value(&mut m.paper, k, k.label());
                }
            });
        });
        property_with(ui, "Place", |ui| level_box(ui, cx.lib, "message-level", &mut self.levels, &mut m.level, "No place chosen", 200.0));
        hint(ui, m.paper.place());
        ui.add_space(space::M);
        egui::Frame::new().fill(p.region).stroke(egui::Stroke::new(1.0, p.hairline)).corner_radius(theme::RADIUS * 2).inner_margin(18.0).show(ui, |ui| {
            if !m.prompt.is_empty() {
                ui.horizontal_top(|ui| {
                    let w = ui.available_width() - height::CONTROL - space::S;
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.add(egui::Label::new(Type::Strong.text(&m.prompt)).wrap());
                    });
                    if icon_button(ui, Icon::Close, "Write without the question").clicked() {
                        m.prompt.clear();
                    }
                });
                ui.add_space(space::S);
            }
            let font = egui::FontId::new(Type::Title.font().size, egui::FontFamily::Proportional);
            let edit = egui::TextEdit::multiline(&mut m.text).font(font).frame(egui::Frame::NONE).desired_rows(6).desired_width(f32::INFINITY).char_limit(4000).hint_text("Write something");
            let r = ui.add(edit);
            if std::mem::take(&mut self.focus) {
                r.request_focus();
            }
        });
        ui.add_space(space::XS);
        let l = length(&m.text);
        let s = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        ui.horizontal(|ui| {
            ui.label(Type::Body.weak(format!("{}, {}, {}", s(l.letters, "character"), s(l.words, "word"), s(l.lines, "line"))));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let any = l.letters > 0;
                if ui.add_enabled_ui(any, |ui| primary_button(ui, Icon::Copy, "Copy text")).inner.on_hover_text("Then paste it into the game's message window").clicked() {
                    ui.ctx().copy_text(m.text.trim().to_owned());
                    cx.notes.info("Copied the message");
                }
            });
        });
        ui.add_space(space::S);
        hint(ui, "The game shortens messages that are too long. Where it draws the line is not in its files, so this app cannot warn you: look at the text once more in the game before you light it.");
        ui.add_space(space::S);
        fold(ui, "How it gets into the game", false, |ui| {
            ui.add(egui::Label::new("Copy the text, use the message spell or a message shrine in the game, and paste it there. A message stays for 14 days.").wrap());
            ui.add_space(space::XS);
            hint(ui, "The app does not send messages itself. Each one uses up a spell or candles, which the app never touches, and nobody has written down how the game asks for one.");
        });
    }

    fn questions(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        if cx.lib.prompts.is_empty() {
            super::super::studio::waiting(ui, cx);
            return;
        }
        let prompts = cx.lib.prompts.clone();
        super::tiles::margin(ui, |ui| {
            search_field_id(ui, &mut self.question, "Search questions", Some(egui::Id::unique("question-search")), ui.available_width());
            ui.add_space(space::XS);
            hint(ui, "The game asks these at its message shrines. Click one to answer it.");
        });
        let q = self.question.trim().to_lowercase();
        let mut picked = None;
        scroll_body(ui, "questions", |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let now = cx.session.project.messages.iter().find(|m| m.id == self.open).map(|m| m.prompt.as_str());
            for t in prompts.iter().filter(|p| p.about == About::Message && (q.is_empty() || p.text.to_lowercase().contains(&q))) {
                let p = palette();
                let g = ui.painter().layout(t.text.clone(), Type::Body.font(), p.text, ui.available_width() - 16.0);
                let (rect, r) = row(ui, now == Some(t.text.as_str()), g.size().y + 10.0);
                ui.painter().galley(rect.min + vec2(8.0, 5.0), g, p.text);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &t.text));
                if r.clicked() {
                    picked = Some(t.text.clone());
                }
            }
        });
        let Some(prompt) = picked else { return };
        match cx.session.project.messages.iter_mut().find(|m| m.id == self.open) {
            Some(m) => m.prompt = prompt,
            None => self.add(cx, Message { prompt, paper: Paper::Candle, ..Message::default() }),
        }
        self.focus = true;
    }

    /// Saves the open message as a file.
    pub fn export(&mut self, cx: &mut Cx, files: &mut Files) {
        match cx.session.project.messages.iter().find(|m| m.id == self.open).cloned() {
            Some(m) => files.message(cx, &m, &m.title()),
            None => cx.notes.info("Write a message first"),
        }
    }

    pub fn is_open(&self, cx: &Cx) -> bool {
        cx.session.project.messages.iter().any(|m| m.id == self.open)
    }

    /// Takes messages from the game, leaving out those already here. Returns how many are new.
    pub fn take(&mut self, cx: &mut Cx, level: &str, found: Vec<::account::Note>) -> usize {
        let project = &mut cx.session.project;
        let mut new = 0;
        for n in found {
            if project.messages.iter().any(|m| m.text == n.text && m.level == level) {
                continue;
            }
            let id = project.new_id();
            project.messages.push(Message { id, paper: Paper::Boat, text: n.text, level: level.into(), prompt: n.prompt });
            self.open = id;
            new += 1;
        }
        new
    }
}

/// A box to choose a level from, with a search. `level` is its folder name, or empty.
pub(super) fn level_box(ui: &mut egui::Ui, lib: &Library, salt: &str, text: &mut String, level: &mut String, none: &str, width: f32) {
    let now = if level.is_empty() { none.to_owned() } else { level_title(lib, level) };
    let r = egui::ComboBox::from_id_salt(salt).width(width).height(340.0).selected_text(now).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
        ui.set_min_width(width.max(260.0));
        search_field_id(ui, text, "Search levels", Some(egui::Id::unique((salt, "search"))), ui.available_width());
        ui.add_space(space::XS);
        let q = text.trim().to_lowercase();
        let mut picked = false;
        if q.is_empty() {
            picked |= ui.selectable_value(level, String::new(), none).clicked();
        }
        for l in lib.levels.iter().filter(|l| q.is_empty() || l.title.to_lowercase().contains(&q) || l.realm.to_lowercase().contains(&q)) {
            let r = ui.selectable_label(*level == l.id, &l.title).on_hover_text(format!("{}, {}", l.realm, l.id));
            if r.clicked() {
                *level = l.id.clone();
                picked = true;
            }
        }
        if picked {
            ui.close();
        }
    });
    if r.inner.is_none() {
        text.clear();
    }
}
