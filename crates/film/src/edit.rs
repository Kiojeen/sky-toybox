//! Changing a film: cutting, trimming, reordering. The timeline and shortcuts call these, so a
//! cut means the same thing wherever it is made.

use crate::camera::{CameraKey, CameraTrack};
use crate::model::{Act, Film, MIN_SHOT, Mark, Role, Shot, SoundClip, SoundTrack, Title};

/// Shortest emote, sound or title.
pub const MIN_CLIP: f32 = 0.1;

/// Something taken out of a film to put in again, in this film or in another.
#[derive(Clone, Debug, PartialEq)]
pub enum Copied {
    Shot(Shot),
    Sound(SoundClip),
    Title(Title),
    Act(Act),
    /// What one kid does in a shot: emotes and path.
    Role(Role),
    /// The camera of a shot: its keys, its shake and whom it follows.
    Camera(CameraTrack),
}

impl Copied {
    /// What it is called in a message: "shot", "camera".
    pub fn name(&self) -> &'static str {
        match self {
            Self::Shot(_) => "shot",
            Self::Sound(_) => "sound",
            Self::Title(_) => "title",
            Self::Act(_) => "emote",
            Self::Role(_) => "kid's part",
            Self::Camera(_) => "camera",
        }
    }
}

impl CameraTrack {
    /// The track before and from `t` on, the second starting at 0. Each gets a key at the cut,
    /// so neither part moves differently from the whole.
    pub fn split(&self, t: f32) -> (Self, Self) {
        if self.keys.len() < 2 {
            return (self.clone(), self.clone());
        }
        let at = self.at(t);
        let (mut a, mut b) = (self.clone(), self.clone());
        a.keys.retain(|k| k.t < t - 0.02);
        a.keys.push(CameraKey { t, pose: at, ease: Default::default() });
        let ease = self.keys.iter().rev().find(|k| k.t <= t).map_or(Default::default(), |k| k.ease);
        b.keys.retain(|k| k.t > t + 0.02);
        for k in &mut b.keys {
            k.t -= t;
        }
        b.keys.insert(0, CameraKey { t: 0.0, pose: at, ease });
        (a, b)
    }
}

impl Act {
    /// Cuts the beginning off without changing what plays when.
    fn cut_front(&mut self, by: f32) {
        self.start += by;
        self.secs -= by;
        self.trim += by;
    }

    /// Moves the beginning by `by` seconds and leaves the end where it is.
    pub fn pull_front(&mut self, by: f32) {
        self.cut_front(by.clamp(-self.start.max(0.0), (self.secs - MIN_CLIP).max(0.0)));
        self.trim = self.trim.max(0.0);
    }
}

/// Slowest and fastest pace a path can be set to, studio units a second.
pub const PACES: std::ops::RangeInclusive<f32> = 2.0..=80.0;
/// Least time between two marks, so a mark on top of the last still takes a moment.
const LEAST_LEG: f32 = 0.2;

impl Role {
    /// How far apart marks `i - 1` and `i` are, straight, in studio units.
    fn leg(&self, i: usize) -> f32 {
        (glam::Vec3::from(self.path[i].pos) - glam::Vec3::from(self.path[i - 1].pos)).length()
    }

    /// The pace of the whole path: its length over its time. `None` without two marks.
    pub fn pace_now(&self) -> Option<f32> {
        let (a, b) = (self.path.first()?, self.path.last()?);
        if self.path.len() < 2 || b.t - a.t < 1e-3 {
            return None;
        }
        Some((1..self.path.len()).map(|i| self.leg(i)).sum::<f32>() / (b.t - a.t))
    }

    /// The pace of the leg that ends at mark `i`.
    pub fn pace_to(&self, i: usize) -> Option<f32> {
        (i > 0 && i < self.path.len()).then(|| self.leg(i) / (self.path[i].t - self.path[i - 1].t).max(1e-3))
    }

    /// Walks the whole path at `speed` units a second from where it starts, so its time follows
    /// from its length. Later marks are added at that pace too. Returns when it ends.
    pub fn set_pace(&mut self, speed: f32) -> f32 {
        let speed = speed.clamp(*PACES.start(), *PACES.end());
        self.pace = Some(speed);
        for i in 1..self.path.len() {
            self.path[i].t = self.path[i - 1].t + (self.leg(i) / speed).max(LEAST_LEG);
        }
        self.path.last().map_or(0.0, |m| m.t)
    }

