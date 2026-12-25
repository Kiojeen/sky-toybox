//! Reading `.animpack` files.

use super::*;

pub(super) fn walk_bins(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = crate::files::read_dir(root) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if crate::files::is_dir(&p) {
            out.extend(walk_bins(&p));
        } else if let Some(ext) = p.extension().and_then(|s| s.to_str())
            && (ext == "animpack" || ext == "dat") {
                out.push(p);
            }
    }
    out
}

pub fn parse_animpack_file(name: &str, path: &Path) -> Result<LoadedAnimPack> {
    let bytes = crate::files::read(path)
        .with_context(|| format!("failed to read animpack {}", path.display()))?;
    parse_animpack_bytes(name, &bytes)
        .with_context(|| format!("failed to parse animpack {}", path.display()))
}

pub fn parse_animpack_bytes(name: &str, bytes: &[u8]) -> Result<LoadedAnimPack> {
    anyhow::ensure!(bytes.len() > 0x60, "animpack too small");
    let nb = u32_at(bytes, 0x44)? as usize;
    let start = crate::game::mesh::bones_start(bytes);
    let _nf = u32_at(bytes, 0x48)?;
    let fps = u32_at(bytes, 0x4c)?;
    // Each bone owns 172 header bytes before the compressed block; reject counts the file
    // cannot hold before they size any allocation or loop.
    anyhow::ensure!(
        nb.checked_mul(172)
            .and_then(|n| n.checked_add(start + 8))
            .is_some_and(|need| need <= bytes.len()),
        "animpack claims {nb} bones, more than a {}-byte file can hold",
        bytes.len()
    );

    let mut bone_names = Vec::with_capacity(nb);
    let mut bone_parents = Vec::with_capacity(nb);
    for bi in 0..nb {
        let noff = start + bi * 132;
        let parent = bytes
            .get(noff + 128..noff + 132)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .filter(|&p| p > 0 && (p as usize) <= nb)
            .map(|p| p as usize - 1);
        bone_parents.push(parent);
        if noff + 64 <= bytes.len() {
            let slice = &bytes[noff..noff + 64];
            let end = slice.iter().position(|&c| c == 0).unwrap_or(64);
            let s = &slice[..end];
            if !s.is_empty() && s.iter().all(|&c| c.is_ascii_graphic() || c == b'_') {
                bone_names.push(String::from_utf8_lossy(s).into_owned());
            } else {
                bone_names.push(String::new());
            }
        } else {
            bone_names.push(String::new());
        }
    }

    // Where the bones begin later, four more bytes stand before the compressed block as well.
    let comp_off = start + nb * 172 + if start > 0x55 { 4 } else { 0 };
    let comp_sz = u32_at(bytes, comp_off)? as usize;
    let uncomp_sz = u32_at(bytes, comp_off + 4)? as usize;
    // LZ4 can't expand more than ~255x; a bigger claim means a corrupt header,
    // and trusting it would let one bad file request gigabytes up front.
    if uncomp_sz > comp_slice_len_limit(bytes.len()) {
        anyhow::bail!("implausible decompressed size {uncomp_sz} for a {}-byte file", bytes.len());
    }
    let comp_slice = bytes
        .get(comp_off + 8..comp_off + 8 + comp_sz)
        .context("animpack LZ4 slice out of bounds")?;
    let dec = lz4_flex::block::decompress(comp_slice, uncomp_sz)
        .map_err(|e| anyhow::anyhow!("animpack LZ4 decompress error: {e}"))?;

    let nclips = u32_at(&dec, 0)? as usize;
    anyhow::ensure!(
        nclips.checked_mul(60).is_some_and(|need| need <= dec.len()),
        "animpack claims {nclips} clips, more than {} decompressed bytes can hold",
        dec.len()
    );
    let mut base_pose = Vec::with_capacity(nb);
    for bi in 0..nb {
        let bo = 0x18 + bi * 40;
        let scale = read_vec3_f32(&dec, bo);
        let rx = read_f32(&dec, bo + 12);
        let ry = read_f32(&dec, bo + 16);
        let rz = read_f32(&dec, bo + 20);
        let rw = read_f32(&dec, bo + 24);
        let rot = Quat::from_xyzw(rx, ry, rz, rw).normalize();
        let pos = read_vec3_f32(&dec, bo + 28);
        base_pose.push(LocalTransform { scale, rot, pos });
    }

    let mut off = 0x18 + nb * 40;
    let mut clips = Vec::with_capacity(nclips);
    for _ in 0..nclips {
        anyhow::ensure!(off + 60 + nb <= dec.len(), "unexpected EOF in animpack clips");
        let f0 = u32_at(&dec, off)?;
        let f1 = u32_at(&dec, off + 4)?;
        let fl = u32_at(&dec, off + 8)?;
        anyhow::ensure!(fl <= 1 && f1 >= f0, "invalid clip header fl={fl} f=[{f0},{f1}]");

        let trans_min = read_vec3_f32(&dec, off + 36);
        let trans_range = read_vec3_f32(&dec, off + 48);
        let channels = dec[off + 60..off + 60 + nb].to_vec();
        let frames = (f1 - f0 + 1) as usize;
        let compressed_pos = fl != 0;
        let pos_sz = if compressed_pos { 6 } else { 12 };

        let const_sz: usize = channels
            .iter()
            .map(|&x| {
                (if x & 0x08 != 0 { 12 } else { 0 })
                    + (if x & 0x10 != 0 { 8 } else { 0 })
                    + (if x & 0x20 != 0 { pos_sz } else { 0 })
            })
            .sum();
        let anim_sz: usize = channels
            .iter()
            .map(|&x| {
                (if x & 0x01 != 0 { 12 } else { 0 })
                    + (if x & 0x02 != 0 { 8 } else { 0 })
                    + (if x & 0x04 != 0 { pos_sz } else { 0 })
            })
            .sum();

        let data_start = off + 60 + nb;
        let data_end = data_start + const_sz + frames * anim_sz;
        anyhow::ensure!(data_end <= dec.len(), "clip data exceeds uncompressed size");

        clips.push(AnimClipData {
            f0,
            f1,
            compressed_pos,
            trans_min,
            trans_range,
            channels,
            data: dec[data_start..data_end].to_vec(),
        });
        off = data_end;
    }

    Ok(LoadedAnimPack {
        name: name.to_string(),
        nb_bones: nb,
        fps,
        bone_names,
        bone_parents,
        base_pose,
        clips,
        own: None,
    })
}

