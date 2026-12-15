//! Loading from the game and posting to it: what is asked, what is shown before anything is
//! sent, and the copies kept of what was there.

use super::account::Account;
use super::messages::{Messages, level_box};
use super::prefs::{Mode, key};
use super::{fit, model, origin_of, title_of};
use crate::core::project::Space;
use crate::core::{Cx, DIRS, Job, Scene, jobs};
use crate::stage::Stage;
use ::account::{Fault, Note, Pool, Service, Session};
use anyhow::{Context, Result};
use egui::{Align, Layout as Arrange, Modal, Rect, pos2, vec2};
use spaces::compare::{Changes, changes};
use spaces::{Items, Layout, Place};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use ui::icon::{Icon, icon_button, paint_icon, primary_button};
use ui::palette;
use ui::theme::{Type, height, space};
use ui::widgets::{StatusKind, dialog_frame, fold, hint, paint_text, progress_bar, property_with, row, section_label, status_box, text_row};

/// Between two posts, so that a nervous finger is not a flood.
const PAUSE: Duration = Duration::from_secs(60);
/// How long a look at what the game has is good for.
const FRESH: Duration = Duration::from_secs(120);
/// Copies kept of each place.
const COPIES: usize = 30;

pub struct Transfer {
    pub(super) service: Service,
    /// Where copies of what the game had are kept.
    pub(super) folder: PathBuf,
    dialog: Option<Dialog>,
    pub(super) posted: Option<Instant>,
    arrived: Option<u64>,
    /// The level whose boats were read last.
    pub(super) level: String,
    levels: String,
}

impl Default for Transfer {
    fn default() -> Self {
        Self { service: Service::live(), folder: DIRS.data_dir().join("spaces"), dialog: None, posted: None, arrived: None, level: String::new(), levels: String::new() }
    }
}

enum Dialog {
    Load(Load),
    Post(Box<Post>),
    Notes(Notes),
}

#[derive(Default)]
struct Load {
    place: Option<Place>,
    job: Option<Job<Option<Layout>>>,
    said: Option<Said>,
}

#[derive(Default)]
struct Notes {
    job: Option<Job<Vec<Note>>>,
    said: Option<Said>,
}

/// What a post puts into the game.
enum Source {
    Scene(u64),
    /// A copy of what the game had before.
    Copy(Layout, SystemTime),
}

struct Post {
    place: Place,
    from: Source,
    /// What the game has there, and when that was read.
    now: Option<(Instant, Layout)>,
    looking: Option<Job<Option<Layout>>>,
    sending: Option<Job<Sent>>,
    sent: Option<Sent>,
    said: Option<Said>,
    folder: PathBuf,
    copies: Vec<(SystemTime, PathBuf)>,
}

/// What became of a post that the service said yes to.
struct Sent {
    /// How what the game gives back differs from what was sent; `None` when it could not be read.
    differs: Option<Changes>,
    before: Layout,
}

/// What went wrong or is worth saying, and whether a new session would help.
struct Said {
    kind: StatusKind,
    text: String,
    account: bool,
}

impl Said {
    fn fault(e: &anyhow::Error) -> Self {
        let over = matches!(e.downcast_ref::<Fault>(), Some(Fault::Session));
        Self { kind: StatusKind::Error, text: e.to_string(), account: over }
    }

    fn tell(text: impl Into<String>) -> Self {
        Self { kind: StatusKind::Info, text: text.into(), account: false }
    }

    fn show(&self, ui: &mut egui::Ui, account: &mut Account) {
        ui.add_space(space::S);
        status_box(ui, self.kind, &self.text);
        if self.account {
            ui.add_space(space::XS);
            if ui.button("Paste a new session").clicked() {
                account.renew(ui.ctx(), &self.text);
            }
        }
    }
}

