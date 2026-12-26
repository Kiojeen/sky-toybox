//! The whole app without a window, for tests and screenshots.
//!
//! Frames are drawn by egui's own renderer on a headless device, so a picture shows what a
//! user sees. Set `TOYBOX_SHOT_DIR` to keep the pictures; they show game content, so they stay
//! out of the repository. `TOYBOX_SHOT_THEME` draws them in another theme.

use crate::app::App;
use crate::core::Prefs;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::path::Path;

mod robot;
mod small;

pub struct Window {
    pub app: App,
    pub ctx: egui::Context,
    gpu: egui_wgpu::RenderState,
    pub size: Vec2,
    /// Whether the window has the keyboard. It has, unless a test says it has not.
    pub focused: bool,
    /// Whether files are held over the window, as when dragging them in from a file manager.
    pub hovering: bool,
    events: Vec<Event>,
    time: f64,
    freed: Vec<egui::TextureId>,
    /// The longest frame in milliseconds since this was last set to nothing.
    worst: f64,
    /// The device and its font texture are shared, so one window draws at a time.
    _alone: std::sync::MutexGuard<'static, ()>,
}

impl Window {
    /// `None` without an install or a graphics device.
    pub fn open(name: &str, size: [f32; 2]) -> Option<Self> {
        static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let root = data::testing::game_root(name)?;
        let gpu = render::headless::gpu()?;
        let ctx = egui::Context::default();
        let theme = std::env::var("TOYBOX_SHOT_THEME").map(|t| ui::UiThemeId::from_name(&t)).unwrap_or_default();
        let prefs = Prefs { game_path: Some(root), theme, detail: crate::stage::detail::Detail::Full, ..Prefs::default() };
        let app = App::with(&ctx, gpu.clone(), prefs);
        Some(Self { app, ctx, gpu, size: size.into(), focused: true, hovering: false, events: Vec::new(), time: 0.0, freed: Vec::new(), worst: 0.0, _alone: alone })
    }

