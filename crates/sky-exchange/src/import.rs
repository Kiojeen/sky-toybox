//! Models made in other tools (Blender and friends) for the scene: glTF 2.0 (`.glb`,
//! `.gltf`) and Wavefront OBJ (`.obj` + `.mtl`). Pure Rust, meshes and base colour only.
//!
//! Files are read as the exporter writes them: meters, Y up, the front facing +Z (Blender's
//! glTF and OBJ exporters do this for a model facing Blender's Front view). The model comes
//! in at its real size, turned to face the app's camera like the kids, so a file exported
//! from the app comes back where it was.
use sky_data::scene::MapSurface;
use sky_data::game::mesh::SkyMesh;
use crate::EXPORT_SCALE;
use anyhow::{Context, Result, bail};
use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Decoded rgba8 image `(width, height, pixels)`, sRGB.
pub type Rgba = Arc<(u32, u32, Vec<u8>)>;

/// The file extensions [`load_model`] reads.
pub const MODEL_EXTENSIONS: [&str; 3] = ["glb", "gltf", "obj"];

/// One model ready for the scene: a single mesh in app units with one texture that holds
/// every material's colour.
#[derive(Clone, Debug)]
pub struct ImportedModel {
    pub mesh: SkyMesh,
    /// Base colour texture (material colours baked in).
    pub texture: Rgba,
    pub surface: MapSurface,
    /// Things that were skipped or approximated, for the status line.
    pub warnings: Vec<String>,
}

pub fn is_model_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| MODEL_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Reads a .glb, .gltf or .obj.
pub fn load_model(path: &Path) -> Result<ImportedModel> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut warnings = Vec::new();
    let parts = match ext.as_str() {
        "glb" | "gltf" => load_gltf(path, &mut warnings),
        "obj" => load_obj(path, &mut warnings),
        _ => bail!("{} is not a .glb, .gltf or .obj file", path.display()),
    }
    .with_context(|| format!("read {}", path.display()))?;
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    merge_parts(name, parts, warnings)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AlphaUse {
    Opaque,
    Mask,
    Blend,
}

#[derive(Clone, Debug)]
struct Material {
    /// Linear rgba.
    color: [f32; 4],
    texture: Option<Rgba>,
    alpha: AlphaUse,
}

impl Default for Material {
    fn default() -> Self {
        Self { color: [0.8, 0.8, 0.8, 1.0], texture: None, alpha: AlphaUse::Opaque }
    }
}

/// Triangles with one material, in file space (meters, Y up, +Z front). UVs have their
/// origin at the top left of the image.
#[derive(Default)]
struct Part {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
    material: Material,
}

// ---------------------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------------------

fn decode_image(bytes: &[u8]) -> Result<Rgba> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = dec.read_info()?;
        let mut buf = vec![0; reader.output_buffer_size().context("PNG too large")?];
        let info = reader.next_frame(&mut buf)?;
        let px = &buf[..info.buffer_size()];
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => px.to_vec(),
            png::ColorType::Rgb => px.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            png::ColorType::GrayscaleAlpha => px.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
            png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => bail!("unexpanded indexed PNG"),
        };
        return Ok(Arc::new((info.width, info.height, rgba)));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
        let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut dec = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(bytes), opts);
        let rgba = dec.decode().map_err(|e| anyhow::anyhow!("JPEG: {e:?}"))?;
        let info = dec.info().context("JPEG without a header")?;
        return Ok(Arc::new((info.width as u32, info.height as u32, rgba)));
    }
    bail!("only PNG and JPEG textures can be read")
}

/// `%20` and friends in a URI or MTL path.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64_decode(s: &str) -> Result<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for &c in s.as_bytes() {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let v = val(c).context("bad base64 data")?;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// A file a model refers to: as written, then (moved folders) by its name next to the model.
fn resolve_side_file(base_dir: &Path, written: &str) -> Option<PathBuf> {
    let written = percent_decode(written.trim()).replace('\\', "/");
    let direct = if Path::new(&written).is_absolute() { PathBuf::from(&written) } else { base_dir.join(&written) };
    if direct.is_file() {
        return Some(direct);
    }
    let name = Path::new(&written).file_name()?;
    [base_dir.join(name), base_dir.join("textures").join(name)].into_iter().find(|p| p.is_file())
}

// ---------------------------------------------------------------------------------------
// glTF 2.0
// ---------------------------------------------------------------------------------------

struct Gltf {
    json: serde_json::Value,
    buffers: Vec<Vec<u8>>,
    base_dir: PathBuf,
    images: HashMap<usize, Option<Rgba>>,
}

