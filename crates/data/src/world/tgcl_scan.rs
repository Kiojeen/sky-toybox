//! A quick, selective pass over a `TGCL` container (`Objects.level.bin`).
//!
//! [`crate::game::tgcl`] decodes every field of every object into hash maps, which is right for
//! building one level. Collecting cameras, sounds and creatures from all 117 levels only needs a
//! few classes, so this reader steps over everything else without allocating.

use anyhow::{Result, bail};

const HEADER_LEN: usize = 44;
const NO_CLASS: u32 = u32::MAX;
/// The reference value for "none".
pub const NO_REF: u32 = u32::MAX;
const MAX_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val<'a> {
    /// Plain bytes: floats, integers, flags, matrices.
    Raw(&'a [u8]),
    Str(&'a str),
    /// Index of another object in the file.
    Ref(u32),
    /// Packed little-endian object indices.
    Refs(&'a [u8]),
    /// `count` records of one class, stored inline.
    Nested {
        class: usize,
        count: usize,
        start: usize,
    },
}

struct Member<'a> {
    kind: u32,
    name: &'a str,
    size: usize,
    aux: u32,
}

struct Class<'a> {
    name: &'a str,
    first: usize,
    count: usize,
    /// How to step over an object of this class, with neighbouring fixed-size fields merged.
    skip: Vec<Skip>,
}

enum Skip {
    Bytes(usize),
    Str,
    Refs,
    Nested(usize),
}

/// One object of a class the caller asked for.
#[derive(Clone, Copy, Debug)]
pub struct Record<'a> {
    /// Index in the file; what [`Val::Ref`] refers to.
    pub index: u32,
    pub class: &'a str,
    class_id: usize,
    start: usize,
}

pub struct Scan<'a> {
    data: &'a [u8],
    members: Vec<Member<'a>>,
    classes: Vec<Class<'a>>,
    /// Objects of the wanted classes, in file order.
    pub records: Vec<Record<'a>>,
}

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    match at.checked_add(4).and_then(|end| data.get(at..end)) {
        Some(b) => Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        None => bail!("unexpected end of TGCL data at {at}"),
    }
}

fn cstr_at(data: &[u8], at: usize) -> Result<&[u8]> {
    let rest = data.get(at..).unwrap_or_default();
    match rest.iter().position(|&b| b == 0) {
        Some(n) => Ok(&rest[..n]),
        None => bail!("unterminated string at {at}"),
    }
}

