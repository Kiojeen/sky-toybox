//! Posting a design to the game: what it needs, the review, the result and earlier copies.

use super::*;

impl Post {
    pub(super) fn work(&mut self, cx: &mut Cx, stage: &Stage, posted: &mut Option<Instant>) {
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
    pub(super) fn layout(&self, cx: &Cx) -> Option<Layout> {
        match &self.from {
            Source::Copy(l, _) => Some(l.clone()),
            Source::Scene(id) => {
                let scene = cx.session.project.scene_by_id(*id)?;
                model::layout_of(scene, origin_of(scene.space.as_ref()?, cx.prefs)?)
            }
        }
    }

    pub(super) fn show(&mut self, cx: &mut Cx, account: &mut Account, service: &Service, posted: Option<Instant>) -> bool {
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
