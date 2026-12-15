//! What a captured draw looks like, in the words the app's own materials use.

use capture::{Bound, Draw, ImageInfo, Pipeline, Resource, Scene};
use data::game::level::{MaterialParams, ShaderFamily};
use glam::{Vec2, Vec4};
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
            family: family(&known.name, pipeline.blends),
            shader,
            plant: known.name.starts_with("GrassBlade") || known.name == "Flower",
            shared: ["u_viewProj", "u_viewportSize"].map(|n| about.vertex.member(n).map(|m| m.0)),
            about,
        }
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

    pub fn params(&self, scene: &Scene, draw: &Draw) -> MaterialParams {
        // Either stage may hold a constant, depending on where the shader needs it.
        let one = |n: &str| self.fragment(scene, draw, n).or_else(|| self.vertex(scene, draw, n)).and_then(|v| v.float(n));
        let three = |n: &str| self.fragment(scene, draw, n).or_else(|| self.vertex(scene, draw, n)).and_then(|v| v.vec3(n));
        let four = |n: &str| self.fragment(scene, draw, n).and_then(|v| v.floats::<4>(n)).map(Vec4::from);
        let opacity = one("u_opacity").unwrap_or(1.0).clamp(0.0, 1.0);
        MaterialParams {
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
            &["u_diffuse1Tex", "u_diffuseTex", "u_texture", "u_scrollDiffuseTex"],
            if clothes { &[] } else { &["u_diffuse2Tex"] },
            if clothes { &[] } else { &["u_normTex"] },
            &["u_lightTex"],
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
