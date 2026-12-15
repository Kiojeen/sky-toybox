//! A picture of a kid beside the list of what it wears.

use crate::core::pixels::Canvas;
use crate::core::{Kid, Library};
use egui::{Color32, Pos2, Rect, pos2, vec2};
use sky_data::kid::catalog::{OutfitSlot, hsv_deg_pct_to_rgb};

/// Height of the card in pixels.
pub const HEIGHT: u32 = 1350;
const PANEL: u32 = 640;
const BACK: Color32 = Color32::from_rgb(0x17, 0x18, 0x1c);
const TILE: Color32 = Color32::from_rgb(0x22, 0x24, 0x29);
const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe9, 0xed);
const WEAK: Color32 = Color32::from_rgb(0xa4, 0xa8, 0xb3);

struct Row {
    name: String,
    slot: &'static str,
    dyes: Vec<[f32; 3]>,
    icon: Option<([usize; 2], Vec<u8>)>,
}

fn rows(lib: &mut Library, kid: &Kid) -> Vec<Row> {
    let Some(c) = lib.outfits.clone() else { return Vec::new() };
    let worn = kid.outfit.indices(&c);
    OutfitSlot::ALL
        .into_iter()
        .filter_map(|slot| {
            let item = c.items.get(*worn.get(&slot)?)?;
            if slot.is_none_item(item) {
                return None;
            }
            let dyes: Vec<[f32; 3]> = [kid.outfit.primary.get(&slot), kid.outfit.secondary.get(&slot)].into_iter().flatten().copied().collect();
            let own = dyes.first().copied().or_else(|| item.raw.icon_hsv.map(|[h, s, v]| hsv_deg_pct_to_rgb(h, s, v)));
            // Dark pieces are lifted as in the closet, or they vanish on the dark card.
            let ink = super::tiles::readable(own.unwrap_or([0.957, 0.91, 0.878])).to_array();
            let icon = lib.icons.pixels(&item.raw.icon, [0, 1, 2].map(|i| f32::from(ink[i]) / 255.0));
            Some(Row { name: item.display_name.clone(), slot: slot.label(), dyes, icon })
        })
        .collect()
}

/// Puts `picture` (`width` x [`HEIGHT`]) beside the list. Returns the size and pixels.
pub fn compose(ctx: &egui::Context, lib: &mut Library, kid: &Kid, width: u32, picture: &[u8]) -> (u32, u32, Vec<u8>) {
    let rows = rows(lib, kid);
    let (w, h) = (width + PANEL, HEIGHT);
    let mut canvas = Canvas::new(w, h, BACK);
    canvas.draw_image(Rect::from_min_size(Pos2::ZERO, vec2(width as f32, h as f32)), width, h, picture);
    const PAD: f32 = 48.0;
    let x = width as f32 + PAD;
    let room = PANEL as f32 - 2.0 * PAD;
    canvas.draw_text(ctx, pos2(x, 64.0), &kid.name, 46.0, TEXT, room);
    let top = 160.0;
    let step = ((h as f32 - top - 60.0) / rows.len().max(1) as f32).clamp(64.0, 108.0);
    let icon = (step - 20.0).min(76.0);
    for (i, row) in rows.iter().enumerate() {
        let y = top + i as f32 * step;
        let tile = Rect::from_min_size(pos2(x, y), vec2(icon, icon));
        canvas.fill_rect(tile, TILE);
        if let Some(([iw, ih], px)) = &row.icon {
            let k = (tile.width() - 12.0) / *iw.max(ih) as f32;
            canvas.draw_image(Rect::from_center_size(tile.center(), vec2(*iw as f32, *ih as f32) * k), *iw as u32, *ih as u32, px);
        }
        let tx = x + icon + 20.0;
        let room = room - icon - 20.0 - row.dyes.len() as f32 * 40.0;
        canvas.draw_text(ctx, pos2(tx, y + icon * 0.5 - 32.0), &row.name, 27.0, TEXT, room);
        canvas.draw_text(ctx, pos2(tx, y + icon * 0.5 + 4.0), row.slot, 19.0, WEAK, room);
        for (n, dye) in row.dyes.iter().rev().enumerate() {
            let c = pos2(w as f32 - PAD - 16.0 - n as f32 * 40.0, y + icon * 0.5);
            canvas.fill_circle(c, 16.0, WEAK.gamma_multiply(0.5));
            canvas.fill_circle(c, 14.0, super::tiles::colour(*dye));
        }
    }
    (w, h, canvas.px)
}
