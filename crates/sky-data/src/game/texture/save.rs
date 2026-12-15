//! Writing PNGs: one item (any mips, surfaces and channel splits, with or
//! without edits), contact sheets and many items at once with a naming template.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

use crate::game::Progress;
use crate::game::texture::atlas;
use crate::game::texture::channels::{self, Channel};
use crate::game::texture::export as png_out;

use crate::game::texture::decode::{self, Decoded, TexCache};
use crate::game::texture::edits::{self, Edits, Rgba};
use crate::game::texture::items::Items;

/// `{name}` plus a mip/layer/channel suffix only when there is one.
pub const DEFAULT_TEMPLATE: &str = "{name}{_mip}{_layer}{_channel}";

/// The tokens a template can use, for the help text.
pub const TEMPLATE_TOKENS: &[(&str, &str)] = &[
    ("{name}", "file stem or sprite name"),
    ("{category}", "browser category"),
    ("{format}", "e.g. BC7"),
    ("{w} {h}", "size of the written image"),
    ("{mip} {_mip}", "mip level; `_mip2` only when not the base"),
    ("{layer} {_layer}", "array layer / face"),
    ("{channel} {_channel}", "R, G, B or A when split"),
    ("{atlas}", "atlas of a sprite"),
    ("{index}", "position in a batch, 0001…"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MipChoice {
    Current,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelChoice {
    /// The image as RGBA.
    Rgba,
    /// One greyscale PNG per meaningful channel.
    Split,
    /// One channel as greyscale.
    Only(Channel),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub mips: MipChoice,
    pub mip: usize,
    pub all_surfaces: bool,
    pub surface: usize,
    pub channels: ChannelChoice,
    /// Applied to 8-bit output.
    pub edits: Option<Edits>,
    /// Rebuild Z for two-channel normal maps.
    pub normal_z: bool,
    /// Float formats as 16-bit PNG.
    pub sixteen_bit: bool,
    pub template: String,
    /// Replace a file that has the name already; otherwise the new one gets a number.
    pub overwrite: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mips: MipChoice::Current,
            mip: 0,
            all_surfaces: false,
            surface: 0,
            channels: ChannelChoice::Rgba,
            edits: None,
            normal_z: false,
            sixteen_bit: true,
            template: DEFAULT_TEMPLATE.to_string(),
            overwrite: false,
        }
    }
}

/// `path`, or the first `name 2.png`, `name 3.png`... that is not taken by other content.
pub fn free_path(path: &Path, bytes: &[u8]) -> PathBuf {
    let taken = |p: &Path| match std::fs::metadata(p) {
        Err(_) => false,
        Ok(m) => m.len() != bytes.len() as u64 || std::fs::read(p).map_or(true, |b| b != bytes),
    };
    if !taken(path) {
        return path.to_path_buf();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| path.with_file_name(format!("{stem} {n}{ext}"))).find(|p| !taken(p)).unwrap_or_default()
}

/// Writes a picture and returns where it went.
fn put(path: PathBuf, bytes: &[u8], overwrite: bool) -> Result<PathBuf> {
    let path = if overwrite { path } else { free_path(&path, bytes) };
    png_out::write_file(&path, bytes)?;
    Ok(path)
}

/// Values for one file name.
pub struct NameParts<'a> {
    pub name: &'a str,
    pub category: &'a str,
    pub format: &'a str,
    pub atlas: &'a str,
    pub w: u32,
    pub h: u32,
    pub mip: usize,
    pub layer: Option<usize>,
    pub channel: Option<Channel>,
    pub index: usize,
}

