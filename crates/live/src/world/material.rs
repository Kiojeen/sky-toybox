//! What a captured draw looks like, in the words the app's own materials use.

use capture::{Bound, Draw, ImageInfo, Pipeline, Resource, Scene};
use data::game::level::{Blend, Dyes, MaterialParams, ShaderFamily, Special};
use data::game::mesh::Mesh;
use glam::{Vec2, Vec3, Vec4};
use std::sync::Arc;

use super::eye::Values;
use crate::shaders::{Known, Reflection, Role, Stage};
use crate::spirv::Shader;

/// Descriptor sets of the two stages.
const VERTEX_SET: u8 = 0;
const FRAGMENT_SET: u8 = 1;

/// A pair of shaders, read once.
pub struct Kind {
    pub name: Arc<str>,
    pub role: Role,
    pub about: Reflection,
    pub family: ShaderFamily,
    /// `None` when it cannot be run, or when textures say where its vertices go.
    pub shader: Option<Shader>,
    /// What the app's own scenery has already: grass and flowers.
    pub plant: bool,
    /// Ground drawn over the foot of an object, to hide the seam. The app's ground has no seams.
    pub skirt: bool,
    pub effect: Option<Effect>,
    pub blend: Option<Blend>,
    /// It blends in a way the app has nothing like, such as darkening.
    odd: bool,
    /// The block every draw of a frame shares, and the one of each pass.
    pub shared: [Option<u32>; 2],
}

/// Vertex textures that hold positions.
const PLACING: &[&str] = &["u_vatMap", "u_railCPTex", "u_railUpTex", "u_waterSim", "u_waterSimNorm", "u_cloudDist", "u_cloudSparse"];

/// Constants that change all the time without moving anything.
const RESTLESS: &[&str] = &["u_frameCountMod", "u_heartGlow", "u_lumGlowAdapt", "u_energyCap"];

impl Kind {
    pub fn new(known: &Known, pipeline: &Pipeline) -> Self {
        let about = known.reflection().unwrap_or_default();
        let placed = about.vertex.textures.iter().any(|t| PLACING.contains(&t.name.as_str()));
        let shader = known.code().and_then(|c| Shader::new(&c, &pipeline.constants)).ok().filter(|s| !(placed && s.samples()));
        Self {
            name: known.name.as_str().into(),
            role: known.role,
            family: if Effect::of(&known.name).is_some_and(|e| e != Effect::Kid) { ShaderFamily::Glow } else { family(&known.name, pipeline.blends) },
            shader,
            skirt: known.name.ends_with("Skirt") || known.name.ends_with("ShMeshDecal"),
            effect: Effect::of(&known.name),
            blend: pipeline.blends.then(|| blend(pipeline.factors)).flatten(),
            odd: pipeline.blends && blend(pipeline.factors).is_none(),
            plant: known.name.starts_with("GrassBlade") || known.name == "Flower",
            shared: ["u_viewProj", "u_viewportSize"].map(|n| about.vertex.member(n).map(|m| m.0)),
            about,
        }
    }
}

/// What the app draws in its own way instead of with a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Kid,
    Beam,
    Flame,
    Aura,
    Portal,
    Trail,
    Ember,
}

impl Effect {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "Beacon" => Self::Beam,
            "Flame" | "DancingFlame" => Self::Flame,
            "CandleAura" | "HeartAura" | "StarAura" => Self::Aura,
            "Portal" | "PortalGeo" => Self::Portal,
            "Tail" | "Trail" => Self::Trail,
            n if n.starts_with("InstancedSpritesEmber") => Self::Ember,
            n if n.starts_with("Avatar") && !n.starts_with("AvatarDiamond") && n != "AvatarWireframe" => Self::Kid,
            _ => return None,
        })
    }
}

/// From the two `VkBlendFactor`s.
fn blend([from, to]: [u8; 2]) -> Option<Blend> {
    const ONE: u8 = 1;
    const ALPHA: u8 = 6;
    const REST: u8 = 7;
    match (from, to) {
        (ALPHA, REST) => Some(Blend::Over),
        (ONE, REST) => Some(Blend::ReadyOver),
        (ALPHA, ONE) => Some(Blend::Add),
        (ONE, ONE) => Some(Blend::ReadyAdd),
        _ => None,
    }
}

/// The app's way of drawing that comes closest. Whether it blends is known, so the name only
/// says the rest.
fn family(name: &str, blends: bool) -> ShaderFamily {
    use ShaderFamily as F;
    let unlit = name.starts_with("Unlit") || name.contains("Flame") || name.contains("Ember") || name.contains("Aura") || name == "Anni4Light";
    match (F::from_shader(name), blends) {
        (F::Hidden, _) => F::Hidden,
        (F::Glow, true) => F::Glow,
        _ if blends && unlit => F::Glow,
        (F::Spirit, true) => F::Spirit,
        (_, true) => F::Translucent,
        (F::Cutout, false) => F::Cutout,
        _ if unlit => F::Unlit,
        _ => F::Lit,
    }
}

