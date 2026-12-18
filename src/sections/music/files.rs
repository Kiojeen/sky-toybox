//! Sheets from files and into files: what players share, MIDI files, pictures and sound.

use super::desk::Home;
use super::{P, Room, pages};
use crate::core::jobs::{self, Job};
use crate::core::pick::{self, Filter, Pick};
use crate::core::{Action, Cx, DIRS, SoundPick};
use audio::bank::wav::{self, WavFormat};
use data::paths::safe_file_name;
use egui::{Modal, vec2};
use film::SoundSource;
use music::formats::smf::{Fit, Outside, Report, Song};
use music::formats::{self, Found, Opened, composer, letters, smf, studio};
use music::pad::TONICS;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ui::icon::{Icon, icon_text_button, primary_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, dialog_frame, hint, property_with, scroll_body, section_label, segmented, status_box, text_row};

/// Files that may be sheets.
pub const EXTENSIONS: [&str; 7] = ["txt", "json", "skysheet", "mid", "midi", "rmi", "kar"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Studio,
    Composed,
    Recorded,
    Letters,
    Midi,
    Picture,
    Notation,
    Sound,
}

/// What staff notation is written as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScoreFile {
    #[default]
    Pdf,
    MusicXml,
    Picture,
}

impl ScoreFile {
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Pdf, Self::MusicXml, Self::Picture];

    pub fn filter(self) -> Filter {
        match self {
            Self::Pdf => ("PDF", &["pdf"]),
            Self::MusicXml => ("MusicXML", &["musicxml", "xml"]),
            Self::Picture => ("PNG picture", &["png"]),
        }
    }
}

impl Format {
    pub const ALL: [Self; 8] = [Self::Studio, Self::Composed, Self::Recorded, Self::Letters, Self::Midi, Self::Picture, Self::Notation, Self::Sound];

    pub fn label(self) -> &'static str {
        match self {
            Self::Studio => "Sky Studio sheet",
            Self::Composed => "Sky Music, composed",
            Self::Recorded => "Sky Music, recorded",
            Self::Letters => "Note text",
            Self::Midi => "MIDI file",
            Self::Picture => "Picture of pads",
            Self::Notation => "Sheet music",
            Self::Sound => "Sound",
        }
    }

    pub fn filter(self) -> Filter {
        match self {
            Self::Studio => ("Sky Studio sheet", &["txt", "json", "skysheet"]),
            Self::Composed | Self::Recorded => ("Sky Music sheet", &["json"]),
            Self::Letters => ("Text", &["txt"]),
            Self::Midi => ("MIDI file", &["mid", "midi"]),
            Self::Picture => ("PNG picture", &["png"]),
            // Unless another kind was chosen: see [`ScoreFile`].
            Self::Notation => ScoreFile::Pdf.filter(),
            Self::Sound => ("WAV sound", &["wav"]),
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Studio => "The text file most players share. Sky Studio on phones opens it, and so do the apps that play sheets",
            Self::Composed => "For the composer of the Sky Music web app, with layers and instruments",
            Self::Recorded => "For the player of the Sky Music web app. Notes keep their exact times",
            Self::Letters => "A1 to C5, for a chat or a post. Notes struck together stand together",
            Self::Midi => "For music programs, with a track for each layer and the pitches you hear",
            Self::Picture => "Pages of small pads to print or to look at while playing",
            Self::Notation => "Staff notation: A4 pages to print as PDF or pictures, or MusicXML for MuseScore and other notation programs",
            Self::Sound => "The sheet as it sounds here, with every layer",
        }
    }
}

/// What a file said that the sheet could not take over.
pub struct Remarks {
    pub title: String,
    pub lines: Vec<String>,
}

/// A MIDI file that waits to be fitted to the pad.
pub struct Fitting {
    song: Song,
    fit: Fit,
    made: Option<(Fit, Opened, Report)>,
}

type Read = (String, Result<Found, String>);

