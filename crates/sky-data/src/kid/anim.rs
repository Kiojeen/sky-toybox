use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};

use crate::game::mesh::Bone;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimCategory {
    Stance,
    Closet,
    Emote,
    Flight,
    Action,
}

impl AnimCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stance => "Stances",
            Self::Closet => "Closet",
            Self::Emote => "Emotes",
            Self::Flight => "Flight",
            Self::Action => "Actions",
        }
    }
}

/// Phase within a multi-clip emote (intro→loop→outro / enter→loop→end).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnimSeqPhase {
    Intro,
    Loop,
    Outro,
}

/// Grouped intro/loop/outro (or enter/loop/end) clips shown as one browser tile.
#[derive(Clone, Debug)]
pub struct AnimSequence {
    pub display_name: String,
    pub category: AnimCategory,
    pub parts: Vec<(AnimSeqPhase, AnimEntryMeta)>,
}

impl AnimSequence {
    pub fn icon_entry(&self) -> &AnimEntryMeta {
        self.parts
            .iter()
            .find(|(p, _)| *p == AnimSeqPhase::Loop)
            .or_else(|| self.parts.first())
            .map(|(_, e)| e)
            .expect("sequence has parts")
    }

    pub fn contains(&self, pack: &str, name: &str) -> bool {
        self.parts
            .iter()
            .any(|(_, e)| e.pack_name == pack && e.name == name)
    }

    /// Clips to play when the tile is clicked: intro/enter then loop/body (outro skipped).
    pub fn playback_parts(&self) -> Vec<AnimEntryMeta> {
        let mut intro = None;
        let mut mid = None;
        for (phase, entry) in &self.parts {
            match phase {
                AnimSeqPhase::Intro if intro.is_none() => intro = Some(entry.clone()),
                AnimSeqPhase::Loop if mid.is_none() => mid = Some(entry.clone()),
                AnimSeqPhase::Outro => {}
                _ => {}
            }
        }
        let mut out = Vec::new();
        if let Some(e) = intro {
            out.push(e);
        }
        if let Some(e) = mid {
            out.push(e);
        }
        if out.is_empty() {
            self.parts.iter().map(|(_, e)| e.clone()).collect()
        } else {
            out
        }
    }
}

/// One tile in the emote/pose browser: a lone clip or a multi-part sequence.
#[derive(Clone, Debug)]
pub enum AnimBrowserItem {
    Single(AnimEntryMeta),
    Sequence(AnimSequence),
}

impl AnimBrowserItem {
    pub fn display_name(&self) -> &str {
        match self {
            Self::Single(e) => &e.display_name,
            Self::Sequence(s) => &s.display_name,
        }
    }

    pub fn category(&self) -> AnimCategory {
        match self {
            Self::Single(e) => e.category,
            Self::Sequence(s) => s.category,
        }
    }

    pub fn icon_entry(&self) -> &AnimEntryMeta {
        match self {
            Self::Single(e) => e,
            Self::Sequence(s) => s.icon_entry(),
        }
    }

    pub fn is_sequence(&self) -> bool {
        matches!(self, Self::Sequence(_))
    }

    pub fn is_animated(&self) -> bool {
        match self {
            Self::Single(e) => e.is_animated(),
            Self::Sequence(_) => true,
        }
    }

    /// True for the Emotes tab: playable emote animations and sequences (not stances/idles).
    pub fn is_emote_anim(&self) -> bool {
        match self {
            Self::Single(e) => e.category == AnimCategory::Emote && e.is_animated(),
            Self::Sequence(s) => {
                s.category == AnimCategory::Emote
                    || s.parts
                        .iter()
                        .any(|(_, e)| e.category == AnimCategory::Emote)
            }
        }
    }

    pub fn matches_search(&self, q: &str) -> bool {
        if q.is_empty() {
            return true;
        }
        let q = q.to_ascii_lowercase();
        match self {
            Self::Single(e) => {
                e.display_name.to_ascii_lowercase().contains(&q)
                    || e.name.to_ascii_lowercase().contains(&q)
            }
            Self::Sequence(s) => {
                s.display_name.to_ascii_lowercase().contains(&q)
                    || s.parts.iter().any(|(_, e)| {
                        e.display_name.to_ascii_lowercase().contains(&q)
                            || e.name.to_ascii_lowercase().contains(&q)
                    })
            }
        }
    }

    pub fn contains_clip(&self, pack: &str, name: &str) -> bool {
        match self {
            Self::Single(e) => e.pack_name == pack && e.name == name,
            Self::Sequence(s) => s.contains(pack, name),
        }
    }
}

/// Particle/VFX attachment event parsed from `AnimationList.dat` (`ev2` block).
#[derive(Clone, Debug)]
pub struct AnimParticleEvent {
    pub start_frame: u32,
    pub end_frame: u32,
    pub effect_name: String,
    pub bone_name: String,
    pub offset: Vec3,
}

/// Entry parsed from `AnimationList.dat` pointing to an animation in a `.animpack`.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct AnimEntryMeta {
    pub pack_name: String,
    pub name: String,
    pub display_name: String,
    pub category: AnimCategory,
    /// 0-based start/end frame inside the `.animpack`.
    pub start_frame: u32,
    pub end_frame: u32,
    pub is_loop: bool,
    pub speed: f32,
    pub particle_events: Vec<AnimParticleEvent>,
}

impl AnimEntryMeta {
    pub fn frame_count(&self) -> u32 {
        self.end_frame.saturating_sub(self.start_frame) + 1
    }

    pub fn is_animated(&self) -> bool {
        self.end_frame > self.start_frame
    }
}

/// A clip at a moment.
#[derive(Clone, Copy, Debug)]
pub struct ClipSample<'a> {
    pub entry: &'a AnimEntryMeta,
    /// Seconds since it began, at the clip's stored pace.
    pub secs: f32,
    pub looping: bool,
    /// Held still at this point of it, 0 to 1, whatever `secs` says.
    pub held: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct LocalTransform {
    pub scale: Vec3,
    pub rot: Quat,
    pub pos: Vec3,
}

impl Default for LocalTransform {
    fn default() -> Self {
        Self {
            scale: Vec3::ONE,
            rot: Quat::IDENTITY,
            pos: Vec3::ZERO,
        }
    }
}

#[derive(Clone, Debug)]
struct AnimClipData {
    f0: u32,
    f1: u32,
    compressed_pos: bool,
    trans_min: Vec3,
    trans_range: Vec3,
    channels: Vec<u8>,
    data: Vec<u8>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct LoadedAnimPack {
    pub name: String,
    pub nb_bones: usize,
    pub fps: u32,
    bone_names: Vec<String>,
    /// Parent of each animation bone, from the same 1-based link the mesh skeleton tail uses.
    bone_parents: Vec<Option<usize>>,
    base_pose: Vec<LocalTransform>,
    clips: Vec<AnimClipData>,
}

/// How a clip of `n` keys gets from its last key back to its first.
///
/// Sky's clips come in three kinds. Some repeat the first key at the end (`broomIdle`), some stop
/// one step short of it (`swimIdle`, `idleWeak1`), and one-shot emotes end somewhere else
/// entirely. Holding the last key until the wrap, as a plain `frame % n` does, makes the first
/// two kinds hitch on every repeat (a sixth of a second on clips that play at 0.2x) and the third
/// jump.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopSeam {
    n: u32,
    kind: SeamKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SeamKind {
    /// Plays once and rests on the last key.
    Once,
    /// The last key is the first key again.
    Closed,
    /// The first key is the step after the last one.
    Open,
    /// The ends differ: ease from the last key to the first over this many frames.
    Eased(f32),
}

impl LoopSeam {
    pub fn once(n: u32) -> Self {
        Self { n: n.max(1), kind: SeamKind::Once }
    }

    /// Compares the gap between the ends with the steps beside it. `rate` is keys per second.
    fn measure(n: u32, rate: f32, key: impl Fn(u32) -> Option<Vec<LocalTransform>>) -> Self {
        if n < 3 {
            return Self { n: n.max(1), kind: if n < 2 { SeamKind::Once } else { SeamKind::Open } };
        }
        let step = |a: u32, b: u32| -> f32 {
            let (Some(a), Some(b)) = (key(a), key(b)) else { return 0.0 };
            a.iter()
                .zip(&b)
                .enumerate()
                .map(|(i, (x, y))| {
                    let turn = x.rot.angle_between(y.rot);
                    let mut d = x.pos - y.pos;
                    if i == 0 {
                        // The kid stays anchored, so the root's drift is never seen.
                        d = Vec3::new(0.0, d.y, 0.0);
                    }
                    turn * turn + d.length_squared()
                })
                .sum::<f32>()
                .sqrt()
        };
        let gap = step(n - 1, 0);
        let beside = [(0, 1), (1, 2), (n - 3, n - 2), (n - 2, n - 1)]
            .into_iter()
            .map(|(a, b)| step(a, b))
            .fold(0.0, f32::max);
        let kind = if gap < (0.35 * beside).max(0.03) {
            SeamKind::Closed
        } else if gap <= 1.6 * beside {
            SeamKind::Open
        } else {
            // About as long as the clip itself would take to cover that distance.
            let quarter = step(n / 4, n / 4 + 1).max(step(n / 2, n / 2 + 1));
            let pace = beside.max(quarter).max(1e-3);
            let rate = rate.max(1.0);
            let secs = (1.5 * gap / pace / rate).clamp(0.15, 0.45);
            SeamKind::Eased((secs * rate).max(1.0))
        };
        Self { n, kind }
    }