    /// Walks the leg to mark `i` at `speed`; the marks after it keep their own paces and move
    /// with it. Returns when the path ends.
    pub fn set_pace_to(&mut self, i: usize, speed: f32) -> f32 {
        if i > 0 && i < self.path.len() {
            let speed = speed.clamp(*PACES.start(), *PACES.end());
            let by = self.path[i - 1].t + (self.leg(i) / speed).max(LEAST_LEG) - self.path[i].t;
            for m in &mut self.path[i..] {
                m.t += by;
            }
        }
        self.path.last().map_or(0.0, |m| m.t)
    }

    fn split(&self, t: f32) -> (Self, Self) {
        let (mut a, mut b) = (self.clone(), self.clone());
        a.acts.retain(|x| x.start < t - MIN_CLIP);
        for x in &mut a.acts {
            x.secs = x.secs.min(t - x.start);
        }
        b.acts.retain(|x| x.start + x.secs > t + MIN_CLIP);
        for x in &mut b.acts {
            if x.start < t {
                x.cut_front(t - x.start);
            }
            x.start -= t;
        }
        if self.path.len() > 1
            && let Some(p) = self.place(t)
        {
            let here = Mark { t, pos: p.pos, yaw_deg: None };
            a.path.retain(|m| m.t < t - 0.05);
            a.path.push(here);
            b.path.retain(|m| m.t > t + 0.05);
            for m in &mut b.path {
                m.t -= t;
            }
            b.path.insert(0, Mark { t: 0.0, ..here });
        }
        (a, b)
    }
}

impl Shot {
    /// Moves everything inside the shot `by` seconds later, or earlier, and changes its length
    /// to match: dragging the shot's front edge.
    pub fn pull_front(&mut self, by: f32) {
        let by = by.max(MIN_SHOT - self.secs);
        self.secs += by;
        if by < 0.0 {
            let cut = -by;
            self.camera = self.camera.split(cut).1;
            for r in &mut self.roles {
                *r = r.split(cut).1;
            }
            return;
        }
        for k in &mut self.camera.keys {
            k.t += by;
        }
        for r in &mut self.roles {
            for a in &mut r.acts {
                a.start += by;
            }
            for m in &mut r.path {
                m.t += by;
            }
        }
    }
}

impl Shot {
    /// Takes over the camera of another shot. Keys past this shot's end are left out; the first
    /// one stays whatever its time.
    pub fn paste_camera(&mut self, camera: &CameraTrack) {
        let mut c = camera.clone();
        let secs = self.secs;
        let mut n = 0;
        c.keys.retain(|k| {
            n += 1;
            n == 1 || k.t <= secs
        });
        self.camera = c;
    }
}

impl SoundClip {
    /// Drags the front edge: later cuts into the sound, earlier brings back what was cut.
    pub fn pull_front(&mut self, by: f32) {
        let most_back = if self.looping { self.start } else { self.start.min(self.trim) };
        let by = by.clamp(-most_back, (self.secs - MIN_CLIP).max(0.0));
        self.start += by;
        self.secs -= by;
        self.trim = (self.trim + by).max(0.0);
    }

    fn split(&mut self, t: f32, id: u64) -> Option<SoundClip> {
        let at = t - self.start;
        if at < MIN_CLIP || at > self.secs - MIN_CLIP {
            return None;
        }
        let mut right = SoundClip { id, fade_in: 0.0, ..self.clone() };
        right.pull_front(at);
        (self.secs, self.fade_out) = (at, 0.0);
        Some(right)
    }
}

impl Film {
    /// Adds a shot after shot `after` (or at the end) and returns its index.
    pub fn insert_shot(&mut self, after: Option<usize>, shot: Shot) -> usize {
        let i = after.map_or(self.shots.len(), |a| (a + 1).min(self.shots.len()));
        self.shots.insert(i, shot);
        i
    }

    /// "Shot 4": the first number not in use.
    pub fn free_name(&self) -> String {
        (1..).map(|n| format!("Shot {n}")).find(|n| !self.shots.iter().any(|s| &s.name == n)).unwrap_or_default()
    }