/// Fills a naming template and makes the result safe as a file name.
pub fn render_template(template: &str, p: &NameParts) -> String {
    let template = if template.trim().is_empty() { DEFAULT_TEMPLATE } else { template };
    let opt = |v: Option<String>| v.unwrap_or_default();
    let s = template
        .replace("{name}", p.name)
        .replace("{category}", p.category)
        .replace("{format}", p.format)
        .replace("{atlas}", p.atlas)
        .replace("{w}", &p.w.to_string())
        .replace("{h}", &p.h.to_string())
        .replace("{_mip}", &opt((p.mip > 0).then(|| format!("_mip{}", p.mip))))
        .replace("{mip}", &p.mip.to_string())
        .replace("{_layer}", &opt(p.layer.map(|l| format!("_layer{l}"))))
        .replace("{layer}", &p.layer.unwrap_or(0).to_string())
        .replace("{_channel}", &opt(p.channel.map(|c| format!("_{}", c.label()))))
        .replace("{channel}", p.channel.map(|c| c.label()).unwrap_or("RGBA"))
        .replace("{index}", &format!("{:04}", p.index));
    sanitize(&s)
}

/// Replaces characters that are not safe in file names; keeps `/` for sub-folders.
pub fn sanitize(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ' | '/' | '(' | ')' | '&') { c } else { '_' })
        .collect();
    let parts: Vec<&str> = cleaned.split('/').map(str::trim).filter(|p| !p.is_empty() && *p != "." && *p != "..").collect();
    let out = parts.join("/");
    if out.is_empty() { "image".into() } else { out }
}

/// Pixels ready to write: 8-bit (after edits) or 16-bit float data.
pub enum Pixels {
    Eight(Rgba),
    Sixteen { w: u32, h: u32, px: Vec<u16> },
}

/// The 8-bit image of a decoded surface with single-channel data spread to grey,
/// optional normal Z and edits.
pub fn prepare_rgba(d: &Decoded, normal_z: bool, edits: Option<&Edits>) -> Rgba {
    let mut px = d.rgba8();
    if d.single_channel {
        decode::expand_single(&mut px);
    } else if normal_z {
        px = channels::reconstruct_normal_z(&px);
    }
    let img = Rgba::new(d.image.width, d.image.height, px);
    match edits.filter(|e| !e.is_identity()) {
        Some(e) => edits::apply(&img, e),
        None => img,
    }
}

/// Writes one PNG for `pixels` (or one per channel) into `dir`, returning the paths.
#[allow(clippy::too_many_arguments)]
fn write_outputs(
    dir: &Path,
    pixels: Pixels,
    channels_choice: ChannelChoice,
    meaningful: u8,
    srgb: bool,
    template: &str,
    parts: &mut NameParts,
    single_channel: bool,
    overwrite: bool,
) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    match pixels {
        Pixels::Sixteen { w, h, px } => {
            (parts.w, parts.h) = (w, h);
            let path = dir.join(format!("{}.png", render_template(template, parts)));
            out.push(put(path, &png_out::encode_rgba16(w, h, &px, false)?, overwrite)?);
        }
        Pixels::Eight(img) => {
            (parts.w, parts.h) = (img.width, img.height);
            let chans: Vec<Channel> = match channels_choice {
                ChannelChoice::Rgba if single_channel => {
                    let path = dir.join(format!("{}.png", render_template(template, parts)));
                    let grey = png_out::encode_grey8(img.width, img.height, &channels::extract_plane(&img.px, Channel::R))?;
                    out.push(put(path, &grey, overwrite)?);
                    return Ok(out);
                }
                ChannelChoice::Rgba => {
                    let path = dir.join(format!("{}.png", render_template(template, parts)));
                    out.push(put(path, &png_out::encode_rgba8(img.width, img.height, &img.px, srgb)?, overwrite)?);
                    return Ok(out);
                }
                ChannelChoice::Split => {
                    let mut v: Vec<Channel> = Channel::ALL.into_iter().take(meaningful.clamp(1, 3) as usize).collect();
                    // Alpha only when the pixels use it.
                    if img.px.as_chunks::<4>().0.iter().any(|p| p[3] != 255) || meaningful == 4 {
                        v.push(Channel::A);
                    }
                    if single_channel {
                        v = vec![Channel::R];
                    }
                    v
                }
                ChannelChoice::Only(c) => vec![c],
            };
            for c in chans {
                parts.channel = Some(c);
                let path = dir.join(format!("{}.png", render_template(template, parts)));
                let grey = png_out::encode_grey8(img.width, img.height, &channels::extract_plane(&img.px, c))?;
                out.push(put(path, &grey, overwrite)?);
            }
            parts.channel = None;
        }
    }
    Ok(out)
}

