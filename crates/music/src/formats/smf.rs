//! Standard MIDI files.
//!
//! A pad has fifteen notes of one scale, a MIDI file has 128. [`Song::fit`] finds the musical key
//! most notes belong to, moves each part by whole octaves to where the pad has it, and then does
//! with the rest what it is told to. Nothing of that is certain to be what somebody wants, so it
//! is a choice ([`Fit`]) and a report.

use std::collections::HashMap;

use anyhow::{Context, Result, bail};

use super::{Opened, notes};
use crate::instrument::{Written, closest, written};
use crate::pad::{KEYS, SCALE, TONICS};
use crate::sheet::{BEAT, FULL, LONGEST, Layer, MOST_LAYERS, MOST_NOTES, Note, Sheet, TEMPO};

/// Channel of the drums, from 0.
const DRUMS: u8 = 9;

/// Percussion notes of General MIDI by the drum key they go to, from a deep hit to a splash. The
/// first of each row is what a key is written as.
const DRUM_KEYS: [&[u8]; 8] = [
    &[36, 35],
    &[45, 41, 43, 61, 64, 66, 87],
    &[48, 47, 50, 60, 62, 63, 65, 78, 79],
    &[38, 40, 39],
    &[37, 56, 67, 68, 75, 76, 77, 85],
    &[42, 44, 69, 70, 82, 73, 80, 81],
    &[46, 54, 51, 53, 59, 74, 83],
    &[49, 52, 55, 57, 58, 71, 72, 84],
];

fn drum_key(note: u8, keys: usize) -> u8 {
    let k = DRUM_KEYS.iter().position(|d| d.contains(&note)).unwrap_or(4);
    (k * keys / DRUM_KEYS.len()) as u8
}

/// A note as the file has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// In ticks of a sheet with the song's tempo.
    pub start: u32,
    pub len: u32,
    pub note: u8,
    /// 1 to 127.
    pub loud: u8,
}

/// The notes of one channel of one track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub name: String,
    pub channel: u8,
    pub program: u8,
    pub notes: Vec<Event>,
}

impl Track {
    pub fn drums(&self) -> bool {
        self.channel == DRUMS
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub name: String,
    pub bpm: f64,
    pub beats_per_bar: u8,
    /// How often the tempo changes. A sheet has one; the notes keep their times.
    pub tempo_changes: usize,
    pub tracks: Vec<Track>,
}

/// What to do with notes that are not in the scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outside {
    /// Play the closest key.
    #[default]
    Nearest,
    LeaveOut,
}

/// How a song becomes a sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    /// The sound of each track, or none to leave it out.
    pub tracks: Vec<Option<String>>,
    /// Musical key; none for the one with the most notes.
    pub tonic: Option<u8>,
    pub outside: Outside,
}

/// How well a song went on the pad.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub tonic: u8,
    pub total: usize,
    /// Notes outside the scale, moved or left out.
    pub outside: usize,
    /// Notes beyond the pad's two octaves, moved by one octave or more.
    pub folded: usize,
    /// Notes that ended up on a key that was already struck.
    pub merged: usize,
    /// Octaves by which each track sounds higher than written; none where it was left out or has
    /// no pitch.
    pub octaves: Vec<Option<i32>>,
}

pub fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MThd") || bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"RMID")
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    /// A number in groups of seven bits, four at most.
    fn number(&mut self) -> Option<u32> {
        let mut n = 0u32;
        for _ in 0..4 {
            let b = self.byte()?;
            n = n << 7 | u32::from(b & 0x7f);
            if b & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }
}

/// What a track chunk says, with times in the file's ticks.
#[derive(Default)]
struct Raw {
    name: String,
    /// Start, length, note, loudness, channel.
    notes: Vec<(u64, u64, u8, u8, u8)>,
    programs: [Option<u8>; 16],
    /// Tick and microseconds a beat.
    tempos: Vec<(u64, u32)>,
    bar: Option<(u8, u8)>,
}

