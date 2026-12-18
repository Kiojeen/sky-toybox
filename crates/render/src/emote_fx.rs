//! What the particle effects of emote clips look like.
//!
//! A clip names an effect (`EmoteTears`), a bone to put it on and the frames it runs for. The
//! effect itself, with its emitter, lifetime and colours, lives in the game's program and is in no
//! file we can read, so the look here is made from the name and what the game's own emotes show.
//! `docs/emotes.md` says which parts are known and which are guessed. An effect this table does
//! not know is left out: a made-up shimmer in the wrong place looks worse than nothing.
//!
//! Sizes are in model units, where a kid is about 14 high and a hand 2 long.

use glam::Vec3;

use crate::particles::atlas;

/// How one effect looks while it runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    /// Where on the particle atlas the sprite is.
    pub uv: [f32; 4],
    pub additive: bool,
    pub colour: [f32; 3],
    /// Half the width of a sprite at birth.
    pub size: f32,
    pub life: f32,
    /// Sprites a second while the effect runs. 0 for one that only goes off.
    pub rate: f32,
    /// Sprites thrown out when it begins.
    pub burst: u8,
    /// Velocity every sprite starts with, and how much each differs from it.
    pub velocity: Vec3,
    pub spread: f32,
    /// How fast they fall (negative rises).
    pub gravity: f32,
    /// How far from the bone they are born.
    pub scatter: f32,
    /// How much the effect lights the kid and what is near.
    pub light: f32,
}

const NONE: Look = Look {
    uv: atlas::GLOW,
    additive: true,
    colour: [1.0, 0.92, 0.66],
    size: 0.4,
    life: 0.8,
    rate: 0.0,
    burst: 0,
    velocity: Vec3::ZERO,
    spread: 0.0,
    gravity: 0.0,
    scatter: 0.0,
    light: 0.0,
};

/// The colour a name asks for: `EmoteBlueTrailSmallFollow`, `EmoteOrbRed`.
fn colour_word(n: &str) -> Option<[f32; 3]> {
    const WORDS: [(&str, [f32; 3]); 6] = [
        ("blue", [0.50, 0.72, 1.0]),
        ("red", [1.0, 0.38, 0.34]),
        ("green", [0.50, 1.0, 0.58]),
        ("yellow", [1.0, 0.90, 0.40]),
        ("orange", [1.0, 0.62, 0.28]),
        ("pink", [1.0, 0.55, 0.78]),
    ];
    WORDS.iter().find(|(w, _)| n.contains(w)).map(|&(_, c)| c)
}

