//! Reading the tables of a Lua file as sprites.

use super::lex::{Tok, Token, lex};
use super::*;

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