fn track(bytes: &[u8], room: &mut usize) -> Raw {
    let mut b = Bytes(bytes);
    let mut out = Raw::default();
    let mut at = 0u64;
    let mut running = 0u8;
    // Sounding notes by channel and number: where each began. The pedal keeps the ended ones.
    let mut open: HashMap<(u8, u8), Vec<(u64, u8)>> = HashMap::new();
    let mut held: Vec<(u64, u8, u8, u8)> = Vec::new();
    let mut pedal = [false; 16];
    let close = |out: &mut Raw, start: u64, end: u64, note: u8, loud: u8, channel: u8| out.notes.push((start, end.saturating_sub(start), note, loud, channel));
    // A track that breaks off keeps what came before.
    while let Some(wait) = b.number() {
        at += u64::from(wait);
        let Some(&first) = b.0.first() else { break };
        let status = if first >= 0x80 {
            b.0 = &b.0[1..];
            first
        } else {
            running
        };
        match status {
            0x80..=0xef => {
                running = status;
                let size = if matches!(status & 0xf0, 0xc0 | 0xd0) { 1 } else { 2 };
                let Some(d) = b.take(size) else { break };
                let (x, y) = (d[0] & 0x7f, d.get(1).map_or(0, |y| y & 0x7f));
                let channel = status & 0x0f;
                match (status & 0xf0, y) {
                    (0x90, 1..) => {
                        if *room == 0 {
                            break;
                        }
                        *room -= 1;
                        // Struck again while held: the first ends here.
                        held.retain(|h| {
                            let again = (h.1, h.3) == (x, channel);
                            if again {
                                close(&mut out, h.0, at, h.1, h.2, h.3);
                            }
                            !again
                        });
                        open.entry((channel, x)).or_default().push((at, y));
                    }
                    (0x80 | 0x90, _) => {
                        let o = open.get_mut(&(channel, x)).filter(|o| !o.is_empty()).map(|o| o.remove(0));
                        if let Some((start, loud)) = o {
                            if pedal[usize::from(channel)] {
                                held.push((start, x, loud, channel));
                            } else {
                                close(&mut out, start, at, x, loud, channel);
                            }
                        }
                    }
                    (0xb0, _) if x == 64 => {
                        pedal[usize::from(channel)] = y >= 64;
                        if y < 64 {
                            held.retain(|h| {
                                if h.3 == channel {
                                    close(&mut out, h.0, at, h.1, h.2, h.3);
                                }
                                h.3 != channel
                            });
                        }
                    }
                    (0xc0, _) => {
                        out.programs[usize::from(channel)].get_or_insert(x);
                    }
                    _ => {}
                }
            }
            0xff => {
                let Some(kind) = b.byte() else { break };
                let Some(n) = b.number() else { break };
                let Some(d) = b.take(n as usize) else { break };
                match (kind, d) {
                    (0x2f, _) => break,
                    (0x03, d) if out.name.is_empty() => out.name = String::from_utf8_lossy(d).trim().chars().take(80).collect(),
                    (0x51, [a, b, c]) => out.tempos.push((at, u32::from_be_bytes([0, *a, *b, *c]).max(1))),
                    (0x58, [n, d, ..]) => {
                        out.bar.get_or_insert((*n, *d));
                    }
                    _ => {}
                }
            }
            0xf0 | 0xf7 => {
                let Some(n) = b.number() else { break };
                if b.take(n as usize).is_none() {
                    break;
                }
            }
            // Data without a status before it: nothing after this can be trusted.
            _ => break,
        }
    }
    for (start, note, loud, channel) in held {
        close(&mut out, start, at, note, loud, channel);
    }
    for ((channel, note), list) in open {
        list.into_iter().for_each(|(start, loud)| close(&mut out, start, at, note, loud, channel));
    }
    out
}

