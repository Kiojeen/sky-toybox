//! A SPIR-V module taken apart: types, constants, decorations, functions.

use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;
use std::ops::Range;

pub type Id = u32;

/// Numbers of the instructions this reader knows by name.
pub mod op {
    pub const NAME: u16 = 5;
    pub const MEMBER_NAME: u16 = 6;
    pub const EXT_INST_IMPORT: u16 = 11;
    pub const ENTRY_POINT: u16 = 15;
    pub const TYPE_VOID: u16 = 19;
    pub const TYPE_BOOL: u16 = 20;
    pub const TYPE_INT: u16 = 21;
    pub const TYPE_FLOAT: u16 = 22;
    pub const TYPE_VECTOR: u16 = 23;
    pub const TYPE_MATRIX: u16 = 24;
    pub const TYPE_ARRAY: u16 = 28;
    pub const TYPE_RUNTIME_ARRAY: u16 = 29;
    pub const TYPE_STRUCT: u16 = 30;
    pub const TYPE_POINTER: u16 = 32;
    pub const TYPE_FUNCTION: u16 = 33;
    pub const CONSTANT_TRUE: u16 = 41;
    pub const CONSTANT_FALSE: u16 = 42;
    pub const CONSTANT: u16 = 43;
    pub const CONSTANT_COMPOSITE: u16 = 44;
    pub const CONSTANT_NULL: u16 = 46;
    pub const SPEC_CONSTANT_TRUE: u16 = 48;
    pub const SPEC_CONSTANT_FALSE: u16 = 49;
    pub const SPEC_CONSTANT: u16 = 50;
    pub const SPEC_CONSTANT_COMPOSITE: u16 = 51;
    pub const FUNCTION: u16 = 54;
    pub const FUNCTION_END: u16 = 56;
    pub const VARIABLE: u16 = 59;
    pub const DECORATE: u16 = 71;
    pub const MEMBER_DECORATE: u16 = 72;
    pub const UNDEF: u16 = 1;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    Void,
    Bool,
    Int {
        signed: bool,
        bits: u32,
    },
    Float {
        bits: u32,
    },
    Vector(Id, u32),
    /// Column type and count.
    Matrix(Id, u32),
    Array(Id, u32),
    /// An array as long as its buffer.
    Endless(Id),
    Struct(Vec<Id>),
    Pointer(Id),
    /// Textures, samplers and functions: never a value here.
    Opaque,
}

/// Storage classes.
pub mod class {
    pub const UNIFORM_CONSTANT: u32 = 0;
    pub const INPUT: u32 = 1;
    pub const UNIFORM: u32 = 2;
    pub const OUTPUT: u32 = 3;
    pub const PRIVATE: u32 = 6;
    pub const PUSH_CONSTANT: u32 = 9;
    pub const STORAGE_BUFFER: u32 = 12;
}

/// How something is laid out or what it is bound to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub location: Option<u32>,
    pub component: Option<u32>,
    pub builtin: Option<u32>,
    pub set: Option<u32>,
    pub binding: Option<u32>,
    pub offset: Option<u32>,
    pub array_stride: Option<u32>,
    pub matrix_stride: Option<u32>,
    pub row_major: bool,
    pub spec_id: Option<u32>,
}

