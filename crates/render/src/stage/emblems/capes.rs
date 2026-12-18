//! The emblems on the capes of the game, measured: how straight the stripe is, whether each emblem
//! keeps its shape, and whether it stays above the cloth, at rest and in strong wind and motion.
//!
//! These tests need the game and a GPU. Set `TOYBOX_CAPES` to a comma-separated list of cape names
//! to look at those only, `TOYBOX_ALL_CAPES` to look at all the capes of the game and not every third
//! of them with the odd ones, `TOYBOX_CAPE_SHOTS` to a tag (`before`, `after`) to keep the frames of
//! the backs of the capes under `target/shots/emblems/<tag>/`.
use super::tests::gap;
use super::*;
use data::kid::anim::{AnimEntryMeta, AnimLibrary};
use data::look::{LightingPreset, RenderStyle};

/// Names that make a cape something other than a sheet of cloth down the back.
const ODD: [&str; 7] = ["fur", "scarf", "towel", "shawl", "bat", "raccoon", "tail"];

/// What the five emblems of a cape are in one pose.
struct Look {
    /// The middle of each emblem.
    centres: Vec<Vec3>,
    /// Which way each emblem faces.
    normals: Vec<Vec3>,
    /// All the points of every piece and the triangles between them, at full level.
    points: Vec<Vec3>,
    indices: Vec<u32>,
}

fn look(emblems: &Emblems, skin: &[Mat4]) -> Look {
    let append = |level: u8| {
        let (mut v, mut i) = (Vec::new(), Vec::new());
        emblems.append(CapeLevel { level }, skin, &Mat4::IDENTITY, &mut v, &mut i);
        (v.iter().map(|p| Vec3::from(p.pos)).collect::<Vec<_>>(), i)
    };
    let (mut centres, mut normals) = (Vec::new(), Vec::new());
    let mut seen = 0;
    for level in 1..=CapeLevel::DIAMONDS {
        // Level n shows n diamonds: what it adds over the one before is the nth emblem, unless that
        // one is not drawn because there is no cloth under it.
        let (v, i) = append(level);
        let mine = &v[seen..];
        if mine.is_empty() {
            continue;
        }
        centres.push(mine.iter().sum::<Vec3>() / mine.len() as f32);
        let first = i.iter().position(|&k| k as usize >= seen).unwrap_or(0);
        let at = |k: u32| v[k as usize];
        normals.push(
            i[first..]
                .chunks_exact(3)
                .map(|t| (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])))
                .sum::<Vec3>()
                .normalize_or_zero(),
        );
        seen = v.len();
    }
    let (points, indices) = append(CapeLevel::MAX);
    Look { centres, normals, points, indices }
}

/// The best line through points: its centre and direction.
fn best_line(points: &[Vec3]) -> (Vec3, Vec3) {
    let mean = points.iter().sum::<Vec3>() / points.len() as f32;
    let mut cov = Mat3::ZERO;
    for p in points {
        let d = *p - mean;
        cov += Mat3::from_cols(d * d.x, d * d.y, d * d.z);
    }
    // Power iteration: the direction the points are most spread along.
    let mut dir = (points[points.len() - 1] - points[0]).normalize_or(Vec3::Y);
    for _ in 0..40 {
        dir = (cov * dir).normalize_or(dir);
    }
    (mean, dir)
}

/// How far the middles of the emblems are off their best line in all, and sideways across the cape.
fn straightness(look: &Look) -> (f32, f32) {
    if look.centres.len() < 3 {
        return (0.0, 0.0);
    }
    let (mean, dir) = best_line(&look.centres);
    let normal = look.normals.iter().sum::<Vec3>().normalize_or(Vec3::Z);
    let across = dir.cross(normal).normalize_or(Vec3::X);
    let (mut all, mut side) = (0.0f32, 0.0f32);
    for c in &look.centres {
        let d = *c - mean;
        let off = d - dir * d.dot(dir);
        all = all.max(off.length());
        side = side.max(off.dot(across).abs());
    }
    (all, side)
}

