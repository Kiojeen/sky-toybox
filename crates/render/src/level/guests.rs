//! Things that are not part of a level, such as the other people in a running game, as a scene
//! for [`LevelRenderer::set_guests`](super::LevelRenderer::set_guests).

use glam::{Mat4, Vec3, Vec4};
use std::collections::HashMap;

use data::game::install::LevelInfo;
use data::game::ktx::Upload;
use data::game::level::{Level, MaterialParams, PlacedObject, ShaderFamily};
use data::game::mesh::Mesh;

use super::load::solid;
use super::scene::{
    DEFAULT_LIGHT, LightVertex, MeshData, ObjectData, SceneData, TEX_BLACK, TEX_FLAT_NORMAL, TEX_WHITE, TexId, TextureData, mesh_vertices,
};

pub struct Guest<'a> {
    /// The game's name for the shader.
    pub shader: &'a str,
    pub family: ShaderFamily,
    pub params: &'a MaterialParams,
    /// In the level's space.
    pub mesh: &'a Mesh,
    /// One per vertex, or none.
    pub light: &'a [LightVertex],
    /// Two colours, surface, light.
    pub textures: [Option<&'a str>; 4],
}

/// For exports: the colour and opacity such a thing is drawn with, and the family it is drawn
/// with.
pub fn look(shader: &str, family: ShaderFamily, params: &MaterialParams) -> (Vec4, ShaderFamily) {
    let (tint, _, family) = super::object_look(&placed(shader, family, params));
    (tint, family)
}

fn placed(shader: &str, family: ShaderFamily, params: &MaterialParams) -> PlacedObject {
    PlacedObject {
        guid: 0,
        mesh: String::new(),
        shader: shader.to_owned(),
        family,
        transform: Mat4::IDENTITY,
        params: params.clone(),
        enabled: true,
        is_cloud: false,
        terrain_material: None,
        beamo: false,
    }
}

/// Puts guests together. `texture` is asked once for every name; an answer without levels
/// stands for the texture that was uploaded under this name with the guests before these.
pub fn gather(guests: &[Guest], mut texture: impl FnMut(&str) -> Option<Upload>) -> SceneData {
    let builtin = [("<white>", solid([255; 4], true)), ("<flat-normal>", solid([128, 128, 255, 255], false)), ("<black>", solid([0, 0, 0, 255], true))];
    let mut textures: Vec<TextureData> = builtin.map(|(name, upload)| TextureData { name: name.into(), upload }).into();
    const { assert!(TEX_WHITE == 0 && TEX_FLAT_NORMAL == 1 && TEX_BLACK == 2) };
    let mut known: HashMap<&str, Option<TexId>> = HashMap::new();
    let mut scene = empty();
    for g in guests.iter().filter(|g| !g.mesh.indices.is_empty() && g.family != ShaderFamily::Hidden) {
        let n = g.mesh.positions.len();
        let ids = std::array::from_fn(|i| {
            let found = g.textures[i].and_then(|name| {
                *known.entry(name).or_insert_with(|| {
                    textures.push(TextureData { name: name.to_owned(), upload: texture(name)? });
                    Some(textures.len() - 1)
                })
            });
            found.unwrap_or([TEX_WHITE, TEX_WHITE, TEX_FLAT_NORMAL, TEX_WHITE][i])
        });
        let (lo, hi) = (g.mesh.bbox_min, g.mesh.bbox_max);
        scene.objects.push(ObjectData {
            object: scene.level.objects.len(),
            mesh: scene.meshes.len(),
            light: if g.light.len() == n { g.light.to_vec() } else { open_light(g.mesh) },
            baked: g.light.len() == n,
            textures: ids,
            world_min: lo,
            world_max: hi,
            terrain: false,
        });
        scene.meshes.push(MeshData {
            name: String::new(),
            vertices: mesh_vertices(g.mesh),
            indices: g.mesh.indices.clone(),
            light_remap: Vec::new(),
            bbox_min: lo,
            bbox_max: hi,
        });
        scene.level.objects.push(placed(g.shader, g.family, g.params));
        scene.bounds_min = scene.bounds_min.min(lo);
        scene.bounds_max = scene.bounds_max.max(hi);
    }
    scene.textures = textures;
    scene
}

/// Light for what the game has not baked any for. It stands in the open, and the sky gives it
/// half as much from below as from above, or its shape would be lost wherever the sun is not.
fn open_light(mesh: &Mesh) -> Vec<LightVertex> {
    let of = |i: usize| {
        let up = mesh.normals.get(i).map_or(1.0, |n| n.y.clamp(-1.0, 1.0)) * 0.5 + 0.5;
        // Stored as a square root, and divided by the fourth number.
        let sky = ((0.5 + 0.5 * up).sqrt() * 255.0) as u8;
        let mut l = DEFAULT_LIGHT;
        l[..3].fill(sky);
        l
    };
    (0..mesh.positions.len()).map(of).collect()
}

