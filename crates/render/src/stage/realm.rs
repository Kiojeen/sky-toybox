//! The light, air, ground and water of a loaded level, for an exported scene: what
//! [`exchange::realm`] holds. The level is read again on a worker, since the stage keeps only
//! what the graphics card needs.

use crate::level::object_look;
use crate::level::scene::{self, ObjectData, SceneData, TerrainData, TerrainLayer};
use glam::{Mat4, Vec2, Vec3, Vec4};
use data::game::env::Derived;
use data::game::install::{GameInstall, LevelInfo};
use data::game::level::ShaderFamily;
use data::game::terrain::{self, TerrainKind};
use data::game::{Progress, baked, ktx};
use data::level_look::LevelLook;
use data::scene::{LevelPiece, level_to_studio};
use exchange::realm::{ExportRealm, LevelSurface};
use exchange::scene::{ExportMesh, ExportSceneData};
use data::srgb::{linear_to_srgb, srgb_to_linear};
use exchange::{ExportAlpha, ExportSurface};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Half the side of the open ocean (level units).
const OCEAN_HALF: f32 = 5000.0;
/// Distance between layers of ground that share triangles (scene units), so they never flicker.
const LAYER_LIFT: f32 = 0.03;
/// Weight from which a layer hides the ones below it for good.
const FULL_WEIGHT: f32 = 0.75;
/// Objects fainter than this are left out: the game fades light shafts and the like in as it
/// is played.
const FAINT: f32 = 0.004;

/// Which realm is on stage, as the app knows it.
#[derive(Clone)]
pub struct LevelSource {
    pub install: Arc<GameInstall>,
    pub info: LevelInfo,
    /// The world point at the studio's origin.
    pub origin: [f32; 3],
    /// The light it was given.
    pub look: LevelLook,
    /// The light rig's exposure.
    pub exposure: f32,
    /// The average luminance the picture on stage is exposed for
    /// (`LevelLayer::adapted_luminance`).
    pub luminance: f32,
}

/// Gives the level pieces of `out` the realm's own textures and light. `blend` is for the .blend,
/// which draws them with the app's shaders: it gets the pools and the ocean (elsewhere they would
/// be a 10 km dark sheet) and ground that fades from one material into the next.
/// Reads the level again: run it on a worker.
pub fn light_level(out: &mut ExportSceneData, src: &LevelSource, blend: bool, progress: &Progress) -> anyhow::Result<()> {
    // Textures are decoded below, only the ones needed: this leaves them as they are in the files.
    let data = scene::load(&src.install, &src.info, data::game::ktx::Packed::ALL, progress)?;
    progress.set_stage("Baking the level's light", 0);
    light_from(out, &data, src, blend);
    Ok(())
}

