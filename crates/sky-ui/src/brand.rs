//! App emblem: the window icon and the in-UI brand mark next to the app name.
//! Each app passes its own PNG (usually `include_bytes!`).

use egui::{ColorImage, Context, IconData, TextureHandle, TextureOptions};
use std::sync::Arc;

use sky_data::image::decode_png_rgba;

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
    let key = egui::Id::unique(("sky_core_brand_icon", png.as_ptr() as usize, png.len()));
    if let Some(handle) = ctx.data(|d| d.get_temp::<TextureHandle>(key)) {
        return handle;
    }
    let image = match decode_png_rgba(png) {
        Ok((w, h, rgba)) => ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba),
        Err(_) => ColorImage::example(),
    };
    let handle = ctx.load_texture("sky_brand_icon", image, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
    handle
}

/// The emblem and the app title in a horizontal strip.
pub fn title_row(ui: &mut egui::Ui, png: &'static [u8], title: &str, size: f32) {
    let tex = ui_texture(ui.ctx(), png);
    let icon_px = (size + 4.0).clamp(16.0, 28.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(egui::Image::new((tex.id(), egui::vec2(icon_px, icon_px))).corner_radius(4.0));
        ui.label(egui::RichText::new(title).strong().size(size));
    });
}