fn load_gltf(path: &Path, warnings: &mut Vec<String>) -> Result<Vec<Part>> {
    let bytes = std::fs::read(path)?;
    let (json_bytes, bin) = if bytes.starts_with(b"glTF") {
        if bytes.len() < 20 {
            bail!("truncated .glb");
        }
        let rd = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as usize;
        if rd(4) != 2 {
            bail!("glTF version {} (only 2.0 is supported)", rd(4));
        }
        let mut off = 12;
        let mut json = None;
        let mut bin = None;
        while off + 8 <= bytes.len() {
            let len = rd(off);
            let kind = rd(off + 4);
            let end = (off + 8).checked_add(len).filter(|&e| e <= bytes.len()).context("truncated .glb chunk")?;
            match kind {
                0x4E4F_534A => json = Some(&bytes[off + 8..end]),
                0x004E_4942 => bin = Some(bytes[off + 8..end].to_vec()),
                _ => {}
            }
            off = end;
        }
        (json.context("no JSON chunk")?.to_vec(), bin)
    } else {
        (bytes, None)
    };
    let json: serde_json::Value = serde_json::from_slice(&json_bytes).context("glTF JSON")?;
    let version = json["asset"]["version"].as_str().unwrap_or("2.0");
    if !version.starts_with('2') {
        bail!("glTF version {version} (only 2.0 is supported)");
    }
    for ext in json["extensionsRequired"].as_array().into_iter().flatten().filter_map(|e| e.as_str()) {
        match ext {
            "KHR_draco_mesh_compression" | "EXT_meshopt_compression" => bail!(
                "the file uses {ext} compression, which can't be read here. In Blender, export again with Compression turned off"
            ),
            "KHR_mesh_quantization" | "KHR_texture_transform" | "KHR_materials_unlit" | "KHR_lights_punctual" => {}
            other => warnings.push(format!("ignored required extension {other}")),
        }
    }
    let base_dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut buffers = Vec::new();
    let mut bin = bin;
    for (i, b) in json["buffers"].as_array().into_iter().flatten().enumerate() {
        let data = match b["uri"].as_str() {
            None if i == 0 => bin.take().context("buffer 0 has no data")?,
            None => bail!("buffer {i} has no data"),
            Some(uri) => read_uri(&base_dir, uri)?,
        };
        buffers.push(data);
    }
    let mut g = Gltf { json, buffers, base_dir, images: HashMap::new() };

    // World matrix of every node, and which are joints' parents etc.
    let nodes = g.json["nodes"].as_array().cloned().unwrap_or_default();
    let mut parent = vec![None; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for c in n["children"].as_array().into_iter().flatten().filter_map(|c| c.as_u64()) {
            if let Some(p) = parent.get_mut(c as usize) {
                *p = Some(i);
            }
        }
    }
    let local: Vec<Mat4> = nodes.iter().map(node_local_matrix).collect();
    let mut world = vec![None::<Mat4>; nodes.len()];
    fn world_of(i: usize, parent: &[Option<usize>], local: &[Mat4], world: &mut Vec<Option<Mat4>>, depth: usize) -> Mat4 {
        if let Some(m) = world[i] {
            return m;
        }
        let m = match parent[i] {
            Some(p) if depth < 256 => world_of(p, parent, local, world, depth + 1) * local[i],
            _ => local[i],
        };
        world[i] = Some(m);
        m
    }
    let world: Vec<Mat4> = (0..nodes.len()).map(|i| world_of(i, &parent, &local, &mut world, 0)).collect();

    // Nodes of the default scene (all roots when there is no scene).
    let scene_idx = g.json["scene"].as_u64().unwrap_or(0) as usize;
    let roots: Vec<usize> = match g.json["scenes"].get(scene_idx).and_then(|s| s["nodes"].as_array()) {
        Some(list) => list.iter().filter_map(|n| n.as_u64()).map(|n| n as usize).collect(),
        None => (0..nodes.len()).filter(|&i| parent[i].is_none()).collect(),
    };
    let mut in_scene = vec![false; nodes.len()];
    let mut stack = roots;
    while let Some(i) = stack.pop() {
        if i >= nodes.len() || in_scene[i] {
            continue;
        }
        in_scene[i] = true;
        stack.extend(nodes[i]["children"].as_array().into_iter().flatten().filter_map(|c| c.as_u64()).map(|c| c as usize));
    }

    let mut parts: Vec<Part> = Vec::new();
    let mut materials: HashMap<Option<usize>, Material> = HashMap::new();
    for (ni, node) in nodes.iter().enumerate() {
        let Some(mesh_idx) = node["mesh"].as_u64().filter(|_| in_scene[ni]) else {
            continue;
        };
        let mesh = g.json["meshes"][mesh_idx as usize].clone();
        // Skinned meshes sit where their joints put them (the node's own transform is not
        // used, per the glTF spec).
        let skin = node["skin"].as_u64().map(|s| g.json["skins"][s as usize].clone());
        let joint_mats: Option<Vec<Mat4>> = match &skin {
            Some(skin) => {
                let joints: Vec<usize> = skin["joints"].as_array().into_iter().flatten().filter_map(|j| j.as_u64()).map(|j| j as usize).collect();
                let ibm = match skin["inverseBindMatrices"].as_u64() {
                    Some(a) => g.read_accessor(a as usize)?,
                    None => vec![Mat4::IDENTITY.to_cols_array().to_vec(); joints.len()],
                };
                Some(
                    joints
                        .iter()
                        .enumerate()
                        .map(|(k, &j)| {
                            let w = world.get(j).copied().unwrap_or(Mat4::IDENTITY);
                            let ib = ibm.get(k).filter(|m| m.len() == 16).map(|m| Mat4::from_cols_slice(m)).unwrap_or(Mat4::IDENTITY);
                            w * ib
                        })
                        .collect(),
                )
            }
            None => None,
        };
        for prim in mesh["primitives"].as_array().into_iter().flatten() {
            let mode = prim["mode"].as_u64().unwrap_or(4);
            if !(4..=6).contains(&mode) {
                warnings.push("skipped points and lines".into());
                continue;
            }
            if prim["extensions"]["KHR_draco_mesh_compression"].is_object() {
                bail!("the file uses Draco compression, which can't be read here. In Blender, export again with Compression turned off");
            }
            let attrs = &prim["attributes"];
            let Some(pos_acc) = attrs["POSITION"].as_u64() else {
                continue;
            };
            let mut positions: Vec<Vec3> = g.read_accessor(pos_acc as usize)?.iter().map(|v| vec3_of(v)).collect();
            let n = positions.len();
            let mut normals: Vec<Vec3> = match attrs["NORMAL"].as_u64() {
                Some(a) => g.read_accessor(a as usize)?.iter().map(|v| vec3_of(v)).collect(),
                None => Vec::new(),
            };
            let mat_idx = prim["material"].as_u64().map(|m| m as usize);
            let tex_coord = mat_idx
                .and_then(|m| g.json["materials"][m]["pbrMetallicRoughness"]["baseColorTexture"]["texCoord"].as_u64())
                .unwrap_or(0);
            let uvs: Vec<Vec2> = match attrs[format!("TEXCOORD_{tex_coord}")].as_u64() {
                Some(a) => g.read_accessor(a as usize)?.iter().map(|v| Vec2::new(v[0], *v.get(1).unwrap_or(&0.0))).collect(),
                None => Vec::new(),
            };
            if attrs["COLOR_0"].is_u64() {
                warnings.push("vertex colours are not used".into());
            }
            let mut flip = false;
            match (&joint_mats, attrs["JOINTS_0"].as_u64(), attrs["WEIGHTS_0"].as_u64()) {
                (Some(jm), Some(ja), Some(wa)) => {
                    let joints = g.read_accessor(ja as usize)?;
                    let weights = g.read_accessor(wa as usize)?;
                    for i in 0..n {
                        let (Some(j), Some(w)) = (joints.get(i), weights.get(i)) else { continue };
                        let mut m = Mat4::ZERO;
                        let mut total = 0.0;
                        for k in 0..4.min(j.len()).min(w.len()) {
                            if let Some(jmat) = jm.get(j[k] as usize) {
                                m += *jmat * w[k];
                                total += w[k];
                            }
                        }
                        if total < 1e-6 {
                            continue;
                        }
                        let m = m * (1.0 / total);
                        positions[i] = m.transform_point3(positions[i]);
                        if let Some(nrm) = normals.get_mut(i) {
                            *nrm = Mat3::from_mat4(m).inverse().transpose().mul_vec3(*nrm).normalize_or_zero();
                        }
                    }
                }
                _ => {
                    let w = world[ni];
                    let nm = Mat3::from_mat4(w).inverse().transpose();
                    for p in &mut positions {
                        *p = w.transform_point3(*p);
                    }
                    for nrm in &mut normals {
                        *nrm = nm.mul_vec3(*nrm).normalize_or_zero();
                    }
                    flip = w.determinant() < 0.0;
                }
            }
            let raw_idx: Vec<u32> = match prim["indices"].as_u64() {
                Some(a) => g.read_accessor(a as usize)?.iter().map(|v| v[0] as u32).collect(),
                None => (0..n as u32).collect(),
            };
            let mut indices = triangulate(&raw_idx, mode);
            indices.retain(|&i| (i as usize) < n);
            indices.truncate(indices.len() / 3 * 3);
            if flip {
                for t in indices.as_chunks_mut::<3>().0 {
                    t.swap(1, 2);
                }
            }
            let material = match materials.get(&mat_idx) {
                Some(m) => m.clone(),
                None => {
                    let m = g.material(mat_idx, warnings);
                    materials.insert(mat_idx, m.clone());
                    m
                }
            };
            if normals.len() != n {
                normals.clear();
            }
            parts.push(Part {
                positions,
                normals,
                uvs: if uvs.len() == n { uvs } else { Vec::new() },
                indices,
                material,
            });
        }
    }
    if parts.iter().all(|p| p.indices.is_empty()) {
        bail!("no triangle meshes in the file");
    }
    Ok(parts)
}

