//! Random edits on a film, to find what the hand-written tests did not think of: whatever is done,
//! the film must stay in a state that can be shown, played and saved.

use crate::camera::Pose;
use crate::edit::MIN_CLIP;
use crate::model::{Act, ClipRef, Film, Join, MIN_SHOT, Mark, Role, Shot, SoundClip, SoundSource, Title};
use crate::{CameraTrack, Move};

/// A small repeatable random source.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn secs(&mut self, most: f32) -> f32 {
        (self.next() % 1000) as f32 / 1000.0 * most
    }
}

fn shot(f: &mut Film, d: &mut Dice) -> Shot {
    let secs = MIN_SHOT + d.secs(6.0);
    let mut camera = CameraTrack::still(Pose::default());
    if d.below(2) == 0 {
        camera.keys = Move::PushIn.keys(Pose { eye: [1.0, 2.0, -20.0], ..Pose::default() }, secs);
    }
    let mut role = Role::new(1 + d.below(2) as u64);
    for _ in 0..d.below(3) {
        role.acts.push(Act { id: f.new_id(), start: d.secs(secs), secs: MIN_CLIP + d.secs(3.0), label: "A".into(), clips: vec![ClipRef { pack: "p".into(), name: "n".into() }], speed: 1.0, looping: d.below(2) == 0, trim: 0.0, effects: true });
    }
    for i in 0..d.below(4) {
        role.path.push(Mark { t: i as f32 * secs / 4.0, pos: [d.secs(20.0), 0.0, d.secs(20.0)], yaw_deg: None });
    }
    Shot { id: f.new_id(), name: f.free_name(), scene: 1, secs, join: Join::Cut, camera, roles: vec![role], look: Default::default() }
}

fn sound(f: &mut Film, d: &mut Dice) -> SoundClip {
    SoundClip { id: f.new_id(), start: d.secs(10.0), trim: d.secs(2.0), secs: MIN_CLIP + d.secs(4.0), label: String::new(), source: SoundSource::File("a.wav".into()), volume: 1.0, fade_in: d.secs(1.0), fade_out: d.secs(1.0), looping: d.below(2) == 0, effects: None }
}

/// Everything that has to hold after any edit.
fn check(f: &Film, what: &str) {
    let starts = f.starts();
    assert_eq!(starts.len(), f.shots.len(), "{what}");
    assert!(f.secs().is_finite() && f.secs() >= 0.0, "{what}: length {}", f.secs());
    for (i, s) in f.shots.iter().enumerate() {
        assert!(s.secs.is_finite() && s.secs >= MIN_SHOT - 1e-4, "{what}: shot {i} is {} s", s.secs);
        assert!(starts[i].is_finite() && starts[i] >= -1e-4, "{what}: shot {i} starts at {}", starts[i]);
        if i > 0 {
            assert!(starts[i] >= starts[i - 1] - 1e-4, "{what}: shot {i} starts before the one before");
        }
        assert!(s.camera.keys.windows(2).all(|k| k[0].t <= k[1].t), "{what}: camera keys out of order in shot {i}");
        for r in &s.roles {
            assert!(r.path.windows(2).all(|m| m[0].t <= m[1].t), "{what}: marks out of order in shot {i}");
            for a in &r.acts {
                assert!(a.secs >= MIN_CLIP - 1e-4 && a.start.is_finite() && a.trim >= -1e-4, "{what}: emote {a:?}");
            }
        }
    }
    let mut ids: Vec<u64> = f.shots.iter().map(|s| s.id).collect();
    ids.extend(f.shots.iter().flat_map(|s| &s.roles).flat_map(|r| &r.acts).map(|a| a.id));
    ids.extend(f.sounds.iter().flat_map(|t| &t.clips).map(|c| c.id));
    ids.extend(f.titles.iter().map(|t| t.id));
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n, "{what}: an id is used twice");
    // Any moment can be asked for, in or out of range.
    let end = f.secs();
    for k in 0..24 {
        let t = -1.0 + (end + 2.0) * k as f32 / 23.0;
        match f.at(t) {
            Some(m) => {
                assert!(m.main.shot < f.shots.len() && m.main.t.is_finite(), "{what}: {m:?}");
                if let Some((o, u)) = m.over {
                    assert!(o.shot < f.shots.len() && (0.0..=1.0).contains(&u), "{what}: {m:?}");
                }
                if let Some((g, a)) = m.dip {
                    assert!((0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&g), "{what}: {m:?}");
                }
                let s = &f.shots[m.main.shot];
                assert!(s.camera.at(m.main.t).eye.iter().all(|x| x.is_finite()), "{what}");
                for r in &s.roles {
                    if let Some(p) = r.place(m.main.t) {
                        assert!(p.pos.iter().all(|x| x.is_finite()) && p.speed.is_finite() && p.walked.is_finite(), "{what}: {p:?}");
                    }
                }
            }
            None => assert!(f.shots.is_empty() || end <= 0.0, "{what}: nothing at {t} of {end}"),
        }
    }
    for t in &f.titles {
        assert!((0.0..=1.0).contains(&t.alpha_at(t.start + t.secs * 0.5)), "{what}");
    }
    for c in f.sounds.iter().flat_map(|t| &t.clips) {
        assert!((0.0..=1.0).contains(&c.gain_at(c.secs * 0.3)), "{what}: {c:?}");
    }
    let saved = serde_json::to_string(f).unwrap();
    assert_eq!(&serde_json::from_str::<Film>(&saved).unwrap(), f, "{what}: saving loses something");
}

