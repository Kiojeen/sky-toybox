//! The whole app without a window, for tests and screenshots.
//!
//! Frames are drawn by egui's own renderer on a headless device, so a picture shows what a
//! user sees. Set `SKY_SHOT_DIR` to keep the pictures; they show game content, so they stay
//! out of the repository. `SKY_SHOT_THEME` draws them in another theme.

use crate::app::App;
use crate::core::Prefs;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::path::Path;

pub struct Window {
    pub app: App,
    pub ctx: egui::Context,
    gpu: egui_wgpu::RenderState,
    pub size: Vec2,
    events: Vec<Event>,
    time: f64,
    freed: Vec<egui::TextureId>,
    /// The device and its font texture are shared, so one window draws at a time.
    _alone: std::sync::MutexGuard<'static, ()>,
}

impl Window {
    /// `None` without an install or a graphics device.
    pub fn open(name: &str, size: [f32; 2]) -> Option<Self> {
        static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let root = sky_data::testing::sky_root(name)?;
        let gpu = sky_render::headless::gpu()?;
        let ctx = egui::Context::default();
        let theme = std::env::var("SKY_SHOT_THEME").map(|t| sky_ui::UiThemeId::from_name(&t)).unwrap_or_default();
        let prefs = Prefs { sky_path: Some(root), theme, ..Prefs::default() };
        let app = App::with(&ctx, gpu.clone(), prefs);
        Some(Self { app, ctx, gpu, size: size.into(), events: Vec::new(), time: 0.0, freed: Vec::new(), _alone: alone })
    }

    /// Draws a frame and returns what to put on screen.
    pub fn frame(&mut self) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events: std::mem::take(&mut self.events),
            focused: true,
            max_texture_side: Some(8192),
            ..Default::default()
        };
        let Self { app, ctx, .. } = self;
        let mut out = ctx.run_ui(input, |ui| app.frame(ui));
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

    pub fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        }
        self.frames(2);
    }

    pub fn text(&mut self, s: &str) {
        self.events.push(Event::Text(s.into()));
        self.frames(2);
    }

    pub fn point(&mut self, at: impl Into<Pos2>) {
        self.events.push(Event::PointerMoved(at.into()));
        self.frames(2);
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
        let ppp = f64::from(self.ctx.pixels_per_point());
        let tabs = tree.nodes.iter().filter(|(_, n)| n.role() == egui::Role::Tab).filter_map(|(_, n)| n.bounds());
        tabs.map(|b| Pos2::new(((b.x0 + b.x1) * 0.5 / ppp) as f32, ((b.y0 + b.y1) * 0.5 / ppp) as f32)).collect()
    }

    fn seek(&mut self, label: &str, role: impl Fn(egui::Role) -> bool) -> Option<Pos2> {
        self.ctx.enable_accesskit();
        self.frame();
        let out = self.frame();
        let tree = out.platform_output.accesskit_update?;
        let mut best = None;
        for (_, n) in &tree.nodes {
            let name = n.label().or(n.value()).unwrap_or_default();
            if name == label && role(n.role()) && let Some(b) = n.bounds() {
                let c = Pos2::new(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);
                // Accesskit bounds are in pixels.
                best = Some((c.to_vec2() / self.ctx.pixels_per_point()).to_pos2());
            }
        }
        best
    }

    /// The next frame as pixels, written to `SKY_SHOT_DIR` when that is set.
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
        if let Some(dir) = std::env::var_os("SKY_SHOT_DIR") {
            sky_data::image::write_png(&Path::new(&dir).join(format!("{name}.png")), size[0], size[1], &px).unwrap();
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
            w.press(Key::Escape, Modifiers::NONE);
            w.app.actions.push(crate::core::Action::Shortcuts);
            w.frames(3);
            w.shot("shortcuts");
        }
    }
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
            w.frames(60);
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
            w.frames(60);
            w.shot(&format!("world-{}", tab.to_lowercase()));
        }
    }
}

/// Every section in a few other themes.
#[test]
fn every_section_in_other_themes() {
    use crate::core::{Action, Section};
    use sky_ui::UiThemeId::*;
    let Some(mut w) = Window::open("themes", SIZES[1].1) else { return };
    w.settle();
    w.app.actions.push(Action::Go(Section::World));
    w.app.actions.push(Action::UseLevel("Prairie_ButterflyFields".into()));
    w.frames(3);
    w.settle();
    w.frames(40);
    for theme in [CherryBlossom, Bubblegum, LavenderDream, DeepOcean] {
        w.app.prefs.theme = theme;
        sky_ui::apply_scaled(&w.ctx, 13.0, 1.0, theme);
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
