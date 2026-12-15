//! Writing the kid or the whole scene as a model for other programs.

use crate::core::jobs::{Job, take};
use crate::core::pick::{self, Pick};
use crate::core::Cx;
use crate::stage::exchange::ExportParts;
use crate::stage::{Show, Stage};
use egui::{Align, Layout, Modal, vec2};
use sky_exchange::export::{ExportFormat, Exported, export_scene_to};
use sky_ui::icon::{Icon, icon_button, primary_button};
use sky_ui::palette;
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{hint, row, section_label, toggle_row};
use std::path::PathBuf;

pub struct Export {
    pub open: bool,
    format: ExportFormat,
    parts: ExportParts,
    pick: Option<Pick>,
    target: Option<PathBuf>,
    job: Option<Job<Exported>>,
}

impl Default for Export {
    fn default() -> Self {
        Self { open: false, format: ExportFormat::Glb, parts: ExportParts::default(), pick: None, target: None, job: None }
    }
}

fn says(f: ExportFormat) -> (&'static str, &'static str) {
    match f {
        ExportFormat::Glb => ("glTF (.glb)", "One file that opens almost everywhere: Blender, Unity, web viewers"),
        ExportFormat::FbxBinary => ("FBX (.fbx)", "For Unity, Unreal, Maya and 3ds Max"),
        ExportFormat::BlenderBundle => ("Blender (.blend)", "Ready to render, with lights and camera. Needs Blender installed"),
        ExportFormat::ObjMtl => ("OBJ (.obj)", "Plain meshes and textures, without a skeleton"),
        ExportFormat::ColladaDae => ("COLLADA (.dae)", "For older programs"),
    }
}

impl Export {
    pub fn show(&mut self, cx: &mut Cx) {
        if let Some(to) = pick::chosen(&mut self.pick) {
            self.target = Some(to);
        }
        if let Some(done) = take(&mut self.job) {
            match done {
                Ok(e) => {
                    let name = e.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let more = e.note.map_or(String::new(), |n| format!(". {n}"));
                    cx.notes.saved(format!("Exported {name}{more}"), e.path);
                }
                Err(e) => cx.notes.error(format!("The export failed: {e:#}")),
            }
        }
        if !self.open {
            return;
        }
        let p = palette();
        let frame = egui::Frame::new().fill(p.region).stroke(egui::Stroke::new(1.0, p.outline)).corner_radius(6.0).inner_margin(space::L);
        let mut go = false;
        let m = Modal::new(egui::Id::unique("export")).frame(frame).show(cx.ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.label(Type::Title.text("Export a model"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, "Close  Esc").clicked() {
                        self.open = false;
                    }
                });
            });
            section_label(ui, "Format");
            for f in ExportFormat::ALL {
                let (name, about) = says(f);
                let (r, resp) = row(ui, self.format == f, 44.0);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, self.format == f, name));
                ui.painter().text(r.left_top() + vec2(space::M, 6.0), egui::Align2::LEFT_TOP, name, Type::Strong.font(), p.text);
                ui.painter().text(r.left_bottom() + vec2(space::M, -6.0), egui::Align2::LEFT_BOTTOM, about, Type::Caption.font(), p.text_weak);
                if resp.clicked() {
                    self.format = f;
                }
            }
            section_label(ui, "Include");
            toggle_row(ui, "Props, scenery and other kids", &mut self.parts.scenery);
            ui.add_enabled_ui(self.format != ExportFormat::ObjMtl, |ui| toggle_row(ui, "Skeleton, for posing and animating", &mut self.parts.skeleton));
            toggle_row(ui, "Textures", &mut self.parts.textures);
            hint(ui, "The kid is exported in the pose it has now.");
            ui.add_space(space::M);
            let busy = self.pick.is_some() || self.job.is_some();
            ui.add_enabled_ui(!busy, |ui| go = primary_button(ui, Icon::Export, "Choose where to save").clicked());
        });
        if m.should_close() {
            self.open = false;
        }
        if go {
            self.open = false;
            let name = sky_data::paths::safe_file_name(cx.session.project.kid().map_or("Sky scene", |k| k.name.as_str()));
            let dir = cx.prefs.exports();
            let _ = std::fs::create_dir_all(&dir);
            let to = dir.join(format!("{name}.{}", self.format.extension()));
            let ext: &'static [&'static str] = match self.format {
                ExportFormat::Glb => &["glb"],
                ExportFormat::FbxBinary => &["fbx"],
                ExportFormat::BlenderBundle => &["blend"],
                ExportFormat::ObjMtl => &["obj"],
                ExportFormat::ColladaDae => &["dae"],
            };
            self.pick = Some(Pick::save(cx.ctx, &to, "Export a model", Some((says(self.format).0, ext))));
        }
    }

    /// Writes the file once a place was chosen, from what the view shows now.
    pub fn work(&mut self, cx: &mut Cx, stage: &Stage, show: Option<&Show>) {
        let Some(show) = show else { return };
        let Some(mut target) = self.target.take() else { return };
        if target.extension().is_none_or(|e| !e.eq_ignore_ascii_case(self.format.extension())) {
            target.as_mut_os_string().push(format!(".{}", self.format.extension()));
        }
        let scene = match stage.export_scene(cx.lib, cx.session.project.scene(), show, self.parts) {
            Ok(s) => s,
            Err(e) => return cx.notes.error(format!("The export failed: {e:#}")),
        };
        let (format, textures) = (self.format, self.parts.textures);
        let label = if format == ExportFormat::BlenderBundle { "Building the Blender file" } else { "Exporting the model" };
        self.job = Some(Job::start(cx.jobs, cx.ctx, label, move |_| export_scene_to(&scene, format, &target, textures)));
    }
}
