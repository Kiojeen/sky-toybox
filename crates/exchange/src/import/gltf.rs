//! glTF 2.0, in one file or several.

use super::images::{base64_decode, decode_image, resolve_side_file};
use super::moves::{Joint, Recorded};
use super::{AlphaUse, Material, Part, Rgba};
use crate::space::unscaled;
use data::kid::motion::{MAX_FRAMES, RATE};
use anyhow::{Context, Result, bail};
use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) struct Gltf {
    pub(super) json: serde_json::Value,
    buffers: Vec<Vec<u8>>,
    base_dir: PathBuf,
    images: HashMap<usize, Option<Rgba>>,
}

/// The file's JSON and buffers.
pub(super) fn open(path: &Path, warnings: &mut Vec<String>) -> Result<Gltf> {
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
    Ok(Gltf { json, buffers, base_dir, images: HashMap::new() })
}

pub(super) fn load_gltf(path: &Path, warnings: &mut Vec<String>) -> Result<Vec<Part>> {
    let mut g = open(path, warnings)?;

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

pub(super) fn read_uri(base_dir: &Path, uri: &str) -> Result<Vec<u8>> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (_, data) = rest.split_once(";base64,").context("unsupported data URI")?;
        return base64_decode(data);
    }
    let path = resolve_side_file(base_dir, uri).with_context(|| format!("missing file {uri}"))?;
    std::fs::read(&path).with_context(|| format!("read {}", path.display()))
}

