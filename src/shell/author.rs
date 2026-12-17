//! The maker's card in About: their GitHub picture, with a bundled one while it is not there.
//!
//! The picture is asked for once per run, only when About is opened, from GitHub's picture
//! server and nowhere else. Nothing about the user or their project is sent. When the request
//! fails, or there is no network, the bundled mark stays.

use egui::{ColorImage, Context, Image, TextureHandle, TextureOptions, Ui, vec2};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ui::theme::{Type, space};

pub const PROFILE: &str = "https://github.com/Kiojeen";
pub const SOURCE: &str = "https://github.com/Kiojeen/sky-toybox";
const PICTURE: &str = "https://avatars.githubusercontent.com/u/88953619?s=160&v=4";
const FALLBACK: &[u8] = include_bytes!("../../assets/github.png");
/// A profile picture is a few kilobytes; anything near this is not one.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const SIZE: f32 = 56.0;

enum Picture {
    Ready(ColorImage),
    Missing,
}

type Slot = Arc<Mutex<Option<Picture>>>;

#[derive(Clone)]
struct Held {
    slot: Slot,
    texture: Option<TextureHandle>,
}

/// The card: picture, name and the two links.
pub fn card(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let id = egui::Id::NULL.with("toybox_author_picture");
    let mut held = ctx.data(|d| d.get_temp::<Held>(id)).unwrap_or_else(|| {
        let slot: Slot = Arc::default();
        ask(&ctx, slot.clone());
        Held { slot, texture: None }
    });
    if held.texture.is_none()
        && let Some(Picture::Ready(image)) = held.slot.lock().ok().and_then(|mut s| s.take_if(|p| matches!(p, Picture::Ready(_))))
    {
        held.texture = Some(ctx.load_texture("toybox_author", image, TextureOptions::LINEAR));
    }
    let texture = held.texture.clone().unwrap_or_else(|| ui::brand::ui_texture(&ctx, FALLBACK));
    ctx.data_mut(|d| d.insert_temp(id, held));

    ui.horizontal(|ui| {
        ui.add(Image::new((texture.id(), vec2(SIZE, SIZE))).corner_radius(SIZE / 2.0));
        ui.add_space(space::S);
        ui.vertical(|ui| {
            ui.label(Type::Strong.text("Kiojeen"));
            ui.label(Type::Caption.weak("Made by"));
            ui.horizontal(|ui| {
                ui.hyperlink_to("GitHub profile", PROFILE);
                ui.hyperlink_to("Source code", SOURCE);
            });
        });
    });
}

fn ask(ctx: &Context, slot: Slot) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let picture = match fetch() {
            Ok(image) => Picture::Ready(image),
            Err(_) => Picture::Missing,
        };
        if let Ok(mut s) = slot.lock() {
            *s = Some(picture);
        }
        ctx.request_repaint();
    });
}

#[allow(deprecated)]
fn fetch() -> anyhow::Result<ColorImage> {
    use anyhow::{Context as _, bail};
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .user_agent(concat!("SkyToybox/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .new_agent();
    let mut reply = agent.get(PICTURE).call()?;
    if reply.status().as_u16() != 200 {
        bail!("no picture");
    }
    let bytes = reply.body_mut().with_config().limit(MAX_BYTES).read_to_vec()?;
    let (w, h, rgba) = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        data::image::decode_png_rgba(&bytes)?
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
        let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut dec = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(&bytes), opts);
        let rgba = dec.decode().map_err(|e| anyhow::anyhow!("JPEG: {e:?}"))?;
        let info = dec.info().context("JPEG without a header")?;
        (info.width as u32, info.height as u32, rgba)
    } else {
        bail!("not a picture");
    };
    if w == 0 || h == 0 || w > 1024 || h > 1024 || rgba.len() != w as usize * h as usize * 4 {
        bail!("odd picture");
    }
    Ok(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
}

#[cfg(test)]
mod tests {
    /// Needs the network, so it only runs when asked for.
    #[test]
    #[ignore]
    fn the_picture_can_be_fetched_and_read() {
        let image = super::fetch().expect("fetched");
        assert!(image.size[0] >= 64 && image.size[0] == image.size[1]);
    }
}
