//! A score as a PDF of A4 pages. Music symbols are drawn as outlines; words are set in Helvetica,
//! which every reader has, so the file stays small and needs no fonts of its own.

use std::fmt::Write;

use super::glyph::{Glyph, SPACE, Seg};
use super::layout::{Align, PAGE, Page, Shape, tie_curves};

/// A4 in points.
const WIDE: f32 = 595.28;
const TALL: f32 = 841.89;

/// Advance widths of the printable ASCII characters in thousandths, from Adobe's metrics.
#[rustfmt::skip]
const REGULAR: [u16; 95] = [278,278,355,556,556,889,667,191,333,333,389,584,278,333,278,278,556,556,556,556,556,556,556,556,556,556,278,278,584,584,584,556,1015,667,667,722,722,667,611,778,722,278,500,667,556,833,722,778,667,778,722,667,611,722,667,944,667,667,611,278,278,278,469,556,333,556,556,500,556,556,278,556,556,222,222,500,222,833,556,556,556,556,333,500,278,556,500,722,500,500,500,334,260,334,584];
#[rustfmt::skip]
const BOLD: [u16; 95] = [278,333,474,556,556,889,722,238,333,333,389,584,278,333,278,278,556,556,556,556,556,556,556,556,556,556,333,333,584,584,584,611,975,722,722,722,722,667,611,778,722,278,556,722,611,833,722,778,667,778,722,667,611,722,667,944,667,667,611,333,278,333,584,556,333,556,611,556,611,556,333,611,611,278,278,556,278,889,611,611,611,611,389,556,333,611,556,778,556,556,500,389,280,389,584];

/// The character's code in the Windows Latin set, if it has one.
fn code(c: char) -> Option<u8> {
    match c {
        ' '..='~' | '\u{a0}'..='\u{ff}' => Some(c as u8),
        '\u{2026}' => Some(0x85),
        '\u{2018}' => Some(0x91),
        '\u{2019}' => Some(0x92),
        '\u{201c}' => Some(0x93),
        '\u{201d}' => Some(0x94),
        '\u{2022}' => Some(0x95),
        '\u{2013}' => Some(0x96),
        '\u{2014}' => Some(0x97),
        _ => None,
    }
}

fn outline(out: &mut String, glyph: &Glyph) {
    for seg in glyph.path {
        let _ = match *seg {
            Seg::M(x, y) => writeln!(out, "{x} {y} m"),
            Seg::L(x, y) => writeln!(out, "{x} {y} l"),
            Seg::C(a, b, c, d, x, y) => writeln!(out, "{a} {b} {c} {d} {x} {y} c"),
            Seg::Z => writeln!(out, "h"),
        };
    }
    out.push_str("f\n");
}

