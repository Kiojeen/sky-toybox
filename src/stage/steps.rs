//! The footsteps of kids walking a film's paths, for the film's sound.
//!
//! A film plays a walking clip by the ground the kid covers, so the feet land where the path
//! puts them. This works out those moments the same way and picks the game's own recordings
//! for the ground of each shot's level. The steps are mixed in when the film is heard or
//! exported and are not put among the user's own sound tracks.

use super::film::STANDS;
use super::play::{Feet, Gait};
use super::walk::{JOG_STRIDE, RUN_STRIDE, WALK_STRIDE, crossed};
use audio::bank::AudioIndex;
use data::world::surface::{Step, Surface};
use film::{Film, SoundClip, SoundSource, SoundTrack};
use std::collections::HashMap;

/// Most steps put into one film, so that a long crowd scene does not take the mixer for ever.
const MOST: usize = 4000;
/// How often the path is looked at, a second.
const LOOK: f32 = 60.0;
/// First id of the clips made here; the user's own clips count up from 1.
const FIRST_ID: u64 = 1 << 40;
/// Longest a step is let ring.
const RING: f32 = 0.9;

/// Whether anyone in the film walks a path.
pub fn has_walkers(film: &Film) -> bool {
    film.shots.iter().any(|s| s.roles.iter().any(|r| r.walk && !r.hidden && r.path.len() >= 2))
}

