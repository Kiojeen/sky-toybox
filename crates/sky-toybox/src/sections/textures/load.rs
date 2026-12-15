//! The picture in the viewer: which one, how it is shown, and the workers that decode it and
//! preview adjustments.

use super::gpu::{self, UploadLevels, Uploaded};
use anyhow::Result;
use egui::{Color32, Vec2};
use sky_data::game::texture::channels::ChannelStats;
use sky_data::game::texture::decode::{self, Decoded, TexCache};
use sky_data::game::texture::edits::{Edits, Rgba};
use sky_data::game::texture::items::Items;
use sky_data::game::texture::{Image, Pixels, save};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AlphaMode {
    Straight,
    Premultiplied,
    Ignore,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NormalView {
    Off,
    Rebuilt,
    Lit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompareMode {
    Off,
    SideBySide,
    Swipe,
}

/// What image B shows when comparing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompareSource {
    /// The same texture as the game has it: no adjustments, no repaint.
    Original,
    Item(usize),
}

/// How the picture is shown. Nothing here changes what is exported, except the channels.
#[derive(Clone)]
pub struct ViewState {
    /// Points per texel.
    pub zoom: f32,
    /// Texel at the centre of the view.
    pub center: Vec2,
    pub fit_pending: bool,
    pub channels: [bool; 4],
    pub alpha: AlphaMode,
    pub checker: bool,
    pub bg: Color32,
    pub linear: bool,
    pub exposure: f32,
    pub gamma: f32,
    pub invert: bool,
    pub false_color: bool,
    pub normal: NormalView,
    /// Light on normal maps, in degrees.
    pub light_az: f32,
    pub light_el: f32,
    pub flip_green: bool,
    pub tile: bool,
    pub seams: bool,
    pub grid: bool,
    pub smooth: bool,
    /// Sprite regions of an atlas.
    pub outlines: bool,
    /// One-channel images: the value as alpha over white (icons) instead of grey.
    pub mask_as_alpha: bool,
    pub compare: CompareMode,
    pub compare_source: CompareSource,
    /// Where the divider is, 0..1.
    pub swipe: f32,
    pub mip: usize,
    pub surface: usize,
    /// Dragging on the picture draws a crop rectangle.
    pub crop_tool: bool,
    /// Clicking on the picture picks the colour to remove.
    pub pick_key: bool,
    /// Show the game's picture of a repainted texture.
    pub before: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            center: Vec2::ZERO,
            fit_pending: true,
            channels: [true; 4],
            alpha: AlphaMode::Straight,
            checker: true,
            bg: Color32::from_rgb(40, 42, 48),
            linear: false,
            exposure: 0.0,
            gamma: 1.0,
            invert: false,
            false_color: false,
            normal: NormalView::Off,
            light_az: 135.0,
            light_el: 45.0,
            flip_green: false,
            tile: false,
            seams: false,
            grid: true,
            smooth: false,
            outlines: false,
            mask_as_alpha: false,
            compare: CompareMode::Off,
            compare_source: CompareSource::Original,
            swipe: 0.5,
            mip: 0,
            surface: 0,
            crop_tool: false,
            pick_key: false,
            before: false,
        }
    }
}

impl ViewState {
    /// Settings that belong to one picture go back to their defaults; the others stay.
    pub fn reset_for_new_image(&mut self) {
        let compare = if self.compare_source == CompareSource::Original { CompareMode::Off } else { self.compare };
        *self = ViewState {
            checker: self.checker,
            bg: self.bg,
            grid: self.grid,
            smooth: self.smooth,
            outlines: self.outlines,
            compare,
            compare_source: self.compare_source,
            swipe: self.swipe,
            alpha: self.alpha,
            ..ViewState::default()
        };
    }

    /// Shows only channel `c`, or everything again when it already is alone.
    pub fn isolate(&mut self, c: usize) {
        let only: [bool; 4] = std::array::from_fn(|i| i == c);
        self.channels = if self.channels == only { [true; 4] } else { only };
    }

    pub fn single_channel(&self) -> Option<usize> {
        let mut on = (0..4).filter(|&c| self.channels[c]);
        on.next().filter(|_| on.next().is_none())
    }
}

/// The decoded picture in the viewer (image A).
pub struct Current {
    pub item: usize,
    /// The user's picture, not the game's.
    pub painted: bool,
    pub decoded: Decoded,
    /// 8-bit pixels without adjustments; one-channel data as stored.
    pub raw: Arc<Rgba>,
    /// With adjustments, while there are any.
    pub edited: Option<Arc<Rgba>>,
    pub stats: ChannelStats,
}