    /// Frames from one start to the next.
    pub fn period(&self) -> f32 {
        let last = (self.n - 1) as f32;
        match self.kind {
            SeamKind::Once | SeamKind::Closed => last.max(1.0),
            SeamKind::Open => self.n as f32,
            SeamKind::Eased(b) => last + b,
        }
    }

    /// Where in the clip `frame` frames of playing lands.
    pub fn wrap(&self, frame: f32) -> f32 {
        match self.kind {
            SeamKind::Once => frame.clamp(0.0, (self.n - 1) as f32),
            _ => frame.rem_euclid(self.period()),
        }
    }

    /// The key `i` steps along, following the loop past either end.
    fn key_index(&self, i: i64) -> u32 {
        let n = self.n as i64;
        match self.kind {
            SeamKind::Closed => i.rem_euclid((n - 1).max(1)) as u32,
            SeamKind::Open => i.rem_euclid(n) as u32,
            SeamKind::Once | SeamKind::Eased(_) => i.clamp(0, n - 1) as u32,
        }
    }

    /// The pose at `at` frames (from [`Self::wrap`]). `curved` runs a curve through the keys.
    fn sample(
        &self,
        at: f32,
        curved: bool,
        key: impl Fn(u32) -> Option<Vec<LocalTransform>>,
    ) -> Option<Vec<LocalTransform>> {
        let last = (self.n - 1) as f32;
        if let SeamKind::Eased(len) = self.kind
            && at > last
        {
            let (a0, a, b, b1) = (key(self.n.saturating_sub(2))?, key(self.n - 1)?, key(0)?, key(1.min(self.n - 1))?);
            let u = ((at - last) / len).clamp(0.0, 1.0);
            return Some((0..a.len()).map(|i| ease_between(&a0[i], &a[i], &b[i], &b1[i], len, u)).collect());
        }
        let lo = at.floor();
        let f = at - lo;
        let i = lo as i64;
        let a = key(self.key_index(i))?;
        if f <= 1e-3 {
            return Some(a);
        }
        let b = key(self.key_index(i + 1))?;
        if !curved {
            return Some(
                a.iter()
                    .zip(&b)
                    .map(|(a, b)| LocalTransform {
                        scale: a.scale.lerp(b.scale, f),
                        rot: a.rot.slerp(b.rot, f),
                        pos: a.pos.lerp(b.pos, f),
                    })
                    .collect(),
            );
        }
        let (p, q) = (key(self.key_index(i - 1))?, key(self.key_index(i + 2))?);
        Some(
            (0..a.len())
                .map(|i| LocalTransform {
                    scale: a[i].scale.lerp(b[i].scale, f),
                    rot: hermite_rot(a[i].rot, b[i].rot, 0.5, (p[i].rot, b[i].rot), (a[i].rot, q[i].rot), f),
                    pos: hermite(a[i].pos, b[i].pos, 0.5 * (b[i].pos - p[i].pos), 0.5 * (q[i].pos - a[i].pos), f),
                })
                .collect(),
        )
    }
}

fn hermite(a: Vec3, b: Vec3, ma: Vec3, mb: Vec3, t: f32) -> Vec3 {
    let (t2, t3) = (t * t, t * t * t);
    a * (2.0 * t3 - 3.0 * t2 + 1.0) + ma * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) + mb * (t3 - t2)
}

/// Rotation curve from `a` to `b` whose end speeds are `k` times the turns `va` and `vb`.
fn hermite_rot(a: Quat, b: Quat, k: f32, va: (Quat, Quat), vb: (Quat, Quat), t: f32) -> Quat {
    let turn = |(from, to): (Quat, Quat)| {
        let q = to * from.inverse();
        (if q.w < 0.0 { -q } else { q }).to_scaled_axis()
    };
    // Work in turns away from `a`: small, so they add like vectors.
    let whole = turn((a, b));
    let r = hermite(Vec3::ZERO, whole, turn(va) * k, turn(vb) * k, t);
    (Quat::from_scaled_axis(r) * a).normalize()
}

/// Eases one bone from the end of a clip (`a0` then `a`) to its start (`b` then `b1`) over `len`
/// frames, carrying on at the speed it had so the repeat neither stops nor jumps.
fn ease_between(a0: &LocalTransform, a: &LocalTransform, b: &LocalTransform, b1: &LocalTransform, len: f32, t: f32) -> LocalTransform {
    // A long ease at full speed would overshoot: keep the tangents within twice the distance.
    let fit = |v: f32, whole: f32| if v * len > 2.0 * whole { 2.0 * whole / v.max(1e-9) } else { len };
    let whole = a.pos.distance(b.pos);
    let (pa, pb) = (a.pos - a0.pos, b1.pos - b.pos);
    let turn = a.rot.angle_between(b.rot);
    let (ra, rb) = (a0.rot.angle_between(a.rot), b.rot.angle_between(b1.rot));
    let toward = |(from, to): (Quat, Quat), k: f32| {
        let q = to * from.inverse();
        let q = if q.w < 0.0 { -q } else { q };
        (Quat::IDENTITY, Quat::from_scaled_axis(q.to_scaled_axis() * k))
    };
    LocalTransform {
        scale: a.scale.lerp(b.scale, t),
        rot: hermite_rot(a.rot, b.rot, 1.0, toward((a0.rot, a.rot), fit(ra, turn)), toward((b.rot, b1.rot), fit(rb, turn)), t),
        pos: hermite(a.pos, b.pos, pa * fit(pa.length(), whole), pb * fit(pb.length(), whole), t),
    }
}

/// Registry holding `AnimationList.dat` metadata and lazily decompressed `.animpack` archives.
pub struct AnimLibrary {
    pack_paths: HashMap<String, PathBuf>,
    loaded_packs: HashMap<String, LoadedAnimPack>,
    /// How each clip played so far meets its own start, by (pack, first key, last key).
    seams: HashMap<(String, u32, u32), LoopSeam>,
    pub curated_entries: Vec<AnimEntryMeta>,
    pub all_entries: Vec<AnimEntryMeta>,
    /// Deduped browser tiles (sequences collapsed; internal parts hidden).
    pub browser_items: Vec<AnimBrowserItem>,
    /// Sky Favs tiles, with curated clips lifted to their parent sequence when one exists.
    pub curated_browser_items: Vec<AnimBrowserItem>,
}

impl AnimLibrary {
    pub fn pack_fps(&mut self, pack_name: &str) -> f32 {
        self.ensure_pack(pack_name)
            .map(|p| p.fps.max(1) as f32)
            .unwrap_or(30.0)
    }

    /// Discover `.animpack` files and parse `AnimationList.dat` under Sky's data directory.
    pub fn load(sky_data_root: &Path) -> Result<Self> {
        let assets_root = sky_data_root.join("assets");
        let mut pack_paths = HashMap::new();
        let mut anim_list_path: Option<PathBuf> = None;

        for entry in walk_bins(&assets_root) {
            if let Some(fname) = entry.file_name().and_then(|s| s.to_str()) {
                if fname == "AnimationList.dat" {
                    anim_list_path = Some(entry);
                } else if fname.starts_with("CharKidAnim") && fname.ends_with(".animpack") {
                    let stem = fname.trim_end_matches(".animpack").to_string();
                    pack_paths.insert(stem, entry);
                }
            }
        }

        let mut all_entries = Vec::new();
        if let Some(list_path) = anim_list_path {
            all_entries = parse_animation_list(&list_path, &pack_paths)?;
        }

        let curated_entries = build_curated_entries(&all_entries);
        let browser_items = build_browser_items(&all_entries);
        let curated_browser_items = build_curated_browser_items(&browser_items, &curated_entries);
        Ok(Self {
            pack_paths,
            loaded_packs: HashMap::new(),
            seams: HashMap::new(),
            curated_entries,
            all_entries,
            browser_items,
            curated_browser_items,
        })
    }

    pub fn ensure_pack(&mut self, pack_name: &str) -> Option<&LoadedAnimPack> {
        if !self.loaded_packs.contains_key(pack_name) {
            let path = self.pack_paths.get(pack_name)?;
            match parse_animpack_file(pack_name, path) {
                Ok(pack) => {
                    self.loaded_packs.insert(pack_name.to_string(), pack);
                }
                Err(e) => {
                    eprintln!("warning: failed loading animpack {pack_name}: {e:#}");
                    return None;
                }
            }
        }
        self.loaded_packs.get(pack_name)
    }

    /// Evaluate skin matrices for `bones` at `entry` + `anim_elapsed_sec`.
    #[allow(dead_code)]
    #[allow(clippy::too_many_arguments)]
    pub fn sample_skin_matrices(
        &mut self,
        bones: &[Bone],
        entry: &AnimEntryMeta,
        anim_elapsed_sec: f32,
        paused: bool,
        manual_norm_t: f32,
        loop_anim: bool,
        speed_mult: f32,
    ) -> Option<Vec<Mat4>> {
        self.sample_pose_matrices(
            bones,
            entry,
            anim_elapsed_sec,
            paused,
            manual_norm_t,
            loop_anim,
            speed_mult,
        )
        .map(|p| p.0)
    }