/// The largest change in the length of an edge of any triangle of the emblems from the bind pose.
fn stretch(look: &Look, bind: &Look) -> f32 {
    let mut worst = 0.0f32;
    for (t, b) in look.indices.chunks_exact(3).zip(bind.indices.chunks_exact(3)) {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let now = look.points[t[i] as usize].distance(look.points[t[j] as usize]);
            let was = bind.points[b[i] as usize].distance(bind.points[b[j] as usize]);
            worst = worst.max((now - was).abs());
        }
    }
    worst
}

/// The least an emblem point, or the middle of one of its triangles, is out of the cloth: negative
/// when it is inside. Only the cloth the emblems can touch is looked at.
fn clearance(look: &Look, posed: &[Vec3], bind: &[Vec3], indices: &[u32]) -> f32 {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in &look.points {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let (lo, hi) = (lo - 0.8, hi + 0.8);
    let near: Vec<u32> = indices
        .chunks_exact(3)
        .filter(|t| {
            let c = t.iter().map(|&i| posed[i as usize]);
            let (a, b) = (c.clone().fold(Vec3::splat(f32::MAX), Vec3::min), c.fold(Vec3::splat(f32::MIN), Vec3::max));
            a.cmplt(hi).all() && b.cmpgt(lo).all()
        })
        .flatten()
        .copied()
        .collect();
    let at = |k: u32| look.points[k as usize];
    let middles = look.indices.chunks_exact(3).map(|t| (at(t[0]) + at(t[1]) + at(t[2])) / 3.0);
    look.points.iter().copied().chain(middles).map(|p| gap(p, posed, bind, &near).1).fold(f32::MAX, f32::min)
}

/// The share of the triangles of the emblems that the cloth of the cape covers: a ray from the middle
/// of each, the way it faces, which is out of the back of the cape, meets cloth before it has gone far.
/// An emblem that is not under any cloth is seen whole from behind.
fn buried(look: &Look, bind: &Look, posed: &[Vec3], indices: &[u32]) -> f32 {
    const FAR: f32 = 2.5;
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in &look.points {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let (lo, hi) = (lo - FAR, hi + FAR);
    let near: Vec<[Vec3; 3]> = indices
        .chunks_exact(3)
        .map(|t| [t[0], t[1], t[2]].map(|i| posed[i as usize]))
        .filter(|c| {
            let (a, b) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
            a.cmplt(hi).all() && b.cmpgt(lo).all()
        })
        .collect();
    let (mut covered, mut all) = (0, 0);
    for (t, b) in look.indices.chunks_exact(3).zip(bind.indices.chunks_exact(3)) {
        let at = |l: &Look, k: u32| l.points[k as usize];
        let (a, c, d) = (at(look, t[0]), at(look, t[1]), at(look, t[2]));
        // Out of the back is along z in the bind pose, and the winding of the shape says which way
        // that is for this triangle in every pose.
        let was = (at(bind, b[1]) - at(bind, b[0])).cross(at(bind, b[2]) - at(bind, b[0])).z;
        let Some(out) = (c - a).cross(d - a).try_normalize().map(|n| n * was.signum()) else {
            continue;
        };
        let from = (a + c + d) / 3.0 + out * 0.004;
        all += 1;
        covered += near.iter().any(|tri| ray_hits(from, out, tri, FAR)) as u32;
    }
    covered as f32 / all.max(1) as f32
}

/// Whether the ray from `from` along `dir` meets the triangle within `far`, from either side.
fn ray_hits(from: Vec3, dir: Vec3, tri: &[Vec3; 3], far: f32) -> bool {
    let (e1, e2) = (tri[1] - tri[0], tri[2] - tri[0]);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return false;
    }
    let t0 = from - tri[0];
    let u = t0.dot(p) / det;
    let q = t0.cross(e1);
    let v = dir.dot(q) / det;
    let t = e2.dot(q) / det;
    u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0 && t < far
}

/// The capes to look at, each with whether to keep its frames: every third of the game's and every
/// odd one, or with `TOYBOX_ALL_CAPES` all of them.
fn sample(catalog: &data::kid::catalog::AssetCatalog) -> Vec<(usize, bool)> {
    let all: Vec<usize> = catalog
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.slot == OutfitSlot::Wing && !OutfitSlot::Wing.is_none_item(it))
        .map(|(id, _)| id)
        .collect();
    let wanted: Vec<String> = std::env::var("TOYBOX_CAPES")
        .ok()
        .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let every = std::env::var("TOYBOX_ALL_CAPES").is_ok();
    all.iter()
        .enumerate()
        .map(|(n, &id)| {
            let name = catalog.items[id].name.to_ascii_lowercase();
            (id, !wanted.is_empty() || n % 3 == 0 || ODD.iter().any(|k| name.contains(k)))
        })
        .zip(&all)
        .filter(|((_, shoot), id)| every || *shoot || wanted.iter().any(|w| catalog.items[**id].name == *w))
        .map(|(c, _)| c)
        .collect()
}