impl<'a> Scan<'a> {
    /// Walks the file and keeps the objects whose class `want` accepts.
    pub fn new(data: &'a [u8], want: impl Fn(&str) -> bool) -> Result<Self> {
        if data.len() < HEADER_LEN || &data[..4] != b"TGCL" {
            bail!("not a TGCL container");
        }
        let head = |at| u32_at(data, at).map(|v| v as usize);
        let (n_classes, n_members, n_objects) = (head(8)?, head(12)?, head(16)?);
        let (classes_off, members_off, strings_off, objects_off) = (head(24)?, head(28)?, head(32)?, head(36)?);
        if n_members > data.len() / 16 || n_classes > data.len() / 12 {
            bail!("TGCL tables larger than the file");
        }
        let text = |off: u32| -> &'a str {
            strings_off
                .checked_add(off as usize)
                .and_then(|at| cstr_at(data, at).ok())
                .and_then(|b| std::str::from_utf8(b).ok())
                .unwrap_or("")
        };
        let mut members = Vec::with_capacity(n_members);
        for i in 0..n_members {
            let p = members_off + 16 * i;
            members.push(Member {
                kind: u32_at(data, p)?,
                name: text(u32_at(data, p + 4)?),
                size: u32_at(data, p + 8)? as usize,
                aux: u32_at(data, p + 12)?,
            });
        }
        let mut classes = Vec::with_capacity(n_classes);
        for i in 0..n_classes {
            let p = classes_off + 12 * i;
            let (first, count) = (u32_at(data, p + 4)? as usize, u32_at(data, p + 8)? as usize);
            let Some(range) = first.checked_add(count).and_then(|end| members.get(first..end)) else {
                bail!("class {i} refers to members out of range");
            };
            classes.push(Class { name: text(u32_at(data, p)?), first, count, skip: skip_plan(range)? });
        }
        let wanted: Vec<bool> = classes.iter().map(|c| want(c.name)).collect();
        let mut scan = Scan { data, members, classes, records: Vec::new() };
        let mut pos = objects_off;
        for index in 0..n_objects {
            let class_id = u32_at(data, pos)? as usize;
            pos += 4;
            pos += cstr_at(data, pos)?.len() + 1;
            let Some(class) = scan.classes.get(class_id) else {
                bail!("object {index} has unknown class {class_id}");
            };
            if wanted[class_id] {
                scan.records.push(Record { index: index as u32, class: class.name, class_id, start: pos });
            }
            pos = scan.skip(class_id, pos, 0)?;
        }
        Ok(scan)
    }

    fn skip(&self, class_id: usize, mut pos: usize, depth: usize) -> Result<usize> {
        if depth > MAX_DEPTH {
            bail!("TGCL nesting too deep");
        }
        for step in &self.classes[class_id].skip {
            match step {
                Skip::Bytes(n) => pos = pos.saturating_add(*n),
                Skip::Str => pos += cstr_at(self.data, pos)?.len() + 1,
                Skip::Refs => pos = pos.saturating_add(4 + 4 * u32_at(self.data, pos)? as usize),
                Skip::Nested(sub) => {
                    let count = u32_at(self.data, pos)? as usize;
                    pos += 4;
                    if *sub >= self.classes.len() || count > self.data.len() {
                        bail!("bad array at {pos}");
                    }
                    for _ in 0..count {
                        pos = self.skip(*sub, pos, depth + 1)?;
                    }
                }
            }
            if pos > self.data.len() {
                bail!("unexpected end of TGCL data");
            }
        }
        Ok(pos)
    }

    /// Calls `f` with every field of `record`, in file order, until it returns `false`.
    pub fn each(&self, record: &Record<'a>, f: impl FnMut(&'a str, Val<'a>) -> bool) -> Result<()> {
        self.fields_at(record.class_id, record.start, f).map(|_| ())
    }

    /// Calls `f` with every field of every record in a [`Val::Nested`] array; the first argument
    /// counts the records.
    pub fn each_nested(&self, array: Val<'a>, mut f: impl FnMut(usize, &'a str, Val<'a>)) -> Result<()> {
        let Val::Nested { class, count, mut start } = array else {
            return Ok(());
        };
        for i in 0..count {
            start = self.fields_at(class, start, |name, v| {
                f(i, name, v);
                true
            })?;
        }
        Ok(())
    }

    fn fields_at(&self, class_id: usize, mut pos: usize, mut f: impl FnMut(&'a str, Val<'a>) -> bool) -> Result<usize> {
        let class = &self.classes[class_id];
        for m in &self.members[class.first..class.first + class.count] {
            let (value, end) = match m.kind {
                0 => {
                    let end = pos.saturating_add(fixed_size(m));
                    let Some(bytes) = self.data.get(pos..end) else {
                        bail!("unexpected end of TGCL data at {pos}");
                    };
                    (Val::Raw(bytes), end)
                }
                1 => {
                    let bytes = cstr_at(self.data, pos)?;
                    (Val::Str(std::str::from_utf8(bytes).unwrap_or("")), pos + bytes.len() + 1)
                }
                2 => (Val::Ref(u32_at(self.data, pos)?), pos + 4),
                _ => {
                    let count = u32_at(self.data, pos)? as usize;
                    let start = pos + 4;
                    if m.aux == NO_CLASS {
                        let end = start.saturating_add(count.saturating_mul(4));
                        let Some(bytes) = self.data.get(start..end) else {
                            bail!("reference list too long at {pos}");
                        };
                        (Val::Refs(bytes), end)
                    } else {
                        let class = m.aux as usize;
                        if class >= self.classes.len() || count > self.data.len() {
                            bail!("bad array at {pos}");
                        }
                        let mut end = start;
                        for _ in 0..count {
                            end = self.skip(class, end, 1)?;
                        }
                        (Val::Nested { class, count, start }, end)
                    }
                }
            };
            if !f(m.name, value) {
                return Ok(end);
            }
            pos = end;
        }
        Ok(pos)
    }

    /// The first field called `name`.
    pub fn get(&self, record: &Record<'a>, name: &str) -> Option<Val<'a>> {
        let mut found = None;
        let _ = self.each(record, |n, v| {
            if n == name {
                found = Some(v);
            }
            found.is_none()
        });
        found
    }

    /// The kept record a reference points to.
    pub fn record(&self, index: u32) -> Option<&Record<'a>> {
        self.records.binary_search_by_key(&index, |r| r.index).ok().map(|i| &self.records[i])
    }
}

