//! Finding the game's movement sounds in its banks.

use crate::bank::{AudioIndex, Pcm};
use data::game::Progress;
use data::world::surface::{Step, Surface};
use std::collections::HashMap;
use std::sync::Arc;

/// Events whose recordings are footsteps, landings and push-offs, named for their ground.
const FOOT_EVENTS: [&str; 14] = [
    "stepNew",
    "stepNewInitial",
    "stepOff",
    "stepOffInitial",
    "landing",
    "landingInitial",
    "landingSmooth",
    "landingSmoothInitial",
    "landingStrong",
    "landingStrongInitial",
    "landingAnimL",
    "landingAnimS",
    "stepWater",
    "stepDarkWater",
];
const FLAP_EVENTS: [&str; 3] = ["flapLocalNew", "flapLocal", "flapLocalIS"];
const LIFT_EVENTS: [&str; 1] = ["bigjump"];
const BOOST_EVENTS: [&str; 1] = ["AirBoost"];
const DIVE_DOWN_EVENTS: [&str; 1] = ["DiveDown"];
const DIVE_UP_EVENTS: [&str; 1] = ["DiveUp"];
/// The loops a slide plays, named `SlideBase_<ground>_lp01`; the glacier's is the ice's.
const SLIDE_EVENTS: [&str; 2] = ["SlideBase2Local", "SlideBase2GlacierLocal"];
const SLIDE_START_EVENTS: [&str; 1] = ["SlideBase2LocalInitial"];
const SLIDE_CURVE_EVENTS: [&str; 1] = ["SlideCurve"];
/// The rush of air: the boost's own wind, which the game plays over a few seconds. Only used
/// when the loops below are not there.
const WIND_EVENTS: [&str; 1] = ["AirBoost"];
/// The wind of flight: loops the game holds on a sheet of parameters (its speed in the air and
/// how fast it climbs or falls) instead of on a timeline. `WindLoopMedium` has a gentle and a
/// strong loop, and the loop of being inside a cloud, which is not the kid's; `WindVertical` a
/// loop for a dive and one for going up.
const AIR_EVENTS: [&str; 2] = ["WindLoopMedium", "WindVertical"];

/// The loops of the wind of flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Air {
    Gentle,
    Strong,
    Dive,
    Up,
}

impl Air {
    pub const ALL: [Air; 4] = [Air::Gentle, Air::Strong, Air::Dive, Air::Up];

    /// Which loop a recording of the wind events is, by its name (`windM_gentle_loop01`,
    /// `wind_loop_strong_dive` and so on); `None` for the others, such as the inside of a cloud.
    pub fn of_name(name: &str) -> Option<Air> {
        let n = name.to_ascii_lowercase();
        if n.contains("cloud") {
            None
        } else if n.contains("dive") {
            Some(Air::Dive)
        } else if n.contains("upward") {
            Some(Air::Up)
        } else if n.contains("gentle") {
            Some(Air::Gentle)
        } else if n.contains("strong") {
            Some(Air::Strong)
        } else {
            None
        }
    }
}

/// What one event gave: for the user to see which of the game's events were found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub event: String,
    /// Recordings the event plays in the banks, and how many of them were kept.
    pub found: usize,
    pub kept: usize,
}

/// The decoded sounds of walking and flying.
#[derive(Default)]
pub struct Kit {
    feet: HashMap<(Surface, Step), Vec<Arc<Pcm>>>,
    pub flaps: Vec<Arc<Pcm>>,
    pub lifts: Vec<Arc<Pcm>>,
    pub boosts: Vec<Arc<Pcm>>,
    pub dives_down: Vec<Arc<Pcm>>,
    pub dives_up: Vec<Arc<Pcm>>,
    /// The dry loops of a slide on each ground.
    slides: HashMap<Surface, Vec<Arc<Pcm>>>,
    pub slide_starts: Vec<Arc<Pcm>>,
    pub slide_curves: Vec<Arc<Pcm>>,
    pub winds: Vec<Arc<Pcm>>,
    /// The loops of the wind of flight, as [`Air`] orders them.
    pub airs: [Option<Arc<Pcm>>; 4],
    pub report: Vec<Report>,
    /// Recordings that could not be decoded.
    pub failed: usize,
}

/// A decoded sound brought to a common loudness, so that one recording is not far louder than
/// another of the same kind: the game balances them in the event, which is not read here.
fn level(mut pcm: Pcm, target: f32) -> Arc<Pcm> {
    let peak = pcm.peak();
    if peak > 1e-4 {
        let g = (target / peak).clamp(0.25, 4.0);
        pcm.samples.iter_mut().for_each(|s| *s *= g);
    }
    Arc::new(pcm)
}

