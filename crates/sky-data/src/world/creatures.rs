//! Creatures that can stand in a scene and move: mesh, look, size, clips, and the vertex motion of
//! those without a skeleton.
//!
//! The list of meshes is ours; everything else is read from the install. Materials and sizes come
//! from the levels, where every creature is a `LevelMesh` with a shader, textures and a transform.
//! A skinned creature keeps its whole timeline inside its own mesh file (see
//! [`crate::kid::anim::embedded_frame_skin`]) and `AnimationList.dat` names the ranges.

use super::anim_list::{AnimPackInfo, ClipInfo};
use super::tgcl_scan::{Scan, Val};
use super::vertex_motion::VertexMotion;
use crate::game::mesh;
use anyhow::{Context, Result};
use glam::Vec3;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CreatureKind {
    Manta,
    Manatee,
    Lighthorn,
    Whale,
    Bird,
    Butterfly,
    Fish,
    Jellyfish,
    Crab,
    /// The krill, which the files call dark creatures.
    Krill,
    Animal,
    Elder,
}

impl CreatureKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manta => "Manta",
            Self::Manatee => "Manatee",
            Self::Lighthorn => "Lighthorn",
            Self::Whale => "Whale",
            Self::Bird => "Bird",
            Self::Butterfly => "Butterfly",
            Self::Fish => "Fish",
            Self::Jellyfish => "Jellyfish",
            Self::Crab => "Crab",
            Self::Krill => "Krill",
            Self::Animal => "Animal",
            Self::Elder => "Elder",
        }
    }
}

use CreatureKind::*;

