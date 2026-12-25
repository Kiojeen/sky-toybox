//! The app: owns what the sections share, runs a frame, and carries out actions.

use crate::core::cx::Notes;
use crate::core::level_music::{self, LevelMusic};
use crate::core::session::{EXTENSION, projects_dir};
use crate::core::{Action, Audio, Cx, DIRS, Example, Jobs, Library, Pick, Prefs, Project, Scene, Section, Session, pick, thumbs};
use crate::sections::Sections;
use crate::shell::{self, Shell};
use crate::stage::Stage;
use data::game::install;
use std::path::PathBuf;
use std::time::Instant;

/// What waits for the answer to "save your changes?".
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    New,
    AskOpen,
    Open(PathBuf),
    ExampleFilm(Example),
    Quit,
}

enum Asking {
    Open,
    SaveAs(Option<Then>),
    GameFolder,
}

pub struct App {
    pub gpu: egui_wgpu::RenderState,
    pub lib: Library,
    pub session: Session,
    pub prefs: Prefs,
    saved_prefs: Prefs,
    prefs_checked: Instant,
    pub jobs: Jobs,
    pub notes: Notes,
    pub actions: Vec<Action>,
    pub audio: Audio,
    level_music: LevelMusic,
    pub stage: Stage,
    pub sections: Sections,
    pub shell: Shell,
    pub section: Section,
    started: Instant,
    last: Instant,
    /// When the project last changed while a field had the keyboard, so typing is one step.
    typing: Option<Instant>,
    pick: Option<(Asking, Option<Pick>)>,
    quitting: bool,
    title: String,
    keyboard: crate::core::device::Keyboard,
    /// What the motor answers.
    fingers: crate::core::device::Fingers,
    /// A phone was asked to keep its screen on.
    awake: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Option<Self> {
        let gpu = cc.wgpu_render_state.clone()?;
        Some(Self::with(&cc.egui_ctx, gpu, Prefs::load()))
    }

    pub fn with(ctx: &egui::Context, gpu: egui_wgpu::RenderState, prefs: Prefs) -> Self {
        ui::theme::install_fonts(ctx);
        ui::theme::set_accent(prefs.accent);
        ui::apply_scaled(ctx, prefs.font_size, prefs.ui_scale, prefs.theme);
        let mut shell = Shell::new();
        let root = shell.fetch.start(prefs.game_path.as_deref());
        let now = Instant::now();
        let mut session = Session::new(Project::starter());
        // A phone ends apps it needs the room of: the work is simply there again. After an error
        // the user is asked first, in case the work is what caused it.
        if phone::HERE
            && crate::core::crash::report().is_none()
            && let Err(e) = session.come_back(prefs.open_project.as_deref())
        {
            eprintln!("could not bring back the work: {e:#}");
        }
        Self {
            lib: root.map(|r| Library::open(&r, ctx)).unwrap_or_default(),
            stage: Stage::new(ctx, &gpu),
            gpu,
            session,
            sections: Sections::new(&prefs),
            shell,
            section: if phone::HERE { Section::FIRST } else { prefs.section },
            saved_prefs: prefs.clone(),
            prefs_checked: now,
            prefs,
            jobs: Jobs::default(),
            notes: Notes::default(),
            actions: Vec::new(),
            audio: Audio::default(),
            level_music: LevelMusic::default(),
            started: now,
            last: now,
            typing: None,
            pick: None,
            quitting: false,
            title: String::new(),
            keyboard: Default::default(),
            fingers: Default::default(),
            awake: false,
        }
    }

    /// One frame.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.lib.poll();
        self.lib.follow_animations(&self.session.project.animations);
        self.dialogs(&ctx);
        self.closing(&ctx);
        let shown = self.section == Section::Textures;
        self.with_cx(&ctx, dt, |cx, stage, sections, _| sections.textures.background(cx, stage, shown));
        if phone::HERE {
            self.with_cx(&ctx, dt, |cx, _, sections, _| sections.home.ask(cx));
        }

        let walking = self.stage.walk.is_some();
        shell::keys(&ctx, &mut self.actions, walking, self.section);
        shell::draw(self, ui, dt);

