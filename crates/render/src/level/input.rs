//! What a host asks of a frame.

use glam::{Mat4, Vec3};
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
    /// Scene objects to highlight.
    pub selected: &'a [usize],
}