fn light_from(out: &mut ExportSceneData, data: &SceneData, src: &LevelSource, blend: bool) {
    let to_level = level_to_studio(Vec3::from(src.origin)).inverse();
    let eye = to_level.transform_point3(Vec3::from(out.camera_eye));
    let areas = data::game::events::areas(&data.level.env_zones, &data.level.events, |e| src.look.is_running(e));
    let env = src.look.environment_in(&data.level.info.id, &data.level.env, &areas, &data.level.env_presets, eye);
    let d = env.derived();
    let texture = |name: &str| {
        let img = ktx::load(src.install.image_path(name)?).ok()?;
        let px = ktx::decode_rgba(&img).ok()?;
        Some(Arc::new((img.width, img.height, px, img.srgb)))
    };
    let mut seen: HashMap<String, Option<Arc<Raw>>> = HashMap::new();
    let mut texture = |name: &str| seen.entry(name.to_string()).or_insert_with(|| texture(name)).clone();
    let mut ground: BTreeMap<String, Arc<(u32, u32, Vec<u8>)>> = BTreeMap::new();
    let mut colours: HashMap<String, Arc<(u32, u32, Vec<u8>)>> = HashMap::new();

    // The ground's layers that are on stage, in the order the game paints them.
    let shown: Vec<usize> = out
        .meshes
        .iter()
        .filter_map(|m| match m.surface.piece {
            Some(LevelPiece::Terrain(i)) => Some(i),
            _ => None,
        })
        .collect();

    for mesh in &mut out.meshes {
        let Some(piece) = mesh.surface.piece else {
            continue;
        };
        let surface = match (piece, &data.terrain) {
            // Rocks and dunes placed as objects but shaded as ground.
            (LevelPiece::Object(i), Some(t)) if data.objects.get(i).is_some_and(|o| o.terrain) => {
                let Some((verts, layer)) = placed_ground(data, t, i).filter(|(v, _)| v.len() == mesh.positions.len()) else {
                    continue;
                };
                let names = [layer.def.top, layer.def.side, layer.def.mask];
                for name in names.into_iter().filter(|n| !n.is_empty()) {
                    if let Some(t) = texture(name) {
                        ground.entry(name.to_string()).or_insert_with(|| shrunk(&t, 1024));
                    }
                }
                // The ground's textures are bumps, not colours.
                mesh.diffuse_rgba = None;
                mesh.diffuse_tex_name.clear();
                mesh.base_color_rgba = layer.def.color.clamp(Vec3::ZERO, Vec3::ONE).extend(1.0).to_array();
                mesh.alpha = ExportAlpha::Opaque;
                LevelSurface {
                    uv_scale: layer.def.uv_scale,
                    textures: names,
                    ..ground_surface(&verts, &layer.def, Some(layer.material), &d)
                }
            }
            (LevelPiece::Object(i), _) => {
                let Some(o) = data.objects.get(i).filter(|o| o.light.len() == mesh.positions.len()) else {
                    continue;
                };
                let placed = &data.level.objects[o.object];
                let s = object_surface(data, o, &d, &mut texture);
                // The level names its own textures; the studio only guesses for its library.
                let name = placed.params.diffuse1.as_deref().unwrap_or("");
                if let Some(t) = texture(name) {
                    mesh.diffuse_rgba = Some(colours.entry(name.to_string()).or_insert_with(|| as_colour(&t)).clone());
                    mesh.diffuse_tex_name = name.to_string();
                } else {
                    mesh.diffuse_rgba = None;
                    mesh.diffuse_tex_name.clear();
                }
                for uv in &mut mesh.uvs {
                    *uv = uv.map(|v| v * placed.params.diffuse1_scale);
                }
                let (tint, _, family) = object_look(placed);
                mesh.base_color_rgba = tint.min(Vec4::ONE).to_array();
                mesh.alpha = match family {
                    ShaderFamily::Cutout => ExportAlpha::Mask(0.5),
                    ShaderFamily::Translucent | ShaderFamily::Glow | ShaderFamily::Spirit => ExportAlpha::Blend,
                    _ => ExportAlpha::Opaque,
                };
                s
            }
            (LevelPiece::Terrain(li), Some(t)) if li < t.layers.len() => {
                let layer = &t.layers[li];
                let used = used_vertices(&t.vertices, &layer.indices);
                if used.len() != mesh.positions.len() {
                    continue;
                }
                let verts: Vec<&baked::TerrainVertex> = used.iter().map(|&i| &t.vertices[i as usize]).collect();
                let names = [layer.def.top, layer.def.side, layer.def.mask];
                for name in names.into_iter().filter(|n| !n.is_empty()) {
                    if let Some(t) = texture(name) {
                        ground.entry(name.to_string()).or_insert_with(|| shrunk(&t, 1024));
                    }
                }
                let materials = |on: &dyn Fn(usize) -> bool| -> Vec<u8> {
                    shown.iter().filter(|&&o| on(o)).filter_map(|&o| t.layers.get(o)).map(|l| l.material).collect()
                };
                settle_layer(mesh, &verts, layer.material, &materials(&|o| o < li), &materials(&|o| o > li), blend);
                LevelSurface {
                    uv_scale: layer.def.uv_scale,
                    textures: names,
                    ..ground_surface(&verts, &layer.def, Some(layer.material), &d)
                }
            }
            (LevelPiece::Clouds, Some(t)) => {
                let mut all = t.cloud_indices.clone();
                for l in t.layers.iter().filter(|l| l.def.kind == TerrainKind::Cloud) {
                    all.extend_from_slice(&l.indices);
                }
                let used = used_vertices(&t.vertices, &all);
                if used.len() != mesh.positions.len() {
                    continue;
                }
                // The app draws the banks solid.
                mesh.alpha = ExportAlpha::Opaque;
                let verts: Vec<&baked::TerrainVertex> = used.iter().map(|&i| &t.vertices[i as usize]).collect();
                ground_surface(&verts, &terrain::builtin(80), None, &d)
            }
            _ => continue,
        };
        mesh.surface.level = Some(surface);
    }
    out.meshes.retain(|m| {
        let faint = m.alpha == ExportAlpha::Blend && m.base_color_rgba[3] < FAINT;
        !(faint && m.surface.level.as_ref().is_some_and(|l| l.kind != "CloudCard"))
    });

    let to_studio = level_to_studio(Vec3::from(src.origin));
    if blend {
        out.meshes.extend(water(data, to_studio));
    }
    if out.meshes.iter().any(|m| m.surface.level.as_ref().is_some_and(|l| matches!(l.kind, "Water" | "Ooze")))
        && let Some(t) = texture("OceanNormal")
    {
        ground.insert("OceanNormal".into(), shrunk(&t, 1024));
    }
    out.look.realm = Some(Arc::new(ExportRealm {
        origin: src.origin,
        derived: d,
        exposure: env.key() * env.exposure * src.exposure / src.luminance,
        env,
        textures: ground,
    }));
}