/// Exports one item into `dir` following `opts`; returns the files written.
pub fn export_item(cache: &TexCache, lib: &Items, index: usize, dir: &Path, opts: &Options, batch_index: usize) -> Result<Vec<PathBuf>> {
    atlas::ensure_outside_install(dir)?;
    let item = lib.items.get(index).context("no such item")?;
    let first = decode::decode_item(cache, lib, index, opts.mip, opts.surface)?;
    let mips: Vec<usize> = match opts.mips {
        MipChoice::Current => vec![first.mip],
        MipChoice::All => (0..first.mip_count).collect(),
    };
    let surfaces: Vec<usize> = if opts.all_surfaces { (0..first.surface_count).collect() } else { vec![first.surface] };
    let entry = &lib.catalog.entries[item.entry];
    let srgb = entry.header.as_ref().is_some_and(|h| h.srgb);
    let meaningful = entry.header.as_ref().and_then(|h| h.format).map(|f| f.info().channels).unwrap_or(4);
    let atlas_name = if item.is_sprite() { entry.stem.as_str() } else { "" };
    let mut written = Vec::new();
    for &m in &mips {
        for &s in &surfaces {
            let d = if m == first.mip && s == first.surface { first.clone() } else { decode::decode_item(cache, lib, index, m, s)? };
            let mut parts = NameParts {
                name: &item.name,
                category: item.category.label(),
                format: &item.format_kind,
                atlas: atlas_name,
                w: 0,
                h: 0,
                mip: m,
                layer: (first.surface_count > 1).then_some(s),
                channel: None,
                index: batch_index,
            };
            let pixels = if decode::is_float(&d.image) && opts.sixteen_bit && !d.signed && opts.channels == ChannelChoice::Rgba {
                Pixels::Sixteen { w: d.image.width, h: d.image.height, px: d.image.to_rgba16() }
            } else {
                Pixels::Eight(prepare_rgba(&d, opts.normal_z, opts.edits.as_ref()))
            };
            let single = d.single_channel && !opts.normal_z && opts.edits.as_ref().is_none_or(|e| e.is_identity());
            written.extend(write_outputs(dir, pixels, opts.channels, meaningful, srgb, &opts.template, &mut parts, single, opts.overwrite)?);
        }
    }
    Ok(written)
}

/// Exports many items with one set of options. Failures are collected, not fatal.
pub fn export_batch(
    cache: &TexCache,
    lib: &Items,
    items: &[usize],
    dir: &Path,
    opts: &Options,
    progress: &Progress,
) -> (Vec<PathBuf>, Vec<String>) {
    progress.set_stage("Exporting", items.len());
    let mut written = Vec::new();
    let mut errors = Vec::new();
    for (n, &i) in items.iter().enumerate() {
        if progress.is_cancelled() {
            errors.push("cancelled".into());
            break;
        }
        match export_item(cache, lib, i, dir, opts, n + 1) {
            Ok(mut w) => written.append(&mut w),
            Err(e) => errors.push(format!("{}: {e:#}", lib.items.get(i).map(|i| i.name.as_str()).unwrap_or("?"))),
        }
        progress.step();
    }
    (written, errors)
}

