//! The printer, the file and how much plastic it takes.

use super::Print;
use super::subject;
use crate::core::jobs::{Job, take};
use crate::core::pick::{self, Pick};
use crate::core::Cx;
use egui::vec2;
use serde::{Deserialize, Serialize};
use sky_print::{BEDS, CheckSettings, ExportSettings, Format, write};
use sky_ui::icon::Icon;
use sky_ui::palette;
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{ValueFormat, empty_state, hint, property, row, scroll_body, section_label, slider_row, toggle_row};
use std::path::PathBuf;

/// What the app remembers about the user's printer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Printing {
    /// By name, so that a longer list does not change the choice.
    pub printer: String,
    pub format: Format,
    /// One file per piece.
    pub separate: bool,
    /// Degrees from upright that print without supports.
    pub overhang: f32,
    /// Walls under this are marked, in mm.
    pub thin: f32,
    pub layer: f32,
    /// Share of the inside that is filled.
    pub infill: f32,
}

impl Default for Printing {
    fn default() -> Self {
        let (overhang, thin, layer) = limits_for(false);
        Self { printer: BEDS[1].name.into(), format: Format::ThreeMf, separate: false, overhang, thin, layer, infill: 0.15 }
    }
}

/// Usual limits: overhang in degrees, thinnest wall and layer height in mm. Plastic thread has
/// a 0.4 mm nozzle and needs two lines to a wall; resin draws much finer.
pub fn limits_for(resin: bool) -> (f32, f32, f32) {
    if resin { (45.0, 0.5, 0.05) } else { (50.0, 0.8, 0.2) }
}

impl Printing {
    pub fn bed(&self) -> usize {
        BEDS.iter().position(|b| b.name == self.printer).unwrap_or(1)
    }

    pub fn limits(&self) -> CheckSettings {
        CheckSettings { overhang_limit: self.overhang, min_wall: self.thin, layer_height: self.layer, infill: self.infill, ..CheckSettings::default() }
    }
}

#[derive(Default)]
pub struct Output {
    pick: Option<Pick>,
    target: Option<PathBuf>,
    job: Option<Job<Vec<PathBuf>>>,
}

impl Output {
    pub fn follow(&mut self, cx: &mut Cx) {
        if let Some(p) = pick::chosen(&mut self.pick) {
            self.target = Some(p);
        }
        match take(&mut self.job) {
            Some(Ok(files)) => {
                let Some(first) = files.first() else { return };
                let name = first.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let text = if files.len() > 1 { format!("Exported {name} and {} more", files.len() - 1) } else { format!("Exported {name}") };
                cx.notes.saved(text, first.clone());
            }
            Some(Err(e)) => cx.notes.error(format!("The figure was not saved: {e:#}")),
            None => {}
        }
    }
}

fn says(f: Format) -> (&'static str, &'static str) {
    match f {
        Format::ThreeMf => ("3MF", "Shape, colours and each piece by itself"),
        Format::Stl => ("STL", "Shape only. Opens in every slicer"),
        Format::Obj => ("OBJ", "Shape and colours, for printing services"),
    }
}

impl Print {
    pub(super) fn can_export(&self) -> bool {
        self.press.is_current() && self.output.pick.is_none() && self.output.job.is_none() && self.output.target.is_none()
    }

