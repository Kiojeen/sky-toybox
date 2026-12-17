//! Putting notes into a layer, changing them and taking them out.

use super::cast::named;
use super::sheet_text::{Board, parse, place, ticks, write};
use super::rpc::Reply;
use super::{Director, Ref};
use anyhow::{Result, bail, ensure};
use music::sheet::{FULL, Grid, LONGEST, MOST_NOTES, Note, Sheet};
use serde::Deserialize;

/// Lines of the layer that are shown after an edit.
const SHOWN: usize = 14;

/// A key by its pad name or its number from 0.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum KeyArg {
    Number(u8),
    Name(String),
}

/// A pitch by its name, or its MIDI number.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum PitchArg {
    Midi(i32),
    Name(String),
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    bar: Option<u32>,
    from_bar: Option<u32>,
    to_bar: Option<u32>,
    /// Beat of the bar, from 1; the notes that start exactly there.
    beat: Option<f64>,
    key: Option<KeyArg>,
    pitch: Option<PitchArg>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteArg {
    bar: Option<u32>,
    beat: Option<f64>,
    key: Option<KeyArg>,
    #[serde(default)]
    keys: Vec<KeyArg>,
    pitch: Option<PitchArg>,
    #[serde(default)]
    pitches: Vec<PitchArg>,
    /// Beats; 1 if left out.
    len: Option<f64>,
    loud: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    which: Selector,
    /// Put them all on this key.
    key: Option<KeyArg>,
    pitch: Option<PitchArg>,
    /// Keys up (or down, below 0) on the pad.
    up: Option<i32>,
    /// Beats later (or earlier).
    shift: Option<f64>,
    len: Option<f64>,
    loud: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    bar: Option<u32>,
    beat: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyBars {
    from_bar: u32,
    to_bar: Option<u32>,
    at_bar: u32,
    /// Copies one after the other; 1 if left out.
    times: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tidy {
    /// A division of the beat, such as 1/2 beat, 1/3 beat or Beat.
    grid: String,
    /// 1 puts every note on the grid, less leaves some of the playing; 1 if left out.
    strength: Option<f32>,
    from_bar: Option<u32>,
    to_bar: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetNotes {
    layer: Option<Ref>,
    #[serde(default)]
    clear: bool,
    #[serde(default)]
    remove: Vec<Selector>,
    #[serde(default)]
    change: Vec<Change>,
    #[serde(default)]
    add: Vec<NoteArg>,
    /// Notes as text; see the guide.
    text: Option<String>,
    /// Where the first word of `text` goes; bar 1, beat 1 if left out.
    at: Option<Spot>,
    copy: Option<CopyBars>,
    quantise: Option<Tidy>,
}

fn key_of(board: &Board, k: Option<&KeyArg>, p: Option<&PitchArg>) -> Result<Option<u8>> {
    ensure!(k.is_none() || p.is_none(), "give either a key or a pitch, not both");
    Ok(match (k, p) {
        (Some(KeyArg::Number(n)), _) => Some(board.key(&format!("#{n}"))?),
        (Some(KeyArg::Name(n)), _) => Some(board.key(n)?),
        (_, Some(PitchArg::Midi(m))) => Some(board.pitch_midi(*m, &music::pad::note_name(*m))?),
        (_, Some(PitchArg::Name(n))) => Some(board.pitch(n)?),
        _ => None,
    })
}

/// The notes a selector means, as a test.
struct Matcher {
    from: u32,
    to: u32,
    /// Ticks into the bar.
    beat: Option<u32>,
    key: Option<u8>,
    bar: u32,
}

impl Matcher {
    fn new(s: &Selector, board: &Board, bar: u32) -> Result<Self> {
        let key = key_of(board, s.key.as_ref(), s.pitch.as_ref())?;
        ensure!(s.bar.is_none() || (s.from_bar.is_none() && s.to_bar.is_none()), "give `bar`, or `from_bar` and `to_bar`");
        let (a, b) = (s.bar.or(s.from_bar), s.bar.or(s.to_bar));
        ensure!(a.is_some() || b.is_some() || s.beat.is_some() || key.is_some(), "say which notes: a selector has `bar`, `from_bar`, `to_bar`, `beat`, `key` or `pitch`; to empty the layer use `clear`");
        let a = a.unwrap_or(1).max(1);
        let b = b.unwrap_or(u32::MAX).max(a);
        let beat = s.beat.map(|b| ticks(b - 1.0)).transpose()?;
        Ok(Self { from: (a - 1).saturating_mul(bar), to: b.saturating_mul(bar), beat, key, bar })
    }

    fn hit(&self, n: &Note) -> bool {
        (self.from..self.to).contains(&n.start) && self.key.is_none_or(|k| k == n.key) && self.beat.is_none_or(|b| (n.start % self.bar).abs_diff(b) <= 1)
    }
}

fn loud(l: Option<u8>) -> Result<u8> {
    match l {
        None => Ok(FULL),
        Some(l) if (1..=FULL).contains(&l) => Ok(l),
        Some(_) => bail!("loudness is from 1 to {FULL}"),
    }
}

fn length(beats: Option<f64>) -> Result<u32> {
    let t = ticks(beats.unwrap_or(1.0))?;
    ensure!(t > 0, "a note lasts more than 0 beats");
    Ok(t)
}

impl Director {
    pub fn set_notes(&mut self, a: SetNotes) -> Result<Reply> {
        let mut s: Sheet = (**self.draft.sheet()).clone();
        let li = Self::layer_of(&s, a.layer.as_ref())?;
        let board = self.board(&s, li)?;
        let bar = s.bar();
        let (mut added, mut removed, mut changed) = (0usize, 0usize, 0usize);
        let before = s.layers[li].notes.len();
        let keys = board.keys() as u8;
        let l = &mut s.layers[li];
        if a.clear {
            removed += l.notes.len();
            l.notes.clear();
        }
        for sel in &a.remove {
            let m = Matcher::new(sel, &board, bar)?;
            let n = l.notes.len();
            l.notes.retain(|x| !m.hit(x));
            ensure!(l.notes.len() < n, "no note of layer {} fits a `remove` selector; read the sheet with `sheet`", li + 1);
            removed += n - l.notes.len();
        }
        for c in &a.change {
            let m = Matcher::new(&c.which, &board, bar)?;
            let to = key_of(&board, c.key.as_ref(), c.pitch.as_ref())?;
            let (len, loud) = (c.len.map(|b| length(Some(b))).transpose()?, c.loud.map(|v| self::loud(Some(v))).transpose()?);
            let shift = c.shift.map(|b| ticks(b.abs()).map(|t| if b < 0.0 { -i64::from(t) } else { i64::from(t) })).transpose()?;
            let mut n_hit = 0;
            for n in l.notes.iter_mut().filter(|n| m.hit(n)) {
                n_hit += 1;
                n.key = to.unwrap_or(n.key);
                if let Some(u) = c.up {
                    let k = i32::from(n.key) + u;
                    ensure!((0..i32::from(keys)).contains(&k), "moving by {u} keys takes a note off the pad ({})", board.range());
                    n.key = k as u8;
                }
                if let Some(t) = shift {
                    let at = i64::from(n.start) + t;
                    ensure!((0..=i64::from(LONGEST)).contains(&at), "moving by {} beats takes a note off the sheet", c.shift.unwrap_or(0.0));
                    n.start = at as u32;
                }
                n.len = len.unwrap_or(n.len);
                n.loud = loud.unwrap_or(n.loud);
            }
            ensure!(n_hit > 0, "no note of layer {} fits a `change` selector; read the sheet with `sheet`", li + 1);
            changed += n_hit;
        }
        let at_start = |bar_n: Option<u32>, beat: Option<f64>| place(f64::from(bar_n.unwrap_or(1)), beat.unwrap_or(1.0), bar);
        for n in &a.add {
            let start = at_start(n.bar, n.beat)?;
            let (len, loud) = (length(n.len)?, loud(n.loud)?);
            let mut ks = Vec::new();
            ks.extend(key_of(&board, n.key.as_ref(), None)?);
            ks.extend(n.keys.iter().map(|k| key_of(&board, Some(k), None)).collect::<Result<Vec<_>>>()?.into_iter().flatten());
            ks.extend(key_of(&board, None, n.pitch.as_ref())?);
            ks.extend(n.pitches.iter().map(|p| key_of(&board, None, Some(p))).collect::<Result<Vec<_>>>()?.into_iter().flatten());
            ensure!(!ks.is_empty(), "a note to add needs `key`, `keys`, `pitch` or `pitches`");
            ensure!(start.saturating_add(len) <= LONGEST, "the note runs past the longest sheet");
            for k in ks {
                l.notes.push(Note { loud, ..Note::new(start, k, len) });
                added += 1;
            }
        }
        if let Some(text) = &a.text {
            let spot = at_start(a.at.as_ref().and_then(|s| s.bar), a.at.as_ref().and_then(|s| s.beat))?;
            let notes = parse(text, &board, spot, bar)?;
            ensure!(!notes.is_empty(), "the text has no notes in it");
            added += notes.len();
            l.notes.extend(notes);
        } else {
            ensure!(a.at.is_none(), "`at` says where `text` begins; there is no text");
        }
        if let Some(c) = &a.copy {
            let to_bar = c.to_bar.unwrap_or(c.from_bar);
            ensure!(c.from_bar >= 1 && c.at_bar >= 1 && to_bar >= c.from_bar, "copy takes bars from 1, from_bar not after to_bar");
            let (from, to) = ((c.from_bar - 1) * bar, to_bar * bar);
            let span = to - from;
            let times = c.times.unwrap_or(1);
            ensure!((1..=256).contains(&times), "times is from 1 to 256");
            let source: Vec<Note> = l.notes.iter().filter(|n| (from..to).contains(&n.start)).copied().collect();
            ensure!(!source.is_empty(), "layer {} has no notes in bars {} to {}", li + 1, c.from_bar, to_bar);
            for t in 0..times {
                let at = (i64::from(c.at_bar) - 1) * i64::from(bar) + i64::from(t) * i64::from(span);
                for n in &source {
                    let start = i64::from(n.start - from) + at;
                    ensure!(start <= i64::from(LONGEST), "the copies run past the longest sheet");
                    l.notes.push(Note { start: start as u32, ..*n });
                    added += 1;
                }
            }
        }
        ensure!(l.notes.len() <= MOST_NOTES, "a layer has at most {MOST_NOTES} notes");
        l.settle();
        if let Some(q) = &a.quantise {
            let grid = named("grid", &q.grid, &Grid::ALL, Grid::label)?;
            let (from, to) = (q.from_bar.unwrap_or(1).max(1), q.to_bar.unwrap_or(u32::MAX));
            let picked = s.pick(li..li + 1, (from - 1).saturating_mul(bar)..to.saturating_mul(bar), 0..=u8::MAX);
            ensure!(!picked.is_empty(), "there are no notes to put on the grid there");
            changed += picked.len();
            s.quantise(&picked, grid.ticks(bar), q.strength.unwrap_or(1.0).clamp(0.0, 1.0), false);
        }
        ensure!(added + removed + changed > 0 || a.clear, "nothing to do: give `add`, `text`, `remove`, `change`, `copy`, `quantise` or `clear`");
        s.settle();
        let l = &s.layers[li];
        let merged = (before + added).saturating_sub(removed).saturating_sub(l.notes.len());
        let mut out = format!("Layer {} ({}): {added} added, {removed} removed, {changed} changed; now {} notes", li + 1, l.instrument, l.notes.len());
        if merged > 0 {
            out.push_str(&format!(". {merged} fell on a key and moment that had a note already, and took its place"));
        }
        out.push('.');
        let text = write(&l.notes, &board, bar, 0, u32::MAX);
        for line in text.iter().take(SHOWN) {
            out.push_str(&format!("\n  {line}"));
        }
        if text.len() > SHOWN {
            out.push_str(&format!("\n  ... {} more bars; read them with `sheet`", text.len() - SHOWN));
        }
        self.draft.edit("edit notes", |d| *d = s);
        Ok(out.into())
    }
}
