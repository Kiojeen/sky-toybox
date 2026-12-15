//! Songs of the Sky Music web app.
//!
//! A *composed* song is a row of columns. Each lasts a beat of the song's tempo, or a half, a
//! quarter or an eighth of one. Versions 1 to 3 list the keys in each column with a mask of the
//! instruments that play them, 4 and 5 list the notes of each instrument. A *recorded* song has
//! times in milliseconds. Up to composed 3 and recorded 2 a note is a key; later it is a MIDI
//! number, at first that of the key in C whatever the instrument, then the one that sounds.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{COLUMNS, Opened, Timed, notes, number, place, studio, tempo, words};
use crate::pad::{KEYS, TONICS};
use crate::sheet::{BEAT, LONGEST, Layer, MOST_LAYERS, MOST_NOTES, Note, Sheet};

/// The newest versions there are descriptions of.
const COMPOSED: u64 = 5;
const RECORDED: u64 = 4;

/// The web app's name of an instrument, ours, and the MIDI note of its lowest key there.
const INSTRUMENTS: [(&str, &str, i32); 33] = [
    ("Piano", "Piano", 60),
    ("GrandPiano", "GoldPiano", 60),
    ("Contrabass", "Contrabass", 24),
    ("Cello", "Cello", 36),
    ("Violin", "Violin", 60),
    ("Guitar", "Guitar", 60),
    ("LightGuitar", "LightGuitar", 60),
    ("Harp", "Harp", 60),
    ("Horn", "Horn", 36),
    ("Trumpet", "Bugle", 60),
    ("Trumpet", "GoldBugle", 60),
    ("Saxophone", "Saxophone", 60),
    ("Pipa", "Pipa", 60),
    ("WinterPiano", "APPiano", 60),
    ("Xylophone", "Glock", 72),
    ("Flute", "Flute", 60),
    ("TransverseFlute", "AP29Piccolo", 60),
    ("Panflute", "Quena", 60),
    ("Ocarina", "Ocarina", 60),
    ("MantaOcarina", "AP18Ocarina", 60),
    ("Harmonica", "Harmonica", 60),
    ("Aurora", "MicAurora", 60),
    ("Kalimba", "Kalimba", 60),
    ("ToyUkulele", "Ukulele", 60),
    ("Drum", "Percussion", 60),
    ("DunDun", "Dundun", 60),
    ("DunDun", "GoldDundun", 60),
    ("FortuneDrum", "FortuneDrum", 60),
    ("Cymbals", "Cymbals", 60),
    ("Bells", "APBell1", 60),
    ("SmallBell", "APBell2", 60),
    ("HandPan", "Handpan", 50),
    ("TriumphHandPan", "GoldHandpan", 50),
];

/// MIDI notes of the keys in C, which the first per-instrument version stored.
fn nominal(ours: &str) -> &'static [i32] {
    match ours {
        "APBell1" | "APBell2" => &[60, 62, 67, 69, 72, 74, 79, 81],
        "Handpan" | "GoldHandpan" => &[62, 69, 72, 74, 77, 79, 81, 84],
        _ => &[60, 62, 64, 65, 67, 69, 71, 72, 74, 76, 77, 79, 81, 83, 84],
    }
}

fn ours(name: &str) -> Option<(&'static str, i32)> {
    INSTRUMENTS.iter().find(|i| i.0.eq_ignore_ascii_case(name)).map(|i| (i.1, i.2))
}

pub fn is(song: &Value) -> bool {
    let data = &song["data"];
    let composed = song["type"] == "composed" || data["isComposedVersion"] == true;
    let recorded = song["type"] == "recorded" || data["isComposedVersion"] == false && song["notes"].is_array();
    composed && (song["columns"].is_array() || song["tracks"].is_array()) || recorded && (song["notes"].is_array() || song["tracks"].is_array())
}

/// What is wrong with the notes while they are read.
#[derive(Default)]
struct Trouble {
    beyond: usize,
    broken: usize,
    unknown: Vec<String>,
    other_keys: usize,
}