/// When each foot comes down, in film time, and whether the kid ran.
pub fn footfalls(film: &Film, feet: &Feet) -> Vec<(f32, bool)> {
    let starts = film.starts();
    let mut out = Vec::new();
    for (shot, start) in film.shots.iter().zip(starts) {
        for role in shot.roles.iter().filter(|r| r.walk && !r.hidden && r.path.len() >= 2) {
            let frames = (shot.secs.max(0.0) * LOOK) as usize;
            let mut before: Option<(Gait, f32)> = None;
            for f in 0..=frames {
                let t = f as f32 / LOOK;
                let Some(p) = role.place(t) else { break };
                if p.speed <= STANDS {
                    before = None;
                    continue;
                }
                let gait = Gait::for_speed(p.speed);
                let (stride, marks) = match gait {
                    Gait::Run => (RUN_STRIDE, &feet.run),
                    Gait::Jog => (JOG_STRIDE, &feet.walk),
                    _ => (WALK_STRIDE, &feet.walk),
                };
                let cycle = (p.walked / stride).rem_euclid(1.0);
                if let Some((was, at)) = before
                    && was == gait
                {
                    for mark in marks {
                        if crossed(at, cycle, *mark) {
                            out.push((start + t, gait == Gait::Run));
                        }
                    }
                }
                before = Some((gait, cycle));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// What the game has for each ground, from the events that play a kid's own steps.
fn recordings(index: &AudioIndex) -> HashMap<(Surface, Step), Vec<usize>> {
    let mut by: HashMap<(Surface, Step), Vec<usize>> = HashMap::new();
    for i in index.sounds_of_event("stepNew") {
        if !index.sounds[i].playable() {
            continue;
        }
        if let Some(key) = Surface::of_sound(&index.sounds[i].info.name) {
            by.entry(key).or_default().push(i);
        }
    }
    by
}

/// The ground of the level of each scene, by scene id.
pub fn grounds(project: &crate::core::Project) -> Vec<(u64, Surface)> {
    project.scenes.iter().filter_map(|s| Some((s.id, Surface::of_level(&s.level.as_ref()?.id)))).collect()
}

/// How loud the walkers' footsteps go into an exported film, by the footsteps switch and the
/// volume of movement sounds in the preferences; `None` when they are off.
pub fn loudness(prefs: &crate::core::Prefs) -> Option<f32> {
    let m = prefs.move_sounds;
    (m.footsteps && m.volume > 0.0).then_some(m.volume.clamp(0.0, 1.0))
}

/// The film as it is heard: with its walkers' footsteps on a track of their own at `loud`, when
/// that is given and the game's sounds are there.
pub fn heard(film: &Film, loud: Option<f32>, grounds: &[(u64, Surface)], feet: &Feet, index: Option<&AudioIndex>) -> Film {
    let mut film = film.clone();
    if let (Some(loud), Some(index)) = (loud, index)
        && let Some(mut track) = footsteps(&film, grounds, feet, index)
    {
        track.volume = loud;
        film.sounds.push(track);
    }
    film
}

/// A track with a step for every foot that comes down in the film, on the ground of the level
/// each shot is filmed in (`grounds` by scene id; the earth where none is known). `None` when
/// nobody walks or the game has no steps.
pub fn footsteps(film: &Film, grounds: &[(u64, Surface)], feet: &Feet, index: &AudioIndex) -> Option<SoundTrack> {
    if !has_walkers(film) {
        return None;
    }
    let by = recordings(index);
    if by.is_empty() {
        return None;
    }
    let ground = |scene: u64| grounds.iter().find(|(id, _)| *id == scene).map_or(Surface::Earth, |g| g.1);
    // The scene of every step: found again from the shot it falls in.
    let starts = film.starts();
    let scene_at = |t: f32| {
        let i = starts.iter().rposition(|s| *s <= t + 1e-4).unwrap_or(0);
        film.shots.get(i).map_or(0, |s| s.scene)
    };
    let mut track = SoundTrack::new("Footsteps");
    let mut last: HashMap<(Surface, bool), usize> = HashMap::new();
    for (n, (t, run)) in footfalls(film, feet).into_iter().take(MOST).enumerate() {
        let on = ground(scene_at(t));
        let step = if run { Step::Run } else { Step::Walk };
        // The same fallbacks as the live walk: the other gait, then earth.
        let Some(pool) = [(on, step), (on, if run { Step::Walk } else { Step::Run }), (Surface::Earth, step), (Surface::Earth, Step::Walk)].into_iter().find_map(|k| by.get(&k)) else { continue };
        // Never the same recording twice running, and no two kids on the same beat alike.
        let mut pick = (n.wrapping_mul(2654435761) >> 7) % pool.len();
        let seen = last.entry((on, run)).or_insert(usize::MAX);
        if pool.len() > 1 && pool[pick] == *seen {
            pick = (pick + 1) % pool.len();
        }
        *seen = pool[pick];
        let s = &index.sounds[pool[pick]];
        let Some(group) = index.groups.get(s.group) else { continue };
        let loud = if run { 0.7 } else { 0.5 } * (0.85 + 0.15 * ((n * 37 % 11) as f32 / 10.0));
        track.clips.push(SoundClip {
            id: FIRST_ID + n as u64,
            start: t,
            trim: 0.0,
            secs: (s.info.duration_secs() as f32).min(RING),
            label: s.info.name.clone(),
            source: SoundSource::Game { bank: group.name.clone(), name: s.info.name.clone() },
            volume: loud,
            fade_in: 0.0,
            fade_out: 0.06,
            looping: false,
            effects: None,
        });
    }
    (!track.clips.is_empty()).then_some(track)
}

#[cfg(test)]
mod tests {
    use super::*;
    use film::{Mark, Role, Shot};

    fn shot(scene: u64, secs: f32, speed: f32) -> Shot {
        let mut role = Role::new(1);
        let far = speed * secs;
        role.path = vec![Mark { t: 0.0, pos: [0.0; 3], yaw_deg: None }, Mark { t: secs, pos: [0.0, 0.0, -far], yaw_deg: None }];
        Shot { id: 1, name: "a".into(), scene, secs, join: Default::default(), camera: Default::default(), roles: vec![role], look: Default::default() }
    }

    fn film(shots: Vec<Shot>) -> Film {
        let mut f = Film::default();
        f.shots = shots;
        f
    }

    #[test]
    fn a_walker_steps_twice_a_cycle_and_a_runner_six_times_in_a_longer_one() {
        let feet = Feet::default();
        let walk = footfalls(&film(vec![shot(1, 4.0, super::super::play::WALK_CLIP_SPEED)]), &feet);
        let run = footfalls(&film(vec![shot(1, 4.0, super::super::play::RUN_CLIP_SPEED)]), &feet);
        // Four seconds at 15.8 units a second cover 63 units: about 6 cycles of 10.5 and 2 feet each.
        assert!((10..=14).contains(&walk.len()), "{}", walk.len());
        assert!(walk.iter().all(|w| !w.1) && run.iter().all(|r| r.1));
        // Four seconds of running: 180 units, two cycles of 90 and 6 feet each.
        assert!((10..=14).contains(&run.len()), "{}", run.len());
        assert!(walk.windows(2).all(|w| w[1].0 >= w[0].0), "in order");
    }

    #[test]
    fn nobody_standing_still_steps() {
        let f = film(vec![shot(1, 4.0, 0.0)]);
        assert!(!has_walkers(&film(vec![])));
        assert!(footfalls(&f, &Feet::default()).is_empty());
    }

    #[test]
    fn steps_follow_the_shots_they_fall_in() {
        let f = film(vec![shot(1, 2.0, 15.8), shot(2, 2.0, 15.8)]);
        let falls = footfalls(&f, &Feet::default());
        assert!(falls.iter().any(|s| s.0 < 2.0) && falls.iter().any(|s| s.0 >= 2.0));
        assert!(falls.iter().all(|s| s.0 <= 4.0 + 1e-3));
    }

    #[test]
    fn the_games_steps_are_laid_on_the_walkers_ground() {
        let Some(root) = data::testing::game_root("film steps") else { return };
        let index = AudioIndex::build(&data::game::install::assets_dir(&root), &Default::default()).unwrap();
        let f = film(vec![shot(1, 4.0, 15.8), shot(2, 4.0, 15.8)]);
        let track = footsteps(&f, &[(1, Surface::Sand), (2, Surface::Rock)], &Feet::default(), &index).expect("steps");
        assert!(track.clips.len() >= 10);
        assert!(track.clips.iter().all(|c| matches!(c.source, SoundSource::Game { .. }) && c.secs > 0.0 && c.volume > 0.0));
        // Sand in the first shot and rock in the second: the recordings are named by ground.
        let by = |from: f32, to: f32| track.clips.iter().filter(|c| c.start >= from && c.start < to).map(|c| Surface::of_sound(&c.label).map(|g| g.0)).collect::<Vec<_>>();
        assert!(by(0.0, 4.0).iter().all(|g| *g == Some(Surface::Sand)), "{:?}", by(0.0, 4.0));
        assert!(by(4.0, 8.0).iter().all(|g| *g == Some(Surface::Rock)), "{:?}", by(4.0, 8.0));
    }
}
