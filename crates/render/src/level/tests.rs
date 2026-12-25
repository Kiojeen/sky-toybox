//! Tests that draw real levels. They pass quietly where there is no install or no GPU.

use data::game::ktx::Packed;
use super::scene::SceneData;
use super::*;
use glam::Vec2;
use data::game::Progress;
use data::game::env::environment_at;
use data::game::install::GameInstall;
use std::path::{Path, PathBuf};

pub struct Rig {
    pub install: GameInstall,
    pub gpu: egui_wgpu::RenderState,
    pub packed: Packed,
}

impl Rig {
    pub fn new(test: &str) -> Option<Self> {
        let root = data::testing::game_root(test)?;
        let gpu = crate::headless::gpu()?;
        let packed = Packed::of(gpu.device.features());
        Some(Self { install: GameInstall::open(&root).expect("install opens"), gpu, packed })
    }

    pub fn load(&self, level: &str) -> SceneData {
        let info = self.install.level(level).unwrap_or_else(|| panic!("no level {level}"));
        scene::load(&self.install, info, self.packed, &Progress::default()).expect("level loads")
    }

    pub fn renderer(&self, scene: &SceneData, (w, h): (u32, u32)) -> LevelRenderer {
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        let mut r = LevelRenderer::new(device, self.packed);
        r.upload_scene(device, queue, scene).expect("uploads");
        r.resize(device, w, h);
        r
    }

    pub fn capture(&self, r: &LevelRenderer) -> Vec<u8> {
        r.capture(&self.gpu.device, &self.gpu.queue).expect("reads back").2
    }
}

/// A free camera as the level explorer has it: 55 degrees high, near plane 0.1.
#[derive(Clone, Copy)]
pub struct Eye {
    pub at: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

impl Eye {
    /// Standing at the level's first spawn point.
    pub fn spawn(scene: &SceneData) -> Self {
        let p = scene.level.spawns.first().map_or((scene.bounds_min + scene.bounds_max) * 0.5, |s| s.position);
        Self { at: p + Vec3::Y * 1.6, yaw: 0.6, pitch: -0.05 }
    }

    /// The whole level from above.
    pub fn overview(scene: &SceneData) -> Self {
        let (lo, hi) = (scene.bounds_min, scene.bounds_max);
        let distance = ((hi - lo).length() * 0.5).max(1.0) / (55f32.to_radians() * 0.5).tan() * 1.1;
        let mut e = Self { at: Vec3::ZERO, yaw: 0.6, pitch: -0.35 };
        e.at = (lo + hi) * 0.5 - e.forward() * distance;
        e
    }

    fn forward(&self) -> Vec3 {
        Vec3::new(-self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), -self.yaw.cos() * self.pitch.cos())
    }
}

/// Draws one frame with `change` applied to a plain live input: the level as it starts.
pub fn draw(rig: &Rig, r: &mut LevelRenderer, scene: &SceneData, eye: Eye, change: impl FnOnce(&mut FrameInput)) {
    let hidden: Vec<bool> = scene.objects.iter().map(|o| !scene.level.objects[o.object].enabled).collect();
    draw_some(rig, r, scene, eye, &hidden, &[], change);
}

/// [`draw`] with a choice of hidden and highlighted objects.
pub fn draw_some(
    rig: &Rig,
    r: &mut LevelRenderer,
    scene: &SceneData,
    eye: Eye,
    hidden: &[bool],
    selected: &[usize],
    change: impl FnOnce(&mut FrameInput),
) {
    let (w, h) = r.targets.as_ref().map(|t| (t.width, t.height)).expect("sized");
    with_input(scene, (w, h), eye, hidden, selected, |mut input| {
        change(&mut input);
        let cmd = r.render(&rig.gpu.device, &rig.gpu.queue, &input).expect("sized");
        rig.gpu.queue.submit([cmd]);
    });
}