fn items_text(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

// ---- copies of what was there ----

/// Copies of a place, newest first.
fn copies(dir: &Path, place: &Place) -> Vec<(SystemTime, PathBuf)> {
    let begins = format!("{}-", key(place));
    let of = |e: std::fs::DirEntry| {
        let name = e.file_name().into_string().ok()?;
        let secs: u64 = name.strip_prefix(&begins)?.strip_suffix(".json")?.parse().ok()?;
        Some((SystemTime::UNIX_EPOCH + Duration::from_secs(secs), e.path()))
    };
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(of).collect();
    v.sort_by(|a, b| b.cmp(a));
    v
}

/// Keeps `l`, the layout the game had. The file holds items and places and nothing of the account.
fn keep(dir: &Path, place: &Place, l: &Layout) -> Result<PathBuf> {
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
    let to = dir.join(format!("{}-{secs}.json", key(place)));
    data::paths::save_json(&to, &l.to_json()).context("What is there now could not be saved, so nothing was sent")?;
    for (_, old) in copies(dir, place).into_iter().skip(COPIES) {
        let _ = std::fs::remove_file(old);
    }
    Ok(to)
}

fn read_copy(path: &Path) -> Result<Layout> {
    let size = std::fs::metadata(path)?.len();
    anyhow::ensure!(size <= spaces::layout::MAX_BYTES as u64, "the copy is too large");
    Layout::parse(&std::fs::read_to_string(path)?)?.context("the copy is empty")
}

/// Keeps a copy, sends, and reads back what the game has now.
fn send(service: &Service, s: &Session, dir: &Path, place: &Place, before: Layout, after: &Layout) -> Result<Sent> {
    keep(dir, place, &before)?;
    if let Err(e) = service.save_space(s, after) {
        // These leave open whether the game took it.
        let unsure = matches!(e, Fault::Slow | Fault::Offline | Fault::Odd(_) | Fault::Server(_));
        return Err(if unsure { anyhow::Error::new(e).context("It is not certain whether the layout arrived. Compare with the game again to see.") } else { e.into() });
    }
    let differs = match service.load_space(s, &place.level, &place.stage) {
        Ok(Some(l)) => Some(changes(after, &l)),
        _ => None,
    };
    Ok(Sent { differs, before })
}

// ---- what a design needs before it can be posted ----

/// A shrine that waits for an event or a quest. The app leaves those alone.
fn closed(p: &Place) -> bool {
    !p.nest && !p.open
}

/// Items of a design that are neither marked as the user's nor lent by the place: title and
/// name in the game.
fn unmarked(scene: &Scene, place: &Place, items: &Items, cx: &Cx) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for p in scene.props.iter().filter_map(|p| p.item.as_ref()) {
        let Some(i) = items.get(&p.name) else { continue };
        let lent = place.lends.contains(&i.def) || i.is_free_in(&place.level);
        if !lent && !cx.prefs.spaces.mine.contains(&i.id) && !out.iter().any(|(_, id)| *id == i.id) {
            out.push((i.title.clone(), i.id.clone()));
        }
    }
    out.sort();
    out
}

/// One thing that has to be in order, with a mark.
fn need(ui: &mut egui::Ui, fine: bool, text: &str, button: Option<&str>) -> bool {
    let p = palette();
    let mut hit = false;
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 20.0), egui::Sense::hover());
        let (icon, ink) = if fine { (Icon::Check, StatusKind::Success) } else { (Icon::Warning, StatusKind::Warning) };
        paint_icon(ui.painter(), Rect::from_center_size(r.center(), vec2(14.0, 14.0)), icon, ink.color(p));
        let w = ui.available_width() - if button.is_some() { 150.0 } else { 0.0 };
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.add(egui::Label::new(text).wrap());
        });
        if let Some(b) = button {
            ui.with_layout(Arrange::right_to_left(Align::Min), |ui| hit = ui.button(b).clicked());
        }
    });
    hit
}

/// What would change, in lines like "Adds 2 x Chair".
fn list_changes(ui: &mut egui::Ui, c: &Changes, items: Option<&Items>) {
    let name = |id: &String| items.and_then(|i| i.get(id)).map_or_else(|| id.clone(), |i| i.title.clone());
    let p = palette();
    let parts = [("Adds", &c.added, StatusKind::Success), ("Removes", &c.removed, StatusKind::Error), ("Moves", &c.moved, StatusKind::Info)];
    egui::ScrollArea::vertical().id_salt("changes").max_height(180.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for (word, of, kind) in parts {
            for (id, n) in of {
                let (rect, _) = row(ui, false, height::CONTROL);
                ui.painter().text(pos2(rect.left() + space::S, rect.center().y), egui::Align2::LEFT_CENTER, word, Type::Body.font(), kind.color(p));
                paint_text(ui.painter(), pos2(rect.left() + 76.0, rect.center().y), &name(id), Type::Body.font(), p.text, rect.width() - 130.0);
                ui.painter().text(pos2(rect.right() - space::S, rect.center().y), egui::Align2::RIGHT_CENTER, format!("{n}\u{d7}"), Type::Body.font(), p.text_weak);
            }
        }
    });
    if c.kept > 0 {
        hint(ui, format!("{} stay as they are.", items_text(c.kept)));
    }
}