    /// Cuts the shot playing at film time `t` in two. Returns the new shot's index.
    pub fn cut_at(&mut self, t: f32) -> Option<usize> {
        let now = self.at(t)?.main;
        let (i, t) = (now.shot, now.t);
        if t < MIN_SHOT || t > self.shots[i].secs - MIN_SHOT {
            return None;
        }
        let (kept, starts, next_id) = (self.shots.clone(), self.starts(), self.next_id);
        let id = self.new_id();
        let name = self.free_name();
        let whole = &mut self.shots[i];
        let (cam_a, cam_b) = whole.camera.split(t);
        let (a, b): (Vec<Role>, Vec<Role>) = whole.roles.iter().map(|r| r.split(t)).unzip();
        let right = Shot { id, name, secs: whole.secs - t, join: Default::default(), camera: cam_b, roles: b, ..whole.clone() };
        (whole.secs, whole.camera, whole.roles) = (t, cam_a, a);
        self.renew(i + 1, right);
        // Inside a dissolve there is too little left of one part to keep it as long, which would
        // move everything after it. Then nothing is cut.
        let now = self.starts();
        let same = starts.iter().enumerate().all(|(j, s)| (now[if j > i { j + 1 } else { j }] - s).abs() < 1e-4);
        if !same {
            (self.shots, self.next_id) = (kept, next_id);
            return None;
        }
        Some(i + 1)
    }

    /// Puts `shot` in at `i` with new ids for the emotes in it.
    fn renew(&mut self, i: usize, mut shot: Shot) {
        for a in shot.roles.iter_mut().flat_map(|r| &mut r.acts) {
            a.id = self.new_id();
        }
        self.shots.insert(i, shot);
    }

    /// Puts a copy of `shot` in after shot `after` (or at the end) with ids of its own. It joins
    /// with a cut: its neighbours are not the ones it had. Returns its index.
    pub fn paste_shot(&mut self, shot: &Shot, after: Option<usize>) -> usize {
        let (id, name) = (self.new_id(), self.free_name());
        let i = after.map_or(self.shots.len(), |a| (a + 1).min(self.shots.len()));
        self.renew(i, Shot { id, name, join: Default::default(), ..shot.clone() });
        i
    }

    /// Puts a copy of a sound on a track with room for it, starting at film time `at`.
    pub fn paste_sound(&mut self, clip: &SoundClip, at: f32) -> u64 {
        let id = self.new_id();
        self.place_sound(SoundClip { id, start: at.max(0.0), ..clip.clone() });
        id
    }

    /// Puts a copy of a title in, showing from film time `at`.
    pub fn paste_title(&mut self, title: &Title, at: f32) -> u64 {
        let id = self.new_id();
        self.titles.push(Title { id, start: at.max(0.0), ..title.clone() });
        id
    }

    /// Gives `kid` a copy of `act` in shot `i`, `t` seconds in. An emote that was playing then
    /// ends where this one begins, as when one is picked from the list. Returns its id.
    pub fn paste_act(&mut self, i: usize, kid: u64, act: &Act, t: f32) -> Option<u64> {
        let secs = self.shots.get(i)?.secs;
        let id = self.new_id();
        let start = t.clamp(0.0, (secs - MIN_CLIP).max(0.0));
        let acts = &mut self.shots[i].role_mut(kid).acts;
        for a in acts.iter_mut().filter(|a| a.start < start && a.start + a.secs > start) {
            a.secs = (start - a.start).max(MIN_CLIP);
        }
        acts.push(Act { id, start, secs: act.secs.min(secs - start).max(MIN_CLIP), ..act.clone() });
        acts.sort_by(|a, b| a.start.total_cmp(&b.start));
        Some(id)
    }

    /// Gives `kid` what `role` does, in place of what it did in shot `i`. What reaches past the
    /// end of the shot is cut off.
    pub fn paste_role(&mut self, i: usize, kid: u64, role: &Role) -> bool {
        let Some(secs) = self.shots.get(i).map(|s| s.secs) else { return false };
        let mut role = Role { kid, ..role.clone() };
        role.acts.retain(|a| a.start < secs - MIN_CLIP);
        for a in &mut role.acts {
            a.id = self.new_id();
            a.secs = a.secs.min(secs - a.start).max(MIN_CLIP);
        }
        role.path.retain(|m| m.t <= secs + 0.01);
        *self.shots[i].role_mut(kid) = role;
        true
    }

