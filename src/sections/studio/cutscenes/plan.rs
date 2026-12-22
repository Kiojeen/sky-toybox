//! A level's timeline made ready for the stage: the game's names turned into the app's clips,
//! sounds, words and stand-ins, once, when a timeline is chosen. Nothing here touches the project.

use super::super::{dress_as, emote_levels::Families};
use super::pieces::Piece;
use super::names::Clips;
use crate::core::Library;
use crate::core::project::Kid;
use crate::stage::GUEST_IDS;
use crate::stage::clips;
use audio::clip_sound::EventSounds;
use data::game::timeline::{Character, Look, Place, Shot, Timeline, What, Who, Words};
use data::scene::{AvatarSceneTransform, level_to_studio};
use film::model::SoundTrack;
use film::{ClipRef, SoundClip, SoundSource};
use glam::{Mat4, Vec3};

/// The name of the sound track the timeline's music goes on.
pub const MUSIC: &str = "Cut scene music";
/// Metres ahead of the first camera that a character is looked for.
const FOCUS: f32 = 8.0;
/// Characters stood in for at most: each is a kid to dress and draw. With 12, 44 of the 2,716
/// timelines whose characters act have more.
pub const MOST_GUESTS: usize = 12;

/// Something a kid does from `at` until `until`, seconds of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub at: f32,
    pub until: f32,
    pub label: String,
    pub clips: Vec<ClipRef>,
    pub looping: bool,
    pub speed: f32,
    pub effects: bool,
}

/// A walk, a jump to a place or a turn, in studio units and degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Go {
    pub at: f32,
    pub to: Option<Vec3>,
    pub yaw: Option<f32>,
    /// Turns to face this point from wherever the kid is.
    pub toward: Option<Vec3>,
    pub secs: f32,
}

/// What one kid does through a timeline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub cues: Vec<Cue>,
    pub moves: Vec<Go>,
    /// Comes and goes: (seconds, there).
    pub shown: Vec<(f32, bool)>,
}

impl Track {
    pub fn cue_at(&self, t: f32) -> Option<&Cue> {
        self.cues.iter().rev().find(|c| c.at <= t && t < c.until)
    }

    /// Where the kid is at `t`, starting from `start`. A move started before the last is over
    /// takes over from where the kid had got to.
    pub fn place_at(&self, t: f32, start: AvatarSceneTransform) -> AvatarSceneTransform {
        let mut at = start;
        for (i, g) in self.moves.iter().enumerate().take_while(|(_, g)| g.at <= t) {
            let cut = self.moves.get(i + 1).map_or(f32::INFINITY, |n| n.at);
            let now = t.min(cut);
            let u = if g.secs > 0.0 { ((now - g.at) / g.secs).clamp(0.0, 1.0) } else { 1.0 };
            if let Some(to) = g.to {
                let from = Vec3::from(at.offset);
                let next = from.lerp(to, u);
                let way = to - from;
                if g.yaw.is_none() && g.secs > 0.0 && way.x.hypot(way.z) > 0.5 {
                    at.yaw_deg = (-way.x).atan2(-way.z).to_degrees();
                }
                at.offset = next.to_array();
            }
            if let Some(y) = g.yaw {
                at.yaw_deg = y;
            }
            if let Some(p) = g.toward {
                let way = p - Vec3::from(at.offset);
                if way.x.hypot(way.z) > 1e-3 {
                    at.yaw_deg = (-way.x).atan2(-way.z).to_degrees();
                }
            }
        }
        at
    }

    pub fn there_at(&self, t: f32, first: bool) -> bool {
        self.shown.iter().rev().find(|(at, _)| *at <= t).map_or(first, |(_, on)| *on)
    }
}

