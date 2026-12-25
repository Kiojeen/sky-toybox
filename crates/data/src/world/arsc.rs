//! The game's words in its Android version: the `string` entries of `resources.arsc`, Android's
//! compiled table of everything an app says. The keys are those of the PC game's
//! `Localizable.strings`.

use crate::bytes::u32_at;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashMap};

const POOL: u16 = 0x0001;
const TABLE: u16 = 0x0002;
const PACKAGE: u16 = 0x0200;
const TYPE: u16 = 0x0201;
/// Libraries in the app bring a few lines in many languages the game does not speak.
const FEWEST: usize = 1000;

fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    let s = at.checked_add(2).and_then(|end| b.get(at..end)).context("unexpected end of the string table")?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

/// The chunks in `b` from `at` on: kind, size of the header, the chunk itself.
fn chunks(b: &[u8], mut at: usize) -> impl Iterator<Item = (u16, usize, &[u8])> {
    std::iter::from_fn(move || {
        let (kind, head, size) = (u16_at(b, at).ok()?, u16_at(b, at + 2).ok()? as usize, u32_at(b, at + 4).ok()? as usize);
        let chunk = b.get(at..at.checked_add(size)?)?;
        if head < 8 || head > size {
            return None;
        }
        at += size;
        Some((kind, head, chunk))
    })
}

/// A list of texts that entries refer to by number.
struct Pool<'a> {
    chunk: &'a [u8],
    count: usize,
    start: usize,
    utf8: bool,
}

impl<'a> Pool<'a> {
    fn new(chunk: &'a [u8]) -> Result<Self> {
        Ok(Pool {
            chunk,
            count: u32_at(chunk, 8)? as usize,
            start: u32_at(chunk, 20)? as usize,
            utf8: u32_at(chunk, 16)? & 0x100 != 0,
        })
    }