/// The strongest poses: the clips that move the cape most, each early and late.
fn poses(lib: &AnimLibrary) -> Vec<AnimEntryMeta> {
    let mut clips: Vec<AnimEntryMeta> = Vec::new();
    for key in ["idlestand", "walk", "run", "fly", "glide", "wave", "dance", "bow", "sit"] {
        clips.extend(lib.all_entries.iter().find(|e| e.name.to_ascii_lowercase().contains(key)).cloned());
    }
    for category in [AnimCategory::Emote, AnimCategory::Flight, AnimCategory::Action] {
        clips.extend(lib.all_entries.iter().filter(|e| e.category == category).nth(3).cloned());
    }
    clips
}

#[derive(Default, Clone, Copy)]
struct Worst {
    straight: f32,
    sideways: f32,
    stretch: f32,
    clearance: f32,
    /// The most of the emblems that the cloth covers, as a share.
    buried: f32,
}

impl Worst {
    fn new() -> Self {
        Self { clearance: f32::MAX, ..Self::default() }
    }

    fn add(&mut self, other: Worst) {
        self.straight = self.straight.max(other.straight);
        self.sideways = self.sideways.max(other.sideways);
        self.stretch = self.stretch.max(other.stretch);
        self.clearance = self.clearance.min(other.clearance);
        self.buried = self.buried.max(other.buried);
    }
}

