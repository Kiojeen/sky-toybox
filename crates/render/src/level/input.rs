//! What a host asks of a frame.

use glam::{Mat4, Vec3, Vec4};
use data::game::env::{CheapFog, Derived};

/// How a frame relates to the ones before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameMode {
    /// A view that keeps moving: anti-aliasing, water reflections and exposure build on the
    /// frames before this one.
    #[default]
    Live,
    /// A picture that depends on nothing but its input, for captures and films: nothing is taken
    /// from earlier frames except the held exposure when [`FrameInput::auto_exposure`] is off.
    /// The scene is drawn `samples` times at sub-pixel offsets and averaged (1 = no
    /// anti-aliasing; the cost grows with it), after one more pass where water needs
    /// something to reflect. With `auto_exposure` the picture is exposed for itself at once.
    Still { samples: u32 },
}

/// Balls that stand for one who casts a shadow (`BALLS_EACH` in `common.wgsl`).
pub const BALLS_EACH: usize = 12;

/// Somebody who is drawn over the level and casts a shadow on it: a middle and a radius for all of
/// them, and the balls they are made of, in the level's metres. A ball of radius 0 is none.
/// The second is at the heart, whose light the ground around shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caster {
    pub around: Vec4,
    pub balls: [Vec4; BALLS_EACH],
}

impl Caster {
    /// Where the heart is, and 1 if there is one.
    pub fn heart(&self) -> Vec4 {
        let ball = self.balls[1];
        if ball.w > 0.0 { ball.truncate().extend(1.0) } else { Vec4::ZERO }
    }

    /// Somebody of whom only the heart and the box around them are known, upright.
    pub fn upright(heart: Vec3, lo: Vec3, hi: Vec3) -> Self {
        let tall = (hi.y - lo.y).clamp(0.1, 4.0);
        let thick = 0.16 * tall;
        let mut balls = [Vec4::ZERO; BALLS_EACH];
        balls[1] = heart.extend(thick);
        for (ball, (up, part)) in balls[2..].iter_mut().zip([(0.88, 1.0), (0.1, 0.6), (0.27, 0.6), (0.45, 0.9)]) {
            *ball = heart.with_y(lo.y + up * tall).extend(part * thick);
        }
        Self { around: heart.with_y(lo.y + 0.5 * tall).extend(0.75 * tall), balls }
    }
}

/// What the viewer wants drawn this frame.
pub struct FrameInput<'a> {
    pub view: Mat4,
    /// Reverse-Z with an infinite far plane.
    pub proj: Mat4,
    pub eye: Vec3,
    pub env: &'a Derived,
    pub atmosphere_density: f32,
    /// EnvNode `sunSize` and `sunInt` (`u_sunSizeIntMoonPhase.xy`).
    pub sun_size: f32,
    pub sun_intensity: f32,
    pub fog_density: f32,
    pub fog_height: f32,
    /// Seconds. Everything that moves by itself (water, clouds, scrolling cards) follows this
    /// alone.
    pub time: f32,
    /// Seconds since the previous frame, for exposure adaptation. Ignored by stills.
    pub dt: f32,
    pub mode: FrameMode,
    /// Keep adapting exposure to the picture; false holds the current value (the first frame
    /// after an upload always measures).
    pub auto_exposure: bool,
    /// Live frames take a new measurement whole instead of adapting to it over time, as stills
    /// do: for films, whose frames depend on the film alone.
    pub exposure_at_once: bool,
    /// Temporal anti-aliasing of live frames: jitter the projection each frame and blend with
    /// the reprojected history (the game does the same). Stills use their `samples` instead.
    pub taa: bool,
    /// Reflect what is on screen in clear water, not only the sky, and let bright things bloom
    /// over their neighbours. Turn it off for a picture drawn in tiles: each tile only knows its
    /// own part of the screen.
    pub screen_reflections: bool,
    /// `undulationScale` of the environment: cloud surface wobble, metres.
    pub undulation: f32,
    /// Linear exposure multiplier (level exposure x user EV).
    pub exposure: f32,
    /// How much of the picture the bloom takes over, and how much it adds on top
    /// (`bloomIntensity`, `bloomOverbright`).
    pub bloom: f32,
    pub bloom_over: f32,
    /// The air that stands in for the scattering one where it is enabled.
    pub cheap_fog: CheapFog,
    pub fog: bool,
    pub show_disabled: bool,
    pub show_clouds: bool,
    pub show_water: bool,
    pub show_terrain: bool,
    /// Grass blades and flowers (they need the terrain too).
    pub show_plants: bool,
    /// Per scene object ([`SceneData::objects`](super::scene::SceneData::objects)): hidden by
    /// the user.
    pub hidden: &'a [bool],
    /// Per terrain layer ([`TerrainData::layers`](super::scene::TerrainData::layers)): hidden by
    /// the user; one more entry after the layers stands for the clouds. Shorter (or empty) means
    /// the rest are shown. Scenery drawn with a terrain material follows `hidden`.
    pub hidden_layers: &'a [bool],
    /// Those who cast a shadow on the level. Only the nearest few count.
    pub casters: &'a [Caster],
    /// Scene objects to highlight.
    pub selected: &'a [usize],
}
