//! Saving sounds as WAV files: the open one, or many into a folder.

use super::deck::{Deck, Item};
use super::list::List;
use sky_ui::widgets::count;
use super::names::Names;
use super::prefs::ExportPrefs;
use super::{length, size};
use crate::core::jobs::{self, Job};
use crate::core::pick::{self, Pick};
use crate::core::{Action, Cx, DIRS, SoundPick};
use anyhow::{Context, Result, bail};
use sky_audio::bank::wav::{self, WavFormat};
use sky_audio::bank::{AudioIndex, Pcm};
use sky_audio::dsp::{FxSettings, render_with};
use sky_audio::Sound;
use sky_data::game::Progress;
use sky_data::paths::safe_file_name;
use sky_film::SoundSource;
use sky_ui::icon::{Icon, icon_button, icon_text_button, primary_button};
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{hint, progress_bar, property_with, scroll_body, section_label, segmented, text_row, toggle_row};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What goes into a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Many {
    #[default]
    Bank,
    Listed,
    Marked,
}

enum Asking {
    Open,
    Many(Vec<usize>),
}

struct Written {
    text: String,
    at: PathBuf,
}

#[derive(Default)]
pub struct Output {
    many: Many,
    /// How many sounds were marked a frame ago.
    marked: usize,
    /// Only the selected part of the open sound.
    part: bool,
    pick: Option<(Asking, Option<Pick>)>,
    job: Option<Job<Written>>,
    film: Option<Job<SoundPick>>,
    /// Where the last file went, for the next dialog.
    last: Option<PathBuf>,
}

impl Output {
    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    /// Follows the file dialog and the workers. Every frame.
    pub fn work(&mut self, cx: &mut Cx, deck: &Deck, index: Option<&Arc<AudioIndex>>) {
        if let Some((_, slot)) = &mut self.pick {
            let chosen = pick::chosen(slot);
            if slot.is_none()
                && let (Some((asking, _)), Some(path)) = (self.pick.take(), chosen)
            {
                match (asking, index) {
                    (Asking::Open, _) => self.save_open(cx, deck, path),
                    (Asking::Many(sounds), Some(index)) => self.save_many(cx, index, sounds, path),
                    _ => {}
                }
            }
        }
        match jobs::take(&mut self.job) {
            Some(Ok(w)) => cx.notes.saved(w.text, w.at),
            Some(Err(e)) if e.to_string() == "cancelled" => cx.notes.info("The export was stopped"),
            Some(Err(e)) => cx.notes.error(format!("Nothing was exported: {e:#}")),
            None => {}
        }
        match jobs::take(&mut self.film) {
            Some(Ok(p)) => cx.act(Action::SoundToFilm(p)),
            Some(Err(e)) => cx.notes.error(format!("The sound could not be handed to the film: {e:#}")),
            None => {}
        }
    }

    fn start(&self, cx: &Cx) -> PathBuf {
        self.last.clone().unwrap_or_else(|| cx.prefs.exports())
    }

    /// Asks where the open sound goes.
    pub fn ask_open(&mut self, cx: &Cx, deck: &Deck) {
        let Some(o) = deck.open.as_ref().filter(|_| self.pick.is_none() && self.job.is_none()) else { return };
        let name = safe_file_name(&format!("{}{}", o.file_stem, suffix(cx)));
        let at = self.start(cx).join(format!("{name}.wav"));
        self.pick = Some((Asking::Open, Some(Pick::save(cx.ctx, &at, "Export the sound", Some(("WAV sound", &["wav"]))))));
    }

    /// Asks for a folder for many sounds.
    pub fn ask_many(&mut self, cx: &Cx, sounds: Vec<usize>) {
        if self.pick.is_none() && self.job.is_none() && !sounds.is_empty() {
            let at = self.start(cx);
            let _ = std::fs::create_dir_all(&at);
            self.pick = Some((Asking::Many(sounds), Some(Pick::folder(cx.ctx, &at, "Choose a folder for the sounds"))));
        }
    }