/// A character of the level played by a kid dressed as it.
#[derive(Clone, Debug)]
pub struct Guest {
    pub node: usize,
    pub name: String,
    pub kid: Kid,
    pub track: Track,
    /// There as the timeline starts. The level keeps nearly all its characters switched off until
    /// something brings them in, so what counts is the timeline: one that it brings in is not there
    /// before, one that it sends away is, and one it only moves or animates is there throughout.
    pub there: bool,
    /// Dressed as the game dresses it; otherwise in the closet's first outfit.
    pub dressed: bool,
}

/// Words on the screen, from `at` to `until` seconds of the timeline, fades included.
#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    pub at: f32,
    pub until: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    /// As the game's strings have it, markup and all.
    pub text: String,
    pub second: Option<String>,
    /// The name shown over the words.
    pub speaker: Option<String>,
    /// Who the words come from, for a bubble over them.
    pub who: Option<Who>,
    pub look: Look,
    pub typed: bool,
}

/// A piece of music the timeline starts, or asks for and the game's banks do not have.
#[derive(Clone, Debug, PartialEq)]
pub struct MusicCue {
    pub at: f32,
    /// The cue as the timeline names it.
    pub name: String,
    /// Its event and a name a person can read, when the banks have it.
    pub found: Option<(String, String)>,
}

/// What the stage does not show of a timeline, counted by step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// Steps of kinds this app does not read.
    pub other: usize,
    /// Things switched on or off that the app does not draw: particles, birds, lights.
    pub unseen: usize,
    /// Things of the level carried or moved along a rail that the app does not draw.
    pub carried: usize,
    /// Sitting and lying down.
    pub stances: usize,
    /// Steps of characters with no stand-in.
    pub characters: usize,
    /// Emotes and clips the kid's animations do not have.
    pub clips: usize,
    /// Sound events the banks have no sound for.
    pub sounds: usize,
    /// Music the banks have no recording for.
    pub music: usize,
    /// Words the game's strings do not have.
    pub words: usize,
}