/// The vertices of a placed object drawn through the terrain pipeline, in its mesh's order, and the
/// layer that shades it.
fn placed_ground<'a>(data: &SceneData, t: &'a TerrainData, object: usize) -> Option<(Vec<&'a baked::TerrainVertex>, &'a TerrainLayer)> {
    let piece = t.pieces.iter().find(|p| p.object == object)?;
    let mesh = data.meshes.get(data.objects.get(object)?.mesh)?;
    let start = piece.indices.first()?.checked_sub(*mesh.indices.first()?)? as usize;
    Some((t.vertices.get(start..start + mesh.vertices.len())?.iter().collect(), t.layers.get(piece.layer)?))
}

type Raw = (u32, u32, Vec<u8>, bool);

/// Colour textures stored as plain light values become sRGB, which every format expects.
fn as_colour(t: &Raw) -> Arc<(u32, u32, Vec<u8>)> {
    let mut px = t.2.clone();
    if !t.3 {
        for p in px.as_chunks_mut::<4>().0 {
            for c in &mut p[..3] {
                *c = (linear_to_srgb(*c as f32 / 255.0) * 255.0).round() as u8;
            }
        }
    }
    Arc::new((t.0, t.1, px))
}

/// `t` at most `limit` pixels wide and high.
fn shrunk(t: &Raw, limit: u32) -> Arc<(u32, u32, Vec<u8>)> {
    let step = t.0.max(t.1).div_ceil(limit).max(1);
    let (w, h) = ((t.0 / step).max(1), (t.1 / step).max(1));
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let sum: u32 = (0..step * step)
                    .map(|k| t.2[(((y * step + k / step) * t.0 + x * step + k % step) * 4 + c) as usize] as u32)
                    .sum();
                px.push((sum / (step * step)) as u8);
            }
        }
    }
    Arc::new((w, h, px))
}