        for a in std::mem::take(&mut self.actions) {
            self.act(&ctx, a);
        }
        for n in std::mem::take(&mut self.stage.notes) {
            match n {
                Ok(t) => self.notes.info(t),
                Err(t) => self.notes.error(t),
            }
        }
        self.play_level_music(&ctx, dt);
        self.keep_history(&ctx);
        self.keep_prefs(false);
        self.stage.narrow = ui::Form::now(&ctx) == ui::Form::Tall;
        if phone::HERE {
            self.keyboard.follow(&ctx);
            phone::feels(self.prefs.haptics);
            self.fingers.answer(&ctx);
            crate::core::device::hand_out(&ctx);
            let awake = self.sections.need_the_screen() || self.stage.walk.is_some() || !self.jobs.running().is_empty();
            if awake != self.awake {
                phone::stay_awake(awake);
                self.awake = awake;
            }
        }
        self.set_title(&ctx);
        if !self.jobs.running().is_empty() || self.lib.is_loading() {
            // Progress bars move a few times a second; nothing else needs the frame.
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    /// Writes everything down as a phone's app is left: the system may end it from here on without
    /// a word.
    fn leave(&mut self) {
        self.prefs.open_project = self.session.path.clone();
        self.keep_prefs(true);
        self.session.record();
        self.stage.store_cameras(&mut self.session.project);
        self.session.absorb();
        self.session.keep_now();
    }

    /// Runs `f` with what a section gets.
    pub fn with_cx<R>(&mut self, ctx: &egui::Context, dt: f32, f: impl FnOnce(&mut Cx, &mut Stage, &mut Sections, &mut Shell) -> R) -> R {
        self.audio.player.set_volume(self.prefs.volume);
        let mut cx = Cx {
            ctx,
            gpu: &self.gpu,
            lib: &mut self.lib,
            session: &mut self.session,
            prefs: &mut self.prefs,
            jobs: &mut self.jobs,
            notes: &mut self.notes,
            actions: &mut self.actions,
            audio: &self.audio,
            dt,
            now: self.started.elapsed().as_secs_f64(),
        };
        f(&mut cx, &mut self.stage, &mut self.sections, &mut self.shell)
    }

    /// The level on the stage has music of its own, which goes on behind what the sections do.
    fn play_level_music(&mut self, ctx: &egui::Context, dt: f32) {
        let busy = self.audio.player.is_playing() || self.sections.music.sounding();
        let quiet = self.sections.studio.cut_scenes().has_music();
        let input = level_music::Input { section: self.section, busy, quiet };
        let mut music = std::mem::take(&mut self.level_music);
        self.with_cx(ctx, dt, |cx, _, _, _| music.update(cx, &input));
        self.level_music = music;
    }

    fn keep_history(&mut self, ctx: &egui::Context) {
        if self.stage.walk.is_some() || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            // A name being typed is one step, not one per letter.
            const PAUSE: f32 = 0.8;
            let at = *self.typing.get_or_insert_with(Instant::now);
            if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { .. }))) {
                self.typing = Some(Instant::now());
                ctx.request_repaint_after(std::time::Duration::from_secs_f32(PAUSE + 0.05));
                return;
            }
            if at.elapsed().as_secs_f32() < PAUSE {
                return;
            }
        }
        self.typing = None;
        self.session.record();
        self.session.autosave();
    }

    fn keep_prefs(&mut self, now: bool) {
        if !now && self.prefs_checked.elapsed().as_secs_f32() < 2.0 {
            return;
        }
        self.prefs_checked = Instant::now();
        self.prefs.section = self.section;
        self.sections.store(&mut self.prefs);
        if self.prefs != self.saved_prefs {
            self.prefs.save();
            self.saved_prefs = self.prefs.clone();
        }
    }

    fn set_title(&mut self, ctx: &egui::Context) {
        let dot = if self.session.is_dirty() { " (unsaved)" } else { "" };
        let title = format!("{}{dot} \u{2013} Sky Toybox", self.session.title());
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    /// Does `then` at once, or after asking what to do with unsaved work.
    fn leave_project(&mut self, ctx: &egui::Context, then: Then) {
        self.session.record();
        if self.session.is_dirty() {
            self.shell.unsaved = Some(then);
        } else {
            self.proceed(ctx, then);
        }
    }

    pub fn proceed(&mut self, ctx: &egui::Context, then: Then) {
        match then {
            Then::New => {
                self.stage.reset();
                self.session.replace(Project::starter(), None);
                if self.section == Section::Home {
                    self.go(ctx, Section::Avatar);
                }
            }
            Then::AskOpen => {
                let dir = projects_dir(&self.prefs);
                let filter = ("Projects and scenes", &[EXTENSION, "json"][..]);
                self.pick = Some((Asking::Open, Some(Pick::open(ctx, &dir, "Open a project", Some(filter)))));
            }
            Then::Open(path) => self.open(ctx, &path),
            Then::ExampleFilm(e) => {
                self.stage.reset();
                self.session.replace(crate::sections::film::example::open(e, &self.lib), None);
                self.go(ctx, Section::Film);
                self.sections.film.rewind();
            }
            Then::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn open(&mut self, ctx: &egui::Context, path: &std::path::Path) {
        match self.session.open(path) {
            Ok(()) => {
                self.stage.reset();
                if phone::is_lent(path) {
                    // Saving asks for a place then.
                    self.session.path = None;
                } else {
                    self.prefs.push_recent(path);
                }
                if !self.section.uses_stage() {
                    self.go(ctx, Section::Avatar);
                }
            }
            Err(e) => {
                self.prefs.recent.retain(|p| p != path || p.exists());
                self.notes.error(format!("{e:#}"));
            }
        }
    }

    /// Saves, asking where if the project has no file yet. `then` runs once it is on disk.
    pub fn save(&mut self, ctx: &egui::Context, as_new: bool, then: Option<Then>) {
        match self.session.path.clone() {
            Some(path) if !as_new => self.write(ctx, &path, then),
            _ => {
                let name = data::paths::safe_file_name(&self.session.title());
                let at = projects_dir(&self.prefs).join(format!("{name}.{EXTENSION}"));
                let pick = Pick::save(ctx, &at, "Save the project", Some(("Sky Toybox project", &[EXTENSION])));
                self.pick = Some((Asking::SaveAs(then), Some(pick)));
            }
        }
    }

    fn write(&mut self, ctx: &egui::Context, path: &std::path::Path, then: Option<Then>) {
        self.stage.store_cameras(&mut self.session.project);
        self.session.absorb();
        if let Err(e) = self.session.save(path) {
            self.notes.error(format!("The project was not saved: {e:#}"));
            return;
        }
        let Some(path) = self.session.path.clone() else { return };
        self.prefs.push_recent(&path);
        self.take_thumbnail(&path);
        self.notes.info(format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()));
        if let Some(then) = then {
            self.proceed(ctx, then);
        }
    }

    /// A small picture of the open scene for the project list.
    fn take_thumbnail(&mut self, path: &std::path::Path) {
        if self.lib.outfits.is_none() {
            return;
        }
        self.stage.follow(&self.session.project);
        let scene = self.session.project.scene();
        let show = self.stage.live(scene, &mut self.lib, 0.0);
        let [w, h] = thumbs::SIZE;
        let picture = crate::stage::capture::Picture::new(w, h);
        match self.stage.picture(&self.gpu, &mut self.lib, &self.session.project, scene, &show, picture) {
            Ok(rgba) => thumbs::save(path, rgba),
            Err(e) => eprintln!("no picture for the project list: {e:#}"),
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some((_, slot)) = &mut self.pick else { return };
        let chosen = pick::chosen(slot);
        if slot.is_some() {
            return;
        }
        let Some((asking, _)) = self.pick.take() else { return };
        let Some(path) = chosen else { return };
        match asking {
            Asking::Open => self.open(ctx, &path),
            Asking::SaveAs(then) => self.write(ctx, &path, then),
            Asking::GameFolder => self.use_game(ctx, path),
        }
    }

    pub fn use_game(&mut self, ctx: &egui::Context, path: PathBuf) {
        let root = install::resolve_install_root(&path);
        if !install::looks_like_sky_assets(&root) {
            self.notes.error("That folder does not hold Sky. Choose the one with \u{201c}data\u{201d} inside.");
            return;
        }
        self.prefs.game_path = Some(root.clone());
        self.lib = Library::open(&root, ctx);
        self.stage.reset();
    }

    fn closing(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.quitting {
            return;
        }
        if self.held(ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        self.session.record();
        if self.session.is_dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.shell.unsaved = Some(Then::Quit);
        }
    }

    /// Whether the atlas editor has unsaved changes. Shows it, with its question about them.
    fn held(&mut self, ctx: &egui::Context) -> bool {
        let held = self.sections.textures.keeps_open();
        if held {
            self.go(ctx, Section::Textures);
        }
        held
    }

    /// The system's Back: closes what is open, then goes to the first section, then leaves the app. True if it is
    /// to close something the way Esc does.
    pub fn back(&mut self, ctx: &egui::Context) -> bool {
        let shell = &self.shell;
        let open = shell.show.is_some() || shell.unsaved.is_some() || shell.search.is_open() || shell.hidden || shell.sheet || self.stage.walk.is_some();
        if open || egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) {
            return true;
        }
        if self.stage.fly {
            self.stage.fly = false;
        } else if self.shell.close_more(self.section) {
            // Back to the section it was opened from.
        } else if self.section != Section::FIRST {
            self.actions.push(Action::Go(Section::FIRST));
        } else {
            phone::step_back();
        }
        ctx.request_repaint();
        false
    }

    /// Call once as the window goes away.
    pub fn end(&mut self) {
        self.keep_prefs(true);
        self.session.close();
    }

    pub fn go(&mut self, ctx: &egui::Context, to: Section) {
        let from = self.section;
        if from == to {
            return;
        }
        self.with_cx(ctx, 0.0, |cx, stage, sections, _| sections.get(from).leave(cx, stage));
        if !to.uses_stage() {
            self.stage.stop_walk(&mut self.session.project);
        }
        self.section = to;
        ctx.request_repaint();
    }

    fn hand_to(&mut self, ctx: &egui::Context, to: Section, a: Action) {
        self.go(ctx, to);
        self.with_cx(ctx, 0.0, |cx, stage, sections, _| sections.get(to).act(a, cx, stage));
    }

    pub fn act(&mut self, ctx: &egui::Context, a: Action) {
        ctx.request_repaint();
        if matches!(a, Action::Undo | Action::Redo) && self.sections.get(self.section).history().is_some() {
            let (section, redo) = (self.section, matches!(a, Action::Redo));
            self.with_cx(ctx, 0.0, |cx, _, sections, _| sections.get(section).step_history(redo, cx));
            return;
        }
        let project = &mut self.session.project;
        match a {
            Action::Go(s) => self.go(ctx, s),
            Action::NewProject => self.leave_project(ctx, Then::New),
            Action::OpenDialog => self.leave_project(ctx, Then::AskOpen),
            Action::Open(p) => self.leave_project(ctx, Then::Open(p)),
            Action::Save { as_new } => self.save(ctx, as_new, None),
            Action::Undo => {
                if let Some(what) = self.session.undo() {
                    self.notes.info(format!("Undid {what}"));
                }
            }
            Action::Redo => {
                if let Some(what) = self.session.redo() {
                    self.notes.info(format!("Redid {what}"));
                }
            }
            Action::Preferences => self.shell.show = Some(shell::Window::Preferences),
            Action::Shortcuts => self.shell.show = Some(shell::Window::Shortcuts),
            Action::Tutorials => self.shell.show = Some(shell::Window::Tutorials),
            Action::Guide(id) => {
                if let Some(g) = shell::guide::named(id) {
                    self.shell.show = None;
                    self.shell.guide = Some(shell::guide::Run::start(g));
                    self.go(ctx, g.section);
                }
            }
            Action::ExampleFilm(e) => {
                self.shell.show = None;
                self.leave_project(ctx, Then::ExampleFilm(e));
            }
            Action::About => self.shell.show = Some(shell::Window::About),
            Action::Palette => self.shell.search.open(),
            Action::Export => {
                let section = self.section;
                self.with_cx(ctx, 0.0, |cx, _, sections, _| sections.get(section).export(cx));
            }
            Action::HideUi => self.shell.hidden = !self.shell.hidden,
            Action::Quit => {
                if !self.held(ctx) {
                    self.leave_project(ctx, Then::Quit);
                }
            }
            Action::ChooseGameFolder if phone::HERE => {
                self.shell.fetch.look(self.lib.root.as_deref());
                self.shell.show = Some(shell::Window::Fetch);
            }
            Action::ChooseGameFolder => {
                let start = self.lib.root.clone().or(self.prefs.game_path.clone()).unwrap_or_default();
                self.pick = Some((Asking::GameFolder, Some(Pick::folder(ctx, &start, "Choose the folder Sky is installed in"))));
            }
            Action::UseLevel(id) => {
                // Shots already filmed in the open scene keep their map.
                if let Some(said) = crate::sections::film::keep_filmed(project, &self.lib, &Some(id.clone())) {
                    self.stage.stop_walk(project);
                    self.notes.info(said);
                } else {
                    project.scene_mut().level = Some(crate::core::project::LevelRef::new(id));
                    project.scene_mut().pedestal = false;
                }
            }
            Action::Wear(name) => {
                let slot = self.lib.outfits.as_ref().and_then(|c| c.items.get(*c.by_name.get(&name)?).map(|i| i.slot));
                if let (Some(slot), Some(kid)) = (slot, project.kid_mut()) {
                    kid.outfit.items.insert(slot, name);
                }
            }
            Action::Emote { label, clips, effects } => {
                if let Some(kid) = project.kid_mut() {
                    kid.play.label = label;
                    kid.play.clips = clips;
                    kid.play.effects = effects;
                    kid.play.paused = None;
                    let id = kid.id;
                    self.stage.restart(id);
                }
            }
            Action::ShowPiece(i) => {
                self.stage.selection = crate::stage::Selection::Piece(i);
                self.stage.frame_pieces(&[i]);
            }
            Action::PlaceProp(name) => {
                if !self.stage.add_prop(project, &self.lib, &name, None) {
                    self.notes.error(format!("{name} is not in this version of the game"));
                }
            }
            Action::PlaceItem(id) => match self.lib.items.clone().as_ref().and_then(|i| i.get(&id)) {
                Some(it) => self.stage.place_item(project, it, None),
                None => self.notes.error(format!("{id} is not in this version of the game")),
            },
            Action::NewScene => {
                let id = project.new_id();
                let mut kid = project.new_kid("Kid 1");
                if let Some(k) = project.kid() {
                    kid.outfit = k.outfit.clone();
                    (kid.height, kid.chibi) = (k.height, k.chibi);
                }
                let name = (2..).map(|n| format!("Scene {n}")).find(|n| !project.scenes.iter().any(|s| &s.name == n));
                let scene = Scene { id, name: name.unwrap_or_default(), active: kid.id, kids: vec![kid], ..Scene::default() };
                project.scenes.push(scene);
                self.stage.stop_walk(project);
                project.open = id;
            }
            Action::OpenScene(id) => {
                if project.scene_by_id(id).is_some() {
                    self.stage.stop_walk(project);
                    project.open = id;
                }
            }
            Action::SelectKid(id) => {
                if let Some(scene) = project.scenes.iter().find(|s| s.kid(id).is_some()).map(|s| s.id) {
                    project.open = scene;
                    project.scene_mut().active = id;
                    self.stage.selection = crate::stage::Selection::Kid;
                }
            }
            Action::Reveal(p) => {
                if let Err(e) = crate::core::pixels::reveal_in_file_manager(&p) {
                    self.notes.error(format!("{e:#}"));
                }
            }
            a @ Action::ShowTexture(_) => self.hand_to(ctx, Section::Textures, a),
            a @ Action::ShowSound { .. } => self.hand_to(ctx, Section::Audio, a),
            a @ (Action::PlayOnPad { .. } | Action::Instrument(_) | Action::OpenSheet(_) | Action::OpenProjectSheet(_)) => self.hand_to(ctx, Section::Music, a),
            a @ (Action::SoundToFilm { .. } | Action::ShotFromView | Action::ActInFilm { .. }) => self.hand_to(ctx, Section::Film, a),
            a @ Action::OpenAnimation(_) => self.hand_to(ctx, Section::Animate, a),
            a @ Action::PrintKid(_) => self.hand_to(ctx, Section::Print, a),
        }
    }

    /// Files dropped on the window: projects and scenes open, anything else goes to the section.
    /// In Music a JSON file is a sheet.
    pub fn dropped_projects(&mut self, ctx: &egui::Context) {
        let music = self.section == Section::Music;
        let is_project = |p: &PathBuf| p.extension().is_some_and(|e| e == EXTENSION || e == "json" && !music);
        let file = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(is_project));
        if let Some(p) = file {
            self.actions.push(Action::Open(p));
        }
    }
}