    /// Draws a frame and returns what to put on screen.
    pub fn frame(&mut self) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events: std::mem::take(&mut self.events),
            focused: self.focused,
            hovered_files: if self.hovering { vec![egui::HoveredFile::default()] } else { Vec::new() },
            max_texture_side: Some(8192),
            ..Default::default()
        };
        let Self { app, ctx, .. } = self;
        let began = std::time::Instant::now();
        let mut out = ctx.run_ui(input, |ui| app.frame(ui));
        self.worst = self.worst.max(began.elapsed().as_secs_f64() * 1000.0);
        // Textures are uploaded even for frames nobody looks at, or later ones would miss them.
        let mut r = self.gpu.renderer.write();
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                r.update_texture(&self.gpu.device, &self.gpu.queue, *id, delta);
            }
        }
        // This frame may still be drawn from them, so they go with the next one.
        for id in self.freed.drain(..) {
            r.free_texture(&id);
        }
        self.freed.extend(out.textures_delta.free.iter().copied());
        out.textures_delta.clear();
        // Two controls with one name steal each other's clicks; egui writes it over them.
        for s in &out.shapes {
            if let egui::Shape::Text(t) = &s.shape {
                assert!(!t.galley.text().contains("use of widget ID"), "{} at {:?}", t.galley.text(), t.pos);
            }
        }
        out
    }

    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// Runs frames until the game is read and nothing works in the background.
    pub fn settle(&mut self) {
        let start = std::time::Instant::now();
        loop {
            self.frame();
            if !self.app.lib.is_loading() && self.app.jobs.running().is_empty() {
                break;
            }
            assert!(start.elapsed().as_secs() < 180, "still busy: {:?}", self.app.jobs.running().iter().map(|j| &j.0).collect::<Vec<_>>());
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        self.frames(4);
    }

    /// Gives the small pictures in lists time to be drawn and come back from the GPU.
    pub fn pictures(&mut self) {
        for _ in 0..60 {
            self.frame();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    pub fn press(&mut self, key: Key, modifiers: Modifiers) {
        // A chord is the key with the modifiers down, so that shortcuts for the bare key stay out
        // of it as they do on a real keyboard.
        if modifiers != Modifiers::NONE {
            self.events.push(Event::ModifiersChanged(modifiers));
        }
        for pressed in [true, false] {
            self.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        }
        self.frames(2);
        if modifiers != Modifiers::NONE {
            self.events.push(Event::ModifiersChanged(Modifiers::NONE));
            self.frame();
        }
    }

    /// Keeps a key down for some frames.
    pub fn hold(&mut self, key: Key, frames: usize) {
        self.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        self.wait(frames);
        self.events.push(Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
        self.frames(2);
    }

    /// Keeps several keys down together for `frames` frames, as when running and jumping.
    pub fn hold_keys(&mut self, keys: &[Key], frames: usize) {
        for &key in keys {
            self.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        }
        self.wait(frames);
        for &key in keys {
            self.events.push(Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
        }
        self.frames(2);
    }

    /// Frames at the speed a screen shows them, for what moves with the clock.
    pub fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame();
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    }

    pub fn text(&mut self, s: &str) {
        self.event(Event::Text(s.into()));
    }

    /// Anything else the system sends, such as copying and pasting.
    pub fn event(&mut self, e: Event) {
        self.events.push(e);
        self.frames(2);
    }

    /// Gives the next frame an event, without running it.
    pub fn queue(&mut self, e: Event) {
        self.events.push(e);
    }

    pub fn point(&mut self, at: impl Into<Pos2>) {
        self.events.push(Event::PointerMoved(at.into()));
        self.frames(2);
    }

    pub fn wheel(&mut self, by: f32) {
        let modifiers = Modifiers::NONE;
        self.events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, by),
            phase: egui::TouchPhase::Move,
            modifiers,
            source: egui::MouseWheelSource::Wheel,
        });
        // It glides there.
        self.frames(12);
    }

    pub fn click(&mut self, at: impl Into<Pos2>) {
        let pos = at.into();
        self.point(pos);
        for pressed in [true, false] {
            self.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            self.frame();
        }
        self.frames(2);
    }

    pub fn right_click(&mut self, at: impl Into<Pos2>) {
        let pos = at.into();
        self.point(pos);
        for pressed in [true, false] {
            self.events.push(Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
            self.frame();
        }
        self.frames(2);
    }

    /// Presses at `at`, keeps the button down for `secs` of frames and lets go.
    pub fn press_long(&mut self, at: impl Into<Pos2>, secs: f64) {
        let pos = at.into();
        self.point(pos);
        self.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        self.frames((secs * 60.0).round() as usize);
        self.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        self.frames(3);
    }

    /// Presses at `from`, moves to `to` over a few frames and lets go.
    pub fn drag(&mut self, from: impl Into<Pos2>, to: impl Into<Pos2>) {
        let (from, to) = (from.into(), to.into());
        self.point(from);
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.events.push(button(from, true));
        self.frame();
        for i in 1..=8 {
            self.events.push(Event::PointerMoved(from + (to - from) * (i as f32 / 8.0)));
            self.frame();
        }
        self.events.push(button(to, false));
        self.frames(3);
    }

    /// Clicks the widget that says `label`, as a screen reader would name it.
    pub fn hit(&mut self, label: &str) {
        let at = self.find(label).unwrap_or_else(|| panic!("nothing on screen is called {label:?}"));
        self.click(at);
    }

    /// Opens the panel called `title`, which may share its name with a heading.
    pub fn tab(&mut self, title: &str) {
        let at = self.seek(title, |r| r == egui::Role::Tab).unwrap_or_else(|| panic!("no panel is called {title:?}"));
        self.click(at);
    }

    /// The middle of the widget that says `label`.
    pub fn find(&mut self, label: &str) -> Option<Pos2> {
        self.seek(label, |_| true)
    }

    /// The middle of every panel tab on screen.
    pub fn tabs(&mut self) -> Vec<Pos2> {
        self.ctx.enable_accesskit();
        self.frame();
        let Some(tree) = self.frame().platform_output.accesskit_update else { return Vec::new() };
        let tabs = tree.nodes.iter().filter(|(_, n)| n.role() == egui::Role::Tab).filter_map(|(_, n)| n.bounds());
        tabs.map(|b| Pos2::new(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)).collect()
    }

    /// What the widget with the keyboard's focus is called.
    pub fn focused(&mut self) -> Option<String> {
        self.ctx.enable_accesskit();
        self.frame();
        let tree = self.frame().platform_output.accesskit_update?;
        let (_, n) = tree.nodes.iter().find(|(id, _)| *id == tree.focus)?;
        n.label().or(n.value()).map(str::to_owned)
    }

    /// What everything on screen is called, with its role.
    fn names(&mut self) -> Vec<String> {
        self.ctx.enable_accesskit();
        self.frame();
        let Some(tree) = self.frame().platform_output.accesskit_update else { return Vec::new() };
        let name = |n: &egui::accesskit::Node| n.label().or(n.value()).map(|l| format!("{:?}:{l}", n.role()));
        tree.nodes.iter().filter_map(|(_, n)| name(n)).filter(|n| !n.starts_with("TextRun")).collect()
    }

    pub fn seek(&mut self, label: &str, role: impl Fn(egui::Role) -> bool) -> Option<Pos2> {
        self.ctx.enable_accesskit();
        self.frame();
        let out = self.frame();
        let tree = out.platform_output.accesskit_update?;
        let mut best = None;
        for (_, n) in &tree.nodes {
            let name = n.label().or(n.value()).unwrap_or_default();
            if name == label && role(n.role()) && let Some(b) = n.bounds() {
                best = Some(Pos2::new(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32));
            }
        }
        best
    }

    /// The next frame as pixels, written to `TOYBOX_SHOT_DIR` when that is set.
    pub fn shot(&mut self, name: &str) -> (u32, u32, Vec<u8>) {
        let out = self.frame();
        let ppp = out.pixels_per_point;
        let size = [(self.size.x * ppp) as u32, (self.size.y * ppp) as u32];
        let jobs = self.ctx.tessellate(out.shapes, ppp);
        let d = &self.gpu.device;
        let target = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("window"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.gpu.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let desc = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: ppp };
        let mut enc = d.create_command_encoder(&Default::default());
        let mut r = self.gpu.renderer.write();
        let extra = r.update_buffers(d, &self.gpu.queue, &mut enc, &jobs, &desc);
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("window"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            r.render(&mut pass.forget_lifetime(), &jobs, &desc);
        }
        let row = (size[0] * 4).next_multiple_of(256);
        let buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row) * u64::from(size[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            target.size(),
        );
        self.gpu.queue.submit(extra.into_iter().chain([enc.finish()]));
        buf.map_async(wgpu::MapMode::Read, .., |_| {});
        d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.get_mapped_range(..).unwrap();
        let mut px = Vec::with_capacity((size[0] * size[1] * 4) as usize);
        for y in 0..size[1] as usize {
            let at = y * row as usize;
            px.extend_from_slice(&data[at..at + size[0] as usize * 4]);
        }
        for a in px.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
        if let Some(dir) = std::env::var_os("TOYBOX_SHOT_DIR") {
            data::image::write_png(&Path::new(&dir).join(format!("{name}.png")), size[0], size[1], &px).unwrap();
        }
        (size[0], size[1], px)
    }
}

/// The three window sizes every screen is checked at.
pub const SIZES: [(&str, [f32; 2]); 3] = [("s", [1280.0, 720.0]), ("m", [1600.0, 900.0]), ("l", [2560.0, 1440.0])];

#[test]
fn the_shell_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("shell", size) else { return };
        w.settle();
        w.shot(&format!("home-{tag}"));
        if tag == "m" {
            w.press(Key::K, Modifiers::COMMAND);
            w.text("rain");
            w.shot("search");
            w.press(Key::Escape, Modifiers::NONE);
            w.app.actions.push(crate::core::Action::Preferences);
            w.frames(3);
            w.shot("preferences");
            w.hit("Look");
            w.shot("preferences-look");
            w.hit("Agents");
            w.shot("preferences-agents");
            w.press(Key::Escape, Modifiers::NONE);
            w.app.actions.push(crate::core::Action::Shortcuts);
            w.frames(3);
            w.shot("shortcuts");
            w.press(Key::Escape, Modifiers::NONE);
            w.app.actions.push(crate::core::Action::Tutorials);
            w.frames(3);
            w.shot("tutorials");
        }
    }
}