/// A grid sheet of the given items (sprites or textures) at mip 0.
pub fn sprite_sheet(cache: &TexCache, lib: &Items, items: &[usize], cols: u32, pad: u32, max_cell: u32) -> Result<Rgba> {
    if items.is_empty() {
        bail!("nothing to put on a sheet");
    }
    let mut cells = Vec::new();
    for &i in items {
        let d = decode::decode_item(cache, lib, i, 0, 0)?;
        let mut img = prepare_rgba(&d, false, None);
        let edge = img.width.max(img.height);
        if edge > max_cell {
            let s = max_cell as f32 / edge as f32;
            img = edits::resize(&img, ((img.width as f32 * s) as u32).max(1), ((img.height as f32 * s) as u32).max(1), edits::ResizeFilter::Lanczos3);
        }
        cells.push(img);
    }
    let refs: Vec<(u32, u32, &[u8])> = cells.iter().map(|c| (c.width, c.height, c.px.as_slice())).collect();
    let (w, h, px) = atlas::contact_sheet(&refs, cols, pad, [0, 0, 0, 0]);
    Ok(Rgba::new(w, h, px))
}

/// Writes an 8-bit image as PNG.
pub fn write_png(path: &Path, img: &Rgba) -> Result<()> {
    atlas::ensure_outside_install(path)?;
    png_out::write_rgba8(path, img.width, img.height, &img.px, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates() {
        let mut p = NameParts {
            name: "CliffSh",
            category: "Terrain & materials",
            format: "BC7",
            atlas: "",
            w: 64,
            h: 32,
            mip: 0,
            layer: None,
            channel: None,
            index: 3,
        };
        assert_eq!(render_template(DEFAULT_TEMPLATE, &p), "CliffSh");
        p.mip = 2;
        p.layer = Some(1);
        p.channel = Some(Channel::G);
        assert_eq!(render_template(DEFAULT_TEMPLATE, &p), "CliffSh_mip2_layer1_G");
        assert_eq!(render_template("{category}/{index}-{name}_{w}x{h}", &p), "Terrain & materials/0003-CliffSh_64x32");
        assert_eq!(render_template("../{name}:*?", &p), "CliffSh___");
        assert_eq!(render_template("", &p), "CliffSh_mip2_layer1_G");
        assert_eq!(sanitize("///"), "image");
    }

    /// Writes real exports when an install is present.
    #[test]
    fn exports_from_the_install() {
        let Some(root) = crate::testing::sky_root("save") else { return };
        let cat = crate::game::texture::catalog::TextureCatalog::open(&root).unwrap();
        let lib = Items::new(std::sync::Arc::new(cat), None);
        let cache = TexCache::new(4);
        let dir = std::env::temp_dir().join(format!("sky-toybox-save-{}", std::process::id()));
        let brush = lib.find("BrushstrokeMask").unwrap();
        let opts = Options { mips: MipChoice::All, all_surfaces: true, ..Options::default() };
        let files = export_item(&cache, &lib, brush, &dir, &opts, 1).unwrap();
        // Four layers, ten mips.
        assert_eq!(files.len(), 40, "{files:?}");
        let heart = lib.find("UiMiscHeart").unwrap();
        let opts = Options { channels: ChannelChoice::Split, ..Options::default() };
        let files = export_item(&cache, &lib, heart, &dir, &opts, 1).unwrap();
        assert_eq!(files.len(), 1);
        let cliff = lib.find("CliffSh").unwrap();
        let files = export_item(&cache, &lib, cliff, &dir, &opts, 1).unwrap();
        assert!(files.len() >= 3);
        let edits = Edits { resize: Some([33, 17]), hue: 40.0, ..Edits::default() };
        let opts = Options { edits: Some(edits), template: "{name}_edited".into(), ..Options::default() };
        let files = export_item(&cache, &lib, cliff, &dir, &opts, 1).unwrap();
        let (w, h, _) = crate::image::decode_png_rgba(&std::fs::read(&files[0]).unwrap()).unwrap();
        assert_eq!((w, h), (33, 17));
        let sprites: Vec<usize> = lib.items.iter().enumerate().filter(|(_, i)| i.is_sprite()).map(|(n, _)| n).take(9).collect();
        let sheet = sprite_sheet(&cache, &lib, &sprites, 3, 4, 128).unwrap();
        assert!(sheet.width > 128);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