/// The file's ticks as seconds.
struct Clock {
    /// Tick, seconds there, and seconds a tick from there on.
    parts: Vec<(u64, f64, f64)>,
}

impl Clock {
    fn new(mut tempos: Vec<(u64, u32)>, per_beat: f64) -> Self {
        tempos.sort_by_key(|t| t.0);
        let mut parts = vec![(0, 0.0, 0.5 / per_beat)];
        for (tick, micros) in tempos {
            let last = parts[parts.len() - 1];
            let rate = f64::from(micros) * 1e-6 / per_beat;
            let at = last.1 + (tick - last.0) as f64 * last.2;
            if tick == last.0 {
                parts.pop();
            }
            parts.push((tick, at, rate));
        }
        parts.dedup_by(|b, a| a.2 == b.2);
        Self { parts }
    }

    fn secs(&self, tick: u64) -> f64 {
        let p = self.parts[self.parts.partition_point(|p| p.0 <= tick).max(1) - 1];
        p.1 + (tick - p.0) as f64 * p.2
    }

    /// Seconds a tick, at the tempo that lasts longest up to `end`.
    fn usual(&self, end: u64) -> f64 {
        let mut sums: Vec<(f64, f64)> = Vec::new();
        for (i, p) in self.parts.iter().enumerate() {
            let until = self.parts.get(i + 1).map_or(end, |n| n.0.min(end));
            let secs = until.saturating_sub(p.0) as f64 * p.2;
            match sums.iter_mut().find(|s| s.0 == p.2) {
                Some(s) => s.1 += secs,
                None => sums.push((p.2, secs)),
            }
        }
        sums.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(self.parts[0].2, |s| s.0)
    }
}

