//! Generic reader for Sky's `TGCL` object containers (`Objects.level.bin`).
//!
//! A TGCL file is a reflection dump: a class table, a member-variable table,
//! a string pool and a flat list of objects. Every object is decoded into a
//! name -> [`Value`] map so higher layers can pick out exactly the fields they
//! need without hard-coding byte offsets. All reads are bounds-checked; a
//! malformed file yields an error, never a panic.

use anyhow::{Result, bail};
use glam::{Mat4, Vec4};
use std::collections::HashMap;

const MAGIC: &[u8; 4] = b"TGCL";
const HEADER_LEN: usize = 44;
const NO_CLASS: u32 = u32::MAX;
/// Guards against pathological nesting in corrupt files.
const MAX_DEPTH: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Fixed-size plain data (floats, ints, bools, matrices).
    Raw(Vec<u8>),
    Str(String),
    Ref(u32),
    Refs(Vec<u32>),
    Array(Vec<Fields>),
}

pub type Fields = HashMap<String, Value>;

#[derive(Clone, Debug)]
pub struct Object {
    pub class: String,
    pub fields: Fields,
}

#[derive(Clone, Debug)]
struct MemberVar {
    kind: u32,
    name: String,
    size: usize,
    aux: u32,
}

#[derive(Clone, Debug)]
struct Class {
    name: String,
    first: usize,
    count: usize,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len());
        let Some(end) = end else {
            bail!("unexpected end of TGCL data at {}", self.pos);
        };
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn cstr(&mut self) -> Result<String> {
        let rest = &self.data[self.pos.min(self.data.len())..];
        let Some(len) = rest.iter().position(|&b| b == 0) else {
            bail!("unterminated string at {}", self.pos);
        };
        let s = String::from_utf8_lossy(&rest[..len]).into_owned();
        self.pos += len + 1;
        Ok(s)
    }
}

fn le_u32(data: &[u8], off: usize) -> Result<u32> {
    match data.get(off..off + 4) {
        Some(b) => Ok(u32::from_le_bytes(b.try_into()?)),
        None => bail!("TGCL table entry out of bounds at {off}"),
    }
}

fn pool_string(data: &[u8], pool: usize, off: usize) -> String {
    let Some(start) = pool.checked_add(off).filter(|&s| s < data.len()) else {
        return String::new();
    };
    let rest = &data[start..];
    let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
    String::from_utf8_lossy(&rest[..end]).into_owned()
}

pub fn parse(data: &[u8]) -> Result<Vec<Object>> {
    if data.len() < HEADER_LEN || &data[0..4] != MAGIC {
        bail!("not a TGCL container");
    }
    let num_classes = le_u32(data, 8)? as usize;
    let num_members = le_u32(data, 12)? as usize;
    let num_objects = le_u32(data, 16)? as usize;
    let classes_off = le_u32(data, 24)? as usize;
    let members_off = le_u32(data, 28)? as usize;
    let strings_off = le_u32(data, 32)? as usize;
    let objects_off = le_u32(data, 36)? as usize;

    // Table sizes come from the file; cap them by what the file can hold.
    if num_members > data.len() / 16 || num_classes > data.len() / 12 {
        bail!("TGCL tables larger than the file");
    }

    let mut members = Vec::with_capacity(num_members);
    for i in 0..num_members {
        let p = members_off + 16 * i;
        members.push(MemberVar {
            kind: le_u32(data, p)?,
            name: pool_string(data, strings_off, le_u32(data, p + 4)? as usize),
            size: le_u32(data, p + 8)? as usize,
            aux: le_u32(data, p + 12)?,
        });
    }

    let mut classes = Vec::with_capacity(num_classes);
    for i in 0..num_classes {
        let p = classes_off + 12 * i;
        let first = le_u32(data, p + 4)? as usize;
        let count = le_u32(data, p + 8)? as usize;
        if first.saturating_add(count) > members.len() {
            bail!("class {i} references members out of range");
        }
        classes.push(Class {
            name: pool_string(data, strings_off, le_u32(data, p)? as usize),
            first,
            count,
        });
    }

    let mut r = Reader { data, pos: objects_off };
    let mut out = Vec::with_capacity(num_objects.min(data.len() / 8));
    for _ in 0..num_objects {
        let class_idx = r.u32()? as usize;
        let name = r.cstr()?;
        let Some(class) = classes.get(class_idx) else {
            bail!("object {name} has unknown class {class_idx}");
        };
        let fields = read_fields(&mut r, &classes, &members, class, 0)?;
        out.push(Object {
            class: class.name.clone(),
            fields,
        });
    }
    Ok(out)
}