#[test]
fn the_shell_finds_commands_cycles_sections_and_shows_a_drop_target() {
    use crate::core::Section;
    let Some(mut w) = Window::open("shell-ux", SIZES[1].1) else { return };
    w.settle();
    // Commands that have a menu entry or a key are found by name and by what people call them.
    for (words, name) in [("save as", "Save as"), ("export", "Export"), ("redo", "Redo"), ("settings", "Preferences"), ("quit", "Quit")] {
        w.press(Key::K, Modifiers::COMMAND);
        w.text(words);
        w.frames(2);
        assert!(w.find(name).is_some(), "{words} did not find {name}");
        w.press(Key::Escape, Modifiers::NONE);
    }
    // The sections go round with Ctrl+Page down and Page up.
    assert_eq!(w.app.section, Section::Home);
    w.press(Key::PageDown, Modifiers::COMMAND);
    w.frames(2);
    assert_eq!(w.app.section, Section::Avatar);
    w.press(Key::PageUp, Modifiers::COMMAND);
    w.press(Key::PageUp, Modifiers::COMMAND);
    w.frames(2);
    assert_eq!(w.app.section, Section::Print);
    // Files held over the window say what they would do.
    let drawn = |w: &mut Window| {
        let out = w.frame();
        out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().starts_with("Drop a project")))
    };
    assert!(!drawn(&mut w));
    w.hovering = true;
    assert!(drawn(&mut w));
    w.shot("drop-target");
    w.hovering = false;
    assert!(!drawn(&mut w));
}

