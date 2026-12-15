//! The whole job, in stages that are kept between runs.
//!
//! | Stage | Runs again when | Takes (normal detail) |
//! | :-- | :-- | :-- |
//! | Body: one solid from the scene | scene, height, detail, triangles, walls, blend, loose pieces, post, hollow, sink | seconds |
//! | Standing: ground cut, stand, text | stand or text | about 0.1 s |
//! | Finish: palette, split | palette, split | about 0.3 s |

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use sky_data::game::progress::Progress;
use sky_exchange::scene::ExportSceneData;

use crate::body::{self, Body};
use crate::color::{self, Palette};
use crate::mesh::TriMesh;
use crate::note::Note;
use crate::settings::{CutAt, PrintSettings, SplitSettings, StandSettings, StandShape, TextSettings};
use crate::split::{self, Cut, Piece};
use crate::stand::{self, Standing};

/// A finished figure, ready to show, check and export.
#[derive(Clone, Debug)]
pub struct Figure {
    /// Everything in place: on z = 0 with the stand's middle at the origin, facing -Y.
    pub assembled: Arc<TriMesh>,
    /// What is printed: the same mesh, or its parts laid flat.
    pub pieces: Vec<Piece>,
    /// Filament colours when [`PrintSettings::palette`] is set; the meshes use exactly these.
    pub palette: Option<Palette>,
    pub notes: Vec<Note>,
    /// Width of the stand as built, 0 without one.
    pub stand_diameter: f32,
    /// Area of the figure's contact with the stand (or the bed), mm².
    pub contact_mm2: f32,
    /// Seconds spent in each step of this run; cached stages are missing.
    pub timings: Vec<(&'static str, f32)>,
}

#[derive(PartialEq, Clone)]
struct BodyKey {
    scene: u64,
    settings: PrintSettings,
}

/// Keeps the stages of the last figure. One per window is enough; dropping it frees everything.
#[derive(Default)]
pub struct Printer {
    body: Option<(BodyKey, Arc<Body>)>,
    standing: Option<(StandSettings, TextSettings, Arc<Standing>)>,
}

/// One figure without keeping anything for the next.
pub fn solidify(scene: &ExportSceneData, settings: &PrintSettings, progress: &Progress) -> anyhow::Result<Figure> {
    Printer::default().build(scene, settings, progress)
}

impl Printer {
    /// Whether `build` with these arguments would have to redo the slow stage.
    pub fn needs_body(&self, scene: &ExportSceneData, settings: &PrintSettings) -> bool {
        let key = body_key(scene, &settings.sanitized());
        self.body.as_ref().is_none_or(|b| b.0 != key)
    }

