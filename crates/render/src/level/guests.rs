//! Things that are not part of a level, such as the other people in a running game, as a scene
//! for [`LevelRenderer::set_guests`](super::LevelRenderer::set_guests).

use glam::{Mat4, Vec3, Vec4};
use std::collections::HashMap;

use data::game::install::LevelInfo;
use data::game::ktx::Upload;
use data::game::level::{Level, MaterialParams, PlacedObject, ShaderFamily, Special};
use data::game::mesh::Mesh;

use super::input::Caster;
use super::light_field::{LightField, LocalLight};
use super::load::solid;
use super::scene::{
    LightVertex, MeshData, MeshVertex, ObjectData, SceneData, TEX_BLACK, TEX_FLAT_NORMAL, TEX_WHITE, TexId, TextureData, mesh_vertices,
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
/// stands for the texture that was uploaded under this name with the guests before these. Those
/// the game has baked no light for take it from `field`, where they stand.
pub fn gather(guests: &[Guest], field: &LightField, mut texture: impl FnMut(&str) -> Option<Upload>) -> SceneData {
    let builtin = [("<white>", solid([255; 4], true)), ("<flat-normal>", solid([128, 128, 255, 255], false)), ("<black>", solid([0, 0, 0, 255], true))];
    let mut textures: Vec<TextureData> = builtin.map(|(name, upload)| TextureData { name: name.into(), upload }).into();
    const { assert!(TEX_WHITE == 0 && TEX_FLAT_NORMAL == 1 && TEX_BLACK == 2) };
    let mut known: HashMap<&str, Option<TexId>> = HashMap::new();
    let mut scene = empty();
    for g in guests.iter().filter(|g| !g.mesh.indices.is_empty() && g.family != ShaderFamily::Hidden) {
        let n = g.mesh.positions.len();
        let ids: [TexId; 4] = std::array::from_fn(|i| {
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
            light: if g.light.len() == n { g.light.to_vec() } else { open_light(g.mesh, &field.at(Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5))) },
            baked: g.light.len() == n,
            textures: [ids[0], ids[1], ids[2], ids[3], TEX_WHITE, TEX_BLACK],
            world_min: lo,
            world_max: hi,
            terrain: false,
        });
        scene.meshes.push(MeshData {
            name: String::new(),
            vertices: vertices(g),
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

/// A kid's attribute texture has coordinates of its own, where scenery has none.
fn vertices(g: &Guest) -> Vec<MeshVertex> {
    let mut out = mesh_vertices(g.mesh);
    if matches!(g.params.special, Some(Special::Kid(_))) {
        out.iter_mut().zip(&g.mesh.uv[2]).for_each(|(v, uv)| v.uv3 = uv.to_array());
    }
    out
}

/// Light for what the game has not baked any for. There is half as much from below as from above,
/// or its shape would be lost wherever the sun is not.
fn open_light(mesh: &Mesh, here: &LocalLight) -> Vec<LightVertex> {
    let of = |i: usize| {
        let up = mesh.normals.get(i).map_or(1.0, |n| n.y.clamp(-1.0, 1.0)) * 0.5 + 0.5;
        here.as_baked(0.5 + 0.5 * up)
    };
    (0..mesh.positions.len()).map(of).collect()
}

/// The shadows and the light of the kids among `guests`. All that belongs to one kid has the same
/// heart.
pub fn casters(guests: &[Guest]) -> Vec<Caster> {
    let mut kids: Vec<(Vec3, Vec3, Vec3)> = Vec::new();
    for g in guests {
        let Some(Special::Kid(dyes)) = &g.params.special else { continue };
        let heart = dyes.heart.truncate();
        if heart == Vec3::ZERO || !heart.is_finite() {
            continue;
        }
        let (lo, hi) = (g.mesh.bbox_min, g.mesh.bbox_max);
        match kids.iter_mut().find(|k| k.0.distance(heart) < 0.05) {
            Some(k) => (k.1, k.2) = (k.1.min(lo), k.2.max(hi)),
            None => kids.push((heart, lo, hi)),
        }
    }
    kids.into_iter().map(|(heart, lo, hi)| Caster::upright(heart, lo, hi)).collect()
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
        light: Default::default(),
        missing_meshes: 0,
        missing_textures: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::scene::DEFAULT_LIGHT;

    #[test]
    fn light_in_the_open_comes_from_above() {
        let m = Mesh { positions: vec![Vec3::ZERO; 3], normals: vec![Vec3::Y, Vec3::X, -Vec3::Y], ..Default::default() };
        let l = open_light(&m, &LocalLight::OPEN);
        assert_eq!(l[0], DEFAULT_LIGHT);
        assert!(l[1][0] < l[0][0] && l[2][0] < l[1][0] && l[2][3..] == DEFAULT_LIGHT[3..]);
        assert!((f32::from(l[2][0]) / 255.0).powi(2) > 0.49);
    }
    use crate::level::tests::{Eye, Rig, difference, draw_some};
    use data::game::mesh;

    /// Each effect of the running game shows, and not as a plain card.
    #[test]
    fn effects_look_like_themselves() {
        use data::game::level::{Blend, Dyes};
        let Some(rig) = Rig::new("effects_look_like_themselves") else { return };
        let level = rig.load("CandleSpace");
        let mut r = rig.renderer(&level, (1200, 500));
        let eye = Eye::spawn(&level);
        let hidden: Vec<bool> = level.objects.iter().map(|o| !level.level.objects[o.object].enabled).collect();
        let draw = |r: &mut crate::level::LevelRenderer| {
            r.restart();
            draw_some(&rig, r, &level, eye, &hidden, &[], |i| i.mode = crate::level::FrameMode::Still { samples: 1 });
            rig.capture(r)
        };
        let bare = draw(&mut r);
        let ahead = Vec3::new(-eye.yaw.sin(), 0.0, -eye.yaw.cos());
        let right = ahead.cross(Vec3::Y).normalize();
        let dyes = Dyes { first: Vec4::new(0.8, 0.3, 0.05, 1.0), ..Default::default() };
        let all = [
            (Special::Flame { outer: Vec3::new(1.0, 0.25, 0.04), inner: Vec3::new(1.0, 0.6, 0.2) }, Blend::ReadyOver),
            (Special::Beam, Blend::Add),
            (Special::Aura, Blend::Add),
            (Special::Portal { glow: 2.0, edge: 2.5, tile: [0.0; 4] }, Blend::Over),
            (Special::Trail, Blend::Add),
            (Special::Ember, Blend::Add),
            (Special::Kid(dyes), Blend::Over),
        ];
        let cards: Vec<(Mesh, MaterialParams, bool)> = all
            .iter()
            .enumerate()
            .map(|(n, (special, blend))| {
                let middle = eye.at + ahead * 6.0 + right * (n as f32 - 3.0) * 1.4;
                let at = [[-0.5f32, -0.6], [0.5, -0.6], [0.5, 0.6], [-0.5, 0.6]];
                let uv: Vec<glam::Vec2> = at.iter().map(|a| glam::Vec2::new(a[0] + 0.5, a[1] / 1.2 + 0.5)).collect();
                let (a, b) = match special {
                    Special::Flame { .. } => (uv.clone(), uv.iter().map(|u| glam::Vec2::new((u.x - 0.5) * 0.4, u.y * 2.0 - 0.18)).collect()),
                    Special::Aura | Special::Trail => (uv.iter().map(|u| *u * 2.0 - 1.0).collect(), uv.clone()),
                    _ => (uv.clone(), uv.clone()),
                };
                let kid = matches!(special, Special::Kid(_));
                let mesh = Mesh {
                    positions: at.iter().map(|a| middle + right * a[0] + Vec3::Y * a[1]).collect(),
                    normals: vec![-ahead; 4],
                    colors: vec![if kid { [250, 250, 250, 255] } else { [200, 90, 0, 160] }; 4],
                    uv: [a, b, uv.clone(), uv],
                    indices: vec![0, 1, 2, 0, 2, 3],
                    bbox_min: middle - 1.0,
                    bbox_max: middle + 1.0,
                    ..Default::default()
                };
                let params = MaterialParams { special: Some(*special), blend: (!kid).then_some(*blend), diffuse1_scale: 1.0, ..Default::default() };
                (mesh, params, kid)
            })
            .collect();
        let guests: Vec<Guest> = cards
            .iter()
            .map(|(mesh, params, kid)| Guest { shader: "X", family: if *kid { ShaderFamily::Lit } else { ShaderFamily::Glow }, params, mesh, light: &[], textures: [None; 4] })
            .collect();
        let with = |r: &mut crate::level::LevelRenderer, g: &[Guest]| {
            r.set_guests(&rig.gpu.device, &rig.gpu.queue, Some(&gather(g, &level.light, |_| None))).unwrap();
            draw(r)
        };
        if let Ok(dir) = std::env::var("TOYBOX_SHOT_DIR") {
            std::fs::write(std::path::Path::new(&dir).join("effects.rgba"), with(&mut r, &guests)).unwrap();
        }
        for (g, (special, _)) in guests.iter().zip(&all) {
            let g = Guest { shader: g.shader, family: g.family, params: g.params, mesh: g.mesh, light: g.light, textures: g.textures };
            let one = with(&mut r, &[g]);
            assert!(difference(&bare, &one).0 > 0.002, "{special:?} cannot be seen");
            // A card that shows no more than a card has one colour all over.
            let changed: Vec<&[u8; 4]> = one.as_chunks::<4>().0.iter().zip(bare.as_chunks::<4>().0).filter(|(a, b)| a != b).map(|(a, _)| a).collect();
            let tones: std::collections::HashSet<[u8; 3]> = changed.iter().map(|c| [c[0] >> 3, c[1] >> 3, c[2] >> 3]).collect();
            assert!(tones.len() > 12 || matches!(special, Special::Kid(_)), "{special:?} is a plain card");
        }
    }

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
                Guest { shader: &p.shader, family: p.family, params: &p.params, mesh, light: &o.light, textures: std::array::from_fn(|k| name(o.textures[k])) }
            })
            .collect();
        let texture = |name: &str| super::super::scene::load_texture(rig.install.image_path(name)?, rig.packed).ok();
        let (device, queue) = (&rig.gpu.device, &rig.gpu.queue);
        r.set_guests(device, queue, Some(&gather(&guests, &level.light, texture))).unwrap();
        let back = shot(&mut r, &hidden);
        let (missing, _, _) = difference(&whole, &without);
        let (mean, _, off) = difference(&whole, &back);
        assert!(missing > 1.0, "the objects taken out are in the picture: {missing}");
        assert!(mean < 0.3 && off < 0.01, "mean {mean}, off {off}, without them {missing}");

        // The same again, without sending the textures a second time.
        let held = |_: &str| Some(Upload { width: 1, height: 1, format: wgpu::TextureFormat::Rgba8Unorm, levels: Vec::new() });
        r.set_guests(device, queue, Some(&gather(&guests, &level.light, held))).unwrap();
        assert!(difference(&back, &shot(&mut r, &hidden)).0 < 0.05);

        // Guests need no level around them.
        r.clear_scene();
        let alone = shot(&mut r, &hidden);
        r.set_guests(device, queue, None).unwrap();
        assert!(difference(&alone, &shot(&mut r, &hidden)).0 > 1.0);
    }
}