fn empty() -> SceneData {
    let nowhere = LevelInfo { id: String::new(), title: String::new(), realm: "", dir: Default::default() };
    SceneData {
        level: Level::from_objects(nowhere, &[]),
        terrain: None,
        meshes: Vec::new(),
        objects: Vec::new(),
        textures: Vec::new(),
        plants: None,
        clouds: None,
        ocean_normal: TEX_FLAT_NORMAL,
        bounds_min: Vec3::MAX,
        bounds_max: Vec3::MIN,
        missing_meshes: 0,
        missing_textures: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_in_the_open_comes_from_above() {
        let m = Mesh { positions: vec![Vec3::ZERO; 3], normals: vec![Vec3::Y, Vec3::X, -Vec3::Y], ..Default::default() };
        let l = open_light(&m);
        assert_eq!(l[0], DEFAULT_LIGHT);
        assert!(l[1][0] < l[0][0] && l[2][0] < l[1][0] && l[2][3..] == DEFAULT_LIGHT[3..]);
        assert!((f32::from(l[2][0]) / 255.0).powi(2) > 0.49);
    }
    use crate::level::tests::{Eye, Rig, difference, draw_some};
    use data::game::mesh;

    /// Objects of a level taken out of it and drawn as guests look as they did.
    #[test]
    fn a_guest_looks_like_the_object_it_was() {
        let Some(rig) = Rig::new("a_guest_looks_like_the_object_it_was") else { return };
        let level = rig.load("CandleSpace");
        let size = (960, 540);
        let mut r = rig.renderer(&level, size);
        let eye = Eye::spawn(&level);
        let shot = |r: &mut crate::level::LevelRenderer, hidden: &[bool]| {
            r.restart();
            draw_some(&rig, r, &level, eye, hidden, &[], |i| i.mode = crate::level::FrameMode::Still { samples: 1 });
            rig.capture(r)
        };
        let mut hidden: Vec<bool> = level.objects.iter().map(|o| !level.level.objects[o.object].enabled).collect();
        let whole = shot(&mut r, &hidden);

        let mut taken = Vec::new();
        for (i, o) in level.objects.iter().enumerate().filter(|(i, o)| !hidden[*i] && !o.terrain).take(400) {
            let placed = &level.level.objects[o.object];
            let Some(Ok(mut m)) = rig.install.mesh_path(&placed.mesh).map(mesh::load) else { continue };
            let turn = glam::Mat3::from_mat4(placed.transform).inverse().transpose();
            m.positions.iter_mut().for_each(|p| *p = placed.transform.transform_point3(*p));
            m.normals.iter_mut().for_each(|n| *n = (turn * *n).normalize_or_zero());
            (m.bbox_min, m.bbox_max) = (o.world_min, o.world_max);
            taken.push((i, m));
        }
        assert!(taken.len() > 50, "{}", taken.len());
        for (i, _) in &taken {
            hidden[*i] = true;
        }
        let without = shot(&mut r, &hidden);
        let guests: Vec<Guest> = taken
            .iter()
            .map(|(i, mesh)| {
                let o = &level.objects[*i];
                let p = &level.level.objects[o.object];
                let name = |t: TexId| (t > TEX_BLACK).then(|| level.textures[t].name.as_str());
                Guest { shader: &p.shader, family: p.family, params: &p.params, mesh, light: &o.light, textures: o.textures.map(name) }
            })
            .collect();
        let texture = |name: &str| super::super::scene::load_texture(rig.install.image_path(name)?, rig.bc).ok();
        let (device, queue) = (&rig.gpu.device, &rig.gpu.queue);
        r.set_guests(device, queue, Some(&gather(&guests, texture))).unwrap();
        let back = shot(&mut r, &hidden);
        let (missing, _, _) = difference(&whole, &without);
        let (mean, _, off) = difference(&whole, &back);
        assert!(missing > 1.0, "the objects taken out are in the picture: {missing}");
        assert!(mean < 0.3 && off < 0.01, "mean {mean}, off {off}, without them {missing}");

        // The same again, without sending the textures a second time.
        let held = |_: &str| Some(Upload { width: 1, height: 1, format: wgpu::TextureFormat::Rgba8Unorm, levels: Vec::new() });
        r.set_guests(device, queue, Some(&gather(&guests, held))).unwrap();
        assert!(difference(&back, &shot(&mut r, &hidden)).0 < 0.05);

        // Guests need no level around them.
        r.clear_scene();
        let alone = shot(&mut r, &hidden);
        r.set_guests(device, queue, None).unwrap();
        assert!(difference(&alone, &shot(&mut r, &hidden)).0 > 1.0);
    }
}