    pub fn duplicate_shot(&mut self, i: usize) -> Option<usize> {
        let shot = self.shots.get(i)?.clone();
        let (id, name) = (self.new_id(), self.free_name());
        self.renew(i + 1, Shot { id, name, ..shot });
        Some(i + 1)
    }

    /// Takes shot `i` out and closes the gap: titles and sounds that start after it move earlier by
    /// as much as the film got shorter, so they stay with the picture they were placed on. What
    /// starts inside the removed shot stays where it is, to be dealt with by hand.
    pub fn remove_shot(&mut self, i: usize) -> Option<Shot> {
        if i >= self.shots.len() {
            return None;
        }
        let end = self.starts()[i] + self.shots[i].secs;
        let was = self.secs();
        let gone = self.shots.remove(i);
        let by = (was - self.secs()).max(0.0);
        if i < self.shots.len() && by > 0.0 {
            let later = |t: f32| t >= end - 1e-3;
            for t in self.titles.iter_mut().filter(|t| later(t.start)) {
                t.start = (t.start - by).max(0.0);
            }
            for c in self.sounds.iter_mut().flat_map(|t| &mut t.clips).filter(|c| later(c.start)) {
                c.start = (c.start - by).max(0.0);
            }
        }
        Some(gone)
    }

    /// Takes out every shot filmed in `scene`, closing the gaps.
    pub fn remove_scene(&mut self, scene: u64) {
        while let Some(i) = self.shots.iter().rposition(|s| s.scene == scene) {
            self.remove_shot(i);
        }
    }

    pub fn move_shot(&mut self, from: usize, to: usize) {
        if from < self.shots.len() {
            let s = self.shots.remove(from);
            self.shots.insert(to.min(self.shots.len()), s);
        }
    }

    pub fn sound(&self, id: u64) -> Option<&SoundClip> {
        self.sounds.iter().flat_map(|t| &t.clips).find(|c| c.id == id)
    }

    pub fn sound_mut(&mut self, id: u64) -> Option<&mut SoundClip> {
        self.sounds.iter_mut().flat_map(|t| &mut t.clips).find(|c| c.id == id)
    }

    pub fn title(&self, id: u64) -> Option<&Title> {
        self.titles.iter().find(|t| t.id == id)
    }

    pub fn title_mut(&mut self, id: u64) -> Option<&mut Title> {
        self.titles.iter_mut().find(|t| t.id == id)
    }

    /// Cuts a sound in two at film time `t`. Returns the second part's id.
    pub fn cut_sound(&mut self, id: u64, t: f32) -> Option<u64> {
        let new = self.new_id();
        let track = self.sounds.iter_mut().find(|k| k.clips.iter().any(|c| c.id == id))?;
        let right = track.clips.iter_mut().find(|c| c.id == id)?.split(t, new)?;
        track.clips.push(right);
        Some(new)
    }

    /// The track a sound is on.
    pub fn track_of(&self, id: u64) -> Option<usize> {
        self.sounds.iter().position(|t| t.clips.iter().any(|c| c.id == id))
    }

    /// Moves a sound to track `to`.
    pub fn move_sound(&mut self, id: u64, to: usize) {
        let Some(from) = self.track_of(id).filter(|f| *f != to && to < self.sounds.len()) else { return };
        if let Some(i) = self.sounds[from].clips.iter().position(|c| c.id == id) {
            let c = self.sounds[from].clips.remove(i);
            self.sounds[to].clips.push(c);
        }
    }

    /// Gives a sound that lies over another on its track a track with room.
    pub fn untangle(&mut self, id: u64) {
        let Some((n, c)) = self.track_of(id).zip(self.sound(id).cloned()) else { return };
        let over = |o: &SoundClip| o.id != id && o.start + o.secs > c.start + 0.01 && c.start + c.secs > o.start + 0.01;
        if self.sounds[n].clips.iter().any(over) {
            self.sounds[n].clips.retain(|o| o.id != id);
            self.place_sound(c);
        }
    }

    /// Puts a sound on the first track with room for it, adding a track when none has.
    pub fn place_sound(&mut self, clip: SoundClip) {
        let free = |t: &SoundTrack| t.clips.iter().all(|c| c.start + c.secs <= clip.start + 0.01 || clip.start + clip.secs <= c.start + 0.01);
        match self.sounds.iter_mut().find(|t| free(t)) {
            Some(t) => t.clips.push(clip),
            None => {
                let mut t = SoundTrack::new(format!("Sound {}", self.sounds.len() + 1));
                t.clips.push(clip);
                self.sounds.push(t);
            }
        }
    }