pub(super) fn read_f32(b: &[u8], off: usize) -> f32 {
    b.get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .map(f32::from_le_bytes)
        .unwrap_or(0.0)
}

pub(super) fn read_vec3_f32(b: &[u8], off: usize) -> Vec3 {
    Vec3::new(read_f32(b, off), read_f32(b, off + 4), read_f32(b, off + 8))
}

pub(super) fn read_len_string(b: &[u8], off: &mut usize) -> Result<String> {
    let len = u32_at(b, *off)? as usize;
    *off += 4;
    let slice = b.get(*off..*off + len).context("string exceeds buffer")?;
    *off += len;
    Ok(String::from_utf8_lossy(slice).into_owned())
}

pub(super) fn read_quat_u16(b: &[u8], off: usize) -> Quat {
    let u = |k: usize| u16::from_le_bytes([b[off + k * 2], b[off + k * 2 + 1]]) as f32;
    let x = (u(0) - 32768.0) / 32767.0;
    let y = (u(1) - 32768.0) / 32767.0;
    let z = (u(2) - 32768.0) / 32767.0;
    let w = (u(3) - 32768.0) / 32767.0;
    let q = Quat::from_xyzw(x, y, z, w);
    if q.length_squared() > 1e-6 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

pub(super) fn read_pos(b: &[u8], off: usize, compressed: bool, trans_min: Vec3, trans_range: Vec3) -> Vec3 {
    if !compressed {
        return read_vec3_f32(b, off);
    }
    let u = |k: usize| u16::from_le_bytes([b[off + k * 2], b[off + k * 2 + 1]]) as f32 / 65535.0;
    Vec3::new(
        trans_min.x + u(0) * trans_range.x,
        trans_min.y + u(1) * trans_range.y,
        trans_min.z + u(2) * trans_range.z,
    )
}

fn comp_slice_len_limit(file_len: usize) -> usize {
    file_len.saturating_mul(255).max(1 << 20)
}