struct Reader {
    sheet: Sheet,
    trouble: Trouble,
    /// For each layer: the lowest key's number, and how much the song's key adds to it.
    bases: Vec<(i32, i32)>,
}

impl Reader {
    /// Adds a layer for an instrument, which is a name in the first versions.
    fn layer(&mut self, v: &Value) {
        let name = v.as_str().map_or_else(|| words(&v["name"]), str::to_owned);
        let known = ours(&name);
        if known.is_none() && !name.is_empty() && !self.trouble.unknown.contains(&name) {
            self.trouble.unknown.push(name.clone());
        }
        let (id, low) = known.unwrap_or(("Piano", 60));
        // A layer may stand in a key of its own; the pad has one for the whole sheet.
        let own = v["pitch"].as_str().filter(|p| !p.is_empty()).and_then(tonic_of);
        let song = i32::from(self.sheet.tonic);
        self.trouble.other_keys += usize::from(own.is_some_and(|o| i32::from(o) != song));
        self.bases.push((low, own.map_or(song, i32::from)));
        self.sheet.layers.push(Layer {
            name: words(&v["alias"]),
            volume: number(&v["volume"]).map_or(1.0, |p| (p / 100.0) as f32),
            muted: v["muted"] == true,
            solo: v["solo"] == true,
            ..Layer::of(id)
        });
    }

    /// The key for a stored number. `sounding` numbers have the instrument's register and the
    /// musical key in them.
    fn key(&self, layer: usize, id: i64, sounding: bool) -> Option<u8> {
        let l = self.sheet.layers.get(layer)?;
        let (low, tonic) = self.bases[layer];
        let table = nominal(&l.instrument);
        let id = i32::try_from(id).ok()?;
        let id = if sounding { id - tonic - (low - 60).div_euclid(12) * 12 } else { id };
        table.iter().position(|n| *n == id).map(|k| k as u8)
    }
}

fn tonic_of(name: &str) -> Option<u8> {
    let name = name.trim();
    let sharp = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    (0..12).find(|i| TONICS[*i].eq_ignore_ascii_case(name) || sharp[*i].eq_ignore_ascii_case(name)).map(|i| i as u8)
}

pub fn read(song: &Value) -> Result<Opened> {
    let version = song["version"].as_u64().unwrap_or(1);
    let composed = song["type"] == "composed" || song["data"]["isComposedVersion"] == true;
    if version > if composed { COMPOSED } else { RECORDED } {
        bail!("This song was saved by a newer Sky Music than this app knows. Export it there as an \"old format\" sheet, or as MIDI");
    }
    let (bpm, columns) = tempo(song, 220.0);
    let tonic = match &song["pitch"] {
        Value::String(s) => tonic_of(s).unwrap_or(0),
        _ => number(&song["pitchLevel"]).map_or(0, |p| p.rem_euclid(12.0) as u8),
    };
    let mut r = Reader {
        sheet: Sheet {
            name: words(&song["name"]),
            author: words(&song["author"]),
            arranger: words(&song["arrangedBy"]),
            transcriber: words(&song["transcribedBy"]),
            bpm: bpm as f32,
            tonic,
            layers: Vec::new(),
            ..Sheet::default()
        },
        trouble: Trouble::default(),
        bases: Vec::new(),
    };
    let tracks = song["tracks"].as_array();
    let listed: Vec<&Value> = match tracks {
        Some(t) => t.iter().map(|t| &t["instrument"]).collect(),
        None => song["instruments"].as_array().into_iter().flatten().collect(),
    };
    let more = listed.len().saturating_sub(MOST_LAYERS);
    listed.into_iter().take(MOST_LAYERS).for_each(|v| r.layer(v));
    if r.sheet.layers.is_empty() {
        r.layer(&Value::Null);
    }
    if song["data"]["appName"].as_str().is_some_and(|a| a.eq_ignore_ascii_case("genshin")) && version < 4 {
        bail!("This song was made for another game's 21 keys, not for Sky's 15. Export it from Sky Music for Sky first");
    }
    if composed { read_columns(&mut r, song, version, columns) } else { read_times(&mut r, song, version, columns) }
    r.sheet.layers.iter_mut().for_each(Layer::settle);
    let t = r.trouble;
    let mut remarks = Vec::new();
    if t.beyond > 0 {
        remarks.push(format!("Left out {} that the instrument has no key for.", notes(t.beyond)));
    }
    if t.broken > 0 {
        remarks.push(format!("Left out {} that could not be read.", notes(t.broken)));
    }
    if !t.unknown.is_empty() {
        remarks.push(format!("The game has no {}; a piano plays instead.", t.unknown.join(", ")));
    }
    if t.other_keys > 0 {
        remarks.push("Some layers stood in another musical key than the song. Their notes keep their keys on the pad, so those layers sound higher or lower than before.".into());
    }
    if more > 0 {
        remarks.push(format!("Left out {more} layers: a sheet here has {MOST_LAYERS} at most."));
    }
    Ok(Opened { sheet: r.sheet, kind: "Sky Music song", remarks })
}