fn read_uri(base_dir: &Path, uri: &str) -> Result<Vec<u8>> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (_, data) = rest.split_once(";base64,").context("unsupported data URI")?;
        return base64_decode(data);
    }
    let path = resolve_side_file(base_dir, uri).with_context(|| format!("missing file {uri}"))?;
    std::fs::read(&path).with_context(|| format!("read {}", path.display()))
}

fn node_local_matrix(node: &serde_json::Value) -> Mat4 {
    if let Some(m) = node["matrix"].as_array().filter(|m| m.len() == 16) {
        let v: Vec<f32> = m.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect();
        return Mat4::from_cols_slice(&v);
    }
    let f = |key: &str, default: &[f32]| -> Vec<f32> {
        node[key]
            .as_array()
            .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect())
            .filter(|v: &Vec<f32>| v.len() == default.len())
            .unwrap_or_else(|| default.to_vec())
    };
    let t = f("translation", &[0.0; 3]);
    let r = f("rotation", &[0.0, 0.0, 0.0, 1.0]);
    let s = f("scale", &[1.0; 3]);
    Mat4::from_scale_rotation_translation(
        Vec3::new(s[0], s[1], s[2]),
        Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(),
        Vec3::new(t[0], t[1], t[2]),
    )
}

fn vec3_of(v: &[f32]) -> Vec3 {
    Vec3::new(v[0], *v.get(1).unwrap_or(&0.0), *v.get(2).unwrap_or(&0.0))
}

/// Triangle list from glTF's triangles (4), strip (5) or fan (6).
fn triangulate(idx: &[u32], mode: u64) -> Vec<u32> {
    match mode {
        5 => (2..idx.len())
            .flat_map(|i| if i % 2 == 0 { [idx[i - 2], idx[i - 1], idx[i]] } else { [idx[i - 1], idx[i - 2], idx[i]] })
            .collect(),
        6 => (2..idx.len()).flat_map(|i| [idx[0], idx[i - 1], idx[i]]).collect(),
        _ => idx.to_vec(),
    }
}

