//! Print: a kid on a stand as one solid model, checked and written for a slicer.
//!
//! The kid, its moment and every setting live in the project's [`PrintPlan`], so undo covers
//! them. The figure is made again in the background whenever they change.

mod checks;
mod figure;
mod gpu;
mod output;
mod stand;
mod subject;
#[cfg(test)]
mod tests;
mod view;
mod work;

pub use output::Printing;

use super::{Pane, load_dock, store_dock};
use crate::core::prefs::Keys;
use crate::core::{Action, Cx, Letters, Prefs, PrintPlan};
use crate::stage::Stage;
use egui::UiBuilder;
use gpu::Paint;
use serde::{Deserialize, Serialize};
use print::{Font, PrintSettings};
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack};
use ui::icon::{Icon, primary_button};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Figure,
    Stand,
    Checks,
    Export,
}

impl Panel for P {
    const ALL: &'static [Self] = &[P::Figure, P::Stand, P::Checks, P::Export];

    fn title(self) -> &'static str {
        match self {
            P::Figure => "Figure",
            P::Stand => "Stand",
            P::Checks => "Checks",
            P::Export => "Export",
        }
    }

    fn icon(self) -> Icon {
        match self {
            P::Figure => Icon::Kid,
            P::Stand => Icon::Layers,
            P::Checks => Icon::Check,
            P::Export => Icon::Export,
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Figure => "Who is printed, in which moment, how large and how it is made solid",
            P::Stand => "The base under the feet and the name on it",
            P::Checks => "What could go wrong on the printer, shown on the figure",
            P::Export => "Your printer, the file and how much plastic it takes",
        }
    }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(304.0, [Stack::new([P::Figure, P::Stand])]),
        right: Side::new(304.0, [Stack::new([P::Checks]), Stack::new([P::Export])]),
        bottom: Side::new(200.0, []),
        floats: Vec::new(),
    }
}

/// Where a panel goes when it is opened from the menu.
fn home(p: P) -> Edge {
    match p {
        P::Figure | P::Stand => Edge::Left,
        P::Checks | P::Export => Edge::Right,
    }
}

pub struct Print {
    dock: Dock<P>,
    subject: subject::Subject,
    press: work::Press,
    view: view::View,
    output: output::Output,
    /// The letters in use, read once.
    font: Option<(Letters, Font)>,
    picking_font: Option<crate::core::Pick>,
}

impl Print {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            dock: load_dock(prefs, "print", layout()).shut_on_phones(),
            subject: Default::default(),
            press: Default::default(),
            view: Default::default(),
            output: Default::default(),
            font: None,
            picking_font: None,
        }
    }

    /// The plan's settings with the letters filled in.
    fn settings(&mut self, cx: &mut Cx) -> PrintSettings {
        let plan = &cx.session.project.print;
        if self.font.as_ref().is_none_or(|f| f.0 != plan.letters) {
            let font = match &plan.letters {
                Letters::Sans => Font(Some(ui::theme::SEMIBOLD.into())),
                Letters::Plain => Font(None),
                Letters::File(path) => match std::fs::read(path) {
                    Ok(b) => Font(Some(b.into())),
                    Err(e) => {
                        cx.notes.error(format!("{} could not be read, so plain letters are used: {e}", path.display()));
                        Font(None)
                    }
                },
            };
            self.font = Some((plan.letters.clone(), font));
        }
        let mut s = plan.settings.clone();
        s.text.font = self.font.as_ref().map(|f| f.1.clone()).unwrap_or_default();
        s
    }

    fn panel(&mut self, ui: &mut egui::Ui, p: P, cx: &mut Cx, stage: &mut Stage) {
        match p {
            P::Figure => self.figure_panel(ui, cx, stage),
            P::Stand => self.stand_panel(ui, cx),
            P::Checks => self.checks_panel(ui, cx),
            P::Export => self.export_panel(ui, cx),
        }
    }

    fn keys(&mut self, cx: &Cx) {
        if Keys::hit(cx.ctx, &cx.prefs.keys.frame) {
            self.view.frame = true;
        }
        for (key, paint) in [("1", Paint::Colours), ("2", Paint::Plain), ("3", Paint::Overhangs), ("4", Paint::Walls)] {
            if Keys::hit(cx.ctx, key) {
                self.view.paint = paint;
            }
        }
    }
}

