//! Sheets as files, as sound, and as the other formats of the Export panel.

use super::sheet::{clock, present};
use super::rpc::Reply;
use super::{Director, cast};
use crate::core::project::ProjectSheet;
use crate::sections::music::shelf;
use anyhow::{Context as _, Result, bail, ensure};
use audio::bank::Pcm;
use audio::bank::wav::{self, WavFormat};
use data::game::Progress;
use music::Sheet;
use music::formats::smf::{Fit, Outside};
use music::formats::{self, Found, Opened, composer, letters, smf, studio};
use music::notation::{Arrange, Options, PartOf, convert, layout, musicxml, pdf};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Recordings kept between requests, in bytes. More than this is let go before the next is read.
const KEEP: usize = 768 << 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenSheet {
    /// A sheet by its name: one of yours, the project's, or one of the tunes to begin with.
    sheet: Option<String>,
    /// Or a file: Sky Studio, Sky Music, note text or a MIDI file.
    path: Option<PathBuf>,
    midi: Option<MidiArg>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MidiArg {
    /// Tracks to keep, from 1, and who plays each. Those left out of the list are left out; with no list the
    /// app's own choice is taken.
    #[serde(default)]
    tracks: Vec<TrackArg>,
    /// Musical key; the one that fits most notes if left out.
    key: Option<String>,
    /// What to do with notes outside the key: `nearest` or `leave out`.
    outside: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackArg {
    track: usize,
    instrument: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveSheet {
    path: Option<PathBuf>,
    #[serde(default)]
    overwrite: bool,
    /// Keep it in the film's project instead of as a file of its own.
    #[serde(default)]
    in_project: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportSheet {
    path: Option<PathBuf>,
    #[serde(default)]
    overwrite: bool,
    format: String,
    /// For wav: `16-bit` or `float`.
    quality: Option<String>,
    /// For musicxml and pdf: `hands` (a treble and a bass staff) or `each` (a staff for each layer).
    staves: Option<String>,
}

impl Director {
    /// The recordings of the instruments of a sheet, read when they are not yet.
    fn kits(&mut self, s: &Sheet) -> Result<HashMap<String, Arc<music::Loaded>>> {
        let all = self.instruments()?;
        if self.kits.values().map(|k| k.bytes()).sum::<usize>() > KEEP {
            self.kits.clear();
        }
        let mut out = HashMap::new();
        for l in &s.layers {
            let id = present(&all, &l.instrument).to_owned();
            let kit = match self.kits.get(&id) {
                Some(k) => k.clone(),
                None => {
                    let k = all.load(&id, &Progress::default())?;
                    self.kits.insert(id, k.clone());
                    k
                }
            };
            out.insert(l.instrument.clone(), kit);
        }
        Ok(out)
    }

    /// The sheet as it sounds, with every layer that is heard.
    pub(super) fn render_sheet(&mut self, s: &Sheet) -> Result<Pcm> {
        ensure!(s.count() > 0, "the sheet has no notes yet; add some with set_notes");
        ensure!((0..s.layers.len()).any(|i| s.heard(i) && !s.layers[i].notes.is_empty()), "every layer that has notes is muted");
        let kits = self.kits(s)?;
        music::engine::render(s, &kits, None, &Progress::default())
    }

    /// The sound of the sheet at hand for the film, as a file of the app's own.
    pub(super) fn sheet_sound(&mut self) -> Result<(film::SoundSource, String, f32)> {
        let s = (**self.draft.sheet()).clone();
        let pcm = self.render_sheet(&s)?;
        let dir = crate::core::DIRS.data_dir().join("sounds");
        let path = data::paths::timestamped_file(&dir, &data::paths::safe_file_name(&s.name), "wav");
        wav::write(&path, &pcm, WavFormat::Float32, None)?;
        Ok((film::SoundSource::File(path), s.name.clone(), pcm.duration_secs() as f32))
    }

    /// How loud the sheet is as it goes on.
    pub(super) fn listen_sheet(&mut self) -> Result<Reply> {
        let s = (**self.draft.sheet()).clone();
        let pcm = self.render_sheet(&s)?;
        let secs = pcm.duration_secs() as f32;
        let db = |v: f32| if v > 1e-6 { format!("{:.1}", 20.0 * v.log10()) } else { "-inf".into() };
        let (peak, rms) = (pcm.peak(), pcm.rms());
        let mut out = format!("Sheet {}: {} on {} layers. Peak {} dBFS, average level {} dBFS.", s.name, clock(f64::from(secs)), s.layers.iter().filter(|l| !l.notes.is_empty()).count(), db(peak), db(rms));
        if peak >= 0.999 {
            out.push_str(" It clips: lower the volume of a layer.");
        } else if rms < 0.01 {
            out.push_str(" It is very quiet: raise the volume of a layer, up to 1.5.");
        }
        out.push_str(&format!(" A bar is {:.1} s.\n", s.secs(f64::from(s.bar()))));
        let peaks = audio::dsp::analysis::Peaks::new(&pcm);
        out.push_str(&cast::loudness(&s.name, secs, &peaks));
        Ok(out.into())
    }

    /// Opens a sheet in place of the one at hand; `undo` with `what: sheet` brings the old one back.
    pub fn open_sheet(&mut self, o: OpenSheet) -> Result<Reply> {
        let (opened, home, mut notes): (Opened, Option<PathBuf>, Vec<String>) = match (&o.sheet, &o.path) {
            (Some(name), None) => {
                ensure!(o.midi.is_none(), "`midi` is for a MIDI file given as `path`");
                self.sheet_by_name(name)?
            }
            (None, Some(p)) => self.sheet_from_file(p, o.midi.as_ref())?,
            _ => bail!("give either `sheet` (a name from find sheets) or `path` (a file)"),
        };
        let s = opened.sheet;
        let head = self.sheet_head(&s)?;
        self.draft.edit("open sheet", |d| *d = s);
        self.sheet_path = home;
        notes.splice(0..0, opened.remarks);
        let more: String = notes.iter().map(|n| format!("\n{n}")).collect();
        Ok(format!("Opened ({}). {head}{more}\nRead the notes with `sheet`.", opened.kind).into())
    }

    fn sheet_by_name(&mut self, name: &str) -> Result<(Opened, Option<PathBuf>, Vec<String>)> {
        let n = name.trim();
        let same = |s: &str| s.trim().eq_ignore_ascii_case(n);
        let kind = |sheet: Sheet, kind: &'static str| Opened { sheet, kind, remarks: Vec::new() };
        if let Some(e) = shelf::read_folder(&shelf::folder()).into_iter().find(|e| same(&e.name)) {
            let s = shelf::read_own(&e.path).with_context(|| format!("{} could not be read", e.path.display()))?;
            return Ok((kind(s, "one of your sheets"), Some(e.path), Vec::new()));
        }
        if let Some(p) = self.project.sheets.iter().find(|p| same(&p.sheet.name)) {
            return Ok((kind(p.sheet.clone(), "the project's sheet"), None, Vec::new()));
        }
        if let Some(t) = music::tunes::all().into_iter().find(|t| same(&t.name)) {
            return Ok((kind(t, "a tune to begin with"), None, Vec::new()));
        }
        bail!("there is no sheet called {name}; find sheets lists yours, the project's and the tunes")
    }

    fn sheet_from_file(&mut self, p: &std::path::Path, midi: Option<&MidiArg>) -> Result<(Opened, Option<PathBuf>, Vec<String>)> {
        ensure!(p.is_absolute() && p.is_file(), "{} is not a file; give the full path", p.display());
        ensure!(std::fs::metadata(p).is_ok_and(|m| m.len() <= formats::MOST_BYTES as u64), "that file is too large to be a sheet");
        let bytes = std::fs::read(p).with_context(|| format!("reading {}", p.display()))?;
        let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        match formats::open(&bytes, &stem)? {
            Found::Sheets(mut all) => {
                ensure!(midi.is_none(), "`midi` is for a MIDI file; this one is a sheet");
                let mut notes = Vec::new();
                if all.len() > 1 {
                    notes.push(format!("The file has {} sheets; the first is open.", all.len()));
                }
                let first = all.remove(0);
                // Our own file goes on in itself.
                let home = (first.kind == "Sheet" && p.parent() == Some(shelf::folder().as_path())).then(|| p.to_path_buf());
                Ok((first, home, notes))
            }
            Found::Midi(song) => {
                let (opened, notes) = self.fit_midi(&song, midi)?;
                Ok((opened, None, notes))
            }
        }
    }

    /// A MIDI file on the pad, as the dialog of the Music section would put it, with its choices told.
    fn fit_midi(&mut self, song: &smf::Song, a: Option<&MidiArg>) -> Result<(Opened, Vec<String>)> {
        let all = self.instruments()?;
        let ids: Vec<&str> = all.list.iter().map(|i| i.id.as_str()).collect();
        let mut tracks = song.suggest(&ids);
        if let Some(a) = a.filter(|a| !a.tracks.is_empty()) {
            tracks = vec![None; song.tracks.len()];
            for t in &a.tracks {
                ensure!((1..=song.tracks.len()).contains(&t.track), "the file has {} tracks, numbered from 1", song.tracks.len());
                tracks[t.track - 1] = Some(self.instrument(&t.instrument)?.id);
            }
        }
        ensure!(tracks.iter().any(Option::is_some), "no track is kept");
        let outside = match a.and_then(|a| a.outside.as_deref()).map(str::to_lowercase).as_deref() {
            None | Some("nearest") => Outside::Nearest,
            Some("leave out" | "leave_out") => Outside::LeaveOut,
            Some(o) => bail!("`outside` is nearest or leave out, not {o}"),
        };
        let tonic = a.and_then(|a| a.key.as_deref()).map(super::sheet::tonic).transpose()?;
        let fit = Fit { tracks, tonic, outside };
        let (opened, r) = song.fit(&fit);
        let mut notes = vec![format!("The MIDI file has {} tracks, {} beats a minute.", song.tracks.len(), song.bpm.round())];
        for (n, t) in song.tracks.iter().enumerate() {
            let name = if t.name.trim().is_empty() { format!("track {}", n + 1) } else { t.name.trim().to_owned() };
            let plays = fit.tracks[n].as_deref().map_or("left out".to_owned(), |i| format!("plays as {i}"));
            notes.push(format!("  Track {} ({name}, {} notes) {plays}.", n + 1, t.notes.len()));
        }
        let share = 100 * r.total.saturating_sub(r.outside) / r.total.max(1);
        notes.push(format!(
            "{} of {} notes are in the key of {} ({share}%); {} outside it {}; {} beyond the pad's two octaves moved into them; {} fell together with another on the same key.",
            r.total.saturating_sub(r.outside),
            r.total,
            music::pad::TONICS[usize::from(r.tonic) % 12],
            r.outside,
            if outside == Outside::Nearest { "play the closest key" } else { "are left out" },
            r.folded,
            r.merged
        ));
        if song.tempo_changes > 0 {
            notes.push("The tempo changes on the way; a sheet has one tempo, so the notes keep their times and the bars may not line up.".into());
        }
        Ok((opened, notes))
    }

    pub fn save_sheet(&mut self, a: SaveSheet) -> Result<Reply> {
        let s = (**self.draft.sheet()).clone();
        ensure!(s.count() > 0, "the sheet has no notes yet; there is nothing to save");
        if a.in_project {
            ensure!(a.path.is_none(), "give either `path` or `in_project`");
            let same = |p: &ProjectSheet| p.sheet.name.eq_ignore_ascii_case(&s.name);
            match self.project.sheets.iter().position(same) {
                Some(i) => self.project.sheets[i].sheet = s.clone(),
                None => {
                    let id = self.project.new_id();
                    self.project.sheets.push(ProjectSheet { id, sheet: s.clone() });
                }
            }
            return Ok(format!("The project keeps \u{201c}{}\u{201d}. Save the film with save_film for it to go into the file.", s.name).into());
        }
        let again = a.path.is_none() && self.sheet_path.is_some();
        let path = self.target_named(a.path.or_else(|| self.sheet_path.clone()), shelf::folder(), Some("json"), a.overwrite || again, &s.name)?;
        let part = path.with_extension("half");
        std::fs::write(&part, formats::to_own(&s)).and_then(|()| std::fs::rename(&part, &path)).with_context(|| format!("writing {}", path.display()))?;
        self.sheet_path = Some(path.clone());
        Ok(format!("Saved {}. The person finds it among their sheets in Sky Toybox.", path.display()).into())
    }

    pub fn export_sheet(&mut self, a: ExportSheet) -> Result<Reply> {
        let s = (**self.draft.sheet()).clone();
        ensure!(s.count() > 0, "the sheet has no notes yet; there is nothing to export");
        let (ext, what) = match a.format.to_lowercase().as_str() {
            "studio" => ("txt", "Sky Studio sheet"),
            "composed" => ("json", "Sky Music sheet, composed"),
            "recorded" => ("json", "Sky Music sheet, recorded"),
            "letters" | "text" => ("txt", "note text"),
            "midi" => ("mid", "MIDI file"),
            "wav" => ("wav", "sound"),
            "musicxml" => ("musicxml", "MusicXML"),
            "pdf" => ("pdf", "staff notation as PDF"),
            f => bail!("there is no format {f}; there are studio, composed, recorded, letters, midi, wav, musicxml and pdf"),
        };
        let all = self.instruments()?;
        let pad = |id: &str| all.get(present(&all, id)).map_or(music::Pad::Fifteen, |i| i.pad);
        let (bytes, remarks): (Vec<u8>, Vec<String>) = match a.format.to_lowercase().as_str() {
            "studio" => same(studio::write(&s)),
            "composed" => same(composer::write_composed(&s)),
            "recorded" => same(composer::write_recorded(&s)),
            "letters" | "text" => same(letters::write(&s, pad)),
            "midi" => (smf::write(&s), Vec::new()),
            "wav" => {
                let format = match a.quality.as_deref().unwrap_or("16-bit") {
                    "16-bit" | "16" => WavFormat::Pcm16,
                    "float" | "32" | "32-bit float" => WavFormat::Float32,
                    q => bail!("`quality` is 16-bit or float, not {q}"),
                };
                let pcm = self.render_sheet(&s)?;
                let path = self.target_named(a.path, self.prefs.exports(), Some(ext), a.overwrite, &s.name)?;
                wav::write(&path, &pcm, format, None)?;
                return Ok(format!("Saved {} ({what}, {}).", path.display(), clock(pcm.duration_secs())).into());
            }
            _ => {
                let each = match a.staves.as_deref().unwrap_or("hands") {
                    "hands" => false,
                    "each" => true,
                    v => bail!("`staves` is hands or each, not {v}"),
                };
                let parts = (0..s.layers.len())
                    .filter(|i| !s.layers[*i].muted && !s.layers[*i].notes.is_empty())
                    .map(|i| {
                        let l = &s.layers[i];
                        let title = all.get(present(&all, &l.instrument)).map(|x| (x.title.clone(), x.sustain));
                        let name = if l.name.trim().is_empty() { title.as_ref().map_or(l.instrument.clone(), |t| t.0.clone()) } else { l.name.clone() };
                        PartOf { layer: i, name, sustains: title.map_or_else(|| music::instrument::holds(&l.instrument), |t| t.1) }
                    })
                    .collect();
                let score = convert(&s, &Options { arrange: if each { Arrange::Parts } else { Arrange::Hands }, parts });
                if ext == "musicxml" {
                    (musicxml::write(&score).into_bytes(), Vec::new())
                } else {
                    let pages = layout::pages(&score, &|_| false);
                    let (bytes, unset) = pdf::write(&pages, &score.title);
                    (bytes, if unset > 0 { vec![format!("{unset} letters are not in the PDF's font and show as question marks.")] } else { Vec::new() })
                }
            }
        };
        let path = self.target_named(a.path, self.prefs.exports(), Some(ext), a.overwrite, &s.name)?;
        std::fs::write(&path, &bytes).with_context(|| format!("writing {}", path.display()))?;
        let more: String = remarks.iter().map(|r| format!("\n{r}")).collect();
        Ok(format!("Saved {} ({what}, {} bytes).{more}", path.display(), bytes.len()).into())
    }
}

fn same((text, remarks): (String, Vec<String>)) -> (Vec<u8>, Vec<String>) {
    (text.into_bytes(), remarks)
}
