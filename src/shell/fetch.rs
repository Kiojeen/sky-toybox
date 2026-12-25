//! Getting at the game's files on a phone. They come out of the Sky that is installed there, or are
//! copied over from a computer.

use crate::app::App;
use crate::core::{Job, jobs};
use data::game::{Progress, apk, install};
use phone::{From, Installed};
use std::path::{Path, PathBuf};
use ui::icon::{Icon, primary_button};
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, hint, progress_bar, section_label, status_box};

#[derive(Default)]
pub struct Fetch {
    job: Option<Job<Option<PathBuf>>>,
    failed: Option<String>,
    /// The game is here and its sound library is not.
    silent: bool,
    /// The game as Android has it installed, and whether the app's copy was made from just that.
    installed: Option<Installed>,
    current: bool,
}

impl Fetch {
    /// Call as the window opens.
    pub fn look(&mut self, root: Option<&Path>) {
        self.silent = root.is_some_and(|r| !has_sounds(r));
        self.installed = phone::installed_sky();
        self.current = root.and_then(apk::version_of).is_some_and(|v| self.installed.as_ref().is_some_and(|i| i.version == v));
    }

    /// Whether Sky is installed and the app has no copy of its files, `Some(true)`, or one from
    /// before an update, `Some(false)`. Call as the app starts.
    pub fn waiting(&mut self, root: Option<&Path>) -> Option<bool> {
        self.look(root);
        self.installed.as_ref()?;
        let Some(root) = root else { return Some(true) };
        (!self.current && apk::version_of(root).is_some()).then_some(false)
    }
}

/// The game in a folder or up to three folders further down: people copy the folder itself, what
/// is in it, or a zip file with either.
pub fn find_in(dir: &Path) -> Option<PathBuf> {
    fn look(dir: &Path, deep: usize) -> Option<PathBuf> {
        if install::looks_like_sky_assets(dir) {
            return Some(install::resolve_install_root(dir));
        }
        if deep == 0 {
            return None;
        }
        let inside = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
        // Not one that is still being copied.
        let inside = inside.filter(|p| p.is_dir() && p.extension().is_none_or(|e| e != "part"));
        inside.into_iter().find_map(|p| look(&p, deep - 1))
    }
    look(dir, 3)
}

/// Tells the bar about bytes. In kilobytes, since a count of bytes has no room in 32 bits.
fn tell(progress: &Progress) -> impl FnMut(u64, u64) -> bool {
    let mut told = 0;
    move |done, all| {
        if told != all {
            progress.set_stage("", (all / 1024) as usize);
            told = all;
        }
        progress.done.store((done / 1024) as usize, std::sync::atomic::Ordering::Relaxed);
        !progress.is_cancelled()
    }
}

/// Copies next to the last copy and puts it in its place when it is whole. One that was stopped
/// stays, and the next try goes on from there.
fn fetch(from: From, own: &Path, progress: &Progress) -> anyhow::Result<Option<PathBuf>> {
    let part = own.join("Sky.part");
    if apk::version_of(&part).is_some() {
        // The beginnings of a copy of the phone's own Sky, whose files are not the same.
        std::fs::remove_dir_all(&part)?;
    }
    if !phone::fetch_folder(from, &part, &mut tell(progress)).map_err(anyhow::Error::msg)? {
        return Ok(None);
    }
    if find_in(&part).is_none() {
        std::fs::remove_dir_all(&part)?;
        anyhow::bail!("Sky is not in there. It is the folder with \u{201c}data\u{201d} inside, from Steam on a computer.");
    }
    finish(own)
}

/// The same from the Sky installed on this device.
fn unpack(from: &Installed, own: &Path, room: Option<u64>, progress: &Progress) -> anyhow::Result<Option<PathBuf>> {
    let game = apk::Packages::open(&from.packages)?;
    let part = own.join("Sky.part");
    let here = if apk::version_of(&part).as_ref() == Some(&from.version) { size_of(&part) } else { 0 };
    let need = game.size.saturating_sub(here);
    if let Some(room) = room.filter(|r| *r < need) {
        anyhow::bail!("There is not enough room: {:.1} GB more are needed and {:.1} GB are free.", need as f64 / 1e9, room as f64 / 1e9);
    }
    let mut tell = tell(progress);
    if !game.unpack(&part, &from.version, &mut |done| tell(done, game.size))? {
        return Ok(None);
    }
    finish(own)
}

