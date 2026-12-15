//! The app's emblem, from a PNG: the window icon and the mark beside its name.

use egui::{ColorImage, Context, IconData, TextureHandle, TextureOptions};
use std::sync::Arc;

use data::image::decode_png_rgba;

/// OS / window title-bar icon from PNG bytes; an empty icon if they don't decode.
pub fn window_icon(png: &[u8]) -> Arc<IconData> {
    match decode_png_rgba(png) {
        Ok((width, height, rgba)) => Arc::new(IconData { rgba, width, height }),
        Err(e) => {
            eprintln!("brand icon decode failed: {e:#}");
            Arc::new(IconData::default())
        }
    }
}

/// Cached egui texture for the brand mark (one per distinct PNG).
pub fn ui_texture(ctx: &Context, png: &'static [u8]) -> TextureHandle {
    let key = egui::Id::unique(("toybox_brand_icon", png.as_ptr() as usize, png.len()));
    if let Some(handle) = ctx.data(|d| d.get_temp::<TextureHandle>(key)) {
        return handle;
    }
    let image = match decode_png_rgba(png) {
        Ok((w, h, rgba)) => ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba),
        Err(_) => ColorImage::example(),
    };
    let handle = ctx.load_texture("brand_icon", image, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
    handle
}