    pub(super) fn why_not(&self) -> &'static str {
        if self.press.error.is_some() {
            "The figure could not be made"
        } else if self.output.job.is_some() {
            "It is being written"
        } else if self.press.made.is_none() && self.press.busy().is_none() {
            "There is no figure yet"
        } else {
            "The figure is still being made"
        }
    }

    /// Asks where to save the figure.
    pub(super) fn ask_where(&mut self, cx: &mut Cx) {
        let name = subject::kid(&cx.session.project).map_or("Figure", |k| k.name.as_str());
        let dir = cx.prefs.exports();
        let _ = std::fs::create_dir_all(&dir);
        let f = cx.prefs.print.format;
        let ext: &'static [&'static str] = match f {
            Format::ThreeMf => &["3mf"],
            Format::Stl => &["stl"],
            Format::Obj => &["obj"],
        };
        let to = dir.join(format!("{}.{}", sky_data::paths::safe_file_name(name), f.extension()));
        self.output.pick = Some(Pick::save(cx.ctx, &to, "Export the figure", Some((says(f).0, ext))));
    }

    /// Writes the figure once a place was chosen.
    fn write(&mut self, cx: &mut Cx) {
        if !self.press.is_current() {
            return;
        }
        let Some(made) = &self.press.made else { return };
        let Some(to) = self.output.target.take() else { return };
        let figure = made.figure.clone();
        let p = &cx.prefs.print;
        let [w, d, _] = BEDS[p.bed()].size;
        let s = ExportSettings { format: p.format, bed: [w, d], separate: p.separate };
        self.output.job = Some(Job::start(cx.jobs, cx.ctx, "Writing the figure", move |_| write(&figure, &to, &s)));
    }

    /// For tests: exports without asking.
    #[cfg(test)]
    pub(super) fn export_to(&mut self, path: PathBuf) {
        self.output.target = Some(path);
    }

    pub(super) fn pump(&mut self, cx: &mut Cx) {
        if self.output.target.is_some() {
            self.write(cx);
        }
    }

    pub(super) fn export_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        if self.press.made.is_none() {
            empty_state(ui, Icon::Print, "No figure yet", "It can be exported as soon as it is made.", None);
            return;
        }
        scroll_body(ui, "print-export", |ui| {
            let l = &mut cx.prefs.print;
            section_label(ui, "Printer");
            let now = l.bed();
            let mut to = now;
            let w = ui.available_width();
            egui::ComboBox::from_id_salt("printer").width(w).selected_text(BEDS[now].name).show_ui(ui, |ui| {
                for resin in [false, true] {
                    ui.label(Type::Caption.weak(if resin { "Resin" } else { "Plastic thread" }));
                    for (i, b) in BEDS.iter().enumerate().filter(|(_, b)| b.resin == resin) {
                        ui.selectable_value(&mut to, i, b.name);
                    }
                }
            });
            let [x, y, z] = BEDS[now].size;
            hint(ui, format!("Prints up to {x:.0} \u{d7} {y:.0} \u{d7} {z:.0} mm. Pick one of the same size if yours is missing."));
            if to != now {
                l.printer = BEDS[to].name.into();
                if BEDS[to].resin != BEDS[now].resin {
                    (l.overhang, l.thin, l.layer) = limits_for(BEDS[to].resin);
                }
            }
            section_label(ui, "File");
            let p = palette();
            for f in Format::ALL {
                let (name, about) = says(f);
                let (r, resp) = row(ui, l.format == f, 40.0);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, l.format == f, name));
                ui.painter().text(r.left_top() + vec2(space::S, 4.0), egui::Align2::LEFT_TOP, name, Type::Strong.font(), p.text);
                sky_ui::widgets::paint_text(ui.painter(), r.left_bottom() + vec2(space::S, -11.0), about, Type::Caption.font(), p.text_weak, r.width() - 2.0 * space::S);
                if resp.clicked() {
                    l.format = f;
                }
            }
            let Some(made) = &self.press.made else { return };
            if made.report.pieces.len() > 1 && l.format != Format::ThreeMf {
                toggle_row(ui, "One file for each piece", &mut l.separate);
            }
            section_label(ui, "Material");
            let m = &made.report.material;
            if BEDS[now].resin {
                property(ui, "Resin", format!("{:.0} ml, {:.0} g", m.volume_cm3, m.solid_resin_g));
                hint(ui, "Without supports.");
            } else {
                slider_row(ui, "Infill", &mut l.infill, 0.0..=1.0, 0.15, ValueFormat::PERCENT);
                property(ui, "Plastic", format!("{:.0} g, {:.1} m of 1.75 mm PLA", m.filament_g, m.filament_m));
                hint(ui, "An estimate, without supports. The slicer knows exactly.");
            }
        });
    }
}