    /// Evaluate `(skin_matrices, posed_world_matrices)` for `bones` at `entry`.
    #[allow(dead_code)]
    #[allow(clippy::too_many_arguments)]
    pub fn sample_pose_matrices(
        &mut self,
        bones: &[Bone],
        entry: &AnimEntryMeta,
        anim_elapsed_sec: f32,
        paused: bool,
        manual_norm_t: f32,
        loop_anim: bool,
        speed_mult: f32,
    ) -> Option<(Vec<Mat4>, Vec<Mat4>)> {
        self.sample_pose_and_frame(
            bones,
            entry,
            anim_elapsed_sec,
            paused,
            manual_norm_t,
            loop_anim,
            speed_mult,
        )
        .map(|(skin, world, _)| (skin, world))
    }

    /// Evaluate `(skin_matrices, posed_world_matrices, clip_local_frame)` for `bones` at `entry`.
    #[allow(clippy::too_many_arguments)]
    pub fn sample_pose_and_frame(
        &mut self,
        bones: &[Bone],
        entry: &AnimEntryMeta,
        anim_elapsed_sec: f32,
        paused: bool,
        manual_norm_t: f32,
        loop_anim: bool,
        speed_mult: f32,
    ) -> Option<(Vec<Mat4>, Vec<Mat4>, f32)> {
        let clip = ClipSample {
            entry,
            secs: anim_elapsed_sec * speed_mult.max(0.1),
            looping: loop_anim,
            held: paused.then_some(manual_norm_t),
        };
        self.sample_clip(bones, &clip, None)
    }

    /// The bones' skin and world matrices for a moment of a clip, and the key it is at.
    /// `fade` mixes in the clip played before, by how much of it is left (1 to 0).
    pub fn sample_clip(
        &mut self,
        bones: &[Bone],
        clip: &ClipSample,
        fade: Option<(&ClipSample, f32)>,
    ) -> Option<(Vec<Mat4>, Vec<Mat4>, f32)> {
        if bones.is_empty() {
            return None;
        }
        let before = fade.filter(|(_, left)| *left > 1e-3).and_then(|(c, left)| Some((c, left.min(1.0), self.sample_locals(c)?.0)));
        let (mut locals, frame) = self.sample_locals(clip)?;
        let pack = self.loaded_packs.get(&clip.entry.pack_name)?;
        if let Some((before, left, old)) = before
            && let Some(old_pack) = self.loaded_packs.get(&before.entry.pack_name)
        {
            // Packs order their bones differently, so match them by name.
            let names = old_pack.bone_names.iter().map(String::as_str);
            let old: HashMap<&str, &LocalTransform> = names.zip(&old).filter(|(n, _)| !n.is_empty()).collect();
            for (l, name) in locals.iter_mut().zip(&pack.bone_names) {
                if let Some(o) = old.get(name.as_str()) {
                    l.scale = l.scale.lerp(o.scale, left);
                    l.rot = l.rot.slerp(o.rot, left);
                    l.pos = l.pos.lerp(o.pos, left);
                }
            }
        }
        let (skin, world) = build_pose_matrices_from_locals(bones, &pack.bone_names, &pack.bone_parents, &locals);
        Some((skin, world, frame))
    }

    /// The pack's own bones at a moment of a clip, and the key it is at.
    fn sample_locals(&mut self, clip: &ClipSample) -> Option<(Vec<LocalTransform>, f32)> {
        let entry = clip.entry;
        let fps = self.ensure_pack(&entry.pack_name).filter(|p| !p.base_pose.is_empty())?.fps.max(1) as f32;
        let span = entry.frame_count().max(1);
        let seam = if clip.looping && clip.held.is_none() { self.loop_seam(entry) } else { LoopSeam::once(span) };
        let pack = self.loaded_packs.get(&entry.pack_name)?;
        let rate = fps * if entry.speed > 0.05 { entry.speed } else { 1.0 };
        let f = match clip.held {
            _ if span <= 1 => 0.0,
            Some(t) => t.clamp(0.0, 1.0) * (span - 1) as f32,
            None => seam.wrap(clip.secs.max(0.0) * rate),
        };
        // Below film rate straight lines between keys read as ticks, so those clips get a curve.
        let locals = seam.sample(f, rate < 20.0, |k| pack.sample_frame(entry.start_frame, entry.end_frame, entry.start_frame + k))?;
        // Through a blended repeat the clip itself rests on its last frame.
        Some((locals, f.min((span - 1) as f32)))
    }

    /// Clip seconds one pass takes: to its start again when it repeats, else to its last key.
    pub fn pass_secs(&mut self, entry: &AnimEntryMeta, looping: bool) -> f32 {
        let frames = if looping { self.loop_seam(entry).period() } else { entry.frame_count().saturating_sub(1).max(1) as f32 };
        frames / self.frames_per_sec(entry)
    }

    /// Keys per clip second: the pack's rate times the clip's own speed.
    pub fn frames_per_sec(&mut self, entry: &AnimEntryMeta) -> f32 {
        self.pack_fps(&entry.pack_name) * if entry.speed > 0.05 { entry.speed } else { 1.0 }
    }

    /// Where a clip is (0 to 1) after `secs` clip seconds.
    pub fn place_at(&mut self, entry: &AnimEntryMeta, secs: f32, looping: bool) -> f32 {
        let last = entry.frame_count().saturating_sub(1) as f32;
        if last < 1.0 {
            return 0.0;
        }
        let f = secs.max(0.0) * self.frames_per_sec(entry);
        let f = if looping { self.loop_seam(entry).wrap(f) } else { f };
        (f / last).clamp(0.0, 1.0)
    }

    /// Clip seconds at which a clip is at `place` (0 to 1).
    pub fn secs_at(&mut self, entry: &AnimEntryMeta, place: f32) -> f32 {
        place.clamp(0.0, 1.0) * entry.frame_count().saturating_sub(1) as f32 / self.frames_per_sec(entry)
    }

    /// How `entry` repeats (measured once per clip).
    pub fn loop_seam(&mut self, entry: &AnimEntryMeta) -> LoopSeam {
        let key = (entry.pack_name.clone(), entry.start_frame, entry.end_frame);
        if let Some(s) = self.seams.get(&key) {
            return *s;
        }
        let n = entry.frame_count().max(1);
        let seam = match self.ensure_pack(&entry.pack_name) {
            Some(pack) => {
                let fps = pack.fps.max(1) as f32 * if entry.speed > 0.05 { entry.speed } else { 1.0 };
                LoopSeam::measure(n, fps, |k| {
                    pack.sample_frame(entry.start_frame, entry.end_frame, entry.start_frame + k)
                })
            }
            None => LoopSeam::once(n),
        };
        self.seams.insert(key, seam);
        seam
    }

    /// Every key of a clip as raw local rotations, by bone name: `(bone, one rotation per key)`.
    /// For additive layers such as `CharKidAnimAdd`'s `capeWaveM`, whose rest pose is the
    /// identity, so each rotation is the offset the layer adds on top of the playing clip.
    pub fn clip_key_rotations(&mut self, pack_name: &str, clip_name: &str) -> Option<Vec<(String, Vec<Quat>)>> {
        let entry = self
            .all_entries
            .iter()
            .find(|e| e.pack_name == pack_name && e.name == clip_name)?
            .clone();
        let pack = self.ensure_pack(pack_name)?;
        let keys: Vec<Vec<LocalTransform>> = (entry.start_frame..=entry.end_frame)
            .map(|f| pack.sample_frame(entry.start_frame, entry.end_frame, f))
            .collect::<Option<_>>()?;
        Some(
            pack.bone_names
                .iter()
                .enumerate()
                .filter(|(_, name)| !name.is_empty())
                .map(|(bi, name)| (name.clone(), keys.iter().map(|k| k[bi].rot).collect()))
                .collect(),
        )
    }
}

/// Convert local `(scale, rot, pos)` transforms for a character skeleton into final skinning matrices.
#[allow(dead_code)]
pub fn build_skin_matrices_from_locals(
    bones: &[Bone],
    anim_bone_names: &[String],
    anim_bone_parents: &[Option<usize>],
    locals: &[LocalTransform],
) -> Vec<Mat4> {
    build_pose_matrices_from_locals(bones, anim_bone_names, anim_bone_parents, locals).0
}

/// Skinning matrices for `frame` (0-based, clamped) of the clip a rigged prop carries in its own
/// skeleton tail. An umbrella's mesh stores the canopy half open; its clip holds it folded
/// (`umbrellaCloseHold`) or open (`umbrellatakeoutPropHold`). `None` when the mesh has no clip.
pub fn embedded_frame_skin(mesh: &crate::game::mesh::SkyMesh, frame: u32) -> Option<Vec<Mat4>> {
    if mesh.bones.is_empty() || mesh.skeleton_tail.is_empty() {
        return None;
    }
    let pack = parse_animpack_bytes(&mesh.name, &mesh.skeleton_tail).ok()?;
    let clip = pack.clips.first()?;
    let locals = pack.sample_frame(clip.f0, clip.f1, frame.clamp(clip.f0, clip.f1))?;
    Some(build_pose_matrices_from_locals(&mesh.bones, &pack.bone_names, &pack.bone_parents, &locals).0)
}