/// The layers of a mask. Version 1 wrote it in binary with the first instrument first.
fn mask(v: &Value, version: u64) -> u32 {
    let Some(s) = v.as_str() else { return v.as_u64().unwrap_or(1) as u32 };
    if version == 1 {
        return s.chars().take(32).enumerate().filter(|(_, c)| *c == '1').fold(0, |m, (i, _)| m | 1 << i);
    }
    u64::from_str_radix(s, 16).unwrap_or(1) as u32
}

fn read_columns(r: &mut Reader, song: &Value, version: u64, columns: u32) {
    let beat = BEAT / columns;
    let ticks = |changer: &Value| beat >> changer.as_u64().filter(|c| *c < 4).unwrap_or(0);
    let mut starts = vec![0u32];
    let add = |t: u32, starts: &mut Vec<u32>| starts.push((starts[starts.len() - 1] + t).min(LONGEST));
    let mut count = 0;
    if let Some(list) = song["columns"].as_array() {
        for c in list.iter().take(MOST_NOTES) {
            let at = starts[starts.len() - 1];
            let long = ticks(&c[0]);
            for n in c[1].as_array().into_iter().flatten() {
                let Some(key) = n[0].as_u64() else {
                    r.trouble.broken += 1;
                    continue;
                };
                if key >= KEYS as u64 {
                    r.trouble.beyond += 1;
                    continue;
                }
                let layers = mask(&n[1], version);
                for (i, l) in r.sheet.layers.iter_mut().enumerate().filter(|(i, _)| layers >> i & 1 == 1) {
                    if count < MOST_NOTES * 4 && i < 32 {
                        l.notes.push(Note { len: 0, ..Note::new(at, key as u8, 1) });
                        count += 1;
                    }
                }
            }
            add(long, &mut starts);
        }
        r.sheet.layers.iter_mut().for_each(|l| super::give_lengths(&mut l.notes, beat));
        return;
    }
    for c in song["columnTempos"].as_array().into_iter().flatten().take(MOST_NOTES) {
        add(ticks(c), &mut starts);
    }
    for (i, t) in song["tracks"].as_array().into_iter().flatten().enumerate().take(r.sheet.layers.len()) {
        for n in t["notes"].as_array().into_iter().flatten().take(MOST_NOTES) {
            let column = n[0].as_u64().and_then(|c| usize::try_from(c).ok()).filter(|c| c + 1 < starts.len());
            let (Some(column), Some(id)) = (column, n[1].as_i64()) else {
                r.trouble.broken += 1;
                continue;
            };
            let Some(key) = r.key(i, id, version >= 5) else {
                r.trouble.beyond += 1;
                continue;
            };
            let span = n[2].as_u64().unwrap_or(1).clamp(1, MOST_NOTES as u64) as usize;
            let end = starts[(column + span).min(starts.len() - 1)];
            r.sheet.layers[i].notes.push(Note::new(starts[column], key, end - starts[column]));
        }
    }
}