/// Hands `f` a live input for `eye`, with the level's own environment there.
fn with_input<T>(
    scene: &SceneData,
    (w, h): (u32, u32),
    eye: Eye,
    hidden: &[bool],
    selected: &[usize],
    f: impl FnOnce(FrameInput) -> T,
) -> T {
    let level = &scene.level;
    let level_env = environment_at(&level.env, &level.env_zones, eye.at);
    let env = level_env.derived_at(eye.at.y);
    f(FrameInput {
        view: Mat4::look_to_rh(eye.at, eye.forward(), Vec3::Y),
        proj: Mat4::perspective_infinite_reverse_rh(55f32.to_radians(), w as f32 / h as f32, 0.1),
        eye: eye.at,
        env: &env,
        atmosphere_density: level_env.atmosphere_density,
        sun_size: level_env.sun_size,
        sun_intensity: level_env.sun_intensity,
        fog_density: level_env.fog_density_uniform(),
        fog_height: level_env.fog_height,
        time: 10.0,
        dt: 1.0,
        mode: FrameMode::Live,
        auto_exposure: true,
        exposure_at_once: false,
        taa: true,
        screen_reflections: true,
        undulation: level_env.undulation_scale,
        exposure: level_env.exposure,
        bloom: level_env.bloom,
        bloom_over: level_env.bloom_over,
        cheap_fog: level_env.cheap_fog,
        fog: true,
        show_disabled: true,
        show_clouds: true,
        show_water: true,
        show_plants: true,
        show_terrain: true,
        hidden,
        hidden_layers: &[],
        selected,
        casters: &[],
    })
}

pub fn target_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target").join(name);
    std::fs::create_dir_all(&dir).expect("target is writable");
    dir
}

pub fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).expect("creates")), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().and_then(|mut w| w.write_image_data(rgba)).expect("writes");
}

pub fn read_png(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?)).read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

/// How two pictures differ: mean absolute difference, the largest one, and the share of pixels
/// off by more than 8 of 255 in any channel.
pub fn difference(a: &[u8], b: &[u8]) -> (f64, u8, f64) {
    assert_eq!(a.len(), b.len());
    let (mut sum, mut max, mut off) = (0u64, 0u8, 0usize);
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let d: [u8; 3] = std::array::from_fn(|c| a[c].abs_diff(b[c]));
        sum += d.iter().map(|&d| d as u64).sum::<u64>();
        let m = d.into_iter().max().unwrap_or(0);
        max = max.max(m);
        off += usize::from(m > 8);
    }
    let n = a.len() / 4;
    (sum as f64 / (n * 3) as f64, max, off as f64 / n as f64)
}

/// Levels and views to hold against Sky Map Loader's `--snapshot` (`<level>_<view>_ref.png`).
const COMPARE: &str = "CandleSpace:spawn,Dawn:spawn,Dawn:overview,Prairie_Island:spawn,Prairie_Island:overview,\
Prairie_ButterflyFields:overview,DayHubCave:spawn,Rain:spawn,Sunset:spawn,Dusk:spawn,DuskMid:spawn,Night:spawn,\
NightDesert:spawn,StormStart:spawn,MainStreet:spawn";

#[test]
#[ignore = "draws many levels; compares with reference pictures in target/level_compare"]
fn compare_with_references() {
    let Some(rig) = Rig::new("compare_with_references") else {
        return;
    };
    let dir = target_dir("level_compare");
    let list = std::env::var("TOYBOX_COMPARE").unwrap_or_else(|_| COMPARE.into());
    for name in list.split(',') {
        let (level, view) = name.split_once(':').unwrap_or((name, "spawn"));
        if rig.install.level(level).is_none() {
            eprintln!("{level}: not in this install");
            continue;
        }
        let scene = rig.load(level);
        let mut r = rig.renderer(&scene, (1280, 720));
        let eye = if view == "overview" { Eye::overview(&scene) } else { Eye::spawn(&scene) };
        // As the snapshots do: enough frames for exposure and anti-aliasing to settle.
        for i in 0..32 {
            draw(&rig, &mut r, &scene, eye, |f| f.dt = if i == 0 { 0.0 } else { 1.0 });
        }
        let live = rig.capture(&r);
        write_png(&dir.join(format!("{level}_{view}_ours.png")), 1280, 720, &live);
        draw(&rig, &mut r, &scene, eye, |f| f.mode = FrameMode::Still { samples: 8 });
        let still = rig.capture(&r);
        write_png(&dir.join(format!("{level}_{view}_still.png")), 1280, 720, &still);
        let d = |other: &[u8]| {
            let (mean, max, off) = difference(&live, other);
            format!("mean {mean:.3} max {max:>3} off {:.3}%", off * 100.0)
        };
        let reference = match read_png(&dir.join(format!("{level}_{view}_ref.png"))) {
            Some((1280, 720, rgba)) => d(&rgba),
            _ => "no reference".into(),
        };
        eprintln!("{name:<34} reference: {reference:<38} own still: {}", d(&still));
    }
}

