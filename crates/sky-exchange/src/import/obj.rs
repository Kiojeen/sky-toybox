//! Wavefront OBJ and its material libraries.

use super::images::{decode_image, resolve_side_file};
use super::{AlphaUse, Material, Part, Rgba};
use anyhow::{Result, bail};
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) fn load_obj(path: &Path, warnings: &mut Vec<String>) -> Result<Vec<Part>> {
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

pub(super) fn load_mtl(path: &Path, warnings: &mut Vec<String>) -> Result<HashMap<String, Material>> {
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
pub(super) fn mtl_map_file(rest: &str) -> String {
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