/// Local matrix of an animation root bone. The character stays anchored at the origin facing -Z
/// even on clips with root drift.
fn anchored_root(t: LocalTransform) -> Mat4 {
    Mat4::from_scale_rotation_translation(t.scale, t.rot, Vec3::new(0.0, t.pos.y.clamp(-1.5, 4.0), 0.0))
}

/// World pose of every animation bone, chained along the clip's own hierarchy.
fn anim_world_matrices(parents: &[Option<usize>], locals: &[LocalTransform]) -> Option<Vec<Mat4>> {
    let n = locals.len();
    if parents.len() != n {
        return None;
    }
    let mut world: Vec<Option<Mat4>> = vec![None; n];
    // Parents normally come first; extra passes cover any that don't, and a cycle gives up.
    for _ in 0..n {
        let mut pending = false;
        for ai in 0..n {
            if world[ai].is_some() {
                continue;
            }
            let t = locals[ai];
            world[ai] = match parents[ai] {
                None => Some(anchored_root(t)),
                Some(p) => world[p].map(|pw| pw * Mat4::from_scale_rotation_translation(t.scale, t.rot, t.pos)),
            };
            pending |= world[ai].is_none();
        }
        if !pending {
            return Some(world.into_iter().map(|w| w.unwrap_or(Mat4::IDENTITY)).collect());
        }
    }
    None
}

/// Convert local `(scale, rot, pos)` transforms into `(skin_matrices, posed_world_matrices)`.
///
/// Bones the clip animates take their world pose from the clip's own hierarchy, matched by name.
/// Worn pieces often ship a partial skeleton (hats, mics and gift boxes whose tail starts at
/// `M_hip`, without `M_root`), so chaining the clip's locals through the mesh's parents would
/// drop the transforms of the missing ancestors and treat `M_hip` as the anchored root.
pub fn build_pose_matrices_from_locals(
    bones: &[Bone],
    anim_bone_names: &[String],
    anim_bone_parents: &[Option<usize>],
    locals: &[LocalTransform],
) -> (Vec<Mat4>, Vec<Mat4>) {
    let n = bones.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }

    let mut bind_world = vec![Mat4::IDENTITY; n];
    for (i, b) in bones.iter().enumerate() {
        bind_world[i] = b.inv_bind.inverse();
    }

    // Map animation bones by name when valid names are available so subset rigs align cleanly.
    let valid_names = anim_bone_names.iter().filter(|s| !s.is_empty()).count() * 2 >= anim_bone_names.len().max(1);
    let mut name_map: HashMap<&str, usize> = HashMap::new();
    if valid_names {
        for (ai, aname) in anim_bone_names.iter().enumerate() {
            if !aname.is_empty() {
                name_map.entry(aname.as_str()).or_insert(ai);
            }
        }
    }
    let anim_world = if valid_names {
        anim_world_matrices(anim_bone_parents, locals)
    } else {
        None
    };

    let mut posed_world = vec![Mat4::IDENTITY; n];
    for i in 0..n {
        let mapped_idx = if valid_names {
            name_map.get(bones[i].name.as_str()).copied()
        } else if i < locals.len() {
            Some(i)
        } else {
            None
        }
        .filter(|&idx| idx < locals.len());

        let parent_mat = match bones[i].parent {
            Some(p) if p < n => posed_world[p],
            _ => Mat4::IDENTITY,
        };
        posed_world[i] = match (mapped_idx, anim_world.as_deref()) {
            (Some(ai), Some(world)) => world[ai],
            (Some(ai), None) => {
                let t = locals[ai];
                if ai == 0 || bones[i].name == "M_root" {
                    anchored_root(t)
                } else {
                    parent_mat * Mat4::from_scale_rotation_translation(t.scale, t.rot, t.pos)
                }
            }
            (None, _) => match bones[i].parent {
                Some(p) if p < n => parent_mat * bones[p].inv_bind * bind_world[i],
                _ => bind_world[i],
            },
        };
    }

    // Re-center horizontally by M_hip / M_pelvis if animation drifted far in XZ. The clip's own
    // pelvis is used when known, so every worn piece shifts with the body even without a hip bone.
    let is_pelvis = |name: &str| name == "M_hip" || name == "M_pelvis";
    let pelvis = anim_world
        .as_deref()
        .and_then(|world| {
            anim_bone_names
                .iter()
                .position(|nm| is_pelvis(nm))
                .and_then(|ai| world.get(ai))
                .copied()
        })
        .or_else(|| bones.iter().position(|b| is_pelvis(&b.name)).map(|i| posed_world[i]));
    let mut pelvis_xz = Vec3::ZERO;
    if let Some(pelvis) = pelvis {
        let p = pelvis.w_axis;
        if p.x.abs() > 2.5 || p.z.abs() > 2.5 {
            pelvis_xz = Vec3::new(p.x, 0.0, p.z);
        }
    }

    let mut skin = Vec::with_capacity(n);
    for i in 0..n {
        if pelvis_xz != Vec3::ZERO {
            posed_world[i].w_axis.x -= pelvis_xz.x;
            posed_world[i].w_axis.z -= pelvis_xz.z;
        }
        skin.push(posed_world[i] * bones[i].inv_bind);
    }

    (skin, posed_world)
}

impl LoadedAnimPack {
    fn sample_frame(
        &self,
        clip_start: u32,
        clip_end: u32,
        frame: u32,
    ) -> Option<Vec<LocalTransform>> {
        // Prefer exact [clip_start, clip_end] range match so overlapping clips in .animpack never collide.
        let clip = self
            .clips
            .iter()
            .find(|c| c.f0 == clip_start && c.f1 == clip_end)
            .or_else(|| {
                self.clips
                    .iter()
                    .filter(|c| frame >= c.f0 && frame <= c.f1)
                    .min_by_key(|c| c.f1 - c.f0)
            })
            .or_else(|| {
                self.clips.iter().min_by_key(|c| {
                    if frame < c.f0 {
                        c.f0 - frame
                    } else {
                        frame - c.f1
                    }
                })
            })?;

        let mut out = self.base_pose.clone();
        let nb = self.nb_bones;
        if clip.channels.len() < nb {
            return Some(out);
        }

        let frame_idx = frame.clamp(clip.f0, clip.f1) - clip.f0;
        let pos_sz = if clip.compressed_pos { 6usize } else { 12usize };

        // Decode constant channels (order: 0x08 scale, 0x10 rot, 0x20 pos)
        let mut off = 0usize;
        for (bi, &flag) in clip.channels.iter().enumerate() {
            if flag & 0x08 != 0 {
                if off + 12 <= clip.data.len() {
                    out[bi].scale = read_vec3_f32(&clip.data, off);
                }
                off += 12;
            }
        }
        for (bi, &flag) in clip.channels.iter().enumerate() {
            if flag & 0x10 != 0 {
                if off + 8 <= clip.data.len() {
                    out[bi].rot = read_quat_u16(&clip.data, off);
                }
                off += 8;
            }
        }
        for (bi, &flag) in clip.channels.iter().enumerate() {
            if flag & 0x20 != 0 {
                if off + pos_sz <= clip.data.len() {
                    out[bi].pos = read_pos(
                        &clip.data,
                        off,
                        clip.compressed_pos,
                        clip.trans_min,
                        clip.trans_range,
                    );
                }
                off += pos_sz;
            }
        }

        // Jump to animated frame block (order per frame: 0x01 scale, 0x02 rot, 0x04 pos)
        let anim_stride: usize = clip
            .channels
            .iter()
            .map(|&f| {
                (if f & 0x01 != 0 { 12 } else { 0 })
                    + (if f & 0x02 != 0 { 8 } else { 0 })
                    + (if f & 0x04 != 0 { pos_sz } else { 0 })
            })
            .sum();

        off += frame_idx as usize * anim_stride;
        for (bi, &flag) in clip.channels.iter().enumerate() {
            if flag & 0x01 != 0 {
                if off + 12 <= clip.data.len() {
                    out[bi].scale = read_vec3_f32(&clip.data, off);
                }
                off += 12;
            }
        }
        for (bi, &flag) in clip.channels.iter().enumerate() {
            if flag & 0x02 != 0 {
                if off + 8 <= clip.data.len() {
                    out[bi].rot = read_quat_u16(&clip.data, off);
                }
                off += 8;
            }
        }
        for (bi, &flag) in clip.channels.iter().enumerate() {
            if flag & 0x04 != 0 {
                if off + pos_sz <= clip.data.len() {
                    out[bi].pos = read_pos(
                        &clip.data,
                        off,
                        clip.compressed_pos,
                        clip.trans_min,
                        clip.trans_range,
                    );
                }
                off += pos_sz;
            }
        }

        Some(out)
    }
}