fn read_times(r: &mut Reader, song: &Value, version: u64, columns: u32) {
    let mut timed = Vec::new();
    if let Some(tracks) = song["tracks"].as_array() {
        for (layer, t) in tracks.iter().enumerate().take(r.sheet.layers.len()) {
            for n in t["notes"].as_array().into_iter().flatten().take(MOST_NOTES) {
                let (Some(id), Some(ms)) = (n[0].as_i64(), number(&n[1])) else {
                    r.trouble.broken += 1;
                    continue;
                };
                let Some(key) = r.key(layer, id, version >= 4) else {
                    r.trouble.beyond += 1;
                    continue;
                };
                timed.push(Timed { secs: ms.max(0.0) / 1000.0, key, layer, len: number(&n[2]).filter(|l| *l > 0.0).map(|l| l / 1000.0) });
            }
        }
    } else {
        for n in song["notes"].as_array().into_iter().flatten().take(MOST_NOTES) {
            let (Some(key), Some(ms)) = (n[0].as_u64(), number(&n[1])) else {
                r.trouble.broken += 1;
                continue;
            };
            if key >= KEYS as u64 {
                r.trouble.beyond += 1;
                continue;
            }
            // Version 1 counted layers like Sky Studio: 1, 2, 3 for both.
            let layers = n[2].as_str().map_or_else(|| n[2].as_u64().unwrap_or(1) as u32, |s| u32::from_str_radix(s, 16).unwrap_or(1));
            for layer in (0..MOST_LAYERS).filter(|l| layers >> l & 1 == 1) {
                while r.sheet.layers.len() <= layer {
                    r.layer(&Value::Null);
                }
                timed.push(Timed { secs: ms.max(0.0) / 1000.0, key: key as u8, layer, len: None });
            }
        }
    }
    place(&mut r.sheet, &timed, columns);
}

fn instrument(sheet: &Sheet, l: &Layer) -> Value {
    let name = INSTRUMENTS.iter().find(|i| i.1 == l.instrument).map_or("Piano", |i| i.0);
    json!({
        "name": name,
        "volume": (l.volume * 100.0).round().clamp(0.0, 100.0),
        "pitch": "",
        "visible": true,
        "icon": "circle",
        "alias": l.name,
        "muted": !sheet.layers.iter().enumerate().any(|(i, o)| std::ptr::eq(o, l) && sheet.heard(i)),
    })
}

/// Notes on the same key and tick, with the mask of their layers.
fn masks(sheet: &Sheet) -> Vec<(u32, u8, u32)> {
    let mut all: Vec<(u32, u8, u32)> = sheet.layers.iter().enumerate().flat_map(|(i, l)| l.notes.iter().map(move |n| (n.start, n.key, 1 << i))).collect();
    all.sort_unstable();
    let mut out: Vec<(u32, u8, u32)> = Vec::new();
    for n in all {
        match out.last_mut() {
            Some(l) if (l.0, l.1) == (n.0, n.1) => l.2 |= n.2,
            _ => out.push(n),
        }
    }
    out
}

fn swapped(sheet: &Sheet, remarks: &mut Vec<String>) {
    let without: Vec<&str> = sheet.layers.iter().map(|l| l.instrument.as_str()).filter(|i| INSTRUMENTS.iter().all(|k| k.1 != *i)).collect();
    if !without.is_empty() {
        remarks.push(format!("Sky Music has no {}; a piano plays there instead.", without.join(", ")));
    }
}

