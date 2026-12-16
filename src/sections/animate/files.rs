//! Animations in and out of files.

use crate::core::jobs::{Job, take};
use crate::core::pick::{self, Pick};
use crate::core::project::own_play;
use crate::core::{Cx, Project};
use crate::stage::Stage;
use data::kid::motion::{Base, BaseKind, EXTENSION, MAX_FRAMES, Motion, RATE};
use egui::{Align, Layout, Modal, vec2};
use exchange::export::{ExportFormat, export_scene_watched, write_bvh};
use exchange::import::{Moves, load_moves};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ui::icon::{Icon, icon_button, primary_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{dialog_frame, hint, row, section_label};

/// What can be brought in.
const READS: &[&str] = &[EXTENSION, "glb", "gltf", "bvh"];
/// The largest animation of this app's that is read, in bytes.
const MAX_OWN: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Format {
    #[default]
    Own,
    Glb,
    Bvh,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::Own, Self::Glb, Self::Bvh];

    pub fn says(self) -> (&'static str, &'static str) {
        match self {
            Self::Own => ("Sky Toybox animation (.toyanim)", "To share or keep: every pose can still be changed"),
            Self::Glb => ("glTF (.glb)", "The kid in its outfit with the movement: Blender, Unity, Godot"),
            Self::Bvh => ("Motion capture (.bvh)", "Only the movement, for other characters"),
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Own => EXTENSION,
            Self::Glb => "glb",
            Self::Bvh => "bvh",
        }
    }
}

/// What came out of files, and what to say about them.
struct Read {
    motions: Vec<Motion>,
    notes: Vec<String>,
}

#[derive(Default)]
pub struct Files {
    asking: bool,
    pub(super) format: Format,
    saving: Option<Pick>,
    pub(super) target: Option<PathBuf>,
    opening: Option<Pick>,
    #[cfg(test)]
    dropped: Vec<PathBuf>,
    reading: Option<Job<Read>>,
    writing: Option<Job<PathBuf>>,
}

impl Files {
    pub fn ask(&mut self) {
        self.asking = true;
    }

    /// The export window is open.
    pub fn is_busy(&self) -> bool {
        self.asking
    }

    #[cfg(test)]
    pub fn dropped(&mut self, p: PathBuf) {
        self.dropped.push(p);
    }

    pub fn import(&mut self, cx: &Cx) {
        let dir = cx.prefs.exports();
        self.opening = Some(Pick::many(cx.ctx, &dir, "Import animations", Some(("Animations", READS))));
    }