impl Gltf {
    /// An accessor's elements as floats (normalized integers scaled to 0..1 / -1..1).
    fn read_accessor(&self, idx: usize) -> Result<Vec<Vec<f32>>> {
        let acc = &self.json["accessors"][idx];
        if acc.is_null() {
            bail!("missing accessor {idx}");
        }
        let count = acc["count"].as_u64().context("accessor count")? as usize;
        let comps = match acc["type"].as_str().unwrap_or("") {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT2" => 4,
            "MAT3" => 9,
            "MAT4" => 16,
            t => bail!("accessor type {t}"),
        };
        let ctype = acc["componentType"].as_u64().context("componentType")?;
        let normalized = acc["normalized"].as_bool().unwrap_or(false);
        let csize = match ctype {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            t => bail!("component type {t}"),
        };
        let read = |bytes: &[u8], at: usize| -> f32 {
            let b = &bytes[at..at + csize];
            match ctype {
                5120 => {
                    let v = b[0] as i8 as f32;
                    if normalized { (v / 127.0).max(-1.0) } else { v }
                }
                5121 => {
                    let v = b[0] as f32;
                    if normalized { v / 255.0 } else { v }
                }
                5122 => {
                    let v = i16::from_le_bytes([b[0], b[1]]) as f32;
                    if normalized { (v / 32767.0).max(-1.0) } else { v }
                }
                5123 => {
                    let v = u16::from_le_bytes([b[0], b[1]]) as f32;
                    if normalized { v / 65535.0 } else { v }
                }
                5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
                _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            }
        };
        let mut out = vec![vec![0.0f32; comps]; count];
        if let Some(bv_idx) = acc["bufferView"].as_u64() {
            let bv = &self.json["bufferViews"][bv_idx as usize];
            let buf = self
                .buffers
                .get(bv["buffer"].as_u64().unwrap_or(0) as usize)
                .context("bufferView buffer")?;
            let start = bv["byteOffset"].as_u64().unwrap_or(0) as usize + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
            let elem = comps * csize;
            let stride = bv["byteStride"].as_u64().map(|s| s as usize).filter(|&s| s >= elem).unwrap_or(elem);
            if count > 0 && start + stride * (count - 1) + elem > buf.len() {
                bail!("accessor {idx} runs past its buffer");
            }
            for (i, v) in out.iter_mut().enumerate() {
                for (k, c) in v.iter_mut().enumerate() {
                    *c = read(buf, start + i * stride + k * csize);
                }
            }
        }
        if let Some(sparse) = acc.get("sparse").filter(|s| s.is_object()) {
            let n = sparse["count"].as_u64().unwrap_or(0) as usize;
            let view_bytes = |v: &serde_json::Value| -> Result<&[u8]> {
                let bv = &self.json["bufferViews"][v["bufferView"].as_u64().context("sparse bufferView")? as usize];
                let buf = self.buffers.get(bv["buffer"].as_u64().unwrap_or(0) as usize).context("sparse buffer")?;
                let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize + v["byteOffset"].as_u64().unwrap_or(0) as usize;
                buf.get(off..).context("sparse offset")
            };
            let ib = view_bytes(&sparse["indices"])?;
            let ict = sparse["indices"]["componentType"].as_u64().unwrap_or(5125);
            let vb = view_bytes(&sparse["values"])?;
            for s in 0..n {
                let at = match ict {
                    5121 => *ib.get(s).context("sparse index")? as usize,
                    5123 => u16::from_le_bytes(ib.get(s * 2..s * 2 + 2).context("sparse index")?.try_into()?) as usize,
                    _ => u32::from_le_bytes(ib.get(s * 4..s * 4 + 4).context("sparse index")?.try_into()?) as usize,
                };
                if at >= count || vb.len() < (s + 1) * comps * csize {
                    continue;
                }
                for k in 0..comps {
                    out[at][k] = read(vb, (s * comps + k) * csize);
                }
            }
        }
        Ok(out)
    }

    fn image(&mut self, idx: usize, warnings: &mut Vec<String>) -> Option<Rgba> {
        if let Some(img) = self.images.get(&idx) {
            return img.clone();
        }
        let img = &self.json["images"][idx];
        let bytes = if let Some(bv_idx) = img["bufferView"].as_u64() {
            let bv = &self.json["bufferViews"][bv_idx as usize];
            let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
            let len = bv["byteLength"].as_u64().unwrap_or(0) as usize;
            self.buffers
                .get(bv["buffer"].as_u64().unwrap_or(0) as usize)
                .and_then(|b| b.get(off..off + len))
                .map(|b| b.to_vec())
                .context("image bufferView")
        } else if let Some(uri) = img["uri"].as_str() {
            read_uri(&self.base_dir, uri)
        } else {
            Err(anyhow::anyhow!("image without data"))
        };
        let decoded = bytes.and_then(|b| decode_image(&b));
        let out = match decoded {
            Ok(rgba) => Some(rgba),
            Err(e) => {
                let name = img["name"].as_str().or(img["uri"].as_str()).unwrap_or("texture");
                warnings.push(format!("texture {name}: {e:#}"));
                None
            }
        };
        self.images.insert(idx, out.clone());
        out
    }

    fn material(&mut self, idx: Option<usize>, warnings: &mut Vec<String>) -> Material {
        let Some(idx) = idx else {
            return Material::default();
        };
        let m = self.json["materials"][idx].clone();
        let pbr = &m["pbrMetallicRoughness"];
        let mut color = [1.0f32; 4];
        if let Some(f) = pbr["baseColorFactor"].as_array() {
            for (k, v) in f.iter().take(4).enumerate() {
                color[k] = v.as_f64().unwrap_or(1.0) as f32;
            }
        }
        let mut tex_info = pbr["baseColorTexture"].clone();
        let sg = &m["extensions"]["KHR_materials_pbrSpecularGlossiness"];
        if tex_info.is_null() && sg.is_object() {
            tex_info = sg["diffuseTexture"].clone();
            if let Some(f) = sg["diffuseFactor"].as_array() {
                for (k, v) in f.iter().take(4).enumerate() {
                    color[k] = v.as_f64().unwrap_or(1.0) as f32;
                }
            }
        }
        if tex_info["extensions"]["KHR_texture_transform"].is_object() {
            warnings.push("texture offsets/tiling (KHR_texture_transform) are ignored".into());
        }
        let texture = tex_info["index"].as_u64().and_then(|t| {
            let tex = &self.json["textures"][t as usize];
            let src = tex["source"].as_u64().or_else(|| {
                warnings.push("textures in WebP/KTX2 can't be read; export PNG or JPEG".into());
                None
            })?;
            self.image(src as usize, warnings)
        });
        let alpha = match m["alphaMode"].as_str() {
            Some("MASK") => AlphaUse::Mask,
            Some("BLEND") => AlphaUse::Blend,
            _ => AlphaUse::Opaque,
        };
        Material { color, texture, alpha }
    }
}