fn read_fields(
    r: &mut Reader,
    classes: &[Class],
    members: &[MemberVar],
    class: &Class,
    depth: usize,
) -> Result<Fields> {
    if depth > MAX_DEPTH {
        bail!("TGCL nesting too deep");
    }
    let mut fields = HashMap::with_capacity(class.count);
    for mv in &members[class.first..class.first + class.count] {
        let value = match mv.kind {
            0 => Value::Raw(r.take(if mv.size == 0 { 4 } else { mv.size })?.to_vec()),
            1 => Value::Str(r.cstr()?),
            2 => Value::Ref(r.u32()?),
            3 => {
                let count = r.u32()? as usize;
                if mv.aux == NO_CLASS {
                    if count > r.data.len() / 4 {
                        bail!("reference list too long");
                    }
                    let mut refs = Vec::with_capacity(count);
                    for _ in 0..count {
                        refs.push(r.u32()?);
                    }
                    Value::Refs(refs)
                } else {
                    let Some(sub) = classes.get(mv.aux as usize) else {
                        bail!("array of unknown class {}", mv.aux);
                    };
                    if count > r.data.len() {
                        bail!("array too long");
                    }
                    let mut items = Vec::with_capacity(count.min(1024));
                    for _ in 0..count {
                        items.push(read_fields(r, classes, members, sub, depth + 1)?);
                    }
                    Value::Array(items)
                }
            }
            other => bail!("unknown member kind {other} for {}", mv.name),
        };
        fields.insert(mv.name.clone(), value);
    }
    Ok(fields)
}

/// Typed accessors over a decoded field map.
pub trait FieldsExt {
    fn raw(&self, key: &str) -> Option<&[u8]>;
    fn str(&self, key: &str) -> Option<&str>;
    fn array(&self, key: &str) -> &[Fields];

    fn bool(&self, key: &str) -> Option<bool> {
        self.raw(key).and_then(|b| b.first()).map(|&b| b != 0)
    }
    fn u8(&self, key: &str) -> Option<u8> {
        self.raw(key).and_then(|b| b.first()).copied()
    }
    fn u32(&self, key: &str) -> Option<u32> {
        let b = self.raw(key)?;
        Some(u32::from_le_bytes(b.get(0..4)?.try_into().ok()?))
    }
    fn f32(&self, key: &str) -> Option<f32> {
        let b = self.raw(key)?;
        let v = f32::from_le_bytes(b.get(0..4)?.try_into().ok()?);
        v.is_finite().then_some(v)
    }
    fn vec4(&self, key: &str) -> Option<Vec4> {
        let b = self.raw(key)?;
        if b.len() < 16 {
            return None;
        }
        let mut v = [0.0f32; 4];
        for (i, c) in v.iter_mut().enumerate() {
            *c = f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().ok()?);
        }
        let v = Vec4::from_array(v);
        v.is_finite().then_some(v)
    }
    fn mat4(&self, key: &str) -> Option<Mat4> {
        let b = self.raw(key)?;
        if b.len() < 64 {
            return None;
        }
        let mut m = [0.0f32; 16];
        for (i, c) in m.iter_mut().enumerate() {
            *c = f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().ok()?);
        }
        let m = Mat4::from_cols_array(&m);
        m.is_finite().then_some(m)
    }
}

impl FieldsExt for Fields {
    fn raw(&self, key: &str) -> Option<&[u8]> {
        match self.get(key)? {
            Value::Raw(b) => Some(b),
            _ => None,
        }
    }
    fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    fn array(&self, key: &str) -> &[Fields] {
        match self.get(key) {
            Some(Value::Array(a)) => a,
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a tiny TGCL file: one class `Thing { f: f32, s: string }` and one object.
    fn sample() -> Vec<u8> {
        let mut strings = Vec::new();
        let mut add = |s: &str| {
            let off = strings.len() as u32;
            strings.extend_from_slice(s.as_bytes());
            strings.push(0);
            off
        };
        let thing = add("Thing");
        let f = add("f");
        let s = add("s");

        let classes_off = HEADER_LEN as u32;
        let members_off = classes_off + 12;
        let strings_off = members_off + 32;
        let objects_off = strings_off + strings.len() as u32;

        let mut d = Vec::new();
        d.extend_from_slice(MAGIC);
        for v in [1u32, 1, 2, 1, 0, classes_off, members_off, strings_off, objects_off, 0] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        for v in [thing, 0, 2] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0u32, f, 4, 0, 1, s, 0, 0] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&strings);
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(b"obj\0");
        d.extend_from_slice(&2.5f32.to_le_bytes());
        d.extend_from_slice(b"hello\0");
        d
    }

    #[test]
    fn parses_minimal_container() {
        let objs = parse(&sample()).expect("parse");
        assert_eq!(objs.len(), 1);
        assert_eq!(objs[0].class, "Thing");
        assert_eq!(objs[0].fields.f32("f"), Some(2.5));
        assert_eq!(objs[0].fields.str("s"), Some("hello"));
    }

    #[test]
    fn truncated_input_is_an_error_not_a_panic() {
        let full = sample();
        for len in 0..full.len() {
            let _ = parse(&full[..len]);
        }
        // Flipping bytes must never panic either.
        for i in 0..full.len() {
            let mut bad = full.clone();
            bad[i] ^= 0xff;
            let _ = parse(&bad);
        }
    }
}
