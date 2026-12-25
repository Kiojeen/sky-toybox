//! The window for the user id and session. What is typed here goes nowhere but into a request to
//! the game's own service, and is gone when it is forgotten or the app closes.

use super::level_title;
use crate::core::{Cx, Job, jobs};
use ::account::{Service, Session, find, session::wipe};
use egui::{Align, Layout};
use ui::icon::{Icon, icon_button, icon_toggle, primary_button};
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, fold, hint, progress_bar, section_label, status_box};

#[derive(Default)]
pub struct Account {
    pub open: bool,
    /// In use until the user forgets it.
    pub session: Option<Session>,
    user: String,
    token: String,
    show_user: bool,
    finding: Option<Job<Option<String>>>,
    checking: Option<Job<String>>,
    said: Option<(StatusKind, String)>,
}

pub(super) fn user_id() -> egui::Id {
    egui::Id::unique("account-user")
}

pub(super) fn token_id() -> egui::Id {
    egui::Id::unique("account-session")
}

impl Account {
    /// Wipes the fields, and what the text boxes remember for undo.
    fn clear(&mut self, ctx: &egui::Context) {
        wipe(&mut self.user);
        wipe(&mut self.token);
        for id in [user_id(), token_id()] {
            egui::text_edit::TextEditState::default().store(ctx, id);
        }
    }

    fn forget(&mut self, ctx: &egui::Context) {
        self.clear(ctx);
        (self.session, self.checking) = (None, None);
        self.said = Some((StatusKind::Info, "Forgotten. The app no longer holds them.".into()));
    }

    fn work(&mut self) {
        if let Some(found) = jobs::take(&mut self.finding) {
            self.said = Some(match found {
                Ok(Some(id)) => {
                    wipe(&mut self.user);
                    self.user = id;
                    (StatusKind::Success, "Found your user id. The session is not in the game's files, so that one has to be pasted.".into())
                }
                _ => (StatusKind::Info, "The game has not left a user id on this computer. Paste it instead.".into()),
            });
        }
        if let Some(done) = jobs::take(&mut self.checking) {
            self.said = Some(match done {
                Ok(text) => (StatusKind::Success, text),
                Err(e) => (StatusKind::Error, e.to_string()),
            });
        }
    }

    /// Asks the game for the user's own nest, which changes nothing and needs a good session.
    fn check(&mut self, cx: &mut Cx, service: &Service) {
        let Some(s) = self.session.clone() else { return };
        let Some(nest) = cx.lib.places.iter().find(|p| p.nest).cloned() else { return };
        let (title, service) = (level_title(cx.lib, &nest.level), service.clone());
        self.said = None;
        self.checking = Some(Job::start(cx.jobs, cx.ctx, "Checking the session", move |_| {
            let found = service.load_space(&s, &nest.level, &nest.stage)?;
            Ok(match found {
                Some(l) => format!("The game accepts it. {title} holds {} items.", l.props.len()),
                None => format!("The game answered. It has no layout of yours for {title} yet."),
            })
        }));
    }

    pub fn show(&mut self, cx: &mut Cx, service: &Service) {
        self.work();
        if !self.open {
            return;
        }
        let mut close = false;
        let busy = self.checking.is_some();
        let m = ui::form::dialog(cx.ctx, "account", 500.0, |ui| {
            ui.set_max_height((ui.ctx().content_rect().height() - 140.0).max(240.0));
            ui.horizontal(|ui| {
                ui.label(Type::Title.text("Account"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = icon_button(ui, Icon::Close, "Close  Esc").clicked());
            });
            ui.add_space(space::XS);
            egui::ScrollArea::vertical().id_salt("account").show(ui, |ui| {
                ui.add(egui::Label::new("Loading from the game and posting to it need to know who you are. Everything else works without this.").wrap());
                ui.add_space(space::S);
                if self.session.is_some() { self.signed_in(ui, cx, service) } else { self.form(ui, cx, service) }
                if busy {
                    ui.add_space(space::S);
                    ui.horizontal(|ui| {
                        progress_bar(ui, 120.0, None);
                        ui.label(Type::Body.weak("Asking the game"));
                    });
                } else if let Some((kind, text)) = &self.said {
                    ui.add_space(space::S);
                    status_box(ui, *kind, text);
                }
                ui.add_space(space::S);
                about(ui);
            });
        });
        if close || m.should_close() {
            self.open = false;
            self.said = None;
            self.show_user = false;
            self.clear(cx.ctx);
        }
    }

    fn signed_in(&mut self, ui: &mut egui::Ui, cx: &mut Cx, service: &Service) {
        let Some(ending) = self.session.as_ref().map(|s| s.ending().to_owned()) else { return };
        section_label(ui, "In use");
        ui.horizontal(|ui| {
            ui.label(format!("The account whose user id ends in {ending}"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Forget it").on_hover_text("Wipes the user id and the session from the app").clicked() {
                    self.forget(ui.ctx());
                    return;
                }
                let ready = self.checking.is_none() && !cx.lib.places.is_empty();
                if ui.add_enabled(ready, egui::Button::new("Check again")).clicked() {
                    self.check(cx, service);
                }
            });
        });
    }