// ---------------------------------------------------------------------------------------
// Wavefront OBJ
// ---------------------------------------------------------------------------------------

fn load_obj(path: &Path, warnings: &mut Vec<String>) -> Result<Vec<Part>> {
    let text = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
    let base_dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut v: Vec<Vec3> = Vec::new();
    let mut vt: Vec<Vec2> = Vec::new();
    let mut vn: Vec<Vec3> = Vec::new();
    let mut materials: HashMap<String, Material> = HashMap::new();
    // Per material: corners as (v, vt, vn) triples, three per triangle.
    let mut groups: Vec<(String, Vec<[i64; 3]>)> = Vec::new();
    let mut current = String::new();
    let mut joined = String::new();
    for raw in text.lines() {
        // A trailing backslash continues the line.
        if let Some(head) = raw.strip_suffix('\\') {
            joined.push_str(head);
            joined.push(' ');
            continue;
        }
        joined.push_str(raw);
        let line = std::mem::take(&mut joined);
        let line = line.split('#').next().unwrap_or("").trim();
        let mut it = line.split_whitespace();
        let Some(tag) = it.next() else { continue };
        let nums = |it: std::str::SplitWhitespace| -> Vec<f32> { it.filter_map(|t| t.parse().ok()).collect() };
        match tag {
            "v" => {
                let p = nums(it);
                if p.len() >= 3 {
                    v.push(Vec3::new(p[0], p[1], p[2]));
                }
            }
            "vt" => {
                let p = nums(it);
                if !p.is_empty() {
                    vt.push(Vec2::new(p[0], *p.get(1).unwrap_or(&0.0)));
                }
            }
            "vn" => {
                let p = nums(it);
                if p.len() >= 3 {
                    vn.push(Vec3::new(p[0], p[1], p[2]));
                }
            }
            "f" => {
                let corners: Vec<[i64; 3]> = it
                    .map(|c| {
                        let mut s = c.split('/');
                        let mut idx = |len: usize| -> i64 {
                            match s.next().and_then(|t| t.parse::<i64>().ok()) {
                                Some(i) if i < 0 => len as i64 + i,
                                Some(i) => i - 1,
                                None => -1,
                            }
                        };
                        [idx(v.len()), idx(vt.len()), idx(vn.len())]
                    })
                    .collect();
                if corners.len() < 3 {
                    continue;
                }
                if groups.last().is_none_or(|g| g.0 != current) {
                    groups.push((current.clone(), Vec::new()));
                }
                let tris = &mut groups.last_mut().unwrap().1;
                for k in 2..corners.len() {
                    tris.extend([corners[0], corners[k - 1], corners[k]]);
                }
            }
            "usemtl" => current = line[tag.len()..].trim().to_string(),
            "mtllib" => {
                let rest = line[tag.len()..].trim();
                // File names may hold spaces; try the whole rest first, then each word.
                let mut found = false;
                for cand in std::iter::once(rest).chain(rest.split_whitespace()) {
                    if let Some(mtl) = resolve_side_file(&base_dir, cand) {
                        match load_mtl(&mtl, warnings) {
                            Ok(m) => materials.extend(m),
                            Err(e) => warnings.push(format!("{cand}: {e:#}")),
                        }
                        found = true;
                        break;
                    }
                }
                if !found {
                    warnings.push(format!("material library {rest} not found"));
                }
            }
            _ => {}
        }
    }
    // Merge groups by material and build indexed parts.
    let mut by_mat: Vec<(String, Vec<[i64; 3]>)> = Vec::new();
    for (name, tris) in groups {
        match by_mat.iter_mut().find(|(n, _)| *n == name) {
            Some((_, t)) => t.extend(tris),
            None => by_mat.push((name, tris)),
        }
    }
    let mut parts = Vec::new();
    for (name, corners) in by_mat {
        let mut part = Part { material: materials.get(&name).cloned().unwrap_or_default(), ..Default::default() };
        let mut seen: HashMap<[i64; 3], u32> = HashMap::new();
        let has_uv = corners.iter().all(|c| c[1] >= 0 && (c[1] as usize) < vt.len());
        let has_n = corners.iter().all(|c| c[2] >= 0 && (c[2] as usize) < vn.len());
        for tri in corners.chunks_exact(3) {
            if tri.iter().any(|c| c[0] < 0 || c[0] as usize >= v.len()) {
                continue;
            }
            for c in tri {
                let key = [c[0], if has_uv { c[1] } else { -1 }, if has_n { c[2] } else { -1 }];
                let id = *seen.entry(key).or_insert_with(|| {
                    part.positions.push(v[c[0] as usize]);
                    if has_uv {
                        let t = vt[c[1] as usize];
                        // OBJ puts v = 0 at the bottom of the image.
                        part.uvs.push(Vec2::new(t.x, 1.0 - t.y));
                    }
                    if has_n {
                        part.normals.push(vn[c[2] as usize]);
                    }
                    (part.positions.len() - 1) as u32
                });
                part.indices.push(id);
            }
        }
        if !part.indices.is_empty() {
            parts.push(part);
        }
    }
    if parts.is_empty() {
        bail!("no faces in the file");
    }
    Ok(parts)
}