fn head(ui: &mut egui::Ui, title: &str, busy: bool) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(Type::Title.text(title));
        ui.with_layout(Arrange::right_to_left(Align::Center), |ui| {
            close = ui.add_enabled_ui(!busy, |ui| icon_button(ui, Icon::Close, "Close  Esc")).inner.clicked();
        });
    });
    ui.add_space(space::XS);
    close
}

fn waiting(ui: &mut egui::Ui, text: &str) {
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        progress_bar(ui, 120.0, None);
        ui.label(Type::Body.weak(text));
    });
}

impl Transfer {
    /// Opens the window to load a space, with `place` chosen.
    pub fn ask_load(&mut self, cx: &mut Cx, place: Option<Place>) {
        let place = place.filter(|p| !closed(p)).or_else(|| cx.lib.places.iter().find(|p| !closed(p)).cloned());
        self.dialog = Some(Dialog::Load(Load { place, ..Load::default() }));
    }

    pub fn ask_post(&mut self, cx: &mut Cx, id: u64) {
        let Some(sp) = cx.session.project.scene_by_id(id).and_then(|s| s.space.as_ref()) else { return };
        self.dialog = Some(Dialog::Post(Box::new(Post {
            place: sp.place.clone(),
            from: Source::Scene(id),
            now: None,
            looking: None,
            sending: None,
            sent: None,
            said: None,
            copies: copies(&self.folder, &sp.place),
            folder: self.folder.clone(),
        })));
    }

    /// Opens the window to read the user's own boats.
    pub fn ask_notes(&mut self) {
        self.dialog = Some(Dialog::Notes(Notes::default()));
    }

    /// Takes what came back. Returns a scene that was just made from it.
    pub fn work(&mut self, cx: &mut Cx, stage: &Stage, messages: &mut Messages) -> Option<u64> {
        match &mut self.dialog {
            Some(Dialog::Load(l)) => {
                if let (Some(done), Some(place)) = (jobs::take(&mut l.job), l.place.clone()) {
                    match done {
                        Ok(Some(layout)) => {
                            self.arrived = open(cx, &layout, &place);
                            self.dialog = None;
                        }
                        Ok(None) => l.said = Some(Said::tell("The game has no layout of yours there. Place one item there in the game first, then load it.")),
                        Err(e) => l.said = Some(Said::fault(&e)),
                    }
                }
            }
            Some(Dialog::Post(p)) => p.work(cx, stage, &mut self.posted),
            Some(Dialog::Notes(n)) => {
                if let Some(done) = jobs::take(&mut n.job) {
                    match done {
                        Ok(list) if list.is_empty() => n.said = Some(Said::tell("You have no boats there at the moment. They disappear after 14 days.")),
                        Ok(list) => {
                            let new = messages.take(cx, &self.level, list);
                            cx.notes.info(if new == 0 { "Nothing new: these messages are already here".to_owned() } else { if new == 1 { "Loaded one message".to_owned() } else { format!("Loaded {new} messages") } });
                            self.dialog = None;
                        }
                        Err(e) => n.said = Some(Said::fault(&e)),
                    }
                }
            }
            None => {}
        }
        self.arrived.take()
    }

    pub fn show(&mut self, cx: &mut Cx, account: &mut Account) {
        let close = match &mut self.dialog {
            Some(Dialog::Load(l)) => l.show(cx, account, &self.service),
            Some(Dialog::Post(p)) => p.show(cx, account, &self.service, self.posted),
            Some(Dialog::Notes(n)) => n.show(cx, account, &self.service, &mut self.level, &mut self.levels),
            None => false,
        };
        if close {
            self.dialog = None;
        }
    }
}