/// Clouds traced for one pixel in four look like clouds traced for all, and do not flicker.
#[test]
fn clouds_of_one_pixel_in_four_look_the_same() {
    let Some(rig) = Rig::new("clouds_of_one_pixel_in_four_look_the_same") else {
        return;
    };
    let dir = target_dir("cloud_compare");
    let list = std::env::var("TOYBOX_COMPARE").unwrap_or_else(|_| format!("{SMALL}:overview"));
    for name in list.split(',') {
        let (level, view) = name.split_once(':').unwrap_or((name, "spawn"));
        let scene = rig.load(level);
        let (w, h) = (1280, 720);
        let mut r = rig.renderer(&scene, (w, h));
        let eye = if view == "overview" { Eye::overview(&scene) } else { Eye::spawn(&scene) };
        let mut last = |quarter: bool| {
            r.restart();
            r.quarter_clouds = quarter;
            for i in 0..40 {
                draw(&rig, &mut r, &scene, eye, |f| f.dt = if i == 0 { 0.0 } else { 1.0 });
            }
            let one = rig.capture(&r);
            let shifts = (0..4).map(|_| {
                draw(&rig, &mut r, &scene, eye, |_| ());
                difference(&one, &rig.capture(&r))
            });
            let flicker = shifts.map(|d| d.0).fold(0.0, f64::max);
            (one, flicker)
        };
        let ((all, calm), (quarter, flicker)) = (last(false), last(true));
        write_png(&dir.join(format!("{level}_{view}_all.png")), w, h, &all);
        write_png(&dir.join(format!("{level}_{view}_quarter.png")), w, h, &quarter);
        let (mean, max, off) = difference(&all, &quarter);
        eprintln!("{name:<34} mean {mean:.3} max {max} off {:.2}%, flicker {calm:.3} and {flicker:.3}", off * 100.0);
        assert!(mean < 1.0 && off < 0.04, "{name}: mean {mean}, off {off}");
        assert!(flicker < calm + 0.4, "{name}: {calm} to {flicker}");
    }
}

/// A level small enough for every test run, with water and clouds.
const SMALL: &str = "Prairie_Island";

#[test]
fn stills_depend_on_their_input_alone() {
    let Some(rig) = Rig::new("stills_depend_on_their_input_alone") else {
        return;
    };
    let scene = rig.load(SMALL);
    let mut r = rig.renderer(&scene, (320, 180));
    let eye = Eye::overview(&scene);
    let still = |f: &mut FrameInput, time: f32| {
        f.mode = FrameMode::Still { samples: 4 };
        f.time = time;
    };
    draw(&rig, &mut r, &scene, eye, |f| still(f, 3.0));
    let first = rig.capture(&r);
    // Something else entirely in between: another place, time and mode.
    for t in 0..5 {
        draw(&rig, &mut r, &scene, Eye::spawn(&scene), |f| f.time = 40.0 + t as f32);
    }
    draw(&rig, &mut r, &scene, eye, |f| still(f, 7.0));
    let later = rig.capture(&r);
    draw(&rig, &mut r, &scene, eye, |f| still(f, 3.0));
    assert!(rig.capture(&r) == first, "the same input gives the same picture");
    assert!(later != first, "time moves water and clouds");
}

#[test]
fn a_restarted_live_run_repeats_itself() {
    let Some(rig) = Rig::new("a_restarted_live_run_repeats_itself") else {
        return;
    };
    let scene = rig.load(SMALL);
    let mut r = rig.renderer(&scene, (320, 180));
    let mut run = || {
        r.restart();
        for i in 0..6 {
            let mut eye = Eye::overview(&scene);
            eye.yaw += i as f32 * 0.01;
            draw(&rig, &mut r, &scene, eye, |f| (f.time, f.dt) = (i as f32 / 30.0, 1.0 / 30.0));
        }
        rig.capture(&r)
    };
    let first = run();
    assert!(run() == first);
}