fn walk_bins(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk_bins(&p));
        } else if let Some(ext) = p.extension().and_then(|s| s.to_str())
            && (ext == "animpack" || ext == "dat") {
                out.push(p);
            }
    }
    out
}

pub fn parse_animpack_file(name: &str, path: &Path) -> Result<LoadedAnimPack> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read animpack {}", path.display()))?;
    parse_animpack_bytes(name, &bytes)
        .with_context(|| format!("failed to parse animpack {}", path.display()))
}

pub fn parse_animpack_bytes(name: &str, bytes: &[u8]) -> Result<LoadedAnimPack> {
    anyhow::ensure!(bytes.len() > 0x60, "animpack too small");
    let nb = read_u32(bytes, 0x44)? as usize;
    let _nf = read_u32(bytes, 0x48)?;
    let fps = read_u32(bytes, 0x4c)?;
    // Each bone owns 172 header bytes before the compressed block; reject counts the file
    // cannot hold before they size any allocation or loop.
    anyhow::ensure!(
        nb.checked_mul(172)
            .and_then(|n| n.checked_add(0x55 + 8))
            .is_some_and(|need| need <= bytes.len()),
        "animpack claims {nb} bones, more than a {}-byte file can hold",
        bytes.len()
    );

    let mut bone_names = Vec::with_capacity(nb);
    let mut bone_parents = Vec::with_capacity(nb);
    for bi in 0..nb {
        let noff = 0x55 + bi * 132;
        let parent = bytes
            .get(noff + 128..noff + 132)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .filter(|&p| p > 0 && (p as usize) <= nb)
            .map(|p| p as usize - 1);
        bone_parents.push(parent);
        if noff + 64 <= bytes.len() {
            let slice = &bytes[noff..noff + 64];
            let end = slice.iter().position(|&c| c == 0).unwrap_or(64);
            let s = &slice[..end];
            if !s.is_empty() && s.iter().all(|&c| c.is_ascii_graphic() || c == b'_') {
                bone_names.push(String::from_utf8_lossy(s).into_owned());
            } else {
                bone_names.push(String::new());
            }
        } else {
            bone_names.push(String::new());
        }
    }

    let comp_off = 0x55 + nb * 172;
    let comp_sz = read_u32(bytes, comp_off)? as usize;
    let uncomp_sz = read_u32(bytes, comp_off + 4)? as usize;
    // LZ4 can't expand more than ~255x; a bigger claim means a corrupt header,
    // and trusting it would let one bad file request gigabytes up front.
    if uncomp_sz > comp_slice_len_limit(bytes.len()) {
        anyhow::bail!("implausible decompressed size {uncomp_sz} for a {}-byte file", bytes.len());
    }
    let comp_slice = bytes
        .get(comp_off + 8..comp_off + 8 + comp_sz)
        .context("animpack LZ4 slice out of bounds")?;
    let dec = lz4_flex::block::decompress(comp_slice, uncomp_sz)
        .map_err(|e| anyhow::anyhow!("animpack LZ4 decompress error: {e}"))?;

    let nclips = read_u32(&dec, 0)? as usize;
    anyhow::ensure!(
        nclips.checked_mul(60).is_some_and(|need| need <= dec.len()),
        "animpack claims {nclips} clips, more than {} decompressed bytes can hold",
        dec.len()
    );
    let mut base_pose = Vec::with_capacity(nb);
    for bi in 0..nb {
        let bo = 0x18 + bi * 40;
        let scale = read_vec3_f32(&dec, bo);
        let rx = read_f32(&dec, bo + 12);
        let ry = read_f32(&dec, bo + 16);
        let rz = read_f32(&dec, bo + 20);
        let rw = read_f32(&dec, bo + 24);
        let rot = Quat::from_xyzw(rx, ry, rz, rw).normalize();
        let pos = read_vec3_f32(&dec, bo + 28);
        base_pose.push(LocalTransform { scale, rot, pos });
    }

    let mut off = 0x18 + nb * 40;
    let mut clips = Vec::with_capacity(nclips);
    for _ in 0..nclips {
        anyhow::ensure!(off + 60 + nb <= dec.len(), "unexpected EOF in animpack clips");
        let f0 = read_u32(&dec, off)?;
        let f1 = read_u32(&dec, off + 4)?;
        let fl = read_u32(&dec, off + 8)?;
        anyhow::ensure!(fl <= 1 && f1 >= f0, "invalid clip header fl={fl} f=[{f0},{f1}]");

        let trans_min = read_vec3_f32(&dec, off + 36);
        let trans_range = read_vec3_f32(&dec, off + 48);
        let channels = dec[off + 60..off + 60 + nb].to_vec();
        let frames = (f1 - f0 + 1) as usize;
        let compressed_pos = fl != 0;
        let pos_sz = if compressed_pos { 6 } else { 12 };

        let const_sz: usize = channels
            .iter()
            .map(|&x| {
                (if x & 0x08 != 0 { 12 } else { 0 })
                    + (if x & 0x10 != 0 { 8 } else { 0 })
                    + (if x & 0x20 != 0 { pos_sz } else { 0 })
            })
            .sum();
        let anim_sz: usize = channels
            .iter()
            .map(|&x| {
                (if x & 0x01 != 0 { 12 } else { 0 })
                    + (if x & 0x02 != 0 { 8 } else { 0 })
                    + (if x & 0x04 != 0 { pos_sz } else { 0 })
            })
            .sum();

        let data_start = off + 60 + nb;
        let data_end = data_start + const_sz + frames * anim_sz;
        anyhow::ensure!(data_end <= dec.len(), "clip data exceeds uncompressed size");

        clips.push(AnimClipData {
            f0,
            f1,
            compressed_pos,
            trans_min,
            trans_range,
            channels,
            data: dec[data_start..data_end].to_vec(),
        });
        off = data_end;
    }

    Ok(LoadedAnimPack {
        name: name.to_string(),
        nb_bones: nb,
        fps,
        bone_names,
        bone_parents,
        base_pose,
        clips,
    })
}

/// One clip line of `AnimationList.dat`, frames still 1-based as stored.
struct AnimListLine {
    pack: String,
    name: String,
    f0_1: u32,
    f1_1: u32,
    loop_flag: u32,
    speed: f32,
    particle_events: Vec<AnimParticleEvent>,
}

/// Walk every clip line of `AnimationList.dat`, including the packs that live in prop meshes.
fn walk_animation_list(bytes: &[u8], mut visit: impl FnMut(AnimListLine)) -> Result<()> {
    let mut off = 0usize;
    let _ver = read_u32(bytes, off)?;
    off += 4;
    let n_packs = read_u32(bytes, off)? as usize;
    off += 4;

    for _ in 0..n_packs {
        let pname = read_len_string(bytes, &mut off)?;
        let pack = pname.trim_end_matches(':').to_string();
        let cnt = read_u32(bytes, off)? as usize;
        off += 4;

        for _ in 0..cnt {
            let name = read_len_string(bytes, &mut off)?;
            let f0_1 = read_u32(bytes, off)?;
            let f1_1 = read_u32(bytes, off + 4)?;
            let loop_flag = read_u32(bytes, off + 8)?;
            let speed = read_f32(bytes, off + 12);
            let n_ev1 = read_u32(bytes, off + 27)? as usize;
            let n_ev2 = read_u32(bytes, off + 31)? as usize;
            off += 35;
            for _ in 0..n_ev1 {
                off += 4;
                let l1 = read_u32(bytes, off)? as usize;
                off += 4 + l1 + 37;
            }
            let mut particle_events = Vec::with_capacity(n_ev2.min(bytes.len() / 30));
            for _ in 0..n_ev2 {
                let ev_start = read_u32(bytes, off)?;
                let ev_end = read_u32(bytes, off + 4)?;
                off += 8;
                let effect_name = read_len_string(bytes, &mut off)?;
                let bone_name = read_len_string(bytes, &mut off)?;
                let offset = read_vec3_f32(bytes, off);
                off += 22;
                if !effect_name.is_empty() {
                    particle_events.push(AnimParticleEvent {
                        start_frame: ev_start,
                        end_frame: ev_end.max(ev_start),
                        effect_name,
                        bone_name,
                        offset,
                    });
                }
            }
            visit(AnimListLine {
                pack: pack.clone(),
                name,
                f0_1,
                f1_1,
                loop_flag,
                speed,
                particle_events,
            });
        }
    }
    Ok(())
}

pub fn parse_animation_list(
    path: &Path,
    pack_paths: &HashMap<String, PathBuf>,
) -> Result<Vec<AnimEntryMeta>> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut out = Vec::new();
    walk_animation_list(&bytes, |line| {
        if !pack_paths.contains_key(&line.pack) || is_internal_variant(&line.pack, &line.name) {
            return;
        }
        let start_frame = line.f0_1.saturating_sub(1);
        let end_frame = line.f1_1.saturating_sub(1).max(start_frame);
        out.push(AnimEntryMeta {
            category: classify_anim(&line.pack, &line.name, start_frame, end_frame),
            display_name: humanize_anim_name(&line.name),
            pack_name: line.pack,
            name: line.name,
            start_frame,
            end_frame,
            is_loop: line.loop_flag != 0,
            speed: line.speed,
            particle_events: line.particle_events,
        });
    })?;
    Ok(out)
}

