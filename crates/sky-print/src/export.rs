//! Files for slicers: STL, 3MF and OBJ. All Z up, in millimetres, standing on z = 0.

use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::beds;
use crate::job::Figure;
use crate::mesh::TriMesh;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Format {
    /// Shape, colours and one object per piece; understood by every current slicer.
    #[default]
    ThreeMf,
    /// Shape only.
    Stl,
    /// Shape with a colour per vertex.
    Obj,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::ThreeMf, Format::Stl, Format::Obj];

    pub fn label(self) -> &'static str {
        match self {
            Format::ThreeMf => "3MF",
            Format::Stl => "STL",
            Format::Obj => "OBJ",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::ThreeMf => "3mf",
            Format::Stl => "stl",
            Format::Obj => "obj",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    pub format: Format,
    /// Width and depth of the plate the pieces are laid out on.
    pub bed: [f32; 2],
    /// STL and OBJ: one file per piece (`name_1.stl`, …) instead of all pieces in one.
    pub separate: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self { format: Format::ThreeMf, bed: [256.0, 256.0], separate: false }
    }
}

/// Writes the figure to `path` and returns the files made.
pub fn write(figure: &Figure, path: &Path, s: &ExportSettings) -> anyhow::Result<Vec<PathBuf>> {
    anyhow::ensure!(!figure.pieces.is_empty(), "There is nothing to export");
    let path = path.with_extension(s.format.extension());
    if s.separate && figure.pieces.len() > 1 && s.format != Format::ThreeMf {
        let stem = path.file_stem().and_then(|n| n.to_str()).unwrap_or("figure").to_string();
        let mut out = Vec::new();
        for (i, p) in figure.pieces.iter().enumerate() {
            let file = path.with_file_name(format!("{stem}_{}.{}", i + 1, s.format.extension()));
            let parts = [(p.name.as_str(), &p.mesh, Vec2::ZERO)];
            std::fs::write(&file, if s.format == Format::Stl { stl(&parts) } else { obj(&parts) })?;
            out.push(file);
        }
        return Ok(out);
    }
    let bytes = bytes(figure, s)?;
    std::fs::write(&path, bytes)?;
    Ok(vec![path])
}

/// The same file in memory.
pub fn bytes(figure: &Figure, s: &ExportSettings) -> anyhow::Result<Vec<u8>> {
    let sizes: Vec<Vec3> = figure
        .pieces
        .iter()
        .map(|p| {
            let (lo, hi) = p.mesh.bounds();
            hi - lo
        })
        .collect();
    // Too much for one plate: still side by side, in a long row the slicer can sort out.
    let spots = beds::arrange(&sizes, s.bed[0], s.bed[1]).or_else(|| beds::arrange(&sizes, f32::MAX, f32::MAX)).unwrap_or_default();
    let parts: Vec<(&str, &TriMesh, Vec2)> =
        figure.pieces.iter().zip(&spots).map(|(p, at)| (p.name.as_str(), &p.mesh, *at)).collect();
    match s.format {
        Format::Stl => Ok(stl(&parts)),
        Format::Obj => Ok(obj(&parts)),
        Format::ThreeMf => threemf(&parts, figure.palette.as_ref().map(|p| p.colors.as_slice()), Vec2::from(s.bed) / 2.0),
    }
}

type Part<'a> = (&'a str, &'a TriMesh, Vec2);

fn stl(parts: &[Part]) -> Vec<u8> {
    let count: usize = parts.iter().map(|p| p.1.triangles.len()).sum();
    let mut out = Vec::with_capacity(84 + count * 50);
    out.resize(80, b' ');
    // Not "solid …": readers take that for the text variant.
    let title = b"Binary STL, millimetres, Z up, by Sky Toybox";
    out[..title.len()].copy_from_slice(title);
    out.extend((count as u32).to_le_bytes());
    for (_, mesh, at) in parts {
        for t in 0..mesh.triangles.len() {
            let n = mesh.cross(t).normalize_or_zero();
            for p in [n].into_iter().chain(mesh.corners(t).map(|p| p + at.extend(0.0))) {
                for v in p.to_array() {
                    out.extend(v.to_le_bytes());
                }
            }
            out.extend([0, 0]);
        }
    }
    out
}