#[test]
fn hiding_moving_and_probing_objects() {
    let Some(rig) = Rig::new("hiding_moving_and_probing_objects") else {
        return;
    };
    let (device, queue) = (&rig.gpu.device, &rig.gpu.queue);
    let scene = rig.load(SMALL);
    let mut r = rig.renderer(&scene, (320, 180));
    // Straight down on the biggest terrain-material object (drawn through the terrain pipeline)
    // and the biggest plain one.
    let biggest = |terrain: bool| {
        let size = |i: &usize| (scene.objects[*i].world_max - scene.objects[*i].world_min).length();
        (0..scene.objects.len())
            .filter(|&i| {
                let o = &scene.level.objects[scene.objects[i].object];
                scene.objects[i].terrain == terrain && o.enabled && !o.is_cloud && o.family == data::game::level::ShaderFamily::Lit
            })
            .max_by(|a, b| size(a).total_cmp(&size(b)))
    };
    for object in [biggest(true), biggest(false)].into_iter().flatten() {
        let o = &scene.objects[object];
        let (lo, hi) = (o.world_min, o.world_max);
        let centre = (lo + hi) * 0.5;
        let eye = Eye { at: Vec3::new(centre.x, hi.y + (hi - lo).length(), centre.z + 0.01), yaw: 0.0, pitch: -1.55 };
        let still = |f: &mut FrameInput| {
            f.mode = FrameMode::Still { samples: 1 };
            f.show_clouds = false;
            f.fog = false;
        };
        let mut only = vec![true; scene.objects.len()];
        only[object] = false;
        let shot = |r: &mut LevelRenderer, hidden: &[bool], selected: &[usize]| {
            draw_some(&rig, r, &scene, eye, hidden, selected, |f| {
                still(f);
                (f.show_terrain, f.show_water) = (false, false);
            });
            rig.capture(r)
        };
        let all_hidden = vec![true; scene.objects.len()];
        let empty = shot(&mut r, &all_hidden, &[]);
        let shown = shot(&mut r, &only, &[]);
        assert!(difference(&empty, &shown).2 > 0.01, "object {object} is drawn");
        assert!(shot(&mut r, &only, &[object]) != shown, "object {object} is highlighted");
        assert!(shot(&mut r, &only, &[]) == shown, "and back");
        // Some pixel of the object lies inside its box.
        let hit = (0..81)
            .filter_map(|i| r.surface_point(device, queue, Vec2::new(0.1 + (i % 9) as f32 * 0.1, 0.1 + (i / 9) as f32 * 0.1)))
            .next()
            .expect("the object is hit");
        let slack = (hi - lo).length() * 0.02;
        assert!((hit.cmpge(lo - slack) & hit.cmple(hi + slack)).all(), "{hit} in {lo}..{hi}");
        let model = scene.level.objects[o.object].transform;
        r.set_object_model(queue, object, Mat4::from_translation(Vec3::X * 1.0e5) * model);
        assert!(shot(&mut r, &only, &[]) == empty, "object {object} moved away");
        r.set_object_model(queue, object, model);
        assert!(shot(&mut r, &only, &[]) == shown, "object {object} came back");
    }
}

/// Colour and depth targets as the stage has them (standard depth, ten host units per level
/// unit), in a size whose rows need no padding.
struct Host {
    color: wgpu::Texture,
    depth: wgpu::Texture,
    proj: Mat4,
}

impl Host {
    const SIZE: [u32; 2] = [320, 180];

