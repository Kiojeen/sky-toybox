//! Notes as short text, for an agent to write a melody in one line and read a sheet back.
//!
//! A word is one or more keys that sound together, `A1` or `A1+C3`, then `:` and how many beats
//! it lasts (one if left out), then `!` and how loud (100 if left out): `B2:0.5!70`. The next
//! word begins where the last one ended. `.` is a rest, `@4` moves to the start of bar 4 and
//! `@4:2.5` to beat 2.5 of it, and `|` only helps reading. Keys are the pad's own names, `A1` at
//! the top left to `C5` at the bottom right; `=C4` or `=F#4` is the key that sounds that pitch,
//! for instruments that have pitches, and `#7` is the key counted from 0.

use anyhow::{Context as _, Result, bail, ensure};
use music::pad::note_name;
use music::Pad;
use music::sheet::{BEAT, FULL, LONGEST, MOST_NOTES, Note};

/// Longest text that is read as notes.
const LONGEST_TEXT: usize = 2 << 20;

/// The keys of one layer's instrument, and what they sound in the sheet's key.
#[derive(Clone, Debug)]
pub struct Board {
    pub pad: Pad,
    /// MIDI note of each key, for instruments that have pitches.
    pub notes: Option<Vec<i32>>,
}

impl Board {
    pub fn keys(&self) -> usize {
        self.pad.keys()
    }

    /// `A1` to `C5`, as many as the pad has.
    pub fn range(&self) -> String {
        format!("{} to {}", self.pad.label(0), self.pad.label(self.keys() - 1))
    }

    /// A key by its pad name (`B3`), its number (`#7`) or its pitch (`=C4`).
    pub fn key(&self, word: &str) -> Result<u8> {
        let w = word.trim();
        if let Some(n) = w.strip_prefix('#') {
            let k: usize = n.parse().with_context(|| format!("{w} is not a key number like #7"))?;
            ensure!(k < self.keys(), "this pad has keys #0 to #{}", self.keys() - 1);
            return Ok(k as u8);
        }
        if let Some(p) = w.strip_prefix('=') {
            return self.pitch(p);
        }
        let mut c = w.chars();
        if let (Some(row), Some(col), None) = (c.next(), c.next(), c.next())
            && let (r @ 0..=2, Some(n @ 1..=5)) = ((row.to_ascii_uppercase() as i32) - 'A' as i32, col.to_digit(10))
        {
            let (r, n) = (r as usize, n as usize);
            ensure!(r < self.pad.rows() && n <= self.pad.columns(), "there is no key {w}; this pad has {}", self.range());
            return Ok((r * self.pad.columns() + n - 1) as u8);
        }
        bail!("{w} is not a key; use a pad name such as A1 ({}), =C4 for a pitch, or #7 for a key number", self.range())
    }

    /// The key that sounds a pitch given as a name such as `F#4`, or as a MIDI note.
    pub fn pitch(&self, name: &str) -> Result<u8> {
        let midi = pitch_number(name).with_context(|| format!("{name} is not a pitch like C4, F#3 or Bb5"))?;
        self.pitch_midi(midi, name)
    }

    pub fn pitch_midi(&self, midi: i32, said: &str) -> Result<u8> {
        let notes = self.notes.as_ref().context("this instrument has no pitches; name its keys, such as A1")?;
        match notes.iter().position(|n| *n == midi) {
            Some(k) => Ok(k as u8),
            None => {
                let (lo, hi) = (notes.iter().min().copied().unwrap_or(0), notes.iter().max().copied().unwrap_or(0));
                let list: Vec<String> = notes.iter().map(|n| note_name(*n)).collect();
                bail!("no key of this instrument sounds {said} in the sheet's key; it sounds {} to {}: {}", note_name(lo), note_name(hi), list.join(" "))
            }
        }
    }

    /// `A1`, and its pitch where there is one: `A1 (C4)`.
    pub fn describe(&self, key: u8) -> String {
        let name = self.pad.label(usize::from(key));
        match self.notes.as_ref().and_then(|n| n.get(usize::from(key))) {
            Some(n) => format!("{name} ({})", note_name(*n)),
            None => name,
        }
    }
}

/// MIDI number of a note name: `C4` is 60, `F#4` and `Gb4` are 66.
pub fn pitch_number(name: &str) -> Option<i32> {
    let s = name.trim();
    if let Ok(n) = s.parse::<i32>() {
        return (0..=127).contains(&n).then_some(n);
    }
    let mut c = s.chars();
    let base = match c.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = c.as_str();
    let (shift, octave) = match rest.chars().next()? {
        '#' | '\u{266f}' => (1, &rest[rest.chars().next()?.len_utf8()..]),
        'b' | '\u{266d}' => (-1, &rest[rest.chars().next()?.len_utf8()..]),
        _ => (0, rest),
    };
    let octave: i32 = octave.parse().ok()?;
    let n = (octave + 1) * 12 + base + shift;
    ((-1..=9).contains(&octave) && (0..=127).contains(&n)).then_some(n)
}