/// What the GPU reads at `uv`: the four nearest texels mixed as plain light.
fn sample(t: &Raw, uv: Vec2) -> Vec4 {
    let (w, h) = (t.0 as i64, t.1 as i64);
    let at = Vec2::new(uv.x.rem_euclid(1.0) * w as f32, uv.y.rem_euclid(1.0) * h as f32) - 0.5;
    let (cell, part) = (at.floor(), at - at.floor());
    let texel = |dx: i64, dy: i64| {
        let i = (((cell.y as i64 + dy).rem_euclid(h) * w + (cell.x as i64 + dx).rem_euclid(w)) * 4) as usize;
        let c = |k: usize| t.2[i + k] as f32 / 255.0;
        let colour = |k: usize| if t.3 { srgb_to_linear(c(k)) } else { c(k) };
        Vec4::new(colour(0), colour(1), colour(2), c(3))
    };
    texel(0, 0).lerp(texel(1, 0), part.x).lerp(texel(0, 1).lerp(texel(1, 1), part.x), part.y)
}

/// Bumps vary too fast for a vertex to read one spot: their average around `uv`.
fn sample_around(t: &Raw, uv: Vec2) -> Vec4 {
    let reach = 1.0 / 64.0;
    let spots = (0..25).map(|i| Vec2::new((i % 5) as f32 - 2.0, (i / 5) as f32 - 2.0) * 0.5 * reach);
    spots.map(|d| sample(t, uv + d)).sum::<Vec4>() / 25.0
}

/// The vertices [`baked::extract_mesh`] keeps of `indices`, in its order.
fn used_vertices(vertices: &[baked::TerrainVertex], indices: &[u32]) -> Vec<u32> {
    let mut seen = std::collections::HashSet::new();
    let whole = indices.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|&i| (i as usize) < vertices.len()));
    whole.flatten().copied().filter(|i| seen.insert(*i)).collect()
}

/// `decode_light0` of the level shaders: light from all around, lamps included.
fn around(l0: [u8; 4], l1: [u8; 4], d: &Derived) -> Vec3 {
    let f = |v: u8| v as f32 / 255.0;
    let c = Vec3::new(f(l0[0]), f(l0[1]), f(l0[2]));
    let lamps = f(l1[3]) * (255.0 * f(l1[2]) - 128.0).exp2();
    c * c / f(l0[3]).max(1e-4) * d.sky_color.lerp(d.sun_color, f(l1[0])) + d.point_light * lamps
}

fn ground_surface(verts: &[&baked::TerrainVertex], def: &terrain::TerrainMaterialDef, material: Option<u8>, d: &Derived) -> LevelSurface {
    let f = |v: u8| v as f32 / 255.0;
    let cloud = def.kind == TerrainKind::Cloud;
    LevelSurface {
        kind: match def.kind {
            TerrainKind::Rock => "Rock",
            TerrainKind::Sand => "Sand",
            TerrainKind::Snow => "Snow",
            TerrainKind::Grass => "Grass",
            TerrainKind::Cloud => "Cloud",
        },
        light: verts.iter().map(|v| around(v.light0, v.light1, d).to_array()).collect(),
        bounce: verts.iter().map(|v| std::array::from_fn(|i| f(v.light2[i]) * 2.007_874 - 1.007_874)).collect(),
        paint: vec![def.color.to_array(); verts.len()],
        matter: verts.iter().map(|v| [if cloud { f(v.light1[0]) } else { def.roughness }, def.metalness, material.map_or(1.0, |m| weight_of(v, m))]).collect(),
        sun: verts.iter().map(|v| [f(v.light1[1]).powi(2), 0.0, f(v.light2[3])]).collect(),
        uv_scale: def.uv_scale,
        textures: [""; 3],
    }
}

/// How much of the ground at `v` is `material`; ground without weights is all of it.
fn weight_of(v: &baked::TerrainVertex, material: u8) -> f32 {
    if v.material_weights.iter().map(|w| *w as u32).sum::<u32>() < 3 {
        return 1.0;
    }
    (0..4).filter(|&i| v.material_ids[i] == material).map(|i| v.material_weights[i] as f32 / 255.0).sum()
}

