//! Sky Studio's text files. Notes have a time in milliseconds and a key such as `1Key7`: layer 1,
//! eighth key. `pitchLevel` is the musical key. Encrypted sheets have numbers or nothing in place
//! of the notes; only that app can open them.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{COLUMNS, Opened, Timed, notes, number, place, tempo, words};
use crate::pad::KEYS;
use crate::sheet::{BEAT, Layer, Note, Sheet};

pub fn is(song: &Value) -> bool {
    song["songNotes"].is_array() || song["songNotes"].is_string() || song["isEncrypted"] == true
}

/// Layers (as bits) and key of `1Key7` or `Key7`.
fn key(v: &Value) -> Option<(u32, usize)> {
    let (layer, key) = v.as_str()?.split_once("Key")?;
    // 3 stands for both layers.
    let layers = if layer.is_empty() { 1 } else { layer.parse().ok().filter(|l| *l > 0 && *l < 1 << 12)? };
    Some((layers, key.parse().ok()?))
}

pub fn read(song: &Value) -> Result<Opened> {
    let list = song["songNotes"].as_array();
    let locked = song["isEncrypted"] == true || list.is_none() || list.is_some_and(|l| !l.is_empty() && l.iter().all(|n| !n.is_object()));
    let Some(list) = list.filter(|_| !locked) else {
        bail!("This sheet is encrypted. Whoever made it locked it in Sky Studio, and only that app can open it");
    };
    let (bpm, columns) = tempo(song, 240.0);
    let mut sheet = Sheet {
        name: words(&song["name"]),
        author: words(&song["author"]),
        arranger: words(&song["arrangedBy"]),
        transcriber: words(&song["transcribedBy"]),
        bpm: bpm as f32,
        tonic: number(&song["pitchLevel"]).map_or(0, |p| p.rem_euclid(12.0) as u8),
        ..Sheet::default()
    };
    // Pages of 12 columns are in three-four time; 16 is the usual.
    if number(&song["bitsPerPage"]).is_some_and(|b| b % 3.0 == 0.0 && b >= 3.0) {
        sheet.beats_per_bar = 3;
    }
    let mut timed = Vec::new();
    let (mut beyond, mut broken) = (0, 0);
    let mut used = 0u32;
    for n in list {
        let (Some(ms), Some((layers, key))) = (number(&n["time"]), key(&n["key"])) else {
            broken += 1;
            continue;
        };
        if key >= KEYS {
            beyond += 1;
            continue;
        }
        // Other apps write the layers of a note beside it.
        let layers = n["l"].as_u64().filter(|l| *l > 0 && *l < 1 << 12).map_or(layers, |l| l as u32);
        used |= layers;
        for layer in (0..12).filter(|l| layers >> l & 1 == 1) {
            timed.push(Timed { secs: ms.max(0.0) / 1000.0, key: key as u8, layer, len: None });
        }
    }
    let layers = (32 - used.leading_zeros()).max(1) as usize;
    sheet.layers = (0..layers).map(|_| Layer::default()).collect();
    place(&mut sheet, &timed, columns);
    if layers > 1 {
        sheet.layers.retain(|l| !l.notes.is_empty());
    }
    let mut remarks = Vec::new();
    if beyond > 0 {
        remarks.push(format!("Left out {} that are on keys the pad does not have.", notes(beyond)));
    }
    if broken > 0 {
        remarks.push(format!("Left out {} that could not be read.", notes(broken)));
    }
    Ok(Opened { sheet, kind: "Sky Studio sheet", remarks })
}

/// The widest column, in ticks, that every note sits on; a quarter of a beat when they do not.
pub(super) fn column(sheet: &Sheet) -> u32 {
    let fits = |step: u32| sheet.layers.iter().flat_map(|l| &l.notes).all(|n| n.start.is_multiple_of(step));
    [BEAT, BEAT / 2, BEAT / 4, BEAT / 3, BEAT / 6, BEAT / 8].into_iter().find(|s| fits(*s)).unwrap_or(BEAT / 4)
}

/// The notes of the layers that are heard, by time, as `songNotes` lists them, and what the
/// format had no room for.
pub(super) fn song_notes(sheet: &Sheet) -> (Vec<Value>, Vec<String>) {
    let heard: Vec<(usize, &Layer)> = sheet.layers.iter().enumerate().filter(|(i, l)| sheet.heard(*i) && !l.notes.is_empty()).collect();
    let mut all: Vec<(Note, usize)> = heard.iter().enumerate().flat_map(|(n, (_, l))| l.notes.iter().map(move |x| (*x, 1 + n.min(1)))).collect();
    all.sort_by_key(|(n, l)| (n.start, n.key, *l));
    let mut out: Vec<(u32, u8, usize)> = Vec::new();
    for (n, layer) in all {
        match out.last_mut() {
            Some((s, k, l)) if (*s, *k) == (n.start, n.key) => *l |= layer,
            _ => out.push((n.start, n.key, layer)),
        }
    }
    let list = out.into_iter().map(|(s, k, l)| json!({"time": sheet.secs(f64::from(s)).mul_add(1000.0, 0.0).round() as u64, "key": format!("{l}Key{k}")})).collect();
    let mut remarks = vec!["Instruments, volumes and note lengths are not part of this format.".to_owned()];
    if heard.len() > 2 {
        remarks.push(format!("It has two layers: layers 2 to {} went into the second.", heard.len()));
    }
    (list, remarks)
}