#[test]
fn the_emblems_of_every_cape_keep_a_straight_stripe_their_shape_and_a_place_over_the_cloth() {
    let Some(root) = data::testing::game_root("the_emblems_of_every_cape_keep_a_straight_stripe") else {
        return;
    };
    let Some(gpu) = crate::headless::gpu() else {
        return;
    };
    let catalog = data::kid::catalog::AssetCatalog::load(&root).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    state.ensure_size(&gpu, [360, 450]);
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);
    let mut lib = AnimLibrary::load(&root.join("data")).expect("animations");
    let clips = poses(&lib);
    let capes = sample(&catalog);
    let shots = std::env::var("TOYBOX_CAPE_SHOTS").ok().filter(|v| !v.is_empty());
    let mut camera = crate::camera::OrbitCamera::default();
    (camera.yaw, camera.pitch, camera.distance, camera.target.y) = (std::f32::consts::PI, 0.08, 15.0, 8.3);
    let draw = |state: &mut AvatarRenderState, lib: &mut AnimLibrary, clip: Option<&AnimEntryMeta>, t: f32, breeze: f32| {
        state.render(
            &gpu.device,
            &gpu.queue,
            &camera,
            LightingPreset::StudioNeutral,
            RenderStyle::Original,
            &preset.atmosphere,
            AvatarPose::RelaxedIdle,
            Some(lib),
            clip,
            t,
            false,
            0.0,
            true,
            0.5,
            true,
            t,
            AvatarSceneTransform::default(),
            &CustomPoseState::default(),
            AvatarSize::default(),
            breeze,
            1.0,
            false,
        );
    };
    eprintln!("{} capes, frames of {}", capes.len(), capes.iter().filter(|c| c.1).count());
    let (mut rest_all, mut moving_all) = (Worst::new(), Worst::new());
    let mut each: Vec<(String, usize, Worst, Worst)> = Vec::new();
    let mut table = Vec::new();
    for (n, &(cape, shoot)) in capes.iter().enumerate() {
        let mut equipped = catalog.default_equipped();
        equipped.insert(OutfitSlot::Wing, cape);
        state.sync_outfit(&gpu.device, &gpu.queue, &catalog, &equipped, &HashMap::new(), &HashMap::new());
        let Some(w) = state.avatars[0].parts.iter().position(|p| p.slot == OutfitSlot::Wing) else {
            table.push(format!("{n:3} {}: the cape did not load", catalog.items[cape].name));
            continue;
        };
        let name = state.avatars[0].parts[w].item_name.clone();
        // The emblems of a cape with no place for them on the cloth have nothing to measure.
        let bind = look(&state.avatars[0].emblems, &[]);
        if bind.points.is_empty() {
            table.push(format!("{n:3} {name:<34} no emblems"));
            continue;
        }
        let measure = |state: &AvatarRenderState, positions: &[Vec3], skin: &[Mat4]| {
            let part = &state.avatars[0].parts[w];
            let l = look(&state.avatars[0].emblems, skin);
            let (straight, sideways) = straightness(&l);
            Worst {
                straight,
                sideways,
                stretch: stretch(&l, &bind),
                clearance: clearance(&l, positions, &part.bind_positions, &part.mesh.indices),
                buried: buried(&l, &bind, positions, &part.mesh.indices),
            }
        };
        let rest = measure(&state, &state.avatars[0].parts[w].bind_positions, &[]);
        let mut moving = Worst::new();
        let mut crumpled = f32::MAX;
        for clip in &clips {
            for t in [0.4f32, 1.7] {
                draw(&mut state, &mut lib, Some(clip), t, 1.0);
                let part = &state.avatars[0].parts[w];
                let mut m = measure(&state, &part.posed_positions, &part.last_skin);
                // The cape wave lays the kid on the floor with the cape crumpled under them, where
                // no cloth is a back to float over: that is kept apart.
                if clip.name.starts_with("capeWave") {
                    crumpled = crumpled.min(m.clearance);
                    m.clearance = f32::MAX;
                    m.buried = 0.0;
                }
                moving.add(m);
                if std::env::var("TOYBOX_CAPES").is_ok() {
                    eprintln!("  {name} {} at {t}: line {:.3} side {:.3} stretch {:.3} clear {:+.3}", clip.name, m.straight, m.sideways, m.stretch, m.clearance);
                }
                if shoot && shots.is_some() && clip.name.to_ascii_lowercase().contains("fly") && t > 1.0 {
                    save_shot(&state, &gpu, &shots, &format!("fly_{n:03}_{name}"));
                }
            }
        }
        // The breeze alone, with no clip: a kid standing in a storm.
        for t in [0.4f32, 1.3, 1.7] {
            draw(&mut state, &mut lib, None, t, 1.0);
            let part = &state.avatars[0].parts[w];
            let m = measure(&state, &part.posed_positions, &part.last_skin);
            if std::env::var("TOYBOX_CAPES").is_ok() {
                eprintln!("  {name} breeze at {t}: line {:.3} side {:.3} stretch {:.3} clear {:+.3}", m.straight, m.sideways, m.stretch, m.clearance);
            }
            moving.add(m);
        }
        // `TOYBOX_CAPE_POSE` names a clip to keep a frame of as well, which is at its first time.
        if let (Some(key), true) = (std::env::var("TOYBOX_CAPE_POSE").ok(), shoot) {
            if let Some(clip) = lib.all_entries.iter().find(|e| e.name == key).cloned() {
                draw(&mut state, &mut lib, Some(&clip), 0.4, 1.0);
                save_shot(&state, &gpu, &shots, &format!("pose_{n:03}_{name}"));
            }
        }
        if shoot && shots.is_some() {
            draw(&mut state, &mut lib, None, 1.3, 0.0);
            save_shot(&state, &gpu, &shots, &format!("rest_{n:03}_{name}"));
            draw(&mut state, &mut lib, None, 1.3, 1.0);
            save_shot(&state, &gpu, &shots, &format!("wind_{n:03}_{name}"));
        }
        table.push(format!(
            "{n:3} {name:<34} {} of 5 rest: line {:.3} side {:.3} stretch {:.3} clear {:+.3} bur {:.2} | moving: line {:.3} side {:.3} stretch {:.3} clear {:+.3} bur {:.2} | crumpled {crumpled:+.3}",
            bind.centres.len(),
            rest.straight,
            rest.sideways,
            rest.stretch,
            rest.clearance,
            rest.buried,
            moving.straight,
            moving.sideways,
            moving.stretch,
            moving.clearance,
            moving.buried
        ));
        rest_all.add(rest);
        moving_all.add(moving);
        each.push((name, bind.centres.len(), rest, moving));
    }
    eprintln!("{}", table.join("\n"));
    eprintln!(
        "{} capes. At rest: line {:.3} side {:.3} stretch {:.3} clearance {:+.3} buried {:.2}. Moving: line {:.3} side {:.3} stretch {:.3} clearance {:+.3} buried {:.2}",
        capes.len(),
        rest_all.straight,
        rest_all.sideways,
        rest_all.stretch,
        rest_all.clearance,
        rest_all.buried,
        moving_all.straight,
        moving_all.sideways,
        moving_all.stretch,
        moving_all.clearance,
        moving_all.buried
    );
    assert!(capes.iter().filter(|c| c.1).count() >= 40 || std::env::var("TOYBOX_CAPES").is_ok(), "only {} capes were looked at", capes.len());
    if std::env::var("TOYBOX_CAPES").is_ok() {
        return;
    }
    check(&each);
}