/// The game draws ground where materials meet once per material, all in the same place: `below`
/// first, `above` last. Keeps only the triangles that show, and puts each layer a hair over the
/// one before it. Where layers can't `fade` into each other, a triangle is left to the strongest.
fn settle_layer(mesh: &mut ExportMesh, verts: &[&baked::TerrainVertex], material: u8, below: &[u8], above: &[u8], fade: bool) {
    let strongest = |t: &[u32; 3]| {
        let weight = |m: u8| t.iter().map(|&i| weight_of(verts[i as usize], m)).sum::<f32>();
        let own = weight(material);
        below.iter().all(|&m| weight(m) <= own) && above.iter().all(|&m| weight(m) < own)
    };
    let shows = |t: &[u32; 3]| {
        let least = |m: u8| t.iter().map(|&i| weight_of(verts[i as usize], m)).fold(f32::MAX, f32::min);
        let most = t.iter().map(|&i| weight_of(verts[i as usize], material)).fold(0.0, f32::max);
        most > 0.02 && !above.iter().any(|&m| least(m) >= FULL_WEIGHT)
    };
    mesh.indices = mesh.indices.as_chunks::<3>().0.iter().filter(|t| if fade { shows(t) } else { strongest(t) }).flatten().copied().collect();
    for (p, n) in mesh.positions.iter_mut().zip(&mesh.normals) {
        *p = (Vec3::from(*p) + Vec3::from(*n) * (LAYER_LIFT * below.len() as f32)).to_array();
    }
}

/// A placed object's light, with what its second colour, bump and light textures add at the
/// vertices.
fn object_surface(data: &SceneData, o: &ObjectData, d: &Derived, texture: &mut impl FnMut(&str) -> Option<Arc<Raw>>) -> LevelSurface {
    let placed = &data.level.objects[o.object];
    let p = &placed.params;
    let mut named = |n: &Option<String>| n.as_deref().filter(|n| !matches!(*n, "" | "White" | "UpNormal")).and_then(&mut *texture);
    let (second, bumps, shade) = (named(&p.diffuse2), named(&p.normal), named(&p.light));
    let f = |v: u8| v as f32 / 255.0;
    let (_, unlit, family) = object_look(placed);
    let mut s = LevelSurface {
        kind: match family {
            _ if placed.shader == "CloudCard" => "CloudCard",
            ShaderFamily::Cutout if unlit => "UnlitCutout",
            ShaderFamily::Cutout => "Cutout",
            ShaderFamily::Translucent if unlit => "UnlitAlpha",
            ShaderFamily::Translucent => "Translucent",
            ShaderFamily::Glow => "Glow",
            ShaderFamily::Unlit => "Unlit",
            ShaderFamily::Spirit => "Spirit",
            ShaderFamily::Lit | ShaderFamily::Hidden => "Lit",
        },
        uv_scale: 1.0,
        ..Default::default()
    };
    for (v, l) in data.meshes[o.mesh].vertices.iter().zip(&o.light) {
        let part = |i: usize| [l[i], l[i + 1], l[i + 2], l[i + 3]];
        let (l0, l1, l2) = (part(0), part(4), part(8));
        let dye = second.as_deref().map_or(Vec3::ONE, |t| {
            sample(t, Vec2::from(v.uv3) + p.diffuse2_offset).truncate()
        });
        let bump = bumps.as_deref().map_or(Vec4::ONE, |t| sample_around(t, Vec2::from(v.uv0) * p.normal_scale));
        let shadow = shade.as_deref().map_or(Vec4::ONE, |t| sample(t, Vec2::from(v.uv1)));
        s.light.push((around(l0, l1, d) * shadow.x).to_array());
        s.bounce.push(std::array::from_fn(|i| (f(l2[i]) * 2.007_874 - 1.007_874) * bump.z));
        s.paint.push(dye.to_array());
        s.matter.push([(f(v.color[0]) * bump.w).max(0.03), f(v.color[1]), 1.0]);
        // The colour's blue channel dims below a half and glows above it.
        s.sun.push([f(l1[1]).powi(2) * bump.z * shadow.y, f(v.color[2]), f(l2[3])]);
    }
    s
}