#[derive(Default)]
pub struct Files {
    open: Option<Pick>,
    reading: Option<Job<Vec<Read>>>,
    /// MIDI files that were opened together are asked about one after the other.
    fitting: Vec<Fitting>,
    save: Option<(Format, Pick)>,
    writing: Option<Job<(PathBuf, String)>>,
    film: Option<Job<SoundPick>>,
    last: Option<PathBuf>,
    pub remarks: Option<Remarks>,
}

impl Files {
    pub fn is_busy(&self) -> bool {
        self.writing.is_some() || self.save.is_some()
    }

    /// A dialog is over the section.
    pub fn is_asking(&self) -> bool {
        !self.fitting.is_empty()
    }
}

fn read(paths: Vec<PathBuf>) -> Vec<Read> {
    paths
        .into_iter()
        .map(|p| {
            let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let file = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > formats::MOST_BYTES as u64);
            let found = if big {
                Err("This file is too large to be a sheet".to_owned())
            } else {
                std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| formats::open(&b, &name).map_err(|e| format!("{e:#}")))
            };
            (file, found)
        })
        .collect()
}

impl Room {
    // ---- in ----

    pub fn ask_import(&mut self, cx: &Cx) {
        if self.files.open.is_none() {
            let dir = data::paths::home_dir().unwrap_or_default();
            self.files.open = Some(Pick::many(cx.ctx, &dir, "Import sheets", Some(("Sheets and MIDI files", &EXTENSIONS))));
        }
    }

    pub fn import(&mut self, cx: &mut Cx, paths: Vec<PathBuf>) {
        if self.files.reading.is_none() && !paths.is_empty() {
            self.files.reading = Some(Job::start(cx.jobs, cx.ctx, "Reading sheets", move |_| Ok(read(paths))));
        }
    }