fn head(sheet: &Sheet, kind: &str, version: u32, bpm: f32) -> Value {
    json!({
        "name": sheet.name,
        "author": sheet.author,
        "arrangedBy": sheet.arranger,
        "transcribedBy": sheet.transcriber,
        "permission": "",
        "type": kind,
        "version": version,
        "bpm": bpm,
        "bitsPerPage": if sheet.beats_per_bar == 3 { 12 } else { 16 },
        "pitchLevel": sheet.tonic,
        "pitch": TONICS[usize::from(sheet.tonic) % 12],
        "isComposed": true,
        "isEncrypted": false,
        "reverb": false,
        "data": { "isComposed": kind == "composed", "isComposedVersion": kind == "composed", "appName": "Sky" },
        "instruments": sheet.layers.iter().map(|l| instrument(sheet, l)).collect::<Vec<_>>(),
        "songNotes": studio::song_notes(sheet).0,
    })
}

/// A composed song, which Sky Studio and others can read too. Version 3 is the last that has
/// both, and Sky Music takes it.
pub fn write_composed(sheet: &Sheet) -> (String, Vec<String>) {
    let column = studio::column(sheet);
    let eighth = (column / 8).max(1);
    let mut remarks = Vec::new();
    let notes = masks(sheet);
    if notes.iter().any(|n| !n.0.is_multiple_of(eighth)) {
        remarks.push("Columns are an eighth of their width at the finest, so some notes moved by a few milliseconds.".into());
    }
    let mut columns: Vec<Value> = Vec::new();
    let mut at = 0u32;
    // Columns from `at` up to eighth `to`, the first of them with these keys.
    let mut fill = |at: &mut u32, to: u32, keys: Vec<Value>| {
        let mut keys = Some(keys);
        while *at < to {
            let changer = [8, 4, 2, 1].iter().position(|w| *at + w <= to).unwrap_or(3);
            columns.push(json!([changer, keys.take().unwrap_or_default()]));
            *at += 8 >> changer;
        }
    };
    let eighths = |tick: u32| (tick + eighth / 2) / eighth;
    let mut groups: Vec<(u32, Vec<Value>)> = Vec::new();
    for (tick, key, mask) in notes {
        let entry = json!([key, format!("{mask:x}")]);
        match groups.last_mut() {
            Some(g) if g.0 == eighths(tick) => g.1.push(entry),
            _ => groups.push((eighths(tick), vec![entry])),
        }
    }
    let first = groups.first().map_or(0, |g| g.0);
    fill(&mut at, first, Vec::new());
    for i in 0..groups.len() {
        let to = groups.get(i + 1).map_or(groups[i].0 + 8, |g| g.0);
        let keys = std::mem::take(&mut groups[i].1);
        fill(&mut at, to, keys);
    }
    swapped(sheet, &mut remarks);
    remarks.push("Note lengths are not part of this format.".into());
    let mut song = head(sheet, "composed", 3, sheet.bpm * BEAT as f32 / column as f32);
    song[COLUMNS] = json!(BEAT / column);
    song["columns"] = Value::Array(columns);
    song["breakpoints"] = json!([0]);
    (json!([song]).to_string(), remarks)
}

