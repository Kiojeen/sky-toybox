//! The whole way from a running program to a world in the app, with a stand-in for the game: a
//! program that draws part of a level with the game's own shaders and files, and a few things
//! that are not in the level. The test knows where everything is, so it can check each vertex.

mod card;

use ash::vk;
use card::{Buffer, Card, Given, Program, Reads, code};
use data::game::install::{GameInstall, resolve_assets_dir};
use data::game::level::{Level, ShaderFamily};
use data::game::mesh::{self, Mesh};
use glam::{Mat4, Vec2, Vec3};
use live::pictures::Pictures;
use live::session::{Level as Shown, Session, Status};
use live::shaders::{Library, Meaning, Reflection, files};
use live::world::{LevelIndex, Moment, Picture, Placed};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CHILD: &str = "TOYBOX_TEST_GAME";
const SCREEN: [u32; 2] = [1280, 720];

/// Something the stand-in draws.
struct Thing {
    shader: &'static str,
    mesh: Arc<Mesh>,
    model: Mat4,
    /// Name in the shader, name in the install.
    textures: Vec<(&'static str, String)>,
    /// Its number in the level, and whether it stands where the level has it.
    object: Option<(usize, bool)>,
    /// The program writes its vertices anew for every frame, already in the world.
    soft: bool,
    blends: bool,
}

struct World {
    install: GameInstall,
    level: Vec<Placed>,
    things: Vec<Thing>,
    eye: Vec3,
    view: Mat4,
    proj: Mat4,
}

/// What the test and the program it starts agree on.
fn world(root: &Path) -> World {
    let install = GameInstall::open(root).unwrap();
    let info = install.level("CandleSpace").or(install.levels.first()).unwrap().clone();
    let level = Level::load(&info).unwrap();
    let mut meshes: HashMap<&str, Option<Arc<Mesh>>> = HashMap::new();
    let mut placed = Vec::new();
    let mut things = Vec::new();
    for (object, o) in level.objects.iter().enumerate().filter(|(_, o)| o.family == ShaderFamily::Lit && o.terrain_material.is_none()) {
        let load = || install.mesh_path(&o.mesh).and_then(|p| mesh::load(p).ok()).filter(|m| !m.indices.is_empty()).map(Arc::new);
        let Some(mesh) = meshes.entry(&o.mesh).or_insert_with(load).clone() else { continue };
        let corners = (0..8).map(|i| [i & 1, i >> 1 & 1, i >> 2].map(|b| b as f32)).map(|b| mesh.bbox_min + Vec3::from(b) * (mesh.bbox_max - mesh.bbox_min));
        let (min, max) = corners.map(|c| o.transform.transform_point3(c)).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), p| (a.min(p), b.max(p)));
        placed.push(Placed { object, transform: o.transform, indices: mesh.indices.len() as u32, min, max });
        if things.len() < 40 {
            let textures = o.params.diffuse1.iter().filter(|n| install.image_path(n).is_some()).map(|n| ("u_diffuse1Tex", n.clone())).collect();
            things.push(Thing { shader: "MeshSh", mesh, model: o.transform, textures, object: Some((object, true)), soft: false, blends: false });
        }
    }
    assert!(things.len() > 10, "{} objects to draw", things.len());
    // One of them has been pushed aside.
    let pushed = things.iter().position(|t| t.mesh.indices.len() > 300).unwrap();
    things[pushed].model = Mat4::from_translation(Vec3::new(1.5, 0.25, -2.0)) * things[pushed].model * Mat4::from_rotation_y(0.4);
    things[pushed].object = things[pushed].object.map(|o| (o.0, false));

    let middle = things[0].model.w_axis.truncate();
    // Things no level has: the first meshes of the install, by name, that are not in this one.
    let mut names: Vec<_> = std::fs::read_dir(install.mesh_path(&level.objects[placed[0].object].mesh).unwrap().parent().unwrap())
        .unwrap()
        .flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".mesh")?.to_owned()))
        .collect();
    names.sort();
    let mut others = names.iter().filter(|n| !meshes.contains_key(n.as_str())).filter_map(|n| mesh::load(install.mesh_path(n)?).ok()).filter(|m| (600..12_000).contains(&m.indices.len()));
    let mut other = || Arc::new(others.next().unwrap());
    let mut images: Vec<String> = install.images().filter(|(n, p)| n.len() > 6 && std::fs::metadata(p).is_ok_and(|m| m.len() > 80_000)).map(|(n, _)| n.to_owned()).collect();
    images.sort();
    let at = |x: f32, z: f32| Mat4::from_translation(middle + Vec3::new(x, 3.0, z)) * Mat4::from_rotation_y(x) * Mat4::from_scale(Vec3::splat(1.5));
    let texture = |name, n: usize| vec![(name, images[n % images.len()].clone())];
    let guest = |shader, mesh, model, textures| Thing { shader, mesh, model, textures, object: None, soft: false, blends: false };
    things.push(guest("MeshSlNoShadows", other(), at(4.0, 4.0), texture("u_diffuse1Tex", 3)));
    things.push(Thing { blends: true, ..guest("UnlitAlpha", other(), at(-5.0, 2.0), texture("u_texture", 11)) });
    things.push(Thing { soft: true, ..guest("Avatar", other(), at(1.0, -6.0), texture("u_diffuse1Tex", 19)) });
    let eye = middle + Vec3::new(12.0, 9.0, 18.0);
    let view = Mat4::look_at_rh(eye, middle, Vec3::Y);
    let proj = Mat4::perspective_infinite_reverse_rh(1.0, SCREEN[0] as f32 / SCREEN[1] as f32, 0.1);
    World { level: placed, things, eye, view, proj, install }
}