#[test]
fn films_survive_any_sequence_of_edits() {
    for seed in 0..60 {
        let mut d = Dice(seed * 7919 + 1);
        let mut f = Film::default();
        for step in 0..120 {
            let end = f.secs();
            let n = f.shots.len();
            let what = match d.below(14) {
                0 | 1 => {
                    let s = shot(&mut f, &mut d);
                    let after = (n > 0 && d.below(2) == 0).then(|| d.below(n));
                    f.insert_shot(after, s);
                    "insert a shot"
                }
                2 => {
                    f.cut_at(d.secs(end + 1.0) - 0.5);
                    "cut"
                }
                3 => {
                    f.duplicate_shot(d.below(n + 1));
                    "duplicate"
                }
                4 => {
                    f.move_shot(d.below(n + 1), d.below(n + 2));
                    "move"
                }
                5 => {
                    if n > 0 {
                        let i = d.below(n);
                        f.shots.remove(i);
                    }
                    "delete"
                }
                6 | 7 => {
                    if n > 0 {
                        let i = d.below(n);
                        let by = d.secs(4.0) - 2.5;
                        f.shots[i].pull_front(by);
                    }
                    "pull a front edge"
                }
                8 => {
                    if n > 0 {
                        let i = d.below(n);
                        f.shots[i].secs = (f.shots[i].secs + d.secs(4.0) - 2.0).max(MIN_SHOT);
                    }
                    "change a length"
                }
                9 => {
                    if n > 0 {
                        let i = d.below(n);
                        let secs = d.secs(5.0);
                        f.shots[i].join = [Join::Cut, Join::Crossfade(secs), Join::FadeBlack(secs), Join::FadeWhite(secs)][d.below(4)];
                    }
                    "change a join"
                }
                10 => {
                    let c = sound(&mut f, &mut d);
                    f.place_sound(c);
                    "place a sound"
                }
                11 => {
                    let ids: Vec<u64> = f.sounds.iter().flat_map(|t| &t.clips).map(|c| c.id).collect();
                    if !ids.is_empty() {
                        let id = ids[d.below(ids.len())];
                        if d.below(2) == 0 {
                            f.cut_sound(id, d.secs(12.0));
                        } else {
                            let by = d.secs(3.0) - 1.5;
                            f.sound_mut(id).unwrap().pull_front(by);
                        }
                        f.untangle(id);
                    }
                    "cut or trim a sound"
                }
                12 => {
                    let id = f.new_id();
                    let mut t = Title::new(id, d.secs(10.0));
                    t.secs = MIN_CLIP + d.secs(4.0);
                    f.titles.push(t);
                    "add a title"
                }
                _ => {
                    f.open = d.secs(3.0);
                    f.close = d.secs(3.0);
                    "change the fades"
                }
            };
            check(&f, &format!("seed {seed}, step {step}: {what}"));
        }
    }
}

/// Cutting a shot must not move what comes after it, with or without a dissolve in between.
#[test]
fn a_cut_does_not_move_later_shots() {
    let mut d = Dice(3);
    for fade in [Join::Cut, Join::Crossfade(1.5), Join::FadeBlack(1.0)] {
        let mut f = Film::default();
        for _ in 0..3 {
            let mut s = shot(&mut f, &mut d);
            (s.secs, s.join) = (4.0, fade);
            f.insert_shot(None, s);
        }
        let (before, was) = (f.starts(), f.secs());
        let last = f.shots[2].id;
        // Inside the middle shot, which the last one dissolves into.
        let t = before[1] + 1.9;
        assert!(f.cut_at(t).is_some());
        let at = f.starts()[f.shots.iter().position(|s| s.id == last).unwrap()];
        assert!((at - before[2]).abs() < 1e-3, "{fade:?}: the last shot moved from {} to {at}", before[2]);
        assert!((f.secs() - was).abs() < 1e-3, "{fade:?}: the film grew from {was} to {}", f.secs());
    }
}
