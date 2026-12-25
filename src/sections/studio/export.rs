//! Writing the kid or the whole scene as a model for other programs.

use crate::core::jobs::{Job, take};
use crate::core::pick::{self, Pick};
use crate::core::Cx;
use crate::stage::exchange::ExportParts;
use crate::stage::{Show, Stage};
use egui::{Align, Layout, vec2};
use exchange::BlendStyles;
use exchange::export::{ExportFormat, Exported, export_scene_watched};
use render::stage::realm::light_level;
use ui::icon::{Icon, icon_button, primary_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{hint, paint_text, row, section_label, segmented, toggle_row};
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
        ExportFormat::BlenderBundle => ("Blender (.blend)", "The whole scene, in every render style or just one. Needs Blender 5"),
        ExportFormat::ObjMtl => ("OBJ (.obj)", "Plain meshes and textures, without a skeleton"),
        ExportFormat::ColladaDae => ("COLLADA (.dae)", "For older programs"),
    }
}

/// A `.blend` is written by Blender itself, which no phone has.
fn is_here(f: ExportFormat) -> bool {
    !phone::HERE || f != ExportFormat::BlenderBundle
}

/// What becomes of the scene's render style in this format, and where to find it.
fn style_says(f: ExportFormat, style: &str, styles: BlendStyles) -> String {
    if f == ExportFormat::BlenderBundle {
        match styles {
            BlendStyles::All => format!("Opens in “{style}”. To switch in Blender: Scene tab › Custom Properties › style."),
            BlendStyles::Chosen => format!("Only “{style}” goes in the file, which makes it smaller and quicker to open. Nothing to switch."),
        }
    } else {
        format!(
            "{} files can't hold render styles, so “{style}” stays behind: you get the models with their own colours and textures.{}",
            f.extension().to_uppercase(),
            if is_here(ExportFormat::BlenderBundle) { " Pick Blender to keep the look." } else { "" }
        )
    }
}

