//! Little-endian reads from a byte slice that fail instead of panicking, for the file parsers.

use anyhow::{Result, bail};

/// The four bytes at `off` as a `u32`.
pub fn u32_at(b: &[u8], off: usize) -> Result<u32> {
    match off.checked_add(4).and_then(|end| b.get(off..end)) {
        Some(s) => Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        None => bail!("unexpected end of data at {off}"),
    }
}