/// The bytes of a constant block of a draw, as far as they came along.
pub fn block<'a>(scene: &'a Scene, draw: &Draw, set: u8, binding: u32) -> Option<&'a [u8]> {
    let found = draw.bound.iter().find(|b| b.set == set && u32::from(b.binding) == binding && b.element == 0)?;
    let Resource::Slice(s) = found.what else { return None };
    let b = &scene.blocks.get(s.block? as usize)?.0;
    (!b.is_empty()).then_some(b.as_slice())
}

/// The block that holds the member `name`.
fn values<'a>(scene: &'a Scene, draw: &Draw, stage: &'a Stage, set: u8, name: &str) -> Option<Values<'a>> {
    let (binding, _) = stage.member(name)?;
    Some(Values { stage, binding, bytes: block(scene, draw, set, binding)? })
}

impl Kind {
    pub fn vertex<'a>(&'a self, scene: &'a Scene, draw: &Draw, name: &str) -> Option<Values<'a>> {
        values(scene, draw, &self.about.vertex, VERTEX_SET, name)
    }

    fn fragment<'a>(&'a self, scene: &'a Scene, draw: &Draw, name: &str) -> Option<Values<'a>> {
        values(scene, draw, &self.about.fragment, FRAGMENT_SET, name)
    }

    /// Whether there is something to show. A blended thing whose picture is not known would be a
    /// white square.
    pub fn shows(&self, picture: bool) -> bool {
        match self.effect {
            Some(Effect::Portal | Effect::Ember) => picture,
            Some(_) => true,
            None => !self.odd && (picture || !matches!(self.family, ShaderFamily::Glow | ShaderFamily::Translucent)),
        }
    }

    /// What the effect needs beside its vertices.
    fn special(&self, scene: &Scene, draw: &Draw, mesh: &Mesh, pictures: [bool; 4]) -> Option<Special> {
        let get = |n: &str| self.fragment(scene, draw, n).or_else(|| self.vertex(scene, draw, n));
        let one = |n: &str, other: f32| get(n).and_then(|v| v.float(n)).unwrap_or(other);
        let three = |n: &str| get(n).and_then(|v| v.vec3(n)).unwrap_or(Vec3::ZERO);
        Some(match self.effect? {
            Effect::Kid => {
                let there = |yes: bool, n: &str| if yes { one(n, 0.0).clamp(0.0, 1.0) } else { 0.0 };
                let heart = three("u_desaturateCenterPos");
                Special::Kid(Dyes {
                    first: three("u_outfitColor").max(Vec3::ZERO).extend(there(pictures[1], "u_primaryDyeApply")),
                    second: three("u_patternColor").max(Vec3::ZERO).extend(there(pictures[1], "u_secondaryDyeApply")),
                    shine: if pictures[1] { Vec2::new(one("u_primaryDyeHighlight", 0.0), one("u_secondaryDyeHighlight", 0.0)) } else { Vec2::ZERO },
                    grey: one("u_desaturateAmount", 0.0),
                    emission: one("u_emissionScale", 0.0).clamp(0.0, 100.0),
                    heart: heart.extend(if heart == Vec3::ZERO { 0.0 } else { one("u_heartGlow", 0.0).clamp(0.0, 1000.0) }),
                    attributes: pictures[3],
                })
            }
            Effect::Beam => Special::Beam,
            Effect::Flame => {
                // Two colours for each kind of flame; the vertices say which kind.
                let kind = mesh.colors.first().map_or(0, |c| usize::from(c[2]));
                let colour = |i: usize| get("u_flameColors").and_then(|v| v.element("u_flameColors", i));
                Special::Flame { outer: colour(kind * 2 + 1).unwrap_or(Vec3::new(1.0, 0.25, 0.04)), inner: colour(kind * 2).unwrap_or(Vec3::new(1.0, 0.6, 0.2)) }
            }
            Effect::Aura => Special::Aura,
            Effect::Portal => Special::Portal { glow: (three("u_colorCorrection").max_element().max(0.05) * one("u_glowIntensity", 1.0) * one("u_lumScale", 1.0)).clamp(0.05, 50.0), edge: (25.0 * one("u_HightlightStrength", 0.1)).clamp(0.0, 100.0), tile: [0.0; 4] },
            Effect::Trail => Special::Trail,
            Effect::Ember => Special::Ember,
        })
    }