#[test]
fn avatar_at_every_size() {
    use crate::core::{Action, Section};
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("avatar", size) else { return };
        w.app.actions.push(Action::Go(Section::Avatar));
        w.settle();
        w.frames(40);
        w.shot(&format!("avatar-{tag}"));
        if tag != "m" {
            continue;
        }
        for tab in ["Suggest", "Looks", "Pose", "Style", "Light", "Capture"] {
            w.tab(tab);
            w.settle();
            w.pictures();
            w.shot(&format!("avatar-{}", tab.to_lowercase()));
        }
    }
}

#[test]
fn world_at_every_size() {
    use crate::core::{Action, Section};
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("world", size) else { return };
        w.app.actions.push(Action::Go(Section::World));
        w.settle();
        w.app.actions.push(Action::UseLevel("Prairie_ButterflyFields".into()));
        w.frames(3);
        w.settle();
        w.frames(40);
        w.shot(&format!("world-{tag}"));
        if tag != "m" {
            continue;
        }
        for tab in ["Props", "Camera"] {
            w.tab(tab);
            w.settle();
            w.pictures();
            w.shot(&format!("world-{}", tab.to_lowercase()));
        }
    }
}

/// Frame times in milliseconds: what the app does, then how long the graphics card takes after.
pub(crate) struct Times(Vec<(f64, f64)>);

impl Times {
    pub(crate) fn take(w: &mut Window, frames: usize, mut each: impl FnMut(&mut Window, usize)) -> Self {
        let mut out = Vec::new();
        for i in 0..frames {
            each(w, i);
            let t = std::time::Instant::now();
            let shown = w.frame();
            let _ = w.ctx.tessellate(shown.shapes, shown.pixels_per_point);
            let app = t.elapsed().as_secs_f64() * 1000.0;
            w.gpu.queue.submit([]);
            w.gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            out.push((app, t.elapsed().as_secs_f64() * 1000.0 - app));
        }
        Self(out)
    }

    pub(crate) fn say(&self, what: &str) {
        let of = |f: fn(&(f64, f64)) -> f64| {
            let mut v: Vec<f64> = self.0.iter().map(f).collect();
            v.sort_by(f64::total_cmp);
            format!("{:6.1} {:6.1} {:6.1}", v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1])
        };
        let slow: Vec<usize> = (0..self.0.len()).filter(|&i| self.0[i].0 + self.0[i].1 > 40.0).collect();
        println!("{what:<34} app {}   card {}   {slow:?}", of(|t| t.0), of(|t| t.1));
    }
}