fn size_of(dir: &Path) -> u64 {
    let inside = std::fs::read_dir(dir).into_iter().flatten().flatten();
    inside.map(|e| if e.path().is_dir() { size_of(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
}

fn finish(own: &Path) -> anyhow::Result<Option<PathBuf>> {
    let (part, to) = (own.join("Sky.part"), own.join("Sky"));
    if to.exists() {
        std::fs::remove_dir_all(&to)?;
    }
    std::fs::rename(&part, &to)?;
    Ok(find_in(&to))
}

/// Whether the library with the tables for most of the recordings came along with the game.
fn has_sounds(root: &Path) -> bool {
    !audio::bank::vorbis::VorbisSetups::find_for_install(&install::assets_dir(root)).is_empty()
}

/// Puts the sound library, chosen by itself, next to the game.
fn add_sounds(root: &Path) -> anyhow::Result<Option<PathBuf>> {
    let Some(from) = phone::pick_files(false).into_iter().next() else { return Ok(None) };
    let to = root.join("fmod.dll");
    std::fs::copy(&from, &to)?;
    if !has_sounds(root) {
        std::fs::remove_file(&to)?;
        anyhow::bail!("That is not the fmod.dll of the game.");
    }
    Ok(Some(root.to_path_buf()))
}

/// Watches the copying, wherever in the app the user is.
pub fn follow(app: &mut App, ctx: &egui::Context) {
    match jobs::take(&mut app.shell.fetch.job) {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(root))) => {
            app.shell.fetch.look(Some(&root));
            if !app.shell.fetch.silent {
                app.shell.show = None;
            }
            app.use_game(ctx, root);
            app.notes.info("Sky is ready");
        }
        Some(Err(e)) => app.shell.fetch.failed = Some(format!("{e:#}")),
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let Some(own) = phone::own_folder() else { return };
    egui::ScrollArea::vertical().id_salt("fetch").auto_shrink(false).show(ui, |ui| {
        ui.label("Everything here is read from your own copy of the game.");
        if let Some(e) = &app.shell.fetch.failed {
            ui.add_space(space::S);
            status_box(ui, StatusKind::Error, e);
        }
        if let Some(job) = &app.shell.fetch.job {
            ui.add_space(space::M);
            let (f, at) = (job.progress.fraction(), &job.progress);
            let [done, all] = [&at.done, &at.total].map(|v| v.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1024.0 / 1024.0);
            progress_bar(ui, ui.available_width(), (f > 0.0).then_some(f));
            ui.label(Type::Body.weak(if all > 0.0 { format!("{done:.1} of {all:.1} GB") } else { "Looking through the files".into() }));
            if ui.button("Stop").on_hover_text("What is copied stays, and the next try goes on from there").clicked() {
                job.cancel();
            }
            return;
        }
        if app.shell.fetch.silent
            && let Some(root) = app.lib.root.clone()
        {
            ui.add_space(space::S);
            status_box(ui, StatusKind::Warning, "Most sounds need the file fmod.dll, which is next to the folder \u{201c}data\u{201d} on the computer. It is only read.");
            if ui.button("Add fmod.dll").clicked() {
                app.shell.fetch.failed = None;
                app.shell.fetch.job = Some(Job::start(&mut app.jobs, ui.ctx(), "Adding the sounds", move |_| add_sounds(&root)));
            }
        }
        section_label(ui, "The Sky on this device");
        match app.shell.fetch.installed.clone() {
            Some(sky) => {
                ui.label(if app.shell.fetch.current {
                    "Its files are ready."
                } else if app.lib.root.as_deref().and_then(apk::version_of).is_some() {
                    "Sky has been updated since its files were unpacked."
                } else {
                    "Sky is installed here. Its files are unpacked once for this app, which takes about 2.5 GB. The game itself stays as it is."
                });
                ui.add_space(space::XS);
                let go = if app.shell.fetch.current {
                    ui.button("Unpack them again").clicked()
                } else {
                    primary_button(ui, Icon::Import, "Use this Sky").clicked()
                };
                if go {
                    app.shell.fetch.failed = None;
                    let (own, room) = (own.clone(), phone::room(&own));
                    app.shell.fetch.job = Some(Job::start(&mut app.jobs, ui.ctx(), "Unpacking the game", move |p| unpack(&sky, &own, room, p)));
                }
            }
            None => {
                ui.label("Sky is not installed on this device. Install it from the shop you usually use and come back here, or bring the PC version over.");
                if ui.button("Look for it again").clicked() {
                    app.shell.fetch.look(app.lib.root.as_deref());
                }
            }
        }
        section_label(ui, "Or the PC version");
        ui.label("In Steam on a computer, right-click Sky, then Manage, Browse local files. Copy the whole folder that opens to this device with a cable, a memory card or any app that sends files. A zip file of it works too. Then say where it is. It takes about 5 GB.");
        ui.add_space(space::XS);
        let mut from = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose the folder").clicked() {
                from = Some(From::Folder);
            }
            if ui.button("Choose a zip file").clicked() {
                from = Some(From::Zip);
            }
        });
        section_label(ui, "Without a second copy");
        ui.label("Over a cable the folder can go straight to this app. Put it there, then look again:");
        ui.add(egui::Label::new(egui::RichText::new(own.display().to_string()).monospace()).wrap());
        if ui.button("Look again").clicked() {
            match find_in(&own) {
                Some(root) => {
                    app.use_game(ui.ctx(), root);
                    app.shell.show = None;
                }
                None => app.shell.fetch.failed = Some("Sky is not in there yet.".into()),
            }
        }
        hint(ui, "You may delete a copied folder or zip file afterwards. Sky Toybox never changes the game and sends nothing of it anywhere.");
        if let Some(from) = from {
            app.shell.fetch.failed = None;
            let own = own.clone();
            app.shell.fetch.job = Some(Job::start(&mut app.jobs, ui.ctx(), "Copying the game", move |p| fetch(from, &own, p)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_is_found_however_deep_it_was_copied() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests/fetch");
        let _ = std::fs::remove_dir_all(&base);
        for (i, at) in ["Sky/data/assets", "Sky/assets", "Sky", "Sky/Sky Children of the Light/data/assets"].iter().enumerate() {
            let own = base.join(i.to_string());
            assert!(find_in(&own).is_none());
            for f in ["initial/Data", "images", "meshes", "dawn", "rain"] {
                std::fs::create_dir_all(own.join(at).join(f)).unwrap();
            }
            let root = find_in(&own).unwrap_or_else(|| panic!("not found in {at}"));
            assert!(install::assets_dir(&root).ends_with(at), "{} for {at}", root.display());
            assert!(install::looks_like_sky_assets(&root), "{at}");
        }
        let own = base.join("0");
        std::fs::rename(own.join("Sky"), own.join("Sky.part")).unwrap();
        assert!(find_in(&own).is_none(), "half a copy is none");
        std::fs::remove_dir_all(&base).unwrap();
    }
}
