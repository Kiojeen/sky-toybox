//! meshoptimizer vertex-buffer codec (versions 0 and 1), used by `BstBaked.meshes`.
//!
//! Every read is bounds-checked so corrupt input returns an error.

use anyhow::{Result, bail};

const VERTEX_HEADER: u8 = 0xa0;
const BLOCK_SIZE_BYTES: usize = 8192;
const BLOCK_MAX_VERTICES: usize = 256;
const GROUP: usize = 16;

fn block_vertices(vertex_size: usize) -> usize {
    ((BLOCK_SIZE_BYTES / vertex_size) & !(GROUP - 1)).min(BLOCK_MAX_VERTICES)
}

struct Src<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Src<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        match self.data.get(self.pos..self.pos + n) {
            Some(s) => {
                self.pos += n;
                Ok(s)
            }
            None => bail!("meshopt stream truncated"),
        }
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
}

fn decode_group(src: &mut Src, out: &mut [u8], bits: u8) -> Result<()> {
    match bits {
        0 => out.fill(0),
        8 => out.copy_from_slice(src.take(GROUP)?),
        _ => {
            let per_byte = 8 / bits as usize;
            let packed = src.take(GROUP / per_byte)?;
            let sentinel = (1u8 << bits) - 1;
            let mut i = 0;
            for &b in packed {
                let mut byte = if bits == 1 { b.reverse_bits() } else { b };
                for _ in 0..per_byte {
                    let enc = byte >> (8 - bits);
                    byte <<= bits;
                    out[i] = if enc == sentinel { src.byte()? } else { enc };
                    i += 1;
                }
            }
        }
    }
    Ok(())
}

fn decode_bytes(src: &mut Src, out: &mut [u8], table: [u8; 4]) -> Result<()> {
    let groups = out.len() / GROUP;
    let header = src.take(groups.div_ceil(4))?;
    for g in 0..groups {
        let sel = (header[g / 4] >> ((g % 4) * 2)) & 3;
        decode_group(src, &mut out[g * GROUP..(g + 1) * GROUP], table[sel as usize])?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
// Mirrors meshoptimizer's reference decoder, which indexes several byte planes in lockstep.
#[allow(clippy::needless_range_loop)]
fn decode_block(
    src: &mut Src,
    result: &mut [u8],
    first: usize,
    count: usize,
    vertex_size: usize,
    last: &mut [u8],
    channels: &[u8],
    version: u8,
) -> Result<()> {
    let aligned = count.div_ceil(GROUP) * GROUP;
    let control = if version == 0 {
        &[][..]
    } else {
        src.take(vertex_size / 4)?
    };
    let mut planes = [vec![0u8; aligned], vec![0u8; aligned], vec![0u8; aligned], vec![0u8; aligned]];

    for k in (0..vertex_size).step_by(4) {
        let ctrl_byte = if version == 0 { 0 } else { control[k / 4] };
        for (j, plane) in planes.iter_mut().enumerate() {
            let ctrl = (ctrl_byte >> (j * 2)) & 3;
            match ctrl {
                3 => plane[..count].copy_from_slice(src.take(count)?),
                2 => plane.fill(0),
                _ => {
                    let table = if version == 0 {
                        [0, 2, 4, 8]
                    } else if ctrl == 0 {
                        [0, 1, 2, 4]
                    } else {
                        [1, 2, 4, 8]
                    };
                    decode_bytes(src, plane, table)?;
                }
            }
        }

        let channel = if version == 0 { 0 } else { channels[k / 4] };
        let base = first * vertex_size + k;
        match channel & 3 {
            0 => {
                for (kb, plane) in planes.iter().enumerate() {
                    let mut p = last[k + kb];
                    for i in 0..count {
                        let v = plane[i];
                        let delta = (if v & 1 != 0 { 0xff } else { 0 }) ^ (v >> 1);
                        p = p.wrapping_add(delta);
                        result[base + i * vertex_size + kb] = p;
                    }
                }
            }
            1 => {
                for kb in [0usize, 2] {
                    let mut p = u16::from_le_bytes([last[k + kb], last[k + kb + 1]]);
                    for i in 0..count {
                        let v = u16::from_le_bytes([planes[kb][i], planes[kb + 1][i]]);
                        let delta = (if v & 1 != 0 { 0xffff } else { 0 }) ^ (v >> 1);
                        p = p.wrapping_add(delta);
                        let o = base + i * vertex_size + kb;
                        result[o..o + 2].copy_from_slice(&p.to_le_bytes());
                    }
                }
            }
            _ => {
                let rot = 32u32.wrapping_sub((channel >> 4) as u32) & 31;
                let mut p = u32::from_le_bytes(last[k..k + 4].try_into()?);
                for i in 0..count {
                    let v = u32::from_le_bytes([planes[0][i], planes[1][i], planes[2][i], planes[3][i]]);
                    p ^= v.rotate_left(rot);
                    let o = base + i * vertex_size;
                    result[o..o + 4].copy_from_slice(&p.to_le_bytes());
                }
            }
        }
    }

    let last_start = (first + count - 1) * vertex_size;
    last[..vertex_size].copy_from_slice(&result[last_start..last_start + vertex_size]);
    Ok(())
}

/// Decodes `vertex_count` vertices of `vertex_size` bytes each.
pub fn decode_vertex_buffer(vertex_count: usize, vertex_size: usize, data: &[u8]) -> Result<Vec<u8>> {
    if vertex_size == 0 || !vertex_size.is_multiple_of(4) || vertex_size > 256 {
        bail!("unsupported meshopt vertex size {vertex_size}");
    }
    let Some(&header) = data.first() else {
        bail!("empty meshopt stream");
    };
    if header & 0xf0 != VERTEX_HEADER {
        bail!("bad meshopt header 0x{header:02x}");
    }
    let version = header & 0x0f;
    if version > 1 {
        bail!("unsupported meshopt version {version}");
    }
    let tail_size = vertex_size + if version == 0 { 0 } else { vertex_size / 4 };
    let tail_min = if version == 0 { 32 } else { 24 };
    if data.len() < 1 + tail_size.max(tail_min) {
        bail!("meshopt stream too short");
    }
    if vertex_count > (1 << 28) / vertex_size {
        bail!("meshopt vertex count too large");
    }
    let tail = data.len() - tail_size;
    let mut last = vec![0u8; 256];
    last[..vertex_size].copy_from_slice(&data[tail..tail + vertex_size]);
    let channels = if version == 0 {
        &[][..]
    } else {
        &data[tail + vertex_size..tail + tail_size]
    };

    let mut result = vec![0u8; vertex_count * vertex_size];
    let mut src = Src { data: &data[..tail], pos: 1 };
    let per_block = block_vertices(vertex_size);
    let mut first = 0;
    while first < vertex_count {
        let count = per_block.min(vertex_count - first);
        decode_block(&mut src, &mut result, first, count, vertex_size, &mut last, channels, version)?;
        first += count;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_never_panics() {
        let mut seed = 0x1234_5678u32;
        for len in 0..400 {
            let mut buf = vec![0u8; len];
            for b in &mut buf {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                *b = seed as u8;
            }
            if let Some(b) = buf.first_mut() {
                *b = 0xa1;
            }
            let _ = decode_vertex_buffer(37, 36, &buf);
        }
    }
}