impl Pane for Print {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        self.keys(cx);
        self.output.follow(cx);
        if let Some(path) = crate::core::pick::chosen(&mut self.picking_font) {
            cx.session.project.print.letters = Letters::File(path);
        }
        self.subject.follow(cx, stage);
        let settings = self.settings(cx);
        match self.subject.scene.clone() {
            Some(scene) => self.press.follow(cx, &scene, self.subject.version, &settings, &cx.prefs.print.limits()),
            None => self.press.clear(),
        }
        self.pump(cx);
        let area = ui.max_rect();
        // The dock is taken out so panels can use the rest of the section.
        let mut dock = std::mem::replace(&mut self.dock, Dock::new(DockLayout { floats: Vec::new(), ..layout() }));
        let centre = dock.show(ui, area, &mut |ui, p| self.panel(ui, p, cx, stage));
        let mut view = ui.new_child(UiBuilder::new().id_salt("print-view").max_rect(centre));
        view.set_clip_rect(centre);
        self.bed(&mut view, cx, stage);
        dock.show_floats(ui, area, &mut |ui, p| self.panel(ui, p, cx, stage));
        self.dock = dock;
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        ui.add_enabled_ui(self.can_export(), |ui| {
            let r = primary_button(ui, Icon::Export, "Export figure").on_hover_text("Save it for your slicer  Ctrl+E");
            if r.on_disabled_hover_text(self.why_not()).clicked() {
                self.ask_where(cx);
            }
        });
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, _cx: &mut Cx, _stage: &mut Stage) {
        crate::sections::dock_menu(ui, &mut self.dock, home, || Dock::new(layout()).shut_on_phones());
        ui.checkbox(&mut self.view.ruler, "Height beside the figure");
    }

    fn shortcuts(&self, k: &Keys) -> Vec<(String, &'static str)> {
        super::keys_and_moves(&[
            ("Drag", "Turn the view"),
            ("Right-drag", "Slide the view"),
            ("Wheel", "Zoom"),
            (&k.frame, "Frame the figure"),
            ("1", "Show its colours"),
            ("2", "Show the bare shape"),
            ("3", "Show overhangs"),
            ("4", "Show thin walls"),
        ])
    }

    fn export(&mut self, cx: &mut Cx) {
        if self.can_export() {
            self.ask_where(cx);
        }
    }

    fn hint(&self, cx: &Cx, _stage: &Stage) -> String {
        format!("Drag to turn, right-drag to slide, wheel to zoom, {} frames the figure, 1 to 4 change what is painted on it", cx.prefs.keys.frame)
    }

    fn act(&mut self, action: Action, cx: &mut Cx, stage: &mut Stage) {
        if let Action::PrintKid(id) = action {
            let project = &mut cx.session.project;
            let Some(kid) = project.find_kid(id) else { return };
            // What was on the stage a moment ago is what gets printed.
            let moment = (!kid.play.clips.is_empty()).then(|| stage.progress(kid, cx.lib).0);
            let name = kid.name.clone();
            // The stand carries the kid's name unless the user wrote something else.
            let was = subject::kid(project).map(|k| k.name.clone()).unwrap_or_default();
            let text = project.print.settings.text.text.clone();
            project.print = PrintPlan { kid: Some(id), moment, ..project.print.clone() };
            if (text.is_empty() || text == was) && !name.starts_with("Kid ") {
                project.print.settings.text.text = name;
            }
            self.view.frame = true;
        }
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, "print", &mut self.dock);
    }
}