/// The look of an effect by its name, or `None` for one that is not an emote's.
pub(crate) fn look(name: &str) -> Option<Look> {
    let n = name.to_ascii_lowercase();
    let has = |w: &str| n.contains(w);
    // Effects of other things (footsteps, damage, the manta, cinematics) that share a word with an emote's.
    if ["doom", "manta", "cinematic", "ap2", "ember", "hurt", "avatarfoot", "placeable"].iter().any(|w| n.starts_with(w)) {
        return None;
    }
    let mut l = if has("heart") || has("blowkiss") {
        // Hearts drift up from the hands or the chest.
        Look { uv: atlas::HEART, additive: false, colour: [1.0, 0.45, 0.68], size: 0.5, life: 1.6, rate: 3.5, velocity: Vec3::new(0.0, 2.6, 0.0), spread: 1.0, gravity: -0.2, scatter: 0.3, light: 0.3, ..NONE }
    } else if has("tears") {
        // Two eyes, so the drops start either side of the face and fall.
        Look { uv: atlas::DOT, additive: false, colour: [0.55, 0.85, 1.0], size: 0.2, life: 1.0, rate: 16.0, velocity: Vec3::new(0.0, -0.8, 0.0), spread: 0.4, gravity: 9.0, scatter: 0.55, ..NONE }
    } else if has("zzz") {
        Look { uv: atlas::SLEEP, additive: false, colour: [0.85, 0.88, 1.0], size: 0.7, life: 2.2, rate: 1.4, velocity: Vec3::new(0.5, 1.8, 0.0), spread: 0.3, scatter: 0.2, ..NONE }
    } else if has("question") {
        symbol(atlas::QUESTION, [1.0, 0.9, 0.5])
    } else if has("exclaim") || has("alertduck") {
        symbol(atlas::EXCLAMATION, [1.0, 0.5, 0.28])
    } else if has("lightbulb") {
        Look { additive: true, light: 1.0, ..symbol(atlas::LIGHTBULB, [1.0, 0.92, 0.45]) }
    } else if has("haha") || has("laugh") {
        symbol(atlas::HAHAHA, [1.0, 0.92, 0.5])
    } else if has("angryvein") {
        symbol(atlas::ANGRYVEIN, [1.0, 0.3, 0.26])
    } else if has("brow") {
        // Sweat wiped from the forehead.
        Look { uv: atlas::DOT, additive: false, colour: [0.8, 0.92, 1.0], size: 0.16, life: 0.8, rate: 10.0, velocity: Vec3::new(0.0, 0.4, 0.0), spread: 0.8, gravity: 8.0, scatter: 0.4, ..NONE }
    } else if has("bubble") {
        Look { uv: atlas::BUBBLE, additive: false, colour: [0.76, 0.94, 1.0], size: 0.42, life: 1.8, rate: 7.0, velocity: Vec3::new(0.0, 1.8, 0.0), spread: 0.9, gravity: -0.3, scatter: 0.4, light: 0.2, ..NONE }
    } else if has("breathcloud") || has("cloud") || has("steam") || has("smoke") {
        Look { uv: atlas::WISPY, additive: false, colour: [0.9, 0.95, 1.0], size: 0.7, life: 1.3, rate: 7.0, velocity: Vec3::new(0.0, 0.9, 0.0), spread: 0.6, gravity: -0.1, scatter: 0.3, ..NONE }
    } else if has("clap") {
        // A flash where the hands meet: a ring and a few sparks.
        Look { uv: atlas::RING, burst: 1, size: 0.9, life: 0.35, light: 0.7, ..NONE }
    } else if has("explode") {
        Look { uv: atlas::WISPY, additive: false, colour: [0.92, 0.9, 0.85], size: 0.9, life: 0.7, burst: 8, velocity: Vec3::ZERO, spread: 5.0, gravity: -0.2, scatter: 0.3, ..NONE }
    } else if has("dazzle") || has("celebrate") || has("sparkle") || has("sparkler") {
        Look { uv: atlas::GLITTER, size: 0.3, life: 0.8, rate: 18.0, burst: 10, velocity: Vec3::new(0.0, 1.5, 0.0), spread: 3.5, gravity: 3.0, scatter: 0.2, light: 0.9, ..NONE }
    } else if has("juggle") || has("ball") || has("orb") || has("halo") || has("lamp") || has("glowsphere") {
        // Balls of light that sit at a hand or float about the head.
        Look { size: 0.55, life: 0.5, rate: 9.0, spread: 0.3, scatter: 0.15, light: 1.2, ..NONE }
    } else if has("trail") || has("tail") || has("trace") || has("wave") {
        let small = has("small") || has("wave");
        let firework = has("firework");
        Look {
            uv: atlas::GLITTER,
            size: if small { 0.26 } else { 0.4 },
            life: if firework { 0.9 } else { 0.75 },
            rate: if small { 28.0 } else { 20.0 },
            velocity: Vec3::new(0.0, 0.3, 0.0),
            spread: if firework { 1.4 } else { 0.5 },
            gravity: if firework { 2.5 } else { -0.1 },
            scatter: 0.2,
            light: 0.7,
            ..NONE
        }
    } else if has("chest") || has("pray") || has("bow") || has("glow") || has("shh") || has("crest") || has("pointglow") {
        // A soft glow that stays where the bone is.
        Look { size: 1.1, life: 1.1, rate: 3.0, spread: 0.1, scatter: 0.1, light: 1.2, colour: [1.0, 0.9, 0.6], ..NONE }
    } else {
        return None;
    };
    // The name may ask for a colour; hearts, tears and the symbols keep their own.
    if l.additive && let Some(c) = colour_word(&n) {
        l.colour = c;
    }
    Some(l)
}

/// A picture that pops up above the head and floats.
fn symbol(uv: [f32; 4], colour: [f32; 3]) -> Look {
    Look { uv, additive: false, colour, size: 0.7, life: 1.2, rate: 2.2, velocity: Vec3::new(0.0, 1.6, 0.0), spread: 0.25, scatter: 0.2, light: 0.2, ..NONE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_families_look_like_what_they_are_called() {
        let blue = look("EmoteBlueTrailSmallFollow").unwrap();
        assert!(blue.colour[2] > blue.colour[0] && blue.rate > 0.0);
        assert!(look("EmoteRedBallSmallFollow").unwrap().colour[0] > 0.9);
        let tears = look("EmoteTearsTwo").unwrap();
        assert!(tears.uv == atlas::DOT && tears.gravity > 5.0 && tears.colour[2] > 0.9);
        assert_eq!(look("EmoteZZZYawn").unwrap().uv, atlas::SLEEP);
        assert_eq!(look("EmoteBlowKissTwo").unwrap().uv, atlas::HEART);
        assert_eq!(look("EmoteShrug2Exclaimation").unwrap().uv, atlas::EXCLAMATION);
        // A clap goes off once; a trail runs.
        let clap = look("EmoteClapTwo").unwrap();
        assert!(clap.rate == 0.0 && clap.burst > 0);
        assert!(look("ChestItemTrail").unwrap().rate > 0.0);
    }

    #[test]
    fn effects_that_are_not_an_emotes_are_left_out() {
        for name in ["Corruption", "LevelUp", "Checkpoint", "Wake", "CandleSpace", "StreamSparks", "DoomCloud", "AvatarFootSmoke", "EmoteLookAround", "Outfit", ""] {
            assert!(look(name).is_none(), "{name}");
        }
    }
}
