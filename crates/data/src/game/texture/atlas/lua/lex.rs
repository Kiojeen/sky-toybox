//! Splitting Lua text into tokens, with the position of each.

use super::{LuaIssue, Severity};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tok {
    Ident(String),
    Str(String),
    Num(f64),
    Sym(char),
}

#[derive(Clone, Debug)]
pub(super) struct Token {
    pub(super) tok: Tok,
    pub(super) line: usize,
    pub(super) start: usize,
    pub(super) end: usize,
    /// First token on its line.
    pub(super) first: bool,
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

pub(super) fn lex(text: &str, issues: &mut Vec<LuaIssue>) -> Vec<Token> {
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