    /// Dialogs and workers. Every frame.
    pub fn work_files(&mut self, cx: &mut Cx) {
        let dropped: Vec<PathBuf> = cx.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.extension().is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))).collect());
        if let Some(paths) = pick::chosen_many(&mut self.files.open) {
            self.import(cx, paths);
        }
        self.import(cx, dropped);
        if let Some(Ok(found)) = jobs::take(&mut self.files.reading) {
            self.take_in(cx, found);
        }
        if let Some((format, mut pick)) = self.files.save.take() {
            let mut slot = Some(pick);
            match (pick::chosen(&mut slot), slot) {
                (Some(path), _) => self.save(cx, format, path),
                (None, Some(p)) => {
                    pick = p;
                    self.files.save = Some((format, pick));
                }
                (None, None) => {}
            }
        }
        match jobs::take(&mut self.files.writing) {
            Some(Ok((path, text))) => cx.notes.saved(text, path),
            Some(Err(e)) => cx.notes.error(format!("The sheet was not exported: {e:#}")),
            None => {}
        }
        match jobs::take(&mut self.files.film) {
            Some(Ok(p)) => cx.act(Action::SoundToFilm(p)),
            Some(Err(e)) => cx.notes.error(format!("The sheet could not be handed to the film: {e:#}")),
            None => {}
        }
    }

    /// Opens what was read: the last sheet on the desk, the others in the list.
    pub fn take_in(&mut self, cx: &mut Cx, found: Vec<Read>) {
        let mut sheets: Vec<Opened> = Vec::new();
        let mut bad = Vec::new();
        for (file, f) in found {
            match f {
                Ok(Found::Sheets(s)) => sheets.extend(s),
                Ok(Found::Midi(song)) => {
                    let ids: Vec<&str> = self.stand.all.iter().flat_map(|a| a.list.iter().map(|i| i.id.as_str())).collect();
                    let tracks = if ids.is_empty() { song.tracks.iter().map(|_| Some("Piano".to_owned())).collect() } else { song.suggest(&ids) };
                    self.files.fitting.push(Fitting { song: *song, fit: Fit { tracks, tonic: None, outside: Outside::Nearest }, made: None });
                }
                Err(e) => bad.push(format!("{file}: {e}")),
            }
        }
        if let Some(first) = bad.first() {
            let more = if bad.len() > 1 { format!(" (and {} more)", bad.len() - 1) } else { String::new() };
            cx.notes.error(format!("{first}{more}"));
        }
        let Some(last) = sheets.pop() else { return };
        let others = sheets.len();
        for o in &sheets {
            if let Err(e) = self.shelf.add(&o.sheet) {
                cx.notes.error(format!("\u{201c}{}\u{201d} was not kept: {e}", o.sheet.name));
                return;
            }
        }
        let (name, kind) = (last.sheet.name.clone(), last.kind);
        self.take_up(cx, last);
        if bad.is_empty() {
            let more = if others > 0 { format!(" and {others} more, which are in the list") } else { String::new() };
            cx.notes.info(format!("Opened \u{201c}{name}\u{201d} ({kind}){more}"));
        }
    }

    /// Opens a sheet that came from outside and keeps it at once.
    fn take_up(&mut self, cx: &mut Cx, o: Opened) {
        self.open(cx, o.sheet, Home::New);
        self.desk.kept = u64::MAX;
        self.shelf.keep(cx, &mut self.desk);
        self.files.remarks = (!o.remarks.is_empty()).then(|| Remarks { title: format!("From the file ({})", o.kind), lines: o.remarks });
        if self.files.remarks.is_some() {
            self.want = Some(P::Sheet);
        }
    }

    /// Text from outside: a sheet that somebody copied from a chat.
    pub fn paste_text(&mut self, cx: &mut Cx, text: &str) {
        match formats::open(text.as_bytes(), "Pasted sheet") {
            Ok(f @ Found::Sheets(_)) => self.take_in(cx, vec![(String::new(), Ok(f))]),
            Ok(Found::Midi(_)) => {}
            Err(_) => cx.notes.info("What you copied is not a sheet. Note text such as A1 B2 A1A3 can be pasted here"),
        }
    }

    /// How a MIDI file goes onto the pad, with what becomes of its notes.
    pub fn fitting(&mut self, cx: &mut Cx) {
        let Some(f) = self.files.fitting.first_mut() else { return };
        let mut done = None;
        if f.made.as_ref().is_none_or(|m| m.0 != f.fit) {
            let (opened, report) = f.song.fit(&f.fit);
            f.made = Some((f.fit.clone(), opened, report));
        }
        let all = self.stand.all.clone();
        let title = |id: &str| all.as_ref().and_then(|a| a.get(id)).map_or_else(|| id.to_owned(), |i| i.title.clone());
        let m = Modal::new(egui::Id::unique("fit-midi")).frame(dialog_frame()).show(cx.ctx, |ui| {
            let p = palette();
            ui.set_width(600.0);
            ui.label(Type::Title.text(format!("Put \u{201c}{}\u{201d} on the pad", f.song.name)));
            ui.label(Type::Body.weak("The pad has fifteen notes of one musical key. Choose what to keep and who plays it."));
            ui.add_space(space::S);
            let Some((_, _, report)) = &f.made else { return };
            section_label(ui, "Tracks");
            let rows = f.song.tracks.len() as f32 * 28.0;
            let room = (ui.ctx().content_rect().height() - 420.0).max(90.0);
            egui::ScrollArea::vertical().max_height(rows.min(room)).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (n, t) in f.song.tracks.iter().enumerate() {
                    let slot = &mut f.fit.tracks[n];
                    let mut on = slot.is_some();
                    ui.horizontal(|ui| {
                        ui.set_height(24.0);
                        let name = if t.name.trim().is_empty() { format!("Track {}", n + 1) } else { t.name.clone() };
                        let (cell, _) = ui.allocate_exact_size(vec2(250.0, 24.0), egui::Sense::hover());
                        let mut c = ui.new_child(egui::UiBuilder::new().id_salt(("name", n)).max_rect(cell).layout(egui::Layout::left_to_right(egui::Align::Center)));
                        c.set_clip_rect(cell);
                        if c.checkbox(&mut on, &name).on_hover_text(&name).changed() {
                            *slot = on.then(|| "Piano".to_owned());
                        }
                        let (cell, _) = ui.allocate_exact_size(vec2(76.0, 24.0), egui::Sense::hover());
                        ui.painter().text(cell.right_center(), egui::Align2::RIGHT_CENTER, format!("{} notes", ui::widgets::count(t.notes.len())), Type::Caption.font(), p.text_weak);
                        ui.add_space(space::S);
                        ui.add_enabled_ui(on, |ui| {
                            let now = slot.clone().unwrap_or_default();
                            egui::ComboBox::from_id_salt(("sound", n)).selected_text(if on { title(&now) } else { "Left out".into() }).width(ui.available_width() - space::S).height(320.0).show_ui(ui, |ui| {
                                for i in all.iter().flat_map(|a| &a.list) {
                                    if ui.selectable_label(i.id == now, &i.title).clicked() {
                                        *slot = Some(i.id.clone());
                                    }
                                }
                            });
                        });
                    });
                }
            });

            section_label(ui, "Notes");
            property_with(ui, "Musical key", |ui| {
                let best = format!("The one that fits best ({})", TONICS[usize::from(report.tonic) % 12]);
                let text = f.fit.tonic.map_or_else(|| best.clone(), |t| TONICS[usize::from(t)].to_owned());
                egui::ComboBox::from_id_salt("fit-key").selected_text(text).width(220.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut f.fit.tonic, None, best);
                    for (t, name) in TONICS.iter().enumerate() {
                        ui.selectable_value(&mut f.fit.tonic, Some(t as u8), *name);
                    }
                });
            });
            property_with(ui, "Outside it", |ui| {
                segmented(ui, &mut f.fit.outside, &[(Outside::Nearest, "Play the closest key"), (Outside::LeaveOut, "Leave out")]);
            });
            ui.add_space(space::XS);
            for line in fit_lines(report, f.fit.outside, f.song.tempo_changes) {
                hint(ui, line);
            }
            ui.add_space(space::M);
            ui.horizontal(|ui| {
                let some = report.total > 0 && f.fit.tracks.iter().any(Option::is_some);
                if ui.add_enabled_ui(some, |ui| primary_button(ui, Icon::Music, "Make the sheet")).inner.on_disabled_hover_text("Choose a track first").clicked() {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    done = Some(false);
                }
            });
        });
        if m.should_close() {
            done = done.or(Some(false));
        }
        match done {
            Some(make) => {
                let f = self.files.fitting.remove(0);
                if let (true, Some((_, opened, _))) = (make, f.made) {
                    self.take_up(cx, opened);
                }
            }
            None => cx.ctx.request_repaint_after_secs(0.5),
        }
    }

    // ---- out ----

    fn filter_of(&self, cx: &Cx, f: Format) -> Filter {
        if f == Format::Notation { cx.prefs.music.score_file.filter() } else { f.filter() }
    }

    fn suggestion(&self, cx: &Cx, f: Format) -> PathBuf {
        let dir = self.files.last.clone().unwrap_or_else(|| cx.prefs.exports());
        let ext = self.filter_of(cx, f).1[0];
        dir.join(format!("{}.{ext}", safe_file_name(&self.desk.sheet().name)))
    }

    /// Asks where the sheet goes, in the format of the Export panel.
    pub fn ask_export(&mut self, cx: &mut Cx) {
        if self.desk.sheet().count() == 0 {
            cx.notes.info("This sheet has no notes to export yet");
            return;
        }
        if !self.files.is_busy() {
            let f = cx.prefs.music.format;
            self.files.save = Some((f, Pick::save(cx.ctx, &self.suggestion(cx, f), "Export the sheet", Some(self.filter_of(cx, f)))));
        }
    }

    /// Writes the sheet to `path`.
    pub fn save(&mut self, cx: &mut Cx, f: Format, path: PathBuf) {
        self.files.last = path.parent().map(Path::to_path_buf);
        let sheet = Arc::clone(self.desk.sheet());
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let label = format!("Exporting {name}");
        let exported = format!("Exported {name}");
        let said = |(text, remarks): (String, Vec<String>)| (text.into_bytes(), remarks);
        let (bytes, remarks) = match f {
            Format::Studio => said(studio::write(&sheet)),
            Format::Composed => said(composer::write_composed(&sheet)),
            Format::Recorded => said(composer::write_recorded(&sheet)),
            Format::Letters => said(letters::write(&sheet, |id| self.stand.pad(id))),
            Format::Midi => (smf::write(&sheet), Vec::new()),
            Format::Picture => {
                let (ctx, choice) = (cx.ctx.clone(), self.paper(cx));
                self.files.writing = Some(Job::start(cx.jobs, cx.ctx, label, move |_| {
                    let n = pages::write(&ctx, &sheet, &choice, &path)?.len();
                    let text = if n > 1 { format!("{exported} and {} more pages beside it", n - 1) } else { exported };
                    Ok((path, text))
                }));
                return;
            }
            Format::Notation => {
                let (ctx, options, set) = (cx.ctx.clone(), self.score_options(cx), &cx.prefs.music);
                let (kind, white) = (set.score_file, set.white);
                self.files.remarks = None;
                self.files.writing = Some(Job::start(cx.jobs, cx.ctx, label, move |p| {
                    let text = match kind {
                        ScoreFile::MusicXml => {
                            super::score::write_musicxml(&sheet, &options, &path, p)?;
                            exported
                        }
                        ScoreFile::Pdf => match super::score::write_pdf(&sheet, &options, &path, p)? {
                            0 => exported,
                            _ => format!("{exported}. Some letters are not in the PDF's font and show as question marks; a picture keeps them"),
                        },
                        ScoreFile::Picture => match super::score::write_pictures(&ctx, &sheet, &options, white, &path, p)?.len() {
                            1 => exported,
                            n => format!("{exported} and {} more pages beside it", n - 1),
                        },
                    };
                    Ok((path, text))
                }));
                return;
            }
            Format::Sound => {
                let Some(kits) = self.stand.kits(&sheet) else {
                    cx.notes.info("The instruments are still being read. Try again in a moment");
                    return;
                };
                let quality = cx.prefs.music.quality;
                self.files.writing = Some(Job::start(cx.jobs, cx.ctx, label, move |p| {
                    let pcm = music::engine::render(&sheet, &kits, None, p)?;
                    wav::write(&path, &pcm, quality, None)?;
                    Ok((path, exported))
                }));
                return;
            }
        };
        self.files.remarks = (!remarks.is_empty()).then(|| Remarks { title: format!("In {name}"), lines: remarks });
        self.files.writing = Some(Job::start(cx.jobs, cx.ctx, label, move |_| {
            std::fs::write(&path, bytes)?;
            Ok((path, exported))
        }));
    }

    /// Plays the sheet into a sound for the film.
    pub fn to_film(&mut self, cx: &mut Cx) {
        let sheet = Arc::clone(self.desk.sheet());
        if self.files.film.is_some() || sheet.count() == 0 {
            return;
        }
        let Some(kits) = self.stand.kits(&sheet) else {
            cx.notes.info("The instruments are still being read. Try again in a moment");
            return;
        };
        let dir = DIRS.data_dir().join("sounds");
        self.files.film = Some(Job::start(cx.jobs, cx.ctx, "Playing the sheet for the film", move |p| {
            let pcm = music::engine::render(&sheet, &kits, None, p)?;
            let secs = pcm.frames() as f32 / pcm.sample_rate as f32;
            let path = data::paths::timestamped_file(&dir, &safe_file_name(&sheet.name), "wav");
            wav::write(&path, &pcm, WavFormat::Float32, None)?;
            Ok(SoundPick { source: SoundSource::File(path), label: sheet.name.clone(), trim: 0.0, secs, looping: false, effects: None })
        }));
    }

    pub fn export_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let some = self.desk.sheet().count() > 0;
        scroll_body(ui, "export", |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            section_label(ui, "As");
            let set = &mut cx.prefs.music;
            for f in Format::ALL {
                let ext = if f == Format::Notation { set.score_file.filter().1[0] } else { f.filter().1[0] };
                if text_row(ui, set.format == f, None, f.label(), &format!(".{ext}")).on_hover_text(f.about()).clicked() {
                    set.format = f;
                }
            }
            ui.spacing_mut().item_spacing.y = space::XS;
            ui.add_space(space::XS);
            hint(ui, format!("{}.", set.format.about()));
            match set.format {
                Format::Picture => {
                    property_with(ui, "Paper", |ui| segmented(ui, &mut set.white, &[(true, "White"), (false, "Dark")]));
                    property_with(ui, "Layers", |ui| segmented(ui, &mut set.every_layer, &[(true, "All"), (false, "Selected")]));
                }
                Format::Sound => {
                    property_with(ui, "Quality", |ui| segmented(ui, &mut set.quality, &[(WavFormat::Pcm16, "16-bit"), (WavFormat::Float32, "32-bit float")]));
                }
                Format::Notation => {
                    property_with(ui, "File", |ui| segmented(ui, &mut set.score_file, &[(ScoreFile::Pdf, "PDF"), (ScoreFile::MusicXml, "MusicXML"), (ScoreFile::Picture, "PNG")]));
                    property_with(ui, "Staves", |ui| segmented(ui, &mut set.each_staff, &[(false, "Two hands"), (true, "A staff each")]));
                    property_with(ui, "Layers", |ui| segmented(ui, &mut set.every_layer, &[(true, "All"), (false, "Selected")]));
                    if set.score_file == ScoreFile::Picture {
                        property_with(ui, "Paper", |ui| segmented(ui, &mut set.white, &[(true, "White"), (false, "Dark")]));
                    }
                }
                _ => {}
            }
            ui.add_space(space::XS);
            let busy = self.files.is_busy();
            let r = ui.add_enabled_ui(some && !busy, |ui| primary_button(ui, Icon::Export, "Export")).inner;
            if r.on_hover_text("Choose where it goes (Ctrl+E)").on_disabled_hover_text(if busy { "One moment" } else { "This sheet has no notes yet" }).clicked() {
                self.ask_export(cx);
            }
            self.show_remarks(ui, false);

            section_label(ui, "Elsewhere in the app");
            ui.add_enabled_ui(some, |ui| {
                if icon_text_button(ui, Icon::Film, "Add to the film").on_hover_text("The film gets the sheet as a sound, at its playhead").clicked() {
                    self.to_film(cx);
                }
                if icon_text_button(ui, Icon::Copy, "Copy as note text").on_hover_text("A1 to C5, to paste into a chat").clicked() {
                    let (text, _) = letters::write(self.desk.sheet(), |id| self.stand.pad(id));
                    cx.ctx.copy_text(text);
                    cx.notes.info("Copied the sheet as text");
                }
            });
        });
    }

    /// What was lost on the way in or out.
    pub fn show_remarks(&mut self, ui: &mut egui::Ui, coming_in: bool) {
        let Some(r) = self.files.remarks.as_ref().filter(|r| r.title.starts_with("From") == coming_in) else { return };
        ui.add_space(space::XS);
        status_box(ui, StatusKind::Info, &format!("{}\n{}", r.title, r.lines.join("\n")));
        if ui.button("All right").clicked() {
            self.files.remarks = None;
        }
    }
}

