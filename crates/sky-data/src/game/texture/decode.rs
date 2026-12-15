//! Loading items as pixels: a small cache of parsed `.ktx` files and the
//! decode of one mip/surface of a texture or sprite.

use anyhow::{Context, Result};
use std::sync::{Arc, Mutex};

use crate::game::texture::{Image, Pixels, Texture};

use crate::game::texture::items::{ItemKind, Items};

/// Parsed textures, most recently used last. Files are read once and kept
/// while they are in use (an atlas while its sprites are browsed).
pub struct TexCache {
    inner: Mutex<Vec<(std::path::PathBuf, Arc<Texture>)>>,
    cap: usize,
}

impl TexCache {
    pub fn new(cap: usize) -> Self {
        Self { inner: Mutex::new(Vec::new()), cap: cap.max(1) }
    }

    pub fn texture(&self, lib: &Items, entry: usize) -> Result<Arc<Texture>> {
        let e = lib.catalog.entries.get(entry).context("no such texture")?;
        if let Ok(mut v) = self.inner.lock()
            && let Some(i) = v.iter().position(|(p, _)| *p == e.path)
        {
            let hit = v.remove(i);
            let t = Arc::clone(&hit.1);
            v.push(hit);
            return Ok(t);
        }
        let t = Arc::new(Texture::load(&e.path)?);
        if let Ok(mut v) = self.inner.lock() {
            v.push((e.path.clone(), Arc::clone(&t)));
            if v.len() > self.cap {
                v.remove(0);
            }
        }
        Ok(t)
    }

    pub fn clear(&self) {
        if let Ok(mut v) = self.inner.lock() {
            v.clear();
        }
    }
}

/// One decoded surface of an item, plus what the viewer needs to know about it.
#[derive(Clone)]
pub struct Decoded {
    pub image: Arc<Image>,
    pub mip: usize,
    pub surface: usize,
    /// Stored mips / surfaces of the texture (sprites: of their atlas).
    pub mip_count: usize,
    pub surface_count: usize,
    /// Mip sizes for the selector.
    pub mip_sizes: Vec<(u32, u32)>,
    /// BC4/R8: the value is in red only.
    pub single_channel: bool,
    /// Signed formats decode to -1..1 floats.
    pub signed: bool,
    pub surface_labels: Vec<String>,
}

impl Decoded {
    /// RGBA8 for display and editing: signed data remapped to 0..255, floats clamped.
    pub fn rgba8(&self) -> Vec<u8> {
        self.image.to_rgba8_signed()
    }
}

/// Decodes `mip`/`surface` of item `index` (clamped to what is stored).
pub fn decode_item(cache: &TexCache, lib: &Items, index: usize, mip: usize, surface: usize) -> Result<Decoded> {
    let item = lib.items.get(index).context("no such item")?;
    let tex = cache.texture(lib, item.entry)?;
    let mip_count = tex.mips.len();
    let mip = mip.min(mip_count.saturating_sub(1));
    let surface_count = tex.surface_count();
    let surface = surface.min(surface_count.saturating_sub(1));
    let format = tex.format();
    let info = format.info();
    let mut image = tex.decode(mip, surface)?;
    let mut mip_sizes: Vec<(u32, u32)> = tex.mips.iter().map(|m| (m.width, m.height)).collect();
    if item.kind == ItemKind::Sprite {
        let region = item.region.and_then(|r| lib.catalog.regions.get(r)).context("sprite region missing")?;
        let rgba = image.to_rgba8_signed();
        let (w, h, px) = region.crop(&rgba, image.width, image.height);
        image = Image::new_rgba8(w, h, px)?;
        mip_sizes = tex
            .mips
            .iter()
            .map(|m| {
                let r = region.pixel_rect(m.width, m.height);
                (r.w, r.h)
            })
            .collect();
    }
    Ok(Decoded {
        image: Arc::new(image),
        mip,
        surface,
        mip_count,
        surface_count,
        mip_sizes,
        single_channel: format.is_single_channel(),
        signed: info.snorm,
        surface_labels: (0..surface_count).map(|i| tex.surface_label(i)).collect(),
    })
}

/// Single-channel data as grey (`r, r, r, 255`), everything else unchanged.
pub fn expand_single(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        *p = [p[0], p[0], p[0], 255];
    }
}

/// True when the image holds HDR/float values worth a 16-bit export.
pub fn is_float(image: &Image) -> bool {
    matches!(image.pixels, Pixels::RgbaF32(_))
}
