//! Whether a kid would print: the checks of the Print section, run on a kid of a scene.

use super::rpc::Reply;
use super::{Director, Ref};
use crate::stage::figure::Hold;
use anyhow::{Context as _, Result, ensure};
use data::game::Progress;
use serde::Deserialize;
use std::fmt::Write as _;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrintCheck {
    scene: Option<Ref>,
    kid: Ref,
    /// Height of the figure in mm, without the stand; the project's print setting (100 if never set) if left out.
    height_mm: Option<f32>,
    /// How far along its emote the kid is held, 0 to 1.
    moment: Option<f32>,
    /// The words on the stand; none if left out.
    stand_text: Option<String>,
}

impl Director {
    pub fn print_check(&mut self, p: PrintCheck) -> Result<Reply> {
        let scene = self.scene_or_only(p.scene.as_ref())?;
        let id = self.kid_id(scene, &p.kid)?;
        let kid = self.scene(scene)?.kid(id).context("the kid is gone")?.clone();
        let mut settings = self.project.print.settings.clone();
        if let Some(h) = p.height_mm {
            ensure!((20.0..=400.0).contains(&h), "the figure is from 20 to 400 mm tall");
            settings.height = h;
        }
        if let Some(t) = p.stand_text {
            settings.text.text = t;
        }
        settings.text.font = print::Font(Some(ui::theme::SEMIBOLD.into()));
        let moment = p.moment.unwrap_or(kid.play.paused.unwrap_or(0.0));
        ensure!((0.0..=1.0).contains(&moment), "`moment` is from 0 to 1");
        let wind = self.project.print.wind.then(|| self.scene(scene).map(|s| s.wind)).transpose()?;
        let held = self.stage.hold(&self.gpu, &mut self.lib, &self.project, &kid, &Hold { moment, wind }, [168, 220], true)?;
        let shape = held.scene.context("the kid's shape could not be taken")?;
        let progress = Progress::default();
        let figure = print::solidify(&shape, &settings, &progress)?;
        let limits = self.prefs.print.limits();
        let r = print::check(&figure, &limits, &progress)?;
        let bed = &print::BEDS[self.prefs.print.bed()];
        let mut out = format!("{} as a figure {:.0} mm tall, in {} piece{}. Limits: overhang {:.0}\u{b0}, walls {:.1} mm, layers {:.2} mm.", kid.name, settings.height, r.pieces.len(), if r.pieces.len() == 1 { "" } else { "s" }, limits.overhang_limit, limits.min_wall, limits.layer_height);
        for n in &figure.notes {
            let _ = write!(out, "\n  The job {n}.");
        }
        for p in &r.pieces {
            let t = &p.topology;
            let _ = write!(
                out,
                "\n  {}: {:.0} x {:.0} x {:.0} mm. {}. Overhangs {:.0} mm\u{b2}; thinnest wall {:.2} mm, {:.1}% thinner than {:.1} mm; {} spots start in mid-air.",
                p.name,
                p.size.x,
                p.size.y,
                p.size.z,
                if t.is_manifold() { "Watertight".to_owned() } else { format!("Not watertight: {} open edges, {} crowded, {} flipped, {} pinched, {} degenerate", t.open_edges, t.crowded_edges, t.flipped_edges, t.pinched_vertices, t.degenerate) },
                p.overhang_area_mm2,
                p.thinnest_mm,
                p.thin_share * 100.0,
                limits.min_wall,
                p.islands.len()
            );
        }
        let b = &r.balance;
        let _ = write!(out, "\n  {}: the centre of mass is {:.1} mm {} the edge of what touches the ground; it tips at {:.0}\u{b0}.", if r.stands() { "It stands" } else { "It falls over" }, b.margin_mm.abs(), if r.stands() { "inside" } else { "outside" }, b.tip_angle_deg);
        let m = &r.material;
        let _ = write!(out, "\n  Material: {:.1} cm\u{b3}; {:.0} g of plastic with skin and {:.0}% infill ({:.1} m of thread), {:.0} g solid resin.", m.volume_cm3, m.filament_g, limits.infill * 100.0, m.filament_m, m.solid_resin_g);
        if let Some(f) = r.beds.iter().find(|f| print::BEDS[f.bed].name == bed.name) {
            let _ = write!(out, "\n  On {}: {}.", bed.name, if f.one_plate { "everything fits on one plate" } else if f.fits { "each piece fits, not all on one plate" } else { "a piece is too large" });
        }
        let fine = r.watertight() && r.stands() && r.pieces.iter().all(|p| p.islands.is_empty());
        out.push_str(if fine { "\nNo problems found." } else { "\nSome checks failed; raise the height, give it a stand, or choose another moment of the emote." });
        Ok(out.into())
    }
}
