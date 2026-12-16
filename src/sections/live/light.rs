//! The light to draw the game's world in: the level's own where the user is, changed as the
//! game has changed it.
//!
//! The game says what light it has where its own camera is. The level says what light belongs
//! there and what belongs where the user flies. The step from the level's to the game's, a
//! later sun, a storm, is taken along to the user's place.

use data::game::env::{CheapFog, Derived, Environment, environment_at};
use data::game::level::Level;
use glam::{Quat, Vec3};
use live::world::Frame;

pub struct Lamp {
    pub derived: Derived,
    pub atmosphere_density: f32,
    pub sun_size: f32,
    pub sun_intensity: f32,
    pub fog_density: f32,
    pub fog_height: f32,
    pub undulation: f32,
    pub exposure: f32,
    pub bloom: f32,
    pub bloom_over: f32,
    pub cheap_fog: CheapFog,
}

impl Lamp {
    fn of(e: &Environment, height: f32) -> Self {
        Self {
            derived: e.derived_at(height),
            atmosphere_density: e.atmosphere_density,
            sun_size: e.sun_size,
            sun_intensity: e.sun_intensity,
            fog_density: e.fog_density_uniform(),
            fog_height: e.fog_height,
            undulation: e.undulation_scale,
            exposure: e.exposure,
            bloom: e.bloom,
            bloom_over: e.bloom_over,
            cheap_fog: e.cheap_fog,
        }
    }

    /// The level's light at `p`.
    pub fn at(level: &Level, p: Vec3) -> Self {
        Self::of(&environment_at(&level.env, &level.env_zones, p), p.y)
    }

    /// The same as the game has it in `frame`.
    pub fn now(level: &Level, p: Vec3, frame: &Frame) -> Self {
        let mut here = Self::at(level, p);
        let Some(game) = &frame.light else { return here };
        let there = Self::at(level, frame.camera.eye);
        let (d, t, g) = (&mut here.derived, &there.derived, &game.derived);
        d.to_sun = (Quat::from_rotation_arc(t.to_sun.normalize_or(Vec3::Y), g.to_sun.normalize_or(Vec3::Y)) * d.to_sun).normalize_or(Vec3::Y);
        for (here, there, game) in [
            (&mut d.sun_color, t.sun_color, g.sun_color),
            (&mut d.sky_color, t.sky_color, g.sky_color),
            (&mut d.skybox_color, t.skybox_color, g.skybox_color),
            (&mut d.atmosphere_sun, t.atmosphere_sun, g.atmosphere_sun),
            (&mut d.point_light, t.point_light, g.point_light),
        ] {
            *here = Vec3::from_array(std::array::from_fn(|i| carry(here[i], there[i], game[i])));
        }
        d.atmosphere_sample = carry(d.atmosphere_sample, t.atmosphere_sample, g.atmosphere_sample);
        d.surroundings = carry(d.surroundings, t.surroundings, g.surroundings);
        d.moon = g.moon;
        d.night = g.night;
        here.atmosphere_density = carry(here.atmosphere_density, there.atmosphere_density, game.atmosphere_density);
        here.sun_size = carry(here.sun_size, there.sun_size, game.sun_size);
        here.sun_intensity = carry(here.sun_intensity, there.sun_intensity, game.sun_intensity);
        here.fog_density = carry(here.fog_density, there.fog_density, game.fog_density);
        here.fog_height = carry(here.fog_height, there.fog_height, game.fog_height);
        here
    }
}

/// `here` changed by as much as `there` differs from what the game has there.
fn carry(here: f32, there: f32, game: f32) -> f32 {
    // Where both are alike, which is most of a level, the game has the last word.
    if (here - there).abs() <= 1e-3 * there.abs() {
        game
    } else if there.abs() < 1e-3 {
        (here + game - there).max(0.0)
    } else {
        here * (game / there).clamp(0.1, 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_change_is_taken_along() {
        // The same place: exactly what the game has.
        assert_eq!(carry(2.0, 2.0, 0.0), 0.0);
        assert_eq!(carry(0.0, 0.0, 3.0), 3.0);
        // Elsewhere: changed by as much.
        assert_eq!(carry(4.0, 2.0, 1.0), 2.0);
        // Never out of all proportion.
        assert_eq!(carry(4.0, 0.01, 50.0), 40.0);
        assert_eq!(carry(1.0, 0.0, 0.5), 1.5);
    }
}
