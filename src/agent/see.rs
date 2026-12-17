//! Pictures for the agent: a place to film in, or moments of the film on one sheet.

use super::rpc::Reply;
use super::shot::Camera;
use super::{Director, Ref};
use crate::core::pixels::Canvas;
use crate::sections::film::titles;
use crate::stage::capture::Picture;
use anyhow::{Context as _, Result, bail, ensure};
use egui::{Color32, FontId, Rect, pos2, vec2};
use film::camera::Pose;
use film::{CameraTrack, Join, Shot, ShotLook};
use glam::Vec3;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    scene: Ref,
    camera: Option<Camera>,
    /// Eight views from here, all the way round.
    around: Option<Vec<f32>>,
    /// One view from above.
    above: Option<Vec<f32>>,
    /// Units over the ground the camera is for `around` and `above`.
    height: Option<f32>,
    width: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    #[serde(default)]
    times: Vec<f32>,
    /// This shot only.
    shot: Option<Ref>,
    /// Pictures to take, evenly spread.
    count: Option<usize>,
    /// Width of each picture.
    width: Option<u32>,
}

/// Most pictures on a sheet.
const MOST: usize = 24;

pub(super) struct Cell {
    label: String,
    pub px: Vec<u8>,
}

impl Cell {
    pub fn new(label: String, px: Vec<u8>) -> Self {
        Self { label, px }
    }
}

fn jpeg(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(rgba, w as u16, h as u16, jpeg_encoder::ColorType::Rgba)?;
    Ok(out)
}

impl Director {
    /// A picture's size for the film's shape.
    fn size(&self, width: u32) -> [u32; 2] {
        let w = width.clamp(160, 1920) & !1;
        [w, ((w as f32 / self.project.film.aspect.ratio()).round() as u32).max(2) & !1]
    }

    pub fn look(&mut self, l: Look) -> Result<Reply> {
        let scene = self.scene_id(&l.scene)?;
        self.ready(scene)?;
        let mut shot = Shot { id: u64::MAX, name: String::new(), scene, secs: 5.0, join: Join::Cut, camera: CameraTrack::default(), roles: Vec::new(), look: ShotLook::default() };
        let start = self.stage.start_spot().unwrap_or_default();
        match (&l.camera, &l.around, &l.above) {
            (Some(c), None, None) => {
                shot.camera = self.camera(&shot, c)?;
                let size = self.size(l.width.unwrap_or(960));
                let px = self.still(&shot, size)?;
                let p = shot.camera.at(0.0);
                Ok(Reply { text: format!("Eye {}, target {}, lens {:.0}.", super::find::at(p.eye.into()), super::find::at(p.target.into()), p.focal_mm), pictures: vec![jpeg(size[0], size[1], &px)?] })
            }
            (None, Some(p), None) => {
                let from = Vec3::from(self.place(scene, p, start[1])?) + Vec3::Y * l.height.unwrap_or(10.0);
                let size = self.size(l.width.unwrap_or(400));
                let mut cells = Vec::new();
                for (i, to) in ["-Z", "-X -Z", "-X", "-X +Z", "+Z", "+X +Z", "+X", "+X -Z"].into_iter().enumerate() {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    let target = from + Vec3::new(-a.sin(), 0.0, -a.cos()) * 40.0;
                    shot.camera = CameraTrack::still(Pose { eye: from.to_array(), target: target.to_array(), focal_mm: 24.0, ..Pose::default() });
                    cells.push(Cell { label: format!("{}\u{b0}, towards {to}", i * 45), px: self.still(&shot, size)? });
                }
                let text = format!("From {}. A kid that faces a picture's degrees looks into it.", super::find::at(from));
                Ok(Reply { text, pictures: vec![self.sheet(&cells, size)?] })
            }
            (None, None, Some(p)) => {
                let on = Vec3::from(self.place(scene, p, start[1])?);
                let h = l.height.unwrap_or(250.0).clamp(10.0, 5000.0);
                // A hair off the plumb line, so that up in the picture is -Z.
                shot.camera = CameraTrack::still(Pose { eye: (on + Vec3::new(0.0, h, h * 0.01)).to_array(), target: on.to_array(), focal_mm: 35.0, ..Pose::default() });
                let size = self.size(l.width.unwrap_or(960));
                let px = self.still(&shot, size)?;
                let wide = h * 24.0 / 35.0 * self.project.film.aspect.ratio();
                Ok(Reply { text: format!("From above {}. The picture is {wide:.0} units across at that ground; up in it is -Z, right is +X.", super::find::at(on)), pictures: vec![jpeg(size[0], size[1], &px)?] })
            }
            _ => bail!("give one of `camera`, `around` and `above`"),
        }
    }

