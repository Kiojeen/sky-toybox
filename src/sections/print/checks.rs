//! What a slicer, or a failed print, would tell you later: each finding says what it means, and
//! shows where when clicked.

use super::Print;
use super::gpu::Paint;
use crate::core::{Cx, Library};
use egui::{Rect, Sense, pos2, vec2};
use print::{BEDS, Note, Report, StandShape};
use ui::icon::{Icon, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{ValueFormat, count, empty_state, hint, property, scroll_body, section_label, slider_row, status_box, StatusKind};

#[derive(Clone, Copy, PartialEq)]
enum How {
    Good,
    /// Worth knowing, no reason to change anything.
    Note,
    Warn,
    Bad,
}

/// What a click on a finding does.
#[derive(Clone, Copy, PartialEq)]
enum Show {
    Nothing,
    Paint(Paint),
    Balance,
    Islands,
    Plate,
}

enum Fix {
    WidenStand,
    Shrink(f32),
    Thicken,
    Post,
}

struct Finding {
    how: How,
    title: String,
    detail: String,
    show: Show,
    fix: Option<(&'static str, Fix)>,
}

impl Print {
    pub(super) fn checks_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(made) = &self.press.made else {
            if let Some(e) = &self.press.error {
                let e = e.clone();
                scroll_body(ui, "print-checks", |ui| status_box(ui, StatusKind::Error, &format!("The figure could not be made: {e}")));
            } else {
                empty_state(ui, Icon::Check, "Nothing to check yet", "The figure is checked as soon as it is made.", None);
            }
            return;
        };
        let (report, checked, figure, settings) = (made.report.clone(), made.checked, made.figure.clone(), made.settings.clone());
        let mut fix = None;
        scroll_body(ui, "print-checks", |ui| {
            let bed = cx.prefs.print.bed();
            for f in findings(&report, checked, bed, &settings, &cx.prefs.print) {
                let (clicked, wants) = finding(ui, &f);
                if clicked {
                    match f.show {
                        Show::Nothing => {}
                        Show::Paint(p) => self.view.show_paint(p),
                        Show::Balance => self.view.balance = !self.view.balance,
                        Show::Islands => self.view.next_island(&report),
                        Show::Plate => self.view.spread = super::view::Spread::Plate,
                    }
                }
                if wants {
                    fix = f.fix.map(|f| f.1);
                }
            }
            if !figure.notes.is_empty() {
                section_label(ui, "What was changed");
                for n in &figure.notes {
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 2.0, palette().text_weak);
                        ui.add(egui::Label::new(Type::Body.weak(say(n, cx.lib))).wrap());
                    });
                }
            }
            section_label(ui, "Limits");
            let l = &mut cx.prefs.print;
            let d = super::output::limits_for(BEDS[bed].resin);
            slider_row(ui, "Supports", &mut l.overhang, 20.0..=80.0, d.0, ValueFormat::DEGREES);
            slider_row(ui, "Thin below", &mut l.thin, 0.2..=2.0, d.1, super::figure::TENTH);
            slider_row(ui, "Layers", &mut l.layer, 0.02..=0.4, d.2, super::figure::HUNDREDTH);
            hint(ui, "Faces leaning out further than the first need supports. Choosing a printer sets all three.");
            section_label(ui, "The solid");
            let (lo, hi) = figure.assembled.bounds();
            let size = hi - lo;
            property(ui, "Size", format!("{:.0} \u{d7} {:.0} \u{d7} {:.0} mm", size.x, size.y, size.z));
            property(ui, "Volume", format!("{:.1} cm\u{b3}", report.material.volume_cm3));
            let t: usize = report.pieces.iter().map(|p| p.topology.triangles).sum();
            property(ui, "Triangles", count(t));
            if report.pieces.len() > 1 {
                property(ui, "Pieces", report.pieces.len().to_string());
            }
        });
        if let Some(f) = fix {
            let built = figure.stand_diameter;
            let s = &mut cx.session.project.print.settings;
            match f {
                Fix::WidenStand => s.stand.diameter = Some((built * 1.25).ceil()),
                Fix::Shrink(k) => s.height = (s.height * k).floor().max(20.0),
                Fix::Thicken => s.min_wall = ((cx.prefs.print.thin + 0.2) * 10.0).ceil() / 10.0,
                Fix::Post => s.post.mode = print::PostMode::On,
            }
        }
    }
}