impl LeftOut {
    pub fn lines(&self) -> Vec<String> {
        let say = |n: usize, one: &str, many: &str| match n {
            0 => None,
            1 => Some(one.to_owned()),
            n => Some(many.replace('#', &n.to_string())),
        };
        [
            say(self.characters, "1 step of a character there was no room for", "# steps of characters there was no room for"),
            say(self.clips, "1 emote or clip the kid has no animation for", "# emotes or clips the kid has no animation for"),
            say(self.carried, "1 moving thing this app does not draw", "# moving things this app does not draw"),
            say(self.stances, "1 change of stance, sitting or lying down", "# changes of stance, sitting or lying down"),
            say(self.unseen, "1 particle, bird, light or marker switched", "# particles, birds, lights or markers switched"),
            say(self.sounds, "1 sound the game's banks do not have", "# sounds the game's banks do not have"),
            say(self.music, "1 piece of music the game's banks do not have", "# pieces of music the game's banks do not have"),
            say(self.words, "1 line of words the game's strings do not have", "# lines of words the game's strings do not have"),
            say(self.other, "1 step this app does not read", "# steps this app does not read"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// What turns the game's names of emotes and sounds into the app's: made once, as it takes a
/// moment.
pub struct Kit {
    families: Option<Families>,
    clips: Option<Clips>,
    names: Option<EventSounds>,
}

impl Kit {
    pub fn new(lib: &Library) -> Self {
        Self { families: Families::build(lib), clips: Clips::new(lib), names: lib.sounds.as_deref().map(EventSounds::new) }
    }

    /// Whether the game has been read further since it was made.
    pub fn is_behind(&self, lib: &Library) -> bool {
        (self.families.is_none() && lib.anims.is_some() && lib.world.is_some()) || (self.clips.is_none() && lib.anims.is_some()) || (self.names.is_none() && lib.sounds.is_some())
    }

    /// The clips of the kid's for a name of the game's.
    pub fn clip(&self, name: &str) -> Option<Vec<ClipRef>> {
        self.clips.as_ref()?.named(name)
    }
}

pub struct Plan {
    pub level: String,
    pub timeline: Timeline,
    pub shots: Vec<Shot>,
    /// Level metres to studio units.
    pub to_studio: Mat4,
    pub player: Track,
    pub guests: Vec<Guest>,
    pub sounds: Vec<SoundTrack>,
    /// The music it starts, in time order.
    pub music: Vec<MusicCue>,
    pub captions: Vec<Caption>,
    /// Pieces of the level it moves.
    pub pieces: Vec<Piece>,
    pub left_out: LeftOut,
}

/// What a plan is made from besides the timeline.
pub struct Ground<'a> {
    pub level: &'a str,
    pub origin: Vec3,
    pub characters: &'a [Character],
    /// The kid that plays the player, for its size.
    pub player: Option<&'a Kid>,
}

impl Plan {
    pub fn new(timeline: &Timeline, ground: &Ground, kit: &Kit, lib: &mut Library) -> Self {
        let to_studio = level_to_studio(ground.origin);
        let (families, names) = (kit.families.as_ref(), &kit.names);
        let world = lib.world.clone();
        let index = lib.sounds.clone();
        let mut plan = Plan {
            level: ground.level.to_owned(),
            timeline: timeline.clone(),
            shots: timeline.shots(),
            to_studio,
            player: Track::default(),
            guests: Vec::new(),
            sounds: Vec::new(),
            music: Vec::new(),
            captions: Vec::new(),
            pieces: super::pieces::pieces(&timeline.steps),
            left_out: LeftOut::default(),
        };
        // What the timeline makes each character into, the first time it does.
        let mut dressed_as: Vec<(usize, &str)> = Vec::new();
        for s in &timeline.steps {
            if let What::Dress { who: Who::Npc { node, .. }, def } = &s.what
                && !dressed_as.iter().any(|(n, _)| n == node)
            {
                dressed_as.push((*node, def));
            }
        }
        let scale = ground.player.map_or(1.0, |k| k.at.scale);
        // What the timeline's first camera looks at, a few metres ahead of it.
        let focus = plan.shots.first().and_then(|s| s.camera.keys.first()).map(|k| k.pos + k.look.normalize_or_zero() * FOCUS);
        let mut music = SoundTrack::new(MUSIC);
        let mut effects = SoundTrack::new("Cut scene sounds");
        for step in &timeline.steps {
            let at = step.at;
            let who = match &step.what {
                What::Emote { who, .. } | What::Anim { who, .. } | What::Stance { who, .. } | What::Move { who, .. } | What::Turn { who, .. } | What::Appear { who, .. } | What::Dress { who, .. } => Some(who),
                _ => None,
            };
            let track = match who {
                Some(Who::Player) => Some(&mut plan.player),
                Some(Who::Npc { node, def }) => {
                    let found = plan.guests.iter().position(|g| g.node == *node);
                    let i = match found {
                        Some(i) => Some(i),
                        None if plan.guests.len() < MOST_GUESTS => {
                            let c = ground.characters.iter().find(|c| c.node == *node);
                            let def = dressed_as.iter().find(|(n, _)| n == node).map(|(_, d)| *d).or_else(|| c.and_then(|c| chosen_def(c, &timeline.id, world.as_deref()))).unwrap_or(def);
                            plan.guests.push(guest(plan.guests.len(), *node, def, c, focus, to_studio, scale, lib, world.as_deref()));
                            Some(plan.guests.len() - 1)
                        }
                        None => None,
                    };
                    match i {
                        Some(i) => Some(&mut plan.guests[i].track),
                        None => {
                            plan.left_out.characters += 1;
                            continue;
                        }
                    }
                }
                None => None,
            };
            match (&step.what, track) {
                (What::Emote { name, level, speed, hold, .. }, Some(track)) => match emote(name, *level, families, kit) {
                    Some((label, clips, effects)) => {
                        let looping = *hold > 0.0;
                        let until = if looping { at + hold } else { at + clips::emote_secs(&clips, false, *speed, lib) };
                        track.cues.push(Cue { at, until, label, clips, looping, speed: *speed, effects });
                    }
                    None => plan.left_out.clips += 1,
                },
                (What::Anim { clip, speed, .. }, Some(track)) => match kit.clip(clip) {
                    Some(clips) => {
                        // A clip that stands or repeats goes on; one that does something holds its
                        // last pose until the next.
                        let last = clips.last().map(|c| c.name.to_ascii_lowercase()).unwrap_or_default();
                        let looping = last.contains("idle") || last.contains("loop");
                        track.cues.push(Cue { at, until: f32::INFINITY, label: data::world::source::words(clip), clips, looping, speed: *speed, effects: true });
                    }
                    None => plan.left_out.clips += 1,
                },
                (What::Stance { stance, .. }, Some(track)) => {
                    if *stance == data::game::timeline::Stance::Stand {
                        // Back to standing ends what was held.
                        track.cues.push(Cue { at, until: at, label: String::new(), clips: Vec::new(), looping: true, speed: 1.0, effects: true });
                    } else {
                        plan.left_out.stances += 1;
                    }
                }
                (What::Move { to, secs, .. }, Some(track)) => track.moves.push(go(at, to, *secs, to_studio)),
                (What::Turn { toward, .. }, Some(track)) => {
                    track.moves.push(Go { at, to: None, yaw: None, toward: Some(to_studio.transform_point3(*toward)), secs: 0.0 });
                }
                (What::Appear { on, .. }, Some(track)) => track.shown.push((at, *on)),
                (What::Sound { event, music: true, volume, fade, cut }, _) => {
                    // A new cue, or none, ends the one before over its own fade.
                    if let Some(last) = music.clips.last_mut()
                        && last.start + last.secs > at
                    {
                        last.secs = (at + cut - last.start).max(0.05);
                        last.fade_out = cut.min(last.secs);
                    }
                    if event.is_empty() {
                        continue;
                    }
                    let found = match (world.as_deref(), names.as_ref(), index.as_deref()) {
                        (Some(w), Some(n), Some(i)) => super::music::clip(&w.sounds, n, i, event, at, *volume, *fade, timeline.secs),
                        _ => None,
                    };
                    plan.music.push(MusicCue { at, name: event.clone(), found: found.as_ref().map(|(c, path)| (path.clone(), c.label.clone())) });
                    match found {
                        Some((mut c, _)) => {
                            c.id = music.clips.len() as u64 + 1;
                            music.clips.push(c);
                        }
                        None => plan.left_out.music += 1,
                    }
                }
                (What::Sound { event, volume, .. }, _) => {
                    let found = names.as_ref().zip(index.as_deref()).and_then(|(n, i)| sound_clip(n, i, event, at, *volume, timeline.secs));
                    match found {
                        Some(mut c) => {
                            c.id = effects.clips.len() as u64 + 1;
                            effects.clips.push(c);
                        }
                        None => plan.left_out.sounds += 1,
                    }
                }
                (What::Text(words), _) => match caption(words, at, timeline.secs, world.as_deref()) {
                    Some(c) => plan.captions.push(c),
                    None => plan.left_out.words += 1,
                },
                (What::Switch { count, .. }, _) => plan.left_out.unseen += count,
                (What::Other(_), _) => plan.left_out.other += 1,
                _ => {}
            }
        }
        for t in std::iter::once(&mut plan.player).chain(plan.guests.iter_mut().map(|g| &mut g.track)) {
            ends(t, timeline.secs);
        }
        for g in &mut plan.guests {
            g.there = g.track.shown.first().is_none_or(|(_, on)| !on);
        }
        super::words::settle(&mut plan.captions);
        plan.sounds = [effects, music].into_iter().filter(|t| !t.clips.is_empty()).collect();
        plan
    }

    /// Where the player's kid is in the level at `t`, for cameras that keep turning to it.
    pub fn player_in_level(&self, start: AvatarSceneTransform, t: f32) -> Vec3 {
        let at = self.player.place_at(t, start);
        // About the height of a kid's chest.
        self.to_studio.inverse().transform_point3(Vec3::from(at.offset)) + Vec3::Y * 0.5
    }
}

/// Each cue ends where the next one of the same kid starts, and none goes past the timeline.
fn ends(t: &mut Track, secs: f32) {
    let starts: Vec<f32> = t.cues.iter().map(|c| c.at).collect();
    for (i, c) in t.cues.iter_mut().enumerate() {
        let next = starts.get(i + 1).copied().unwrap_or(f32::INFINITY);
        c.until = c.until.min(next).min(secs.max(c.at));
    }
    t.cues.retain(|c| !c.clips.is_empty() && c.until > c.at);
}

fn go(at: f32, to: &Place, secs: f32, to_studio: Mat4) -> Go {
    Go { at, to: Some(to_studio.transform_point3(to.pos)), yaw: to.yaw.map(f32::to_degrees), toward: None, secs }
}

/// An emote by the game's name at the level asked for, or the nearest the kid has: its label, clips
/// and whether its effects show. Emotes that are not collectibles go by their clips (`waveEmote_1`).
fn emote(name: &str, level: u8, families: Option<&Families>, kit: &Kit) -> Option<(String, Vec<ClipRef>, bool)> {
    if let Some(f) = families.and_then(|f| f.named(name)) {
        let near = f.levels().into_iter().min_by_key(|l| (i32::from(l.number) - i32::from(level)).abs());
        if let Some(p) = near.and_then(|l| f.pick(l.number)) {
            return Some((p.label, p.clips, p.effects));
        }
    }
    let set = level.div_ceil(2).max(1);
    let clips = kit.clip(&format!("{name}Emote_{set}"))?;
    Some((data::world::source::words(name), clips, level % 2 == 0))
}

fn sound_clip(names: &EventSounds, index: &audio::bank::AudioIndex, event: &str, at: f32, volume: f32, secs: f32) -> Option<SoundClip> {
    let s = names.find(event)?;
    let sound = index.sounds.get(s)?;
    let bank = &index.groups.get(sound.group)?.name;
    let long = sound.info.duration_secs() as f32;
    Some(SoundClip {
        id: 0,
        start: at,
        trim: 0.0,
        secs: long.min((secs - at).max(0.5)),
        label: event.to_owned(),
        source: SoundSource::Game { bank: bank.clone(), name: names.key(s) },
        volume: volume.clamp(0.0, 2.0),
        fade_in: 0.0,
        fade_out: 0.0,
        looping: false,
        effects: None,
    })
}

/// A kid standing in for a character: dressed as the spirit the level names, or in the pieces the
/// object lists, where the level puts it.
#[allow(clippy::too_many_arguments)]
/// A kid's size in the measure of the characters' `scale`: the players' own kids the game keeps
/// among its characters (176 of them) have 2.4 to 2.8, while most spirits have 3 to 5.6. Taken
/// as a kid's size, those made spirits three to five times as tall as a kid and filled the
/// picture.
const KID_SCALE: f32 = 2.6;
/// The smallest and largest a stand-in is, as a share of a kid. A few later spirits have 0.3 to
/// 1.2, which by the same measure would be a fraction of a kid; they are small, not that small.
const SIZES: (f32, f32) = (0.75, 2.2);

fn guest(n: usize, node: usize, def: &str, c: Option<&Character>, focus: Option<Vec3>, to_studio: Mat4, scale: f32, lib: &Library, world: Option<&data::world::World>) -> Guest {
    let mut kid = Kid { id: GUEST_IDS - n as u64, ..Kid::default() };
    let spirit = world.and_then(|w| w.spirit(def));
    let mut dressed = false;
    if let (Some(s), Some(catalog)) = (spirit, lib.outfits.as_deref()) {
        dress_as(&mut kid, s, catalog);
        dressed = true;
    } else if let Some(c) = c.filter(|c| !c.outfit.is_empty()) {
        for (slot, name) in &c.outfit {
            kid.outfit.items.insert(*slot, name.clone());
        }
        dressed = true;
    }
    let name = spirit.map(|s| s.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| if def.is_empty() { format!("Character {}", n + 1) } else { data::world::source::words(def) });
    // The object's own size where it changes it, else the spirit's, in the game's measure of
    // which a kid has about `KID_SCALE`.
    let size = c.map(|c| c.scale).filter(|s| (s - 1.0).abs() > 0.01).or(spirit.map(|s| s.scale)).map_or(1.0, |s| (s / KID_SCALE).clamp(SIZES.0, SIZES.1));
    kid.at.scale = scale * size;
    if let Some(c) = c {
        let pos = to_studio.transform_point3(start(c, focus));
        let face = -c.at.z_axis.truncate();
        (kid.at.offset, kid.at.yaw_deg) = (pos.to_array(), (-face.x).atan2(-face.z).to_degrees());
        if spirit.is_none() {
            kid.height = c.height.clamp(-data::kid::pose::SIZE_RANGE, data::kid::pose::SIZE_RANGE);
        }
    }
    kid.name = name.clone();
    Guest { node, name, kid, track: Track::default(), there: true, dressed }
}

/// The `NpcDefs` name a character stands for in `timeline`, when the level makes it into someone
/// else first. One name is that one; of several, the one the timeline's name points to, as
/// `questap22` for `Ap22_Intro_Beginning`. A character the game knows as it is stays itself.
fn chosen_def<'a>(c: &'a Character, timeline: &str, world: Option<&data::world::World>) -> Option<&'a str> {
    if world.is_some_and(|w| w.spirit(&c.def).is_some()) || c.defs.is_empty() {
        return None;
    }
    if let [one] = c.defs.as_slice() {
        return Some(one);
    }
    let id = super::music::season_digits(&timeline.to_ascii_lowercase());
    c.defs.iter().find(|d| {
        let core = super::music::season_digits(d.to_ascii_lowercase().trim_start_matches("quest"));
        core.len() > 2 && id.contains(&core)
    }).map(String::as_str)
}

/// Words made ready to show: their text from the game's strings, the name of who says them, and
/// when they come and go.
fn caption(w: &Words, at: f32, end: f32, world: Option<&data::world::World>) -> Option<Caption> {
    let strings = world.map(|w| &w.strings);
    let text_of = |key: &str| strings.and_then(|s| s.get(key)).map(str::to_owned).or_else(|| key.contains(' ').then(|| key.to_owned()));
    let text = text_of(&w.key)?;
    let second = w.second.as_deref().and_then(text_of);
    let speaker = (!w.speaker.is_empty()).then(|| strings.and_then(|s| s.plain(&w.speaker)).unwrap_or_else(|| w.speaker.clone()));
    let at = at + w.delay;
    let secs = if w.secs > 0.0 { w.secs } else { super::words::natural_secs(&w.look, &data::world::strings::strip_markup(&text), end - at) };
    Some(Caption { at, until: at + secs, fade_in: w.fade_in, fade_out: w.fade_out, text, second, speaker, who: w.who.clone(), look: w.look.clone(), typed: w.typed })
}

/// Where a character stands as the timeline starts, before the timeline moves it: of the place the
/// level gives it and those its quests send it to, the nearest to what the first camera looks at.
fn start(c: &Character, focus: Option<Vec3>) -> Vec3 {
    let own = c.at.w_axis.truncate();
    let Some(f) = focus else { return own };
    c.places.iter().copied().fold(own, |best, p| if p.distance(f) < best.distance(f) { p } else { best })
}