    fn form(&mut self, ui: &mut egui::Ui, cx: &mut Cx, service: &Service) {
        section_label(ui, "User id");
        hint(ui, "The number of your account: 36 letters and digits in five groups.");
        ui.horizontal(|ui| {
            let find = "From the game's files";
            let w = ui.available_width() - if phone::HERE { 36.0 } else { 190.0 };
            ui.add(egui::TextEdit::singleline(&mut self.user).id(user_id()).password(!self.show_user).desired_width(w).hint_text("Paste your user id"));
            if icon_toggle(ui, self.show_user, if self.show_user { Icon::Eye } else { Icon::EyeClosed }, "Show the user id").clicked() {
                self.show_user = !self.show_user;
            }
            let tip = "Looks once into the settings file the game keeps in your own profile. It holds the user id, not the session.";
            // The computer game keeps that file; another app's files are out of reach on a phone.
            if !phone::HERE && ui.add_enabled(self.finding.is_none(), egui::Button::new(find)).on_hover_text(tip).clicked() {
                self.said = None;
                self.finding = Some(Job::start(cx.jobs, cx.ctx, "Looking for the user id", |_| Ok(find::user_id())));
            }
        });
        section_label(ui, "Session");
        hint(ui, "The pass the game gets each time it signs in. It stops working after a while, and then a new one is needed. The game keeps it out of its files, so the app cannot fetch it for you.");
        ui.add(egui::TextEdit::singleline(&mut self.token).id(token_id()).password(true).desired_width(f32::INFINITY).hint_text("Paste your session"));
        ui.add_space(space::S);
        status_box(ui, StatusKind::Warning, "A session is as good as a password. Whoever has it can use your account, so never send it to anyone and never paste it into a website or a chat.");
        ui.add_space(space::M);
        let ready = cx.lib.places.iter().any(|p| p.nest);
        ui.horizontal(|ui| {
            let go = ui.add_enabled_ui(ready && self.checking.is_none(), |ui| primary_button(ui, Icon::Check, "Use and check")).inner;
            if go.on_hover_text("Asks the game for the layout of your own nest. Nothing is changed.").clicked() {
                match Session::new(&self.user, &self.token) {
                    Ok(s) => {
                        self.session = Some(s);
                        self.clear(ui.ctx());
                        self.check(cx, service);
                    }
                    Err(e) => self.said = Some((StatusKind::Error, e.to_string())),
                }
            }
            if !ready {
                hint(ui, if cx.lib.root.is_some() { "Reading the game first" } else { "Needs the game's folder, see Preferences" });
            }
        });
    }

    /// The session turned out to be over: opens the window with empty fields for a new one.
    pub fn renew(&mut self, ctx: &egui::Context, why: &str) {
        self.forget(ctx);
        self.said = Some((StatusKind::Error, why.to_owned()));
        self.open = true;
    }
}

fn about(ui: &mut egui::Ui) {
    fold(ui, "What the app does with them", true, |ui| {
        for t in [
            "Both stay in memory only, until you forget them or close the app. They are never written to a file, a project or a log.",
            "They go to the game's own service and nowhere else, over a checked connection, and only when you ask the app to check, load, compare or post.",
            "They are used for your own spaces and your own messages. The app never asks for candles, hearts, purchases, friends or anybody else's things.",
        ] {
            ui.horizontal_top(|ui| {
                ui.label("\u{2022}");
                ui.add(egui::Label::new(t).wrap());
            });
        }
        ui.add_space(space::XS);
        hint(ui, "This part was built from what players have written down about the service and tried against a stand-in. It is not tested against the live game yet.");
    });
}