impl Marks {
    fn add(&mut self, rest: &[u32]) {
        let v = rest.get(1).copied();
        match rest.first() {
            Some(1) => self.spec_id = v,
            Some(4) => self.row_major = true,
            Some(6) => self.array_stride = v,
            Some(7) => self.matrix_stride = v,
            Some(11) => self.builtin = v,
            Some(30) => self.location = v,
            Some(31) => self.component = v,
            Some(33) => self.binding = v,
            Some(34) => self.set = v,
            Some(35) => self.offset = v,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Variable {
    pub id: Id,
    /// What it points at.
    pub ty: Id,
    pub class: u32,
    pub start: Option<Id>,
}

pub struct Module {
    code: Vec<u32>,
    pub types: HashMap<Id, Type>,
    /// Type and flattened words of each constant.
    pub constants: HashMap<Id, (Id, Vec<u32>)>,
    pub marks: HashMap<Id, Marks>,
    pub member_marks: HashMap<(Id, u32), Marks>,
    pub names: HashMap<Id, String>,
    pub member_names: HashMap<(Id, u32), String>,
    pub variables: Vec<Variable>,
    /// Places of the instructions of each function.
    pub functions: HashMap<Id, Vec<Range<usize>>>,
    pub entry: Id,
    /// The import of the GLSL functions.
    pub glsl: Option<Id>,
}

/// Values with more parts than this are refused.
const MOST_WORDS: usize = 1 << 16;

/// A string of SPIR-V: bytes in words, ended by a zero.
fn text(words: &[u32]) -> String {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take_while(|b| *b != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Module {
    /// Reads the module, with `constants` in place of the specialisation constants they name.
    pub fn read(code: &[u32], constants: &[(u32, u32)]) -> Result<Self> {
        ensure!(code.len() > 5 && code[0] == 0x0723_0203, "not SPIR-V");
        let mut m = Self {
            code: code.to_vec(),
            types: HashMap::new(),
            constants: HashMap::new(),
            marks: HashMap::new(),
            member_marks: HashMap::new(),
            names: HashMap::new(),
            member_names: HashMap::new(),
            variables: Vec::new(),
            functions: HashMap::new(),
            entry: 0,
            glsl: None,
        };
        let mut at = 5;
        let mut function: Option<(Id, Vec<Range<usize>>)> = None;
        while at < code.len() {
            let len = (code[at] >> 16) as usize;
            let end = at + len;
            ensure!(len > 0 && end <= code.len(), "an instruction runs past the end");
            let (kind, a) = ((code[at] & 0xffff) as u16, &code[at + 1..end]);
            match &mut function {
                Some((_, body)) if kind != op::FUNCTION_END => body.push(at..end),
                Some(_) => {
                    if let Some((id, body)) = function.take() {
                        m.functions.insert(id, body);
                    }
                }
                None if kind == op::FUNCTION => function = Some((*a.get(1).context("a function without a number")?, std::iter::once(at..end).collect())),
                None => m.global(kind, a, constants).with_context(|| format!("instruction {kind} at word {at}"))?,
            }
            at = end;
        }
        ensure!(m.entry != 0, "no vertex shader in it");
        Ok(m)
    }

    /// The instruction at a place: its number and operands.
    pub fn instruction(&self, at: &Range<usize>) -> (u16, &[u32]) {
        ((self.code[at.start] & 0xffff) as u16, &self.code[at.start + 1..at.end])
    }

    fn global(&mut self, kind: u16, a: &[u32], given: &[(u32, u32)]) -> Result<()> {
        let arg = |i: usize| a.get(i).copied().context("an operand is missing");
        match kind {
            op::NAME => {
                self.names.insert(arg(0)?, text(&a[1..]));
            }
            op::MEMBER_NAME if a.len() > 2 => {
                self.member_names.insert((a[0], a[1]), text(&a[2..]));
            }
            op::EXT_INST_IMPORT if text(&a[1..]) == "GLSL.std.450" => self.glsl = Some(arg(0)?),
            // The first entry point for vertices.
            op::ENTRY_POINT if arg(0)? == 0 && self.entry == 0 => self.entry = arg(1)?,
            op::DECORATE => self.marks.entry(arg(0)?).or_default().add(&a[1..]),
            op::MEMBER_DECORATE if a.len() > 2 => self.member_marks.entry((a[0], a[1])).or_default().add(&a[2..]),
            op::TYPE_VOID..=op::TYPE_FUNCTION => {
                let t = match kind {
                    op::TYPE_VOID => Type::Void,
                    op::TYPE_BOOL => Type::Bool,
                    op::TYPE_INT => Type::Int { bits: arg(1)?, signed: arg(2)? != 0 },
                    op::TYPE_FLOAT => Type::Float { bits: arg(1)? },
                    op::TYPE_VECTOR => Type::Vector(arg(1)?, arg(2)?),
                    op::TYPE_MATRIX => Type::Matrix(arg(1)?, arg(2)?),
                    op::TYPE_ARRAY => {
                        let n = self.constants.get(&arg(2)?).and_then(|c| c.1.first()).context("an array without a length")?;
                        Type::Array(arg(1)?, *n)
                    }
                    op::TYPE_RUNTIME_ARRAY => Type::Endless(arg(1)?),
                    op::TYPE_STRUCT => Type::Struct(a[1..].to_vec()),
                    op::TYPE_POINTER => Type::Pointer(arg(2)?),
                    _ => Type::Opaque,
                };
                self.types.insert(arg(0)?, t);
            }
            op::CONSTANT_TRUE | op::CONSTANT_FALSE | op::SPEC_CONSTANT_TRUE | op::SPEC_CONSTANT_FALSE | op::CONSTANT | op::SPEC_CONSTANT => {
                let (ty, id) = (arg(0)?, arg(1)?);
                let mut v = match kind {
                    op::CONSTANT_TRUE | op::SPEC_CONSTANT_TRUE => 1,
                    op::CONSTANT_FALSE | op::SPEC_CONSTANT_FALSE => 0,
                    _ => arg(2)?,
                };
                if self.types.get(&ty) == Some(&Type::Float { bits: 16 }) {
                    v = half(v as u16).to_bits();
                }
                if let Some(spec) = self.marks.get(&id).and_then(|m| m.spec_id)
                    && let Some((_, w)) = given.iter().find(|g| g.0 == spec)
                {
                    v = *w;
                }
                self.constants.insert(id, (ty, vec![v]));
            }
            op::CONSTANT_COMPOSITE | op::SPEC_CONSTANT_COMPOSITE => {
                let mut all = Vec::new();
                for part in a.get(2..).unwrap_or_default() {
                    all.extend_from_slice(&self.constants.get(part).context("a constant made of something else")?.1);
                    ensure!(all.len() <= MOST_WORDS, "a constant is too large");
                }
                self.constants.insert(arg(1)?, (arg(0)?, all));
            }
            op::CONSTANT_NULL | op::UNDEF => {
                let n = self.words(arg(0)?).unwrap_or(0);
                self.constants.insert(arg(1)?, (arg(0)?, vec![0; n]));
            }
            op::VARIABLE => {
                let Some(Type::Pointer(ty)) = self.types.get(&arg(0)?) else { bail!("a variable that is not a pointer") };
                self.variables.push(Variable { id: arg(1)?, ty: *ty, class: arg(2)?, start: a.get(3).copied() });
            }
            // A constant worked out from others by an operation; none of the game's shaders has one.
            52 => bail!("a computed constant"),
            _ => {}
        }
        Ok(())
    }

    pub fn ty(&self, id: Id) -> Result<&Type> {
        self.types.get(&id).with_context(|| format!("type {id} is not there"))
    }

    /// Number of scalars in a value of a type.
    pub fn words(&self, id: Id) -> Result<usize> {
        self.words_within(id, 0)
    }

    fn words_within(&self, id: Id, depth: u32) -> Result<usize> {
        ensure!(depth < 16, "a type nested too deep");
        let n = match self.ty(id)? {
            Type::Bool | Type::Int { .. } | Type::Float { .. } => 1,
            Type::Vector(of, n) | Type::Matrix(of, n) | Type::Array(of, n) => {
                self.words_within(*of, depth + 1)?.checked_mul(*n as usize).context("a type is too large")?
            }
            Type::Struct(members) => {
                let mut all = 0;
                for m in members {
                    all += self.words_within(*m, depth + 1)?;
                }
                all
            }
            Type::Void => 0,
            t => bail!("{t:?} has no value"),
        };
        ensure!(n <= MOST_WORDS, "a type is too large");
        Ok(n)
    }

    pub fn member_mark(&self, ty: Id, member: u32) -> Marks {
        self.member_marks.get(&(ty, member)).cloned().unwrap_or_default()
    }

    pub fn mark(&self, id: Id) -> Marks {
        self.marks.get(&id).cloned().unwrap_or_default()
    }
}

/// An IEEE half as a float.
pub fn half(h: u16) -> f32 {
    let (sign, exp, frac) = (u32::from(h >> 15) << 31, u32::from(h >> 10) & 31, u32::from(h) & 0x3ff);
    match exp {
        0 => f32::from_bits(sign | (frac as f32 * 2f32.powi(-24)).to_bits()),
        31 => f32::from_bits(sign | 0x7f80_0000 | (frac << 13)),
        _ => f32::from_bits(sign | ((exp + 112) << 23) | (frac << 13)),
    }
}

/// The nearest IEEE half of a float.
pub fn to_half(f: f32) -> u16 {
    let b = f.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let a = f.abs();
    if f.is_nan() {
        return sign | 0x7e00;
    }
    if a >= 65520.0 {
        return sign | 0x7c00;
    }
    if a < 2f32.powi(-14) {
        return sign | (a * 2f32.powi(24)).round_ties_even() as u16;
    }
    let exp = ((b >> 23) & 255) - 112;
    let (frac, rest) = ((b & 0x7f_ffff) >> 13, b & 0x1fff);
    let h = (exp << 10) | frac;
    let up = rest > 0x1000 || (rest == 0x1000 && h & 1 == 1);
    sign | (h + u32::from(up)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_go_both_ways() {
        for h in (0..=u16::MAX).filter(|h| h & 0x7c00 != 0x7c00) {
            assert_eq!(to_half(half(h)), h, "{h:#x}");
        }
        assert_eq!((half(0x3c00), half(0xc000), half(0x7bff), half(1)), (1.0, -2.0, 65504.0, 2f32.powi(-24)));
        assert_eq!((to_half(65504.0), to_half(1e9), to_half(-1e9)), (0x7bff, 0x7c00, 0xfc00));
        assert_eq!(to_half(1.0 + 1.0 / 2048.0), 0x3c00, "ties go to the even one");
    }

    #[test]
    fn broken_modules_are_refused() {
        assert!(Module::read(&[], &[]).is_err());
        assert!(Module::read(&[0x0723_0203, 0, 0, 10, 0], &[]).is_err());
        // An instruction of length 0, and one that is too long.
        assert!(Module::read(&[0x0723_0203, 0, 0, 10, 0, 17], &[]).is_err());
        assert!(Module::read(&[0x0723_0203, 0, 0, 10, 0, (9 << 16) | 17, 1], &[]).is_err());
    }
}