/// Opens a layout from the game as a design and remembers its items as the user's.
fn open(cx: &mut Cx, l: &Layout, place: &Place) -> Option<u64> {
    let items = cx.lib.items.clone()?;
    learn(cx, l, place, &items);
    let title = title_of(cx.lib, place);
    let id = model::add_layout(&mut cx.session.project, l, place, &items, &title, &cx.prefs.spaces);
    cx.prefs.spaces.mode = Mode::Spaces;
    cx.notes.info(format!("Loaded {} from the game", items_text(l.props.len())));
    Some(id)
}

/// What stands in the user's own space is theirs, unless the place lends it.
fn learn(cx: &mut Cx, l: &Layout, place: &Place, items: &Items) {
    for p in &l.props {
        if let Some(i) = items.get(&p.name)
            && !place.lends.contains(&i.def)
            && !i.is_free_in(&place.level)
        {
            cx.prefs.spaces.mine.insert(i.id.clone());
        }
    }
}

/// The button that starts a request, or the one that asks for an account first.
fn go(ui: &mut egui::Ui, account: &mut Account, busy: bool, icon: Icon, text: &str) -> Option<Session> {
    match account.session.clone() {
        Some(s) => ui.add_enabled_ui(!busy, |ui| primary_button(ui, icon, text)).inner.clicked().then_some(s),
        None => {
            if primary_button(ui, Icon::Kid, "Set up the account").on_hover_text("Loading and posting need your user id and session").clicked() {
                account.open = true;
            }
            None
        }
    }
}

impl Load {
    fn show(&mut self, cx: &mut Cx, account: &mut Account, service: &Service) -> bool {
        let busy = self.job.is_some();
        let mut close = false;
        let m = Modal::new(egui::Id::unique("load-space")).frame(dialog_frame()).show(cx.ctx, |ui| {
            let most = ui.ctx().content_rect().height() - 120.0;
            ui.set_width(440.0);
            ui.set_max_height(most);
            close = head(ui, "Load from the game", false);
            ui.add(egui::Label::new("Reads the layout of one of your own spaces and opens it here as a new design. Nothing is changed in the game.").wrap());
            let places = cx.lib.places.clone();
            egui::ScrollArea::vertical().id_salt("places").max_height((most - 210.0).max(120.0)).show(ui, |ui| {
                for (title, nest) in [("Your nests", true), ("Shrines that are open", false)] {
                    section_label(ui, title);
                    for p in places.iter().filter(|p| p.nest == nest && !closed(p)) {
                        let on = self.place.as_ref() == Some(p);
                        let icon = if nest { Icon::Home } else { Icon::World };
                        let r = ui.add_enabled_ui(!busy, |ui| text_row(ui, on, Some(icon), &title_of(cx.lib, p), &format!("{} points", p.points))).inner;
                        if r.clicked() {
                            (self.place, self.said) = (Some(p.clone()), None);
                        }
                    }
                }
            });
            if busy {
                waiting(ui, "Asking the game");
            } else if let Some(s) = &self.said {
                s.show(ui, account);
            }
            ui.add_space(space::M);
            ui.horizontal(|ui| {
                let Some(place) = self.place.clone() else { return };
                if let Some(s) = go(ui, account, busy, Icon::Import, "Load it") {
                    let service = service.clone();
                    self.said = None;
                    self.job = Some(Job::start(cx.jobs, cx.ctx, "Loading from the game", move |_| Ok(service.load_space(&s, &place.level, &place.stage)?)));
                }
                untested(ui);
            });
        });
        close || m.should_close()
    }
}

fn untested(ui: &mut egui::Ui) {
    ui.label(Type::Caption.weak("Not tested against the live game yet")).on_hover_text("Built from what players have written down about the service, and tried against a stand-in.");
}

impl Notes {
    fn show(&mut self, cx: &mut Cx, account: &mut Account, service: &Service, level: &mut String, text: &mut String) -> bool {
        let busy = self.job.is_some();
        let mut close = false;
        let m = Modal::new(egui::Id::unique("load-notes")).frame(dialog_frame()).show(cx.ctx, |ui| {
            ui.set_width(440.0);
            close = head(ui, "Read your boats", false);
            ui.add(egui::Label::new("Copies the messages you left on the water of a level into this project. Only your own are read, and nothing is changed in the game.").wrap());
            ui.add_space(space::S);
            property_with(ui, "Level", |ui| level_box(ui, cx.lib, "notes-level", text, level, "Choose a level", 300.0));
            if busy {
                waiting(ui, "Asking the game");
            } else if let Some(s) = &self.said {
                s.show(ui, account);
            }
            ui.add_space(space::M);
            ui.horizontal(|ui| {
                if let Some(s) = go(ui, account, busy || level.is_empty(), Icon::Import, "Read them") {
                    let (service, level) = (service.clone(), level.clone());
                    self.said = None;
                    self.job = Some(Job::start(cx.jobs, cx.ctx, "Loading from the game", move |_| Ok(service.my_notes(&s, &level, Pool::Boat)?)));
                }
                untested(ui);
            });
        });
        close || m.should_close()
    }
}