/// The realm's pools and the open ocean, which the studio keeps no pieces for.
fn water(data: &SceneData, to_studio: Mat4) -> Vec<ExportMesh> {
    let mut quads: Vec<(String, Vec3, Vec3, Vec3, bool)> = Vec::new();
    for (i, w) in data.level.waters.iter().enumerate() {
        let m = w.transform;
        let top = m.w_axis.truncate() + Vec3::Y * (0.5 * m.y_axis.y);
        quads.push((format!("Water_{}", i + 1), top, m.x_axis.truncate() * 0.5, m.z_axis.truncate() * 0.5, w.ooze));
    }
    if data.level.ocean {
        quads.push(("Ocean".into(), Vec3::ZERO, Vec3::X * OCEAN_HALF, Vec3::Z * OCEAN_HALF, data.level.ooze_default));
    }
    quads
        .into_iter()
        .map(|(name, at, x, z, ooze)| {
            let up = z.cross(x).y >= 0.0;
            let corner = |p: Vec3| to_studio.transform_point3(p).to_array();
            ExportMesh {
                name: format!("Scene_{name}"),
                positions: vec![corner(at - x - z), corner(at + x - z), corner(at + x + z), corner(at - x + z)],
                normals: vec![[0.0, 1.0, 0.0]; 4],
                uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                indices: if up { vec![0, 2, 1, 0, 3, 2] } else { vec![0, 1, 2, 0, 2, 3] },
                base_color_rgba: [0.02, 0.05, 0.08, 1.0],
                surface: ExportSurface {
                    level: Some(LevelSurface { kind: if ooze { "Ooze" } else { "Water" }, uv_scale: 1.0, ..Default::default() }),
                    ..Default::default()
                },
                ..Default::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_of_ground_never_share_a_triangle_for_nothing() {
        let v = |weights: [u8; 4]| baked::TerrainVertex { material_ids: [1, 2, 0, 0], material_weights: weights, normal: [0, 127, 0, 0], ..Default::default() };
        let verts = [v([255, 0, 0, 0]), v([0, 255, 0, 0]), v([0, 255, 0, 0]), v([0, 255, 0, 0])];
        let verts: Vec<&baked::TerrainVertex> = verts.iter().collect();
        let mesh = ExportMesh {
            positions: vec![[0.0; 3]; 4],
            normals: vec![[0.0, 1.0, 0.0]; 4],
            indices: vec![0, 1, 2, 1, 2, 3],
            ..Default::default()
        };
        // Material 2 covers the second triangle whole, so material 1 below it goes.
        let (mut low, mut high) = (mesh.clone(), mesh);
        let (mut flat_low, mut flat_high) = (low.clone(), high.clone());
        settle_layer(&mut low, &verts, 1, &[], &[2], true);
        settle_layer(&mut high, &verts, 2, &[1], &[], true);
        assert_eq!(low.indices, [0, 1, 2]);
        assert_eq!(high.indices, [0, 1, 2, 1, 2, 3]);
        assert!(low.positions[0][1] == 0.0 && high.positions[0][1] > 0.0, "the second layer lies over the first");
        // Without fading, the first triangle (a third of material 1) is all material 2's.
        settle_layer(&mut flat_low, &verts, 1, &[], &[2], false);
        settle_layer(&mut flat_high, &verts, 2, &[1], &[], false);
        assert!(flat_low.indices.is_empty());
        assert_eq!(flat_high.indices, [0, 1, 2, 1, 2, 3]);
        assert_eq!(weight_of(&v([0; 4]), 9), 1.0, "ground without weights is drawn");
    }
}
