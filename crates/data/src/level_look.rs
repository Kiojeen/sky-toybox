//! How a Sky level is lit and what of it is shown: what the user changes about a level without
//! moving any of its pieces.

use crate::game::env::{EnvZone, Environment, environment_at};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// The light a level opens with in place of its own, by its name in `Level::env_presets`. Home's
/// own is a night that the game keeps for new accounts; the app opens it by day.
pub fn opening_light(level: &str) -> Option<&'static str> {
    (level == "CandleSpace").then_some("Golden hour 2")
}

/// Where a level's light comes from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum LevelLight {
    /// As in the game: the level's own light, blended with that of the areas around the camera.
    #[default]
    Areas,
    /// The level's own light everywhere.
    Base,
    /// The light of one of the level's areas everywhere, by its name in `Level::env_presets`.
    Area(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelLook {
    pub light: LevelLight,
    /// Degrees above the horizon; `None` keeps the light's own.
    pub sun_height: Option<f32>,
    /// Compass direction of the sun, degrees; `None` keeps the light's own.
    pub sun_direction: Option<f32>,
    /// Stops.
    pub brightness: f32,
    /// Brighten or darken the picture for what is on screen, as the game does.
    pub auto_exposure: bool,
    /// Atmosphere and fog.
    pub fog: bool,
    /// Times the light's own fog.
    pub haze: f32,
    pub terrain: bool,
    /// Grass blades and flowers.
    pub plants: bool,
    pub clouds: bool,
    pub water: bool,
    /// Events that are running, by the game's name for them.
    pub events: Vec<String>,
    /// Show everything the game keeps switched off until an event, season or quest.
    pub every_event: bool,
}

impl Default for LevelLook {
    fn default() -> Self {
        Self {
            light: LevelLight::Areas,
            sun_height: None,
            sun_direction: None,
            brightness: 0.0,
            auto_exposure: true,
            fog: true,
            haze: 1.0,
            terrain: true,
            plants: true,
            clouds: true,
            water: true,
            events: Vec::new(),
            every_event: false,
        }
    }
}

impl LevelLook {
    /// The light at `p` (level space) in a level with these environments.
    pub fn environment(&self, base: &Environment, zones: &[EnvZone], presets: &[(String, Environment)], p: Vec3) -> Environment {
        self.environment_with(&self.light, base, zones, presets, p)
    }

    /// [`Self::environment`] in level `id`, which may open with a light of its own choosing.
    pub fn environment_in(&self, id: &str, base: &Environment, zones: &[EnvZone], presets: &[(String, Environment)], p: Vec3) -> Environment {
        match opening_light(id).filter(|_| self.light == LevelLight::Areas) {
            Some(name) => self.environment_with(&LevelLight::Area(name.to_owned()), base, zones, presets, p),
            None => self.environment(base, zones, presets, p),
        }
    }

    /// [`Self::environment`] with another source of light.
    pub fn environment_with(&self, light: &LevelLight, base: &Environment, zones: &[EnvZone], presets: &[(String, Environment)], p: Vec3) -> Environment {
        let mut env = match light {
            LevelLight::Areas => environment_at(base, zones, p),
            LevelLight::Base => base.clone(),
            LevelLight::Area(name) => presets.iter().find(|(n, _)| n == name).map_or_else(|| base.clone(), |(_, e)| e.clone()),
        };
        if let Some(h) = self.sun_height {
            env.sun_elevation = h.clamp(-10.0, 90.0);
        }
        if let Some(d) = self.sun_direction {
            env.sun_azimuth = d;
        }
        env.fog_density *= self.haze.clamp(0.0, 10.0);
        env.exposure *= self.brightness.clamp(-6.0, 6.0).exp2();
        env
    }

    pub fn is_running(&self, event: &str) -> bool {
        self.events.iter().any(|e| e == event)
    }

    pub fn set_running(&mut self, event: &str, on: bool) {
        self.events.retain(|e| e != event);
        if on {
            self.events.push(event.to_owned());
        }
    }

    /// Takes the light of `other` and keeps what is shown.
    pub fn with_light_of(self, other: &Self) -> Self {
        Self {
            light: other.light.clone(),
            sun_height: other.sun_height,
            sun_direction: other.sun_direction,
            brightness: other.brightness,
            auto_exposure: other.auto_exposure,
            fog: other.fog,
            haze: other.haze,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_comes_from_where_it_is_asked_to() {
        let (base, dusk) = (Environment::default(), Environment { sun_elevation: 4.0, fog_density: 2.0, ..Environment::default() });
        let presets = vec![("Sunset 1".to_owned(), dusk.clone())];
        let at = |l: &LevelLook| l.environment(&base, &[], &presets, Vec3::ZERO);
        assert_eq!(at(&LevelLook::default()), base);
        let mut l = LevelLook { light: LevelLight::Area("Sunset 1".into()), ..Default::default() };
        assert_eq!(at(&l), dusk);
        (l.sun_height, l.haze, l.brightness) = (Some(60.0), 0.5, 1.0);
        let e = at(&l);
        assert_eq!((e.sun_elevation, e.fog_density, e.exposure), (60.0, 1.0, dusk.exposure * 2.0));
        // An area of another level: the level's own light.
        l = LevelLook { light: LevelLight::Area("Night 3".into()), ..Default::default() };
        assert_eq!(at(&l), base);
    }

    #[test]
    fn old_projects_open_with_the_games_look() {
        let l: LevelLook = serde_json::from_str("{}").unwrap();
        assert_eq!(l, LevelLook::default());
        let l: LevelLook = serde_json::from_str(r#"{"light":{"Area":"Day 2"},"fog":false}"#).unwrap();
        assert!(l.light == LevelLight::Area("Day 2".into()) && !l.fog && l.water);
    }
}