impl Post {
    fn work(&mut self, cx: &mut Cx, stage: &Stage, posted: &mut Option<Instant>) {
        if let Some(done) = jobs::take(&mut self.looking) {
            match done {
                Ok(Some(l)) => {
                    if let Some(items) = cx.lib.items.clone() {
                        learn(cx, &l, &self.place, &items);
                    }
                    self.measure(cx, stage, &l);
                    (self.now, self.said) = (Some((Instant::now(), l)), None);
                }
                Ok(None) => self.said = Some(Said::tell("The game has no space of yours there yet. Place one item there in the game first; after that the app can post to it.")),
                Err(e) => self.said = Some(Said::fault(&e)),
            }
        }
        if let Some(done) = jobs::take(&mut self.sending) {
            *posted = Some(Instant::now());
            self.now = None;
            self.copies = copies(&self.folder, &self.place);
            match done {
                Ok(s) => self.sent = Some(s),
                Err(e) => self.said = Some(Said::fault(&e)),
            }
        }
        if self.now.as_ref().is_some_and(|(t, _)| t.elapsed() > FRESH) {
            self.now = None;
            self.said = Some(Said::tell("A while has passed since the app looked. Compare again, in case the space was changed in the game."));
        }
    }

    /// A design made by hand does not say what the game measures from. The layout that is there
    /// may, by how it stands on the ground.
    fn measure(&self, cx: &mut Cx, stage: &Stage, l: &Layout) {
        let Source::Scene(id) = self.from else { return };
        let project = &cx.session.project;
        let Some(scene) = project.scene_by_id(id).filter(|_| project.open == id) else { return };
        let Some(sp) = &scene.space else { return };
        if !sp.from_game && origin_of(sp, cx.prefs).is_none()
            && let Some(o) = fit(&sp.place, l, scene, stage)
        {
            cx.prefs.spaces.origins.insert(key(&sp.place), o);
        }
    }

    /// The layout to send. `None` while something is still missing.
    fn layout(&self, cx: &Cx) -> Option<Layout> {
        match &self.from {
            Source::Copy(l, _) => Some(l.clone()),
            Source::Scene(id) => {
                let scene = cx.session.project.scene_by_id(*id)?;
                model::layout_of(scene, origin_of(scene.space.as_ref()?, cx.prefs)?)
            }
        }
    }

    fn show(&mut self, cx: &mut Cx, account: &mut Account, service: &Service, posted: Option<Instant>) -> bool {
        let sending = self.sending.is_some();
        let mut close = false;
        let m = Modal::new(egui::Id::unique("post-space")).frame(dialog_frame()).show(cx.ctx, |ui| {
            ui.set_width(500.0);
            ui.set_max_height((ui.ctx().content_rect().height() - 140.0).max(240.0));
            let title = match &self.from {
                Source::Scene(_) => "Post to the game",
                Source::Copy(..) => "Put an earlier layout back",
            };
            close = head(ui, title, sending);
            egui::ScrollArea::vertical().id_salt("post").show(ui, |ui| {
                if self.sent.is_some() {
                    close |= self.result(ui, cx);
                } else {
                    self.review(ui, cx, account, service, posted);
                }
            });
        });
        // A post under way is not left alone: its answer says whether a copy has to go back.
        (close || m.should_close()) && !sending
    }