/// The tolerances, model units (a cape is about seven tall and an emblem one across), chosen from
/// what every cape of the game does in the poses above and kept a little over it.
fn check(each: &[(String, usize, Worst, Worst)]) {
    let share = |f: &dyn Fn(&(String, usize, Worst, Worst)) -> bool| each.iter().filter(|e| f(e)).count();
    let offenders = |f: &dyn Fn(&(String, usize, Worst, Worst)) -> bool| each.iter().filter(|e| f(e)).map(|e| e.0.clone()).collect::<Vec<_>>();
    // An emblem is one rigid shape: no edge of it changes by more than rounding.
    assert!(each.iter().all(|e| e.2.stretch < 1e-3 && e.3.stretch < 1e-3), "{:?}", offenders(&|e| e.3.stretch >= 1e-3));
    // The stripe is straight across the back: at rest to within a seventh of an emblem, in every
    // pose of nine in ten capes to within that and for all to within four fifths of an emblem, which
    // is the capes made of fins, ribbons and flaps that are not one sheet. Along the depth of the
    // cape it follows the cloth, and that is kept to what the cloth itself curves by.
    assert!(each.iter().all(|e| e.2.sideways < 0.15 && e.2.straight < 0.45), "{:?}", offenders(&|e| e.2.sideways >= 0.15 || e.2.straight >= 0.45));
    assert!(each.iter().all(|e| e.3.sideways < 0.8 && e.3.straight < 1.0), "{:?}", offenders(&|e| e.3.sideways >= 0.8 || e.3.straight >= 1.0));
    let loose = share(&|e| e.3.sideways >= 0.15);
    assert!(loose * 10 <= each.len(), "{loose} of {} capes bend the stripe sideways by more than 0.15 when they move", each.len());
    // No cloth is over an emblem, as it is seen from behind, except in a few folds of a few capes.
    assert!(each.iter().all(|e| e.2.buried < 0.02), "{:?}", offenders(&|e| e.2.buried >= 0.02));
    let covered = share(&|e| e.3.buried >= 0.02);
    assert!(covered * 20 <= each.len(), "{covered} of {} capes have an emblem under cloth when they move: {:?}", each.len(), offenders(&|e| e.3.buried >= 0.02));
    assert!(each.iter().all(|e| e.3.buried < 0.25), "{:?}", offenders(&|e| e.3.buried >= 0.25));
    // And it floats a hair over the cloth under it on a typical cape, in every pose.
    let mut floats: Vec<f32> = each.iter().map(|e| e.3.clearance).collect();
    floats.sort_by(f32::total_cmp);
    assert!(floats[floats.len() / 2] > 0.03, "median clearance {}", floats[floats.len() / 2]);
    // A cape that has cloth for all five of them draws all five.
    let all_five = share(&|e| e.1 == CapeLevel::DIAMONDS as usize);
    assert!(all_five * 10 >= each.len() * 8, "{all_five} of {} capes draw all five emblems", each.len());
}

fn save_shot(state: &AvatarRenderState, gpu: &egui_wgpu::RenderState, tag: &Option<String>, name: &str) {
    let Some(tag) = tag else {
        return;
    };
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' }).collect();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/shots/emblems/{tag}/{name}.png"));
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("make the folder");
    state.save_screenshot_png(&gpu.device, &gpu.queue, &path, false).expect("read back the frame");
}