impl Current {
    pub fn shown(&self) -> &Rgba {
        self.edited.as_deref().unwrap_or(&self.raw)
    }

    /// One-channel data shown as it is stored.
    pub fn single(&self) -> bool {
        self.decoded.single_channel && self.edited.is_none()
    }

    /// What is shown, as a picture any program understands.
    pub fn picture(&self) -> Rgba {
        let mut img = self.shown().clone();
        if self.single() {
            decode::expand_single(&mut img.px);
        }
        img
    }
}

/// The texel under the pointer.
#[derive(Clone, Copy)]
pub struct Hover {
    pub x: u32,
    pub y: u32,
    pub shown: [u8; 4],
    pub raw: [f32; 4],
}

struct Request {
    generation: u64,
    slot: usize,
    item: usize,
    items: Arc<Items>,
    /// The user's picture instead of the game's.
    picture: Option<PathBuf>,
    mip: usize,
    surface: usize,
}

pub struct Ready {
    pub decoded: Decoded,
    pub raw: Arc<Rgba>,
    pub stats: ChannelStats,
    pub uploaded: Uploaded,
}

pub struct Loaded {
    generation: u64,
    pub slot: usize,
    pub item: usize,
    pub painted: bool,
    pub result: Result<Ready>,
}

struct Adjusted {
    generation: u64,
    rgba: Option<Arc<Rgba>>,
    stats: ChannelStats,
    uploaded: Result<Uploaded>,
}

/// The decoding thread and the adjustments being previewed.
pub struct Loads {
    tx: Sender<Request>,
    rx: Receiver<Loaded>,
    generation: [u64; 2],
    waiting: [bool; 2],
    edit_tx: Sender<Adjusted>,
    edit_rx: Receiver<Adjusted>,
    edit_generation: u64,
    /// An adjustment is being worked out; `true` inside when it is already out of date.
    editing: Option<bool>,
}

impl Loads {
    pub fn new(ctx: &egui::Context, gpu: &egui_wgpu::RenderState) -> Self {
        let (tx, requests) = channel();
        let (done, rx) = channel();
        let (edit_tx, edit_rx) = channel();
        let (ctx, gpu) = (ctx.clone(), gpu.clone());
        // Ends when `tx` is dropped with the section.
        std::thread::spawn(move || loader(&requests, &done, &ctx, &gpu));
        Self { tx, rx, generation: [0; 2], waiting: [false; 2], edit_tx, edit_rx, edit_generation: 0, editing: None }
    }

    /// Decodes into image `slot` (0 = A, 1 = B). Earlier requests for it are forgotten.
    pub fn request(&mut self, slot: usize, items: &Arc<Items>, item: usize, picture: Option<PathBuf>, mip: usize, surface: usize) {
        self.generation[slot] += 1;
        let r = Request { generation: self.generation[slot], slot, item, items: items.clone(), picture, mip, surface };
        self.waiting[slot] = self.tx.send(r).is_ok();
    }

    /// Image A is on its way.
    pub fn loading(&self) -> bool {
        self.waiting[0]
    }

    pub fn busy(&self) -> bool {
        self.waiting.iter().any(|w| *w) || self.editing.is_some()
    }

    pub fn finished(&mut self) -> Vec<Loaded> {
        let mut out: Vec<Loaded> = self.rx.try_iter().collect();
        out.retain(|l| l.generation == self.generation[l.slot]);
        for l in &out {
            self.waiting[l.slot] = false;
        }
        out
    }

    /// Previews `edits` on the picture. Changes made meanwhile are picked up when it is done.
    pub fn adjust(&mut self, current: &Current, edits: &Edits, ctx: &egui::Context, gpu: &egui_wgpu::RenderState) {
        if let Some(late) = &mut self.editing {
            *late = true;
            return;
        }
        self.edit_generation += 1;
        self.editing = Some(false);
        let (decoded, edits, generation) = (current.decoded.clone(), edits.clone(), self.edit_generation);
        let (tx, ctx, gpu) = (self.edit_tx.clone(), ctx.clone(), gpu.clone());
        std::thread::spawn(move || {
            let done = if edits.is_identity() {
                let (raw, stats, levels) = prepare(&decoded);
                Adjusted { generation, rgba: None, stats, uploaded: gpu::upload(&gpu, raw.width, raw.height, &levels) }
            } else {
                let rgba = Arc::new(save::prepare_rgba(&decoded, false, Some(&edits)));
                let levels = gpu::rgba8_levels(rgba.width, rgba.height, rgba.px.clone());
                let uploaded = gpu::upload(&gpu, rgba.width, rgba.height, &levels);
                Adjusted { generation, stats: ChannelStats::compute(&rgba.px), rgba: Some(rgba), uploaded }
            };
            let _ = tx.send(done);
            ctx.request_repaint();
        });
    }