/// Where the moving one is at a time.
fn walk(t: f32) -> Vec3 {
    Vec3::new(t.sin() * 3.0, (t * 2.0).sin().abs(), t.cos() * 3.0)
}

// ---- the program ----

const VERTEX: usize = 68;

fn vertices(m: &Mesh, model: Mat4) -> Vec<u8> {
    let mut out = Vec::with_capacity(m.positions.len() * VERTEX);
    for i in 0..m.positions.len() {
        let p = model.transform_point3(m.positions[i]);
        let uv = |s: usize| m.uv[s].get(i).copied().unwrap_or(Vec2::ZERO);
        let n = m.normals.get(i).copied().unwrap_or(Vec3::Y);
        let n = if model == Mat4::IDENTITY { n } else { model.transform_vector3(n).normalize_or(Vec3::Y) };
        out.extend([p.x, p.y, p.z, 1.0].iter().flat_map(|f| f.to_le_bytes()));
        out.extend([n.x, n.y, n.z, 0.0].map(|f| (f * 127.0).round() as i8 as u8));
        out.extend(m.colors.get(i).copied().unwrap_or([255, 0, 128, 0]));
        out.extend([uv(0), uv(1), uv(2), uv(3)].iter().flat_map(|v| [v.x, v.y]).flat_map(f32::to_le_bytes));
        out.extend(light(i));
    }
    out
}

/// A light that differs from vertex to vertex.
fn light(i: usize) -> [u8; 12] {
    std::array::from_fn(|k| (i * 7 + k * 31) as u8)
}

fn set(block: &mut [u8], about: &live::shaders::Stage, name: &str, v: &[f32]) {
    if let Some((_, m)) = about.member(name) {
        let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
        block[m.offset as usize..][..bytes.len()].copy_from_slice(&bytes);
    }
}

struct Ready {
    program: usize,
    vertices: Buffer,
    indices: Buffer,
    sets: Vec<vk::DescriptorSet>,
    /// Of its own blocks, for the vertex and the fragment shader.
    offsets: [u32; 2],
}