    pub(super) fn still(&mut self, shot: &Shot, [w, h]: [u32; 2]) -> Result<Vec<u8>> {
        self.stage.film_still(&self.gpu, &mut self.lib, &self.project, shot, Picture::new(w, h))
    }

    pub fn preview(&mut self, p: Preview) -> Result<Reply> {
        let film = self.project.film.clone();
        ensure!(!film.is_empty(), "the film has no shots yet");
        let (from, to) = match &p.shot {
            Some(r) => {
                let i = self.shot_index(r)?;
                let s = film.starts()[i];
                (s, s + film.shots[i].secs)
            }
            None => (0.0, film.secs()),
        };
        let times = if p.times.is_empty() {
            let n = p.count.unwrap_or(if p.shot.is_some() { 6 } else { 12 }).clamp(1, MOST);
            // In the middle of even parts: the ends are often fades.
            (0..n).map(|i| from + (to - from) * (i as f32 + 0.5) / n as f32).collect()
        } else {
            p.times.iter().map(|t| if p.shot.is_some() { from + t } else { *t }).collect::<Vec<_>>()
        };
        ensure!(times.len() <= MOST, "at most {MOST} pictures at once");
        ensure!(times.iter().all(|t| t.is_finite() && *t >= 0.0 && *t <= film.secs() + 0.01), "the film ends at {:.1} s", film.secs());
        let size = self.size(p.width.unwrap_or(match times.len() {
            1 => 960,
            2..=4 => 640,
            _ => 440,
        }));
        let metered = std::mem::replace(&mut self.stage.render.level.meter_captures, true);
        let cells: Result<Vec<Cell>> = times.iter().map(|&t| self.moment(&film, t, size)).collect();
        self.stage.render.level.meter_captures = metered;
        self.stage.film_rewind();
        let cells = cells?;
        let text = cells.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join("\n");
        Ok(Reply { text, pictures: vec![self.sheet(&cells, size)?] })
    }

    pub(super) fn moment(&mut self, film: &film::Film, t: f32, [w, h]: [u32; 2]) -> Result<Cell> {
        let m = film.at(t).context("the film has no such moment")?;
        for s in [Some(m.main), m.over.map(|o| o.0)].into_iter().flatten() {
            self.ready(film.shots[s.shot].scene)?;
        }
        let layers = self.stage.film_at(&self.gpu, &mut self.lib, &self.project, film, t, 0.0, None);
        let px = self.stage.film_picture(&self.gpu, &mut self.lib, &self.project, &layers, Picture::new(w, h))?;
        let px = titles::burn(&self.ctx, film, t, w, h, px);
        Ok(Cell { label: format!("{t:.1} s: {}. {}", m.main.shot + 1, film.shots[m.main.shot].name), px })
    }

    /// Pictures side by side, each with its label in a corner. One by itself goes without.
    pub(super) fn sheet(&self, cells: &[Cell], [w, h]: [u32; 2]) -> Result<Vec<u8>> {
        if let [one] = cells {
            return jpeg(w, h, &one.px);
        }
        const GAP: u32 = 6;
        let across = match cells.len() {
            2..=4 => 2,
            5..=9 => 3,
            _ => 4,
        };
        let down = (cells.len() as u32).div_ceil(across);
        let mut c = Canvas::new(across * (w + GAP) - GAP, down * (h + GAP) - GAP, Color32::from_gray(20));
        for (i, cell) in cells.iter().enumerate() {
            let (x, y) = (i as u32 % across * (w + GAP), i as u32 / across * (h + GAP));
            for row in 0..h {
                let to = (((y + row) * c.w + x) * 4) as usize;
                let from = (row * w * 4) as usize;
                let n = (w * 4) as usize;
                c.px[to..to + n].copy_from_slice(&cell.px[from..from + n]);
            }
            let g = self.ctx.fonts_mut(|f| f.layout_no_wrap(cell.label.clone(), FontId::proportional(13.0), Color32::WHITE));
            let at = pos2(x as f32 + 6.0, y as f32 + 4.0);
            c.fill_rect(Rect::from_min_size(at - vec2(4.0, 2.0), g.size() + vec2(8.0, 4.0)), Color32::from_black_alpha(150));
            c.draw_galley(&self.ctx, at, &g, Color32::WHITE);
        }
        jpeg(c.w, c.h, &c.px)
    }
}