/// Adds a recording that is not in the list yet: several events share recordings, and one
    /// must not be likelier for it.
fn push_new(into: &mut Vec<Arc<Pcm>>, pcm: Arc<Pcm>) {
    if !into.iter().any(|p| Arc::ptr_eq(p, &pcm)) {
        into.push(pcm);
    }
}

impl Kit {
    /// Reads every recording of the movement events. Takes a moment: run it on a worker.
    pub fn load(index: &AudioIndex, progress: &Progress) -> anyhow::Result<Kit> {
        let mut kit = Kit::default();
        let mut decoded: HashMap<usize, Option<Arc<Pcm>>> = HashMap::new();
        let mut get = |kit: &mut Kit, i: usize, target: f32| -> Option<Arc<Pcm>> {
            decoded
                .entry(i)
                .or_insert_with(|| match index.decode(i) {
                    Ok(p) if p.frames() > 0 => Some(level(p, target)),
                    _ => {
                        kit.failed += 1;
                        None
                    }
                })
                .clone()
        };
        let all: Vec<&str> = FOOT_EVENTS.iter().chain(&FLAP_EVENTS).chain(&LIFT_EVENTS).chain(&BOOST_EVENTS).chain(&DIVE_DOWN_EVENTS).chain(&DIVE_UP_EVENTS).chain(&SLIDE_EVENTS).chain(&SLIDE_START_EVENTS).chain(&SLIDE_CURVE_EVENTS).copied().collect();
        progress.set_stage("Reading movement sounds", all.len());
        for event in all {
            progress.check_cancelled()?;
            progress.step();
            let found = index.sounds_of_event(event);
            let mut kept = 0;
            for &i in &found {
                let name = index.sounds[i].info.name.clone();
                if !index.sounds[i].playable() {
                    continue;
                }
                let lower = name.to_ascii_lowercase();
                if FOOT_EVENTS.contains(&event) {
                    // Splashes of wings over water are named like steps and play as flaps.
                    let named = Surface::of_sound(&name);
                    // The two swimming events hold sounds of wading that are not named by ground.
                    let Some((surface, step)) = (match event {
                        "stepWater" => Some((Surface::Water, Step::Walk)),
                        "stepDarkWater" => Some((Surface::DeepWater, Step::Walk)),
                        _ => named,
                    }) else {
                        continue;
                    };
                    let Some(pcm) = get(&mut kit, i, 0.8) else { continue };
                    // Wet recordings serve shallow water as well as the ground they were made on.
                    if lower.contains("_wet") {
                        kit.add_foot(Surface::Water, step, &pcm);
                    }
                    kit.add_foot(surface, step, &pcm);
                    kept += 1;
                } else if SLIDE_EVENTS.contains(&event) {
                    // Only dry loops named for a ground: the event also holds others, such as the
                    // sound of sliding on a surfboard.
                    let Some((surface, false)) = Surface::of_slide_sound(&name) else { continue };
                    if let Some(pcm) = get(&mut kit, i, 0.8) {
                        push_new(kit.slides.entry(surface).or_default(), pcm);
                        kept += 1;
                    }
                } else if FLAP_EVENTS.contains(&event) {
                    if lower.starts_with("fs_") {
                        continue;
                    }
                    if let Some(pcm) = get(&mut kit, i, 0.8) {
                        push_new(&mut kit.flaps, pcm);
                        kept += 1;
                    }
                } else if let Some(pcm) = get(&mut kit, i, 0.8) {
                    let into = if LIFT_EVENTS.contains(&event) {
                        &mut kit.lifts
                    } else if SLIDE_START_EVENTS.contains(&event) {
                        &mut kit.slide_starts
                    } else if SLIDE_CURVE_EVENTS.contains(&event) {
                        &mut kit.slide_curves
                    } else if BOOST_EVENTS.contains(&event) {
                        &mut kit.boosts
                    } else if DIVE_DOWN_EVENTS.contains(&event) {
                        &mut kit.dives_down
                    } else {
                        &mut kit.dives_up
                    };
                    push_new(into, pcm);
                    kept += 1;
                }
            }
            kit.report.push(Report { event: event.to_owned(), found: found.len(), kept });
        }
        // The slide loops are named for their ground, and the game plays them from several
        // events, so every recording of that name counts, not only those of the events above.
        for i in 0..index.sounds.len() {
            if !index.sounds[i].playable() {
                continue;
            }
            let Some((surface, false)) = Surface::of_slide_sound(&index.sounds[i].info.name) else { continue };
            if let Some(pcm) = get(&mut kit, i, 0.8) {
                push_new(kit.slides.entry(surface).or_default(), pcm);
            }
        }
        // Wind: the short rushes of air that the boost plays, which are the right length to be
        // overlapped into a bed. The long recordings are the boost itself.
        for event in WIND_EVENTS {
            for i in index.sounds_of_event(event) {
                let name = index.sounds[i].info.name.to_ascii_lowercase();
                if name.contains("windrush") {
                    if let Some(pcm) = get(&mut kit, i, 0.8) {
                        push_new(&mut kit.winds, pcm);
                    }
                }
            }
        }
        // Tell the report about the wind too, whose recordings the boost shares.
        kit.report.push(Report { event: "windrush (of AirBoost)".to_owned(), found: kit.winds.len(), kept: kit.winds.len() });
        for event in AIR_EVENTS {
            progress.check_cancelled()?;
            let found = index.sounds_of_event(event);
            let mut kept = 0;
            for &i in &found {
                let Some(air) = Air::of_name(&index.sounds[i].info.name) else { continue };
                if !index.sounds[i].playable() || kit.airs[air as usize].is_some() {
                    continue;
                }
                if let Some(pcm) = get(&mut kit, i, 0.8).filter(|p| p.duration_secs() > 1.0) {
                    kit.airs[air as usize] = Some(pcm);
                    kept += 1;
                }
            }
            kit.report.push(Report { event: event.to_owned(), found: found.len(), kept });
        }
        kit.boosts.retain(|p| p.duration_secs() > 2.0);
        Ok(kit)
    }