    pub(super) fn read(&mut self, cx: &mut Cx, paths: Vec<PathBuf>) {
        if self.reading.is_some() {
            cx.notes.info("Another file is still being read");
            return;
        }
        let rest = cx.lib.anims.as_ref().and_then(|a| a.rest()).cloned();
        self.reading = Some(Job::start(cx.jobs, cx.ctx, "Reading animations", move |progress| {
            let mut out = Read { motions: Vec::new(), notes: Vec::new() };
            for p in &paths {
                progress.check_cancelled()?;
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let got = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION)) {
                    read_own(p).map(|m| vec![m])
                } else {
                    rest.as_ref().ok_or_else(|| anyhow::anyhow!("the kid's skeleton comes from the game, which is not there yet")).and_then(|r| load_moves(p, r)).map(|all| {
                        if all.iter().any(|m| m.cut) {
                            out.notes.push(format!("{name} is longer than two minutes; the rest was left out"));
                        }
                        all.into_iter().map(from_moves).collect()
                    })
                };
                match got {
                    Ok(m) => out.motions.extend(m),
                    Err(e) => out.notes.push(format!("{name} could not be read: {e:#}")),
                }
            }
            Ok(out)
        }));
    }

    /// Follows dialogs and workers. Returns the animations that came in.
    pub fn follow(&mut self, cx: &mut Cx, stage: &mut Stage, open: u64) -> Vec<u64> {
        let mut paths = pick::chosen_many(&mut self.opening).unwrap_or_default();
        paths.extend(cx.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| reads(p)).collect::<Vec<_>>()));
        #[cfg(test)]
        paths.append(&mut self.dropped);
        if !paths.is_empty() {
            self.read(cx, paths);
        }
        let mut new = Vec::new();
        match take(&mut self.reading) {
            Some(Ok(r)) => {
                new = r.motions.into_iter().map(|m| cx.session.project.add_animation(m)).collect();
                match (r.notes.is_empty(), new.len()) {
                    (false, 0) => cx.notes.error(r.notes.join(". ")),
                    (false, _) => cx.notes.info(r.notes.join(". ")),
                    (true, 1) => cx.notes.info("One animation came in. Turn joints on top of it, or use it as it is"),
                    (true, n) => cx.notes.info(format!("{n} animations came in")),
                }
            }
            Some(Err(e)) if e.to_string() != "cancelled" => cx.notes.error(format!("{e:#}")),
            _ => {}
        }
        match take(&mut self.writing) {
            Some(Ok(p)) => cx.notes.saved(format!("Exported {}", p.file_name().unwrap_or_default().to_string_lossy()), p),
            Some(Err(e)) if e.to_string() == "cancelled" => cx.notes.info("The export was stopped"),
            Some(Err(e)) => cx.notes.error(format!("The export failed: {e:#}")),
            None => {}
        }
        if let Some(to) = pick::chosen(&mut self.saving) {
            self.target = Some(to);
        }
        if let Some(to) = self.target.take()
            && let Err(e) = self.write(cx, stage, open, to)
        {
            cx.notes.error(format!("The export failed: {e:#}"));
        }
        self.window(cx, open);
        new
    }

    fn window(&mut self, cx: &mut Cx, open: u64) {
        if !self.asking {
            return;
        }
        let Some(m) = cx.session.project.animation(open) else {
            self.asking = false;
            return;
        };
        let name = m.name.clone();
        let p = palette();
        let mut go = false;
        let modal = Modal::new(egui::Id::unique("export-animation")).frame(dialog_frame()).show(cx.ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.label(Type::Title.text("Export the animation"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, "Close  Esc").clicked() {
                        self.asking = false;
                    }
                });
            });
            section_label(ui, "Format");
            for f in Format::ALL {
                let (title, about) = f.says();
                let (r, resp) = row(ui, self.format == f, 44.0);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, self.format == f, title));
                ui.painter().text(r.left_top() + vec2(space::M, 6.0), egui::Align2::LEFT_TOP, title, Type::Strong.font(), p.text);
                ui.painter().text(r.left_bottom() + vec2(space::M, -6.0), egui::Align2::LEFT_BOTTOM, about, Type::Caption.font(), p.text_weak);
                if resp.clicked() {
                    self.format = f;
                }
            }
            ui.add_space(space::S);
            hint(ui, "All three can be imported here again.");
            ui.add_space(space::M);
            ui.add_enabled_ui(self.saving.is_none() && self.writing.is_none(), |ui| go = primary_button(ui, Icon::Export, "Choose where to save").clicked());
        });
        if modal.should_close() {
            self.asking = false;
        }
        if go {
            self.asking = false;
            let dir = cx.prefs.exports();
            let _ = std::fs::create_dir_all(&dir);
            let to = dir.join(format!("{}.{}", data::paths::safe_file_name(&name), self.format.extension()));
            let ext: &'static [&'static str] = match self.format {
                Format::Own => &[EXTENSION],
                Format::Glb => &["glb"],
                Format::Bvh => &["bvh"],
            };
            self.saving = Some(Pick::save(cx.ctx, &to, "Export the animation", Some((self.format.says().0, ext))));
        }
    }

    fn write(&mut self, cx: &mut Cx, stage: &mut Stage, open: u64, to: PathBuf) -> anyhow::Result<()> {
        let Some(m) = cx.session.project.animation(open).cloned() else { return Ok(()) };
        let format = self.format;
        if format == Format::Own {
            let text = m.to_file()?;
            self.writing = Some(Job::start(cx.jobs, cx.ctx, "Exporting the animation", move |_| {
                std::fs::write(&to, text)?;
                Ok(to)
            }));
            return Ok(());
        }
        cx.lib.follow_animations(&cx.session.project.animations);
        let clip = own_play(open);
        // A repeating animation ends on its first pose, so that it joins up in other programs.
        let frames = m.frames + 1;
        let project: &Project = &cx.session.project;
        if format == Format::Bvh {
            let (rest, worlds) = stage.moved_bones(cx.lib, &clip, frames, RATE)?;
            self.writing = Some(Job::start(cx.jobs, cx.ctx, "Exporting the animation", move |_| {
                write_bvh(&rest, &worlds, RATE, &to)?;
                Ok(to)
            }));
            return Ok(());
        }
        let kid = project.kid().cloned().unwrap_or_default();
        let scene = stage.moving_kid(cx.gpu, cx.lib, project, &kid, &m.name, &clip, frames, RATE)?;
        self.writing = Some(Job::start(cx.jobs, cx.ctx, "Exporting the animation", move |progress| Ok(export_scene_watched(&scene, ExportFormat::Glb, &to, true, progress)?.path)));
        Ok(())
    }
}

pub fn reads(p: &Path) -> bool {
    p.extension().is_some_and(|e| READS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn read_own(p: &Path) -> anyhow::Result<Motion> {
    anyhow::ensure!(std::fs::metadata(p)?.len() <= MAX_OWN, "the file is too large for an animation");
    Motion::from_file(&std::fs::read_to_string(p)?)
}

/// Movement from another program, to be changed on top.
fn from_moves(m: Moves) -> Motion {
    let frames = m.track.frames.saturating_sub(1).clamp(1, MAX_FRAMES);
    let in_place = m.track.travels();
    Motion { name: m.name, frames, base: Base { kind: BaseKind::Track(Arc::new(m.track)), in_place, ..Base::default() }, ..Motion::default() }
}
