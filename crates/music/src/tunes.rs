//! A few short tunes to begin with, long in the public domain and arranged here.

use crate::sheet::{BEAT, Layer, Note, Sheet};

/// Notes as text: `7` is a key for one beat, `7:2` for two, `0+2+4` a chord, `.` a rest, and `|`
/// only helps reading. Every key is `up` higher than it says.
fn line(text: &str, from: u32, up: u8) -> Vec<Note> {
    let mut at = from;
    let mut out = Vec::new();
    for word in text.split_whitespace().filter(|w| *w != "|") {
        let (keys, beats) = word.split_once(':').unwrap_or((word, "1"));
        let len = (beats.parse::<f32>().unwrap_or(1.0) * BEAT as f32) as u32;
        out.extend(keys.split('+').filter_map(|k| k.parse::<u8>().ok()).map(|k| Note::new(at, k + up, len)));
        at += len;
    }
    out
}

fn layer(instrument: &str, volume: f32, notes: Vec<Note>) -> Layer {
    let mut l = Layer { volume, notes, ..Layer::of(instrument) };
    l.settle();
    l
}

fn sheet(name: &str, author: &str, bpm: f32, beats_per_bar: u8, tonic: u8, layers: Vec<Layer>) -> Sheet {
    Sheet { name: name.into(), author: author.into(), bpm, beats_per_bar, tonic, layers, ..Sheet::default() }
}

pub fn all() -> Vec<Sheet> {
    vec![twinkle(), ode(), jacques(), lullaby()]
}

fn twinkle() -> Sheet {
    let first = "0 0 4 4 | 5 5 4:2 | 3 3 2 2 | 1 1 0:2 ";
    let middle = "4 4 3 3 | 2 2 1:2 | 4 4 3 3 | 2 2 1:2 ";
    let low = "0 4 2 4 | 3 5 2 4 | 3 5 2 4 | 1 4 0:2 ";
    let low_middle = "2 4 3 5 | 2 4 1 4 | 2 4 3 5 | 2 4 1 4 ";
    let whole = |a: &str, b: &str| format!("{a}{b}{a}");
    sheet("Twinkle, Twinkle, Little Star", "Traditional", 100.0, 4, 0, vec![layer("Piano", 1.0, line(&whole(first, middle), 0, 7)), layer("Harp", 0.7, line(&whole(low, low_middle), 0, 0))])
}

fn ode() -> Sheet {
    let one = "2 2 3 4 | 4 3 2 1 | 0 0 1 2 | 2:1.5 1:.5 1:2 ";
    let two = "2 2 3 4 | 4 3 2 1 | 0 0 1 2 | 1:1.5 0:.5 0:2 ";
    // Its third line goes down to the G below, which the pad has an octave further up.
    let three = "8 8 9 7 | 8 9:.5 10:.5 9 7 | 8 9:.5 10:.5 9 8 | 7 8 4:2 ";
    let mut top = line(&format!("{one}{two}"), 0, 7);
    top.extend(line(three, 32 * BEAT, 0));
    top.extend(line(two, 48 * BEAT, 7));
    let half = "0+4:2 2+4:2 | 1+4:2 3+4:2 | 0+4:2 2+4:2 | 1+4:2 1+4:2 ";
    let end = "0+4:2 2+4:2 | 1+4:2 3+4:2 | 0+4:2 2+4:2 | 1+4:2 0+4:2 ";
    let third = "1+4:2 0+4:2 | 1+4:2 2+4:2 | 1+4:2 2+4:2 | 0+4 1+4 1+4:2 ";
    sheet("Ode to Joy", "Ludwig van Beethoven", 112.0, 4, 2, vec![layer("Flute", 1.0, top), layer("Piano", 0.6, line(&format!("{half}{end}{third}{end}"), 0, 0))])
}

/// Sung as a round: every voice begins two bars after the one before.
fn jacques() -> Sheet {
    let tune = "7 8 9 7 | 7 8 9 7 | 9 10 11:2 | 9 10 11:2 | 11:.5 12:.5 11:.5 10:.5 9 7 | 11:.5 12:.5 11:.5 10:.5 9 7 | 7 4 7:2 | 7 4 7:2";
    let voice = |instrument: &str, bars: u32, volume: f32| layer(instrument, volume, line(tune, bars * 4 * BEAT, 0));
    sheet("Frère Jacques", "Traditional", 116.0, 4, 5, vec![voice("Piano", 0, 1.0), voice("Harp", 2, 0.9), voice("Glock", 4, 0.6), voice("Contrabass", 6, 0.9)])
}

fn lullaby() -> Sheet {
    let tune = ". . 2:.5 2:.5 | 4:1.5 2:.5 2 | 4:2 2:.5 4:.5 | 7 6:1.5 5:.5 | 5 4 1:.5 2:.5 | 3 1 1:.5 2:.5 | 3:2 1:.5 3:.5 | 6:.5 5:.5 4 6 | 7:2 0:.5 0:.5 \
        | 7:2 5:.5 3:.5 | 4:2 2:.5 0:.5 | 3 4 5 | 4:2 0:.5 0:.5 | 7:2 5:.5 3:.5 | 4:2 2:.5 0:.5 | 3 2 1 | 0:3";
    let low = ". . . | 0 4 4 | 0 4 4 | 0 4 4 | 0 4 4 | 1 4 4 | 1 4 4 | 1 4 4 | 0 4 4 | 3 5 5 | 0 4 4 | 1 4 4 | 0 4 4 | 3 5 5 | 0 4 4 | 1 4 4 | 0+4:3";
    sheet("Lullaby", "Johannes Brahms", 84.0, 3, 5, vec![layer("Ocarina", 1.0, line(tune, 0, 0)), layer("Harp", 0.7, line(low, 0, 0))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_fills_its_bars() {
        for s in all() {
            let mut same = s.clone();
            same.settle();
            assert_eq!(same, s);
            assert!(s.layers.len() >= 2 && s.count() > 40, "{}", s.name);
            for l in &s.layers {
                assert!(l.end().is_multiple_of(s.bar()), "{} {}", s.name, l.instrument);
                // Single voices do not overlap themselves.
                assert!(l.notes.windows(2).all(|w| w[0].start == w[1].start || w[0].end() <= w[1].start));
            }
            let first = &s.layers[0];
            let second = &s.layers[1];
            assert!(s.name.starts_with("Fr") || first.end() == second.end(), "{}", s.name);
        }
    }
}