/// A vertex and its colour.
type Painted = (Vec3, [u8; 3]);
/// Colours around a vertex with the area each covers.
type Votes = Vec<([u8; 3], f32)>;

/// Vertices with colours and the triangles over them. Letters, stand and figure get their own
/// vertices where they meet, so that a name keeps sharp colour edges on the stand's long triangles;
/// the doubles share exact positions, which every slicer joins.
fn colored(mesh: &TriMesh) -> (Vec<Painted>, Vec<[u32; 3]>) {
    let mut ids: HashMap<(u32, u8), u32> = HashMap::new();
    let mut points: Vec<(Vec3, Votes)> = Vec::with_capacity(mesh.positions.len());
    let triangles = (0..mesh.triangles.len())
        .map(|t| {
            let (color, area) = (mesh.colors[t], mesh.cross(t).length());
            mesh.triangles[t].map(|i| {
                let id = *ids.entry((i, mesh.regions[t] as u8)).or_insert_with(|| {
                    points.push((mesh.positions[i as usize], Vec::new()));
                    points.len() as u32 - 1
                });
                let votes = &mut points[id as usize].1;
                match votes.iter_mut().find(|v| v.0 == color) {
                    Some(v) => v.1 += area,
                    None => votes.push((color, area)),
                }
                id
            })
        })
        .collect();
    let most = |v: Votes| v.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|b| b.0).unwrap_or([200; 3]);
    (points.into_iter().map(|(p, v)| (p, most(v))).collect(), triangles)
}

fn obj(parts: &[Part]) -> Vec<u8> {
    let mut out = String::from("# Sky Toybox, millimetres, Z up, colours per vertex\n");
    let mut base = 1;
    for (name, mesh, at) in parts {
        let _ = writeln!(out, "o {}", name.replace(char::is_whitespace, "_"));
        let (points, triangles) = colored(mesh);
        for (p, c) in &points {
            let c = c.map(|v| v as f32 / 255.0);
            let p = *p + at.extend(0.0);
            let _ = writeln!(out, "v {} {} {} {:.4} {:.4} {:.4}", p.x, p.y, p.z, c[0], c[1], c[2]);
        }
        for t in &triangles {
            let _ = writeln!(out, "f {} {} {}", t[0] + base, t[1] + base, t[2] + base);
        }
        base += points.len() as u32;
    }
    out.into_bytes()
}

/// Filament number (from 1) in the painting code PrusaSlicer stores per triangle.
fn paint_code(n: usize) -> String {
    match n {
        0 => String::new(),
        1 | 2 => format!("{:X}", n << 2),
        n => format!("{:X}C", (n - 3).min(14)),
    }
}