/// Held frames of the clip a rigged prop carries in its own skeleton, from the `AnimationList.dat`
/// pack named after the prop's mesh. Frames are 0-based into that embedded clip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PropClipMarks {
    /// Last frame of the take-out clip: the prop as used in hand (an umbrella's open canopy,
    /// `umbrellatakeoutPropHold`).
    pub open_hold: Option<u32>,
    /// The pose the prop keeps while stowed (`umbrellaCloseHold`, `...PutBackPropHold`).
    pub closed_hold: Option<u32>,
}

/// `PropClipMarks` for every prop pack in `AnimationList.dat`, keyed by pack (= mesh) name.
pub fn parse_prop_clip_marks(path: &Path) -> Result<HashMap<String, PropClipMarks>> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut out: HashMap<String, PropClipMarks> = HashMap::new();
    walk_animation_list(&bytes, |line| {
        if line.pack.starts_with("CharKidAnim") {
            return;
        }
        let nl = line.name.to_ascii_lowercase();
        if !nl.ends_with("hold") {
            return;
        }
        let frame = line.f1_1.saturating_sub(1);
        let marks = out.entry(line.pack).or_default();
        if nl.contains("takeout") {
            marks.open_hold.get_or_insert(frame);
        } else if nl.contains("close") || nl.contains("putback") {
            marks.closed_hold.get_or_insert(frame);
        }
    })?;
    Ok(out)
}

/// `AnimationList.dat` under Sky's `data/assets` directory.
pub fn find_animation_list(assets_root: &Path) -> Option<PathBuf> {
    walk_bins(assets_root)
        .into_iter()
        .find(|p| p.file_name().and_then(|s| s.to_str()) == Some("AnimationList.dat"))
}

fn is_internal_variant(pack: &str, name: &str) -> bool {
    let nl = name.to_ascii_lowercase();
    // `dancePoseHugeIntroNoSound01` keeps trailing digits, so check the token itself.
    nl.contains("nosound")
        || nl.ends_with("silent")
        || nl.ends_with("alt")
        || nl.contains("cutstart")
        || nl.contains("cutend")
        || nl.contains("cuthold")
        || nl.starts_with("cine")
        || nl.contains("_cine")
        || (pack == "CharKidAnimGroundState" && nl.ends_with("act"))
        || nl.contains("sleepOnBed".to_ascii_lowercase().as_str())
        || nl.contains("sleeptostand")
        || nl.ends_with("dup")
}

fn classify_anim(pack: &str, name: &str, start_frame: u32, end_frame: u32) -> AnimCategory {
    let nl = name.to_ascii_lowercase();
    let is_single_idle = start_frame == end_frame
        && (nl.starts_with("idlestand")
            || nl.starts_with("idlesit")
            || nl.starts_with("idlesleep")
            || nl.starts_with("idlesquat"));
    if (pack == "CharKidAnimGroundState" && is_single_idle) || is_single_idle {
        AnimCategory::Stance
    } else if nl.starts_with("modifyreaction") || nl.contains("selfexam") {
        AnimCategory::Closet
    } else if pack.contains("Fly") || nl.starts_with("air") || nl.contains("dive") {
        AnimCategory::Flight
    } else if pack.contains("Emote")
        || nl.starts_with("wave")
        || nl == "small_clap"
        || nl.starts_with("gratitude")
        || nl.contains("dance")
    {
        AnimCategory::Emote
    } else {
        AnimCategory::Action
    }
}