/// Mesh, label, kind. Every mesh here loads with the existing mesh loader.
#[rustfmt::skip]
const LIST: &[(&str, &str, CreatureKind)] = &[
    ("CharSkyRayBabyAnim", "Baby manta", Manta),
    ("CharSkyRayYoungAnim", "Young manta", Manta),
    ("CharSkyRayCAnim", "Manta", Manta),
    ("CharSkyRayMotherAnim", "Large manta", Manta),
    ("CharSkyRayMotherAnim2", "Large manta, coarse", Manta),
    ("CharSkyRayCNightAnim", "Spectral manta", Manta),
    ("CharSkyRayDNightAnim", "Spectral giant manta", Manta),
    ("CharSkyManateeBabyAnim", "Baby manatee", Manatee),
    ("CharSkyManateeBabyLucyAnim", "Baby manatee Lucy", Manatee),
    ("CharSkyManateeBabyGregAnim", "Baby manatee Greg", Manatee),
    ("CharSkyManateeLucyAnim", "Manatee Lucy", Manatee),
    ("CharSkyManateeGregAnim", "Manatee Greg", Manatee),
    ("CharSkyManateeElkAnim", "Antlered manatee", Manatee),
    ("CharSkyLighthornBabyAnim", "Baby lighthorn", Lighthorn),
    ("CharSkyLighthornChildAnim", "Lighthorn calf", Lighthorn),
    ("CharSkyLighthornTeenAnim", "Young lighthorn", Lighthorn),
    ("CharSkyLighthornAdultAnim", "Lighthorn", Lighthorn),
    ("CharSkyWhaleBAnim", "Whale", Whale),
    ("CharWhaleQueenAnim", "Queen whale", Whale),
    ("CharBirdAnim", "Bird", Bird),
    ("CharBirdLowAnim", "Bird, coarse", Bird),
    ("CharBirdDawnAnim", "Dawn bird", Bird),
    ("CharBirdJayAnim", "Jay", Bird),
    ("CharBlueBirdAnim", "Blue bird", Bird),
    ("CharBlueBirdFinalRideAnim", "Great blue bird", Bird),
    ("CharRavenAnim", "Raven", Bird),
    ("CharSkyVGCrowAnim", "Painted crow", Bird),
    ("ConstellationSwallow", "Star swallow", Bird),
    ("BirdA", "Flock bird", Bird),
    ("ButterflyA", "Butterfly", Butterfly),
    ("AP16Butterfly_01", "Butterfly with clips", Butterfly),
    ("CharFlyBeingMiniAAnim", "Light moth", Butterfly),
    ("FishB", "Arrow fish", Fish),
    ("FishE", "Tall fish", Fish),
    ("FishF", "Fan fish", Fish),
    ("FishG", "Sail fish", Fish),
    ("FishH", "Small fish", Fish),
    ("CharFishSmallAnim", "Small fish, finer", Fish),
    ("CharFishGroupAnim", "Fish shoal", Fish),
    ("AP32_AeoliscusStrigatus", "Razorfish", Fish),
    ("AP32_Swordfish", "Swordfish", Fish),
    ("CharEnvJellyfishAnim", "Jellyfish", Jellyfish),
    ("CharEnvJellyfishGroupAnim", "Jellyfish bloom", Jellyfish),
    ("CreatureJellyfishLarge", "Large jellyfish", Jellyfish),
    ("CharCrabAAnim", "Crab, detailed", Crab),
    ("CharCrabBAnim", "Crab", Crab),
    ("CharCrabSeaAnim", "Sea crab", Crab),
    ("CharDarkCreatureAnim", "Krill", Krill),
    ("CharDarkCreatureFatAnim", "Krill, heavy", Krill),
    ("CharSkyLeviathan", "Leviathan", Krill),
    ("CharCalDragonMidASimAnim", "Dragon", Animal),
    ("AP21_Deer", "Nine-coloured deer", Animal),
    ("CharBlackCatAnim", "Black cat", Animal),
    ("CharOreoAAnim", "Oreo the dog", Animal),
    ("CharBoboAnim", "Bobo", Animal),
    ("CharPastryAnim", "Pastry creature", Animal),
    ("Turtle_DoN_01", "Sea turtle", Animal),
    ("EtherealAurora", "Aurora", Elder),
    ("EtherealAurora_B", "Aurora, variant", Elder),
    ("CharRockManAnim", "Stone giant", Elder),
    ("CineAncestorNightElder", "Elder of the Vault", Elder),
    ("CineAncestorSunsetBroAndSis", "Elders of the Valley", Elder),
    ("CineAncestorDuskElder", "Elder of the Wasteland", Elder),
    ("CineAncestorRainElder", "Elder of the Forest", Elder),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Creature {
    /// Mesh resource name; also the id.
    pub mesh: String,
    pub label: String,
    pub kind: CreatureKind,
    /// The mesh file.
    pub path: PathBuf,
    /// Named ranges of the mesh's own timeline. Empty for unskinned meshes, and for a few skinned
    /// ones whose single clip has no name.
    pub clips: Vec<ClipInfo>,
    /// The look most levels give it. `None` when no level shows it.
    pub material: Option<CreatureMaterial>,
    /// Usual scale in the levels; multiply mesh units by this to get metres. Falls back to 0.1,
    /// the scale most character meshes are built for.
    pub scale: f32,
    /// Level folders it appears in.
    pub levels: Vec<String>,
    pub motion: Option<VertexMotion>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CreatureMaterial {
    /// `MeshSl`, `LitAlpha`...
    pub shader: String,
    /// Uniform name and image name. Plain colour images such as `White` are included.
    pub textures: Vec<(String, String)>,
    /// `u_diffuseColor`, linear.
    pub tint: [f32; 3],
}

impl CreatureMaterial {
    pub fn texture(&self, uniform: &str) -> Option<&str> {
        self.textures.iter().find(|(u, _)| u == uniform).map(|(_, t)| t.as_str())
    }

    /// Draws see-through.
    pub fn is_alpha(&self) -> bool {
        self.shader.contains("Alpha")
    }
}

/// What the mesh file itself says; needs the file to be decoded.
#[derive(Clone, Debug, PartialEq)]
pub struct CreatureBody {
    /// Size in mesh units.
    pub size: Vec3,
    pub vertices: usize,
    pub bones: Vec<String>,
    /// The mesh carries its own timeline.
    pub animated: bool,
}

impl Creature {
    pub fn load_body(&self) -> Result<CreatureBody> {
        let mesh = mesh::load_mesh_file(&self.path).with_context(|| format!("cannot read {}", self.mesh))?;
        // Some cut-scene meshes are stored far from any pose, so measure one the creature takes.
        let frame = self.idle_clip().map_or(0, ClipInfo::first_key);
        let skin = crate::kid::anim::embedded_frame_skin(&mesh, frame);
        let posed = |i: usize| -> Vec3 {
            let p = mesh.positions[i];
            let (Some(skin), Some(slots), Some(weights)) = (&skin, mesh.bone_indices.get(i), mesh.bone_weights.get(i))
            else {
                return p;
            };
            let parts = slots.iter().zip(weights).filter_map(|(b, w)| Some((skin.get(usize::from(*b))?, *w)));
            let (sum, total) = parts
                .filter(|(_, w)| *w > 0.0)
                .fold((Vec3::ZERO, 0.0), |(sum, total), (m, w)| (sum + m.transform_point3(p) * w, total + w));
            if total > 0.0 { sum / total } else { p }
        };
        let points: Vec<Vec3> = (0..mesh.positions.len()).map(posed).filter(|p| p.is_finite()).collect();
        Ok(CreatureBody {
            size: extent(&points),
            vertices: mesh.positions.len(),
            bones: mesh.bones.iter().map(|b| b.name.clone()).collect(),
            animated: skin.is_some(),
        })
    }

    /// The clip for a creature that has just been placed. Some animals rest on a single frame.
    pub fn idle_clip(&self) -> Option<&ClipInfo> {
        self.clip_with(&["critteridle", "idle", "hover"], true)
            .or_else(|| self.clip_with(&["idle"], false))
            .or_else(|| self.travel_clip())
            .or_else(|| self.clips.iter().max_by_key(|c| c.last.saturating_sub(c.first)))
    }

    /// The clip for a creature that follows a path: flying, swimming, walking.
    pub fn travel_clip(&self) -> Option<&ClipInfo> {
        self.clip_with(&["crittermove", "fly", "swim", "walk", "run", "move", "loop"], true)
    }

    /// First clip whose name holds one of the words, earlier words first.
    fn clip_with(&self, words: &[&str], moving: bool) -> Option<&ClipInfo> {
        words.iter().find_map(|word| {
            let fits = |c: &&ClipInfo| (c.last > c.first) == moving && c.name.to_ascii_lowercase().contains(word);
            self.clips.iter().find(fits)
        })
    }
}

/// Size of the body proper. Two elders wear a shell of stars ten times their height, which would
/// make a useless size, so points far outside the bulk are left out.
fn extent(points: &[Vec3]) -> Vec3 {
    let middle = |axis: usize| median(points.iter().map(|p| p[axis]).collect()).unwrap_or(0.0);
    let centre = Vec3::new(middle(0), middle(1), middle(2));
    let reach = median(points.iter().map(|p| p.distance(centre)).collect()).unwrap_or(0.0) * HALO;
    let near = points.iter().filter(|p| p.distance(centre) <= reach);
    let (lo, hi) = near.fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    (hi - lo).max(Vec3::ZERO)
}

/// Multiple of the median distance past which a point is not part of the body. The longest real
/// creature, the leviathan, stays below 4.
const HALO: f32 = 7.0;

fn median(mut v: Vec<f32>) -> Option<f32> {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

/// One use of a listed mesh in a level.
#[derive(Clone, Debug, PartialEq)]
pub struct Sighting {
    pub mesh: &'static str,
    pub level: String,
    pub scale: f32,
    pub material: CreatureMaterial,
}

/// Animals the levels only show as giants, for an event or a cut scene.
const OVERSIZED: &[&str] = &["CharOreoAAnim", "CharRavenAnim", "CharBlueBirdFinalRideAnim"];

fn listed(mesh: &str) -> Option<&'static str> {
    LIST.iter().map(|(m, ..)| *m).find(|m| *m == mesh)
}

/// Finds the listed meshes in a level. `scan` must have kept `LevelMesh`.
pub fn collect<'a>(scan: &Scan<'a>, level: &str) -> Vec<Sighting> {
    let mut out = Vec::new();
    for r in scan.records.iter().filter(|r| r.class == "LevelMesh") {
        let Some(mesh) = scan.get(r, "resourceName").and_then(Val::str).and_then(listed) else { continue };
        let mut material = CreatureMaterial { tint: [1.0; 3], ..Default::default() };
        let (mut scale, mut params) = (0.0, None);
        let _ = scan.each(r, |name, v| {
            match name {
                "shaderName" => material.shader = v.str().unwrap_or("").to_string(),
                "shaderParams" => params = Some(v),
                "transform" => scale = v.floats::<3>().map_or(0.0, |x| Vec3::from(x).length()),
                _ => {}
            }
            true
        });
        // Fields of one parameter come in an order that differs between level files.
        let mut rows: BTreeMap<usize, (&str, &str, Option<[f32; 3]>)> = BTreeMap::new();
        if let Some(params) = params {
            let _ = scan.each_nested(params, |i, name, v| {
                let row = rows.entry(i).or_default();
                match name {
                    "uniformName" => row.0 = v.str().unwrap_or(""),
                    "texValue" => row.1 = v.str().unwrap_or(""),
                    "vecValue" => row.2 = v.floats::<3>(),
                    _ => {}
                }
            });
        }
        for (uniform, texture, value) in rows.into_values() {
            if !texture.is_empty() {
                material.textures.push((uniform.to_string(), texture.to_string()));
            } else if uniform == "u_diffuseColor" {
                material.tint = value.unwrap_or(material.tint);
            }
        }
        material.textures.sort();
        out.push(Sighting { mesh, level: level.to_string(), scale, material });
    }
    out
}

/// The mesh file of `name`. Builds add suffixes for how the file was packed.
fn mesh_file(packs: &[PathBuf], name: &str) -> Option<PathBuf> {
    const SUFFIXES: [&str; 5] = ["", "_CompOcc", "_ZipPos", "_StripNorm", "_StripUv3"];
    let files = packs.iter().flat_map(|dir| SUFFIXES.iter().map(move |s| dir.join(format!("{name}{s}.mesh"))));
    files.into_iter().find(|p| p.is_file())
}

/// Every listed creature this install has a mesh for.
pub fn build(assets: &Path, packs: &[AnimPackInfo], sightings: &[Sighting]) -> Vec<Creature> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(assets)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("Data/Meshes/Bin"))
        .filter(|d| d.is_dir())
        .collect();
    // The base pack wins, as it does in the install index.
    dirs.sort_by_key(|d| (!d.starts_with(assets.join("initial")), d.clone()));
    let clips: HashMap<&str, &AnimPackInfo> = packs.iter().map(|p| (p.name.as_str(), p)).collect();
    LIST.iter()
        .filter_map(|&(mesh, label, kind)| {
            let path = mesh_file(&dirs, mesh)?;
            let seen: Vec<&Sighting> = sightings.iter().filter(|s| s.mesh == mesh).collect();
            let mut levels: Vec<String> = seen.iter().map(|s| s.level.clone()).collect();
            levels.sort();
            levels.dedup();
            Some(Creature {
                mesh: mesh.to_string(),
                label: label.to_string(),
                kind,
                path,
                clips: clips.get(mesh).map(|p| p.clips.clone()).unwrap_or_default(),
                material: usual_material(&seen),
                scale: OVERSIZED.contains(&mesh).then_some(0.1).or(median_scale(&seen)).unwrap_or(0.1),
                levels,
                motion: VertexMotion::for_mesh(mesh),
            })
        })
        .collect()
}