fn threemf(parts: &[Part], palette: Option<&[[u8; 3]]>, middle: Vec2) -> anyhow::Result<Vec<u8>> {
    let mut xml = String::with_capacity(parts.iter().map(|p| p.1.triangles.len() * 70).sum::<usize>() + 4096);
    xml.push_str(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"en-GB\" \
         xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\" \
         xmlns:m=\"http://schemas.microsoft.com/3dmanufacturing/material/2015/02\" \
         xmlns:slic3rpe=\"http://schemas.slic3r.org/3mf/2017/06\">\n \
         <metadata name=\"Application\">Sky Toybox</metadata>\n",
    );
    if palette.is_some() {
        xml.push_str(" <metadata name=\"slic3rpe:MmPaintingVersion\">1</metadata>\n");
    }
    xml.push_str(" <resources>\n");
    let hex = |c: &[u8; 3]| format!("#{:02X}{:02X}{:02X}FF", c[0], c[1], c[2]);
    // Few colours are filaments; many are a colour list. Both use resource number 1.
    let mut number: HashMap<[u8; 3], usize> = HashMap::new();
    if let Some(p) = palette {
        xml.push_str("  <basematerials id=\"1\">\n");
        for (i, c) in p.iter().enumerate() {
            number.insert(*c, i);
            let _ = writeln!(xml, "   <base name=\"Filament {}\" displaycolor=\"{}\"/>", i + 1, hex(c));
        }
        xml.push_str("  </basematerials>\n");
    } else {
        xml.push_str("  <m:colorgroup id=\"1\">\n");
        for (_, mesh, _) in parts {
            for c in &mesh.colors {
                let next = number.len();
                number.entry(*c).or_insert_with(|| {
                    let _ = writeln!(xml, "   <m:color color=\"{}\"/>", hex(c));
                    next
                });
            }
        }
        xml.push_str("  </m:colorgroup>\n");
    }
    for (k, (name, mesh, _)) in parts.iter().enumerate() {
        let common = number.get(mesh.colors.first().unwrap_or(&[0; 3])).copied().unwrap_or(0);
        let _ = writeln!(
            xml,
            "  <object id=\"{}\" type=\"model\" name=\"{}\" pid=\"1\" pindex=\"{common}\">\n   <mesh>\n    <vertices>",
            k + 2,
            escape(name)
        );
        for p in &mesh.positions {
            let _ = writeln!(xml, "     <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", p.x, p.y, p.z);
        }
        xml.push_str("    </vertices>\n    <triangles>\n");
        for (t, c) in mesh.triangles.iter().zip(&mesh.colors) {
            let i = number.get(c).copied().unwrap_or(0);
            let _ = write!(xml, "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\" pid=\"1\" p1=\"{i}\"", t[0], t[1], t[2]);
            if palette.is_some() {
                let _ = write!(xml, " slic3rpe:mmu_segmentation=\"{}\"", paint_code(i + 1));
            }
            xml.push_str("/>\n");
        }
        xml.push_str("    </triangles>\n   </mesh>\n  </object>\n");
    }
    xml.push_str(" </resources>\n <build>\n");
    for (k, (_, _, at)) in parts.iter().enumerate() {
        let p = *at + middle;
        let _ = writeln!(xml, "  <item objectid=\"{}\" transform=\"1 0 0 0 1 0 0 0 1 {} {} 0\"/>", k + 2, p.x, p.y);
    }
    xml.push_str(" </build>\n</model>\n");
    let types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                 <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/></Types>\n";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/></Relationships>\n";
    zip(&[("[Content_Types].xml", types.as_bytes()), ("_rels/.rels", rels.as_bytes()), ("3D/3dmodel.model", xml.as_bytes())])
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A plain ZIP archive, deflated.
fn zip(files: &[(&str, &[u8])]) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut index = Vec::new();
    for (name, data) in files {
        let start = u32::try_from(out.len())?;
        let packed = miniz_oxide::deflate::compress_to_vec(data, 5);
        // Version 2.0, method 8, 1 January 1980: the same input gives the same file.
        let mut head = Vec::new();
        for v in [20u16, 0, 8, 0, 0x21] {
            head.extend(v.to_le_bytes());
        }
        for v in [crc32fast::hash(data), u32::try_from(packed.len())?, u32::try_from(data.len())?] {
            head.extend(v.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(packed);
        index.extend(b"PK\x01\x02\x14\x00");
        index.extend(&head);
        index.extend([0u8; 10]);
        index.extend(start.to_le_bytes());
        index.extend(name.as_bytes());
    }
    let at = u32::try_from(out.len())?;
    out.extend(&index);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        out.extend((files.len() as u16).to_le_bytes());
    }
    out.extend((index.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_have_the_right_shape() {
        let m = TriMesh::cuboid(Vec3::ZERO, Vec3::ONE);
        let parts = [("A & B", &m, Vec2::new(5.0, 0.0))];
        let s = stl(&parts);
        assert_eq!(s.len(), 84 + 12 * 50);
        assert!(!s.starts_with(b"solid"));
        let o = String::from_utf8(obj(&parts)).unwrap();
        assert_eq!(o.lines().filter(|l| l.starts_with("v ")).count(), 8);
        assert_eq!(o.lines().filter(|l| l.starts_with("f ")).count(), 12);
        let z = threemf(&parts, Some(&[[200; 3]]), Vec2::ZERO).unwrap();
        assert!(z.starts_with(b"PK\x03\x04") && z.windows(4).any(|w| w == b"PK\x05\x06"));
        assert_eq!([1, 2, 3, 4, 5].map(paint_code), ["4", "8", "0C", "1C", "2C"]);
    }
}