impl Export {
    /// Asks how to export. From World the level is what is meant, so it is in the file.
    pub fn ask(&mut self, whole: bool) {
        self.open = true;
        self.parts.scenery = whole;
    }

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
                Err(e) if e.to_string() == "cancelled" => cx.notes.info("The export was stopped"),
                Err(e) => cx.notes.error(format!("The export failed: {e:#}")),
            }
        }
        if !self.open {
            return;
        }
        let p = palette();
        let mut go = false;
        let blend = &mut cx.prefs.blend_styles;
        let style = cx.session.project.scene().style.label();
        let level = cx.session.project.scene().level.is_some();
        let busy = self.pick.is_some() || self.job.is_some();
        let mut open = self.open;
        let m = ui::form::dialog_with(cx.ctx, "export", 440.0, |ui| {
            ui.horizontal(|ui| {
                ui.label(Type::Title.text("Export a model"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, "Close  Esc").clicked() {
                        open = false;
                    }
                });
            });
            section_label(ui, "Format");
            for f in ExportFormat::ALL.into_iter().filter(|f| is_here(*f)) {
                let (name, about) = says(f);
                let (r, resp) = row(ui, self.format == f, 44.0);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, self.format == f, name));
                ui.painter().text(r.left_top() + vec2(space::M, 6.0), egui::Align2::LEFT_TOP, name, Type::Strong.font(), p.text);
                paint_text(ui.painter(), r.left_bottom() + vec2(space::M, -13.0), about, Type::Caption.font(), p.text_weak, r.width() - space::M * 2.0);
                if resp.clicked() {
                    self.format = f;
                }
            }
            section_label(ui, "Include");
            toggle_row(ui, if level { "The level, props and other kids" } else { "Props, scenery and other kids" }, &mut self.parts.scenery);
            ui.add_enabled_ui(self.format != ExportFormat::ObjMtl, |ui| toggle_row(ui, "Skeleton, for posing and animating", &mut self.parts.skeleton));
            toggle_row(ui, "Textures", &mut self.parts.textures);
            hint(ui, "The kid is exported in the pose it has now.");
            section_label(ui, "Render style");
            if self.format == ExportFormat::BlenderBundle {
                segmented(ui, blend, &[(BlendStyles::All, "All styles"), (BlendStyles::Chosen, "Only the one in use")]);
            }
            hint(ui, style_says(self.format, style, *blend));
        }, |ui, ()| {
            ui.add_space(space::M);
            ui.add_enabled_ui(!busy, |ui| go = primary_button(ui, Icon::Export, "Choose where to save").clicked());
        });
        self.open = open;
        if m.should_close() {
            self.open = false;
        }
        if go {
            self.open = false;
            let scene = cx.session.project.scene();
            let level = scene.level.as_ref().filter(|_| self.parts.scenery).map(|l| cx.lib.levels.iter().find(|i| i.id == l.id).map_or(l.id.clone(), |i| i.title.clone()));
            let name = level.or_else(|| cx.session.project.kid().map(|k| k.name.clone())).unwrap_or_else(|| "Sky scene".into());
            let name = data::paths::safe_file_name(&name);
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
        let open = cx.session.project.scene();
        let mut scene = match stage.export_scene(cx.lib, open, show, self.parts) {
            Ok(s) => s,
            Err(e) => return cx.notes.error(format!("The export failed: {e:#}")),
        };
        scene.blend_styles = cx.prefs.blend_styles;
        let level = stage.level_source(cx.gpu, cx.lib, open, show, self.parts);
        let (format, textures) = (self.format, self.parts.textures);
        let label = if format == ExportFormat::BlenderBundle { "Building the Blender file" } else { "Exporting the model" };
        self.job = Some(Job::start(cx.jobs, cx.ctx, label, move |progress| {
            let mut unlit = None;
            if let Some(level) = &level
                && let Err(e) = light_level(&mut scene, level, format == ExportFormat::BlenderBundle, progress)
            {
                progress.check_cancelled()?;
                unlit = Some(format!("The level's own light could not be read: {e:#}"));
            }
            let mut done = export_scene_watched(&scene, format, &target, textures, progress)?;
            if let Some(unlit) = unlit {
                done.note = Some(done.note.map_or(unlit.clone(), |n| format!("{n}. {unlit}")));
            }
            Ok(done)
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::project::LevelRef;
    use crate::core::{Action, Section};
    use crate::dev::{SIZES, Window};

    fn export(w: &mut Window) -> &mut Export {
        &mut w.app.sections.studio.panels.export
    }

    fn note(w: &Window) -> String {
        w.app.notes.message.as_ref().map_or(String::new(), |m| m.text.clone())
    }

    #[test]
    fn the_dialog_says_what_becomes_of_the_render_style() {
        for (tag, size) in SIZES {
            let Some(mut w) = Window::open("export dialog", size) else { return };
            w.app.actions.push(Action::Go(Section::Avatar));
            w.settle();
            w.hit("Export");
            let style = w.app.session.project.scene().style.label();
            for f in ExportFormat::ALL {
                w.hit(says(f).0);
                assert_eq!(export(&mut w).format, f);
                assert!(w.find(&style_says(f, style, BlendStyles::All)).is_some(), "{f:?}");
                w.shot(&format!("export-{}-{tag}", f.extension()));
            }
            // Blender alone can keep all styles or one, and the choice is remembered.
            w.hit(says(ExportFormat::BlenderBundle).0);
            w.hit("Only the one in use");
            assert_eq!(w.app.prefs.blend_styles, BlendStyles::Chosen);
            assert!(w.find(&style_says(ExportFormat::BlenderBundle, style, BlendStyles::Chosen)).is_some());
            w.shot(&format!("export-blend-one-style-{tag}"));
            w.hit(says(ExportFormat::Glb).0);
            assert!(w.find("Only the one in use").is_none(), "other formats have no styles to choose");
            w.hit(says(ExportFormat::BlenderBundle).0);
            w.hit("All styles");
            assert_eq!(w.app.prefs.blend_styles, BlendStyles::All);
            let bottom = w.find("Choose where to save").expect("the button").y;
            assert!(bottom < size[1], "the dialog fits the window: {bottom}");
        }
    }

    #[test]
    fn a_level_is_saved_from_the_dialog_and_stopping_leaves_nothing() {
        let Some(mut w) = Window::open("export job", [1280.0, 720.0]) else { return };
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests/export dialog");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        w.app.actions.push(Action::Go(Section::Avatar));
        w.settle();
        w.app.session.project.scene_mut().level = Some(LevelRef::new("CandleSpace"));
        w.settle();

        // The extension is added when the name has none.
        export(&mut w).parts.scenery = true;
        export(&mut w).target = Some(dir.join("Home"));
        w.settle();
        assert!(dir.join("Home.glb").is_file(), "{}", note(&w));
        assert_eq!(w.app.notes.file, Some(dir.join("Home.glb")));

        export(&mut w).format = ExportFormat::BlenderBundle;
        export(&mut w).target = Some(dir.join("Stopped.blend"));
        w.frames(3);
        export(&mut w).job.as_ref().expect("a job").cancel();
        let start = std::time::Instant::now();
        while export(&mut w).job.is_some() {
            assert!(start.elapsed().as_secs() < 20, "stops soon");
            w.frame();
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        assert!(note(&w).contains("The export was stopped"), "{}", note(&w));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["Home.glb"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
