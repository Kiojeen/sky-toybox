//! Sheets as files: the app's own, the ones players share, and MIDI files.
//!
//! * [`studio`]: the JSON text of Sky Studio, `.txt`, `.json` or `.skysheet`.
//! * [`composer`]: the JSON of the Sky Music web app, composed and recorded, every version so far.
//! * [`letters`]: notes written as text, `A1` to `C5`.
//! * [`smf`]: standard MIDI files.
//!
//! [`open`] tells them apart by what is in them, not by their name, since the same formats go
//! around under many. What a file had that could not be taken over is said in
//! [`Opened::remarks`].

pub mod composer;
pub mod letters;
pub mod smf;
pub mod studio;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sheet::{BEAT, LONGEST, Note, Sheet};

/// No sheet is this large; something else was dropped here.
pub const MOST_BYTES: usize = 64 << 20;
const OWN: &str = "toybox sheet";

/// A sheet from a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opened {
    pub sheet: Sheet,
    /// What kind of file it was, for the reader.
    pub kind: &'static str,
    /// What was changed or left out on the way, in sentences.
    pub remarks: Vec<String>,
}

/// What a file turned out to be.
pub enum Found {
    /// One sheet or several.
    Sheets(Vec<Opened>),
    /// A MIDI file, whose notes have to be fitted to the pad first: see [`smf::Fit`].
    Midi(Box<smf::Song>),
}

/// The app's own file.
#[derive(Serialize, Deserialize)]
struct Own {
    format: String,
    version: u32,
    sheet: Sheet,
}

/// The sheet as the app stores it, with everything in it.
pub fn to_own(sheet: &Sheet) -> String {
    let own = Own { format: OWN.into(), version: 1, sheet: sheet.clone() };
    serde_json::to_string(&own).unwrap_or_default()
}

/// Reads any of the formats. `name` is for sheets that do not know their own.
pub fn open(bytes: &[u8], name: &str) -> Result<Found> {
    if bytes.len() > MOST_BYTES {
        bail!("This file is too large to be a sheet");
    }
    if smf::is(bytes) {
        return smf::read(bytes, name).map(|s| Found::Midi(Box::new(s)));
    }
    let text = text(bytes);
    let trimmed = text.trim_matches(|c: char| c.is_whitespace() || c == '\0' || c == '\u{feff}');
    if trimmed.is_empty() {
        bail!("This file is empty");
    }
    if trimmed.starts_with(['{', '[']) {
        let root: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) if trimmed.contains("songNotes") || trimmed.contains("columns") => bail!("This sheet is damaged: its text breaks off or is garbled at line {}", e.line()),
            Err(_) => bail!("This is not a sheet: it looks like JSON but cannot be read"),
        };
        return json(root, name).map(Found::Sheets);
    }
    if letters::looks_like(trimmed) {
        return letters::read(trimmed, name).map(|s| Found::Sheets(vec![s]));
    }
    bail!("This is not a sheet. Sheets from Sky Studio and Sky Music, note text such as \"A1 B2\" and MIDI files can be opened")
}

/// Sheets of a JSON file: one, or a list of them.
fn json(root: Value, name: &str) -> Result<Vec<Opened>> {
    let songs = match root {
        Value::Array(a) => a,
        one => vec![one],
    };
    if songs.is_empty() {
        bail!("There is no sheet in this file");
    }
    let many = songs.len() > 1;
    let mut out = Vec::new();
    let mut why = None;
    for song in songs {
        match one(&song, name) {
            Ok(o) => out.push(o),
            // A backup with one bad sheet still gives the others.
            Err(e) if many => {
                why.get_or_insert(e);
            }
            Err(e) => return Err(e),
        }
    }
    match why {
        Some(e) if out.is_empty() => Err(e),
        _ => Ok(out),
    }
}

fn one(song: &Value, name: &str) -> Result<Opened> {
    let mut o = if song["format"] == OWN {
        let own: Own = serde_json::from_value(song.clone())?;
        if own.version > 1 {
            bail!("This sheet was made by a newer version of the app");
        }
        Opened { sheet: own.sheet, kind: "Sheet", remarks: Vec::new() }
    } else if composer::is(song) {
        composer::read(song)?
    } else if studio::is(song) {
        studio::read(song)?
    } else {
        bail!("This is not a sheet: it has no notes")
    };
    o.sheet.settle();
    if o.sheet.name.trim().is_empty() {
        o.sheet.name = name.to_owned();
    }
    if o.sheet.count() == 0 && o.kind != "Sheet" {
        bail!("There are no notes in this sheet");
    }
    Ok(o)
}