impl eframe::App for App {
    /// What is behind the clock and the system's own bar on a phone: the app's bars go on there.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        ui::palette().header.to_normalized_gamma_f32()
    }

    /// Before each frame, and in place of one while nothing is shown: an iPhone that is locked may not
    /// draw another.
    fn logic(&mut self, _: &egui::Context, _: &mut eframe::Frame) {
        if phone::left() {
            self.leave();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if phone::HERE {
            let key = |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::BrowserBack, .. });
            let back = raw.events.iter().any(|e| key(e) && matches!(e, egui::Event::Key { pressed: true, repeat: false, .. }));
            raw.events.retain(|e| !key(e));
            // The key comes to the window itself, or through the field that the keyboard types into.
            let back = back.then_some(phone::Typed::Back);
            let typed = phone::typed().into_iter().chain(back).filter(|t| *t != phone::Typed::Back || self.back(ctx)).collect();
            if !ctx.input(|i| i.has_touch_screen()) {
                raw.events.insert(0, crate::core::device::touch_screen());
            }
            crate::core::device::input(raw, ctx.pixels_per_point(), phone::edges(), typed);
        }
    }

    fn on_exit(&mut self) {
        self.end();
    }
}

/// What every system's window starts with.
fn options() -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions { persist_window: false, ..Default::default() };
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = render::headless::backends();
        setup.device_descriptor = std::sync::Arc::new(render::headless::device_descriptor);
    }
    options
}