    fn add_foot(&mut self, surface: Surface, step: Step, pcm: &Arc<Pcm>) {
        push_new(self.feet.entry((surface, step)).or_default(), Arc::clone(pcm));
    }

    /// The recordings for a foot on a ground, and a number for the group they are in. A gait the
    /// ground has none for falls back on the other gait, then on plain earth.
    pub fn steps(&self, on: Surface, step: Step) -> (u32, &[Arc<Pcm>]) {
        let order = match step {
            Step::Walk => [Step::Walk, Step::Run],
            Step::Run => [Step::Run, Step::Walk],
            Step::Land => [Step::Land, Step::Walk],
            Step::Off => [Step::Off, Step::Walk],
        };
        for surface in [on, Surface::Earth] {
            for s in order {
                if let Some(set) = self.feet.get(&(surface, s)).filter(|v| !v.is_empty()) {
                    return (surface as u32 * 4 + s as u32, set);
                }
            }
        }
        (0, &[])
    }

    /// The loop of a slide on a ground, the ground's own when the game has one and plain earth's
    /// when not.
    pub fn slide_loop(&self, on: Surface) -> Option<&Arc<Pcm>> {
        [on, Surface::Earth].into_iter().find_map(|s| self.slides.get(&s).and_then(|v| v.first()))
    }

    /// The grounds the kit has a slide loop for.
    pub fn slide_surfaces(&self) -> Vec<Surface> {
        let mut v: Vec<Surface> = self.slides.keys().copied().collect();
        v.sort();
        v
    }

    /// How many recordings of feet the kit has, for tests and the report.
    pub fn feet_count(&self) -> usize {
        self.feet.values().map(Vec::len).sum()
    }

    /// The grounds the kit has a footstep for.
    pub fn surfaces(&self) -> Vec<Surface> {
        let mut v: Vec<Surface> = self.feet.keys().map(|k| k.0).collect();
        v.sort();
        v.dedup();
        v
    }

    /// A kit made of given recordings, for tests.
    pub fn of(feet: Vec<((Surface, Step), Vec<Pcm>)>, winds: Vec<Pcm>) -> Kit {
        let mut kit = Kit::default();
        kit.slides.insert(Surface::Ice, vec![level(Pcm::new(32_000, 1, vec![0.3; 6_400]), 0.8)]);
        for (key, set) in feet {
            kit.feet.insert(key, set.into_iter().map(|p| level(p, 0.8)).collect());
        }
        kit.winds = winds.into_iter().map(|p| level(p, 0.8)).collect();
        kit.flaps = vec![level(Pcm::new(32_000, 1, vec![0.5; 3_200]), 0.8)];
        kit
    }

    /// The same with loops for the wind of flight, in the order of [`Air::ALL`], for tests.
    pub fn with_airs(mut self, airs: [Option<Pcm>; 4]) -> Kit {
        self.airs = airs.map(|a| a.map(|p| level(p, 0.8)));
        self
    }
}