#[test]
fn the_program() {
    let Some(root) = std::env::var_os(CHILD) else { return };
    let w = world(Path::new(&root));
    let Some(card) = Card::open(false) else { return println!("no card") };
    let assets = resolve_assets_dir(Path::new(&root));
    let shader = |name: &str, end: &str| files(&assets).into_iter().find(|f| f.file_name().unwrap().to_string_lossy() == format!("{name}-13f.win.{end}")).unwrap();

    const STEP: usize = 1024;
    let blocks = card.buffer(((w.things.len() * 2 + 8) * STEP) as u64 + (64 << 10), vk::BufferUsageFlags::UNIFORM_BUFFER | vk::BufferUsageFlags::STORAGE_BUFFER, true);
    let frame_at = (w.things.len() * 2 + 4) * STEP;
    let mut names: Vec<&str> = w.things.iter().map(|t| t.shader).collect();
    names.sort_unstable();
    names.dedup();
    let programs: Vec<(Program, Reflection)> = names
        .iter()
        .map(|n| {
            let about = Reflection::parse(&std::fs::read(shader(n, "ref")).unwrap()).unwrap();
            let attributes: Vec<_> = about
                .vertex
                .inputs
                .iter()
                .map(|i| {
                    use vk::Format as F;
                    let (format, at) = match i.meaning {
                        Meaning::Position => (F::R32G32B32A32_SFLOAT, 0),
                        Meaning::Normal => (F::R8G8B8A8_SNORM, 16),
                        Meaning::Colour => (F::R8G8B8A8_UNORM, 20),
                        Meaning::Uv(n) => (F::R32G32B32A32_SFLOAT, 24 + u32::from(n.min(1)) * 16),
                        Meaning::Light(n) => (F::R8G8B8A8_UNORM, 56 + u32::from(n) * 4),
                        Meaning::Other(_) => panic!("{} needs {}", n, i.name),
                    };
                    (i.location, 0, format, at)
                })
                .collect();
            let blends = w.things.iter().any(|t| t.shader == *n && t.blends);
            let p = card.program(&code(&shader(n, "vs.spv")), Some(&code(&shader(n, "fs.spv"))), &[(VERTEX as u32, false)], &attributes, blends);
            (p.expect("a pipeline"), about)
        })
        .collect();
    let blanks = card.blanks();
    let mut textures: HashMap<&str, vk::ImageView> = HashMap::new();
    for (_, n) in w.things.iter().flat_map(|t| &t.textures) {
        textures.entry(n).or_insert_with(|| card.texture(&data::game::ktx::load(w.install.image_path(n).unwrap()).unwrap()));
    }
    let ready: Vec<Ready> = w
        .things
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let program = names.iter().position(|n| *n == t.shader).unwrap();
            let (p, about) = &programs[program];
            let (mut a, mut b) = (vec![0; STEP], vec![0; STEP]);
            set(&mut a, &about.vertex, "u_model", &if t.soft { Mat4::IDENTITY } else { t.model }.to_cols_array());
            set(&mut b, &about.fragment, "u_diffuse1TexScale", &[2.0]);
            // Each shader takes it in the stage that needs it.
            set(&mut a, &about.vertex, "u_diffuseColor", &[0.5, 0.25, 1.0]);
            set(&mut b, &about.fragment, "u_diffuseColor", &[0.5, 0.25, 1.0]);
            let offsets = [i * 2 * STEP, (i * 2 + 1) * STEP];
            blocks.write(offsets[0], &a);
            blocks.write(offsets[1], &b);
            let size = (t.mesh.positions.len() * VERTEX) as u64;
            let sets = card.sets(p, &|s| match s.reads {
                Reads::Texture(dim) => {
                    let name = about.fragment.textures.iter().find(|x| x.binding == s.binding && s.set == 1).map(|x| x.name.as_str());
                    Given::Texture(t.textures.iter().find(|x| Some(x.0) == name).map_or(blanks[dim as usize - 1], |x| textures[x.1.as_str()]))
                }
                _ => Given::Buffer(blocks, if s.binding == 2 { 2048 } else { STEP as u64 }),
            });
            Ready {
                program,
                vertices: if t.soft { card.buffer(size, vk::BufferUsageFlags::VERTEX_BUFFER, true) } else { card.filled(&vertices(&t.mesh, Mat4::IDENTITY), vk::BufferUsageFlags::VERTEX_BUFFER) },
                indices: card.filled(&t.mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>(), vk::BufferUsageFlags::INDEX_BUFFER),
                sets,
                offsets: offsets.map(|o| o as u32),
            }
        })
        .collect();
    let target = |format, usage, aspect| {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: SCREEN[0], height: SCREEN[1], depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(usage);
        card.image(&info, vk::ImageViewType::TYPE_2D, aspect)
    };
    let colour = target(card::COLOUR, vk::ImageUsageFlags::COLOR_ATTACHMENT, vk::ImageAspectFlags::COLOR);
    let depth = target(card::DEPTH, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT, vk::ImageAspectFlags::DEPTH);

    // "less" leaves the first guest out, the end of the input ends the program.
    static LESS: AtomicBool = AtomicBool::new(false);
    static END: AtomicBool = AtomicBool::new(false);
    std::thread::spawn(|| {
        std::io::stdin().lock().lines().map_while(Result::ok).for_each(|_| LESS.store(true, Ordering::Relaxed));
        END.store(true, Ordering::Relaxed);
    });
    let first_guest = w.things.iter().position(|t| t.object.is_none()).unwrap();
    let (start, mut frames) = (Instant::now(), 0);
    while !END.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(120) {
        let player = walk(start.elapsed().as_secs_f32());
        let mut all = vec![0; 2048];
        for (name, v) in shared(&w, player) {
            set(&mut all, &programs[0].1.vertex, name, &v);
        }
        blocks.write(frame_at, &all);
        for (t, r) in w.things.iter().zip(&ready).filter(|(t, _)| t.soft) {
            r.vertices.write(0, &vertices(&t.mesh, Mat4::from_translation(player) * t.model));
        }
        card.run(|c| unsafe {
            let d = &card.device;
            card.turn(c, colour.0, vk::ImageAspectFlags::COLOR, vk::ImageLayout::UNDEFINED, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
            card.turn(c, depth.0, vk::ImageAspectFlags::DEPTH, vk::ImageLayout::UNDEFINED, vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL);
            let area = vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: SCREEN[0], height: SCREEN[1] } };
            let load = |view, layout| vk::RenderingAttachmentInfo::default().image_view(view).image_layout(layout).load_op(vk::AttachmentLoadOp::CLEAR).store_op(vk::AttachmentStoreOp::STORE);
            let (colours, depths) = ([load(colour.1, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)], load(depth.1, vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL));
            d.cmd_begin_rendering(c, &vk::RenderingInfo::default().render_area(area).layer_count(1).color_attachments(&colours).depth_attachment(&depths));
            d.cmd_set_viewport(c, 0, &[vk::Viewport { width: SCREEN[0] as f32, height: SCREEN[1] as f32, max_depth: 1.0, ..Default::default() }]);
            d.cmd_set_scissor(c, 0, &[area]);
            for (i, (t, r)) in w.things.iter().zip(&ready).enumerate() {
                if i == first_guest && LESS.load(Ordering::Relaxed) {
                    continue;
                }
                let (p, _) = &programs[r.program];
                d.cmd_bind_pipeline(c, vk::PipelineBindPoint::GRAPHICS, p.pipeline);
                let own = |s: &card::Slot| match s.binding {
                    2 => frame_at as u32,
                    0 => r.offsets[s.set as usize],
                    _ => ((w.things.len() * 2 + 2) * STEP) as u32,
                };
                let dynamic: Vec<u32> = p.slots.iter().filter(|s| s.reads == Reads::Constants).map(own).collect();
                d.cmd_bind_descriptor_sets(c, vk::PipelineBindPoint::GRAPHICS, p.layout, 0, &r.sets, &dynamic);
                d.cmd_bind_vertex_buffers(c, 0, &[r.vertices.raw], &[0]);
                d.cmd_bind_index_buffer(c, r.indices.raw, 0, vk::IndexType::UINT32);
                d.cmd_draw_indexed(c, t.mesh.indices.len() as u32, 1, 0, 0, 0);
            }
            d.cmd_end_rendering(c);
        });
        frames += 1;
        std::thread::sleep(Duration::from_millis(6));
    }
    println!("{frames} frames");
}