fn fixed_size(m: &Member) -> usize {
    if m.size == 0 { 4 } else { m.size }
}

fn skip_plan(members: &[Member]) -> Result<Vec<Skip>> {
    let mut plan = Vec::new();
    for m in members {
        let fixed = match m.kind {
            0 => fixed_size(m),
            2 => 4,
            1 => {
                plan.push(Skip::Str);
                continue;
            }
            3 if m.aux == NO_CLASS => {
                plan.push(Skip::Refs);
                continue;
            }
            3 => {
                plan.push(Skip::Nested(m.aux as usize));
                continue;
            }
            other => bail!("unknown member kind {other} for {}", m.name),
        };
        match plan.last_mut() {
            Some(Skip::Bytes(n)) => *n = n.saturating_add(fixed),
            _ => plan.push(Skip::Bytes(fixed)),
        }
    }
    Ok(plan)
}

impl<'a> Val<'a> {
    pub fn str(self) -> Option<&'a str> {
        if let Val::Str(s) = self { Some(s) } else { None }
    }

    /// The object index, unless the reference is empty.
    pub fn target(self) -> Option<u32> {
        if let Val::Ref(r) = self { (r != NO_REF).then_some(r) } else { None }
    }

    /// Up to `N` finite floats from a raw field.
    pub fn floats<const N: usize>(self) -> Option<[f32; N]> {
        let Val::Raw(b) = self else { return None };
        let mut out = [0f32; N];
        for (i, v) in out.iter_mut().enumerate() {
            *v = f32::from_le_bytes(b.get(4 * i..4 * i + 4)?.try_into().ok()?);
            if !v.is_finite() {
                return None;
            }
        }
        Some(out)
    }

    pub fn f32(self) -> Option<f32> {
        self.floats::<1>().map(|v| v[0])
    }

    pub fn u32(self) -> Option<u32> {
        if let Val::Raw(b) = self { u32_at(b, 0).ok() } else { None }
    }

    /// A one-byte truth value.
    pub fn flag(self) -> Option<bool> {
        if let Val::Raw(b) = self { b.first().map(|&b| b != 0) } else { None }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Builds small containers for tests.
    #[derive(Default)]
    pub struct Builder {
        strings: Vec<u8>,
        members: Vec<[u32; 4]>,
        classes: Vec<[u32; 3]>,
        objects: Vec<u8>,
        count: u32,
    }

    impl Builder {
        fn text(&mut self, s: &str) -> u32 {
            let at = self.strings.len() as u32;
            self.strings.extend_from_slice(s.as_bytes());
            self.strings.push(0);
            at
        }

        /// `fields`: name, kind, size, class of nested records.
        pub fn class(&mut self, name: &str, fields: &[(&str, u32, u32, u32)]) -> u32 {
            let first = self.members.len() as u32;
            for (n, kind, size, aux) in fields {
                let n = self.text(n);
                self.members.push([*kind, n, *size, *aux]);
            }
            let name = self.text(name);
            self.classes.push([name, first, fields.len() as u32]);
            self.classes.len() as u32 - 1
        }

        pub fn object(&mut self, class: u32, name: &str, body: &[&[u8]]) -> u32 {
            self.objects.extend_from_slice(&class.to_le_bytes());
            self.objects.extend_from_slice(name.as_bytes());
            self.objects.push(0);
            for b in body {
                self.objects.extend_from_slice(b);
            }
            self.count += 1;
            self.count - 1
        }

        pub fn build(&self) -> Vec<u8> {
            let members_at = HEADER_LEN;
            let classes_at = members_at + 16 * self.members.len();
            let strings_at = classes_at + 12 * self.classes.len();
            let objects_at = strings_at + self.strings.len();
            let mut out = b"TGCL".to_vec();
            for v in [
                1,
                self.classes.len() as u32,
                self.members.len() as u32,
                self.count,
                0,
                classes_at as u32,
                members_at as u32,
                strings_at as u32,
                objects_at as u32,
                0,
            ] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            for v in self.members.iter().flatten().chain(self.classes.iter().flatten()) {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&self.strings);
            out.extend_from_slice(&self.objects);
            out
        }
    }

    fn sample() -> Vec<u8> {
        let mut b = Builder::default();
        let param = b.class("Param", &[("name", 1, 0, 0), ("value", 0, 4, 0)]);
        let mesh = b.class(
            "Mesh",
            &[("scale", 0, 4, 0), ("on", 0, 1, 0), ("title", 1, 0, 0), ("params", 3, 0, param), ("next", 2, 0, 0)],
        );
        let clump = b.class("Clump", &[("data", 3, 0, NO_CLASS)]);
        b.object(clump, "c", &[&2u32.to_le_bytes(), &1u32.to_le_bytes(), &2u32.to_le_bytes()]);
        for (title, next) in [("first\0", 2u32), ("second\0", NO_REF)] {
            b.object(
                mesh,
                "m",
                &[
                    &1.5f32.to_le_bytes(),
                    &[1],
                    title.as_bytes(),
                    &2u32.to_le_bytes(),
                    b"a\0",
                    &2f32.to_le_bytes(),
                    b"b\0",
                    &3f32.to_le_bytes(),
                    &next.to_le_bytes(),
                ],
            );
        }
        b.build()
    }

    #[test]
    fn keeps_wanted_objects_and_reads_their_fields() {
        let data = sample();
        let scan = Scan::new(&data, |c| c == "Mesh").unwrap();
        assert_eq!(scan.records.len(), 2);
        let first = scan.records[0];
        assert_eq!((first.index, first.class), (1, "Mesh"));
        assert_eq!(scan.get(&first, "title").and_then(Val::str), Some("first"));
        assert_eq!(scan.get(&first, "scale").and_then(Val::f32), Some(1.5));
        let next = scan.get(&first, "next").and_then(Val::target).unwrap();
        assert_eq!(scan.get(scan.record(next).unwrap(), "title").and_then(Val::str), Some("second"));
        assert_eq!(scan.get(&scan.records[1], "next").and_then(Val::target), None);
        let mut seen = Vec::new();
        scan.each_nested(scan.get(&first, "params").unwrap(), |i, n, v| seen.push((i, n, v.f32()))).unwrap();
        assert_eq!(seen[1], (0, "value", Some(2.0)));
        assert_eq!(seen[3], (1, "value", Some(3.0)));
        assert!(scan.get(&first, "missing").is_none());
    }

    #[test]
    fn agrees_with_the_full_parser() {
        let data = sample();
        let all = crate::game::tgcl::parse(&data).unwrap();
        let scan = Scan::new(&data, |_| true).unwrap();
        assert_eq!(scan.records.len(), all.len());
        assert!(scan.records.iter().zip(&all).all(|(a, b)| a.class == b.class));
    }

    #[test]
    fn damaged_files_are_errors() {
        let data = sample();
        assert!(Scan::new(b"", |_| true).is_err());
        assert!(Scan::new(b"NOPE", |_| true).is_err());
        for cut in 0..data.len() {
            assert!(Scan::new(&data[..cut], |_| true).is_err(), "cut at {cut}");
        }
        // Any single damaged byte may change the result but must not panic.
        for i in 4..data.len() {
            let mut bad = data.clone();
            bad[i] ^= 0xff;
            if let Ok(scan) = Scan::new(&bad, |_| true) {
                for r in &scan.records {
                    let _ = scan.each(r, |_, _| true);
                }
            }
        }
    }
}