/// Prints how long frames take in every section and panel: half, 95 in 100, and the longest.
#[test]
#[ignore = "measures"]
fn frame_times() {
    use crate::core::{Action, Section};
    let Some(mut w) = Window::open("frame times", [1920.0, 1080.0]) else { return };
    Times::take(&mut w, 200, |_, _| std::thread::sleep(std::time::Duration::from_millis(5))).say("starting");
    w.settle();
    let levels = std::env::var("TOYBOX_LEVELS").unwrap_or_else(|_| ",Rain_BlueBirdTheater,Prairie_ButterflyFields".into());
    for level in levels.split(',') {
        if !level.is_empty() {
            println!("\n{level}");
            w.app.actions.push(Action::Go(Section::World));
            w.app.actions.push(Action::UseLevel(level.into()));
            Times::take(&mut w, 120, |_, _| std::thread::sleep(std::time::Duration::from_millis(5))).say("loading");
            w.settle();
        }
        for section in Section::ALL {
            w.app.actions.push(Action::Go(section));
            Times::take(&mut w, 40, |_, _| ()).say(&format!("{section:?} opening"));
            w.settle();
            Times::take(&mut w, 60, |_, _| ()).say(&format!("{section:?}"));
            if !level.is_empty() {
                continue;
            }
            for i in 0..w.tabs().len() {
                // Closing one panel may hide another's tab.
                let Some(at) = w.tabs().get(i).copied() else { break };
                w.click(at);
                Times::take(&mut w, 60, |_, _| ()).say(&format!("{section:?} panel {i}"));
            }
        }
        w.app.actions.push(Action::Go(Section::World));
        w.settle();
        let view = Pos2::new(900.0, 500.0);
        w.point(view);
        w.events.push(Event::PointerButton { pos: view, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        Times::take(&mut w, 90, |w, i| w.events.push(Event::PointerMoved(view + Vec2::new(i as f32 * 3.0, 0.0)))).say("World, turning");
        w.events.push(Event::PointerButton { pos: view, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    }
}

/// Prints what every control is called, section by section: the names guides point at.
#[test]
#[ignore = "prints a list"]
fn names_on_screen() {
    use crate::core::{Action, Section};
    let Some(mut w) = Window::open("names", SIZES[1].1) else { return };
    w.settle();
    for section in Section::ALL {
        w.app.actions.push(Action::Go(section));
        w.frames(3);
        w.settle();
        if section == Section::Film {
            w.hit("New film");
            w.hit("Add this view as a shot");
        }
        for i in 0..w.tabs().len() {
            let Some(at) = w.tabs().get(i).copied() else { break };
            w.click(at);
            w.frames(20);
            let names = w.names();
            println!("\n== {section:?} {i}\n{}", names.join(" | "));
        }
        if w.tabs().is_empty() {
            println!("\n== {section:?}\n{}", w.names().join(" | "));
        }
    }
}

/// A picture of every section and each of its panels, for looking over the whole app.
#[test]
#[ignore = "writes pictures"]
fn every_section_and_panel() {
    use crate::core::{Action, Section};
    let Some(mut w) = Window::open("tour", SIZES[1].1) else { return };
    w.settle();
    for section in Section::ALL {
        w.app.actions.push(Action::Go(section));
        w.frames(3);
        w.settle();
        w.frames(20);
        let name = section.title().to_lowercase();
        w.shot(&format!("tour-{name}"));
        for (i, tab) in w.tabs().into_iter().enumerate() {
            w.click(tab);
            w.frames(20);
            w.shot(&format!("tour-{name}-{i}"));
        }
    }
}

/// Every section in a few other themes.
#[test]
fn every_section_in_other_themes() {
    use crate::core::{Action, Section};
    use ui::UiThemeId::*;
    let Some(mut w) = Window::open("themes", SIZES[1].1) else { return };
    w.settle();
    w.app.actions.push(Action::Go(Section::World));
    w.app.actions.push(Action::UseLevel("Prairie_ButterflyFields".into()));
    w.frames(3);
    w.settle();
    w.frames(40);
    for theme in [CherryBlossom, Bubblegum, LavenderDream, DeepOcean] {
        w.app.prefs.theme = theme;
        ui::apply_scaled(&w.ctx, 13.0, 1.0, theme);
        for section in Section::ALL {
            w.app.actions.push(Action::Go(section));
            w.frames(3);
            w.settle();
            w.frames(20);
            w.shot(&format!("theme-{}-{}", theme.name(), section.title().to_lowercase()));
        }
        w.app.actions.push(Action::Preferences);
        w.frames(3);
        w.hit("Look");
        w.shot(&format!("theme-{}-look", theme.name()));
        w.press(Key::Escape, Modifiers::NONE);
    }
}

/// Tiling desktops ignore the smallest size the window asks for, so every section has to cope
/// with any size: nothing may panic, however little is left to show.
#[test]
fn small_tiles_do_not_break_the_layout() {
    use crate::core::{Action, Section};
    for size in [[480.0, 527.0], [960.0, 263.0], [640.0, 1054.0], [960.0, 527.0], [240.0, 160.0]] {
        let Some(mut w) = Window::open("tiles", size) else { return };
        let tag = format!("{}x{}", size[0], size[1]);
        for section in Section::ALL {
            w.app.actions.push(Action::Go(section));
            w.frames(3);
            w.settle();
            w.shot(&format!("tile-{tag}-{}", section.title().to_lowercase()));
            for tab in w.tabs() {
                w.click(tab);
                w.frames(6);
            }
        }
        for a in [Action::Palette, Action::Preferences, Action::Shortcuts, Action::About] {
            w.app.actions.push(a);
            w.frames(4);
            w.press(Key::Escape, Modifiers::NONE);
        }
    }
}

#[test]
fn about_shows_the_maker_and_both_links() {
    use crate::core::Action;
    let Some(mut w) = Window::open("about", [1100.0, 700.0]) else { return };
    w.app.actions.push(Action::About);
    w.frames(6);
    w.shot("about");
    assert!(w.find("GitHub profile").is_some(), "the link to the profile is shown");
    assert!(w.find("Source code").is_some(), "the link to the source is shown");
    w.press(Key::Escape, Modifiers::NONE);
}

/// What each section costs per frame, and whether it asks for frames while nothing changes.
///
/// `cargo test --profile quick --lib -- --ignored --nocapture section_frame_costs`
#[test]
#[ignore = "a measurement"]
fn section_frame_costs() {
    let Some(mut w) = Window::open("section_frame_costs", [1600.0, 900.0]) else { return };
    let started = std::time::Instant::now();
    w.settle();
    eprintln!("open and settle {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
    eprintln!("{:<10} {:>8} {:>8} {:>8}  frames that ask for the next at once, of 120", "section", "mean ms", "p95 ms", "max ms");
    for section in crate::core::Section::ALL {
        let ctx = w.ctx.clone();
        w.app.go(&ctx, section);
        // A section may start work as it opens; let that finish before judging it idle.
        w.settle();
        w.frames(30);
        let (mut times, mut eager) = (Vec::new(), 0);
        for _ in 0..120 {
            let t = std::time::Instant::now();
            let out = w.frame();
            times.push(t.elapsed().as_secs_f64() * 1e3);
            let again = out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay.is_zero());
            eager += usize::from(again);
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        eprintln!("{:<10} {:>8.2} {:>8.2} {:>8.2}  {eager}", section.title(), mean, times[times.len() * 95 / 100], times[times.len() - 1]);
    }
}

/// What keeping the history costs on a long film, per frame and per step.
///
/// `cargo test --profile quick --lib -- --ignored --nocapture session_costs`
#[test]
#[ignore = "a measurement"]
fn session_costs() {
    use crate::core::{Action, Example};
    let Some(mut w) = Window::open("session_costs", [1600.0, 900.0]) else { return };
    w.settle();
    w.app.actions.push(Action::ExampleFilm(Example::Carried));
    w.frames(3);
    w.settle();
    let time = |what: &str, mut f: Box<dyn FnMut() + '_>| {
        for _ in 0..20 {
            f();
        }
        let t = std::time::Instant::now();
        for _ in 0..500 {
            f();
        }
        eprintln!("{what:<28} {:>8.1} us", t.elapsed().as_secs_f64() * 1e6 / 500.0);
    };
    let s = &mut w.app.session;
    time("record, nothing changed", Box::new(|| {
        s.record();
    }));
    time("is_dirty", Box::new(|| {
        std::hint::black_box(s.is_dirty());
    }));
    time("project clone", Box::new(|| {
        std::hint::black_box(s.project.clone());
    }));
    time("record, changed each time", Box::new(|| {
        s.project.film.shots[0].secs += 0.001;
        s.record();
    }));
    time("undo and redo", Box::new(|| {
        s.undo();
        s.redo();
    }));
    time("a whole frame", Box::new(|| {
        w.frame();
    }));
}