/// Text in UTF-8 or UTF-16, with or without the mark that says which. Sky Studio writes UTF-16,
/// and the mark gets lost on the way through chats and websites.
pub fn text(bytes: &[u8]) -> String {
    let wide = |b: &[u8], one: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| one(*c)).collect::<Vec<_>>());
    match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => {
            // JSON begins with ASCII, so every second byte of the first few is 0 in UTF-16.
            let head = &bytes[..bytes.len().min(64)];
            let zeros = |from: usize| head.iter().skip(from).step_by(2).filter(|b| **b == 0).count();
            let half = head.len() / 2;
            if half >= 2 && zeros(1) * 4 >= half * 3 {
                wide(bytes, u16::from_le_bytes)
            } else if half >= 2 && zeros(0) * 4 >= half * 3 {
                wide(bytes, u16::from_be_bytes)
            } else {
                String::from_utf8_lossy(bytes).into_owned()
            }
        }
    }
}

/// A number, also one written as text.
fn number(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    n.filter(|n| n.is_finite())
}

fn words(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().chars().take(200).collect()
}

/// What our own files in the community's formats say besides: columns in a beat. Other apps pass
/// over it.
const COLUMNS: &str = "columnsPerBeat";

/// Tempo in beats and the columns of a beat, for a song whose `bpm` counts columns.
fn tempo(song: &Value, usual: f64) -> (f64, u32) {
    let bpm = number(&song["bpm"]).unwrap_or(usual);
    match song[COLUMNS].as_u64() {
        Some(c @ 1..=32) if bpm >= 1.0 => (bpm / c as f64, c as u32),
        _ => calm_tempo(bpm),
    }
}

/// The community's editors count columns, not beats, so their tempos are two or four times what
/// anybody would tap: 220, 400, even 800. Returns the tempo halved to below 180 and how many
/// columns then make a beat.
fn calm_tempo(bpm: f64) -> (f64, u32) {
    let mut bpm = if bpm.is_finite() && bpm > 1.0 { bpm } else { 120.0 };
    let mut columns = 1;
    while bpm > 180.0 && columns < 32 {
        bpm /= 2.0;
        columns *= 2;
    }
    (bpm, columns)
}

/// A note with its time in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Timed {
    secs: f64,
    key: u8,
    layer: usize,
    /// Where the file says how long.
    len: Option<f64>,
}

/// Puts timed notes into layers of a sheet whose tempo is set. Files round times to
/// milliseconds; where nearly all notes lie on a grid of `columns` to a beat, they are put
/// exactly on it.
fn place(sheet: &mut Sheet, notes: &[Timed], columns: u32) {
    let step = f64::from(BEAT / columns.clamp(1, 32));
    let tick = |secs: f64| sheet.ticks(secs).clamp(0.0, f64::from(LONGEST));
    // Some writers start a little after 0.
    let first = notes.iter().map(|n| tick(n.secs)).fold(f64::INFINITY, f64::min);
    // Two milliseconds at this tempo: rounding and one addition of rounded steps.
    let slack = sheet.ticks(0.0021);
    let on_grid = |from: f64| {
        let near = notes.iter().filter(|n| ((tick(n.secs) - from) / step - ((tick(n.secs) - from) / step).round()).abs() * step <= slack).count();
        near * 10 >= notes.len() * 9
    };
    let from = if on_grid(0.0) || first >= f64::from(BEAT) { 0.0 } else { first };
    let snap = on_grid(from);
    let from = if snap { from } else { 0.0 };
    let mut out: Vec<Vec<Note>> = vec![Vec::new(); sheet.layers.len()];
    for n in notes {
        let t = tick(n.secs) - from;
        let start = if snap && (t / step - (t / step).round()).abs() * step <= slack { (t / step).round() * step } else { t };
        let len = n.len.map_or(0, |l| sheet.ticks(l).round().clamp(0.0, f64::from(LONGEST)) as u32);
        if let Some(l) = out.get_mut(n.layer) {
            l.push(Note { len, ..Note::new(start.round().max(0.0) as u32, n.key, 1) });
        }
    }
    for (l, mut notes) in sheet.layers.iter_mut().zip(out) {
        give_lengths(&mut notes, step as u32);
        l.notes = notes;
    }
}

/// Notes without a length last until the next one of their layer, but no longer than a beat.
fn give_lengths(notes: &mut [Note], step: u32) {
    notes.sort();
    let mut next = None;
    let mut last = u32::MAX;
    for n in notes.iter_mut().rev() {
        if n.start != last {
            next = (last != u32::MAX).then_some(last);
            last = n.start;
        }
        if n.len == 0 {
            n.len = next.map_or(BEAT, |t| t - n.start).clamp(step.min(BEAT), BEAT);
        }
    }
}