    pub fn params(&self, scene: &Scene, draw: &Draw, mesh: &Mesh, pictures: [bool; 4]) -> MaterialParams {
        // Either stage may hold a constant, depending on where the shader needs it.
        let one = |n: &str| self.fragment(scene, draw, n).or_else(|| self.vertex(scene, draw, n)).and_then(|v| v.float(n));
        let three = |n: &str| self.fragment(scene, draw, n).or_else(|| self.vertex(scene, draw, n)).and_then(|v| v.vec3(n));
        let four = |n: &str| self.fragment(scene, draw, n).or_else(|| self.vertex(scene, draw, n)).and_then(|v| v.floats::<4>(n)).map(Vec4::from);
        let opacity = one("u_opacity").unwrap_or(1.0).clamp(0.0, 1.0);
        MaterialParams {
            special: self.special(scene, draw, mesh, pictures),
            blend: self.blend,
            diffuse1_scale: one("u_diffuse1TexScale").unwrap_or(1.0),
            normal_scale: one("u_normTexScale").unwrap_or(1.0),
            diffuse2_offset: self.fragment(scene, draw, "u_diffuse2TexOffset").and_then(|v| v.floats::<2>("u_diffuse2TexOffset")).map_or(Vec2::ZERO, Vec2::from),
            color: four("u_color").or_else(|| (opacity < 1.0).then(|| Vec4::new(1.0, 1.0, 1.0, opacity))),
            diffuse_color: three("u_diffuseColor").map(|c| c.extend(1.0)),
            alpha_fade: one("u_alphaFade").unwrap_or(0.0).clamp(0.0, 1.0),
            scatter: one("u_scatter").unwrap_or(0.0).clamp(-1.0, 1.0),
            self_lit: four("u_selfLit").map_or(glam::Vec3::ZERO, |v| v.truncate().max(glam::Vec3::ZERO)),
            ..Default::default()
        }
    }

    /// The textures the app's materials have a place for: two colours, surface, light.
    pub fn images(&self, scene: &Scene, draw: &Draw) -> [Option<ImageInfo>; 4] {
        // Clothes use their second texture to say where the dyes go, and their surface texture
        // holds other things than scenery's.
        let clothes = self.name.starts_with("Avatar") || self.name.contains("SkyKid");
        let names: [&[&str]; 4] = [
            &["u_diffuse1Tex", "u_diffuseTex", "u_texture", "u_portalTex", "u_scrollDiffuseTex"],
            if clothes && self.effect.is_none() { &[] } else { &["u_diffuse2Tex"] },
            if clothes { &[] } else { &["u_normTex"] },
            if self.effect == Some(Effect::Kid) { &["u_attribTex"] } else { &["u_lightTex"] },
        ];
        names.map(|names| {
            let binding = names.iter().find_map(|n| self.about.fragment.textures.iter().find(|t| t.name == *n))?.binding;
            let here = |b: &&Bound| b.set == FRAGMENT_SET && u32::from(b.binding) == binding && b.element == 0;
            match draw.bound.iter().find(here)?.what {
                Resource::Image(i) => scene.images.get(i as usize).copied(),
                Resource::Slice(_) => None,
            }
        })
    }

    /// The bytes of a vertex constant block that decide where vertices go.
    pub fn steady<'a>(&self, binding: u32, bytes: &'a [u8]) -> Vec<&'a [u8]> {
        let Some((_, members)) = self.about.vertex.blocks.iter().find(|b| b.0 == binding) else { return vec![bytes] };
        let mut skip: Vec<(usize, usize)> =
            members.iter().filter(|m| RESTLESS.contains(&m.name.as_str())).map(|m| (m.offset as usize, m.offset as usize + (m.floats.max(1) * 4) as usize)).collect();
        skip.sort_unstable();
        let mut out = Vec::new();
        let mut at = 0;
        for (from, to) in skip {
            out.push(bytes.get(at..from.min(bytes.len())).unwrap_or_default());
            at = to;
        }
        out.push(bytes.get(at..).unwrap_or_default());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_blends_is_drawn_blended() {
        use ShaderFamily as F;
        for (name, blends, want) in [
            ("MeshSh", false, F::Lit),
            ("LitAlphaTest", false, F::Cutout),
            ("UnlitColor", false, F::Unlit),
            ("UnlitAlpha", true, F::Glow),
            ("LitAlphaColor", true, F::Translucent),
            ("AvatarGlass", true, F::Translucent),
            ("AvatarHair", false, F::Lit),
            ("SpiritBody", false, F::Lit),
            ("SpiritBodyAlpha", true, F::Spirit),
            ("InstancedSpritesEmber", true, F::Glow),
            ("PortalGeo", true, F::Hidden),
        ] {
            assert_eq!(family(name, blends), want, "{name}");
        }
    }
}