/// Runs on a phone or tablet, in the window the system made.
#[cfg(target_os = "android")]
pub fn run_android(app: winit::platform::android::activity::AndroidApp) -> eframe::Result {
    // A second window in the same process: the Java side is about to start a new one.
    static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ONCE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    run_on_phone(eframe::NativeOptions { android_app: Some(app), ..options() }, "Vulkan")
}

/// Runs on an iPhone or iPad. The system calls the program's `main` as on a computer, and never comes
/// back from here.
#[cfg(target_os = "ios")]
pub fn run_ios() -> eframe::Result {
    phone::start();
    run_on_phone(options(), "Metal")
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn run_on_phone(options: eframe::NativeOptions, graphics: &'static str) -> eframe::Result {
    crate::core::crash::install();
    let ran = eframe::run_native(
        crate::core::APP_NAME,
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            phone::on_change(move || ctx.request_repaint());
            Ok(Box::new(App::new(cc).ok_or(format!("Sky Toybox needs a graphics chip with {graphics}"))?))
        }),
    );
    if let Err(e) = &ran {
        crate::core::crash::note(&format!("could not start: {e}"));
    }
    ran
}

/// Opens the window and runs until it closes. `file` is a project to open first.
pub fn run(file: Option<PathBuf>) -> eframe::Result {
    crate::core::crash::install();
    let prefs = Prefs::load();
    let size = prefs.window.unwrap_or([1440.0, 900.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(crate::core::APP_NAME)
            .with_app_id(data::paths::flatpak_id().unwrap_or_else(|| DIRS.dir_name.to_owned()))
            .with_icon(ui::brand::window_icon(crate::core::EMBLEM))
            .with_inner_size(size)
            .with_min_inner_size([960.0, 600.0])
            .with_drag_and_drop(true),
        ..options()
    };
    let ran = eframe::run_native(
        crate::core::APP_NAME,
        options,
        Box::new(|cc| {
            let mut app = App::new(cc).ok_or("Sky Toybox needs a graphics card that wgpu can use")?;
            app.actions.extend(file.map(Action::Open));
            Ok(Box::new(app))
        }),
    );
    // Windows has no terminal to show this in.
    if let Err(e) = &ran {
        crate::core::crash::note(&format!("could not start: {e}"));
    }
    ran
}
