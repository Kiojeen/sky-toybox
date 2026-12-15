//! Sheets as text: `A1` is the first key of the first row, `C5` the last of the third.
//!
//! Notes written together, such as `A1B2`, are struck together. A space or a new line goes on by
//! a beat, `-` by half of one, and a `.` is a beat of rest. Players write the rhythm by ear, so
//! this is a start to work from, and [`Opened::remarks`] says so.

use anyhow::{Result, bail};

use super::{Opened, notes};
use crate::pad::{KEYS, Pad};
use crate::sheet::{BEAT, Layer, Note, Sheet};

/// `A1` to `C5` at the start of the text, as a key.
fn key(s: &[char]) -> Option<u8> {
    let row = s.first()?.to_ascii_uppercase();
    let column = s.get(1)?.to_digit(10)?;
    (('A'..='C').contains(&row) && (1..=5).contains(&column)).then(|| ((row as u32 - 'A' as u32) * 5 + column - 1) as u8)
}

/// Notes of a word, when it is made of nothing else.
fn chord(word: &str) -> Option<Vec<u8>> {
    let c: Vec<char> = word.chars().filter(|c| !matches!(c, '(' | ')' | '[' | ']' | ',')).collect();
    (!c.is_empty() && c.len().is_multiple_of(2)).then(|| c.as_chunks::<2>().0.iter().map(|p| key(p)).collect()).flatten()
}

/// Whether the words of a line are notes: at least half of those that are not rests.
fn is_notes(line: &str) -> bool {
    let words = || line.split_whitespace().filter(|w| w.chars().any(|c| c != '.' && c != '-')).take(2_000);
    let good = words().filter(|w| w.split('-').any(|p| chord(p).is_some())).count();
    good > 0 && good * 2 >= words().count()
}

/// Whether there is a line of notes near the start.
pub fn looks_like(text: &str) -> bool {
    text.lines().take(200).any(is_notes)
}

pub fn read(text: &str, name: &str) -> Result<Opened> {
    let mut list = Vec::new();
    let (mut at, mut skipped) = (0u32, 0usize);
    for line in text.lines() {
        // A line of lyrics or a title.
        if !is_notes(line) && line.chars().any(char::is_alphanumeric) {
            skipped += 1;
            continue;
        }
        for word in line.split_whitespace() {
            let parts: Vec<&str> = word.split('-').filter(|p| !p.is_empty()).collect();
            let step = if parts.len() > 1 { BEAT / 2 } else { BEAT };
            for part in parts {
                let keys = chord(part).unwrap_or_default();
                list.extend(keys.iter().map(|k| Note::new(at, *k, step)));
                let rests = part.chars().filter(|c| *c == '.').count() as u32;
                at = at.saturating_add(step * rests.max(1)).min(crate::sheet::LONGEST);
            }
        }
    }
    if list.is_empty() {
        bail!("There are no notes in this text. Notes are written A1 to C5");
    }
    let mut remarks = vec!["Note text has no rhythm: every note got a beat, or half a beat where they are joined by \"-\". Set the tempo and move notes where they belong.".to_owned()];
    if skipped > 0 {
        remarks.push(format!("Passed over {skipped} lines of words."));
    }
    let sheet = Sheet { name: name.to_owned(), layers: vec![Layer { notes: list, ..Layer::default() }], ..Sheet::default() };
    Ok(Opened { sheet, kind: "Note text", remarks })
}

/// The heard layers as text, a bar to a line.
pub fn write(sheet: &Sheet, keys: impl Fn(&str) -> Pad) -> (String, Vec<String>) {
    let mut all: Vec<(u32, u8)> = Vec::new();
    let mut other = 0;
    for (i, l) in sheet.layers.iter().enumerate().filter(|(i, _)| sheet.heard(*i)) {
        if keys(&l.instrument).keys() == KEYS {
            all.extend(l.notes.iter().map(|n| (n.start, n.key)));
        } else {
            other += sheet.layers[i].notes.len();
        }
    }
    all.sort_unstable();
    all.dedup();
    let mut steps: Vec<(u32, String)> = Vec::new();
    for (t, k) in all {
        let label = Pad::Fifteen.label(usize::from(k));
        match steps.last_mut() {
            Some((s, text)) if *s == t => *text += &label,
            _ => steps.push((t, label)),
        }
    }
    let mut out = format!("{}\n", sheet.name);
    let bar = sheet.bar();
    let mut line = u32::MAX;
    for (i, (t, chord)) in steps.iter().enumerate() {
        if t / bar != line {
            line = t / bar;
            out.push('\n');
        }
        out += chord;
        let gap = steps.get(i + 1).map(|(next, _)| next - t);
        let same_line = steps.get(i + 1).is_some_and(|(next, _)| next / bar == line);
        match gap {
            Some(g) if same_line && g <= BEAT / 2 => out.push('-'),
            Some(g) => {
                for _ in 1..(g / BEAT).min(8) {
                    out += " .";
                }
                out += if same_line { " " } else { "" };
            }
            None => {}
        }
    }
    out.push('\n');
    let mut remarks = vec!["Text has the keys and a rough rhythm: \"-\" joins quick notes and \".\" is a beat of rest.".to_owned()];
    if other > 0 {
        remarks.push(format!("Left out {} of drums and bells, which have other keys.", notes(other)));
    }
    (out, remarks)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{open_one, refused};
    use super::*;

    #[test]
    fn text_becomes_a_sheet() {
        let o = open_one("My song\nby me\n\nA1 a1B1 C5 . B3\nla la la\nA1-A2-A3  (B1C1)\n");
        let at: Vec<(u32, u8)> = o.sheet.layers[0].notes.iter().map(|n| (n.start / 480, n.key)).collect();
        assert_eq!(at, [(0, 0), (2, 0), (2, 5), (4, 14), (8, 7), (10, 0), (11, 1), (12, 2), (13, 5), (13, 10)]);
        assert_eq!(o.remarks.len(), 2);
        assert_eq!(o.sheet.name, "file");
    }

    #[test]
    fn words_are_not_notes() {
        assert!(refused(b"A note about C5 and why I like it very much indeed").contains("not a sheet"));
        assert!(!looks_like("D1 E2") && !looks_like("A6 B0") && looks_like("a1"));
    }

    #[test]
    fn written_and_read_again() {
        let mut s = Sheet { name: "Text".into(), ..Sheet::default() };
        s.layers[0].notes = [(0, 0), (0, 4), (480, 2), (960, 7), (3_840, 14), (5_760, 1)].map(|(t, k)| Note::new(t, k, 240)).to_vec();
        s.layers.push(Layer { notes: vec![Note::new(0, 1, 1)], ..Layer::of("Percussion") });
        let pad = |i: &str| if i == "Percussion" { Pad::Eight } else { Pad::Fifteen };
        let (text, remarks) = write(&s, pad);
        assert_eq!(text, "Text\n\nA1A5-A3-B3 . .\nC5 . A2\n");
        assert!(remarks[1].contains("1 note "));
        assert_eq!(open_one(&text).sheet.count(), 6);
    }
}