    fn review(&mut self, ui: &mut egui::Ui, cx: &mut Cx, account: &mut Account, service: &Service, posted: Option<Instant>) {
        let items = cx.lib.items.clone();
        let place = title_of(cx.lib, &self.place);
        let ready = match &self.from {
            Source::Scene(id) => {
                let Some(scene) = cx.session.project.scene_by_id(*id).cloned() else { return };
                let Some(sp) = scene.space.clone() else { return };
                ui.label(format!("\u{201c}{}\u{201d} goes to your space in {place}.", scene.name));
                ui.add_space(space::S);
                let ready = self.needs(ui, cx, &scene, &sp, items.as_deref());
                if closed(&self.place) {
                    return;
                }
                ready
            }
            Source::Copy(l, at) => {
                ui.label(format!("{} as they stood in {place}, kept {}.", items_text(l.props.len()), crate::sections::home::ago(*at).to_lowercase()));
                true
            }
        };
        let busy = self.looking.is_some() || self.sending.is_some();
        let after = self.layout(cx);
        ui.add_space(space::S);
        match (&self.now, &after) {
            (Some((_, before)), Some(after)) => {
                let c = changes(before, after);
                section_label(ui, "What changes in the game");
                hint(ui, format!("{} there now, {} afterwards.", items_text(before.props.len()), items_text(after.props.len())));
                if c.is_empty() {
                    ui.label("The game already has exactly this.");
                } else {
                    list_changes(ui, &c, items.as_deref());
                }
                ui.add_space(space::S);
                hint(ui, "What is there now is saved on this computer first, so you can put it back. Leave the place in the game before you post, or the game may write its own layout over this one.");
                if !cx.prefs.spaces.warned {
                    ui.add_space(space::S);
                    status_box(ui, StatusKind::Warning, "Posting is unofficial. It may stop working with any update of the game, it has not been tested against the live game yet, and the game's terms may lead to action against your account.");
                    ui.checkbox(&mut cx.prefs.spaces.warned, "I understand, and I want to post to my own account");
                }
                ui.add_space(space::M);
                let left = posted.and_then(|t| PAUSE.checked_sub(t.elapsed()));
                let may = ready && !c.is_empty() && cx.prefs.spaces.warned && left.is_none();
                let (before, after) = (before.clone(), after.clone());
                ui.horizontal(|ui| {
                    if let Some(s) = go(ui, account, busy || !may, Icon::Export, "Post now") {
                        let (service, place, folder) = (service.clone(), self.place.clone(), self.folder.clone());
                        self.said = None;
                        self.sending = Some(Job::start(cx.jobs, cx.ctx, "Posting to the game", move |_| send(&service, &s, &folder, &place, before, &after)));
                    }
                    if let Some(left) = left {
                        hint(ui, format!("The next post can go in {} s", left.as_secs() + 1));
                        ui.ctx().request_repaint_after(Duration::from_millis(500));
                    }
                });
            }
            _ => {
                ui.horizontal(|ui| {
                    if let Some(s) = go(ui, account, busy || !ready, Icon::Compare, "Compare with the game") {
                        let (service, place) = (service.clone(), self.place.clone());
                        self.said = None;
                        self.looking = Some(Job::start(cx.jobs, cx.ctx, "Loading from the game", move |_| Ok(service.load_space(&s, &place.level, &place.stage)?)));
                    }
                    untested(ui);
                });
                ui.add_space(space::XS);
                hint(ui, "Reads what is in your space now and shows what would change. Nothing is posted yet.");
            }
        }
        if self.sending.is_some() {
            waiting(ui, "Posting, then reading it back");
        } else if self.looking.is_some() {
            waiting(ui, "Asking the game");
        } else if let Some(s) = &self.said {
            s.show(ui, account);
        }
        self.earlier(ui, cx);
    }

