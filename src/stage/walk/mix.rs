//! The clips the kid is shown with while it walks and flies, and how they are mixed.

use crate::stage::clips::Part;
use crate::stage::play::Gaits;

/// Each part of a movement the kid is shown with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Key {
    Walk,
    Jog,
    Run,
    WalkLeft,
    WalkRight,
    JogLeft,
    JogRight,
    StopWalkL,
    StopWalkR,
    StopJogL,
    StopJogR,
    StopRunL,
    StopRunR,
    RiseL,
    RiseR,
    RiseHoldL,
    RiseHoldR,
    DropL,
    DropR,
    DropHoldL,
    DropHoldR,
    Hover,
    Forward,
    BankLeft,
    BankRight,
    Climb,
    Sink,
    Dive,
    Boost,
    Brake,
    Flap,
    Idle,
    /// Down on the ground after a fall, with the left foot or the right forward.
    LandL,
    LandR,
    /// The cape and the legs set for touching down from flight.
    Flare,
    /// The crouch of a slide, with the left foot or the right forward.
    SlideLoopL,
    SlideLoopR,
    /// The same crouch bent toward where the kid goes, relative to where it faces: forward,
    /// back, left and right, with each foot forward.
    SlideFL,
    SlideFR,
    SlideBL,
    SlideBR,
    SlideLL,
    SlideLR,
    SlideRL,
    SlideRR,
    /// Landing into a slide, leaping out of one and coming to a stop from one.
    SlideLandL,
    SlideLandR,
    SlideLeapL,
    SlideLeapR,
    SlideStopL,
    SlideStopR,
}

impl Key {
    pub const ALL: [Key; 51] = [
        Key::Walk, Key::Jog, Key::Run, Key::WalkLeft, Key::WalkRight, Key::JogLeft, Key::JogRight,
        Key::StopWalkL, Key::StopWalkR, Key::StopJogL, Key::StopJogR, Key::StopRunL, Key::StopRunR,
        Key::RiseL, Key::RiseR, Key::RiseHoldL, Key::RiseHoldR, Key::DropL, Key::DropR, Key::DropHoldL, Key::DropHoldR,
        Key::Hover, Key::Forward, Key::BankLeft, Key::BankRight, Key::Climb, Key::Sink, Key::Dive, Key::Boost, Key::Brake,
        Key::Flap, Key::Idle, Key::LandL, Key::LandR, Key::Flare,
        Key::SlideLoopL, Key::SlideLoopR, Key::SlideFL, Key::SlideFR, Key::SlideBL, Key::SlideBR, Key::SlideLL, Key::SlideLR,
        Key::SlideRL, Key::SlideRR, Key::SlideLandL, Key::SlideLandR, Key::SlideLeapL, Key::SlideLeapR, Key::SlideStopL, Key::SlideStopR,
    ];

