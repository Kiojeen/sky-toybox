//! Pictures of kids: an outfit from every side, in a pose, under a light.

use super::cast::named;
use super::rpc::Reply;
use super::see::Cell;
use super::shot::Camera;
use crate::sections::studio::emote_levels::Pick;
use super::{Director, Ref, read};
use anyhow::{Context as _, Result, ensure};
use data::look::{LightingPreset, RenderStyle};
use film::{Act, CameraTrack, Join, Role, Shot, ShotLook};
use serde::Deserialize;
use serde_json::json;

/// Most views on one sheet.
const MOST: usize = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Portrait {
    scene: Option<Ref>,
    /// Who is in the picture; the scene's kid if it has only one.
    #[serde(default)]
    kids: Vec<Ref>,
    /// Degrees round the kid, one picture each: 0 the face, 90 its left side, 180 its back, -90 its
    /// right side. 30 if left out; `[0, 90, 180, -90]` is all the way round.
    #[serde(default)]
    angles: Vec<f32>,
    /// close, medium, full, wide or far; full if left out.
    size: Option<String>,
    /// Focal length in mm; 50 if left out.
    lens: Option<f32>,
    /// Units the camera is over what it looks at.
    height: Option<f32>,
    /// What the kids do, for the picture only: an emote from find emotes.
    emote: Option<String>,
    /// The emote's level, 1 to 4.
    level: Option<u8>,
    /// Seconds into the emote the picture is taken at.
    at: Option<f32>,
    lighting: Option<String>,
    style: Option<String>,
    /// Leave the scene's other kids in the picture; by default only those named are.
    #[serde(default)]
    others: bool,
    /// Pixels across each picture.
    width: Option<u32>,
}

impl Director {
    pub fn portrait(&mut self, p: Portrait) -> Result<Reply> {
        let scene = self.scene_or_only(p.scene.as_ref())?;
        self.ready(scene)?;
        let refs: Vec<Ref> = if p.kids.is_empty() {
            match &self.scene(scene)?.kids[..] {
                [one] => vec![Ref::Id(one.id)],
                [] => anyhow::bail!("the scene has no kids; make one with set_kid"),
                all => anyhow::bail!("name the kids, `kids`: there are {}", all.iter().map(|k| format!("{} ({})", k.name, k.id)).collect::<Vec<_>>().join(", ")),
            }
        } else {
            p.kids.clone()
        };
        let ids = refs.iter().map(|r| self.kid_id(scene, r)).collect::<Result<Vec<_>>>()?;
        let angles = if p.angles.is_empty() { vec![30.0] } else { p.angles.clone() };
        ensure!(angles.len() <= MOST && angles.iter().all(|a| a.is_finite()), "give from 1 to {MOST} angles, in degrees");
        let mut shot = Shot { id: u64::MAX, name: String::new(), scene, secs: 5.0, join: Join::Cut, camera: CameraTrack::default(), roles: Vec::new(), look: ShotLook::default() };
        if let Some(t) = &p.lighting {
            shot.look.lighting = Some(named("lighting", t, &LightingPreset::ALL, LightingPreset::label)?);
        }
        if let Some(t) = &p.style {
            shot.look.style = Some(named("style", t, &RenderStyle::ALL, RenderStyle::label)?);
        }
        let doing = p.emote.as_deref().map(|e| self.emote_at(e, p.level)).transpose()?;
        let at = p.at.unwrap_or(0.0);
        ensure!(at.is_finite() && (0.0..=600.0).contains(&at), "`at` is seconds into the emote, up to 600");
        let all: Vec<u64> = self.scene(scene)?.kids.iter().map(|k| k.id).collect();
        for k in all {
            let mine = ids.contains(&k);
            if !mine && p.others {
                continue;
            }
            let mut role = Role::new(k);
            role.hidden = !mine;
            if let (true, Some(pick)) = (mine, &doing) {
                role.acts.push(Act { id: 1, start: 0.0, secs: 600.0, label: pick.label.clone(), clips: pick.clips.clone(), speed: 1.0, looping: true, trim: at, effects: pick.effects });
            }
            shot.roles.push(role);
        }
        let single = ids.len() == 1;
        let width = p.width.unwrap_or(match angles.len() {
            1 => 640,
            2..=4 => 420,
            _ => 320,
        });
        let w = width.clamp(160, 1280) & !1;
        let size = [w, if single { (w * 5 / 4) & !1 } else { (w as f32 / self.project.film.aspect.ratio()).round() as u32 & !1 }];
        let names: Vec<String> = refs.iter().map(ToString::to_string).collect();
        let mut cells = Vec::new();
        for a in &angles {
            let camera: Camera = read(json!({"from": {
                "frame": {"kids": names, "size": p.size.as_deref().unwrap_or("full"), "angle": a, "height": p.height.unwrap_or(0.0)},
                "lens": p.lens.unwrap_or(50.0),
            }}))?;
            shot.camera = self.camera(&shot, &camera)?;
            let side = match a.rem_euclid(360.0).round() as i32 {
                0 => ", front",
                90 => ", its left side",
                180 => ", back",
                270 => ", its right side",
                _ => "",
            };
            cells.push(Cell::new(format!("{a:.0}\u{b0}{side}"), self.still(&shot, size)?));
        }
        let c = self.lib.outfits.clone().context("the closet is not there")?;
        let mut text = String::new();
        for id in &ids {
            let k = self.scene(scene)?.kid(*id).context("the kid is gone")?;
            text.push_str(&format!("{}{}", k.name, Self::outfit_text(&c, k)));
            text.push('\n');
        }
        if let Some(Pick { label, .. }) = &doing {
            text.push_str(&format!("Doing {label}{}.", if at > 0.0 { format!(", {at:.1} s in") } else { String::new() }));
        }
        Ok(Reply { text: text.trim_end().to_owned(), pictures: vec![self.sheet(&cells, size)?] })
    }
}
