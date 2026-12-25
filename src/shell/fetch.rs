//! Getting at the game's files on a phone. They are read from the Sky that is installed there, or
//! else from a copy of the PC version that is brought over. On iPhone and iPad only the copy is
//! possible, since no app can read another's files there.

use crate::app::App;
use crate::core::{Job, jobs};
use data::game::{Progress, apk, install};
use phone::From;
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
    /// Where the game installed on this device is shown, or why it cannot be read. `None` if it is
    /// not installed.
    installed: Option<Result<PathBuf, String>>,
    /// The way over a computer is folded away while there is no need of it.
    from_pc: bool,
}

impl Fetch {
    /// Looks for the installed game and at the one in use. Call as the app starts and as the
    /// window opens.
    pub fn look(&mut self, root: Option<&Path>) {
        self.silent = root.is_some_and(|r| !has_sounds(r));
        self.installed = Some(phone::installed_sky()).filter(|p| !p.is_empty()).map(|p| apk::mount(&p).map_err(|e| format!("{e:#}")));
    }

    /// Where the game is as the app starts: the place in use before, the installed game, or a copy
    /// in the app's own folder.
    pub fn start(&mut self, before: Option<&Path>) -> Option<PathBuf> {
        if phone::HERE {
            self.look(None);
        }
        let installed = self.installed.clone().and_then(Result::ok);
        let own = phone::own_folder();
        if let (Some(_), Some(own)) = (&installed, &own) {
            let own = own.clone();
            // Of earlier versions of the app, which could not read the packages as they are.
            let _ = std::thread::Builder::new().name("tidy".into()).spawn(move || forget_unpacked(&own));
        }
        let before = before.filter(|b| installed.is_none() || !was_unpacked(b));
        let found = before.filter(|b| install::looks_like_sky_assets(b)).map(Path::to_path_buf).or(installed).or_else(|| install::find_install(None)).or_else(|| find_in(&own?));
        if let Some(root) = &found {
            leave_out_of_backups(root);
        }
        found
    }
}

/// Keeps a copy of the game in the app's own folder out of the device's backups: it is 5 GB, and
/// can be had again. The projects next to it stay in.
fn leave_out_of_backups(root: &Path) {
    if let Some(at) = phone::own_folder().and_then(|own| game_part(&own, root)) {
        phone::leave_out_of_backups(&at);
    }
}

/// The folder in `own` that holds nothing but the game, for a game found at `root`. There is none
/// if the game's folders lie loose among everything else.
fn game_part(own: &Path, root: &Path) -> Option<PathBuf> {
    match root.strip_prefix(own).ok()?.components().next() {
        Some(first) => Some(own.join(first)),
        None => Some(install::assets_dir(root)).filter(|a| a != own),
    }
}

/// Whether a copy of the game's files was unpacked from the installed game.
fn was_unpacked(copy: &Path) -> bool {
    copy.join("from-android.txt").is_file()
}