    fn get(&self, i: u32) -> Option<String> {
        let i = i as usize;
        if i >= self.count {
            return None;
        }
        let mut at = self.start.checked_add(u32_at(self.chunk, 28 + i * 4).ok()? as usize)?;
        if self.utf8 {
            // Two lengths, in UTF-16 units and in bytes; a set top bit means one more byte.
            let mut length = || {
                let a = *self.chunk.get(at)? as usize;
                at += 1;
                if a & 0x80 == 0 {
                    return Some(a);
                }
                at += 1;
                Some((a & 0x7f) << 8 | *self.chunk.get(at - 1)? as usize)
            };
            length()?;
            let n = length()?;
            return Some(text(self.chunk.get(at..at.checked_add(n)?)?));
        }
        let mut n = u16_at(self.chunk, at).ok()? as usize;
        at += 2;
        if n & 0x8000 != 0 {
            n = (n & 0x7fff) << 16 | u16_at(self.chunk, at).ok()? as usize;
            at += 2;
        }
        let units: Vec<u16> = self.chunk.get(at..at.checked_add(n * 2)?)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

/// Android's tools write what lies beyond U+FFFF, such as emoji, as two halves of three bytes each.
fn text(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.into();
    }
    let half = |b: &[u8], of: std::ops::Range<u8>| {
        (b.len() >= 3 && b[0] == 0xed && of.contains(&b[1]) && b[2] & 0xc0 == 0x80).then(|| (b[1] as u32 & 0xf) << 6 | b[2] as u32 & 0x3f)
    };
    let (mut out, mut from, mut at) = (Vec::with_capacity(bytes.len()), 0, 0);
    while at < bytes.len() {
        let pair = half(&bytes[at..], 0xa0..0xb0).zip(bytes.get(at + 3..).and_then(|b| half(b, 0xb0..0xc0)));
        if let Some(c) = pair.and_then(|(high, low)| char::from_u32(0x10000 + (high << 10 | low))) {
            out.extend(&bytes[from..at]);
            out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
            at += 6;
            from = at;
        } else {
            at += 1;
        }
    }
    out.extend(&bytes[from..]);
    String::from_utf8_lossy(&out).into_owned()
}

/// The game's folder name for the language of a type chunk's configuration. `None` for one that
/// also asks for something else, such as a size of screen.
fn language(config: &[u8]) -> Option<String> {
    let size = u32_at(config, 0).ok()? as usize;
    let c = config.get(..size)?;
    let two = |at: usize| -> Option<String> {
        let s = c.get(at..at + 2)?;
        (s[0] != 0 && s[0] & 0x80 == 0).then(|| s.iter().map(|&b| b as char).collect())
    };
    let Some(lang) = two(8) else { return c.iter().skip(4).all(|&b| b == 0).then(|| super::strings::ENGLISH.into()) };
    let country = two(10);
    let script = c.get(36..40).filter(|s| s[0] != 0).map(|s| String::from_utf8_lossy(s).into_owned());
    Some(match (lang.as_str(), country.as_deref(), script.as_deref()) {
        ("zh", _, Some("Hant")) | ("zh", Some("TW" | "HK" | "MO"), None) => "zh-Hant".into(),
        ("zh", ..) => "zh-Hans".into(),
        // Android goes by the old code for Indonesian.
        ("in", ..) => "id".into(),
        (_, None, _) => lang,
        (_, Some(country), _) => format!("{lang}-{country}"),
    })
}

/// Every language's `string` entries, by the names of the game's language folders.
pub fn read(b: &[u8]) -> Result<BTreeMap<String, HashMap<String, String>>> {
    if u16_at(b, 0)? != TABLE {
        bail!("not an Android resource table");
    }
    let inside: Vec<_> = chunks(b, u16_at(b, 2)? as usize).collect();
    let (.., pool) = inside.iter().find(|c| c.0 == POOL).context("the resource table has no texts")?;
    let texts = Pool::new(pool)?;
    let mut out: BTreeMap<String, HashMap<String, String>> = BTreeMap::new();
    for (_, head, package) in inside.iter().filter(|c| c.0 == PACKAGE) {
        let pool = |at: usize| -> Result<Pool> { Pool::new(package.get(u32_at(package, at)? as usize..).context("a list of names is missing")?) };
        let (types, keys) = (pool(268)?, pool(276)?);
        let Some(string) = (0..types.count as u32).find(|&i| types.get(i).as_deref() == Some("string")) else { continue };
        for (_, head, t) in chunks(package, *head).filter(|c| c.0 == TYPE && c.2.get(8).is_some_and(|&id| id as u32 == string + 1)) {
            let Some(language) = t.get(20..head).and_then(language) else { continue };
            let table = out.entry(language).or_default();
            entries(t, head, |key, value| {
                if let (Some(k), Some(v)) = (keys.get(key), texts.get(value)) {
                    table.insert(k, v);
                }
            });
        }
    }
    out.retain(|_, t| t.len() >= FEWEST);
    Ok(out)
}

/// Calls `each` with the key and text of every plain text in a type chunk. Damaged ones are left out.
fn entries(t: &[u8], head: usize, mut each: impl FnMut(u32, u32)) {
    let (Ok(count), Ok(start)) = (u32_at(t, 12), u32_at(t, 16)) else { return };
    let (sparse, short) = (t[9] & 1 != 0, t[9] & 2 != 0);
    for i in 0..count as usize {
        let offset = if sparse {
            // A pair of the entry's number and its offset.
            u16_at(t, head + i * 4 + 2).map(|o| o as usize * 4)
        } else if short {
            u16_at(t, head + i * 2).map(|o| if o == u16::MAX { usize::MAX } else { o as usize * 4 })
        } else {
            u32_at(t, head + i * 4).map(|o| if o == u32::MAX { usize::MAX } else { o as usize })
        };
        let Ok(offset) = offset else { return };
        let Some(at) = offset.checked_add(start as usize) else { continue };
        let Ok(flags) = u16_at(t, at.saturating_add(2)) else { continue };
        let read = || -> Result<Option<(u32, u32)>> {
            if flags & 8 != 0 {
                // The short form: the kind of value is in the flags.
                return Ok((flags >> 8 == 3).then_some((u16_at(t, at)? as u32, u32_at(t, at + 4)?)));
            }
            let size = u16_at(t, at)? as usize;
            let value = at + size;
            let text = flags & 1 == 0 && t.get(value + 3) == Some(&3);
            Ok(if text { Some((u32_at(t, at + 4)?, u32_at(t, value + 4)?)) } else { None })
        };
        if let Ok(Some((key, value))) = read() {
            each(key, value);
        }
    }
}

/// `table` as the PC game's `Localizable.strings`.
pub fn as_strings_file(table: &HashMap<String, String>) -> String {
    let mut keys: Vec<_> = table.keys().collect();
    keys.sort();
    let quoted = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "").replace('\t', "\\t");
    keys.into_iter().map(|k| format!("\"{}\" = \"{}\";\n", quoted(k), quoted(&table[k]))).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn chunk(kind: u16, head: &[u8], body: &[u8]) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend(kind.to_le_bytes());
        c.extend((8 + head.len() as u16).to_le_bytes());
        c.extend((8 + head.len() as u32 + body.len() as u32).to_le_bytes());
        c.extend(head);
        c.extend(body);
        c
    }

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn pool(texts: &[String], utf8: bool) -> Vec<u8> {
        let (mut at, mut data) = (Vec::new(), Vec::new());
        for t in texts {
            at.push(data.len() as u32);
            let units: Vec<u16> = t.encode_utf16().collect();
            if utf8 {
                for n in [units.len(), t.len()] {
                    if n > 127 {
                        data.push((n >> 8) as u8 | 0x80);
                    }
                    data.push(n as u8);
                }
                data.extend(t.as_bytes());
                data.push(0);
            } else {
                data.extend((units.len() as u16).to_le_bytes());
                data.extend(units.iter().flat_map(|u| u.to_le_bytes()));
                data.extend([0, 0]);
            }
        }
        let head = words(&[texts.len() as u32, 0, if utf8 { 0x100 } else { 0 }, 28 + 4 * texts.len() as u32, 0]);
        chunk(POOL, &head, &[words(&at), data].concat())
    }

    /// A table with `n` texts in each language: `text_7` is "7 <language>\n…".
    pub(crate) fn table(languages: &[&[u8; 4]], n: u32) -> Vec<u8> {
        let mut texts = Vec::new();
        let types = pool(&["attr".into(), "string".into()], false);
        let keys = pool(&(0..n).map(|i| format!("text_{i}")).collect::<Vec<_>>(), true);
        let mut head = words(&[127]);
        head.extend([0; 256]);
        head.extend(words(&[288, 0, 288 + types.len() as u32, 0, 0]));
        let mut body = [types, keys].concat();
        for l in languages {
            let mut config = words(&[64]);
            config.resize(64, 0);
            config[8..12].copy_from_slice(*l);
            let name = String::from_utf8_lossy(&l[..2]).replace('\0', "-");
            let mut entries = Vec::new();
            for i in 0..n {
                entries.extend([8, 0, 0, 0]);
                entries.extend(words(&[i]));
                entries.extend([8, 0, 0, 3]);
                entries.extend(words(&[texts.len() as u32]));
                texts.push(format!("{i} {name}\n\"é\" {}", "x".repeat(i as usize % 200)));
            }
            let head = [words(&[2, n, 8 + 12 + 64 + 4 * n]), config].concat();
            let at: Vec<u32> = (0..n).map(|i| i * 16).collect();
            body.extend(chunk(TYPE, &head, &[words(&at), entries].concat()));
        }
        chunk(TABLE, &words(&[1]), &[pool(&texts, true), chunk(PACKAGE, &head, &body)].concat())
    }

    #[test]
    fn every_language_of_the_game_and_no_other() {
        let t = read(&table(&[b"\0\0\0\0", b"de\0\0", b"in\0\0", b"zhTW", b"zhCN"], 1200)).unwrap();
        assert_eq!(t.keys().collect::<Vec<_>>(), ["Base", "de", "id", "zh-Hans", "zh-Hant"]);
        assert!(t["de"]["text_150"].starts_with("150 de\n\"é\" xxx"));
        let back = super::super::strings::parse_table(&as_strings_file(&t["de"]));
        assert_eq!(back, t["de"], "written and read as the PC's file");
        assert!(read(&table(&[b"de\0\0"], 20)).unwrap().is_empty(), "a library's few lines");
    }

    #[test]
    fn emoji_in_two_halves_become_one() {
        assert_eq!(text(b"a\xed\xa0\xbd\xed\xba\xab\xc3\xa9"), "a\u{1f6ab}\u{e9}");
        assert_eq!(text(b"\xed\xa0\xbdb"), "\u{fffd}\u{fffd}\u{fffd}b");
    }

    #[test]
    fn damaged_tables_never_panic() {
        let good = table(&[b"de\0\0"], 12);
        for n in 0..good.len() {
            let _ = read(&good[..n]);
            let mut bad = good.clone();
            bad[n] ^= 0xff;
            let _ = read(&bad);
        }
    }
}
