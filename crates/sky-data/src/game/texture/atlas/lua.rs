//! Reading and writing the Lua that cuts an atlas into sprites.
//!
//! ```lua
//! resourceref "Image" "UIPackedAtlas1"
//!
//! resource "ImageRegion" "UiMiscHeart" { image = "UIPackedAtlas1", uv = { 0.1875, 0.375, 0.3125, 0.5 }, color = { 1, 0.5, 0 } }
//! ```
//!
//! [`parse_lua`] reads the game's files and hand-written ones: tables may span
//! lines, numbers may be expressions (`(0+422)/512`, `1/8`, `.25`) or use
//! constants set earlier in the file (`local S = 2048`), and comments are
//! skipped. A bad entry becomes a [`LuaIssue`] with its line number and the rest
//! of the file is still read. [`write_lua`] writes the layout the game's own
//! atlas tool uses, which [`parse_lua`] reads back to the same pixels.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::{AtlasRegion, PixelRect};

/// One sprite of an atlas, as a Lua file defines it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionDef {
    /// Sprite name, e.g. `UiMiscHeart`.
    pub name: String,
    /// Logical name of the atlas image, e.g. `UIPackedAtlas1`.
    pub image: String,
    /// `[u0, v0, u1, v1]`, top-left origin.
    pub uv: [f64; 4],
    /// Tint (`color = { r, g, b }`), 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    /// Any other `key = value` of the entry, kept as written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<(String, String)>,
    /// Line of the entry in the file it was read from (1-based).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

impl RegionDef {
    /// A region covering `rect` (pixels) of a `width` x `height` image.
    pub fn from_pixels(name: &str, image: &str, rect: PixelRect, width: u32, height: u32) -> Self {
        let mut r = RegionDef { name: name.into(), image: image.into(), uv: [0.0; 4], color: None, extra: Vec::new(), line: None };
        r.set_px([rect.x as f64, rect.y as f64, (rect.x + rect.w) as f64, (rect.y + rect.h) as f64], width, height);
        r
    }

    /// `[x0, y0, x1, y1]` in (possibly fractional) pixels, ordered.
    pub fn px(&self, width: u32, height: u32) -> [f64; 4] {
        let (w, h) = (width as f64, height as f64);
        let [a, b, c, d] = self.uv;
        [a.min(c) * w, b.min(d) * h, a.max(c) * w, b.max(d) * h]
    }

    /// Sets the UVs from `[x0, y0, x1, y1]` in pixels.
    pub fn set_px(&mut self, px: [f64; 4], width: u32, height: u32) {
        let (w, h) = (width.max(1) as f64, height.max(1) as f64);
        self.uv = [px[0] / w, px[1] / h, px[2] / w, px[3] / h];
    }

    /// The whole pixels of the region, clamped to the image and at least 1x1.
    pub fn pixel_rect(&self, width: u32, height: u32) -> PixelRect {
        super::rect_from_uv(self.uv, width, height)
    }

    pub fn to_atlas_region(&self, group: &str) -> AtlasRegion {
        AtlasRegion {
            name: self.name.clone(),
            image: self.image.clone(),
            uv: self.uv.map(|v| v as f32),
            color: self.color,
            group: group.to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// The entry could not be read and was left out.
    Error,
    /// The entry was read, but something about it looks wrong.
    Warning,
}

/// A problem on one line of a Lua file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LuaIssue {
    /// 1-based.
    pub line: usize,
    pub severity: Severity,
    pub message: String,
}

impl std::fmt::Display for LuaIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// What a Lua file says about atlases.
#[derive(Clone, Debug, Default)]
pub struct LuaAtlas {
    pub regions: Vec<RegionDef>,
    /// Atlas images in order: `resourceref "Image"` lines that regions use, then
    /// any other image a region names.
    pub images: Vec<String>,
    /// Sorted by line.
    pub issues: Vec<LuaIssue>,
}

impl LuaAtlas {
    pub fn errors(&self) -> impl Iterator<Item = &LuaIssue> {
        self.issues.iter().filter(|i| i.severity == Severity::Error)
    }