fn findings(r: &Report, checked: bool, bed: usize, s: &print::PrintSettings, limits: &super::Printing) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |how, title: String, detail: String, show, fix| out.push(Finding { how, title, detail, show, fix });
    if r.watertight() {
        add(How::Good, "One closed solid".into(), "No holes, every edge between two faces.".into(), Show::Nothing, None);
    } else {
        let t: usize = r.pieces.iter().map(|p| p.topology.open_edges + p.topology.crowded_edges + p.topology.flipped_edges).sum();
        add(How::Bad, "The solid has faults".into(), format!("{t} edges do not close. Another detail or height usually helps."), Show::Nothing, None);
    }
    let b = &r.balance;
    let alone = s.stand.shape == StandShape::None;
    if b.margin_mm <= 0.0 {
        let fix = if alone { None } else { Some(("Widen the stand", Fix::WidenStand)) };
        let why = if alone { "Its weight is beside its feet. Give it a stand." } else { "Its weight is beside the stand." };
        add(How::Bad, "Falls over".into(), why.into(), Show::Balance, fix);
    } else if b.tip_angle_deg < 8.0 {
        let fix = if alone { None } else { Some(("Widen the stand", Fix::WidenStand)) };
        add(How::Warn, "Stands, but tips easily".into(), format!("It falls when tilted by {:.0}\u{b0}.", b.tip_angle_deg), Show::Balance, fix);
    } else {
        add(How::Good, "Stands by itself".into(), format!("Can be tilted by {:.0}\u{b0} before it falls.", b.tip_angle_deg), Show::Balance, None);
    }
    let printer = &BEDS[bed];
    if let Some(fit) = r.beds.iter().find(|f| f.bed == bed) {
        if fit.one_plate {
            add(How::Good, format!("Fits the {}", printer.name), "All of it on one plate.".into(), Show::Plate, None);
        } else if fit.fits {
            add(How::Note, format!("Fits the {}", printer.name), "Needs more than one plate.".into(), Show::Plate, None);
        } else {
            let k = r
                .pieces
                .iter()
                .map(|p| {
                    let flat = |w: f32, d: f32| (w / p.size.x).min(d / p.size.y);
                    let [w, d, h] = printer.size;
                    flat(w, d).max(flat(d, w)).min(h / p.size.z)
                })
                .fold(1.0f32, f32::min);
            add(How::Bad, format!("Too large for the {}", printer.name), "Make it smaller, or cut it into pieces.".into(), Show::Plate, Some(("Make it fit", Fix::Shrink(k * 0.98))));
        }
    }
    let area: f32 = r.pieces.iter().map(|p| p.overhang_area_mm2).sum();
    if area < 20.0 {
        add(How::Good, "Prints without supports".into(), format!("Nothing leans out further than {:.0}\u{b0}.", limits.overhang), Show::Paint(Paint::Overhangs), None);
    } else {
        add(How::Note, "Needs supports".into(), format!("{:.1} cm\u{b2} lean out further than {:.0}\u{b0}. Turn supports on in the slicer.", area / 100.0, limits.overhang), Show::Paint(Paint::Overhangs), None);
    }
    if !checked {
        add(How::Note, "Measuring walls\u{2026}".into(), "And looking for parts that begin in mid-air.".into(), Show::Nothing, None);
        return out;
    }
    let total: f32 = r.pieces.iter().map(|p| p.area_mm2).sum::<f32>().max(1e-3);
    let thin = r.pieces.iter().map(|p| p.thin_share * p.area_mm2).sum::<f32>() / total;
    let least = r.pieces.iter().map(|p| p.thinnest_mm).fold(f32::MAX, f32::min);
    // A fine grid shows every cloth rim running out to a point; half a per cent of the surface is
    // that and nothing a printer would skip.
    if thin < 0.005 {
        add(How::Good, "Walls are thick enough".into(), format!("Hardly anything is under {:.1} mm.", limits.thin), Show::Paint(Paint::Walls), None);
    } else {
        let fix = (s.min_wall < limits.thin + 0.15).then_some(("Thicken", Fix::Thicken));
        add(if thin > 0.02 { How::Warn } else { How::Note }, "Thin walls".into(), format!("{:.1}% of the surface is under {:.1} mm, the thinnest {:.1} mm.", thin * 100.0, limits.thin, least), Show::Paint(Paint::Walls), fix);
    }
    let islands: usize = r.pieces.iter().map(|p| p.islands.len()).sum();
    match islands {
        0 => add(How::Good, "Nothing begins in mid-air".into(), "Every part grows out of one below it.".into(), Show::Nothing, None),
        n => {
            let what = if n == 1 { "One part begins in mid-air".into() } else { format!("{n} parts begin in mid-air") };
            add(How::Note, what, "Supports have to hold them. Click to go from one to the next.".into(), Show::Islands, None);
        }
    }
    if matches!(s.post.mode, print::PostMode::Off) && b.margin_mm <= 0.0 {
        add(How::Note, "The post is off".into(), "A post would carry a kid that is not on its feet.".into(), Show::Nothing, Some(("Use a post", Fix::Post)));
    }
    out
}