pub(super) fn node_local_matrix(node: &serde_json::Value) -> Mat4 {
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

pub(super) fn vec3_of(v: &[f32]) -> Vec3 {
    Vec3::new(v[0], *v.get(1).unwrap_or(&0.0), *v.get(2).unwrap_or(&0.0))
}

/// Triangle list from glTF's triangles (4), strip (5) or fan (6).
pub(super) fn triangulate(idx: &[u32], mode: u64) -> Vec<u32> {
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
    pub(super) fn read_accessor(&self, idx: usize) -> Result<Vec<Vec<f32>>> {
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

/// More animations in one file than anyone makes by hand.
const MAX_ANIMATIONS: usize = 200;

struct Curve {
    times: Vec<f32>,
    values: Vec<Vec<f32>>,
    step: bool,
}

impl Curve {
    /// The values around a moment, and how far between them it is.
    fn at(&self, t: f32) -> Option<(&[f32], &[f32], f32)> {
        let last = self.times.len().checked_sub(1)?;
        let i = self.times.partition_point(|k| *k <= t);
        let (a, b) = (i.saturating_sub(1), i.min(last));
        let span = self.times[b] - self.times[a];
        let u = if self.step || span <= 1e-6 { 0.0 } else { ((t - self.times[a]) / span).clamp(0.0, 1.0) };
        Some((self.values.get(a)?, self.values.get(b)?, u))
    }
}

/// The skeleton of a file in the pose its mesh was bound in, and its animations.
pub(super) fn recordings(path: &Path) -> Result<(Vec<Joint>, Vec<Recorded>)> {
    let g = open(path, &mut Vec::new())?;
    let nodes = g.json["nodes"].as_array().cloned().unwrap_or_default();
    let mut parent = vec![None; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for c in n["children"].as_array().into_iter().flatten().filter_map(|c| c.as_u64()) {
            if let Some(p) = parent.get_mut(c as usize) {
                *p = Some(i);
            }
        }
    }
    // Parents first; a node in a circle is left out of every chain.
    let mut order: Vec<usize> = (0..nodes.len()).filter(|i| parent[*i].is_none()).collect();
    let mut k = 0;
    while k < order.len() {
        let i = order[k];
        order.extend((0..nodes.len()).filter(|c| parent[*c] == Some(i)));
        k += 1;
    }
    let chain = |local: &[Mat4]| -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; nodes.len()];
        for &i in &order {
            world[i] = parent[i].map_or(Mat4::IDENTITY, |p| world[p]) * local[i];
        }
        world
    };
    let local: Vec<Mat4> = nodes.iter().map(node_local_matrix).collect();
    let mut rest = chain(&local);
    let as_posed = rest.clone();
    for n in &nodes {
        let Some(skin) = n["skin"].as_u64().map(|s| &g.json["skins"][s as usize]) else { continue };
        let Some(ibm) = skin["inverseBindMatrices"].as_u64() else { continue };
        let ibm = g.read_accessor(ibm as usize)?;
        let joints: Vec<usize> = skin["joints"].as_array().into_iter().flatten().filter_map(|j| j.as_u64()).map(|j| j as usize).collect();
        for (j, m) in joints.iter().zip(&ibm) {
            let bind = if m.len() == 16 { Mat4::from_cols_slice(m).inverse() } else { continue };
            if *j < rest.len() && bind.is_finite() {
                rest[*j] = bind;
            }
        }
        // The bind pose is stored in the mesh's space. Where that lies on its side compared with
        // the joints, its axes are those of the skeleton's own root.
        if let Some(root) = joints.first().copied().filter(|j| *j < rest.len())
            && let Some(up) = parent[root]
        {
            let turned = Quat::from_mat4(&rest[root]).angle_between(Quat::from_mat4(&as_posed[root]));
            let frame = Mat4::from_quat(Quat::from_mat4(&as_posed[up]).normalize());
            let righted = Quat::from_mat4(&(frame * rest[root])).angle_between(Quat::from_mat4(&as_posed[root]));
            if turned > 1.0 && righted < turned * 0.5 {
                for &j in &joints {
                    if let Some(r) = rest.get_mut(j) {
                        *r = frame * *r;
                    }
                }
            }
        }
    }
    let joints: Vec<Joint> = (0..nodes.len())
        .map(|i| Joint {
            name: nodes[i]["name"].as_str().unwrap_or("").to_owned(),
            parent: parent[i],
            place: rest[i].w_axis.truncate(),
            turn: Quat::from_mat4(&unscaled(rest[i])).normalize(),
        })
        .collect();

    let mut out = Vec::new();
    for a in g.json["animations"].as_array().into_iter().flatten().take(MAX_ANIMATIONS) {
        let mut curves: Vec<(usize, u8, Curve)> = Vec::new();
        for c in a["channels"].as_array().into_iter().flatten() {
            let Some(node) = c["target"]["node"].as_u64().map(|n| n as usize).filter(|n| *n < nodes.len()) else { continue };
            let what = match c["target"]["path"].as_str() {
                Some("translation") => 0,
                Some("rotation") => 1,
                Some("scale") => 2,
                _ => continue,
            };
            let s = &a["samplers"][c["sampler"].as_u64().unwrap_or(u64::MAX) as usize];
            let (Some(input), Some(output)) = (s["input"].as_u64(), s["output"].as_u64()) else { bail!("an animation lacks its keys") };
            let times: Vec<f32> = g.read_accessor(input as usize)?.iter().map(|v| v[0]).collect();
            let mut values = g.read_accessor(output as usize)?;
            let kind = s["interpolation"].as_str().unwrap_or("LINEAR");
            if kind == "CUBICSPLINE" {
                // Each key is a tangent, the value and a tangent; the values alone come close.
                values = values.into_iter().skip(1).step_by(3).collect();
            }
            let wide = if what == 1 { 4 } else { 3 };
            if times.is_empty() || values.len() < times.len() || values.iter().any(|v| v.len() != wide) || !times.iter().all(|t| t.is_finite()) {
                bail!("an animation's keys are damaged");
            }
            curves.push((node, what, Curve { times, values, step: kind == "STEP" }));
        }
        let end = curves.iter().filter_map(|c| c.2.times.last()).fold(0.0f32, |a, b| a.max(*b));
        let start = curves.iter().filter_map(|c| c.2.times.first()).fold(f32::MAX, |a, b| a.min(*b)).clamp(0.0, end);
        if curves.is_empty() {
            continue;
        }
        let frames = ((end - start) as f64 * RATE as f64).round() as usize + 1;
        let mut rec = Recorded { name: a["name"].as_str().unwrap_or("").to_owned(), cut: frames > MAX_FRAMES as usize, ..Recorded::default() };
        let parts: Vec<(Vec3, Quat, Vec3)> = local.iter().map(|m| { let (s, r, t) = m.to_scale_rotation_translation(); (t, r, s) }).collect();
        for f in 0..frames.min(MAX_FRAMES as usize) {
            let t = start + f as f32 / RATE;
            let mut now = parts.clone();
            for (node, what, c) in &curves {
                let Some((a, b, u)) = c.at(t) else { continue };
                match what {
                    0 => now[*node].0 = vec3_of(a).lerp(vec3_of(b), u),
                    1 => {
                        let q = |v: &[f32]| Quat::from_xyzw(v[0], v[1], v[2], v[3]).normalize();
                        now[*node].1 = q(a).slerp(q(b), u);
                    }
                    _ => now[*node].2 = vec3_of(a).lerp(vec3_of(b), u),
                }
            }
            let local: Vec<Mat4> = now.iter().map(|(t, r, s)| Mat4::from_scale_rotation_translation(*s, *r, *t)).collect();
            let world = chain(&local);
            rec.places.push(world.iter().map(|m| m.w_axis.truncate()).collect());
            rec.turns.push(world.iter().map(|m| Quat::from_mat4(&unscaled(*m)).normalize()).collect());
        }
        out.push(rec);
    }
    if out.is_empty() {
        bail!("there is no animation in the file");
    }
    Ok((joints, out))
}
