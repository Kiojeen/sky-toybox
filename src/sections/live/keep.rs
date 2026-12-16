//! Keeping a moment: the level as a scene of the project, with the people and things the game
//! had put into it as models, for World, Film and the model exporters.

use super::shown::wanted;
use crate::core::jobs::{Job, Jobs};
use crate::core::project::{LevelRef, Scene};
use crate::stage::exchange::{IMPORT_PREFIX, TEXTURE};
use crate::stage::place::pretty_name;
use crate::stage::saved_camera;
use data::game::level::{Level, ShaderFamily, Special};
use data::game::{GameInstall, Progress, ktx};
use data::level_look::LevelLook;
use data::scene::{MapMeshPlacement, level_to_studio};
use exchange::export::{ExportFormat, export_scene_to};
use exchange::scene::{ExportAlpha, ExportMesh, ExportSceneData, ExportSurface};
use glam::{Mat4, Vec3};
use live::world::who::{Found, Sort};
use live::world::{Guest, Moment, Picture};
use render::camera::OrbitCamera;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::fly::Fly;
use super::prefs::LivePrefs;

/// Longest side of a texture in a kept model.
const SIDE: u32 = 1024;
/// Models of one moment at most; the nearest ones are kept.
const MOST: usize = 64;

type Pixels = Arc<(u32, u32, Vec<u8>)>;

/// Everything a moment is kept from.
pub struct Ask {
    pub install: Arc<GameInstall>,
    pub level: String,
    pub title: String,
    /// The level's point that becomes the middle of the scene.
    pub origin: Vec3,
    pub look: LevelLook,
    pub fly: Fly,
    pub fov: f32,
    /// What the game had there; `None` keeps the level alone.
    pub moment: Option<(Arc<Moment>, Vec<Found>)>,
    pub prefs: LivePrefs,
    /// Folder for the models; made when there are any.
    pub folder: PathBuf,
}

pub struct Kept {
    /// Without an id yet.
    pub scene: Scene,
    pub models: usize,
}

/// How a part is drawn, as far as a model file can say. One file holds one of them.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum How {
    Solid,
    Cut,
    /// See-through; light cards too, with their darkness turned into air.
    Thin { glows: bool },
}

impl Ask {
    pub fn start(self, jobs: &mut Jobs, ctx: &egui::Context) -> Job<Kept> {
        Job::start(jobs, ctx, format!("Keeping {}", self.title), move |p| self.work(p))
    }

    pub(super) fn work(self, progress: &Progress) -> anyhow::Result<Kept> {
        let to_studio = level_to_studio(self.origin);
        let mut props = Vec::new();
        if let Some((moment, found)) = &self.moment {
            let mut found: Vec<&Found> = found.iter().filter(|f| wanted(f.sort, &self.prefs)).collect();
            found.sort_by(|a, b| a.middle().distance(self.fly.eye).total_cmp(&b.middle().distance(self.fly.eye)));
            found.truncate(MOST);
            let mut names = HashSet::new();
            let mut pictures = HashMap::new();
            progress.set_stage("Writing models", found.len());
            for f in found {
                progress.check_cancelled()?;
                let label = label(f);
                let name = (1..).map(|n| if n == 1 { label.clone() } else { format!("{label} {n}") }).find(|n| names.insert(n.clone())).unwrap_or_default();
                props.extend(self.models(moment, f, &name, &to_studio, &mut pictures)?);
                progress.step();
            }
        }
        let mut camera = OrbitCamera::default();
        let eye = to_studio.transform_point3(self.fly.eye);
        // The studio's camera turns around a point: a few steps ahead feels right.
        camera.look(eye, eye + self.fly.forward() * 40.0);
        camera.fov_deg = self.fov;
        let models = props.len();
        let scene = Scene {
            name: format!("{} moment", self.title),
            level: Some(LevelRef { origin: Some(self.origin.to_array()), ..LevelRef::new(self.level) }),
            level_look: self.look,
            camera: saved_camera(&camera),
            pedestal: false,
            props,
            ..Scene::default()
        };
        Ok(Kept { scene, models })
    }