fn forget_unpacked(own: &Path) {
    for copy in ["Sky", "Sky.part"].map(|n| own.join(n)).iter().filter(|c| was_unpacked(c)) {
        if let Err(e) = std::fs::remove_dir_all(copy) {
            eprintln!("the old copy of the game stays: {e}");
        }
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

/// Copies next to the last copy and puts it in its place when it is whole. One that was stopped
/// stays, and the next try goes on from there.
fn fetch(from: From, own: &Path, progress: &Progress) -> anyhow::Result<Option<PathBuf>> {
    let (part, to) = (own.join("Sky.part"), own.join("Sky"));
    // In kilobytes, since a count of bytes has no room in 32 bits.
    let mut told = 0;
    let mut step = |done: u64, all: u64| {
        if told != all {
            progress.set_stage("", (all / 1024) as usize);
            told = all;
        }
        progress.done.store((done / 1024) as usize, std::sync::atomic::Ordering::Relaxed);
        !progress.is_cancelled()
    };
    if !phone::fetch_folder(from, &part, &mut step).map_err(anyhow::Error::msg)? {
        return Ok(None);
    }
    if find_in(&part).is_none() {
        std::fs::remove_dir_all(&part)?;
        anyhow::bail!("Sky is not in there. It is the folder with \u{201c}data\u{201d} inside, from Steam on a computer.");
    }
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
            leave_out_of_backups(&root);
            if !app.shell.fetch.silent {
                app.shell.show = None;
            }
            app.use_game(ctx, root);
            app.notes.info("The PC version is on this device now");
        }
        Some(Err(e)) => app.shell.fetch.failed = Some(format!("{e:#}")),
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let Some(own) = phone::own_folder() else { return };
    egui::ScrollArea::vertical().id_salt("fetch").auto_shrink(false).show(ui, |ui| {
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
        let from = if phone::READS_INSTALLED_SKY {
            if installed(app, ui) && !app.shell.fetch.from_pc {
                if ui.button("Use the PC version instead\u{2026}").on_hover_text("It has some music that the game on a phone keeps to itself").clicked() {
                    app.shell.fetch.from_pc = true;
                }
                return;
            }
            from_computer(app, ui, &own)
        } else {
            only_a_copy(app, ui, &own)
        };
        if let Some(from) = from {
            app.shell.fetch.failed = None;
            let own = own.clone();
            app.shell.fetch.job = Some(Job::start(&mut app.jobs, ui.ctx(), "Copying the game", move |p| fetch(from, &own, p)));
        }
    });
}

/// The game that is installed on this device. True if it can be used, so that no copy is needed.
fn installed(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut usable = false;
    match app.shell.fetch.installed.clone() {
        Some(Ok(sky)) => {
            let used = app.lib.root.as_ref() == Some(&sky);
            ui.label(if used {
                "The app reads the Sky that is installed on this device. Nothing is copied, and the game stays as it is."
            } else {
                "Sky is installed on this device, and the app uses a copy of the PC version."
            });
            if !used {
                ui.add_space(space::XS);
                if primary_button(ui, Icon::Check, "Use the installed Sky").clicked() {
                    app.use_game(ui.ctx(), sky);
                    app.shell.show = None;
                }
            }
            ui.add_space(space::M);
            usable = true;
        }
        Some(Err(e)) => {
            status_box(ui, StatusKind::Warning, &format!("Sky is installed on this device but cannot be used: {e}"));
        }
        None => {
            ui.label("Sky is not installed on this device. Install it and come back here, or bring the PC version over.");
            ui.add_space(space::XS);
            if primary_button(ui, Icon::Search, "Look for it again").clicked() {
                app.shell.fetch.look(app.lib.root.as_deref());
                if let Some(Ok(sky)) = app.shell.fetch.installed.clone() {
                    app.use_game(ui.ctx(), sky);
                    app.shell.show = None;
                }
            }
        }
    }
    usable
}

/// The ways to bring the PC version to a device that may have the game itself.
fn from_computer(app: &mut App, ui: &mut egui::Ui, own: &Path) -> Option<From> {
    section_label(ui, "The PC version");
    ui.label("It takes about 5 GB, and has some music that the game on a phone keeps to itself. In Steam on a computer, right-click Sky, then Manage, Browse local files. Copy the whole folder that opens to this device with a cable, a memory card or any app that sends files. A zip file of it works too. Then say where it is.");
    ui.add_space(space::XS);
    let from = choose(ui);
    section_label(ui, "Without a second copy");
    ui.label("Over a cable the folder can go straight to this app. Put it there, then look again:");
    ui.add(egui::Label::new(egui::RichText::new(own.display().to_string()).monospace()).wrap());
    look_again(app, ui, own);
    hint(ui, "You may delete a copied folder or zip file afterwards. Sky Toybox never changes the game and sends nothing of it anywhere.");
    from
}

fn choose(ui: &mut egui::Ui) -> Option<From> {
    let mut from = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button("Choose the folder").clicked() {
            from = Some(From::Folder);
        }
        if ui.button("Choose a zip file").clicked() {
            from = Some(From::Zip);
        }
    });
    from
}

/// Looks for a copy that was put into the app's own folder from outside.
fn look_again(app: &mut App, ui: &mut egui::Ui, own: &Path) {
    if ui.button("Look again").clicked() {
        match find_in(own) {
            Some(root) => {
                leave_out_of_backups(&root);
                app.shell.fetch.look(Some(&root));
                if !app.shell.fetch.silent {
                    app.shell.show = None;
                }
                app.use_game(ui.ctx(), root);
            }
            None => app.shell.fetch.failed = Some("Sky is not in there yet.".into()),
        }
    }
}

/// iPhone and iPad: what is installed there is out of reach, so all this is about the copy.
fn only_a_copy(app: &mut App, ui: &mut egui::Ui, own: &Path) -> Option<From> {
    if app.lib.root.as_ref().is_some_and(|r| r.starts_with(own)) {
        ui.label("The app uses your copy of the PC version, which is in its own folder. It is only read.");
    } else {
        ui.label("iPhone and iPad let no app read the files of another, so the Sky installed here cannot be used. Sky Toybox needs a copy of the PC version, from Steam on a computer. It takes about 5 GB.");
    }
    ui.add_space(space::XS);
    ui.label("In Steam, right-click Sky, then Manage, Browse local files. What you need is the whole folder that opens.");
    section_label(ui, "Over a cable");
    ui.label("On a Mac, choose this device in Finder, then Files. On Windows, the Apple Devices app or iTunes shows the same. Drop the folder on Sky Toybox there, and look again when it is copied.");
    ui.add_space(space::XS);
    look_again(app, ui, own);
    section_label(ui, "From the Files app");
    ui.label("The folder, or a zip file of it, can also come from iCloud Drive, a USB drive or any other place that Files shows. The app makes its own copy.");
    ui.add_space(space::XS);
    let from = choose(ui);
    hint(ui, "What you chose may be deleted afterwards, but not the folder in Sky Toybox. The app never changes the game and sends nothing of it anywhere.");
    from
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_game_is_left_out_of_backups() {
        let own = Path::new("/home/Documents");
        assert_eq!(game_part(own, &own.join("Steam/Sky")), Some(own.join("Steam")));
        assert_ne!(game_part(own, own), Some(own.to_path_buf()), "the projects are in there too");
        assert_eq!(game_part(own, Path::new("/elsewhere/Sky")), None);
    }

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