    /// Lists what has to be in order. Returns whether all of it is.
    fn needs(&self, ui: &mut egui::Ui, cx: &mut Cx, scene: &Scene, sp: &Space, items: Option<&Items>) -> bool {
        let Some(items) = items else {
            hint(ui, "Reading the game first");
            return false;
        };
        let p = &self.place;
        if closed(p) {
            need(ui, false, "This shrine is closed when the level loads; the game opens it for an event or a quest. The app does not go around that. Share the design as a file, or build it by hand while the shrine is open.", None);
            return false;
        }
        let t = model::tally(scene, sp, items);
        let stops: Vec<_> = t.problems.iter().filter(|p| p.stops() && !matches!(p, spaces::limits::Problem::Hidden { .. })).collect();
        match stops.first() {
            None => {
                need(ui, true, &format!("It fits: {} of {} points.", t.used, t.limit), None);
            }
            Some(first) => {
                let more = if stops.len() > 1 { format!(" And {} more, see Check.", stops.len() - 1) } else { String::new() };
                need(ui, false, &format!("{}{more}", first.text(items)), None);
            }
        }
        let empty = scene.props.iter().all(|p| p.item.is_none());
        if empty {
            need(ui, false, "There is nothing in it yet.", None);
        }
        let open = unmarked(scene, p, items, cx);
        if open.is_empty() {
            need(ui, true, "Every item is marked as yours or lent by the place.", None);
        } else {
            let n = open.len();
            let text = format!("{} not marked as yours. Post only what you have in the game: it may refuse the rest or act against the account.", if n == 1 { "1 kind of item is".into() } else { format!("{n} kinds of items are") });
            need(ui, false, &text, None);
            egui::Frame::new().inner_margin(egui::Margin { left: 24, right: 0, top: 2, bottom: 4 }).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("unmarked").max_height(110.0).show(ui, |ui| {
                    for (title, id) in &open {
                        let mut on = false;
                        if ui.checkbox(&mut on, format!("I have {title}")).clicked() {
                            cx.prefs.spaces.mine.insert(id.clone());
                        }
                    }
                });
                if n > 1 && ui.button("I have all of these").clicked() {
                    cx.prefs.spaces.mine.extend(open.iter().map(|(_, id)| id.clone()));
                }
            });
        }
        let sure = origin_of(sp, cx.prefs).is_some();
        let known = match (sure, sp.from_game) {
            (true, _) => true,
            (false, true) => {
                need(ui, false, "The app could not tell from the ground whether this layout stands where it does in the game. Look at it, then settle it under Notes, Measured from.", None);
                false
            }
            (false, false) => {
                let text = "The app does not know yet what the game measures this place from. Compare with the game: a few items that stand on its floor tell.";
                need(ui, false, text, None);
                // Looking is how it is found out.
                self.now.is_none()
            }
        };
        t.fits() && !empty && open.is_empty() && known
    }

    /// What the game said, and the way back.
    fn result(&mut self, ui: &mut egui::Ui, cx: &mut Cx) -> bool {
        let Some(sent) = &self.sent else { return true };
        match &sent.differs {
            Some(c) if c.is_empty() => status_box(ui, StatusKind::Success, "Posted. The game gives back exactly this layout. Enter the place again in the game to see it."),
            Some(c) => {
                status_box(ui, StatusKind::Warning, "The game said yes, but what it gives back differs from what was sent:");
                ui.add_space(space::XS);
                list_changes(ui, c, cx.lib.items.as_deref());
            }
            None => status_box(ui, StatusKind::Warning, "The game said yes, but the layout could not be read back. Look at the place in the game."),
        }
        ui.add_space(space::S);
        hint(ui, format!("What was there before, {}, is kept on this computer.", items_text(sent.before.props.len())));
        ui.add_space(space::M);
        let (mut back, mut close) = (false, false);
        ui.horizontal(|ui| {
            close = primary_button(ui, Icon::Check, "Done").clicked();
            back = ui.button("Put the old layout back").clicked();
        });
        if back && let Some(s) = self.sent.take() {
            self.from = Source::Copy(s.before, SystemTime::now());
            self.said = None;
        }
        close
    }

    /// Copies from earlier posts.
    fn earlier(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        if self.copies.is_empty() || self.sending.is_some() || matches!(self.from, Source::Copy(..)) {
            return;
        }
        ui.add_space(space::S);
        let mut picked = None;
        fold(ui, "Earlier layouts", false, |ui| {
            hint(ui, "What your space held before each post from this app.");
            egui::ScrollArea::vertical().id_salt("copies").max_height(140.0).show(ui, |ui| {
                for (at, path) in &self.copies {
                    ui.horizontal(|ui| {
                        ui.label(crate::sections::home::ago(*at));
                        ui.with_layout(Arrange::right_to_left(Align::Center), |ui| {
                            if ui.button("Put back").clicked() {
                                picked = Some((*at, path.clone()));
                            }
                        });
                    });
                }
            });
        });
        if let Some((at, path)) = picked {
            match read_copy(&path) {
                Ok(l) => (self.from, self.said) = (Source::Copy(l, at), None),
                Err(e) => cx.notes.error(format!("That copy could not be read: {e:#}")),
            }
        }
    }
}
