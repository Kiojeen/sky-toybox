//! Small pictures of saved projects for the Home section, kept in the cache folder.

use super::DIRS;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const SIZE: [u32; 2] = [320, 180];

fn file(project: &Path) -> Option<PathBuf> {
    // FNV-1a: short, and the same from run to run.
    let h = project.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    Some(data::paths::cache_base()?.join(DIRS.dir_name).join("projects").join(format!("{h:016x}.png")))
}

/// The name a level's picture goes by. The number goes up when levels look different, so that old
/// pictures are drawn again.
pub fn level_key(id: &str) -> PathBuf {
    PathBuf::from(format!("level:{id}:2"))
}

/// When the picture was made.
pub fn made(project: &Path) -> Option<SystemTime> {
    std::fs::metadata(file(project)?).and_then(|m| m.modified()).ok()
}

/// Whether there is a picture from earlier.
pub fn exists(project: &Path) -> bool {
    file(project).is_some_and(|f| f.is_file())
}

/// Writes the picture on a worker.
pub fn save(project: &Path, rgba: Vec<u8>) {
    let Some(to) = file(project) else { return };
    std::thread::spawn(move || {
        let done = std::fs::create_dir_all(to.parent().unwrap_or(&to)).map_err(Into::into).and_then(|()| data::image::write_png(&to, SIZE[0], SIZE[1], &rgba));
        if let Err(e) = done {
            eprintln!("no picture for the project list: {e:#}");
        }
    });
}

/// Pictures on the graphics card, reloaded when their file changes.
#[derive(Default)]
pub struct Thumbs {
    loaded: HashMap<PathBuf, (Option<SystemTime>, Option<egui::TextureHandle>)>,
    /// The last frame that read a file: a long list fills up over a few frames, one each.
    read_in: Option<u64>,
}

impl Thumbs {
    pub fn get(&mut self, ctx: &egui::Context, project: &Path) -> Option<egui::TextureHandle> {
        let file = file(project)?;
        let at = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        if let Some((seen, t)) = self.loaded.get(project)
            && *seen == at
        {
            return t.clone();
        }
        if at.is_some() && self.read_in.replace(ctx.cumulative_pass_nr()) == Some(ctx.cumulative_pass_nr()) {
            ctx.request_repaint();
            return self.loaded.get(project).and_then(|(_, t)| t.clone());
        }
        let t = std::fs::read(&file).ok().and_then(|b| data::image::decode_png_rgba(&b).ok()).map(|(w, h, px)| {
            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
            ctx.load_texture("project", image, egui::TextureOptions::LINEAR)
        });
        self.loaded.insert(project.to_path_buf(), (at, t.clone()));
        t
    }
}