/// A recorded song: the exact times, but no columns to edit there.
pub fn write_recorded(sheet: &Sheet) -> (String, Vec<String>) {
    let mut remarks = Vec::new();
    swapped(sheet, &mut remarks);
    remarks.push("Note lengths are not part of this format.".into());
    let mut song = head(sheet, "recorded", 2, sheet.bpm);
    // The app starts its own recordings a tenth of a second in.
    let ms = |t: u32| (sheet.secs(f64::from(t)) * 1000.0).round() as u64 + 100;
    song["notes"] = masks(sheet).into_iter().map(|(t, k, m)| json!([k, ms(t), format!("{m:x}")])).collect();
    (json!([song]).to_string(), remarks)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{open_one, refused};
    use super::*;

    fn at(o: &Opened, layer: usize) -> Vec<(u32, u8, u32)> {
        o.sheet.layers[layer].notes.iter().map(|n| (n.start, n.key, n.len)).collect()
    }

    #[test]
    fn composed_columns_of_every_version() {
        // A beat, half, quarter and eighth of 150 a minute; the last column after them.
        let columns = |a: &str, b: &str| format!(r#"[[0,[[0,"{a}"]]],[1,[[1,"{b}"]]],[2,[]],[3,[[2,"{a}"],[20,"1"]]],[0,[[14,"{b}"]]]]"#);
        let v1 = open_one(&format!(r#"{{"name":"a","data":{{"isComposed":true,"isComposedVersion":true,"appName":"Sky"}},"bpm":150,"pitchLevel":2,"instruments":["Piano","Drum","Piano"],"columns":{}}}"#, columns("100", "110")));
        let v3 = open_one(&format!(
            r#"[{{"name":"a","type":"composed","version":3,"bpm":150,"pitch":"D","instruments":[{{"name":"Piano","volume":50}},{{"name":"Drum","muted":true,"alias":"beat"}},{{"name":"SFX_MothCall"}}],"columns":{}}}]"#,
            columns("1", "3")
        ));
        for o in [&v1, &v3] {
            assert_eq!((o.sheet.bpm, o.sheet.tonic, o.sheet.layers.len()), (150.0, 2, 3));
            assert_eq!(at(o, 0).iter().map(|n| (n.0, n.1)).collect::<Vec<_>>(), [(0, 0), (960, 1), (1_680, 2), (1_800, 14)]);
            assert_eq!(at(o, 1).iter().map(|n| (n.0, n.1)).collect::<Vec<_>>(), [(960, 1), (1_800, 14)]);
            assert_eq!(o.sheet.layers[1].instrument, "Percussion");
            assert!(o.remarks[0].contains("1 note"));
        }
        assert!(v3.remarks[1].contains("SFX_MothCall") && v3.remarks.len() == 2);
        let l = &v3.sheet.layers;
        assert_eq!((l[0].volume, l[1].muted, l[1].name.as_str()), (0.5, true, "beat"));
    }

    #[test]
    fn composed_tracks_by_number() {
        // Version 4 stores the key in C, version 5 what sounds: the cello two octaves below.
        let song = |version: u32, a: i32, b: i32, pan: i32| {
            format!(
                r#"{{"type":"composed","version":{version},"name":"n","bpm":240,"pitch":"Eb","columnTempos":[0,0,1,0],"tracks":[
                {{"instrument":{{"name":"Cello"}},"notes":[[0,{a},2],[2,{b}]]}},{{"instrument":{{"name":"HandPan"}},"notes":[[3,{pan}],[9,60],[1,61]]}}]}}"#
            )
        };
        for text in [song(4, 60, 84, 69), song(5, 60 - 24 + 3, 84 - 24 + 3, 69 - 12 + 3)] {
            let o = open_one(&text);
            assert_eq!((o.sheet.bpm, o.sheet.tonic), (120.0, 3));
            assert_eq!(at(&o, 0), [(0, 0, 960), (960, 14, 240)], "{text}");
            assert_eq!(at(&o, 1), [(1_200, 1, 480)]);
            assert_eq!(o.remarks.len(), 2, "a column that is not there and a note without a key");
        }
        assert!(refused(br#"{"type":"composed","version":6,"name":"n","columns":[]}"#).contains("newer"));
    }

    #[test]
    fn recorded_of_every_version() {
        let o = open_one(r#"{"type":"recorded","name":"r","bpm":120,"pitch":"C","data":{"isComposedVersion":false},"instruments":["Harp"],"notes":[[0,100,1],[4,600,3],[7,1100,1]]}"#);
        assert_eq!(at(&o, 0).iter().map(|n| (n.0, n.1)).collect::<Vec<_>>(), [(0, 0), (960, 4), (1_920, 7)]);
        assert_eq!((o.sheet.layers.len(), o.sheet.layers[0].instrument.as_str(), at(&o, 1).len()), (2, "Harp", 1));
        let o = open_one(r#"{"type":"recorded","version":2,"name":"r","bpm":120,"pitch":"C","instruments":[{"name":"Harp"},{"name":"Violin"}],"notes":[[0,0,"1"],[4,500,"2"]]}"#);
        assert_eq!(at(&o, 1), [(960, 4, 960)]);
        let o = open_one(r#"{"type":"recorded","version":4,"name":"r","bpm":120,"pitch":"D","tracks":[{"instrument":{"name":"Violin"},"notes":[[62,0,250],[66,500],[63,600]]}]}"#);
        assert_eq!(at(&o, 0), [(0, 0, 480), (960, 2, 960)]);
        assert_eq!(o.remarks.len(), 1);
    }

    #[test]
    fn other_layers_keys_and_games_are_mentioned() {
        let o = open_one(r#"{"type":"composed","version":3,"bpm":120,"pitch":"C","instruments":[{"name":"Piano","pitch":"G"}],"columns":[[0,[[0,"1"]]]]}"#);
        assert!(o.remarks[0].contains("another musical key"));
        assert!(refused(br#"{"type":"composed","version":3,"data":{"appName":"Genshin"},"instruments":[],"columns":[[0,[[0,"1"]]]]}"#).contains("another game"));
    }

    fn sample() -> Sheet {
        let mut s = Sheet { name: "Out".into(), bpm: 100.0, tonic: 9, ..Sheet::default() };
        s.layers[0].notes = vec![Note::new(240, 0, 480), Note::new(480, 3, 240), Note::new(1_200, 14, 960)];
        s.layers.push(Layer { name: "low".into(), volume: 0.8, notes: vec![Note::new(240, 0, 240), Note::new(3_000, 1, 480)], ..Layer::of("Cello") });
        s
    }

    #[test]
    fn composed_there_and_back() {
        let s = sample();
        let (text, remarks) = write_composed(&s);
        assert_eq!(remarks.len(), 1, "{remarks:?}");
        let back = open_one(&text).sheet;
        assert_eq!((back.name.as_str(), back.bpm, back.tonic, back.layers.len()), ("Out", 100.0, 9, 2));
        for (a, b) in s.layers.iter().zip(&back.layers) {
            assert_eq!((&a.instrument, a.volume, &a.name), (&b.instrument, b.volume, &b.name));
            assert_eq!(a.notes.iter().map(|n| (n.start, n.key)).collect::<Vec<_>>(), b.notes.iter().map(|n| (n.start, n.key)).collect::<Vec<_>>());
        }
        // Without the parts that are Sky Music's own, it is a Sky Studio sheet.
        let mut v: Value = serde_json::from_str(&text).unwrap();
        let o = v[0].as_object_mut().unwrap();
        ["type", "data", "columns", "instruments"].iter().for_each(|k| drop(o.remove(*k)));
        let studio = super::super::studio::read(&v[0]).unwrap().sheet;
        assert_eq!(studio.count(), 5);
        assert_eq!(studio.layers[1].notes[1].start, 3_000);
    }

    #[test]
    fn recorded_there_and_back() {
        let mut s = sample();
        s.layers[0].notes[1].start = 487;
        let (text, _) = write_recorded(&s);
        let back = open_one(&text).sheet;
        // It starts with its first note, and milliseconds are as fine as it gets.
        let first = |s: &Sheet| s.layers.iter().flat_map(|l| &l.notes).map(|n| n.start).min().unwrap();
        for (a, b) in s.layers.iter().flat_map(|l| &l.notes).zip(back.layers.iter().flat_map(|l| &l.notes)) {
            let (x, y) = (a.start - first(&s), b.start - first(&back));
            assert!(x.abs_diff(y) <= 2 && a.key == b.key, "{a:?} {b:?}");
        }
        let odd = Sheet { layers: vec![Layer { notes: vec![Note::new(0, 0, 1)], ..Layer::of("TR909") }], ..Sheet::default() };
        assert!(write_recorded(&odd).1[0].contains("TR909"));
    }
}
