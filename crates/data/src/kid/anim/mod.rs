mod browse;
mod fold;
mod levels;
mod list;
mod own;
mod pack;
mod pose;
mod seam;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};
use crate::bytes::u32_at;
use crate::game::mesh::Bone;
use crate::kid::motion::Rest;
pub use browse::{AnimBrowserItem, AnimSeqPhase, AnimSequence, level_of_name};
use browse::{build_browser_items, build_curated_browser_items, build_curated_entries, classify_anim, humanize_anim_name, is_internal_variant};
pub use fold::{MAX_FOLD_STRETCH, fold_stretch};
pub use levels::{EmoteFamily, EmoteLevel, group_emotes};
pub use list::{PropClipMarks, PropClipTable, find_animation_list, parse_animation_list, parse_prop_clip_marks};
pub use own::{CLIP_RATE, OWN_PACK, own_clip, own_id};
pub use pack::{parse_animpack_bytes, parse_animpack_file};
use pack::{read_f32, read_len_string, read_pos, read_quat_u16, read_vec3_f32, walk_bins};
pub use pose::{build_pose_matrices_from_locals, build_skin_matrices_from_locals, embedded_frame_skin};
pub use seam::LoopSeam;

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
    /// Its particle effects are shown. Off for the odd levels of an emote: the effects belong to
    /// the even ones, see [`EmoteLevel`].
    pub effects: bool,
}

/// A clip whose hips get further than this from the kid's place is played on the spot.
const WANDER: f32 = 2.5;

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
pub struct LoadedAnimPack {
    pub name: String,
    pub nb_bones: usize,
    pub fps: u32,
    bone_names: Vec<String>,
    /// Parent of each animation bone, from the same 1-based link the mesh skeleton tail uses.
    bone_parents: Vec<Option<usize>>,
    base_pose: Vec<LocalTransform>,
    clips: Vec<AnimClipData>,
    /// Set when the one clip is an animation of the user's.
    own: Option<Box<own::OwnClip>>,
}

/// Registry holding `AnimationList.dat` metadata and lazily decompressed `.animpack` archives.
pub struct AnimLibrary {
    pack_paths: HashMap<String, PathBuf>,
    loaded_packs: HashMap<String, Arc<LoadedAnimPack>>,
    rest: Option<Arc<Rest>>,
    /// How each clip played so far meets its own start, by (pack, first key, last key).
    seams: HashMap<(String, u32, u32), LoopSeam>,
    /// Where each bone of a pack is in another pack's list, by the two pack names. Worked out
    /// once: a crossfade needs it every frame.
    bone_maps: HashMap<String, HashMap<String, Arc<[Option<u16>]>>>,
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

    /// Finds the `.animpack` files and reads `AnimationList.dat` of an install, its `data` folder
    /// or the assets themselves.
    pub fn load(game_data_root: &Path) -> Result<Self> {
        let assets_root = crate::game::install::assets_dir(game_data_root);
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
            rest: None,
            seams: HashMap::new(),
            bone_maps: HashMap::new(),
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
                    self.loaded_packs.insert(pack_name.to_string(), Arc::new(pack));
                }
                Err(e) => {
                    eprintln!("warning: failed loading animpack {pack_name}: {e:#}");
                    // It is asked for in every frame, and will not get better.
                    self.pack_paths.remove(pack_name);
                    return None;
                }
            }
        }
        self.loaded_packs.get(pack_name).map(Arc::as_ref)
    }

    /// Evaluate skin matrices for `bones` at `entry` + `anim_elapsed_sec`.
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
            effects: true,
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
        self.sample_layers(bones, clip, fade.as_slice())
    }

    /// The same with any number of clips mixed over the first, one after the other: each is
    /// taken by its weight (0 to 1) of what lies under it. A walk that turns into a run, or the
    /// poses of a flight, are made this way.
    pub fn sample_layers(
        &mut self,
        bones: &[Bone],
        clip: &ClipSample,
        layers: &[(&ClipSample, f32)],
    ) -> Option<(Vec<Mat4>, Vec<Mat4>, f32)> {
        if bones.is_empty() {
            return None;
        }
        let mixed: Vec<_> = layers
            .iter()
            .filter(|(_, w)| *w > 1e-3)
            .filter_map(|(c, w)| Some((*c, w.min(1.0), self.sample_locals(c)?.0)))
            .collect();
        let (mut locals, frame) = self.sample_locals(clip)?;
        let pack = self.loaded_packs.get(&clip.entry.pack_name)?;
        for (other, w, theirs) in mixed {
            let Some(other_pack) = self.loaded_packs.get(&other.entry.pack_name) else { continue };
            // Packs order their bones differently, so match them by name.
            let map = self.bone_maps.entry(clip.entry.pack_name.clone()).or_default();
            let map = match map.get(&other.entry.pack_name) {
                Some(m) => m.clone(),
                None => map.entry(other.entry.pack_name.clone()).or_insert_with(|| bone_map(pack, other_pack)).clone(),
            };
            for (l, from) in locals.iter_mut().zip(map.iter()) {
                if let Some(o) = from.and_then(|i| theirs.get(i as usize)) {
                    l.scale = l.scale.lerp(o.scale, w);
                    l.rot = l.rot.slerp(o.rot, w);
                    l.pos = l.pos.lerp(o.pos, w);
                }
            }
        }
        let (skin, world) = pose::pose_matrices(bones, &pack.bone_names, &pack.bone_parents, &locals, pack.own.is_none());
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

/// For each bone of `pack`, the place of the bone of that name in `other`, when it has one. A
/// name that appears twice in `other` counts for its last place, as a map built from the names
/// would have it.
fn bone_map(pack: &LoadedAnimPack, other: &LoadedAnimPack) -> Arc<[Option<u16>]> {
    let by_name: HashMap<&str, u16> =
        other.bone_names.iter().enumerate().filter(|(_, n)| !n.is_empty()).map(|(i, n)| (n.as_str(), i as u16)).collect();
    pack.bone_names.iter().map(|n| by_name.get(n.as_str()).copied()).collect()
}

/// The bones of the body's core: hips, spine, neck and head. The clips of the game carry scale
/// tracks on them (the head down to a third of its width while dozing off, the spine to twice
/// its size in a belly scratch, the head even below zero) that make the kid shrink or swell when
/// they are applied, so they are not. Hands, cape and wing bones keep theirs: those are the
/// squash and stretch of flapping and posing.
pub fn is_core_bone(name: &str) -> bool {
    matches!(name, "M_root" | "M_hip" | "M_pelvis" | "M_chest" | "M_head") || name.starts_with("M_spine") || name.starts_with("M_neck")
}

impl LoadedAnimPack {
    /// One key of a clip, the body's core at its natural size.
    fn sample_frame(&self, clip_start: u32, clip_end: u32, frame: u32) -> Option<Vec<LocalTransform>> {
        let mut locals = self.sample_keyed(clip_start, clip_end, frame)?;
        if self.own.is_none() {
            for (l, name) in locals.iter_mut().zip(&self.bone_names) {
                if is_core_bone(name) {
                    l.scale = Vec3::ONE;
                }
            }
        }
        Some(locals)
    }

    fn sample_keyed(
        &self,
        clip_start: u32,
        clip_end: u32,
        frame: u32,
    ) -> Option<Vec<LocalTransform>> {
        if let Some(own) = &self.own {
            return own.sample(self, frame);
        }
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