/// What becomes of a MIDI file's notes, in sentences.
fn fit_lines(r: &Report, outside: Outside, tempo_changes: usize) -> Vec<String> {
    let notes = |n: usize| if n == 1 { "1 note".to_owned() } else { format!("{} notes", ui::widgets::count(n)) };
    let mut out = Vec::new();
    if r.total == 0 {
        return vec!["No track is chosen.".into()];
    }
    let share = 100.0 * (r.total - r.outside.min(r.total)) as f32 / r.total as f32;
    out.push(format!("{} of {} are in the key of {} ({share:.0}%).", notes(r.total - r.outside.min(r.total)), ui::widgets::count(r.total), TONICS[usize::from(r.tonic) % 12]));
    if r.outside > 0 {
        let what = if outside == Outside::Nearest { "play the key closest to them" } else { "are left out" };
        out.push(format!("{} outside it {what}.", notes(r.outside)));
    }
    if r.folded > 0 {
        out.push(format!("{} beyond the pad's two octaves move into them.", notes(r.folded)));
    }
    if r.merged > 0 {
        out.push(format!("{} fall together with another on the same key.", notes(r.merged)));
    }
    if tempo_changes > 0 {
        out.push("The tempo changes on the way. The notes keep their times, the bars may not line up with them.".into());
    }
    out
}