    fn new(device: &wgpu::Device) -> Self {
        let texture = |format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: Self::SIZE[0], height: Self::SIZE[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        Self {
            color: texture(wgpu::TextureFormat::Rgba8UnormSrgb),
            depth: texture(wgpu::TextureFormat::Depth32Float),
            proj: Mat4::perspective_rh(55f32.to_radians(), 16.0 / 9.0, 0.2, 50_000.0),
        }
    }

    fn draw(&self, rig: &Rig, r: &mut LevelRenderer, scene: &SceneData, eye: Eye, mode: FrameMode) {
        let (device, queue) = (&rig.gpu.device, &rig.gpu.queue);
        let mut encoder = device.create_command_encoder(&Default::default());
        let target = HostTarget {
            color: &self.color.create_view(&Default::default()),
            format: self.color.format(),
            depth: &self.depth.create_view(&Default::default()),
            depth_format: self.depth.format(),
            sample_count: 1,
            size: Self::SIZE,
            depth_proj: self.proj,
            units_per_level: 10.0,
            transparent_sky: false,
            max_surface_depth: 1.0,
            encoded_output: false,
        };
        let drew = with_input(scene, (Self::SIZE[0], Self::SIZE[1]), eye, &[], &[], |mut f| {
            f.mode = mode;
            // Their surface is traced through noise, so it never repeats to the last digit.
            // Blades of grass are thinner than a pixel, so theirs does not either.
            (f.show_clouds, f.show_plants) = (false, false);
            r.render_into(device, queue, &mut encoder, &f, &target)
        });
        assert!(drew);
        queue.submit([encoder.finish()]);
    }

    fn read(&self, rig: &Rig, texture: &wgpu::Texture) -> Vec<u8> {
        let (device, queue) = (&rig.gpu.device, &rig.gpu.queue);
        let [w, h] = Self::SIZE;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (w * h * 4) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            },
            texture.size(),
        );
        queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("maps"));
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        buffer.slice(..).get_mapped_range().expect("mapped").to_vec()
    }

    /// How far away each pixel's surface is, in level units; infinite for sky.
    fn distances(&self, rig: &Rig) -> Vec<f32> {
        let p = self.proj;
        let rows = [p.z_axis.z, p.w_axis.z, p.z_axis.w, p.w_axis.w];
        let depth = self.read(rig, &self.depth);
        depth
            .as_chunks::<4>()
            .0
            .iter()
            .map(|d| f32::from_le_bytes(*d))
            .map(|d| if d >= 1.0 { f32::INFINITY } else { view_distance(rows, d) / 10.0 })
            .collect()
    }
}

#[test]
fn a_host_gets_the_same_picture_and_a_steady_depth() {
    let Some(rig) = Rig::new("a_host_gets_the_same_picture_and_a_steady_depth") else {
        return;
    };
    let scene = rig.load(SMALL);
    let mut r = rig.renderer(&scene, (Host::SIZE[0], Host::SIZE[1]));
    let host = Host::new(&rig.gpu.device);
    let eye = Eye::spawn(&scene);
    host.draw(&rig, &mut r, &scene, eye, FrameMode::Still { samples: 4 });
    let (mean, max, _) = difference(&rig.capture(&r), &host.read(&rig, &host.color));
    assert!(max <= 1, "mean {mean}, max {max}");
    let still = host.distances(&rig);
    for (i, d) in still.iter().enumerate().step_by(997) {
        let (x, y) = (i as u32 % Host::SIZE[0], i as u32 / Host::SIZE[0]);
        let uv = Vec2::new((x as f32 + 0.5) / Host::SIZE[0] as f32, (y as f32 + 0.5) / Host::SIZE[1] as f32);
        let point = r.surface_point(&rig.gpu.device, &rig.gpu.queue, uv);
        // Past the host's far plane everything is as far as the sky.
        let want = point.map(|p| (p - eye.at).dot(eye.forward())).filter(|d| *d < 4990.0).unwrap_or(f32::INFINITY);
        assert!(want == *d || (want - d).abs() < want * 0.01, "{x},{y}: {d} for {want}");
    }
    // Live frames jitter for anti-aliasing; what the host draws over them must not.
    for frame in 0..9 {
        host.draw(&rig, &mut r, &scene, eye, FrameMode::Live);
        let live = host.distances(&rig);
        let off = live.iter().zip(&still).filter(|(a, b)| a != b && (a.is_infinite() || b.is_infinite() || (*a - *b).abs() >= *b * 0.002)).count();
        let share = off as f64 / still.len() as f64;
        // Without the correction in composite.wgsl this is up to two thirds.
        assert!(share < 0.06, "frame {frame}: {:.1}% of the depth moved", share * 100.0);
    }
}

