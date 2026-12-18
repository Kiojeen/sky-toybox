//! Clips made from the user's animations. They are worked out when they are played, so a change
//! shows at once and costs no more than playing does.

use super::*;
use crate::kid::pose::joint_of;
use crate::kid::motion::{BaseKind, ClipName, Motion, RATE, Rest};
use std::sync::Arc;

/// Clips run at half their stored pace at speed 1, which is the pace emotes have in Sky.
pub const CLIP_RATE: f32 = 0.5;
/// What the pack of an own clip is called: this and the animation's id.
pub const OWN_PACK: &str = "own:";
const STAND: (&str, &str) = ("CharKidAnimGroundState", "idleStand");

/// What a pack holds instead of stored frames when its clip is the user's.
#[derive(Clone, Debug)]
pub(super) struct OwnClip {
    motion: Motion,
    under: Vec<Under>,
    rest: Option<Arc<Rest>>,
    /// Bones with parents before their children.
    order: Vec<usize>,
    hip: Option<usize>,
}

/// A clip of the game's that plays underneath.
#[derive(Clone, Debug)]
struct Under {
    pack: Arc<LoadedAnimPack>,
    entry: AnimEntryMeta,
    seam: LoopSeam,
    /// Frames a clip second, and how many clip seconds it takes.
    rate: f32,
    secs: f32,
    /// Its bone for each bone of the first one's skeleton.
    bones: Vec<Option<usize>>,
}

impl Under {
    fn locals(&self, secs: f32) -> Option<Vec<LocalTransform>> {
        let n = self.entry.frame_count();
        let f = if n <= 1 { 0.0 } else { self.seam.wrap(secs.max(0.0) * self.rate) };
        self.seam.sample(f, self.rate < 20.0, |k| self.pack.sample_frame(self.entry.start_frame, self.entry.end_frame, self.entry.start_frame + k))
    }
}

/// The clip an own animation is played by.
pub fn own_clip(id: u64) -> ClipName {
    ClipName { pack: format!("{OWN_PACK}{id}"), name: id.to_string() }
}

/// The animation a clip name belongs to.
pub fn own_id(pack: &str) -> Option<u64> {
    pack.strip_prefix(OWN_PACK)?.parse().ok()
}

impl AnimLibrary {
    /// The kid's T-pose, which imported movement and the T-pose itself need.
    pub fn set_rest(&mut self, rest: Arc<Rest>) {
        self.rest = Some(rest);
    }

    pub fn rest(&self) -> Option<&Arc<Rest>> {
        self.rest.as_ref()
    }

