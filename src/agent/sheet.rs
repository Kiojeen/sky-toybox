//! Music: the sheet at hand, its settings and layers, and reading it back. Notes are in
//! `music_edit`, files and sound in `music_files`.

use super::find::like;
use super::sheet_text::{Board, write};
use super::rpc::Reply;
use super::{Director, Ref};
use anyhow::{Context as _, Result, bail, ensure};
use music::pad::TONICS;
use music::sheet::{Layer, Sheet, TEMPO};
use music::{Instrument, Instruments};
use serde::Deserialize;
use std::fmt::Write as _;
use std::sync::Arc;

/// Most lines of notes in one answer; the rest is read with `from_bar`.
const MOST_LINES: usize = 160;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheet {
    #[serde(default)]
    new: bool,
    name: Option<String>,
    author: Option<String>,
    arranger: Option<String>,
    bpm: Option<f32>,
    beats_per_bar: Option<u8>,
    key: Option<String>,
    #[serde(default)]
    layers: Vec<LayerArg>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerArg {
    layer: Option<Ref>,
    name: Option<String>,
    instrument: Option<String>,
    volume: Option<f32>,
    mute: Option<bool>,
    solo: Option<bool>,
    #[serde(default)]
    remove: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadSheet {
    layer: Option<Ref>,
    from_bar: Option<u32>,
    to_bar: Option<u32>,
}

/// The sound itself, or a piano for one that this install does not have.
pub fn present<'a>(all: &'a Instruments, id: &'a str) -> &'a str {
    if all.get(id).is_some() { id } else { all.get("Piano").or(all.list.first()).map_or(id, |i| &i.id) }
}

/// "2:07" or "9 s".
pub fn clock(secs: f64) -> String {
    let s = secs.round() as u64;
    if s < 60 { format!("{secs:.1} s") } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// A musical key by its name, with sharps or flats, or by its number from C.
pub(super) fn tonic(name: &str) -> Result<u8> {
    let t = name.trim();
    let sharp = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let at = TONICS.iter().position(|k| k.eq_ignore_ascii_case(t)).or_else(|| sharp.iter().position(|k| k.eq_ignore_ascii_case(t))).or_else(|| t.parse::<usize>().ok().filter(|n| *n < 12));
    at.map(|a| a as u8).with_context(|| format!("there is no musical key {name}; there are {}", TONICS.join(", ")))
}

impl Director {
    /// The game's instruments, read once.
    pub(super) fn instruments(&mut self) -> Result<Arc<Instruments>> {
        if let Some(i) = &self.instruments {
            return Ok(i.clone());
        }
        let root = self.lib.root.clone().context("Sky was not found")?;
        let index = self.lib.sounds.clone().context("the sounds are not there, so no instruments")?;
        let all = Arc::new(Instruments::read(&root, index, self.lib.world.as_deref())?);
        self.instruments = Some(all.clone());
        Ok(all)
    }

    /// An instrument by its id, its title or its name, whatever the case.
    pub(super) fn instrument(&mut self, name: &str) -> Result<Instrument> {
        let all = self.instruments()?;
        let n = name.trim();
        let found = all.list.iter().find(|i| i.id.eq_ignore_ascii_case(n)).or_else(|| all.list.iter().find(|i| i.title.eq_ignore_ascii_case(n))).or_else(|| all.list.iter().find(|i| i.name.eq_ignore_ascii_case(n)));
        match found {
            Some(i) => Ok(i.clone()),
            None => bail!("there is no instrument called {name}{}", like(n, all.list.iter().flat_map(|i| [i.id.as_str(), i.title.as_str()]))),
        }
    }

    /// The keys of a layer's instrument in the sheet's key.
    pub(super) fn board(&mut self, s: &Sheet, layer: usize) -> Result<Board> {
        let all = self.instruments()?;
        let l = s.layers.get(layer).context("there is no such layer")?;
        let i = all.get(present(&all, &l.instrument)).context("the install has no instruments")?;
        let notes: Option<Vec<i32>> = (0..i.pad.keys()).map(|k| i.note(k, usize::from(s.tonic))).collect();
        Ok(Board { pad: i.pad, notes })
    }

    /// The layer meant: by number from 1, name or instrument. Left out, it is the one layer of a
    /// sheet that has only one.
    pub(super) fn layer_of(s: &Sheet, r: Option<&Ref>) -> Result<usize> {
        let names: Vec<(u64, String)> = s.layers.iter().enumerate().map(|(i, l)| (i as u64 + 1, if l.name.trim().is_empty() { l.instrument.clone() } else { l.name.clone() })).collect();
        match r {
            Some(r) => Ok(r.pick("layer", names.iter().map(|(i, n)| (*i, n.as_str())))? as usize - 1),
            None if s.layers.len() == 1 => Ok(0),
            None => bail!("name the layer, `layer`: there are {}", names.iter().map(|(i, n)| format!("{n} ({i})")).collect::<Vec<_>>().join(", ")),
        }
    }

    /// What the sheet is, in a few lines.
    pub(super) fn sheet_head(&mut self, s: &Sheet) -> Result<String> {
        let all = self.instruments()?;
        let bars = if s.count() == 0 { 0 } else { s.whole() / s.bar() };
        let by = if s.author.trim().is_empty() { String::new() } else { format!(" by {}", s.author.trim()) };
        let mut out = format!(
            "Sheet \u{201c}{}\u{201d}{by}: {} beats a minute, {} beats a bar, key of {}; {} bars, {} long, {} notes.",
            s.name,
            s.bpm,
            s.beats_per_bar,
            TONICS[usize::from(s.tonic) % 12],
            bars,
            clock(s.secs(f64::from(s.end()))),
            s.count()
        );
        for (n, l) in s.layers.iter().enumerate() {
            let i = all.get(present(&all, &l.instrument));
            let title = i.map_or(l.instrument.as_str(), |i| i.title.as_str());
            let name = if l.name.trim().is_empty() { String::new() } else { format!("\u{201c}{}\u{201d} ", l.name.trim()) };
            let missing = if i.is_some_and(|i| i.id != l.instrument) { format!(" (this install has no {}, so it sounds as a piano)", l.instrument) } else { String::new() };
            let on = if l.muted { ", muted" } else if l.solo { ", solo" } else { "" };
            let _ = write!(out, "\n  {}. {name}{title}, {} keys, volume {:.2}{on}, {} notes{missing}", n + 1, i.map_or(15, |i| i.pad.keys()), l.volume, l.notes.len());
        }
        Ok(out)
    }

    pub fn set_sheet(&mut self, a: SetSheet) -> Result<Reply> {
        let mut s = (**self.draft.sheet()).clone();
        if a.new {
            s = Sheet { layers: if a.layers.is_empty() { vec![Layer::default()] } else { Vec::new() }, ..Sheet::default() };
            self.sheet_path = None;
        }
        if let Some(n) = a.name {
            ensure!(!n.trim().is_empty(), "a sheet needs a name");
            s.name = n.trim().to_owned();
        }
        s.author = a.author.unwrap_or(s.author);
        s.arranger = a.arranger.unwrap_or(s.arranger);
        if let Some(b) = a.bpm {
            ensure!(TEMPO.contains(&b), "the tempo is from {} to {} beats a minute", TEMPO.start(), TEMPO.end());
            s.bpm = b;
        }
        if let Some(b) = a.beats_per_bar {
            ensure!((1..=12).contains(&b), "a bar has from 1 to 12 beats");
            s.beats_per_bar = b;
        }
        if let Some(k) = &a.key {
            s.tonic = tonic(k)?;
        }
        let mut told = Vec::new();
        for arg in a.layers {
            self.layer_arg(&mut s, arg, &mut told)?;
        }
        if s.layers.is_empty() {
            s.layers.push(Layer::default());
        }
        ensure!(s.layers.len() <= music::sheet::MOST_LAYERS, "a sheet has at most {} layers", music::sheet::MOST_LAYERS);
        s.settle();
        let head = self.sheet_head(&s)?;
        self.draft.edit("set sheet", |d| *d = s);
        Ok(format!("{}{}", head, told.iter().map(|t| format!("\n{t}")).collect::<String>()).into())
    }

    fn layer_arg(&mut self, s: &mut Sheet, a: LayerArg, told: &mut Vec<String>) -> Result<()> {
        let at = match &a.layer {
            Some(r) => Self::layer_of(s, Some(r))?,
            None => {
                ensure!(!a.remove, "name the layer to remove, `layer`");
                ensure!(s.layers.len() < music::sheet::MOST_LAYERS, "a sheet has at most {} layers", music::sheet::MOST_LAYERS);
                s.layers.push(Layer::default());
                s.layers.len() - 1
            }
        };
        if a.remove {
            ensure!(s.layers.len() > 1, "a sheet keeps at least one layer; to start again, use `new`");
            s.layers.remove(at);
            return Ok(());
        }
        if let Some(n) = a.name {
            s.layers[at].name = n.trim().to_owned();
        }
        if let Some(name) = &a.instrument {
            let i = self.instrument(name)?;
            let l = &mut s.layers[at];
            let wrapped = l.notes.iter().filter(|n| usize::from(n.key) >= i.pad.keys()).count();
            l.instrument = i.id.clone();
            l.notes.iter_mut().for_each(|n| n.key %= i.pad.keys() as u8);
            if wrapped > 0 {
                told.push(format!("{wrapped} notes of layer {} were on keys that {} does not have; they wrapped round to the keys it has.", at + 1, i.title));
            }
        }
        if let Some(v) = a.volume {
            ensure!((0.0..=1.5).contains(&v), "volume is from 0 to 1.5, 1 being the game's own");
            s.layers[at].volume = v;
        }
        s.layers[at].muted = a.mute.unwrap_or(s.layers[at].muted);
        s.layers[at].solo = a.solo.unwrap_or(s.layers[at].solo);
        Ok(())
    }

    /// The sheet in words, and its notes as text.
    pub fn read_sheet(&mut self, r: ReadSheet) -> Result<Reply> {
        let s = (**self.draft.sheet()).clone();
        let mut out = self.sheet_head(&s)?;
        let only = r.layer.as_ref().map(|l| Self::layer_of(&s, Some(l))).transpose()?;
        let bar = s.bar();
        let (from, to) = (r.from_bar.unwrap_or(1).max(1), r.to_bar.unwrap_or(u32::MAX));
        ensure!(from <= to, "from_bar is after to_bar");
        let (a, b) = ((from - 1).saturating_mul(bar), to.saturating_mul(bar));
        let mut lines = 0;
        for (n, l) in s.layers.iter().enumerate().filter(|(n, _)| only.is_none_or(|o| o == *n)) {
            let board = self.board(&s, n)?;
            let keys: Vec<String> = (0..board.keys()).map(|k| board.describe(k as u8)).collect();
            let _ = write!(out, "\n\nLayer {} keys: {}", n + 1, keys.join(" "));
            let text = write(&l.notes, &board, bar, a, b);
            if text.is_empty() {
                out.push_str("\n  (no notes here)");
            }
            for line in text {
                if lines == MOST_LINES {
                    out.push_str("\n  ... more bars follow; give from_bar to read on, or layer for one layer");
                    break;
                }
                lines += 1;
                let _ = write!(out, "\n  {line}");
            }
        }
        out.push_str("\n\nNotes read: a word is keys that sound together, then :beats and !loudness; @bar:beat moves.");
        Ok(out.into())
    }
}