fn median_scale(seen: &[&Sighting]) -> Option<f32> {
    median(seen.iter().map(|s| s.scale).filter(|s| *s > 1e-4).collect())
}

/// The shader and textures most often used together. Memories and ghosts are left out where the
/// creature also appears as itself.
fn usual_material(seen: &[&Sighting]) -> Option<CreatureMaterial> {
    let look = |m: &CreatureMaterial| (m.shader.clone(), m.textures.clone());
    let mut counts: BTreeMap<_, usize> = BTreeMap::new();
    for s in seen {
        *counts.entry(look(&s.material)).or_default() += 1;
    }
    let ghostly = |shader: &str| ["Spirit", "Cham", "Unlit"].iter().any(|w| shader.contains(w));
    let (best, _) = counts.iter().max_by_key(|((shader, _), n)| (!ghostly(shader), **n))?;
    seen.iter().map(|s| &s.material).find(|m| look(m) == *best).cloned()
}

#[cfg(test)]
mod tests {
    use super::super::tgcl_scan::tests::Builder;
    use super::*;

    #[test]
    fn list_has_no_repeats() {
        let mut names: Vec<_> = LIST.iter().map(|(m, ..)| *m).collect();
        names.extend(LIST.iter().map(|(_, l, _)| *l));
        let total = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), total);
    }

    #[test]
    fn reads_material_and_scale_from_a_level() {
        let mut b = Builder::default();
        let param = b.class("ShaderParam", &[("vecValue", 0, 16, 0), ("uniformName", 1, 0, 0), ("texValue", 1, 0, 0)]);
        let mesh = b.class(
            "LevelMesh",
            &[
                ("transform", 0, 64, 0),
                ("shaderParams", 3, 0, param),
                ("shaderName", 1, 0, 0),
                ("resourceName", 1, 0, 0),
            ],
        );
        let f = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
        let mut matrix = [0.0; 16];
        matrix[1] = 0.5;
        for name in ["FishH\0", "Rock\0"] {
            let body: [&[u8]; 9] = [
                &f(&matrix),
                &2u32.to_le_bytes(),
                &f(&[0.0; 4]),
                b"u_diffuse1Tex\0",
                b"Scales\0",
                &f(&[0.2, 0.4, 0.6, 0.0]),
                b"u_diffuseColor\0\0",
                b"MeshSl\0",
                name.as_bytes(),
            ];
            b.object(mesh, "", &body);
        }
        let data = b.build();
        let scan = Scan::new(&data, |c| c == "LevelMesh").unwrap();
        let seen = collect(&scan, "Sea");
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].mesh, seen[0].scale), ("FishH", 0.5));
        assert_eq!(seen[0].material.texture("u_diffuse1Tex"), Some("Scales"));
        assert_eq!(seen[0].material.tint, [0.2, 0.4, 0.6]);
    }

    #[test]
    fn prefers_the_ordinary_look() {
        let s = |shader: &str, scale| Sighting {
            mesh: "FishH",
            level: "Sea".into(),
            scale,
            material: CreatureMaterial { shader: shader.into(), ..Default::default() },
        };
        let all = [
            s("SpiritMemoryMesh", 1.0),
            s("SpiritMemoryMesh", 0.0),
            s("MeshSl", 3.0),
            s("MeshSl", 2.0),
            s("Mesh", 2.0),
        ];
        let seen: Vec<_> = all.iter().collect();
        assert_eq!(usual_material(&seen).unwrap().shader, "MeshSl");
        assert_eq!(usual_material(&seen[..1]).unwrap().shader, "SpiritMemoryMesh");
        assert_eq!(median_scale(&seen), Some(2.0));
        assert_eq!((usual_material(&[]), median_scale(&[])), (None, None));
    }

    #[test]
    fn size_leaves_out_a_halo() {
        let mut points: Vec<Vec3> = (0..=10).map(|i| Vec3::new(i as f32, 0.5, 0.0)).collect();
        assert_eq!(extent(&points), Vec3::new(10.0, 0.0, 0.0));
        points.push(Vec3::splat(900.0));
        assert_eq!(extent(&points), Vec3::new(10.0, 0.0, 0.0));
        assert_eq!(extent(&[]), Vec3::ZERO);
    }

    #[test]
    fn picks_idle_and_travel_clips() {
        let clip = |name: &str, first, last| ClipInfo { name: name.into(), first, last, ..Default::default() };
        let mut c = Creature {
            mesh: "FishH".into(),
            label: String::new(),
            kind: Fish,
            path: PathBuf::new(),
            clips: vec![clip("eat", 5, 90), clip("idle", 3, 3), clip("run", 1, 4)],
            material: None,
            scale: 1.0,
            levels: Vec::new(),
            motion: None,
        };
        let name = |c: Option<&ClipInfo>| c.map(|c| c.name.clone());
        assert_eq!((name(c.idle_clip()), name(c.travel_clip())), (Some("idle".into()), Some("run".into())));
        c.clips.push(clip("critterIdle", 7, 9));
        assert_eq!(name(c.idle_clip()).as_deref(), Some("critterIdle"));
        c.clips.truncate(1);
        assert_eq!((name(c.idle_clip()), name(c.travel_clip())), (Some("eat".into()), None));
        assert!(c.load_body().is_err());
    }
}