    /// Makes an animation of the user's a clip that plays like the game's own. `None` when the
    /// game's stance, which every one starts from, is missing.
    pub fn set_own(&mut self, motion: &Motion) -> Option<AnimEntryMeta> {
        let ClipName { pack: name, name: clip } = own_clip(motion.id);
        self.forget_own(motion.id);
        let stand = ClipName { pack: STAND.0.into(), name: STAND.1.into() };
        let clips = match &motion.base.kind {
            BaseKind::Emote { clips, .. } => clips.as_slice(),
            _ => &[],
        };
        let mut found: Vec<AnimEntryMeta> = clips.iter().filter_map(|c| self.entry_of(c)).collect();
        if found.is_empty() {
            found.extend(self.entry_of(&stand));
        }
        let mut under: Vec<Under> = Vec::with_capacity(found.len());
        let n = found.len();
        for (i, entry) in found.into_iter().enumerate() {
            let last = i + 1 == n;
            self.ensure_pack(&entry.pack_name)?;
            let seam = if last { self.loop_seam(&entry) } else { LoopSeam::once(entry.frame_count()) };
            let (rate, secs) = (self.frames_per_sec(&entry), self.pass_secs(&entry, last));
            let pack = self.loaded_packs.get(&entry.pack_name)?.clone();
            let first = under.first().map_or(&pack, |u| &u.pack);
            let bones = first.bone_names.iter().map(|b| pack.bone_names.iter().position(|x| !x.is_empty() && x == b)).collect();
            under.push(Under { pack, entry, seam, rate, secs, bones });
        }
        let skeleton = under.first()?.pack.clone();
        let own = OwnClip {
            order: parents_first(&skeleton.bone_parents)?,
            hip: skeleton.bone_names.iter().position(|b| b == "M_hip"),
            motion: motion.clone(),
            under,
            rest: self.rest.clone(),
        };
        let pack = LoadedAnimPack {
            name: name.clone(),
            nb_bones: skeleton.nb_bones,
            // Twice the true rate, as clips are played at half their pace.
            fps: (RATE / CLIP_RATE) as u32,
            bone_names: skeleton.bone_names.clone(),
            bone_parents: skeleton.bone_parents.clone(),
            base_pose: skeleton.base_pose.clone(),
            clips: Vec::new(),
            own: Some(Box::new(own)),
        };
        self.loaded_packs.insert(name.clone(), Arc::new(pack));
        Some(AnimEntryMeta {
            pack_name: name,
            name: clip,
            display_name: motion.name.clone(),
            category: AnimCategory::Emote,
            start_frame: 0,
            end_frame: motion.frames.max(1),
            is_loop: motion.looping,
            speed: 1.0,
            particle_events: Vec::new(),
        })
    }

    pub fn forget_own(&mut self, id: u64) {
        let pack = own_clip(id).pack;
        self.loaded_packs.remove(&pack);
        self.seams.retain(|(p, _, _), _| *p != pack);
        self.bone_maps.remove(&pack);
        for maps in self.bone_maps.values_mut() {
            maps.remove(&pack);
        }
    }

    fn entry_of(&self, c: &ClipName) -> Option<AnimEntryMeta> {
        self.all_entries.iter().find(|e| e.pack_name == c.pack && e.name == c.name).cloned()
    }
}

/// `None` when the parents go round in a circle.
fn parents_first(parents: &[Option<usize>]) -> Option<Vec<usize>> {
    let mut order = Vec::with_capacity(parents.len());
    let mut done = vec![false; parents.len()];
    while order.len() < parents.len() {
        let before = order.len();
        for (i, p) in parents.iter().enumerate() {
            if !done[i] && p.is_none_or(|p| done[p]) {
                done[i] = true;
                order.push(i);
            }
        }
        if order.len() == before {
            return None;
        }
    }
    Some(order)
}

impl OwnClip {
    /// Every bone at a frame of the animation.
    pub(super) fn sample(&self, pack: &LoadedAnimPack, frame: u32) -> Option<Vec<LocalTransform>> {
        let frame = frame as f32;
        let secs = self.motion.base.secs(frame);
        let mut locals = self.underneath(secs)?;
        let parents = &pack.bone_parents;
        match &self.motion.base.kind {
            BaseKind::Standing | BaseKind::Emote { .. } => {}
            BaseKind::TPose => {
                if let Some(rest) = &self.rest {
                    self.turn_to(pack, &mut locals, |b| rest.facing(b));
                    self.lift(&mut locals, rest, Vec3::ZERO);
                }
            }
            BaseKind::Track(t) => {
                if let Some(rest) = &self.rest {
                    let f = secs * RATE;
                    self.turn_to(pack, &mut locals, |b| Some(t.turn(b, f)? * rest.facing(b)?));
                    let mut way = t.hips(f);
                    if self.motion.base.in_place {
                        (way.x, way.z) = (0.0, 0.0);
                    }
                    self.lift(&mut locals, rest, way * rest.hip_height());
                }
            }
        }
        self.stay(parents, &mut locals);

        let bend = self.motion.bend(frame);
        let has_top = pack.bone_names.iter().any(|b| b == "M_neckTop");
        let mut world = vec![Quat::IDENTITY; locals.len()];
        for &i in &self.order {
            let above = parents[i].map_or(Quat::IDENTITY, |p| world[p]);
            if Some(i) == self.hip {
                locals[i].pos += above.inverse() * bend.shift;
            }
            let mut turned = above * locals[i].rot;
            if let Some(joint) = joint_of(&pack.bone_names[i], has_top)
                && let Some((_, by)) = bend.turns.iter().find(|(b, _)| *b == joint)
            {
                turned = (*by * turned).normalize();
                locals[i].rot = (above.inverse() * turned).normalize();
            }
            world[i] = turned;
        }
        Some(locals)
    }