    /// Writes the open sound to `path`.
    pub fn save_open(&mut self, cx: &mut Cx, deck: &Deck, path: PathBuf) {
        let Some(o) = &deck.open else { return };
        let path = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) { path } else { with_wav(&path) };
        self.last = path.parent().map(Path::to_path_buf);
        let (sound, set) = (Arc::clone(&o.sound), cx.prefs.audio.export);
        let (fx, part) = (effects(cx), deck.part_frames().filter(|_| self.part));
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.job = Some(Job::start(cx.jobs, cx.ctx, format!("Exporting {name}"), move |p| {
            let secs = write(&path, &sound, &fx, part, &set, p)?;
            Ok(Written { text: format!("Exported {name}, {}", length(secs)), at: path })
        }));
    }

    /// Writes sounds of the game into `dir`, with a folder for each bank when there are several.
    pub fn save_many(&mut self, cx: &mut Cx, index: &Arc<AudioIndex>, sounds: Vec<usize>, dir: PathBuf) {
        self.last = Some(dir.clone());
        let (index, fx, set, tag) = (Arc::clone(index), effects(cx), cx.prefs.audio.export, suffix(cx));
        let label = format!("Exporting {} sounds", count(sounds.len()));
        self.job = Some(Job::start(cx.jobs, cx.ctx, label, move |p| {
            let files = plan(&index, &sounds, &tag);
            let bad = write_all(&index, &files, &dir, &fx, &set, p)?;
            let done = files.len() - bad.len();
            if done == 0 {
                bail!("{}", bad.into_iter().next().unwrap_or_else(|| "none of these sounds can be decoded".into()));
            }
            for b in &bad {
                eprintln!("not exported: {b}");
            }
            let lost = if bad.is_empty() { String::new() } else { format!("; {} could not be", count(bad.len())) };
            Ok(Written { text: format!("Exported {} sounds{lost}", count(done)), at: dir })
        }));
    }

    /// Hands the open sound to the film. One that was changed here becomes a file first, since
    /// the film can only name sounds of the game and files.
    pub fn to_film(&mut self, cx: &mut Cx, deck: &Deck) {
        let Some(pick) = deck.pick(&cx.prefs.audio.fx, false) else { return };
        let Some(o) = deck.open.as_ref().filter(|o| o.changes > 0) else {
            cx.act(Action::SoundToFilm(pick));
            return;
        };
        if self.film.is_some() {
            return;
        }
        let (sound, stem) = (Arc::clone(&o.sound), safe_file_name(&o.file_stem));
        let dir = if cfg!(test) { std::env::temp_dir() } else { DIRS.data_dir().to_path_buf() }.join("sounds");
        self.film = Some(Job::start(cx.jobs, cx.ctx, "Keeping the changed sound", move |_| {
            let path = sky_data::paths::timestamped_file(&dir, &stem, "wav");
            wav::write(&path, &sound.pcm, WavFormat::Float32, sound.loop_points)?;
            Ok(SoundPick { source: SoundSource::File(path), ..pick })
        }));
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, deck: &Deck, list: &List, game: Option<(&Arc<AudioIndex>, &Names)>) {
        scroll_body(ui, "export", |ui| {
            let set = &mut cx.prefs.audio.export;
            section_label(ui, "WAV files");
            property_with(ui, "Sound", |ui| segmented(ui, &mut set.effects, &[(true, "With effects"), (false, "Original")]));
            property_with(ui, "Quality", |ui| segmented(ui, &mut set.format, &[(WavFormat::Pcm16, "16-bit"), (WavFormat::Float32, "32-bit float")]));
            toggle_row(ui, "Mark the loop, if it has one", &mut set.loops);
            toggle_row(ui, "Let echoes ring out", &mut set.tail);
            let fx = effects(cx);

            section_label(ui, "This sound");
            if let Some(o) = &deck.open {
                let part = deck.part_frames();
                property_with(ui, "Part", |ui| {
                    ui.add_enabled_ui(part.is_some(), |ui| {
                        let mut on = self.part && part.is_some();
                        if segmented(ui, &mut on, &[(false, "All of it"), (true, "Selection")]) {
                            self.part = on;
                        }
                    });
                });
                let frames = part.filter(|_| self.part).map_or(o.sound.pcm.frames(), |(a, b)| b - a) as f64 / f64::from(fx.rate());
                let ch = if fx.is_clean() { o.sound.pcm.channels } else { 2 };
                ui.label(Type::Caption.weak(format!("{}, {}, {}", o.title, length(frames / o.rate()), size(bytes(frames, ch, cx.prefs.audio.export.format)))));
            } else {
                hint(ui, "Nothing is open.");
            }
            ui.add_space(space::XS);
            let free = self.job.is_none() && self.pick.is_none();
            let r = ui.add_enabled_ui(free && deck.open.is_some(), |ui| primary_button(ui, Icon::Export, "Export")).inner;
            if r.on_hover_text("Choose a name and a place (Ctrl+E)").clicked() {
                self.ask_open(cx, deck);
            }

            if let Some((index, names)) = game {
                section_label(ui, "Many sounds");
                self.many(ui, cx, deck, list, (index, names), &fx, free);
            }
            if let Some(job) = &self.job {
                section_label(ui, "Working");
                ui.label(Type::Body.text(&job.label));
                ui.horizontal(|ui| {
                    let f = job.progress.fraction();
                    let w = ui.available_width() - 32.0;
                    progress_bar(ui, w, (f > 0.0).then_some(f));
                    if icon_button(ui, Icon::Close, "Stop").clicked() {
                        job.cancel();
                    }
                });
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn many(&mut self, ui: &mut egui::Ui, cx: &mut Cx, deck: &Deck, list: &List, (index, names): (&Arc<AudioIndex>, &Names), fx: &FxSettings, free: bool) {
        let bank = match deck.item() {
            Some(Item::Game(i)) => Some(index.sounds[*i].group),
            _ => None,
        };
        // Who marks sounds means those.
        if list.marked.len() > 1 && self.marked != list.marked.len() {
            self.many = Many::Marked;
        }
        self.marked = list.marked.len();
        // What cannot be chosen now gives way to what can.
        if self.many == Many::Marked && list.marked.len() < 2 || self.many == Many::Bank && bank.is_none() {
            self.many = Many::Listed;
        }
        let playable = |i: &usize| index.sounds[*i].playable();
        let mut choice = |ui: &mut egui::Ui, what: Many, name: &str, n: usize| {
            if text_row(ui, self.many == what, None, name, &count(n)).clicked() {
                self.many = what;
            }
        };
        if list.marked.len() > 1 {
            choice(ui, Many::Marked, "The marked sounds", list.marked.iter().filter(|i| playable(i)).count());
        }
        if let Some(b) = bank {
            let n = names.banks[b].sounds.clone().filter(|i| playable(i)).count();
            choice(ui, Many::Bank, &format!("Its bank, {}", names.banks[b].title), n);
        }
        let all = list.found().len() == names.sounds.len();
        choice(ui, Many::Listed, if all { "Every sound of the game" } else { "Every sound in the list" }, list.found().iter().filter(|i| playable(i)).count());
        let chosen = || -> Vec<usize> {
            match (self.many, bank) {
                (Many::Bank, Some(b)) => names.banks[b].sounds.clone().filter(|i| playable(i)).collect(),
                (Many::Marked, _) => list.marked.iter().copied().filter(|i| playable(i)).collect(),
                _ => list.found().iter().copied().filter(|i| playable(i)).collect(),
            }
        };
        let sum = |sounds: &[usize]| {
            let one = |i: &usize| {
                let s = &index.sounds[*i].info;
                bytes(f64::from(s.samples) / f64::from(fx.rate()), if fx.is_clean() { s.channels } else { 2 }, cx.prefs.audio.export.format)
            };
            sounds.iter().map(one).sum::<u64>()
        };
        let sounds = chosen();
        ui.label(Type::Caption.weak(format!("About {} in all", size(sum(&sounds)))));
        ui.add_space(space::XS);
        let r = ui.add_enabled_ui(free && !sounds.is_empty(), |ui| icon_text_button(ui, Icon::Folder, "Export to a folder")).inner;
        if r.on_hover_text("One folder for each bank when there are several. Files of the same name are replaced").clicked() {
            self.ask_many(cx, sounds);
        }
        if list.marked.len() < 2 {
            ui.add_space(space::XS);
            hint(ui, "Hold Ctrl or Shift in the list to mark several sounds.");
        }
    }
}

/// The effects an export goes through.
fn effects(cx: &Cx) -> FxSettings {
    if cx.prefs.audio.export.effects { cx.prefs.audio.fx } else { FxSettings::default() }
}

/// What is added to file names when effects are on.
fn suffix(cx: &Cx) -> String {
    let a = &cx.prefs.audio;
    if effects(cx).is_clean() {
        String::new()
    } else if a.preset.is_empty() {
        " (effects)".into()
    } else {
        format!(" ({})", a.preset.to_lowercase())
    }
}

fn with_wav(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".wav");
    path.with_file_name(name)
}

fn bytes(frames: f64, channels: u16, format: WavFormat) -> u64 {
    let sample = if format == WavFormat::Pcm16 { 2.0 } else { 4.0 };
    (frames * f64::from(channels) * sample) as u64 + 44
}

/// Writes one sound and returns its length in seconds.
fn write(path: &Path, s: &Sound, fx: &FxSettings, part: Option<(usize, usize)>, set: &ExportPrefs, p: &Progress) -> Result<f64> {
    let whole = fx.is_clean() && part.is_none();
    let made: Arc<Pcm> = match part {
        _ if !fx.is_clean() => Arc::new(render_with(&s.pcm, fx, part, set.tail, p)?),
        Some((a, b)) => Arc::new(s.pcm.slice(a, b)),
        None => Arc::clone(&s.pcm),
    };
    p.check_cancelled()?;
    let loops = s.loop_points.filter(|_| whole && set.loops);
    wav::write(path, &made, set.format, loops).with_context(|| path.file_name().unwrap_or_default().to_string_lossy().into_owned())?;
    Ok(made.duration_secs())
}

/// A file for each sound: its name, under its bank when there are several, with its number when
/// another has the same name. Case does not tell files apart everywhere.
fn plan(index: &AudioIndex, sounds: &[usize], tag: &str) -> Vec<(usize, PathBuf)> {
    let banks: HashSet<usize> = sounds.iter().map(|&i| index.sounds[i].group).collect();
    let mut used = HashSet::new();
    let one = |&i: &usize| {
        let s = &index.sounds[i];
        let dir = if banks.len() > 1 { PathBuf::from(safe_file_name(&index.groups[s.group].name)) } else { PathBuf::new() };
        let mut file = dir.join(format!("{}.wav", safe_file_name(&format!("{}{tag}", s.info.name))));
        let mut n = s.info.index as usize;
        while !used.insert(file.to_string_lossy().to_lowercase()) {
            file = dir.join(format!("{}.wav", safe_file_name(&format!("{} #{n}{tag}", s.info.name))));
            n += index.sounds.len();
        }
        (i, file)
    };
    sounds.iter().filter(|&&i| index.sounds[i].playable()).map(one).collect()
}

/// Decodes and writes on several threads. Returns what went wrong with single sounds; a full disk
/// or a folder that cannot be written ends it.
fn write_all(index: &AudioIndex, files: &[(usize, PathBuf)], dir: &Path, fx: &FxSettings, set: &ExportPrefs, p: &Progress) -> Result<Vec<String>> {
    p.set_stage("Exporting", files.len());
    for d in files.iter().filter_map(|(_, f)| f.parent()).collect::<HashSet<_>>() {
        std::fs::create_dir_all(dir.join(d)).context("the folder cannot be written to")?;
    }
    let (next, bad, stop) = (AtomicUsize::new(0), Mutex::new(Vec::new()), Mutex::new(None));
    let run = || {
        while let Some((i, file)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            if p.is_cancelled() || stop.lock().is_ok_and(|s| s.is_some()) {
                return;
            }
            let name = &index.sounds[*i].info.name;
            match index.decode(*i) {
                Ok(pcm) => {
                    let s = Sound::new(Arc::new(pcm), index.sounds[*i].info.loop_points);
                    if let Err(e) = write(&dir.join(file), &s, fx, None, set, p) {
                        if let Ok(mut s) = stop.lock() {
                            s.get_or_insert(e);
                        }
                        return;
                    }
                }
                Err(e) => {
                    if let Ok(mut b) = bad.lock() {
                        b.push(format!("{name}: {e:#}"));
                    }
                }
            }
            p.step();
        }
    };
    // Long music takes 100 MB each while it is worked on, so not every core at once.
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 6).min(files.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(run);
        }
    });
    p.check_cancelled()?;
    if let Some(e) = stop.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(e);
    }
    Ok(bad.into_inner().unwrap_or_else(|e| e.into_inner()))
}