/// The constants all shaders share, as far as the app reads them.
fn shared(w: &World, player: Vec3) -> Vec<(&'static str, Vec<f32>)> {
    vec![
        ("u_view", w.view.to_cols_array().to_vec()),
        ("u_proj", w.proj.to_cols_array().to_vec()),
        ("u_viewProj", (w.proj * w.view).to_cols_array().to_vec()),
        ("u_eyePos", w.eye.to_array().to_vec()),
        ("u_localAvatarPos", (player + Vec3::splat(100.0)).to_array().to_vec()),
        ("u_sunDir", vec![0.0, -0.8, 0.6]),
        ("u_sunColor", vec![3.0, 2.5, 2.0]),
        ("u_sunSizeIntMoonPhase", vec![1.5, 2.0, 0.999, 0.0]),
        ("u_fogDensityHeightDist", vec![0.02, 40.0, 0.0]),
        ("u_averageSkyColor", vec![0.3, 0.4, 0.5]),
        ("u_averageSkyboxColor", vec![0.2, 0.3, 0.6]),
        ("u_atmosphereSunColor", vec![2.0, 2.0, 1.0]),
        ("u_atmosphereSample", vec![1.0]),
        ("u_atmosphereDensity", vec![1.25]),
        ("u_levelTime", vec![77.0]),
    ]
}