    /// A finished adjustment goes into `current`. Returns (the size changed, start again).
    pub fn adjusted(&mut self, current: &mut Option<Current>, gpu: &egui_wgpu::RenderState) -> (bool, bool) {
        let Ok(a) = self.edit_rx.try_recv() else { return (false, false) };
        let late = self.editing.take().unwrap_or(false);
        let (Some(c), Ok(up)) = (current.as_mut(), a.uploaded) else { return (false, late) };
        if a.generation != self.edit_generation {
            return (false, late);
        }
        let size = (c.shown().width, c.shown().height);
        gpu::place(gpu, 0, up);
        (c.edited, c.stats) = (a.rgba, a.stats);
        ((c.shown().width, c.shown().height) != size, late)
    }

    /// The picture changed: a preview on its way belongs to the old one.
    pub fn forget_adjustment(&mut self) {
        self.edit_generation += 1;
    }
}

/// 8-bit pixels, their statistics and the mips to upload.
fn prepare(d: &Decoded) -> (Arc<Rgba>, ChannelStats, UploadLevels) {
    let raw = Arc::new(Rgba::new(d.image.width, d.image.height, d.rgba8()));
    let stats = if d.single_channel {
        let mut px = raw.px.clone();
        decode::expand_single(&mut px);
        ChannelStats::compute(&px)
    } else {
        ChannelStats::compute(&raw.px)
    };
    let levels = match &d.image.pixels {
        Pixels::RgbaF32(px) if !d.signed => gpu::f32_levels(raw.width, raw.height, px.clone()),
        _ => gpu::rgba8_levels(raw.width, raw.height, raw.px.clone()),
    };
    (raw, stats, levels)
}

/// A PNG of the user's, in the shape the viewer works with.
pub fn decode_picture(path: &Path) -> Result<Decoded> {
    let (w, h, px) = sky_data::image::decode_png_rgba(&std::fs::read(path)?)?;
    Ok(Decoded {
        image: Arc::new(Image::new_rgba8(w, h, px)?),
        mip: 0,
        surface: 0,
        mip_count: 1,
        surface_count: 1,
        mip_sizes: vec![(w, h)],
        single_channel: false,
        signed: false,
        surface_labels: vec![String::new()],
    })
}

fn loader(requests: &Receiver<Request>, done: &Sender<Loaded>, ctx: &egui::Context, gpu: &egui_wgpu::RenderState) {
    let cache = TexCache::new(6);
    let mut seen: Option<std::sync::Weak<Items>> = None;
    while let Ok(first) = requests.recv() {
        // Only the newest request for each slot matters.
        let mut latest: [Option<Request>; 2] = [None, None];
        for r in std::iter::once(first).chain(requests.try_iter()) {
            let slot = r.slot.min(1);
            latest[slot] = Some(r);
        }
        for r in latest.into_iter().flatten() {
            if seen.as_ref().is_none_or(|s| s.as_ptr() != Arc::as_ptr(&r.items)) {
                cache.clear();
                seen = Some(Arc::downgrade(&r.items));
            }
            let work = || -> Result<Ready> {
                let decoded = match &r.picture {
                    Some(p) => decode_picture(p)?,
                    None => decode::decode_item(&cache, &r.items, r.item, r.mip, r.surface)?,
                };
                let (raw, stats, levels) = prepare(&decoded);
                let uploaded = gpu::upload(gpu, raw.width, raw.height, &levels)?;
                Ok(Ready { decoded, raw, stats, uploaded })
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the decoder stopped on this texture")));
            let _ = done.send(Loaded { generation: r.generation, slot: r.slot, item: r.item, painted: r.picture.is_some(), result });
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolating_twice_shows_everything_again() {
        let mut v = ViewState::default();
        v.isolate(2);
        assert_eq!((v.channels, v.single_channel()), ([false, false, true, false], Some(2)));
        v.isolate(2);
        assert_eq!((v.channels, v.single_channel()), ([true; 4], None));
    }
}