/// "1 note" or "12 notes".
fn notes(n: usize) -> String {
    if n == 1 { "1 note".into() } else { format!("{n} notes") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::Layer;

    pub fn open_one(text: &str) -> Opened {
        match open(text.as_bytes(), "file").unwrap() {
            Found::Sheets(mut s) if s.len() == 1 => s.remove(0),
            _ => panic!("not one sheet"),
        }
    }

    pub fn refused(bytes: &[u8]) -> String {
        match open(bytes, "file") {
            Err(e) => e.to_string(),
            Ok(_) => panic!("was read"),
        }
    }

    const STUDIO: &str = r#"[{"name":"Träume","songNotes":[{"time":0,"key":"1Key0"}],"bpm":120}]"#;

    #[test]
    fn text_comes_in_every_dress() {
        let le: Vec<u8> = STUDIO.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be: Vec<u8> = STUDIO.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let with = |mark: &[u8], b: &[u8]| [mark, b].concat();
        for b in [STUDIO.as_bytes().to_vec(), with(b"\xef\xbb\xbf", STUDIO.as_bytes()), le.clone(), be.clone(), with(b"\xff\xfe", &le), with(b"\xfe\xff", &be)] {
            let Found::Sheets(s) = open(&b, "file").unwrap() else { panic!() };
            assert_eq!(s[0].sheet.name, "Träume");
        }
        // Padded with zeros, as some apps do.
        assert!(open(&[STUDIO.as_bytes(), &[0; 9]].concat(), "x").is_ok());
    }

    #[test]
    fn the_apps_own_file_keeps_everything() {
        let mut sheet = Sheet { name: "Mine".into(), author: "me".into(), bpm: 93.5, beats_per_bar: 3, tonic: 7, ..Sheet::default() };
        sheet.layers = vec![
            Layer { name: "Tune".into(), volume: 0.5, notes: vec![Note { loud: 70, ..Note::new(17, 3, 99) }], ..Layer::of("Harp") },
            Layer { muted: true, ..Layer::of("Cymbals") },
        ];
        assert_eq!(open_one(&to_own(&sheet)).sheet, sheet);
        // An empty one too: it is a document like others.
        assert_eq!(open_one(&to_own(&Sheet::default())).sheet, Sheet::default());
        assert!(refused(br#"{"format":"toybox sheet","version":9,"sheet":{}}"#).contains("newer"));
    }

    #[test]
    fn what_is_no_sheet_is_said_to_be_none() {
        assert!(refused(b"").contains("empty"));
        assert!(refused(b"hello there").contains("not a sheet"));
        assert!(refused(b"{}").contains("no notes"));
        assert!(refused(b"[]").contains("no sheet"));
        assert!(refused(br#"{"version":1,"scenes":[]}"#).contains("no notes"));
        assert!(refused(br#"[{"songNotes":[{"time":0,"key":"1Ke"#).contains("damaged"));
        assert!(refused(b"{]").contains("cannot be read"));
        assert!(refused(b"\x89PNG\r\n\x1a\n\0\0\0").contains("not a sheet"));
    }

    #[test]
    fn a_backup_gives_all_its_sheets() {
        let many = format!("[{},{},{{}}]", &STUDIO[1..STUDIO.len() - 1], &STUDIO[1..STUDIO.len() - 1]);
        let Found::Sheets(s) = open(many.as_bytes(), "x").unwrap() else { panic!() };
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn garbage_is_an_error_and_never_a_panic() {
        let seeds: [&[u8]; 4] = [
            STUDIO.as_bytes(),
            br#"{"name":"a","type":"composed","version":3,"bpm":300,"pitch":"D","columns":[[0,[[3,"1"],[5,"3"]]],[1,[]]],"instruments":[{"name":"Piano"}],"data":{"isComposedVersion":true}}"#,
            br#"{"name":"a","type":"recorded","version":4,"bpm":100,"pitch":"C","tracks":[{"instrument":{"name":"Cello"},"notes":[[36,10,900],[48,400]]}]}"#,
            b"A1 B2-C3 . A1A5\nC5 C1",
        ];
        let mut seed = 3u32;
        for n in 0..6_000usize {
            let mut b = seeds[n % seeds.len()].to_vec();
            for _ in 0..1 + n % 7 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = (seed as usize >> 4) % b.len();
                // Mostly other digits and signs, so that much of it still parses.
                b[i] = if n % 3 == 0 { (seed >> 24) as u8 } else { b"0123456789-\"[]{},.eE"[(seed >> 24) as usize % 20] };
            }
            let _ = open(&b, "x");
        }
    }

    #[test]
    fn tempos_calm_down() {
        assert_eq!(calm_tempo(400.0), (100.0, 4));
        assert_eq!(calm_tempo(220.0), (110.0, 2));
        assert_eq!(calm_tempo(90.0), (90.0, 1));
        assert_eq!(calm_tempo(-1.0), (120.0, 1));
        assert!(calm_tempo(1e30).1 <= 32);
    }
}