    /// Film times a dragged edge sticks to: shots, sounds and titles, but not those of `except`.
    pub fn edges(&self, except: u64) -> Vec<f32> {
        let mut out = vec![0.0];
        for (s, at) in self.shots.iter().zip(self.starts()) {
            out.extend([at, at + s.secs]);
        }
        let clips = self.sounds.iter().flat_map(|t| &t.clips).map(|c| (c.id, c.start, c.secs));
        for (id, at, secs) in clips.chain(self.titles.iter().map(|t| (t.id, t.start, t.secs))) {
            if id != except {
                out.extend([at, at + secs]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Pose;
    use crate::model::{ClipRef, SoundSource, Title};

    fn film() -> Film {
        let mut f = Film::default();
        let mut cam = CameraTrack::still(Pose::default());
        cam.set_key(4.0, Pose { eye: [20.0, 10.0, -30.0], ..Pose::default() });
        let act = Act { id: f.new_id(), start: 1.0, secs: 3.0, label: "Wave".into(), clips: vec![ClipRef { pack: "p".into(), name: "n".into() }], speed: 1.0, looping: true, trim: 0.0, effects: true };
        let path = vec![Mark { t: 0.0, pos: [0.0; 3], yaw_deg: None }, Mark { t: 4.0, pos: [0.0, 0.0, -16.0], yaw_deg: None }];
        let roles = vec![Role { acts: vec![act], path, ..Role::new(7) }];
        let shot = Shot { id: f.new_id(), name: f.free_name(), scene: 1, secs: 4.0, join: Default::default(), camera: cam, roles, look: Default::default() };
        f.insert_shot(None, shot);
        f
    }

    #[test]
    fn a_cut_changes_nothing_on_screen() {
        let whole = film();
        let mut cut = whole.clone();
        assert_eq!(cut.cut_at(2.0), Some(1));
        assert_eq!((cut.shots.len(), cut.secs()), (2, 4.0));
        assert_eq!(cut.shots[1].name, "Shot 2");
        for i in 0..40 {
            let t = i as f32 * 0.1;
            let (a, b) = (whole.at(t).unwrap().main, cut.at(t).unwrap().main);
            let (sa, sb) = (&whole.shots[a.shot], &cut.shots[b.shot]);
            let (pa, pb) = (sa.roles[0].place(a.t).unwrap(), sb.roles[0].place(b.t).unwrap());
            assert!((pa.pos[2] - pb.pos[2]).abs() < 0.1, "{t}: {pa:?} {pb:?}");
            let played = |s: &Shot, t: f32| s.roles[0].act_at(t).map(|a| a.played(t));
            match (played(sa, a.t), played(sb, b.t)) {
                (Some(x), Some(y)) => assert!((x - y).abs() < 1e-3),
                (x, y) => assert_eq!(x.is_some(), y.is_some(), "{t}"),
            }
        }
        // Too near an end to leave a shot.
        assert_eq!(cut.cut_at(0.1), None);
    }

    #[test]
    fn front_edges_keep_the_rest_in_place() {
        let mut s = film().shots.remove(0);
        s.pull_front(1.0);
        assert_eq!((s.secs, s.roles[0].acts[0].start, s.camera.keys[1].t), (5.0, 2.0, 5.0));
        s.pull_front(-3.0);
        let act = &s.roles[0].acts[0];
        assert_eq!((s.secs, act.start, act.trim), (2.0, 0.0, 1.0));
        s.pull_front(-9.0);
        assert!((s.secs - MIN_SHOT).abs() < 1e-5);
    }

    #[test]
    fn sounds_cut_trim_and_find_a_track() {
        let mut f = film();
        let clip = |f: &mut Film, start: f32| SoundClip {
            id: f.new_id(),
            start,
            trim: 0.5,
            secs: 3.0,
            label: String::new(),
            source: SoundSource::File("a.wav".into()),
            volume: 1.0,
            fade_in: 1.0,
            fade_out: 1.0,
            looping: false,
            effects: None,
        };
        let (a, b, c) = (clip(&mut f, 0.0), clip(&mut f, 1.0), clip(&mut f, 3.0));
        let id = a.id;
        f.place_sound(a);
        f.place_sound(b);
        f.place_sound(c);
        assert_eq!(f.sounds.iter().map(|t| t.clips.len()).collect::<Vec<_>>(), [2, 1]);
        let right = f.cut_sound(id, 1.0).unwrap();
        let (l, r) = (f.sound(id).unwrap().clone(), f.sound(right).unwrap().clone());
        assert_eq!((l.secs, l.fade_out, r.start, r.trim, r.secs, r.fade_in), (1.0, 0.0, 1.0, 1.5, 2.0, 0.0));
        let mut r = r;
        r.pull_front(-9.0);
        assert_eq!((r.start, r.trim), (0.0, 0.5), "no earlier than the film's start");
        assert!(f.cut_sound(id, 0.0).is_none());
        f.move_sound(id, 1);
        assert_eq!(f.track_of(id), Some(1));
        f.untangle(id);
        assert_eq!(f.track_of(id), Some(1), "it has room there");
        f.sound_mut(id).unwrap().start = 1.5;
        f.untangle(id);
        assert_eq!(f.track_of(id), Some(2), "both tracks are busy there");
    }

    #[test]
    fn taking_a_shot_out_keeps_the_rest_in_step() {
        let mut f = film();
        f.duplicate_shot(0);
        f.duplicate_shot(1);
        let mut t = Title::new(f.new_id(), 9.0);
        t.secs = 1.0;
        let inside = Title { id: f.new_id(), start: 5.0, ..t.clone() };
        f.titles.extend([t.clone(), inside]);
        let clip = SoundClip { id: f.new_id(), start: 8.5, trim: 0.0, secs: 2.0, label: String::new(), source: SoundSource::File("a.wav".into()), volume: 1.0, fade_in: 0.0, fade_out: 0.0, looping: false, effects: None };
        f.place_sound(clip.clone());
        assert_eq!(f.secs(), 12.0);
        assert!(f.remove_shot(1).is_some());
        assert_eq!(f.secs(), 8.0);
        assert_eq!(f.titles[0].start, 5.0, "after the gap, so it moves");
        assert_eq!(f.titles[1].start, 5.0, "inside the removed shot, so it stays");
        assert_eq!(f.sounds[0].clips[0].start, 4.5);
        assert!(f.remove_shot(9).is_none());
        // The last shot has nothing after it to move.
        f.remove_shot(1);
        assert_eq!(f.titles[0].start, 5.0);
        f.shots[0].scene = 1;
        f.remove_scene(1);
        assert!(f.shots.is_empty());
    }

    #[test]
    fn a_pasted_shot_stands_on_its_own() {
        let mut f = film();
        f.shots[0].join = crate::model::Join::Crossfade(1.0);
        let copy = f.shots[0].clone();
        let at = f.paste_shot(&copy, Some(0));
        assert_eq!(at, 1);
        assert_eq!((f.shots[1].join, f.shots[1].name.as_str()), (Default::default(), "Shot 2"));
        assert_ne!(f.shots[1].id, f.shots[0].id);
        assert_ne!(f.shots[1].roles[0].acts[0].id, f.shots[0].roles[0].acts[0].id);
        assert_eq!(f.shots[1].camera, f.shots[0].camera);
        // Into another film it lands at the end, and its scene is the one it was filmed in.
        let mut other = Film::default();
        assert_eq!(other.paste_shot(&copy, None), 0);
        assert_eq!((other.shots[0].scene, other.secs()), (1, 4.0));
    }

    #[test]
    fn sounds_and_titles_paste_where_asked() {
        let mut f = film();
        let clip = SoundClip { id: 90, start: 1.0, trim: 0.5, secs: 2.0, label: "x".into(), source: SoundSource::File("a.wav".into()), volume: 0.8, fade_in: 0.0, fade_out: 0.5, looping: false, effects: None };
        let a = f.paste_sound(&clip, 1.0);
        let b = f.paste_sound(&clip, 2.0);
        assert_ne!(a, b);
        assert_eq!((f.sound(b).unwrap().start, f.sound(b).unwrap().trim, f.sound(b).unwrap().fade_out), (2.0, 0.5, 0.5));
        assert_eq!(f.sounds.len(), 2, "the second lay over the first, so it has a track of its own");
        assert_eq!(f.paste_sound(&clip, -4.0), f.sounds.iter().flat_map(|t| &t.clips).map(|c| c.id).max().unwrap());
        let t = Title { text: "Hello".into(), ..Title::new(5, 2.0) };
        let id = f.paste_title(&t, 7.5);
        assert_eq!((f.title(id).unwrap().start, f.title(id).unwrap().text.as_str()), (7.5, "Hello"));
        assert_ne!(id, t.id);
    }

    #[test]
    fn a_kids_part_and_the_camera_move_between_shots() {
        let mut f = film();
        f.duplicate_shot(0);
        // The second shot is shorter than what it takes over.
        f.shots[1].secs = 2.0;
        f.shots[1].roles.clear();
        let role = f.shots[0].roles[0].clone();
        assert!(f.paste_role(1, 8, &role));
        let got = f.shots[1].role(8).unwrap();
        assert_eq!(got.kid, 8);
        assert!(f.shots[1].role(7).is_none());
        assert!(got.path.iter().all(|m| m.t <= 2.01) && got.path.len() == 1, "{:?}", got.path);
        assert!((got.acts[0].start + got.acts[0].secs) <= 2.0 + 1e-4, "{:?}", got.acts);
        assert!(!f.paste_role(9, 8, &role));
        let cam = f.shots[0].camera.clone();
        f.shots[1].paste_camera(&cam);
        assert_eq!(f.shots[1].camera.keys.len(), 1, "the key at 4 s is past this shot's end");
        f.shots[0].secs = 9.0;
        f.shots[0].paste_camera(&cam);
        assert_eq!(f.shots[0].camera.keys.len(), 2);
    }

    #[test]
    fn a_pasted_emote_makes_room_for_itself() {
        let mut f = film();
        let act = f.shots[0].roles[0].acts[0].clone();
        let id = f.paste_act(0, 7, &act, 2.0).unwrap();
        let acts = &f.shots[0].roles[0].acts;
        assert_eq!(acts.len(), 2);
        assert_eq!((acts[0].start, acts[0].secs), (1.0, 1.0), "the old one ends where the new one begins");
        let new = acts.iter().find(|a| a.id == id).unwrap();
        assert_eq!((new.start, new.secs), (2.0, 2.0), "and the new one is held to the shot");
        assert!(f.paste_act(5, 7, &act, 0.0).is_none());
    }

    #[test]
    fn shots_move_and_copy() {
        let mut f = film();
        f.duplicate_shot(0);
        f.duplicate_shot(1);
        let ids: Vec<u64> = f.shots.iter().map(|s| s.id).collect();
        f.move_shot(0, 2);
        assert_eq!(f.shots.iter().map(|s| s.id).collect::<Vec<_>>(), [ids[1], ids[2], ids[0]]);
        let mut acts: Vec<u64> = f.shots.iter().flat_map(|s| &s.roles[0].acts).map(|a| a.id).collect();
        acts.dedup();
        assert_eq!(acts.len(), 3);
        assert_eq!(f.edges(0), [0.0, 0.0, 4.0, 4.0, 8.0, 8.0, 12.0]);
    }

    #[test]
    fn a_path_takes_as_long_as_its_pace_needs() {
        let mark = |t, z| Mark { t, pos: [0.0, 0.0, z], yaw_deg: None };
        let mut r = Role { path: vec![mark(1.0, 0.0), mark(2.0, -10.0), mark(9.0, -40.0)], ..Role::new(1) };
        assert!((r.pace_now().unwrap() - 5.0).abs() < 1e-4);
        // Twice as fast: half the time, from the same start.
        assert!((r.set_pace(10.0) - 5.0).abs() < 1e-4);
        assert_eq!(r.path[0].t, 1.0);
        assert!((r.pace_to(1).unwrap() - 10.0).abs() < 1e-4 && (r.pace_to(2).unwrap() - 10.0).abs() < 1e-4);
        assert_eq!(r.pace, Some(10.0));
        // One leg at a run; the next keeps its walk and comes sooner.
        let end = r.set_pace_to(1, 40.0);
        assert!((r.pace_to(1).unwrap() - 40.0).abs() < 1e-3 && (r.pace_to(2).unwrap() - 10.0).abs() < 1e-3);
        assert!((end - 4.25).abs() < 1e-4);
        // Nothing to pace without two marks.
        assert_eq!(Role { path: vec![mark(0.0, 0.0)], ..Role::new(2) }.pace_now(), None);
    }
}