    /// Writes one thing, a file for each way it is drawn, and places the files.
    fn models(&self, moment: &Moment, f: &Found, name: &str, to_studio: &Mat4, pictures: &mut HashMap<String, Option<Pixels>>) -> anyhow::Result<Vec<MapMeshPlacement>> {
        let mut by: Vec<(How, Vec<ExportMesh>)> = Vec::new();
        for &i in &f.parts {
            let g = &moment.guests[i];
            // Flames and beams are worked out as they are drawn, which a model file cannot hold.
            if g.params.special.is_some_and(|s| !matches!(s, Special::Kid(_))) {
                continue;
            }
            let (tint, family) = render::level::guests::look(&g.shader, g.family, &g.params);
            let how = match family {
                ShaderFamily::Lit | ShaderFamily::Unlit | ShaderFamily::Hidden => How::Solid,
                ShaderFamily::Cutout => How::Cut,
                ShaderFamily::Translucent => How::Thin { glows: false },
                ShaderFamily::Glow | ShaderFamily::Spirit => How::Thin { glows: true },
            };
            let picture = self.picture(moment, &g.pictures[0], how, pictures);
            let part = mesh(g, how, tint.to_array(), picture, to_studio);
            match by.iter_mut().find(|(h, _)| *h == how) {
                Some((_, parts)) => parts.push(part),
                None => by.push((how, vec![part])),
            }
        }
        let mut out = Vec::new();
        for (how, meshes) in by {
            let name = match how {
                How::Solid => name.to_owned(),
                How::Cut => format!("{name}, cut-outs"),
                How::Thin { .. } => format!("{name}, see-through"),
            };
            std::fs::create_dir_all(&self.folder)?;
            let file = self.folder.join(format!("{}.glb", data::paths::safe_file_name(&name)));
            let (lo, hi) = meshes.iter().flat_map(|m| &m.positions).map(|p| Vec3::from(*p)).fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
            export_scene_to(&ExportSceneData { meshes, ..Default::default() }, ExportFormat::Glb, &file, true)?;
            let key = format!("{IMPORT_PREFIX}{}", file.display());
            out.push(MapMeshPlacement {
                diffuse_tex: format!("{key}{TEXTURE}"),
                mesh_name: key,
                tint: [1.0; 3],
                target_height: None,
                // A scene puts the middle of a model's underside here, wherever its file has it.
                offset: ((lo + hi) * 0.5).with_y(lo.y).to_array(),
                label: Some(name),
                ..Default::default()
            });
        }
        Ok(out)
    }

    /// A texture as plain pixels. One that cannot be read leaves its thing plain.
    fn picture(&self, moment: &Moment, p: &Picture, how: How, held: &mut HashMap<String, Option<Pixels>>) -> Option<(String, Pixels)> {
        let glows = how == How::Thin { glows: true };
        let name = match p {
            Picture::None => return None,
            Picture::File(n) => n.to_string(),
            Picture::Own(k) => format!("Own{k:x}"),
        };
        let name = if glows { format!("{name}_light") } else { name };
        let made = held.entry(name.clone()).or_insert_with(|| {
            let image = match p {
                Picture::Own(k) => moment.pictures.get(k).map(|i| i.as_ref().clone()),
                Picture::File(n) => self.install.image_path(n).and_then(|p| ktx::load(p).ok()),
                Picture::None => None,
            }?;
            let mut px = small(&image)?;
            if glows {
                darkness_to_air(&mut px.2);
            }
            Some(Arc::new(px))
        });
        Some((name, made.clone()?))
    }
}

/// The first mip that is no larger than [`SIDE`], decoded.
fn small(image: &ktx::KtxImage) -> Option<(u32, u32, Vec<u8>)> {
    let mip = (0..image.levels.len()).find(|m| (image.width >> m).max(image.height >> m) <= SIDE).unwrap_or(image.levels.len().checked_sub(1)?);
    let one = ktx::KtxImage { width: (image.width >> mip).max(1), height: (image.height >> mip).max(1), codec: image.codec, srgb: image.srgb, levels: vec![image.levels.get(mip)?.clone()] };
    Some((one.width, one.height, ktx::decode_rgba(&one).ok()?))
}