pub fn read(bytes: &[u8], name: &str) -> Result<Song> {
    let bytes = if bytes.starts_with(b"RIFF") {
        let at = bytes.windows(4).take(4096).position(|w| w == b"MThd").context("There is no MIDI in this file")?;
        &bytes[at..]
    } else {
        bytes
    };
    let mut b = Bytes(bytes.strip_prefix(b"MThd").context("This is not a MIDI file")?);
    let size = b.take(4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let head = b.take(size).filter(|h| h.len() >= 6).context("This MIDI file is damaged at its start")?;
    let division = u16::from_be_bytes([head[4], head[5]]);
    // Ticks of a beat, or frames a second and ticks a frame, which at 120 beats comes to the same.
    let per_beat = if division & 0x8000 == 0 { f64::from(division) } else { f64::from(-((division >> 8) as i8)) * f64::from(division & 0xff) / 2.0 };
    if per_beat < 1.0 {
        bail!("This MIDI file is damaged: its beats have no length");
    }
    let mut raws = Vec::new();
    let mut room = MOST_NOTES * 4;
    while let Some(h) = b.take(8) {
        let is_track = h.starts_with(b"MTrk");
        let size = u32::from_be_bytes([h[4], h[5], h[6], h[7]]) as usize;
        let chunk = b.take(size.min(b.0.len())).unwrap_or_default();
        if is_track && raws.len() < 256 {
            raws.push(track(chunk, &mut room));
        }
    }
    let tempos: Vec<(u64, u32)> = raws.iter().flat_map(|r| r.tempos.iter().copied()).collect();
    let end = raws.iter().flat_map(|r| &r.notes).map(|n| n.0 + n.1).max().context("There are no notes in this MIDI file")?;
    let clock = Clock::new(if division & 0x8000 == 0 { tempos } else { Vec::new() }, per_beat);
    let bpm = (60.0 / (clock.usual(end) * per_beat)).clamp(f64::from(*TEMPO.start()), f64::from(*TEMPO.end()));
    let tick = |t: u64| (clock.secs(t) * bpm / 60.0 * f64::from(BEAT)).round().clamp(0.0, f64::from(LONGEST)) as u32;
    let beats = raws.iter().find_map(|r| r.bar).map_or(4, |(n, d)| {
        // In quarter beats: 6/8 has three.
        let quarters = u32::from(n) * 4 / (1u32 << d.min(6));
        if quarters == 0 { u32::from(n) } else { quarters }
    });
    let mut tracks: Vec<Track> = Vec::new();
    // One track may carry every channel.
    for r in &raws {
        for channel in 0..16u8 {
            let mut notes: Vec<Event> = r.notes.iter().filter(|n| n.4 == channel).map(|n| (n.0, n.0 + n.1, n.2, n.3)).map(|(a, b, note, loud)| Event { start: tick(a), len: tick(b) - tick(a), note, loud }).collect();
            if notes.is_empty() {
                continue;
            }
            notes.sort_by_key(|n| (n.start, n.note));
            let program = r.programs[usize::from(channel)].or_else(|| raws.iter().find_map(|r| r.programs[usize::from(channel)])).unwrap_or(0);
            tracks.push(Track { name: r.name.clone(), channel, program, notes });
        }
    }
    // The first track of a song in several is often only its title.
    let title = raws.first().filter(|r| r.notes.is_empty() && raws.len() > 1).map(|r| r.name.clone()).filter(|n| !n.is_empty());
    Ok(Song { name: title.unwrap_or_else(|| name.to_owned()), bpm, beats_per_bar: beats.clamp(1, 12) as u8, tempo_changes: clock.parts.len() - 1, tracks })
}

/// Whether the scale of a musical key has the note, as its key on an endless pad: 7 an octave.
fn step(note: i32, tonic: u8) -> Option<i32> {
    let above = note - i32::from(tonic);
    SCALE[..7].iter().position(|s| i32::from(*s) == above.rem_euclid(12)).map(|k| above.div_euclid(12) * 7 + k as i32)
}

impl Song {
    /// The sounds to begin with: the closest to what the file asks for, out of `ids`.
    pub fn suggest(&self, ids: &[&str]) -> Vec<Option<String>> {
        let drum = ids.iter().find(|i| matches!(written(i).0, Written::Drums(8)));
        // The fullest tracks, when there are more than a sheet has layers.
        let mut by_notes: Vec<usize> = (0..self.tracks.len()).collect();
        by_notes.sort_by_key(|t| std::cmp::Reverse(self.tracks[*t].notes.len()));
        let chosen = &by_notes[..by_notes.len().min(MOST_LAYERS)];
        (0..self.tracks.len())
            .map(|t| {
                let track = &self.tracks[t];
                let id = if track.drums() { drum.copied() } else { closest(track.program, ids.iter().copied()) };
                id.filter(|_| chosen.contains(&t)).map(str::to_owned)
            })
            .collect()
    }

    /// The musical key whose scale has the most of the notes that are taken. Between equals, the
    /// one whose own chord is struck most: a scale is shared by C major and A minor, not by C and
    /// G major.
    pub fn best_tonic(&self, tracks: &[Option<String>]) -> u8 {
        let mut count = [0usize; 12];
        for (t, _) in self.tracks.iter().zip(tracks).filter(|(t, id)| id.is_some() && !t.drums()) {
            t.notes.iter().for_each(|n| count[usize::from(n.note) % 12] += 1);
        }
        let score = |tonic: usize| {
            let on = |semis: &[u8]| semis.iter().map(|s| count[(tonic + usize::from(*s)) % 12]).sum::<usize>();
            (on(&SCALE[..7]), on(&[0, 4, 7]))
        };
        (0..12).rev().max_by_key(|t| score(*t)).unwrap_or(0) as u8
    }

    pub fn fit(&self, fit: &Fit) -> (Opened, Report) {
        let tonic = fit.tonic.unwrap_or_else(|| self.best_tonic(&fit.tracks)) % 12;
        let mut report = Report { tonic, octaves: vec![None; self.tracks.len()], ..Report::default() };
        let mut sheet = Sheet { name: self.name.clone(), bpm: self.bpm as f32, beats_per_bar: self.beats_per_bar, tonic, layers: Vec::new(), ..Sheet::default() };
        for (i, t) in self.tracks.iter().enumerate() {
            let Some(id) = fit.tracks.get(i).cloned().flatten() else { continue };
            if sheet.layers.len() == MOST_LAYERS {
                break;
            }
            let mut layer = Layer { name: t.name.clone(), ..Layer::of(id.clone()) };
            let mut put = |n: &Event, key: u8| layer.notes.push(Note { loud: (u32::from(n.loud) * u32::from(FULL) / 100).clamp(1, u32::from(FULL)) as u8, ..Note::new(n.start, key, n.len.max(1)) });
            report.total += t.notes.len();
            match written(&id).0 {
                Written::Drums(keys) => t.notes.iter().for_each(|n| put(n, drum_key(n.note, keys))),
                Written::Notes(table) => {
                    for n in &t.notes {
                        // Whatever octave it is in, the closest of the eight.
                        let far = |k: &usize| {
                            let off = (table[*k] + i32::from(tonic) - i32::from(n.note)).rem_euclid(12);
                            (off.min(12 - off), (table[*k] - i32::from(n.note)).abs())
                        };
                        let k = (0..8).min_by_key(far).unwrap_or(0);
                        let off = far(&k).0 != 0;
                        report.outside += usize::from(off);
                        if !off || fit.outside == Outside::Nearest {
                            put(n, k as u8);
                        }
                    }
                }
                Written::Scale(low) => {
                    // Semitones above the pad's lowest key, by octaves up.
                    let above = |n: &Event, up: i32| i32::from(n.note) + up * 12 - low - i32::from(tonic);
                    let inside = |up: i32| t.notes.iter().filter(|n| (0..=24).contains(&above(n, up))).count();
                    let up = (-8..=8).max_by_key(|up| (inside(*up), -up.abs())).unwrap_or(0);
                    report.octaves[i] = Some(up);
                    for n in &t.notes {
                        let mut a = above(n, up);
                        let folded = !(0..=24).contains(&a);
                        while a < 0 {
                            a += 12;
                        }
                        while a > 24 {
                            a -= 12;
                        }
                        let key = match step(a, 0) {
                            Some(k) => k,
                            None => {
                                report.outside += 1;
                                if fit.outside == Outside::LeaveOut {
                                    continue;
                                }
                                // Both neighbours are a semitone away. The lower one keeps a sharp
                                // in its chord.
                                step(a - 1, 0).unwrap_or(0)
                            }
                        };
                        report.folded += usize::from(folded);
                        put(n, key.clamp(0, KEYS as i32 - 1) as u8);
                    }
                }
            }
            let before = layer.notes.len();
            layer.settle();
            report.merged += before - layer.notes.len();
            sheet.layers.push(layer);
        }
        if sheet.layers.is_empty() {
            sheet.layers.push(Layer::default());
        }
        sheet.settle();
        let mut remarks = Vec::new();
        if report.outside > 0 {
            let what = if fit.outside == Outside::Nearest { "moved to the closest key" } else { "left out" };
            remarks.push(format!("{} outside the scale of {} {what}.", notes(report.outside), TONICS[usize::from(tonic)]));
        }
        if report.folded > 0 {
            remarks.push(format!("{} beyond the pad's two octaves moved by an octave or more.", notes(report.folded)));
        }
        if self.tempo_changes > 0 {
            remarks.push("The tempo changes in this file. The notes keep their times, but bars may not line up with them everywhere.".into());
        }
        (Opened { sheet, kind: "MIDI file", remarks }, report)
    }
}

/// A MIDI file with the layers that are heard, one track each.
pub fn write(sheet: &Sheet) -> Vec<u8> {
    let mut out = b"MThd\0\0\0\x06\0\x01".to_vec();
    let heard: Vec<&Layer> = sheet.layers.iter().enumerate().filter(|(i, _)| sheet.heard(*i)).map(|(_, l)| l).collect();
    out.extend((heard.len() as u16 + 1).to_be_bytes());
    out.extend((BEAT as u16).to_be_bytes());
    let mut chunk = |events: Vec<(u32, Vec<u8>)>| {
        let mut body = Vec::new();
        let mut at = 0;
        for (tick, bytes) in events.into_iter().chain([(0, vec![0xff, 0x2f, 0])]) {
            number(&mut body, tick.saturating_sub(at));
            body.extend(bytes);
            at = at.max(tick);
        }
        out.extend(b"MTrk");
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
    };
    let text = |kind: u8, s: &str| {
        let mut b = vec![0xff, kind];
        number(&mut b, s.len() as u32);
        b.extend(s.as_bytes());
        (0, b)
    };
    let micros = (60e6 / f64::from(sheet.bpm)).round().min(f64::from(0xff_ffff)) as u32;
    let [_, a, b, c] = micros.to_be_bytes();
    // Sharps of the major scales, flats as negative numbers.
    let sharps = [0i8, -5, 2, -3, 4, -1, -6, 1, -4, 3, -2, 5][usize::from(sheet.tonic) % 12];
    let mut first = vec![text(3, &sheet.name)];
    if !sheet.author.is_empty() {
        first.push(text(1, &sheet.author));
    }
    first.push((0, vec![0xff, 0x51, 3, a, b, c]));
    first.push((0, vec![0xff, 0x58, 4, sheet.beats_per_bar, 2, 24, 8]));
    first.push((0, vec![0xff, 0x59, 2, sharps as u8, 0]));
    chunk(first);
    for (i, l) in heard.into_iter().enumerate() {
        let (how, program) = written(&l.instrument);
        let tonic = i32::from(sheet.tonic);
        let channel = match how {
            Written::Drums(_) => DRUMS,
            _ => [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15][i % 15],
        };
        let note = |key: u8| match how {
            Written::Scale(low) => low + i32::from(SCALE[usize::from(key) % KEYS]) + tonic,
            Written::Notes(t) => t[usize::from(key) % 8] + tonic,
            Written::Drums(keys) => i32::from(DRUM_KEYS[usize::from(key) * 8 / keys % 8][0]),
        } as u8;
        let mut events = vec![text(3, if l.name.is_empty() { &l.instrument } else { &l.name })];
        if channel != DRUMS {
            events.push((0, vec![0xc0 | channel, program]));
        }
        events.push((0, vec![0xb0 | channel, 7, (l.volume * 100.0).round().clamp(0.0, 127.0) as u8]));
        let begin = events.len();
        for n in &l.notes {
            events.push((n.start, vec![0x90 | channel, note(n.key), n.loud.clamp(1, 127)]));
            events.push((n.end(), vec![0x80 | channel, note(n.key), 0]));
        }
        // A key ends before it is struck again.
        events[begin..].sort_by_key(|(t, b)| (*t, b[0] & 0xf0));
        chunk(events);
    }
    out
}

fn number(out: &mut Vec<u8>, n: u32) {
    let n = n.min(0x0fff_ffff);
    for shift in [21, 14, 7] {
        if n >> shift != 0 {
            out.push((n >> shift & 0x7f) as u8 | 0x80);
        }
    }
    out.push((n & 0x7f) as u8);
}

#[cfg(test)]
mod tests {
    use super::super::{Found, open};
    use super::*;

    fn file(division: [u8; 2], tracks: &[&[u8]]) -> Vec<u8> {
        let mut out = b"MThd\0\0\0\x06\0\x01\0".to_vec();
        out.push(tracks.len() as u8);
        out.extend(division);
        for t in tracks {
            out.extend(b"MTrk");
            out.extend((t.len() as u32).to_be_bytes());
            out.extend(*t);
        }
        out
    }

    fn all(ids: &[&str]) -> Fit {
        Fit { tracks: ids.iter().map(|i| Some((*i).to_owned())).collect(), tonic: None, outside: Outside::Nearest }
    }

    #[test]
    fn running_status_pedal_and_tempo() {
        // 96 ticks a beat at 100 a minute. C4 and E4 in running status, then G4 with the pedal
        // held until a beat after it is let go, and a second channel in the same track.
        let t = [
            0, 0xff, 0x51, 3, 0x09, 0x27, 0xc0, 0, 0xff, 0x58, 4, 6, 3, 24, 8, 0, 0xc1, 46, //
            0, 0x90, 60, 100, 48, 60, 0, 0, 64, 90, 48, 64, 0, 0, 0xb0, 64, 127, 0, 0x90, 67, 80, 48, 0x80, 67, 0, 96, 0xb0, 64, 0, //
            0, 0x91, 48, 127, 0x60, 0x81, 48, 0, 0, 0xf0, 2, 1, 0xf7, 0, 0xff, 0x2f, 0,
        ];
        let song = read(&file([0, 96], &[&t]), "n").unwrap();
        assert_eq!((song.bpm.round(), song.beats_per_bar, song.tempo_changes, song.tracks.len()), (100.0, 3, 0, 2));
        let at = |t: usize| song.tracks[t].notes.iter().map(|n| (n.start, n.len, n.note, n.loud)).collect::<Vec<_>>();
        assert_eq!(at(0), [(0, 480, 60, 100), (480, 480, 64, 90), (960, 1_440, 67, 80)]);
        assert_eq!((at(1), song.tracks[1].program), (vec![(2_400, 960, 48, 127)], 46));
        assert_eq!(song.suggest(&["Percussion", "Piano", "Harp"]), [Some("Piano".to_owned()), Some("Harp".to_owned())]);
    }

    #[test]
    fn tempo_changes_keep_times() {
        // Four beats at 120, then one at 60: the note there begins after two seconds.
        let tempo = [0, 0xff, 0x51, 3, 0x07, 0xa1, 0x20, 0x83, 0, 0xff, 0x51, 3, 0x0f, 0x42, 0x40, 0, 0xff, 0x2f, 0];
        let notes = [0x83, 0, 0x90, 60, 64, 96, 0x80, 60, 0, 0, 0xff, 0x2f, 0];
        let song = read(&file([0, 96], &[&tempo, &notes]), "n").unwrap();
        assert_eq!((song.bpm.round(), song.tempo_changes), (120.0, 1));
        let n = song.tracks[0].notes[0];
        assert_eq!((n.start, n.len), (4 * BEAT, 2 * BEAT));
        assert!(song.fit(&all(&["Piano"])).0.remarks[0].contains("tempo changes"));
    }

    fn song(notes: &[(u32, u8)]) -> Song {
        let notes = notes.iter().map(|(t, n)| Event { start: t * 480, len: 480, note: *n, loud: 127 }).collect();
        Song { name: "s".into(), bpm: 100.0, beats_per_bar: 4, tempo_changes: 0, tracks: vec![Track { notes, ..Track::default() }] }
    }

    #[test]
    fn the_key_and_the_octave_are_found() {
        // D major from D3, an octave below the piano's keys, with one G sharp.
        let s = song(&[(0, 50), (1, 52), (2, 54), (3, 55), (4, 57), (5, 59), (6, 61), (7, 62), (8, 56), (9, 74), (10, 86)]);
        let (o, r) = s.fit(&all(&["Piano"]));
        assert_eq!((o.sheet.tonic, r.octaves[0], r.outside, r.folded, r.total), (2, Some(1), 1, 1, 11));
        assert_eq!(o.sheet.layers[0].notes.iter().map(|n| n.key).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 6, 7, 3, 14, 14]);
        assert!(o.remarks[0].contains("1 note outside the scale of D moved"));
        let (o, r) = s.fit(&Fit { outside: Outside::LeaveOut, ..all(&["Piano"]) });
        assert_eq!((o.sheet.count(), r.outside), (10, 1));
        // The harp has them where they are written.
        assert_eq!(s.fit(&all(&["Harp"])).1.octaves[0], Some(0));
        // In another key more notes are outside.
        assert_eq!(s.fit(&Fit { tonic: Some(3), ..all(&["Piano"]) }).1.outside, 5);
    }

    #[test]
    fn drums_go_to_drum_keys() {
        let mut s = song(&[(0, 36), (1, 42), (2, 38), (3, 49), (3, 57), (4, 99)]);
        s.tracks[0].channel = DRUMS;
        assert_eq!(s.suggest(&["Piano", "Percussion"]), [Some("Percussion".to_owned())]);
        let (o, r) = s.fit(&all(&["Percussion"]));
        assert_eq!(o.sheet.layers[0].notes.iter().map(|n| n.key).collect::<Vec<_>>(), [0, 5, 3, 7, 4]);
        assert_eq!((r.merged, r.octaves[0]), (1, None));
        assert!(s.fit(&all(&["Cymbals"])).0.sheet.layers[0].notes.iter().all(|n| n.key < 4));
    }

    #[test]
    fn written_and_read_again() {
        let mut s = Sheet { name: "Out".into(), author: "me".into(), bpm: 93.0, beats_per_bar: 3, tonic: 5, ..Sheet::default() };
        s.layers[0].notes = (0..15).map(|k| Note { loud: 70, ..Note::new(u32::from(k) * 480 + 7, k, 480) }).collect();
        for id in ["Cello", "Percussion", "APBell1", "Handpan", "FortuneDrum"] {
            let keys = if id == "Cello" { 15 } else if id == "FortuneDrum" { 4 } else { 8 };
            s.layers.push(Layer { notes: (0..keys).map(|k| Note::new(u32::from(k) * 960, k, 960)).collect(), ..Layer::of(id) });
        }
        let Found::Midi(song) = open(&write(&s), "n").unwrap() else { panic!("not MIDI") };
        assert_eq!((song.name.as_str(), song.bpm.round(), song.beats_per_bar, song.tracks.len()), ("Out", 93.0, 3, 6));
        let ids: Vec<&str> = s.layers.iter().map(|l| l.instrument.as_str()).collect();
        let (o, r) = song.fit(&all(&ids));
        assert_eq!((o.sheet.tonic, r.outside, r.folded, r.merged), (5, 0, 0, 0));
        for (a, b) in s.layers.iter().zip(&o.sheet.layers) {
            assert_eq!(a.notes, b.notes, "{}", a.instrument);
        }
    }

    #[test]
    fn damaged_files_are_refused_or_cut_short() {
        assert!(read(b"MThd", "n").is_err() && read(b"MThd\0\0\0\x06\0\0\0\x01\0\0", "n").is_err());
        assert!(read(b"RIFF____RMIDdata", "n").is_err());
        let full = write(&Sheet { layers: vec![Layer { notes: (0..40).map(|n| Note::new(n * 100, 3, 50)).collect(), ..Layer::default() }], ..Sheet::default() });
        for cut in 0..full.len() {
            let _ = read(&full[..cut], "n");
        }
        // Any byte wrong: an error or something, but no panic.
        for at in 14..full.len() {
            for v in [0, 0x7f, 0x80, 0xf0, 0xff] {
                let mut bad = full.clone();
                bad[at] = v;
                if let Ok(s) = read(&bad, "n") {
                    s.fit(&all(&vec!["Piano"; s.tracks.len()]));
                }
            }
        }
        // Frames and ticks instead of beats: 25 by 40 is a millisecond a tick.
        let t = [0x83, 0x74, 0x90, 60, 64, 100, 0x80, 60, 0];
        assert_eq!(read(&file([0xe7, 40], &[&t]), "n").unwrap().tracks[0].notes[0].start, BEAT);
    }
}