    pub fn regions_of<'a>(&'a self, image: &'a str) -> impl Iterator<Item = &'a RegionDef> {
        self.regions.iter().filter(move |r| r.image.eq_ignore_ascii_case(image))
    }
}

// --- Lexer -------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Num(f64),
    Sym(char),
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    line: usize,
    start: usize,
    end: usize,
    /// First token on its line.
    first: bool,
}

/// `[[`, `[=[`... at `i`: the level and the offset of the text after it.
fn long_bracket(b: &[u8], i: usize) -> Option<(usize, usize)> {
    if b.get(i) != Some(&b'[') {
        return None;
    }
    let level = b[i + 1..].iter().take_while(|&&c| c == b'=').count();
    (b.get(i + 1 + level) == Some(&b'[')).then_some((level, i + 2 + level))
}

/// End of the long bracket text starting at `from`: (text end, offset after it).
fn long_end(b: &[u8], from: usize, level: usize) -> Option<(usize, usize)> {
    let mut close = vec![b']'];
    close.extend(std::iter::repeat_n(b'=', level));
    close.push(b']');
    (from..b.len()).find(|&i| b[i..].starts_with(&close)).map(|i| (i, i + close.len()))
}

fn lex(text: &str, issues: &mut Vec<LuaIssue>) -> Vec<Token> {
    let b = text.as_bytes();
    let mut out: Vec<Token> = Vec::new();
    let (mut i, mut line) = (0usize, 1usize);
    let mut last_line = 0usize;
    let newlines = |r: std::ops::Range<usize>| b[r].iter().filter(|&&c| c == b'\n').count();
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"--") {
            if let Some((level, from)) = long_bracket(b, i + 2) {
                match long_end(b, from, level) {
                    Some((_, after)) => {
                        line += newlines(i..after);
                        i = after;
                    }
                    None => {
                        issues.push(LuaIssue { line, severity: Severity::Error, message: "this block comment never ends".into() });
                        i = b.len();
                    }
                }
            } else {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            continue;
        }
        let (start, at) = (i, line);
        let tok = if c == b'"' || c == b'\'' {
            let mut s: Vec<u8> = Vec::new();
            i += 1;
            loop {
                match b.get(i) {
                    Some(&q) if q == c => {
                        i += 1;
                        break;
                    }
                    Some(b'\\') if b.get(i + 1).is_some_and(|n| *n != b'\n' && *n != b'\r') => {
                        s.push(match b[i + 1] {
                            b'n' => b'\n',
                            b't' => b'\t',
                            o => o,
                        });
                        i += 2;
                    }
                    None | Some(b'\n') | Some(b'\r') => {
                        issues.push(LuaIssue { line: at, severity: Severity::Error, message: "a quote is missing its closing quote".into() });
                        break;
                    }
                    Some(&o) => {
                        s.push(o);
                        i += 1;
                    }
                }
            }
            Tok::Str(String::from_utf8_lossy(&s).into_owned())
        } else if let Some((level, from)) = long_bracket(b, i) {
            match long_end(b, from, level) {
                Some((end, after)) => {
                    line += newlines(i..after);
                    i = after;
                    Tok::Str(String::from_utf8_lossy(&b[from..end]).into_owned())
                }
                None => {
                    i += 1;
                    Tok::Sym('[')
                }
            }
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let hex = c == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X'));
            if hex {
                i += 2;
                while i < b.len() && b[i].is_ascii_hexdigit() {
                    i += 1;
                }
                Tok::Num(u64::from_str_radix(&text[start + 2..i], 16).map(|v| v as f64).unwrap_or(f64::NAN))
            } else {
                let mut dot = false;
                while i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && !dot)) {
                    dot |= b[i] == b'.';
                    i += 1;
                }
                if matches!(b.get(i), Some(b'e' | b'E')) {
                    let sign = usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
                    if b.get(i + 1 + sign).is_some_and(u8::is_ascii_digit) {
                        i += 1 + sign;
                        while i < b.len() && b[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
                Tok::Num(text[start..i].parse().unwrap_or(f64::NAN))
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            Tok::Ident(text[start..i].to_string())
        } else {
            // One character, which may be several bytes long.
            let ch = text[i..].chars().next().unwrap_or(' ');
            i += ch.len_utf8();
            Tok::Sym(ch)
        };
        out.push(Token { tok, line: at, start, end: i, first: at != last_line });
        last_line = at;
    }
    out
}

// --- Parser ------------------------------------------------------------------

/// A table value, with its source text.
#[derive(Clone, Debug)]
enum Value {
    Str(String),
    Num(f64),
    Table(Vec<Field>),
    /// Anything else (`true`, `nil`, a function call...).
    Other,
}

#[derive(Clone, Debug)]
struct Field {
    key: Option<String>,
    value: Value,
    raw: (usize, usize),
    line: usize,
    /// Why a number could not be worked out.
    problem: Option<String>,
}

struct Failure {
    line: usize,
    message: String,
}

struct Parser<'a> {
    toks: &'a [Token],
    i: usize,
    vars: HashMap<String, f64>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.tok)
    }

    fn at(&self, off: usize) -> Option<&Tok> {
        self.toks.get(self.i + off).map(|t| &t.tok)
    }

    fn is_sym(&self, c: char) -> bool {
        self.peek() == Some(&Tok::Sym(c))
    }

    /// Line of the token just read (errors about something missing point there).
    fn line_before(&self) -> usize {
        self.i.checked_sub(1).and_then(|i| self.toks.get(i)).map(|t| t.line).unwrap_or(1)
    }

    fn line_here(&self) -> usize {
        self.toks.get(self.i).map(|t| t.line).unwrap_or_else(|| self.line_before())
    }

    /// A `resource...` word that starts a line: the next entry.
    fn at_statement(&self) -> bool {
        self.toks.get(self.i).is_some_and(|t| t.first && matches!(&t.tok, Tok::Ident(s) if s.starts_with("resource")))
    }

    fn sum(&mut self) -> Result<f64, String> {
        let mut v = self.product()?;
        loop {
            if self.is_sym('+') {
                self.i += 1;
                v += self.product()?;
            } else if self.is_sym('-') {
                self.i += 1;
                v -= self.product()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn product(&mut self) -> Result<f64, String> {
        let mut v = self.atom(0)?;
        loop {
            if self.is_sym('*') {
                self.i += 1;
                v *= self.atom(0)?;
            } else if self.is_sym('/') {
                self.i += 1;
                let d = self.atom(0)?;
                if d == 0.0 {
                    return Err("division by zero".into());
                }
                v /= d;
            } else {
                return Ok(v);
            }
        }
    }

    fn atom(&mut self, depth: usize) -> Result<f64, String> {
        match self.peek().cloned() {
            Some(Tok::Num(v)) => {
                self.i += 1;
                if v.is_finite() { Ok(v) } else { Err("not a number".into()) }
            }
            Some(Tok::Sym('-')) if depth < 32 => {
                self.i += 1;
                Ok(-self.atom(depth + 1)?)
            }
            Some(Tok::Sym('(')) if self.i < self.toks.len() => {
                self.i += 1;
                let v = self.sum()?;
                if !self.is_sym(')') {
                    return Err("a ( is missing its )".into());
                }
                self.i += 1;
                Ok(v)
            }
            Some(Tok::Ident(name)) => {
                self.i += 1;
                self.vars.get(&name).copied().ok_or_else(|| format!("{name} is not a number this reader knows"))
            }
            _ => Err("expected a number".into()),
        }
    }

    /// The table at `{`. Leaves the position after its `}`.
    fn table(&mut self, depth: usize) -> Result<Vec<Field>, Failure> {
        let open = self.line_here();
        self.i += 1;
        let mut out = Vec::new();
        loop {
            while self.is_sym(',') || self.is_sym(';') {
                self.i += 1;
            }
            if self.is_sym('}') {
                self.i += 1;
                return Ok(out);
            }
            if self.peek().is_none() || self.at_statement() {
                return Err(Failure { line: self.line_before(), message: "a { is missing its }".into() });
            }
            let mut key = None;
            if let (Some(Tok::Ident(k)), Some(Tok::Sym('='))) = (self.peek(), self.at(1)) {
                key = Some(k.clone());
                self.i += 2;
            }
            let line = self.line_here();
            let first = self.i;
            let mut problem = None;
            let value = match self.peek().cloned() {
                Some(Tok::Str(s)) => {
                    self.i += 1;
                    Value::Str(s)
                }
                Some(Tok::Sym('{')) if depth < 32 => Value::Table(self.table(depth + 1)?),
                Some(Tok::Sym('}') | Tok::Sym(',')) | None => {
                    let what = key.map(|k| format!("{k} has no value")).unwrap_or_else(|| "a value is missing".into());
                    return Err(Failure { line: if line == 0 { open } else { line }, message: what });
                }
                Some(_) => match self.sum() {
                    Ok(v) => Value::Num(v),
                    Err(e) => {
                        problem = Some(e);
                        Value::Other
                    }
                },
            };
            if problem.is_some() || !(self.is_sym(',') || self.is_sym(';') || self.is_sym('}')) {
                let complete = problem.is_none();
                // Skip to the end of this value.
                let mut nest = 0i32;
                while let Some(t) = self.peek() {
                    match t {
                        Tok::Sym('{' | '(') => nest += 1,
                        Tok::Sym('}') if nest == 0 => break,
                        Tok::Sym('}' | ')') => nest -= 1,
                        Tok::Sym(',' | ';') if nest == 0 => break,
                        _ => {}
                    }
                    if self.at_statement() {
                        break;
                    }
                    if complete {
                        return Err(Failure {
                            line: self.line_here(),
                            message: "expected a comma or } here".into(),
                        });
                    }
                    self.i += 1;
                }
            }
            let end = self.toks.get(self.i.max(first + 1) - 1).map(|t| t.end).unwrap_or(0);
            out.push(Field { key, value, raw: (self.toks[first].start, end), line, problem });
        }
    }
}

/// Numbers of a table's positional fields.
fn numbers(fields: &[Field], what: &str) -> Result<Vec<f64>, Failure> {
    fields
        .iter()
        .map(|f| match (&f.value, &f.problem) {
            (Value::Num(v), _) => Ok(*v),
            (_, Some(p)) => Err(Failure { line: f.line, message: format!("{what}: {p}") }),
            _ => Err(Failure { line: f.line, message: format!("{what} should only hold numbers") }),
        })
        .collect()
}

/// `{ r, g, b }` or `{ r = .., g = .., b = .. }`; components above 1 are 0..255.
fn color(fields: &[Field]) -> Result<[f32; 3], Failure> {
    let line = fields.first().map(|f| f.line).unwrap_or(0);
    let mut ordered: Vec<Field> = Vec::new();
    for k in ["r", "g", "b"] {
        if let Some(f) = fields.iter().find(|f| f.key.as_deref() == Some(k)) {
            ordered.push(f.clone());
        }
    }
    let v = numbers(if ordered.len() == 3 { &ordered } else { fields }, "color")?;
    if v.len() < 3 {
        return Err(Failure { line, message: format!("color needs 3 numbers (red, green, blue), found {}", v.len()) });
    }
    let mut c = [v[0] as f32, v[1] as f32, v[2] as f32];
    if c.iter().any(|&x| x > 1.0) {
        c = c.map(|x| x / 255.0);
    }
    Ok(c.map(|x| x.clamp(0.0, 1.0)))
}

/// One `resource "ImageRegion" "Name" { .. }`, positioned after `"ImageRegion"`.
fn region(p: &mut Parser, text: &str, line: usize, issues: &mut Vec<LuaIssue>) -> Result<RegionDef, Failure> {
    let name = match p.peek().cloned() {
        Some(Tok::Str(s)) => {
            p.i += 1;
            s
        }
        _ => return Err(Failure { line, message: "this ImageRegion has no name".into() }),
    };
    if name.trim().is_empty() {
        return Err(Failure { line, message: "this ImageRegion's name is empty".into() });
    }
    if !p.is_sym('{') {
        return Err(Failure { line: p.line_before(), message: format!("{name} has no {{ image = .., uv = .. }} table") });
    }
    let fields = p.table(0).map_err(|f| Failure { line: f.line, message: format!("{name}: {}", f.message) })?;
    let get = |k: &str| fields.iter().find(|f| f.key.as_deref() == Some(k));
    let image = match get("image").map(|f| (&f.value, f.line)) {
        Some((Value::Str(s), _)) if !s.is_empty() => s.clone(),
        Some((_, l)) => return Err(Failure { line: l, message: format!("{name}: image should be a quoted name") }),
        None => return Err(Failure { line, message: format!("{name} does not say which image it is cut from") }),
    };
    let uv = match get("uv").map(|f| (&f.value, f.line)) {
        Some((Value::Table(t), l)) => {
            let v = numbers(t, "uv").map_err(|f| Failure { line: f.line, message: format!("{name}: {}", f.message) })?;
            <[f64; 4]>::try_from(v.as_slice())
                .map_err(|_| Failure { line: l, message: format!("{name}: uv needs 4 numbers, found {}", v.len()) })?
        }
        Some((_, l)) => return Err(Failure { line: l, message: format!("{name}: uv should be a table of 4 numbers") }),
        None => return Err(Failure { line, message: format!("{name} has no uv") }),
    };
    let mut warn = |line: usize, message: String| issues.push(LuaIssue { line, severity: Severity::Warning, message });
    if uv.iter().any(|v| !(-1e-6..=1.0 + 1e-6).contains(v)) {
        warn(line, format!("{name}: uv reaches outside the image (0 to 1)"));
    }
    let tint = match get("color").or_else(|| get("colour")) {
        None => None,
        Some(Field { value: Value::Table(t), line: l, .. }) => match color(t) {
            Ok(c) => {
                if t.len() > 3 {
                    warn(*l, format!("{name}: only red, green and blue of color are used"));
                }
                Some(c)
            }
            Err(f) => {
                warn(if f.line == 0 { *l } else { f.line }, format!("{name}: {}; ignored", f.message));
                None
            }
        },
        Some(f) => {
            warn(f.line, format!("{name}: color should be a table of 3 numbers; ignored"));
            None
        }
    };
    let extra = fields
        .iter()
        .filter_map(|f| {
            let k = f.key.as_deref()?;
            (!matches!(k, "image" | "uv" | "color" | "colour")).then(|| (k.to_string(), text[f.raw.0..f.raw.1].to_string()))
        })
        .collect();
    Ok(RegionDef { name, image, uv, color: tint, extra, line: Some(line) })
}

/// Reads every `ImageRegion` of a Lua file. Never fails: what could not be read
/// is in [`LuaAtlas::issues`].
pub fn parse_lua(text: &str) -> LuaAtlas {
    let mut issues = Vec::new();
    let toks = lex(text, &mut issues);
    let mut p = Parser { toks: &toks, i: 0, vars: HashMap::new() };
    let mut regions: Vec<RegionDef> = Vec::new();
    let mut refs: Vec<String> = Vec::new();
    while p.i < toks.len() {
        let line = toks[p.i].line;
        match (&toks[p.i].tok, p.at(1).cloned(), p.at(2).cloned()) {
            (Tok::Ident(w), Some(Tok::Str(kind)), _) if (w == "resource" || w == "resourcedef") && kind == "ImageRegion" => {
                p.i += 2;
                match region(&mut p, text, line, &mut issues) {
                    Ok(r) => regions.push(r),
                    Err(f) => {
                        issues.push(LuaIssue { line: f.line, severity: Severity::Error, message: f.message });
                        while p.i < toks.len() && !p.at_statement() {
                            p.i += 1;
                        }
                    }
                }
            }
            (Tok::Ident(w), Some(Tok::Str(kind)), Some(Tok::Str(name))) if w == "resourceref" && kind == "Image" => {
                refs.push(name);
                p.i += 3;
            }
            // `local S = 1/2048`: constants later entries may use.
            (Tok::Ident(name), Some(Tok::Sym('=')), Some(_)) if p.at(2) != Some(&Tok::Sym('=')) => {
                p.i += 2;
                let back = p.i;
                match p.sum() {
                    Ok(v) => {
                        p.vars.insert(name.clone(), v);
                    }
                    Err(_) => p.i = back,
                }
            }
            _ => p.i += 1,
        }
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for r in &regions {
        let line = r.line.unwrap_or(0);
        if let Some(first) = seen.get(r.name.as_str()) {
            issues.push(LuaIssue { line, severity: Severity::Warning, message: format!("{} is already defined on line {first}", r.name) });
        } else {
            seen.insert(&r.name, line);
        }
    }
    issues.sort_by_key(|i| i.line);
    let used = |n: &String| regions.iter().any(|r| r.image.eq_ignore_ascii_case(n));
    let mut images: Vec<String> = Vec::new();
    for n in refs.iter().filter(|n| used(n)).chain(regions.iter().map(|r| &r.image)) {
        if !images.iter().any(|i| i.eq_ignore_ascii_case(n)) {
            images.push(n.clone());
        }
    }
    LuaAtlas { regions, images, issues }
}

// --- Writer ------------------------------------------------------------------

/// Six significant digits without trailing zeros, like the game's own files.
pub fn format_number(v: f64) -> String {
    if !v.is_finite() || v == 0.0 {
        return "0".into();
    }
    let digits = (5 - v.abs().log10().floor() as i32).clamp(0, 12) as usize;
    let s = format!("{v:.digits$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One region as the game writes it (no line break).
pub fn region_line(r: &RegionDef) -> String {
    let uv = r.uv.map(format_number);
    let mut s = format!(
        "resource \"ImageRegion\" {} {{ image = {}, uv = {{ {} }}",
        quote(&r.name),
        quote(&r.image),
        uv.join(", ")
    );
    if let Some(c) = r.color {
        // Four decimals keep 8-bit colours exact.
        let c = c.map(|v| format_number((v as f64 * 1e4).round() / 1e4));
        s.push_str(&format!(", color = {{ {} }}", c.join(", ")));
    }
    for (k, v) in &r.extra {
        s.push_str(&format!(", {k} = {v}"));
    }
    s.push_str(" }");
    s
}

/// A whole atlas file: `comment` lines, then each image's `resourceref` and its
/// regions, images in order of first use. Lines end in CRLF like the game's.
pub fn write_lua(regions: &[RegionDef], comment: &str) -> String {
    let mut images: Vec<&str> = Vec::new();
    for r in regions {
        if !images.contains(&r.image.as_str()) {
            images.push(&r.image);
        }
    }
    let mut out = String::new();
    for l in comment.lines() {
        out.push_str(&format!("-- {l}\r\n"));
    }
    if !comment.is_empty() {
        out.push_str("\r\n");
    }
    for image in images {
        out.push_str(&format!("resourceref \"Image\" {}\r\n\r\n", quote(image)));
        for r in regions.iter().filter(|r| r.image == image) {
            out.push_str(&region_line(r));
            out.push_str("\r\n");
        }
    }
    out
}

#[derive(Serialize)]
struct JsonRegion<'a> {
    name: &'a str,
    uv: [f64; 4],
    /// `[x, y, width, height]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pixels: Option<[u32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
}

#[derive(Serialize)]
struct JsonAtlas<'a> {
    image: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<[u32; 2]>,
    regions: Vec<JsonRegion<'a>>,
}

/// The same data as JSON: `[{ image, size, regions: [{ name, uv, pixels, color }] }]`.
/// Each entry is an image name, its size when known, and its regions.
pub fn write_json(sheets: &[(&str, Option<(u32, u32)>, &[RegionDef])]) -> String {
    let list: Vec<JsonAtlas> = sheets
        .iter()
        .map(|(image, size, regions)| JsonAtlas {
            image,
            size: size.map(|(w, h)| [w, h]),
            regions: regions
                .iter()
                .map(|r| JsonRegion {
                    name: &r.name,
                    uv: r.uv,
                    pixels: size.map(|(w, h)| {
                        let p = r.pixel_rect(w, h);
                        [p.x, p.y, p.w, p.h]
                    }),
                    color: r.color,
                    line: r.line,
                })
                .collect(),
        })
        .collect();
    serde_json::to_string_pretty(&list).unwrap_or_default()
}

/// Why `name` cannot be a sprite name, or `None` when it can.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("A sprite needs a name.")
    } else if name.trim() != name {
        Some("A name cannot start or end with a space.")
    } else if name.chars().any(|c| c.is_control() || matches!(c, '"' | '\\')) {
        Some("A name cannot hold quotes or backslashes.")
    } else {
        None
    }
}

/// `base`, or `base_2`, `base_3`... until `taken` says it is free.
pub fn unique_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    // `Heart_2` continues at `Heart_3`.
    let (stem, from) = match base.rsplit_once('_') {
        Some((s, n)) if !s.is_empty() && n.len() < 6 => n.parse::<u32>().map(|n| (s, n + 1)).unwrap_or((base, 2)),
        _ => (base, 2),
    };
    (from..).map(|n| format!("{stem}_{n}")).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_lines_expressions_and_constants() {
        let a = parse_lua(
            r#"
-- comment with resource "ImageRegion" "No" { image = "X", uv = { 0, 0, 1, 1 } }
resourceref "Image" "Unused"
resourceref "Image" "UIPackedAtlas1"
resource "ImageRegion" "A" { image = "UIPackedAtlas1", uv = { 0, 0, 1/2048, 1/2048 } }
resource "ImageRegion" "B" { image = "UIPremulAtlas4", uv = { 0/512, 78/512, (0+422)/512, (78+78)/512 } }
--resource "ImageRegion" "" { image = "T", uv = { 2/3, 2/3, 3/3, 3/3 } }
resource "ImageRegion" "C"	{ image = "P", uv = { .75, .25, 1, .5 }, color = { 255, 128, 0 }, scale = { 1, 2 }, flag = true } -- note
local S = 1/1024
resource "ImageRegion" 'D' {
    image = 'P',
    uv = { 16*S, 32*S, 48*S, 64*S; },
    color = { b = 1, g = 0.5, r = 0.25 },
}
if PLATFORM == "ps4" then
    resource "ImageRegion" "E" { image = "P", uv = { -0 + 0, 2e-1, 1, 1 } }
end
--[[ resource "ImageRegion" "F" { image = "P",
 uv = { 0, 0, 1, 1 } } ]]
"#,
        );
        assert!(a.issues.is_empty(), "{:?}", a.issues);
        let names: Vec<&str> = a.regions.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C", "D", "E"]);
        assert_eq!(a.images, ["UIPackedAtlas1", "UIPremulAtlas4", "P"]);
        assert_eq!(a.regions[1].pixel_rect(512, 256), PixelRect { x: 0, y: 39, w: 422, h: 39 });
        assert_eq!(a.regions[2].color, Some([1.0, 128.0 / 255.0, 0.0]));
        assert_eq!(a.regions[2].extra, [("scale".to_string(), "{ 1, 2 }".to_string()), ("flag".into(), "true".into())]);
        assert_eq!(a.regions[3].pixel_rect(1024, 1024), PixelRect { x: 16, y: 32, w: 32, h: 32 });
        assert_eq!(a.regions[3].color, Some([0.25, 0.5, 1.0]));
        assert_eq!((a.regions[0].line, a.regions[3].line), (Some(5), Some(10)));
    }

    #[test]
    fn bad_entries_name_their_line_and_keep_the_rest() {
        let text = "resource \"ImageRegion\" \"Ok1\" { image = \"A\", uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Three\" { image = \"A\", uv = { 0, 0, 1 } }\n\
                    resource \"ImageRegion\" \"Open\" { image = \"A\", uv = { 0, 0, 1, 1 }\n\
                    resource \"ImageRegion\" \"Ok2\" { image = \"A\", uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Quote { image = \"A\", uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Comma\" { image = \"A\" uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Word\" { image = \"A\", uv = { 0, x, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Zero\" { image = \"A\", uv = { 0, 1/0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"NoUv\" { image = \"A\" }\n\
                    resource \"ImageRegion\" { image = \"A\", uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Ok3\" { image = \"A\", uv = { 0, 0, 1, 1 }, color = { 1, 1 } }\n\
                    resource \"ImageRegion\" \"Ok3\" { image = \"A\", uv = { 0, 0, 2, 1 } }";
        let a = parse_lua(text);
        let names: Vec<&str> = a.regions.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Ok1", "Ok2", "Ok3", "Ok3"], "{:#?}", a.issues);
        let error_lines: Vec<usize> = a.errors().map(|i| i.line).collect();
        for l in [2, 3, 5, 6, 7, 8, 9, 10] {
            assert!(error_lines.contains(&l), "line {l} should be reported: {:#?}", a.issues);
        }
        assert!(a.issues.iter().any(|i| i.line == 11 && i.severity == Severity::Warning));
        assert!(a.issues.iter().any(|i| i.line == 12 && i.message.contains("already defined on line 11")));
        assert!(a.issues.iter().any(|i| i.line == 12 && i.message.contains("outside")));
        assert_eq!(a.issues.iter().find(|i| i.line == 2).unwrap().to_string(), "line 2: Three: uv needs 4 numbers, found 3");
    }

    #[test]
    fn garbage_never_panics() {
        let good = r#"resource "ImageRegion" "é" { image = "A", uv = { (0+1)/2, -.5, 0x10/32, 1 }, color = { 1, 0, 0 } } --[==[ x ]==]"#;
        for i in 0..=good.len() {
            if good.is_char_boundary(i) {
                parse_lua(&good[..i]);
                parse_lua(&good[i..]);
                parse_lua(&format!("{}{}{}", &good[..i], "{(\"-", &good[i..]));
            }
        }
        parse_lua(&"{".repeat(5000));
        parse_lua(&format!("x = {}", "(".repeat(500)));
        parse_lua(&format!("resource \"ImageRegion\" \"a\" {}", "{".repeat(3000)));
        parse_lua("--[[ never ends");
        assert_eq!(parse_lua("").regions.len(), 0);
    }

    #[test]
    fn writes_what_it_reads() {
        // Every pixel edge of common sheet sizes survives six digits.
        for size in [512u32, 1000, 2048, 4096, 16384] {
            let regions: Vec<RegionDef> = (0..64)
                .map(|i| {
                    let (x, y) = (i * size / 80, i * 3 % size.min(200));
                    let rect = PixelRect { x, y, w: 1 + i, h: 1 + i * 2 };
                    let mut r = RegionDef::from_pixels(&format!("S{i}"), if i < 40 { "A" } else { "B" }, rect, size, size);
                    r.color = (i % 3 == 0).then(|| [i as f32 / 255.0, 0.5, 1.0].map(|v: f32| (v * 255.0).round() / 255.0));
                    r
                })
                .collect();
            let text = write_lua(&regions, "Test\nTwo lines");
            let back = parse_lua(&text);
            assert!(back.issues.is_empty(), "{:?}", back.issues);
            assert_eq!(back.images, ["A", "B"]);
            assert_eq!(back.regions.len(), regions.len());
            for (a, b) in regions.iter().zip(&back.regions) {
                assert_eq!((&a.name, &a.image), (&b.name, &b.image));
                assert_eq!(a.pixel_rect(size, size), b.pixel_rect(size, size));
                let u8s = |c: Option<[f32; 3]>| c.map(|c| c.map(|v| (v * 255.0).round() as u8));
                assert_eq!(u8s(a.color), u8s(b.color));
            }
        }
        let odd = RegionDef {
            name: "Quote \" and \\".into(),
            image: "A".into(),
            uv: [0.1, 0.2, 0.30000001, 1.0],
            color: Some([1.0, 0.0, 0.2]),
            extra: vec![("flag".into(), "true".into())],
            line: None,
        };
        let back = parse_lua(&region_line(&odd));
        assert_eq!(back.regions[0].name, odd.name);
        assert_eq!(back.regions[0].extra, odd.extra);
        assert_eq!(region_line(&back.regions[0]), region_line(&odd));
    }

    #[test]
    fn numbers_like_the_game() {
        for (v, s) in [(0.0, "0"), (1.0, "1"), (0.0625, "0.0625"), (1411.0 / 2048.0, "0.688965"), (1.0 / 2048.0, "0.000488281"), (-0.25, "-0.25")] {
            assert_eq!(format_number(v), s);
        }
        assert_eq!(format_number(f64::NAN), "0");
    }

    #[test]
    fn names_and_json() {
        assert_eq!(unique_name("A", |_| false), "A");
        assert_eq!(unique_name("A", |n| n == "A" || n == "A_2"), "A_3");
        assert_eq!(unique_name("A_2", |n| n == "A_2"), "A_3");
        assert!(name_problem("UiMiscHeart").is_none());
        for bad in ["", " ", " a", "a\"b", "a\nb"] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
        let r = [RegionDef::from_pixels("A", "Sheet", PixelRect { x: 1, y: 2, w: 3, h: 4 }, 8, 8)];
        let v: serde_json::Value = serde_json::from_str(&write_json(&[("Sheet", Some((8, 8)), &r)])).unwrap();
        assert_eq!(v[0]["regions"][0]["pixels"], serde_json::json!([1, 2, 3, 4]));
        assert_eq!(v[0]["size"], serde_json::json!([8, 8]));
    }
}