    /// What plays underneath, in the first clip's order of bones.
    fn underneath(&self, secs: f32) -> Option<Vec<LocalTransform>> {
        let still = !matches!(self.motion.base.kind, BaseKind::Emote { .. });
        let mut left = if still { 0.0 } else { secs.max(0.0) * CLIP_RATE };
        let (last, before) = self.under.split_last()?;
        let mut now = last;
        for u in before {
            if left < u.secs {
                now = u;
                break;
            }
            left -= u.secs;
        }
        let got = now.locals(left)?;
        let first = &self.under[0].pack;
        if std::ptr::eq(now, &self.under[0]) {
            return Some(got);
        }
        Some(now.bones.iter().zip(&first.base_pose).map(|(b, rest)| b.and_then(|b| got.get(b)).copied().unwrap_or(*rest)).collect())
    }

    /// Turns the bones `to` knows to face that way, and leaves the others as they hang.
    fn turn_to(&self, pack: &LoadedAnimPack, locals: &mut [LocalTransform], to: impl Fn(&str) -> Option<Quat>) {
        let mut world = vec![Quat::IDENTITY; locals.len()];
        for &i in &self.order {
            let above = pack.bone_parents[i].map_or(Quat::IDENTITY, |p| world[p]);
            if let Some(q) = to(&pack.bone_names[i]) {
                locals[i].rot = (above.inverse() * q).normalize();
                world[i] = q;
            } else {
                world[i] = above * locals[i].rot;
            }
        }
    }

    /// Puts the hips where they are in the T-pose, moved by `by`.
    fn lift(&self, locals: &mut [LocalTransform], rest: &Rest, by: Vec3) {
        let (Some(h), Some(at)) = (self.hip, rest.place("M_hip")) else { return };
        let (above, turn) = self.above(&self.under[0].pack.bone_parents, locals, h);
        locals[h].pos = turn.inverse() * (at + by - above);
    }

    /// Place and turn of what a bone hangs from.
    fn above(&self, parents: &[Option<usize>], locals: &[LocalTransform], bone: usize) -> (Vec3, Quat) {
        let mut chain = Vec::new();
        let mut at = parents[bone];
        while let Some(p) = at.filter(|_| chain.len() <= parents.len()) {
            chain.push(p);
            at = parents[p];
        }
        let (mut pos, mut turn) = (Vec3::ZERO, Quat::IDENTITY);
        for (k, &i) in chain.iter().rev().enumerate() {
            let l = locals[i];
            // The root stays over the kid's own place.
            pos += turn * if k == 0 { Vec3::new(0.0, l.pos.y, 0.0) } else { l.pos };
            turn *= l.rot;
        }
        (pos, turn)
    }

    /// Emotes that wander off are played on the spot, as the game's clips are.
    fn stay(&self, parents: &[Option<usize>], locals: &mut [LocalTransform]) {
        let Some(h) = self.hip.filter(|_| matches!(self.motion.base.kind, BaseKind::Emote { .. })) else { return };
        let (above, turn) = self.above(parents, locals, h);
        let at = above + turn * locals[h].pos;
        if at.x.abs() > WANDER || at.z.abs() > WANDER {
            locals[h].pos = turn.inverse() * (Vec3::new(0.0, at.y, 0.0) - above);
        }
    }
}
