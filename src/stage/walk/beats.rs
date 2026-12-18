//! Things the kid does that can be heard and seen: a foot coming down, a landing, a flap.
//!
//! The walk and the run clips of the game carry sound events at the frames where a foot lands
//! (`stepNew` at the sixth and sixteenth frame of the twenty of a walk, six times in the sixty
//! of a run). [`Feet`] reads those, so the sound is where the foot is, and uses the same
//! numbers when the game's files cannot be read.

use data::world::anim_list::{AnimPackInfo, Audience};

/// What happened in one step of the walk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Beat {
    /// A foot comes down; `loud` is 0 to 1 by the pace.
    Foot { left: bool, run: bool, loud: f32 },
    /// The ground is met at `speed` units a second, falling; `loud` is 0 to 1.
    Land { speed: f32, loud: f32 },
    Jump,
    /// The cape opens and lifts the kid off the ground.
    Lift,
    /// A flap; `power` is 0 to 1, less when the cape is nearly out of light.
    Flap { power: f32 },
    /// A burst of speed in the air.
    Boost,
    /// A dive begins (`down`), or the kid climbs out of one.
    Dive { down: bool },
    /// A slide begins.
    SlideStart,
    /// A sharp turn in a slide.
    SlideCurve,
}

/// Where in a cycle of the walk or the run a foot comes down, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Feet {
    pub walk: Vec<f32>,
    pub run: Vec<f32>,
}

impl Default for Feet {
    /// What the game's clips say, for when they cannot be read.
    fn default() -> Self {
        Self { walk: vec![0.30, 0.80], run: (0..6).map(|k| 0.10 + k as f32 / 6.0).collect() }
    }
}

impl Feet {
    /// Reads the footfalls of the walk and the run from the game's animation list.
    pub fn find(packs: &[AnimPackInfo]) -> Feet {
        let of = |names: &[&str]| -> Vec<f32> {
            let clip = packs.iter().filter(|p| p.name == "CharKidAnimGroundNav").flat_map(|p| &p.clips).find(|c| names.contains(&c.name.as_str()));
            let Some(clip) = clip else { return Vec::new() };
            let length = (clip.last + 1).saturating_sub(clip.first).max(1) as f32;
            // The kid's own sound is the one that is not for others; the clips also name sounds
            // for other players and for spirits at the same frames.
            let mut marks: Vec<f32> = clip
                .sounds
                .iter()
                .filter(|s| s.event.eq_ignore_ascii_case("stepNew") && s.heard_by != Audience::Others)
                .map(|s| (s.frame as f32 / length).rem_euclid(1.0))
                .collect();
            marks.sort_by(f32::total_cmp);
            marks.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
            marks
        };
        let base = Feet::default();
        let (walk, run) = (of(&["dPadWalk", "basicWalk_Action"]), of(&["dPadRun", "basicRun_Action"]));
        Feet { walk: if walk.len() >= 2 { walk } else { base.walk }, run: if run.len() >= 2 { run } else { base.run } }
    }
}

/// Whether a cycle that went from `before` to `now` (each 0 to 1, wrapping) passed `mark`.
pub fn crossed(before: f32, now: f32, mark: f32) -> bool {
    if now >= before { before < mark && mark <= now } else { mark > before || mark <= now }
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::world::anim_list::{AnimPackInfo, ClipInfo, ClipSound};

    fn sound(frame: u32, event: &str, heard_by: Audience) -> ClipSound {
        ClipSound { frame, event: event.to_owned(), min_dist: 1.0, max_dist: 10.0, heard_by, volume: None }
    }

    #[test]
    fn a_mark_is_crossed_once_a_cycle_even_across_the_wrap() {
        assert!(crossed(0.2, 0.4, 0.3));
        assert!(!crossed(0.3, 0.4, 0.3), "a mark is passed when the cycle moves beyond it");
        assert!(crossed(0.2, 0.3, 0.3));
        assert!(crossed(0.9, 0.1, 0.05) && crossed(0.9, 0.1, 0.95));
        assert!(!crossed(0.9, 0.1, 0.5));
        let hits = (0..1000).filter(|i| crossed(*i as f32 / 1000.0, ((*i + 1) % 1000) as f32 / 1000.0, 0.8)).count();
        assert_eq!(hits, 1);
    }

    #[test]
    fn the_feet_come_from_the_clips() {
        let clip = |name: &str, last: u32, frames: &[u32]| ClipInfo {
            name: name.to_owned(),
            first: 101,
            last,
            sounds: frames.iter().flat_map(|f| [sound(*f, "stepNewRemote", Audience::Others), sound(*f, "stepNew", Audience::Player)]).collect(),
            ..Default::default()
        };
        let packs = vec![AnimPackInfo { name: "CharKidAnimGroundNav".into(), clips: vec![clip("dPadWalk", 120, &[8, 16]), clip("dPadRun", 160, &[6, 26, 46])] }];
        let feet = Feet::find(&packs);
        assert_eq!(feet.walk, vec![0.4, 0.8]);
        assert_eq!(feet.run.len(), 3);
        assert!((feet.run[1] - 26.0 / 60.0).abs() < 1e-4);
        // Nothing to read: the defaults.
        assert_eq!(Feet::find(&[]), Feet::default());
        let lonely = vec![AnimPackInfo { name: "CharKidAnimGroundNav".into(), clips: vec![clip("dPadWalk", 120, &[8])] }];
        assert_eq!(Feet::find(&lonely).walk, Feet::default().walk);
    }
}