/// One finding: clicked, and its button clicked.
fn finding(ui: &mut egui::Ui, f: &Finding) -> (bool, bool) {
    let p = palette();
    let (icon, ink) = match f.how {
        How::Good => (Icon::Check, p.success()),
        How::Note => (Icon::Info, p.text_weak),
        How::Warn => (Icon::Warning, p.warn()),
        How::Bad => (Icon::Warning, p.error()),
    };
    let w = ui.available_width();
    let text_w = w - 30.0 - space::S;
    let detail = ui.painter().layout(f.detail.clone(), Type::Caption.font(), p.text_weak, text_w);
    let button = if f.fix.is_some() { 28.0 } else { 0.0 };
    let h = 30.0 + detail.size().y + 6.0 + button;
    let sense = if f.show == Show::Nothing { Sense::hover() } else { Sense::click() };
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, f.show != Show::Nothing, &f.title));
    if f.show != Show::Nothing && (resp.hovered() || resp.has_focus()) {
        ui.painter().rect_filled(r, 4.0, p.widget);
    }
    paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.top() + 17.0), vec2(16.0, 16.0)), icon, ink);
    ui.painter().text(pos2(r.left() + 30.0, r.top() + 17.0), egui::Align2::LEFT_CENTER, &f.title, Type::Strong.font(), p.text);
    ui.painter().galley(pos2(r.left() + 30.0, r.top() + 28.0), detail, p.text_weak);
    let mut wants = false;
    if let Some((label, _)) = &f.fix {
        let at = Rect::from_min_size(pos2(r.left() + 30.0, r.bottom() - 28.0), vec2(text_w, 24.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(*label));
        child.horizontal(|ui| wants = ui.button(*label).clicked());
    }
    let resp = match f.show {
        Show::Nothing => resp,
        Show::Paint(_) => resp.on_hover_text("Show it on the figure"),
        Show::Balance => resp.on_hover_text("Show its balance point"),
        Show::Islands => resp.on_hover_text("Go to the next one"),
        Show::Plate => resp.on_hover_text("Show the plate"),
    };
    (resp.clicked(), wants)
}

/// A note with the closet's names for things instead of the game's.
fn say(n: &Note, lib: &Library) -> String {
    let named = |raw: &String| {
        lib.outfits
            .as_ref()
            .and_then(|c| c.items.get(*c.by_name.get(raw)?))
            .map_or_else(|| raw.clone(), |it| it.display_name.clone())
    };
    let mut n = n.clone();
    if let Note::LeftOut { name } | Note::Connected { name, .. } | Note::Removed { name, .. } = &mut n {
        *name = named(name);
    }
    format!("{n}.")
}