    /// The game's clips for it, best first: pack and name.
    pub fn names(self) -> &'static [(&'static str, &'static str)] {
        const NAV: &str = "CharKidAnimGroundNav";
        const FLY: &str = "CharKidAnimFlyState";
        match self {
            Key::Walk => &[(NAV, "dPadWalk"), (NAV, "basicWalk_Action")],
            Key::Jog => &[(NAV, "dPadJog"), (NAV, "basicJog_Action")],
            Key::Run => &[(NAV, "dPadRun"), (NAV, "basicRun_Action")],
            Key::WalkLeft => &[(NAV, "dPadWalkL")],
            Key::WalkRight => &[(NAV, "dPadWalkR")],
            Key::JogLeft => &[(NAV, "dPadJogL")],
            Key::JogRight => &[(NAV, "dPadJogR")],
            Key::StopWalkL => &[(NAV, "dPadWalkStopL")],
            Key::StopWalkR => &[(NAV, "dPadWalkStopR")],
            Key::StopJogL => &[(NAV, "dPadJogStopL")],
            Key::StopJogR => &[(NAV, "dPadJogStopR")],
            Key::StopRunL => &[(NAV, "dPadRunStopL")],
            Key::StopRunR => &[(NAV, "dPadRunStopR")],
            Key::RiseL => &[(NAV, "jumpAscendFirstL")],
            Key::RiseR => &[(NAV, "jumpAscendFirstR")],
            Key::RiseHoldL => &[(NAV, "jumpAscendFirstLoopL")],
            Key::RiseHoldR => &[(NAV, "jumpAscendFirstLoopR")],
            Key::DropL => &[(NAV, "jumpDescendFirstL")],
            Key::DropR => &[(NAV, "jumpDescendFirstR")],
            Key::DropHoldL => &[(NAV, "jumpDescendFirstLoopL")],
            Key::DropHoldR => &[(NAV, "jumpDescendFirstLoopR")],
            Key::Hover => &[(FLY, "airIdle"), (FLY, "hoverA")],
            Key::Forward => &[(FLY, "forward")],
            Key::BankLeft => &[(FLY, "left")],
            Key::BankRight => &[(FLY, "right")],
            Key::Climb => &[(FLY, "up")],
            Key::Sink => &[(FLY, "down")],
            Key::Dive => &[(FLY, "dive"), (FLY, "wingDive")],
            Key::Boost => &[(FLY, "boost")],
            Key::Brake => &[(FLY, "brake")],
            Key::Flap => &[("CharKidAnimFlyAct", "flapU2"), ("CharKidAnimFlyAct", "flapPF1")],
            Key::Idle => &[("CharKidAnimGroundState", "idleStand")],
            Key::LandL => &[(NAV, "jumpLandDownSmlL1"), (NAV, "jumpLandDownSmlL2")],
            Key::LandR => &[(NAV, "jumpLandDownSmlR1"), (NAV, "jumpLandDownSmlR2")],
            Key::Flare => &[(FLY, "landF")],
            Key::SlideLoopL => &[(NAV, "slideLoopL"), (NAV, "slideLowFL")],
            Key::SlideLoopR => &[(NAV, "slideLoopR"), (NAV, "slideLowFR")],
            Key::SlideFL => &[(NAV, "slideLowFL"), (NAV, "slideLoopL")],
            Key::SlideFR => &[(NAV, "slideLowFR"), (NAV, "slideLoopR")],
            Key::SlideBL => &[(NAV, "slideLowBL")],
            Key::SlideBR => &[(NAV, "slideLowBR")],
            Key::SlideLL => &[(NAV, "slideLowLL")],
            Key::SlideLR => &[(NAV, "slideLowLR")],
            Key::SlideRL => &[(NAV, "slideLowRL")],
            Key::SlideRR => &[(NAV, "slideLowRR")],
            Key::SlideLandL => &[(NAV, "jumpToSlideL"), (NAV, "jumpSmlToSlideL")],
            Key::SlideLandR => &[(NAV, "jumpToSlideR"), (NAV, "jumpSmlToSlideR")],
            Key::SlideLeapL => &[(NAV, "leapFromSlideL1")],
            Key::SlideLeapR => &[(NAV, "leapFromSlideR1")],
            Key::SlideStopL => &[(NAV, "slideToStopSlowL")],
            Key::SlideStopR => &[(NAV, "slideToStopSlowR")],
        }
    }

    /// Whether it is a movement that goes round, its place in it set by how far the kid went.
    pub(super) fn cycles(self) -> Option<Cycle> {
        match self {
            Key::Walk | Key::Jog | Key::WalkLeft | Key::WalkRight | Key::JogLeft | Key::JogRight => Some(Cycle::Step),
            Key::Run => Some(Cycle::Bound),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cycle {
    Step,
    Bound,
}

/// The clips on show and how much of the picture each makes. A weight moves toward what is
/// wanted, so a clip is never swapped for another in one frame.
#[derive(Clone, Debug, Default)]
pub struct Mix {
    pub(super) items: Vec<Item>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Item {
    pub(super) key: Key,
    pub(super) weight: f32,
    /// Seconds since a clip played once began.
    pub(super) secs: f32,
}

impl Mix {
    /// Moves every weight toward `want` (a weight of 0 for what is not in it) by `rate` a second,
    /// and the clocks of the clips played once on.
    pub(super) fn aim(&mut self, want: &[(Key, f32)], rate: f32, dt: f32) {
        for item in &mut self.items {
            let to = want.iter().find(|(k, _)| *k == item.key).map_or(0.0, |(_, w)| *w);
            item.weight += (to - item.weight) * ease(rate, dt);
            item.secs += dt;
        }
        for (key, w) in want {
            if *w > 1e-3 && !self.items.iter().any(|i| i.key == *key) {
                self.items.push(Item { key: *key, weight: *w * ease(rate, dt), secs: 0.0 });
            }
        }
        // A clip played once begins again from its start when it comes back.
        self.items.retain(|i| i.weight > 0.004);
    }

    /// Forgets a clip played once, so that its next showing starts at its first frame.
    pub(super) fn restart(&mut self, key: Key) {
        if let Some(i) = self.items.iter_mut().find(|i| i.key == key) {
            i.secs = 0.0;
        }
    }

    pub(super) fn parts(&self, gaits: &Gaits, step: f32, bound: f32) -> Vec<Part> {
        let total: f32 = self.items.iter().map(|i| i.weight).sum();
        self.items
            .iter()
            .filter_map(|i| {
                let clip = gaits.part(i.key)?.clone();
                let phase = i.key.cycles().map(|c| if c == Cycle::Step { step } else { bound });
                Some(Part { clip, weight: i.weight / total.max(1e-3), phase, secs: i.secs })
            })
            .collect()
    }
}

/// The share of the way to a goal that an easing at `rate` a second covers in `dt` seconds, the
/// same over a second whatever the frame rate.
pub(super) fn ease(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt.max(0.0)).exp()
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mix_never_jumps_and_its_shares_add_up() {
        let mut m = Mix::default();
        m.aim(&[(Key::Walk, 1.0)], 13.0, 1.0 / 60.0);
        for _ in 0..40 {
            m.aim(&[(Key::Walk, 1.0)], 13.0, 1.0 / 60.0);
        }
        m.aim(&[(Key::Run, 1.0)], 13.0, 1.0 / 60.0);
        let walk = m.items.iter().find(|i| i.key == Key::Walk).unwrap().weight;
        assert!(walk > 0.5, "one frame later the walk is still most of it: {walk}");
        for _ in 0..90 {
            m.aim(&[(Key::Run, 1.0)], 13.0, 1.0 / 60.0);
        }
        assert!(m.items.iter().all(|i| i.key == Key::Run), "the walk has faded out");
    }

    #[test]
    fn every_part_has_a_name_and_a_slot() {
        for (i, k) in Key::ALL.iter().enumerate() {
            assert_eq!(*k as usize, i, "{k:?} is out of order");
            assert!(!k.names().is_empty());
        }
    }
}