fn load_mtl(path: &Path, warnings: &mut Vec<String>) -> Result<HashMap<String, Material>> {
    let text = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
    let base_dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut out: HashMap<String, Material> = HashMap::new();
    let mut cur: Option<String> = None;
    let mut textures: HashMap<PathBuf, Option<Rgba>> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        let mut it = line.split_whitespace();
        let Some(tag) = it.next() else { continue };
        let rest = line[tag.len()..].trim();
        if tag == "newmtl" {
            cur = Some(rest.to_string());
            out.insert(rest.to_string(), Material { color: [0.8, 0.8, 0.8, 1.0], ..Default::default() });
            continue;
        }
        let Some(m) = cur.as_ref().and_then(|c| out.get_mut(c)) else { continue };
        let nums: Vec<f32> = it.filter_map(|t| t.parse().ok()).collect();
        match tag {
            "Kd" if nums.len() >= 3 => m.color[..3].copy_from_slice(&nums[..3]),
            "d" if !nums.is_empty() => {
                m.color[3] = nums[0];
                if nums[0] < 0.999 {
                    m.alpha = AlphaUse::Blend;
                }
            }
            "Tr" if !nums.is_empty() => {
                m.color[3] = 1.0 - nums[0];
                if nums[0] > 0.001 {
                    m.alpha = AlphaUse::Blend;
                }
            }
            "map_Kd" | "map_d" => {
                let file = mtl_map_file(rest);
                let Some(p) = resolve_side_file(&base_dir, &file) else {
                    warnings.push(format!("texture {file} not found"));
                    continue;
                };
                let img = textures
                    .entry(p.clone())
                    .or_insert_with(|| match std::fs::read(&p).map_err(anyhow::Error::from).and_then(|b| decode_image(&b)) {
                        Ok(i) => Some(i),
                        Err(e) => {
                            warnings.push(format!("texture {file}: {e:#}"));
                            None
                        }
                    })
                    .clone();
                if tag == "map_Kd" {
                    m.texture = img;
                } else if m.alpha == AlphaUse::Opaque {
                    m.alpha = AlphaUse::Mask;
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The file name of an MTL map statement, after its options (`-s 1 1 1`, `-bm 0.5`, …).
fn mtl_map_file(rest: &str) -> String {
    let words: Vec<&str> = rest.split_whitespace().collect();
    let mut i = 0;
    while i < words.len() && words[i].starts_with('-') {
        let args = match words[i] {
            "-o" | "-s" | "-t" => 3,
            "-mm" => 2,
            "-blendu" | "-blendv" | "-cc" | "-clamp" | "-bm" | "-boost" | "-texres" | "-imfchan" | "-type" => 1,
            _ => 1,
        };
        i += 1;
        // Up to `args` numbers (or on/off) follow.
        let mut k = 0;
        while k < args && i < words.len() && (words[i].parse::<f32>().is_ok() || matches!(words[i], "on" | "off") || args == 1) {
            i += 1;
            k += 1;
        }
    }
    words[i.min(words.len())..].join(" ")
}

// ---------------------------------------------------------------------------------------
// One mesh, one texture
// ---------------------------------------------------------------------------------------

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// A material's texture with its colour factor multiplied in (or a small swatch of the colour).
fn material_pixels(m: &Material) -> (u32, u32, Vec<u8>) {
    let f = m.color;
    let tinted = |px: &[u8]| -> [u8; 4] {
        let c = |k: usize| (linear_to_srgb(srgb_to_linear(px[k] as f32 / 255.0) * f[k]) * 255.0).round() as u8;
        [c(0), c(1), c(2), (px[3] as f32 * f[3].clamp(0.0, 1.0)).round() as u8]
    };
    match &m.texture {
        Some(t) if t.2.len() >= (t.0 * t.1 * 4) as usize && t.0 > 0 && t.1 > 0 => {
            if f.iter().all(|&v| (v - 1.0).abs() < 1e-4) {
                (t.0, t.1, t.2.clone())
            } else {
                (t.0, t.1, t.2.chunks_exact(4).flat_map(tinted).collect())
            }
        }
        _ => (4, 4, [255u8; 4].iter().cycle().take(64).copied().collect::<Vec<u8>>().chunks_exact(4).flat_map(tinted).collect()),
    }
}

/// How the whole model is drawn: blended if a material really fades, cut out if one only
/// has holes (Blender writes BLEND for any texture alpha, and blending a whole model sorts
/// badly), else opaque.
fn model_surface<'a>(mats: impl Iterator<Item = &'a Material>) -> MapSurface {
    let mut surface = MapSurface::Opaque;
    for m in mats {
        let alphas = m.texture.as_ref().map(|t| t.2.chunks_exact(4).map(|p| p[3]));
        let (holes, fades) = match alphas {
            Some(a) => a.fold((false, false), |(h, f), v| (h || v < 128, f || (13..=242).contains(&v))),
            None => (false, false),
        };
        let fades = fades || m.color[3] < 0.95;
        let this = match m.alpha {
            AlphaUse::Opaque => MapSurface::Opaque,
            AlphaUse::Blend if fades => MapSurface::Blended,
            AlphaUse::Blend | AlphaUse::Mask if holes || fades => MapSurface::Cutout,
            AlphaUse::Blend | AlphaUse::Mask => MapSurface::Opaque,
        };
        surface = match (surface, this) {
            (MapSurface::Blended, _) | (_, MapSurface::Blended) => MapSurface::Blended,
            (MapSurface::Cutout, _) | (_, MapSurface::Cutout) => MapSurface::Cutout,
            _ => MapSurface::Opaque,
        };
    }
    surface
}

/// Largest side of one material's picture inside a multi-material texture.
const ATLAS_TILE_MAX: u32 = 1024;
const ATLAS_PAD: u32 = 2;

fn merge_parts(name: &str, parts: Vec<Part>, mut warnings: Vec<String>) -> Result<ImportedModel> {
    let parts: Vec<Part> = parts.into_iter().filter(|p| !p.indices.is_empty()).collect();
    if parts.is_empty() {
        bail!("no triangles to import");
    }
    // One picture per distinct material (by its texture and colour).
    let mut mats: Vec<Material> = Vec::new();
    let mut part_mat: Vec<usize> = Vec::new();
    for p in &parts {
        let same = |m: &Material| {
            m.color == p.material.color
                && match (&m.texture, &p.material.texture) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        };
        match mats.iter().position(same) {
            Some(i) => part_mat.push(i),
            None => {
                mats.push(p.material.clone());
                part_mat.push(mats.len() - 1);
            }
        }
    }
    let surface = model_surface(parts.iter().map(|p| &p.material));
    // A single material keeps its texture and UVs (tiling works); several share an atlas.
    let pictures: Vec<(u32, u32, Vec<u8>)> = mats.iter().map(material_pixels).collect();
    let (texture, rects): ((u32, u32, Vec<u8>), Vec<Option<[f32; 4]>>) = if pictures.len() == 1 {
        (pictures.into_iter().next().unwrap(), vec![None])
    } else {
        let (atlas, rects) = pack_atlas(&pictures);
        (atlas, rects.into_iter().map(Some).collect())
    };

    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uv0 = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut clamped_tiling = false;
    let mut computed_normals = false;
    for (p, &mi) in parts.iter().zip(&part_mat) {
        let base = positions.len() as u32;
        let n = p.positions.len();
        // File space → app: half a turn about Y, meters → app units.
        positions.extend(p.positions.iter().map(|v| Vec3::new(-v.x, v.y, -v.z) / EXPORT_SCALE));
        if p.normals.len() == n {
            normals.extend(p.normals.iter().map(|v| Vec3::new(-v.x, v.y, -v.z).normalize_or(Vec3::Y)));
        } else {
            normals.extend(smooth_normals(&p.positions, &p.indices).into_iter().map(|v| Vec3::new(-v.x, v.y, -v.z)));
            computed_normals = true;
        }
        let uvs: Vec<Vec2> = if p.uvs.len() == n { p.uvs.clone() } else { vec![Vec2::splat(0.5); n] };
        match rects[mi] {
            None => {
                uv0.extend(uvs);
                indices.extend(p.indices.iter().map(|i| base + i));
            }
            Some(r) => {
                // Each triangle's UVs are moved into the material's rectangle. A triangle
                // whose UVs stay inside one repeat of the texture keeps its look; corners
                // shared by triangles in different repeats get their own copy.
                let mut placed: HashMap<(u32, i32, i32), u32> = HashMap::new();
                let mut extra_pos = Vec::new();
                for t in p.indices.as_chunks::<3>().0 {
                    let c = (uvs[t[0] as usize] + uvs[t[1] as usize] + uvs[t[2] as usize]) / 3.0;
                    let cell = c.floor();
                    for &i in t {
                        let local = uvs[i as usize] - cell;
                        if local.x < -0.01 || local.x > 1.01 || local.y < -0.01 || local.y > 1.01 {
                            clamped_tiling = true;
                        }
                        let local = local.clamp(Vec2::ZERO, Vec2::ONE);
                        let key = (i, cell.x as i32, cell.y as i32);
                        let id = *placed.entry(key).or_insert_with(|| {
                            extra_pos.push((i, Vec2::new(r[0] + local.x * r[2], r[1] + local.y * r[3])));
                            (extra_pos.len() - 1) as u32
                        });
                        indices.push(base + id);
                    }
                }
                // Rebuild this part's vertex block from the placed corners.
                positions.truncate(base as usize);
                normals.truncate(base as usize);
                for (i, uv) in extra_pos {
                    positions.push(Vec3::new(-p.positions[i as usize].x, p.positions[i as usize].y, -p.positions[i as usize].z) / EXPORT_SCALE);
                    let nrm = if p.normals.len() == n {
                        p.normals[i as usize]
                    } else {
                        smooth_normal_at(&p.positions, &p.indices, i)
                    };
                    normals.push(Vec3::new(-nrm.x, nrm.y, -nrm.z).normalize_or(Vec3::Y));
                    uv0.push(uv);
                }
            }
        }
    }
    if clamped_tiling {
        warnings.push("textures that repeat across a face were clamped (several materials share one texture here)".into());
    }
    if computed_normals {
        warnings.push("the file had no normals; smooth normals were made".into());
    }
    let (mut bmin, mut bmax) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for p in &positions {
        bmin = bmin.min(*p);
        bmax = bmax.max(*p);
    }
    if !bmin.is_finite() || !bmax.is_finite() {
        bail!("the model has no usable vertices");
    }
    let n = positions.len();
    warnings.sort();
    warnings.dedup();
    Ok(ImportedModel {
        mesh: SkyMesh {
            name: name.to_string(),
            bbox_min: bmin,
            bbox_max: bmax,
            positions,
            normals,
            ao: vec![1.0; n],
            uv0,
            uv1: Vec::new(),
            uv2: Vec::new(),
            uv3: Vec::new(),
            bone_indices: Vec::new(),
            bone_weights: Vec::new(),
            indices,
            bones: Vec::new(),
            markers: Vec::new(),
            skeleton_tail: Vec::new(),
        },
        texture: Arc::new(texture),
        surface,
        warnings,
    })
}

fn smooth_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        let face = (b - a).cross(c - a);
        for &i in t {
            acc[i as usize] += face;
        }
    }
    acc.into_iter().map(|n| n.normalize_or(Vec3::Y)).collect()
}

fn smooth_normal_at(positions: &[Vec3], indices: &[u32], v: u32) -> Vec3 {
    let mut acc = Vec3::ZERO;
    for t in indices.as_chunks::<3>().0.iter().filter(|t| t.contains(&v)) {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        acc += (b - a).cross(c - a);
    }
    acc.normalize_or(Vec3::Y)
}

/// Packs pictures into rows of one texture (each scaled down to [`ATLAS_TILE_MAX`] and
/// framed by its own edge pixels). Returns the texture and each picture's UV rectangle
/// `[u, v, width, height]`.
fn pack_atlas(pictures: &[(u32, u32, Vec<u8>)]) -> ((u32, u32, Vec<u8>), Vec<[f32; 4]>) {
    let sized: Vec<(u32, u32, Vec<u8>)> = pictures
        .iter()
        .map(|(w, h, px)| {
            let scale = (ATLAS_TILE_MAX as f32 / (*w).max(*h) as f32).min(1.0);
            if scale >= 1.0 {
                return (*w, *h, px.clone());
            }
            let (nw, nh) = (((*w as f32) * scale).max(1.0) as u32, ((*h as f32) * scale).max(1.0) as u32);
            let mut out = Vec::with_capacity((nw * nh * 4) as usize);
            for y in 0..nh {
                for x in 0..nw {
                    let sx = (x * w / nw).min(w - 1);
                    let sy = (y * h / nh).min(h - 1);
                    let o = ((sy * w + sx) * 4) as usize;
                    out.extend_from_slice(&px[o..o + 4]);
                }
            }
            (nw, nh, out)
        })
        .collect();
    let widest = sized.iter().map(|p| p.0 + 2 * ATLAS_PAD).max().unwrap_or(1);
    let area: u32 = sized.iter().map(|p| (p.0 + 2 * ATLAS_PAD) * (p.1 + 2 * ATLAS_PAD)).sum();
    let width = widest.max((area as f32).sqrt().ceil() as u32).next_power_of_two();
    // Shelf packing, tallest first.
    let mut order: Vec<usize> = (0..sized.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sized[i].1));
    let mut spots = vec![(0u32, 0u32); sized.len()];
    let (mut x, mut y, mut row_h) = (0u32, 0u32, 0u32);
    for &i in &order {
        let (w, h) = (sized[i].0 + 2 * ATLAS_PAD, sized[i].1 + 2 * ATLAS_PAD);
        if x + w > width {
            x = 0;
            y += row_h;
            row_h = 0;
        }
        spots[i] = (x, y);
        x += w;
        row_h = row_h.max(h);
    }
    let height = y + row_h;
    let mut px = vec![0u8; (width * height * 4) as usize];
    let mut rects = Vec::with_capacity(sized.len());
    for (i, (w, h, src)) in sized.iter().enumerate() {
        let (ox, oy) = spots[i];
        for ty in 0..h + 2 * ATLAS_PAD {
            for tx in 0..w + 2 * ATLAS_PAD {
                let sx = tx.saturating_sub(ATLAS_PAD).min(w - 1);
                let sy = ty.saturating_sub(ATLAS_PAD).min(h - 1);
                let s = ((sy * w + sx) * 4) as usize;
                let d = (((oy + ty) * width + ox + tx) * 4) as usize;
                px[d..d + 4].copy_from_slice(&src[s..s + 4]);
            }
        }
        // Inset half a pixel so filtering stays inside the picture.
        rects.push([
            (ox + ATLAS_PAD) as f32 / width as f32 + 0.5 / width as f32,
            (oy + ATLAS_PAD) as f32 / height as f32 + 0.5 / height as f32,
            (*w as f32 - 1.0) / width as f32,
            (*h as f32 - 1.0) / height as f32,
        ]);
    }
    ((width, height, px), rects)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_percent_decoding() {
        assert_eq!(base64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(base64_decode("AAEC").unwrap(), vec![0, 1, 2]);
        assert_eq!(percent_decode("My%20Kid.bin"), "My Kid.bin");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(mtl_map_file("-s 1 1 1 -bm 0.5 textures/My Wood.png"), "textures/My Wood.png");
        assert_eq!(mtl_map_file("wood.png"), "wood.png");
    }

    /// Prints what each model in `$SKY_IMPORT_PROBE` reads as (manual check).
    #[test]
    fn probe_import_dir() {
        let Ok(dir) = std::env::var("SKY_IMPORT_PROBE") else {
            eprintln!("SKIPPED probe_import_dir: set SKY_IMPORT_PROBE to a folder of models");
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| is_model_file(p)).collect();
        files.sort();
        for f in files {
            match load_model(&f) {
                Ok(m) => {
                    let s = m.mesh.bbox_max - m.mesh.bbox_min;
                    eprintln!(
                        "{}: verts {} tris {} bbox {:?}..{:?} size(m) {:.2} {:.2} {:.2} tex {}x{} {:?} warn {:?}",
                        f.file_name().unwrap().to_string_lossy(),
                        m.mesh.positions.len(),
                        m.mesh.indices.len() / 3,
                        m.mesh.bbox_min,
                        m.mesh.bbox_max,
                        s.x * EXPORT_SCALE,
                        s.y * EXPORT_SCALE,
                        s.z * EXPORT_SCALE,
                        m.texture.0,
                        m.texture.1,
                        m.surface,
                        m.warnings
                    );
                    if let Ok(out) = std::env::var("SKY_IMPORT_TEX_OUT") {
                        let name = format!("{out}/{}.png", f.file_name().unwrap().to_string_lossy());
                        let file = std::fs::File::create(&name).unwrap();
                        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), m.texture.0, m.texture.1);
                        enc.set_color(png::ColorType::Rgba);
                        enc.set_depth(png::BitDepth::Eight);
                        enc.write_header().unwrap().write_image_data(&m.texture.2).unwrap();
                    }
                }
                Err(e) => eprintln!("{}: ERROR {e:#}", f.display()),
            }
        }
    }
}