/// The file, and how many characters of the words it could not set.
pub fn write(pages: &[Page], title: &str) -> (Vec<u8>, usize) {
    let mut unset = 0;
    let mut glyphs: Vec<&'static Glyph> = Vec::new();
    let streams: Vec<Vec<u8>> = pages
        .iter()
        .map(|page| {
            // From here on the unit is a staff space and y goes down, as in the layout.
            let k = WIDE / PAGE.0;
            let mut s: Vec<u8> = format!("{k:.5} 0 0 {:.5} 0 {TALL} cm\n0 g\n", -k).into_bytes();
            for item in &page.items {
                let mut t = String::new();
                match &item.shape {
                    Shape::Glyph { glyph, x, y, sx, sy } => {
                        let n = glyphs.iter().position(|g| std::ptr::eq(*g, *glyph)).unwrap_or_else(|| {
                            glyphs.push(glyph);
                            glyphs.len() - 1
                        });
                        let _ = writeln!(t, "q {:.6} 0 0 {:.6} {x:.3} {y:.3} cm /G{n} Do Q", sx / SPACE, sy / SPACE);
                    }
                    Shape::Rect { x0, y0, x1, y1 } => {
                        let _ = writeln!(t, "{x0:.3} {y0:.3} {:.3} {:.3} re f", x1 - x0, y1 - y0);
                    }
                    Shape::Quad([a, b, c, d]) => {
                        let _ = writeln!(t, "{:.3} {:.3} m {:.3} {:.3} l {:.3} {:.3} l {:.3} {:.3} l f", a.0, a.1, b.0, b.1, c.0, c.1, d.0, d.1);
                    }
                    Shape::Tie { x0, x1, y, up } => {
                        let [a, b] = tie_curves(*x0, *x1, *y, *up);
                        let _ = writeln!(t, "{:.3} {:.3} m {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c f", a[0].0, a[0].1, a[1].0, a[1].1, a[2].0, a[2].1, a[3].0, a[3].1, b[2].0, b[2].1, b[1].0, b[1].1, b[0].0, b[0].1);
                    }
                    Shape::Text { x, y, text, size, bold, align } => {
                        let widths = if *bold { &BOLD } else { &REGULAR };
                        let bytes: Vec<u8> = text
                            .chars()
                            .map(|c| {
                                code(c).unwrap_or_else(|| {
                                    unset += 1;
                                    b'?'
                                })
                            })
                            .collect();
                        let wide: u32 = bytes.iter().map(|&b| u32::from(*widths.get(usize::from(b).wrapping_sub(32)).unwrap_or(&556))).sum();
                        let wide = wide as f32 / 1000.0 * size;
                        let x = match align {
                            Align::Left => *x,
                            Align::Centre => x - wide * 0.5,
                            Align::Right => x - wide,
                        };
                        let _ = write!(t, "BT /F{} {size:.3} Tf 1 0 0 -1 {x:.3} {y:.3} Tm <", if *bold { 2 } else { 1 });
                        for b in bytes {
                            let _ = write!(t, "{b:02x}");
                        }
                        t.push_str("> Tj ET\n");
                    }
                }
                s.extend(t.into_bytes());
            }
            s
        })
        .collect();

    // Objects in order: catalog, page tree, two fonts, the symbols, resources, then each page with
    // its contents, and what the file is called.
    let resources = 5 + glyphs.len();
    let first_page = resources + 1;
    let info = first_page + 2 * pages.len();
    let mut objects: Vec<Vec<u8>> = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()];
    let kids: String = (0..pages.len()).map(|n| format!("{} 0 R ", first_page + 2 * n)).collect();
    objects.push(format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", pages.len()).into_bytes());
    for name in ["Helvetica", "Helvetica-Bold"] {
        objects.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes());
    }
    let stream = |dictionary: &str, body: &[u8]| {
        let mut o = format!("<< {dictionary} /Length {} >>\nstream\n", body.len()).into_bytes();
        o.extend(body);
        o.extend(b"\nendstream");
        o
    };
    for g in &glyphs {
        let mut body = String::new();
        outline(&mut body, g);
        let [l, t, r, b] = g.bounds;
        objects.push(stream(&format!("/Type /XObject /Subtype /Form /BBox [{l} {t} {r} {b}]"), body.as_bytes()));
    }
    let symbols: String = (0..glyphs.len()).map(|n| format!("/G{n} {} 0 R ", 5 + n)).collect();
    objects.push(format!("<< /Font << /F1 3 0 R /F2 4 0 R >> /XObject << {symbols}>> >>").into_bytes());
    for (n, s) in streams.iter().enumerate() {
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {WIDE} {TALL}] /Resources {resources} 0 R /Contents {} 0 R >>", first_page + 2 * n + 1).into_bytes());
        objects.push(stream("", s));
    }
    let name: String = std::iter::once(0xfeff).chain(title.encode_utf16()).map(|u| format!("{u:04x}")).collect();
    objects.push(format!("<< /Title <{name}> /Producer (Sky Toybox) >>").into_bytes());

    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut at = Vec::with_capacity(objects.len());
    for (n, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n", n + 1).into_bytes());
        out.extend(o);
        out.extend(b"\nendobj\n");
    }
    let table = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    for a in at {
        out.extend(format!("{a:010} 00000 n \n").into_bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R /Info {info} 0 R >>\nstartxref\n{table}\n%%EOF\n", objects.len() + 1).into_bytes());
    (out, unset)
}