/// Light is added to what is behind it, which a model file cannot say: black becomes clear.
fn darkness_to_air(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        let top = p[0].max(p[1]).max(p[2]);
        if top == 0 {
            *p = [255, 255, 255, 0];
            continue;
        }
        let alpha = u32::from(p[3]) * u32::from(top) / 255;
        *p = [0, 1, 2, 3].map(|i| if i == 3 { alpha as u8 } else { (u32::from(p[i]) * 255 / u32::from(top)) as u8 });
    }
}

fn mesh(g: &Guest, how: How, tint: [f32; 4], picture: Option<(String, Pixels)>, to_studio: &Mat4) -> ExportMesh {
    let m = &g.shape.mesh;
    let scale = if g.params.diffuse1_scale > 0.0 { g.params.diffuse1_scale } else { 1.0 };
    let (name, pixels) = picture.map_or_else(|| (String::new(), None), |(n, p)| (n, Some(p)));
    ExportMesh {
        name: pretty_name(&g.shader),
        positions: m.positions.iter().map(|p| to_studio.transform_point3(*p).to_array()).collect(),
        normals: m.normals.iter().map(|n| n.to_array()).collect(),
        uvs: m.uv[0].iter().map(|uv| (*uv * scale).to_array()).collect(),
        indices: m.indices.clone(),
        base_color_rgba: tint,
        diffuse_tex_name: name,
        diffuse_rgba: pixels,
        skeleton: None,
        joints: Vec::new(),
        weights: Vec::new(),
        alpha: match how {
            How::Solid => ExportAlpha::Opaque,
            How::Cut => ExportAlpha::Mask(0.5),
            How::Thin { .. } => ExportAlpha::Blend,
        },
        dye: None,
        surface: ExportSurface::default(),
    }
}

/// What a kept thing is called in the scene. People stay without names.
pub fn label(f: &Found) -> String {
    match f.sort {
        Sort::You => "You".into(),
        Sort::Person => "Someone".into(),
        _ => pretty_name(&f.name),
    }
}

/// How the level has to look to be as the game has it: the events that run, and the sun where
/// it stands. `on` are the objects the game has switched on.
pub fn look(level: &Level, on: &HashSet<usize>, sun: Option<Vec3>, p: Vec3) -> LevelLook {
    let mut look = LevelLook::default();
    // An event counts as running when most of what it brings is there.
    let runs = |show: &[usize]| {
        let off: Vec<_> = show.iter().filter(|o| level.objects.get(**o).is_some_and(|o| !o.enabled)).collect();
        !off.is_empty() && off.iter().filter(|o| on.contains(o)).count() * 2 > off.len()
    };
    look.events = level.events.iter().filter(|e| runs(&e.show)).map(|e| e.name.clone()).collect();
    if let Some(s) = sun {
        let own = data::game::env::environment_at(&level.env, &data::game::events::areas(&level.env_zones, &level.events, |e| look.is_running(e)), p);
        // Two degrees are not worth overruling the level for.
        if own.to_sun().dot(s) < 0.9994 {
            look.sun_height = Some(s.y.clamp(-1.0, 1.0).asin().to_degrees());
            look.sun_direction = Some(s.x.atan2(s.z).to_degrees());
        }
    }
    look
}

/// A folder of its own for each moment.
pub fn folder(projects: &Path, title: &str) -> PathBuf {
    data::paths::timestamped_file(&projects.join("Moments"), &data::paths::safe_file_name(title), "").with_extension("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_cards_lose_their_black() {
        let mut px = [0, 0, 0, 255, 128, 64, 0, 255, 255, 255, 255, 100];
        darkness_to_air(&mut px);
        assert_eq!(px, [255, 255, 255, 0, 255, 127, 0, 128, 255, 255, 255, 100]);
    }

    #[test]
    fn each_moment_has_a_folder() {
        let f = folder(Path::new("/projects"), "Isle of Dawn");
        assert!(f.starts_with("/projects/Moments") && f.extension().is_none());
    }
}