fn humanize_anim_name(raw: &str) -> String {
    let mut s = raw
        .replace("Emote_2", "")
        .replace("EmoteLv1", "")
        .replace("EmoteLv2", " Lv2")
        .replace("Emotelvl2", " Lv2")
        .replace("Emotelvl", "")
        .replace("Emote", "")
        .replace("ModifyReaction", "Try On ")
        .replace("modifyReaction", "Try On ");
    s = s.replace('_', " ");
    let mut out = String::with_capacity(s.len() + 8);
    let mut prev_lower = false;
    for ch in s.chars() {
        if ch.is_ascii_uppercase() && prev_lower {
            out.push(' ');
        }
        if out.is_empty() {
            out.extend(ch.to_uppercase());
        } else {
            out.push(ch);
        }
        prev_lower = ch.is_ascii_lowercase();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parse enter/loop/end or intro/outro phase markers used by Sky emote clips.
fn parse_seq_phase(name: &str) -> Option<(String, AnimSeqPhase, String)> {
    // Trailing level: Lv1 / lvl2 / _Lv1
    let (stem, level) = split_level_suffix(name);

    // IntroNN → body is stem+NN (e.g. dancePoseHugeIntro01 + dancePoseHuge01).
    if let Some((base, digits)) = split_intro_with_digits(&stem) {
        return Some((base, AnimSeqPhase::Intro, format!("{level}{digits}")));
    }

    let stem_l = stem.to_ascii_lowercase();
    let phase_suf = [
        ("enter", AnimSeqPhase::Intro),
        ("intro", AnimSeqPhase::Intro),
        ("loop", AnimSeqPhase::Loop),
        ("end", AnimSeqPhase::Outro),
        ("outro", AnimSeqPhase::Outro),
    ];
    for (suf, phase) in phase_suf {
        if let Some(base) = stem_l.strip_suffix(suf) {
            if base.is_empty() {
                continue;
            }
            // Keep original casing for the base prefix length.
            let base_owned = stem[..base.len()].to_string();
            return Some((base_owned, phase, level));
        }
    }
    None
}

fn split_level_suffix(name: &str) -> (String, String) {
    let bytes = name.as_bytes();
    let n = bytes.len();
    // ...Lv1 / ...lvl2 / ...LV12
    if n >= 3 {
        let tail3 = &name[n.saturating_sub(3)..];
        let tl = tail3.to_ascii_lowercase();
        if tl.starts_with("lv") && tl.as_bytes().get(2).is_some_and(|c| c.is_ascii_digit()) {
            // extend through extra digits
            let mut i = n - 1;
            while i > 0 && bytes[i].is_ascii_digit() {
                i -= 1;
            }
            // i points at last non-digit; expect 'v' then 'l'
            if i >= 1
                && (bytes[i] == b'v' || bytes[i] == b'V')
                && (bytes[i - 1] == b'l' || bytes[i - 1] == b'L')
            {
                let start = i - 1;
                return (name[..start].to_string(), name[start..].to_string());
            }
        }
    }
    (name.to_string(), String::new())
}

fn split_intro_with_digits(stem: &str) -> Option<(String, String)> {
    let bytes = stem.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == bytes.len() || i == 0 {
        return None;
    }
    let digits = &stem[i..];
    let head = &stem[..i];
    let hl = head.to_ascii_lowercase();
    let base = hl.strip_suffix("intro")?;
    if base.is_empty() {
        return None;
    }
    Some((head[..base.len()].to_string(), digits.to_string()))
}

fn seq_group_key(pack: &str, base: &str, tag: &str) -> String {
    format!("{}|{}|{}", pack, base.to_ascii_lowercase(), tag.to_ascii_lowercase())
}

fn build_browser_items(all: &[AnimEntryMeta]) -> Vec<AnimBrowserItem> {
    use std::collections::HashSet;

    // Index by pack+lowercase name for intro→body pairing.
    let mut by_name: HashMap<(String, String), &AnimEntryMeta> = HashMap::new();
    for e in all {
        by_name.insert((e.pack_name.clone(), e.name.to_ascii_lowercase()), e);
    }

    // group_key → (phase, entry)
    let mut groups: HashMap<String, Vec<(AnimSeqPhase, AnimEntryMeta)>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut claimed: HashSet<(String, String)> = HashSet::new();

    // Pass 1: enter/loop/end (and intro/outro without required digits).
    for e in all {
        let Some((base, phase, tag)) = parse_seq_phase(&e.name) else {
            continue;
        };
        // Digit-tagged intros are handled in pass 2 with their body partner.
        if phase == AnimSeqPhase::Intro && !tag.is_empty() && tag.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let key = seq_group_key(&e.pack_name, &base, &tag);
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push((phase, e.clone()));
    }

    // Pass 2: IntroNN + bodyNN (dancePoseHugeIntro01 + dancePoseHuge01).
    for e in all {
        let Some((base, phase, tag)) = parse_seq_phase(&e.name) else {
            continue;
        };
        if phase != AnimSeqPhase::Intro || tag.is_empty() || !tag.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let body_name = format!("{base}{tag}");
        let Some(body) = by_name.get(&(e.pack_name.clone(), body_name.to_ascii_lowercase())) else {
            continue;
        };
        let key = seq_group_key(&e.pack_name, &base, &tag);
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        let slot = groups.entry(key).or_default();
        if !slot.iter().any(|(p, x)| *p == AnimSeqPhase::Intro && x.name == e.name) {
            slot.push((AnimSeqPhase::Intro, e.clone()));
        }
        if !slot
            .iter()
            .any(|(p, x)| *p == AnimSeqPhase::Loop && x.name == body.name)
        {
            slot.push((AnimSeqPhase::Loop, (*body).clone()));
        }
    }

    let mut items = Vec::new();
    for key in &order {
        let Some(parts) = groups.get_mut(key) else {
            continue;
        };
        parts.sort_by_key(|(p, e)| (*p, e.name.clone()));
        parts.dedup_by(|a, b| a.0 == b.0 && a.1.name == b.1.name && a.1.pack_name == b.1.pack_name);

        let phases: HashSet<AnimSeqPhase> = parts.iter().map(|(p, _)| *p).collect();
        // A real sequence needs a mid/body plus at least one enter/intro or end/outro.
        let is_seq = phases.contains(&AnimSeqPhase::Loop)
            && (phases.contains(&AnimSeqPhase::Intro) || phases.contains(&AnimSeqPhase::Outro));

        if !is_seq {
            continue;
        }

        for (_, e) in parts.iter() {
            claimed.insert((e.pack_name.clone(), e.name.clone()));
        }

        let category = parts
            .iter()
            .map(|(_, e)| e.category)
            .find(|c| *c == AnimCategory::Emote)
            .unwrap_or(parts[0].1.category);

        // Display from the loop/body name with phase tokens stripped.
        let label_src = parts
            .iter()
            .find(|(p, _)| *p == AnimSeqPhase::Loop)
            .or_else(|| parts.iter().find(|(p, _)| *p == AnimSeqPhase::Intro))
            .map(|(_, e)| e.name.as_str())
            .unwrap_or(parts[0].1.name.as_str());
        let display_name = humanize_seq_name(label_src);

        items.push(AnimBrowserItem::Sequence(AnimSequence {
            display_name,
            category,
            parts: parts.clone(),
        }));
    }

    for e in all {
        if claimed.contains(&(e.pack_name.clone(), e.name.clone())) {
            continue;
        }
        items.push(AnimBrowserItem::Single(e.clone()));
    }
    items
}

fn humanize_seq_name(raw: &str) -> String {
    let (stem, level) = split_level_suffix(raw);
    let bl = stem.to_ascii_lowercase();
    let mut base = stem.clone();
    for suf in ["enter", "intro", "loop", "end", "outro"] {
        if let Some(prefix) = bl.strip_suffix(suf)
            && !prefix.is_empty() {
                base = stem[..prefix.len()].to_string();
                break;
            }
    }
    let mut name = base;
    // Keep pose index digits that were part of IntroNN pairing.
    if let Some((b, digits)) = split_intro_with_digits(&name) {
        name = format!("{b}{digits}");
    }
    if !level.is_empty() {
        name.push_str(&level);
    }
    humanize_anim_name(&name)
}

fn build_curated_browser_items(
    browser: &[AnimBrowserItem],
    curated: &[AnimEntryMeta],
) -> Vec<AnimBrowserItem> {
    use std::collections::HashSet;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for clip in curated {
        let Some(item) = browser
            .iter()
            .find(|i| i.contains_clip(&clip.pack_name, &clip.name))
        else {
            continue;
        };
        let key = match item {
            AnimBrowserItem::Single(e) => format!("s:{}:{}", e.pack_name, e.name),
            AnimBrowserItem::Sequence(s) => {
                format!(
                    "q:{}:{}",
                    s.icon_entry().pack_name,
                    s.parts
                        .iter()
                        .map(|(_, e)| e.name.as_str())
                        .collect::<Vec<_>>()
                        .join("+")
                )
            }
        };
        if seen.insert(key) {
            out.push(item.clone());
        }
    }
    out
}

fn build_curated_entries(all: &[AnimEntryMeta]) -> Vec<AnimEntryMeta> {
    // High-signal curated poses & looping animations showcased at the top of the Pose/Anim picker.
    let priority: &[(&str, &str)] = &[
        ("CharKidAnimGroundState", "idleStand"),
        ("CharKidAnimGroundState", "idleStandHandsOut"),
        ("CharKidAnimGroundState", "idleStandProud"),
        ("CharKidAnimGroundState", "idleStandSassy"),
        ("CharKidAnimGroundState", "idleStandTough"),
        ("CharKidAnimGroundState", "idleSitState"),
        ("CharKidAnimGroundState", "idleSquatNeutral"),
        ("CharKidAnimGroundState", "idleSleepState"),
        ("CharKidAnimEmote_B", "loopDanceLoopLv1"),
        ("CharKidAnimEmote_E", "showDanceEmoteLv2"),
        ("CharKidAnimEmote_G", "jollyDanceEmoteLoopLv1"),
        ("CharKidAnimEmote_G", "penguinDanceEmoteLoopLv1"),
        ("CharKidAnimEmote_H", "hypedanceEmoteLoopLv1"),
        ("CharKidAnimEmote_H", "jellyDanceEmoteLoopLv2"),
        ("CharKidAnimEmote_F", "headbobEmoteLoopLv1"),
        ("CharKidAnimEmote_E", "spinTrickEmoteLoopLv1"),
        ("CharKidAnimPlayerAct", "waveLarge"),
        ("CharKidAnimEmote_C", "RespectEmotelvl2"),
        ("CharKidAnimEmote_C", "SalutationEmotelvl"),
        ("CharKidAnimEmote_C", "JoyEmotelvl"),
        ("CharKidAnimEmote_B", "bowEmote_2"),
        ("CharKidAnimEmote_B", "cheerEmote_2"),
        ("CharKidAnimEmote_B", "backFlipEmote_2"),
        ("CharKidAnimEmote_B", "sparklerLoopLv1"),
        ("CharKidAnimEmote_C", "KungFuEmotelvl"),
        ("CharKidAnimEmote_C", "JuggleEmote"),
        ("CharKidAnimEmote_B", "thumbsUpEmote_2Loop"),
        ("CharKidAnimEmote_B", "yawnEmote_2"),
        ("CharKidAnimEmote_H", "readingEmoteLoopLv1"),
        ("CharKidAnimEmote_H", "cartwheelEmoteLoopLv1"),
        ("CharKidAnimEmote_I", "airplaneArmsEmoteLoopLv1"),
        ("CharKidAnimEmote_E", "peekEmoteLoopLv1"),
        ("CharKidAnimPlayerAct", "modifyReactionCape01"),
        ("CharKidAnimFlyState", "airIdle"),
        ("CharKidAnimFlyState", "dive"),
        ("CharKidAnimSceneAct", "selfExamA"),
    ];
    let mut curated = Vec::new();
    for (pack, clip) in priority {
        if let Some(found) = all
            .iter()
            .find(|e| e.pack_name == *pack && e.name == *clip)
        {
            curated.push(found.clone());
        }
    }
    curated
}

fn read_u32(b: &[u8], off: usize) -> Result<u32> {
    let slice = b.get(off..off + 4).context("unexpected EOF reading u32")?;
    Ok(u32::from_le_bytes(slice.try_into()?))
}

fn read_f32(b: &[u8], off: usize) -> f32 {
    b.get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .map(f32::from_le_bytes)
        .unwrap_or(0.0)
}

fn read_vec3_f32(b: &[u8], off: usize) -> Vec3 {
    Vec3::new(read_f32(b, off), read_f32(b, off + 4), read_f32(b, off + 8))
}

fn read_len_string(b: &[u8], off: &mut usize) -> Result<String> {
    let len = read_u32(b, *off)? as usize;
    *off += 4;
    let slice = b.get(*off..*off + len).context("string exceeds buffer")?;
    *off += len;
    Ok(String::from_utf8_lossy(slice).into_owned())
}

fn read_quat_u16(b: &[u8], off: usize) -> Quat {
    let u = |k: usize| u16::from_le_bytes([b[off + k * 2], b[off + k * 2 + 1]]) as f32;
    let x = (u(0) - 32768.0) / 32767.0;
    let y = (u(1) - 32768.0) / 32767.0;
    let z = (u(2) - 32768.0) / 32767.0;
    let w = (u(3) - 32768.0) / 32767.0;
    let q = Quat::from_xyzw(x, y, z, w);
    if q.length_squared() > 1e-6 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn read_pos(b: &[u8], off: usize, compressed: bool, trans_min: Vec3, trans_range: Vec3) -> Vec3 {
    if !compressed {
        return read_vec3_f32(b, off);
    }
    let u = |k: usize| u16::from_le_bytes([b[off + k * 2], b[off + k * 2 + 1]]) as f32 / 65535.0;
    Vec3::new(
        trans_min.x + u(0) * trans_range.x,
        trans_min.y + u(1) * trans_range.y,
        trans_min.z + u(2) * trans_range.z,
    )
}


#[cfg(test)]
mod browser_seq_tests {
    use super::*;

    #[test]
    fn browser_groups_dance_pose_huge() {
        let Some(root) = crate::testing::sky_root("browser_groups_dance_pose_huge") else {
            return;
        };
        let sky = &root.join("data");
        let lib = AnimLibrary::load(sky).expect("load anims");
        let huge: Vec<_> = lib
            .browser_items
            .iter()
            .filter(|i| i.display_name().to_ascii_lowercase().contains("dance pose huge"))
            .collect();
        assert!(!huge.is_empty(), "expected dance pose huge tiles");
        assert!(
            huge.iter().all(|i| i.is_sequence()),
            "dance pose huge should be sequences, got: {:?}",
            huge.iter().map(|i| i.display_name()).collect::<Vec<_>>()
        );
        // No lone intro singles for dancePoseHugeIntro*
        let lone_intro = lib.browser_items.iter().any(|i| match i {
            AnimBrowserItem::Single(e) => e.name.to_ascii_lowercase().contains("danceposehugeintro"),
            _ => false,
        });
        assert!(!lone_intro, "intro clips must not appear as singles");

        let loop_dance = lib.browser_items.iter().find(|i| {
            i.is_sequence() && i.display_name().to_ascii_lowercase().contains("loop dance")
        });
        assert!(loop_dance.is_some(), "loop dance should be a sequence");
    }
}

#[cfg(test)]
mod diag_tests {
    use super::*;
    use crate::game::mesh::load_mesh_file;

    /// Worn pieces whose skeleton starts at `M_hip` (no `M_root`) must pose exactly like the body.
    #[test]
    fn partial_skeletons_pose_like_the_body() {
        let Some(root) = crate::testing::sky_root("partial_skeletons_pose_like_the_body") else {
            return;
        };
        let catalog = crate::kid::catalog::AssetCatalog::load(&root).unwrap();
        let mut lib = AnimLibrary::load(&root.join("data")).unwrap();
        let load = |item: &str| {
            let it = catalog.items.iter().find(|it| it.name == item).unwrap();
            load_mesh_file(catalog.resolve_mesh_path(&it.raw.mesh).unwrap()).unwrap()
        };
        let body = load("CharSkyKid_Body_ClassicShortPants");
        for clip in ["idleStand", "peekEmoteLoopLv1"] {
            let entry = lib.all_entries.iter().find(|e| e.name == clip).unwrap().clone();
            let (_, body_world) = lib
                .sample_pose_matrices(&body.bones, &entry, 0.0, true, 0.4, true, 1.0)
                .unwrap();
            for (item, bone) in [
                ("CharSkyKid_Horn_TuneBandMic_White", "M_hairCenterAUX"),
                ("CharSkyKid_Horn_BirthdayHat_01", "M_hairCenterAUX"),
                ("CharSkyKid_Neck_PresentBodyA", "M_chest"),
            ] {
                let mesh = load(item);
                assert_ne!(mesh.bones[0].name, "M_root", "{item} should still be a partial rig");
                let (_, world) = lib
                    .sample_pose_matrices(&mesh.bones, &entry, 0.0, true, 0.4, true, 1.0)
                    .unwrap();
                let at = |bones: &[Bone], w: &[Mat4]| {
                    w[bones.iter().position(|b| b.name == bone).unwrap()].w_axis.truncate()
                };
                let (got, want) = (at(&mesh.bones, &world), at(&body.bones, &body_world));
                assert!(got.distance(want) < 1e-3, "{item} {bone} in {clip}: {got:?} vs body {want:?}");
            }
        }
    }

    #[test]
    fn diag_idle_stand_arm_bones() {
        let Some(root) = crate::testing::sky_root("diag_idle_stand_arm_bones") else {
            return;
        };
        let sky_data = &root.join("data");
        let mut lib = AnimLibrary::load(sky_data).unwrap();
        let mesh_path = sky_data.join("assets/initial/Data/Meshes/Bin/Body_FortuneDragonRobe_StripAnim_CompOcc_ZipPos_ZipUvs_StripNorm.mesh");
        let mesh = load_mesh_file(&mesh_path).unwrap();
        let entry = lib.curated_entries.iter().find(|e| e.name == "idleStand").unwrap().clone();
        let skin = lib
            .sample_skin_matrices(&mesh.bones, &entry, 0.0, false, 0.0, true, 1.0)
            .unwrap();
        let (pos, _) = crate::kid::pose::skin_mesh_vertices(&mesh, &skin);
        let max_arm_x = pos
            .iter()
            .enumerate()
            .filter(|(vi, _)| mesh.positions[*vi].y > 9.5)
            .map(|(_, p)| p.x.abs())
            .fold(0.0f32, f32::max);
        let max_arm_z = pos
            .iter()
            .enumerate()
            .filter(|(vi, _)| mesh.positions[*vi].x.abs() > 4.0)
            .map(|(_, p)| p.z.abs())
            .fold(0.0f32, f32::max);
        println!("idleStand arm bounds: max |x| = {max_arm_x:.2}, max |z| = {max_arm_z:.2}");
        assert!(max_arm_x <= 3.0, "arm spike in X: {max_arm_x}");
        assert!(max_arm_z <= 2.4, "arm spike in Z: {max_arm_z}");
    }
}

fn comp_slice_len_limit(file_len: usize) -> usize {
    file_len.saturating_mul(255).max(1 << 20)
}

#[cfg(test)]
mod loop_tests {
    use super::*;

    fn bone(x: f32) -> Vec<LocalTransform> {
        vec![
            LocalTransform::default(),
            LocalTransform { rot: Quat::from_rotation_x(x), ..LocalTransform::default() },
        ]
    }

    /// The test bone's angle `at` frames into playing a clip with these key angles.
    fn play(seam: &LoopSeam, keys: &[f32], at: f32) -> f32 {
        let l = seam.sample(seam.wrap(at), false, |k| keys.get(k as usize).map(|x| bone(*x))).unwrap();
        2.0 * l[1].rot.x.atan2(l[1].rot.w)
    }

    fn seam_of(keys: &[f32]) -> LoopSeam {
        LoopSeam::measure(keys.len() as u32, 30.0, |k| keys.get(k as usize).map(|x| bone(*x)))
    }

    #[test]
    fn repeats_neither_hold_nor_jump() {
        let wave = |n: usize, of: f32| -> Vec<f32> { (0..n).map(|k| 0.5 * (std::f32::consts::TAU * k as f32 / of).sin()).collect() };
        // 13 keys with the first repeated, 12 without it: both are the same 12-frame wave.
        for keys in [wave(13, 12.0), wave(12, 12.0)] {
            let seam = seam_of(&keys);
            assert_eq!(seam.period(), 12.0, "{seam:?}");
            for k in 0..240 {
                let t = k as f32 * 0.1;
                let want = 0.5 * (std::f32::consts::TAU * t / 12.0).sin();
                assert!((play(&seam, &keys, t) - want).abs() < 0.02, "{seam:?} at {t}");
            }
        }
        // A one-shot that ends elsewhere eases back instead of snapping.
        let keys: Vec<f32> = (0..30).map(|k| (k as f32 / 29.0).powi(2)).collect();
        let seam = seam_of(&keys);
        assert!(matches!(seam.kind, SeamKind::Eased(_)), "{seam:?}");
        let h = 0.1;
        let worst = (0..800).map(|k| (play(&seam, &keys, (k + 1) as f32 * h) - play(&seam, &keys, k as f32 * h)).abs()).fold(0.0, f32::max);
        assert!(worst < 0.04, "largest step {worst}");
    }

    /// Every looping game clip moves through its repeat at about the pace it has elsewhere.
    #[test]
    fn game_clips_repeat_smoothly() {
        let Some(root) = crate::testing::sky_root("game_clips_repeat_smoothly") else {
            return;
        };
        let mut lib = AnimLibrary::load(&root.join("data")).unwrap();
        let clips: Vec<_> = lib.all_entries.iter().filter(|e| e.is_animated() && e.frame_count() > 3).cloned().collect();
        let mut kinds = [0usize; 3];
        let mut bad = Vec::new();
        for e in clips {
            if lib.ensure_pack(&e.pack_name).is_none() {
                continue;
            }
            let seam = lib.loop_seam(&e);
            kinds[match seam.kind {
                SeamKind::Closed => 0,
                SeamKind::Open => 1,
                _ => 2,
            }] += 1;
            let pack = &lib.loaded_packs[&e.pack_name];
            let at = |t: f32| {
                seam.sample(seam.wrap(t), true, |k| pack.sample_frame(e.start_frame, e.end_frame, e.start_frame + k)).unwrap()
            };
            let dist = |a: &[LocalTransform], b: &[LocalTransform]| {
                a.iter().zip(b).skip(1).map(|(x, y)| x.rot.angle_between(y.rot).powi(2) + (x.pos - y.pos).length_squared()).sum::<f32>().sqrt()
            };
            let (n, h) = (e.frame_count() as f32, 0.25);
            let walk = |from: f32, to: f32| {
                let steps = ((to - from) / h).ceil() as usize;
                let mut prev = at(from);
                let mut worst = 0f32;
                for k in 1..=steps {
                    let now = at(from + k as f32 * h);
                    assert!(now.iter().all(|l| l.rot.is_finite() && l.pos.is_finite()), "{}", e.name);
                    worst = worst.max(dist(&prev, &now));
                    prev = now;
                }
                worst
            };
            let inside = walk(0.0, n - 1.0);
            let across = walk(n - 2.0, seam.period() + 1.0);
            if across > 2.5 * inside.max(0.03) {
                bad.push(format!("{} {} {seam:?}: {across:.3} vs {inside:.3}", e.pack_name, e.name));
            }
        }
        eprintln!("closed {} open {} eased {}; {} rough", kinds[0], kinds[1], kinds[2], bad.len());
        assert!(bad.len() < 20, "{}", bad.join("\n"));
    }
}