// ---- the test ----

/// The newest moment that fits, or a panic with what there is.
fn wait(s: &Session, what: &str, fits: impl Fn(&Moment) -> bool) -> Arc<Moment> {
    let start = Instant::now();
    let (mut known, mut last) = (0, None);
    while start.elapsed() < Duration::from_secs(30) {
        if let Some((n, m)) = s.moment(known) {
            known = n;
            if fits(&m) {
                return m;
            }
            last = Some(m.counts);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{what}: {last:?}, {:?}", s.status());
}

/// Every triangle of the mesh is there, in the place `model` puts it.
fn check_geometry(g: &live::world::Guest, mesh: &Mesh, model: Mat4) {
    let got = &g.shape.mesh;
    assert_eq!(got.indices.len(), mesh.indices.len());
    let mut worst = 0f32;
    for (a, b) in got.indices.iter().zip(&mesh.indices) {
        let want = model.transform_point3(mesh.positions[*b as usize]);
        worst = worst.max(got.positions[*a as usize].distance(want));
    }
    assert!(worst < 2e-3, "{} is off by {worst} m", g.shader);
}

#[test]
fn a_running_world_is_rebuilt() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    let Some(root) = data::testing::game_root("a_running_world_is_rebuilt") else { return };
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join("stand-in");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // A socket's path has to be short.
    let channel = if cfg!(windows) { PathBuf::from(format!(r"\\.\pipe\toybox-{}", std::process::id())) } else { std::env::temp_dir().join(format!("toybox-{}", std::process::id())).join("channel") };
    // SAFETY: this is the only test of the file that does anything in this process.
    unsafe {
        std::env::set_var(capture::CHANNEL_OVERRIDE, &channel);
        // The layer goes where a user's would, only that the user's data lies elsewhere.
        std::env::set_var("XDG_DATA_HOME", &tmp);
    }
    let places = live::setup::Places::here().unwrap();
    assert!(places.library.starts_with(&tmp));
    live::setup::install(&places).unwrap();
    assert_eq!(live::setup::state(&places), live::setup::State::Ready);

    let w = world(&root);
    let assets = resolve_assets_dir(&root);
    let again = root.clone();
    let session = Session::start(
        move || Ok((Arc::new(Library::read(&assets)?), Arc::new(Pictures::read(&GameInstall::open(&again)?)))),
        || {},
    );
    session.set_level(Shown::Known(Arc::new(LevelIndex::new(w.level.iter().copied()))));
    session.pace(Some(Duration::from_millis(30)));
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_program", "--nocapture"])
        .env(CHILD, &root)
        .env(capture::SWITCH, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let start = Instant::now();
    while !matches!(session.status(), Status::Connected(_)) {
        if child.try_wait().unwrap().is_some() {
            let mut said = String::new();
            let _ = std::io::Read::read_to_string(&mut child.stdout.take().unwrap(), &mut said);
            assert!(said.contains("no card"), "{said}");
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{:?}", session.status());
        std::thread::sleep(Duration::from_millis(20));
    }
    let connected = Instant::now();
    let guests: Vec<&Thing> = w.things.iter().filter(|t| t.object.is_none()).collect();
    let whole = |m: &Moment| m.counts.waiting == 0 && m.guests.len() == guests.len() && m.guests.iter().all(|g| g.pictures[0] != Picture::None);
    let m = wait(&session, "the world never became whole", whole);
    println!("whole after {:?}, {:?}, {:?}", connected.elapsed(), m.counts, session.status());

    // The camera, the player and the light are the program's own.
    let view = m.view.unwrap();
    assert_eq!((view.camera.view, view.camera.eye, view.time), (w.view, w.eye, 77.0));
    assert!((view.camera.fov() - 1.0).abs() < 1e-3 && view.camera.forward().dot((-w.view.row(2).truncate()).normalize()) > 0.999);
    let light = view.light.unwrap();
    assert!(light.derived.to_sun.distance(Vec3::new(0.0, 0.8, -0.6)) < 1e-5);
    assert_eq!((light.derived.sun_color, light.atmosphere_density, light.fog_height), (Vec3::new(3.0, 2.5, 2.0), 1.25, 40.0));

    // What the level has is named, the rest is there as geometry.
    let mut want: Vec<usize> = w.things.iter().filter_map(|t| t.object).map(|o| o.0).collect();
    want.sort_unstable();
    assert_eq!(m.drawn, want);
    let pushed = w.things.iter().find(|t| t.object.is_some_and(|o| !o.1)).unwrap();
    assert_eq!(m.moved.len(), 1);
    assert_eq!(m.moved[0].0, pushed.object.unwrap().0);
    assert!(m.moved[0].1.abs_diff_eq(pushed.model, 1e-3));
    let player = view.player.unwrap() - 100.0;
    for t in &guests {
        let g = m.guests.iter().find(|g| *g.shader == *t.shader).unwrap();
        check_geometry(g, &t.mesh, if t.soft { Mat4::from_translation(player) * t.model } else { t.model });
        assert_eq!(g.pictures[0], Picture::File(t.textures[0].1.as_str().into()), "{}", t.shader);
        let i = t.mesh.indices[0] as usize;
        assert_eq!(g.shape.mesh.uv[0][g.shape.mesh.indices[0] as usize], t.mesh.uv[0][i], "{}", t.shader);
        if t.blends {
            assert_eq!(g.family, ShaderFamily::Glow);
            assert_eq!(g.params.diffuse_color.map(|c| c.truncate()), Some(Vec3::new(0.5, 0.25, 1.0)));
        }
    }

    // What walks keeps walking and leaves nothing behind; what stands is known to stand.
    let still = |m: &Moment| m.guests.iter().filter(|g| g.still).count() == 2;
    let a = wait(&session, "nothing stands still", still);
    let b = wait(&session, "nothing moves", |m| m.view.unwrap().player != a.view.unwrap().player);
    assert_eq!(b.guests.len(), guests.len());

    // One goes while the program looks its way.
    child.stdin.as_mut().unwrap().write_all(b"less\n").unwrap();
    let m = wait(&session, "what is gone is still there", |m| m.guests.len() == guests.len() - 1);
    assert!(!m.guests.iter().any(|g| *g.shader == *guests[0].shader));

    // Without the level, all of it comes from the program.
    session.set_level(Shown::Unknown);
    let start = Instant::now();
    let m = wait(&session, "not everything came", |m| m.counts.waiting == 0 && m.guests.len() == w.things.len() - 1);
    println!("without the level: whole after {:?}, {:?}, {:?}", start.elapsed(), m.counts, session.status());
    for t in w.things.iter().filter(|t| t.object.is_some()) {
        let same = |g: &&live::world::Guest| g.shape.mesh.indices.len() == t.mesh.indices.len() && g.shape.mesh.positions[g.shape.mesh.indices[0] as usize].distance(t.model.transform_point3(t.mesh.positions[t.mesh.indices[0] as usize])) < 2e-3;
        let g = m.guests.iter().find(same).expect("each object of the level");
        check_geometry(g, &t.mesh, t.model);
        assert_eq!(g.shape.light[g.shape.mesh.indices[0] as usize], light_of(t), "its baked light");
    }
    let Status::Connected(c) = session.status() else { panic!() };
    println!("the last look cost the program {:?}", c.cost);

    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    let start = Instant::now();
    while session.status() != Status::Waiting {
        assert!(start.elapsed() < Duration::from_secs(10), "the end is not noticed: {:?}", session.status());
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(session);
    live::setup::remove(&places).unwrap();
    assert_eq!(live::setup::state(&places), live::setup::State::Absent);
    let _ = std::fs::remove_dir(channel.parent().unwrap());
}

fn light_of(t: &Thing) -> [u8; 12] {
    light(t.mesh.indices[0] as usize)
}