pub fn write(sheet: &Sheet) -> (String, Vec<String>) {
    let (list, remarks) = song_notes(sheet);
    let per_beat = BEAT / column(sheet);
    let song = json!([{
        "name": sheet.name,
        "author": sheet.author,
        "arrangedBy": sheet.arranger,
        "transcribedBy": sheet.transcriber,
        "permission": "",
        "bpm": (sheet.bpm * per_beat as f32).round(),
        COLUMNS: per_beat,
        "bitsPerPage": if sheet.beats_per_bar == 3 { 12 } else { 16 },
        "pitchLevel": sheet.tonic,
        "isComposed": true,
        "isEncrypted": false,
        "songNotes": list,
    }]);
    (song.to_string(), remarks)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{open_one, refused};
    use super::*;

    #[test]
    fn a_sheet_as_they_go_around() {
        // 400 columns a minute: 150 ms each, two layers, one note in both.
        let o = open_one(
            r#"[{"name":"Test","author":"a","arrangedBy":"b","transcribedBy":"c","permission":"","bpm":400,"bitsPerPage":16,"pitchLevel":5,"isComposed":true,
            "songNotes":[{"time":0,"key":"1Key0"},{"time":150,"key":"1Key7"},{"time":"600","key":"2Key3"},{"time":1200,"key":"3Key14"},{"time":1200,"key":"1Key15"},{"key":"x"}]}]"#,
        );
        let s = &o.sheet;
        assert_eq!((s.name.as_str(), s.author.as_str(), s.arranger.as_str(), s.transcriber.as_str()), ("Test", "a", "b", "c"));
        assert_eq!((s.bpm, s.tonic, s.beats_per_bar, s.layers.len(), o.remarks.len()), (100.0, 5, 4, 2, 2));
        let at = |l: usize| s.layers[l].notes.iter().map(|n| (n.start, n.key)).collect::<Vec<_>>();
        assert_eq!((at(0), at(1)), (vec![(0, 0), (240, 7), (1_920, 14)], vec![(960, 3), (1_920, 14)]));
    }

    #[test]
    fn rounded_times_go_back_on_the_grid() {
        // 220 columns a minute are 272.727 ms, and the file starts at 100 ms.
        let list: Vec<String> = (0..40).map(|i| format!(r#"{{"time":{},"key":"Key{}"}}"#, 100 + (i as f64 * 60_000.0 / 220.0).round() as u32, i % 15)).collect();
        let o = open_one(&format!(r#"{{"name":"x","bpm":220,"songNotes":[{}]}}"#, list.join(",")));
        assert_eq!(o.sheet.layers[0].notes.iter().map(|n| n.start).collect::<Vec<_>>(), (0..40).map(|i| i * 480).collect::<Vec<_>>());
        // Played by hand, it stays as it was.
        let o = open_one(r#"{"bpm":240,"songNotes":[{"time":13,"key":"Key1"},{"time":391,"key":"Key2"},{"time":700,"key":"Key1"}]}"#);
        assert_eq!(o.sheet.layers[0].notes.iter().map(|n| n.start).collect::<Vec<_>>(), [25, 751, 1_344]);
    }

    #[test]
    fn encrypted_sheets_say_so() {
        for s in [r#"[{"name":"x","isEncrypted":true,"songNotes":[1,2,3]}]"#, r#"[{"name":"x","bpm":300,"songNotes":[812,77,15]}]"#, r#"[{"name":"x","songNotes":"aGVsbG8="}]"#] {
            assert!(refused(s.as_bytes()).contains("encrypted"), "{s}");
        }
        assert!(refused(br#"[{"name":"x","isEncrypted":false,"songNotes":[]}]"#).contains("no notes"));
    }

    #[test]
    fn written_and_read_again() {
        let mut s = Sheet { name: "Again".into(), bpm: 90.0, beats_per_bar: 3, tonic: 2, ..Sheet::default() };
        s.layers[0].notes = vec![Note::new(0, 0, 480), Note::new(480, 3, 480), Note::new(1_200, 14, 960)];
        s.layers.push(Layer { notes: vec![Note::new(480, 3, 240), Note::new(720, 1, 480)], ..Layer::of("Harp") });
        let (text, remarks) = write(&s);
        assert_eq!(remarks.len(), 1);
        let back = open_one(&text).sheet;
        assert_eq!((back.bpm, back.beats_per_bar, back.tonic, back.name.as_str()), (90.0, 3, 2, "Again"));
        for (a, b) in s.layers.iter().zip(&back.layers) {
            assert_eq!(a.notes.iter().map(|n| (n.start, n.key)).collect::<Vec<_>>(), b.notes.iter().map(|n| (n.start, n.key)).collect::<Vec<_>>());
        }
        // A muted layer stays out, and more than two share the second.
        s.layers.push(Layer { muted: true, ..s.layers[0].clone() });
        assert_eq!(write(&s).0.matches("Key").count(), 4);
        s.layers[2].muted = false;
        assert!(write(&s).1[1].contains("layers 2 to 3"));
    }
}