/// Beats as ticks, rounded to the nearest. Thirds and sixths written with a few decimals land on
/// their ticks.
pub fn ticks(beats: f64) -> Result<u32> {
    ensure!(beats.is_finite() && beats >= 0.0 && beats * f64::from(BEAT) <= f64::from(LONGEST), "{beats} beats is not a time the sheet can hold");
    Ok((beats * f64::from(BEAT)).round() as u32)
}

/// Where bar `bar` (from 1) and beat `beat` (from 1) of it lie.
pub fn place(bar: f64, beat: f64, bar_ticks: u32) -> Result<u32> {
    ensure!(bar >= 1.0 && beat >= 1.0, "bars and beats count from 1");
    let t = (bar - 1.0) * f64::from(bar_ticks) + (beat - 1.0) * f64::from(BEAT);
    ensure!(t.is_finite() && t.round() <= f64::from(LONGEST), "bar {bar} is past the longest sheet");
    Ok(t.round() as u32)
}

/// Beats without trailing zeros: `1`, `0.5`, `0.3333`.
pub fn beats(ticks: u32) -> String {
    let b = f64::from(ticks) / f64::from(BEAT);
    let s = format!("{b:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Reads notes, the first word at tick `from`.
pub fn parse(text: &str, board: &Board, from: u32, bar_ticks: u32) -> Result<Vec<Note>> {
    ensure!(text.len() <= LONGEST_TEXT, "the notes are too long for one request; give them in parts");
    let mut at = from;
    let mut out = Vec::new();
    let text = text.replace('|', " ");
    for (n, word) in text.split_whitespace().enumerate() {
        let err = |e: anyhow::Error| e.context(format!("word {} (\"{word}\")", n + 1));
        if let Some(to) = word.strip_prefix('@') {
            let (bar, beat) = to.split_once(':').unwrap_or((to, "1"));
            let num = |s: &str| s.parse::<f64>().ok().with_context(|| format!("{word} is not a place like @4 or @4:2.5"));
            at = place(num(bar).map_err(err)?, num(beat).map_err(err)?, bar_ticks).map_err(err)?;
            continue;
        }
        let (rest, loud) = match word.split_once('!') {
            Some((r, l)) => (r, Some(l.parse::<u8>().ok().filter(|l| (1..=FULL).contains(l)).with_context(|| format!("loudness is from 1 to {FULL}")).map_err(err)?)),
            None => (word, None),
        };
        let (keys, len) = match rest.split_once(':') {
            Some((k, l)) => (k, ticks(l.parse().ok().with_context(|| format!("{l} is not a number of beats")).map_err(err)?).map_err(err)?),
            None => (rest, BEAT),
        };
        ensure!(len > 0, "a word has to last more than 0 beats (word {}, \"{word}\")", n + 1);
        if keys != "." {
            for k in keys.split('+') {
                let key = board.key(k).map_err(err)?;
                out.push(Note { loud: loud.unwrap_or(FULL), ..Note::new(at, key, len) });
            }
        }
        at = at.saturating_add(len);
        ensure!(at <= LONGEST, "the notes run past the longest sheet");
        ensure!(out.len() <= MOST_NOTES, "more than {MOST_NOTES} notes in one request");
    }
    Ok(out)
}

/// Writes notes that start in `from..to` (ticks) as lines, a bar to a line. `notes` are in order.
pub fn write(notes: &[Note], board: &Board, bar_ticks: u32, from: u32, to: u32) -> Vec<String> {
    let bar = bar_ticks.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line_bar = u32::MAX;
    let mut cursor = u32::MAX;
    let mut i = 0;
    let within: Vec<&Note> = notes.iter().filter(|n| n.start >= from && n.start < to).collect();
    while i < within.len() {
        // Keys that start together, last as long and are as loud sound as one word.
        let first = within[i];
        let mut j = i;
        while j < within.len() && (within[j].start, within[j].len, within[j].loud) == (first.start, first.len, first.loud) {
            j += 1;
        }
        let mut keys: Vec<u8> = within[i..j].iter().map(|n| n.key).collect();
        keys.sort_unstable();
        let mut word = keys.iter().map(|k| board.pad.label(usize::from(*k))).collect::<Vec<_>>().join("+");
        if first.len != BEAT {
            word.push_str(&format!(":{}", beats(first.len)));
        }
        if first.loud != FULL {
            word.push_str(&format!("!{}", first.loud));
        }
        let b = first.start / bar;
        let marker = if first.start.is_multiple_of(bar) { format!("@{}", b + 1) } else { format!("@{}:{}", b + 1, beats(first.start % bar + BEAT)) };
        if b != line_bar {
            line_bar = b;
            lines.push(format!("{marker} {word}"));
        } else if first.start != cursor {
            let last = lines.len() - 1;
            lines[last].push_str(&format!(" {marker} {word}"));
        } else {
            let last = lines.len() - 1;
            lines[last].push_str(&format!(" {word}"));
        }
        cursor = first.start.saturating_add(first.len);
        i = j;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        // The notes of the fifteen keys in C, from C4.
        Board { pad: Pad::Fifteen, notes: Some(music::pad::SCALE.iter().map(|s| 60 + i32::from(*s)).collect()) }
    }

    #[test]
    fn keys_go_by_name_number_and_pitch() {
        let b = board();
        assert_eq!([b.key("A1").unwrap(), b.key("c5").unwrap(), b.key("B3").unwrap(), b.key("#7").unwrap(), b.key("=C5").unwrap(), b.key("=G4").unwrap()], [0, 14, 7, 7, 7, 4]);
        assert!(b.key("=C#4").unwrap_err().to_string().contains("no key of this instrument sounds"));
        assert!(b.key("D1").unwrap_err().to_string().contains("not a key"));
        let drums = Board { pad: Pad::Eight, notes: None };
        assert_eq!(drums.key("B4").unwrap(), 7);
        assert!(drums.key("C1").unwrap_err().to_string().contains("A1 to B4"));
        assert!(drums.key("A5").unwrap_err().to_string().contains("there is no key A5"));
        assert!(drums.key("=C4").unwrap_err().to_string().contains("no pitches"));
        assert_eq!([pitch_number("C4"), pitch_number("Bb3"), pitch_number("f#4"), pitch_number("60"), pitch_number("H4"), pitch_number("C10")], [Some(60), Some(58), Some(66), Some(60), None, None]);
    }

    #[test]
    fn words_are_notes_in_a_row() {
        let b = board();
        let n = parse("A1 B1:0.5 | .:0.5 C1+C3:2!70 @3 A1 @3:2.5 A2", &b, 0, 4 * BEAT).unwrap();
        let got: Vec<(u32, u8, u32, u8)> = n.iter().map(|n| (n.start, n.key, n.len, n.loud)).collect();
        assert_eq!(got, [(0, 0, 960, 100), (960, 5, 480, 100), (1_920, 10, 1_920, 70), (1_920, 12, 1_920, 70), (7_680, 0, 960, 100), (9_120, 1, 960, 100)]);
    }

    #[test]
    fn wrong_words_say_which_and_why() {
        let b = board();
        for (text, why) in [("A1 Q9", "word 2"), ("A1:x", "not a number"), ("A1!0", "loudness"), ("A1:0", "more than 0"), ("@x", "not a place"), ("@0", "count from 1"), ("A1:1e9", "can hold")] {
            let e = format!("{:#}", parse(text, &b, 0, 3840).unwrap_err());
            assert!(e.contains(why), "{text}: {e}");
        }
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let b = board();
        let mut notes = vec![
            Note::new(0, 0, BEAT),
            Note::new(0, 4, BEAT),
            Note { loud: 60, ..Note::new(BEAT, 3, 320) },
            Note::new(BEAT + 320, 7, 2_000),
            Note::new(3 * BEAT + 480, 14, BEAT),
            Note::new(4 * BEAT, 2, 80),
            Note::new(9 * BEAT + 60, 1, 60),
            Note::new(4 * BEAT, 5, 160),
        ];
        notes.sort();
        let lines = write(&notes, &b, 4 * BEAT, 0, u32::MAX);
        assert_eq!(lines[0], "@1 A1+A5 A4:0.3333!60 B3:2.0833 @1:4.5 C5", "{lines:?}");
        assert_eq!(lines[1], "@2 A3:0.0833 @2 B1:0.1667");
        assert_eq!(lines[2], "@3:2.0625 A2:0.0625");
        let mut again = parse(&lines.join("\n"), &b, 0, 4 * BEAT).unwrap();
        again.sort();
        assert_eq!(again, notes, "{lines:?}");
        // A range, and nothing outside it.
        let some = write(&notes, &b, 4 * BEAT, 4 * BEAT, 8 * BEAT);
        assert!(some.len() == 1 && some[0].starts_with("@2 "), "{some:?}");
    }

    #[test]
    fn beats_and_places_are_exact_enough() {
        for t in [0, 1, 60, 80, 120, 160, 240, 320, 480, 640, 960, 1_440, 2_880, 12_345] {
            assert_eq!(ticks(beats(t).parse().unwrap()).unwrap(), t, "{t}");
        }
        assert_eq!(beats(320), "0.3333");
        assert_eq!(place(3.0, 2.5, 3_840).unwrap(), 2 * 3_840 + 1_440);
    }
}