    pub fn build(&mut self, scene: &ExportSceneData, settings: &PrintSettings, progress: &Progress) -> anyhow::Result<Figure> {
        let s = settings.sanitized();
        let mut timings = Vec::new();
        let key = body_key(scene, &s);
        if self.body.as_ref().is_none_or(|b| b.0 != key) {
            self.standing = None;
            self.body = None;
            let body = body::build(scene, &s, key.settings.height, progress)?;
            timings.extend(body.timings.iter().copied());
            self.body = Some((key, Arc::new(body)));
        }
        let body = self.body.as_ref().map(|b| b.1.clone()).ok_or_else(|| anyhow::anyhow!("The figure is missing"))?;
        progress.check_cancelled()?;

        let clock = std::time::Instant::now();
        if self.standing.as_ref().is_none_or(|x| x.0 != s.stand || x.1 != s.text) {
            progress.set_stage("Building the stand", 1);
            self.standing = None;
            let balance = body.mesh.volume_and_centre().1.as_vec3();
            let made = stand::build(&body.mesh, body.ground, balance, &s)?;
            progress.step();
            self.standing = Some((s.stand.clone(), s.text.clone(), Arc::new(made)));
            timings.push(("stand", clock.elapsed().as_secs_f32()));
        }
        let standing = self.standing.as_ref().map(|x| x.2.clone()).ok_or_else(|| anyhow::anyhow!("The figure is missing"))?;
        progress.check_cancelled()?;

        let clock = std::time::Instant::now();
        let mut notes = body.notes.clone();
        notes.extend(standing.notes.iter().cloned());
        let mut mesh = standing.mesh.clone();
        let palette = s.palette.map(|n| {
            progress.set_stage("Choosing colours", 1);
            let p = color::reduce(&mesh, n as usize);
            for (c, i) in mesh.colors.iter_mut().zip(&p.index) {
                *c = p.colors[*i as usize];
            }
            p
        });
        progress.check_cancelled()?;
        let assembled = Arc::new(mesh);
        let pieces = if s.split.enabled {
            progress.set_stage("Cutting into pieces", 1);
            let cuts = planes(&s.split, &body, &standing, s.height);
            split::split((*assembled).clone(), &cuts, &s.split, &mut notes)?
        } else {
            vec![Piece { name: "Figure".into(), mesh: (*assembled).clone(), place: glam::Mat4::IDENTITY }]
        };
        timings.push(("finish", clock.elapsed().as_secs_f32()));
        progress.check_cancelled()?;
        Ok(Figure {
            assembled,
            pieces,
            palette,
            notes,
            stand_diameter: standing.diameter,
            contact_mm2: standing.contact,
            timings,
        })
    }
}

/// The cuts as planes of the assembled figure, from the bottom up.
fn planes(s: &SplitSettings, body: &Body, standing: &Standing, height: f32) -> Vec<Cut> {
    let level = |z: f32| Cut { point: glam::Vec3::Z * z, normal: glam::Vec3::Z };
    let joint = |z: f32, share: f32| level(split::quiet_level(&standing.mesh, z - standing.moved.z, height * share));
    let mut cuts: Vec<Cut> = s
        .cuts
        .iter()
        .map(|c| match *c {
            CutAt::Neck => joint(body.neck, 0.045),
            CutAt::Waist => joint(body.waist, 0.03),
            CutAt::Height(z) => level(z),
            CutAt::Plane { point, normal } => Cut { point: point.into(), normal: glam::Vec3::from(normal).normalize_or(glam::Vec3::Z) },
        })
        .filter(|c| c.point.is_finite() && c.normal.is_finite())
        .collect();
    cuts.sort_by(|a, b| a.point.z.total_cmp(&b.point.z));
    cuts
}

impl PrintSettings {
    /// Whether going from `other` to these settings keeps the solid body, so that only the quick
    /// steps run again.
    pub fn same_body(&self, other: &Self) -> bool {
        body_settings(&self.sanitized()) == body_settings(&other.sanitized())
    }
}

fn body_key(scene: &ExportSceneData, s: &PrintSettings) -> BodyKey {
    BodyKey { scene: fingerprint(scene), settings: body_settings(s) }
}

/// The settings the body depends on, with everything else reset so that it compares equal.
fn body_settings(s: &PrintSettings) -> PrintSettings {
    let d = PrintSettings::default();
    let alone = s.stand.shape == StandShape::None;
    let mut key = s.clone();
    if s.height_includes_stand && !alone {
        key.height = (s.height - s.stand.height - s.stand.step.max(0.0) + s.stand.sink).max(15.0);
    }
    key.height_includes_stand = false;
    key.text = d.text;
    key.split = d.split;
    key.palette = None;
    if !key.hollow.enabled {
        key.hollow = d.hollow;
    }
    key.stand = StandSettings { sink: s.stand.sink, shape: if alone { StandShape::None } else { StandShape::Round }, ..d.stand };
    key
}

/// A hash of everything in the scene that ends up in the print.
fn fingerprint(scene: &ExportSceneData) -> u64 {
    let mut h = Fast(0xcbf2_9ce4_8422_2325);
    for m in &scene.meshes {
        m.name.hash(&mut h);
        h.floats(m.positions.iter().flatten());
        h.floats(m.normals.iter().flatten());
        h.floats(m.uvs.iter().flatten());
        h.floats(&m.base_color_rgba);
        for i in &m.indices {
            h.word(*i as u64);
        }
        h.word(match m.alpha {
            sky_exchange::ExportAlpha::Opaque => 1,
            sky_exchange::ExportAlpha::Mask(c) => 2 | (c.to_bits() as u64) << 8,
            sky_exchange::ExportAlpha::Blend => 3,
        });
        if let Some(t) = &m.diffuse_rgba {
            h.write(&t.2);
        }
        if let Some(d) = &m.dye {
            h.floats(d.uv1.iter().flatten());
            h.floats(d.primary.iter().chain(&d.secondary));
            h.write(&d.mask.2);
        }
    }
    for s in &scene.skeletons {
        for b in &s.bones {
            h.floats(&b.world_matrix.to_cols_array());
        }
    }
    h.finish()
}

/// Multiply-and-rotate over whole words; textures are megabytes, the default hasher is slow.
struct Fast(u64);

impl Fast {
    fn word(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn floats<'a>(&mut self, v: impl IntoIterator<Item = &'a f32>) {
        v.into_iter().for_each(|x| self.word(x.to_bits() as u64));
        self.word(0xff);
    }
}

impl Hasher for Fast {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }

    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        words.iter().for_each(|w| self.word(u64::from_le_bytes(*w)));
        rest.iter().for_each(|b| self.word(*b as u64));
        self.word(bytes.len() as u64);
    }
}