#[test]
fn loading_reports_progress_and_stops() {
    let Some(root) = data::testing::game_root("loading_reports_progress_and_stops") else {
        return;
    };
    let install = GameInstall::open(&root).expect("install opens");
    let info = install.level(SMALL).expect("level exists");
    let progress = Progress::default();
    let (mut seen, mut last) = (0, 0.0);
    std::thread::scope(|s| {
        let job = s.spawn(|| scene::load(&install, info, Packed::ALL, &progress).map(|_| ()));
        while !job.is_finished() {
            let f = progress.fraction();
            assert!(f >= last, "went back from {last} to {f}");
            seen += usize::from(f > last);
            last = f;
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        job.join().expect("no panic").expect("loads");
    });
    assert_eq!(progress.fraction(), 1.0);
    assert!(seen > 3, "only {seen} updates");

    let progress = Progress::default();
    let error = std::thread::scope(|s| {
        let job = s.spawn(|| scene::load(&install, info, Packed::ALL, &progress).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(5));
        progress.request_cancel();
        job.join().expect("no panic").expect_err("cancelled")
    });
    assert!(format!("{error:#}").contains("cancelled"), "{error:#}");
}

#[test]
#[ignore = "loads every level of the game"]
fn every_level_loads() {
    let Some(rig) = Rig::new("every_level_loads") else {
        return;
    };
    let mut failures = Vec::new();
    for info in &rig.install.levels {
        let scene = match scene::load(&rig.install, info, rig.packed, &Progress::default()) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("{}: {e:#}", info.id));
                continue;
            }
        };
        let mut r = rig.renderer(&scene, (320, 180));
        draw(&rig, &mut r, &scene, Eye::overview(&scene), |f| f.mode = FrameMode::Still { samples: 1 });
        let _ = rig.capture(&r);
        if !scene.bounds_min.cmple(scene.bounds_max).all() {
            failures.push(format!("{}: empty bounds", info.id));
        }
        let missing = scene.missing_meshes + scene.missing_textures;
        let cloud = scene.clouds.as_ref().map_or(String::new(), |c| format!("clouds {} @ {:.2} m", c.dims, c.voxel));
        eprintln!("{:<32} {:>5} objects {:>4} textures {missing:>3} missing {cloud}", info.id, scene.objects.len(), scene.textures.len());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Ground level pictures for judging grass and lights. `TOYBOX_LEVELS` picks the levels,
/// `TOYBOX_SPOT` a patch of plants and `TOYBOX_AT=x,y,z,far` a place
/// and how far to stand from it.
#[test]
#[ignore = "for looking at"]
fn ground_pictures() {
    let Some(rig) = Rig::new("ground_pictures") else { return };
    let dir = target_dir("shots-ground");
    let only = std::env::var("TOYBOX_SPOT").ok().and_then(|s| s.parse::<usize>().ok());
    let at = std::env::var("TOYBOX_AT").ok().and_then(|s| {
        let v: Vec<f32> = s.split(',').filter_map(|n| n.parse().ok()).collect();
        <[f32; 4]>::try_from(v).ok()
    });
    let levels = std::env::var("TOYBOX_LEVELS").unwrap_or_else(|_| "Prairie_ButterflyFields,Rain,DayEnd".into());
    for name in levels.split(',') {
        let scene = rig.load(name);
        let mut r = rig.renderer(&scene, (960, 540));
        for (n, yaw) in [0.6f32, 2.2, 3.7, 5.2, 1.4, 3.0].into_iter().enumerate() {
            let mut eye = Eye { yaw, pitch: -0.18, ..Eye::spawn(&scene) };
            if let Some([x, y, z, back]) = at {
                eye.pitch = 0.0;
                eye.at = Vec3::new(x, y, z) - eye.forward() * back;
            }
            if let Some(p) = only.and_then(|i| scene.level.plants.get(i + n)) {
                eye.at = p.center - eye.forward() * 5.0 + Vec3::Y * 0.5;
            }
            for _ in 0..12 {
                draw(&rig, &mut r, &scene, eye, |i| i.show_disabled = false);
            }
            write_png(&dir.join(format!("{name}-{n}.png")), 960, 540, &rig.capture(&r));
        }
    }
}

/// The portals of Home stand in front of their gates and show a picture of the world beyond.
#[test]
fn home_has_its_portals() {
    let Some(rig) = Rig::new("home_has_its_portals") else { return };
    let scene = rig.load("CandleSpace");
    let portals = scene.objects.iter().filter(|o| scene.level.objects[o.object].mesh == data::game::level::PORTAL_CARD).count();
    assert_eq!(portals, 7, "one for each world, and not the ones with pictures that are not here");
}
