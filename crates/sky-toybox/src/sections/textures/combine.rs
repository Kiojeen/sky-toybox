//! A picture put together from channels of several textures, for shaders that keep a different
//! thing in each channel.

use super::Textures;
use super::parts::CHANNELS;
use crate::core::{Cx, pixels};
use anyhow::{Context, Result};
use egui::{Align, DragValue, Layout};
use sky_data::game::texture::atlas::ensure_outside_install;
use sky_data::game::texture::channels::{self, Channel, Source};
use sky_data::game::texture::decode::{self, TexCache};
use sky_data::game::texture::edits::{self, ResizeFilter, Rgba};
use sky_data::game::texture::items::Items;
use sky_data::game::texture::save::{self, ChannelChoice};
use sky_data::game::texture::{export, save::Options};
use sky_ui::icon::{Icon, icon_button, icon_text_button, primary_button};
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{hint, property_with, section_label};

const NAMES: [&str; 4] = ["Red", "Green", "Blue", "Alpha"];

const SOURCES: [(Source, &str); 10] = [
    (Source::Channel(Channel::R), "its red"),
    (Source::Channel(Channel::G), "its green"),
    (Source::Channel(Channel::B), "its blue"),
    (Source::Channel(Channel::A), "its alpha"),
    (Source::Luma, "its brightness"),
    (Source::Inverted(Channel::R), "red, inverted"),
    (Source::Inverted(Channel::G), "green, inverted"),
    (Source::Inverted(Channel::B), "blue, inverted"),
    (Source::Inverted(Channel::A), "alpha, inverted"),
    (Source::One, "white"),
];

fn says(s: Source) -> String {
    SOURCES.iter().find(|(x, _)| *x == s).map_or_else(|| s.label(), |(_, l)| (*l).to_owned())
}

pub struct Combine {
    /// For each channel of the result, an item and what to take from it.
    inputs: [Option<(usize, Source)>; 4],
    /// Channels without an item have this value everywhere.
    fill: [u8; 4],
}

impl Default for Combine {
    fn default() -> Self {
        Self { inputs: [None; 4], fill: [0, 0, 0, 255] }
    }
}

#[cfg(test)]
impl Combine {
    pub fn take_red(&mut self, item: usize) {
        self.inputs[0] = Some((item, Source::Channel(Channel::R)));
    }
}

impl Textures {
    pub(super) fn combine_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        hint(ui, "Each channel of a new picture comes from a texture you choose. Open one, then press the plus of a channel.");
        let Some(items) = self.items.clone() else { return };
        let open = self.selected.map(|i| (i, items.items[i].name.as_str()));
        for c in 0..4 {
            section_label(ui, NAMES[c]);
            let input = &mut self.combine.inputs[c];
            property_with(ui, "Texture", |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if input.is_some() && icon_button(ui, Icon::Close, "Use one value instead").clicked() {
                        *input = None;
                    }
                    ui.add_enabled_ui(open.is_some(), |ui| {
                        let tip = open.map_or("Open a texture first".into(), |(_, n)| format!("Take {n}"));
                        if icon_button(ui, Icon::Plus, &tip).clicked()
                            && let Some((i, _)) = open
                        {
                            let from = input.map_or(Source::Channel(Channel::ALL[c]), |x| x.1);
                            *input = Some((i, from));
                        }
                    });
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| match input {
                        Some((i, _)) => {
                            ui.add(egui::Label::new(Type::Body.text(&items.items[*i].name).color(CHANNELS[c].1)).truncate());
                        }
                        None => {
                            ui.label(Type::Body.weak("None"));
                        }
                    });
                });
            });
            match &mut self.combine.inputs[c] {
                Some((_, from)) => property_with(ui, "Take", |ui| {
                    egui::ComboBox::from_id_salt(("combine", c)).selected_text(says(*from)).width(ui.available_width()).show_ui(ui, |ui| {
                        for (s, name) in SOURCES {
                            ui.selectable_value(from, s, name);
                        }
                    });
                }),
                None => property_with(ui, "Value", |ui| {
                    ui.add(DragValue::new(&mut self.combine.fill[c]).range(0..=255));
                }),
            }
        }
        ui.add_space(space::M);
        ui.horizontal_wrapped(|ui| {
            let any = self.combine.inputs.iter().any(Option::is_some) && self.out.job.is_none();
            ui.add_enabled_ui(any, |ui| {
                if primary_button(ui, Icon::Save, "Save the picture").on_hover_text("A PNG in the export folder, as large as the first texture").clicked() {
                    self.save_combined(cx);
                }
            });
            ui.add_enabled_ui(self.current.is_some() && self.out.job.is_none(), |ui| {
                if icon_text_button(ui, Icon::Layers, "Split the open one").on_hover_text("Save its red, green, blue and alpha as four grey pictures").clicked()
                    && let Some(i) = self.selected
                {
                    let opts = Options { channels: ChannelChoice::Split, mip: self.view.mip, surface: self.view.surface, template: cx.prefs.textures.name_template.clone(), ..Options::default() };
                    self.export_items(vec![i], opts, cx.prefs.exports(), cx);
                }
            });
        });
    }

    fn save_combined(&mut self, cx: &mut Cx) {
        let Some(items) = self.items.clone() else { return };
        let (inputs, fill, dir) = (self.combine.inputs, self.combine.fill, cx.prefs.exports());
        self.start(cx, "Combining channels", move |_| {
            let (img, name) = combined(&items, inputs, fill)?;
            let path = dir.join(format!("{}.png", save::sanitize(&name)));
            ensure_outside_install(&path)?;
            let bytes = pixels::encode_png_bytes(img.width, img.height, &img.px)?;
            let path = save::free_path(&path, &bytes);
            export::write_file(&path, &bytes)?;
            Ok((vec![path], vec![]))
        });
    }
}

/// The picture, as large as the first texture, and a name for it.
fn combined(items: &Items, inputs: [Option<(usize, Source)>; 4], fill: [u8; 4]) -> Result<(Rgba, String)> {
    let cache = TexCache::new(4);
    let mut size = None;
    let mut images: [Option<(Rgba, Source)>; 4] = Default::default();
    let mut names: Vec<&str> = Vec::new();
    for (slot, input) in images.iter_mut().zip(inputs) {
        let Some((i, from)) = input else { continue };
        let d = decode::decode_item(&cache, items, i, 0, 0)?;
        let mut img = save::prepare_rgba(&d, false, None);
        let (w, h) = *size.get_or_insert((img.width, img.height));
        if (img.width, img.height) != (w, h) {
            img = edits::resize(&img, w, h, ResizeFilter::Lanczos3);
        }
        if !names.contains(&items.items[i].name.as_str()) {
            names.push(&items.items[i].name);
        }
        *slot = Some((img, from));
    }
    let (w, h) = size.context("no texture was chosen")?;
    let planes: [Option<(&[u8], Source)>; 4] = std::array::from_fn(|c| images[c].as_ref().map(|(img, s)| (img.px.as_slice(), *s)));
    let px = channels::pack(w as usize * h as usize, planes, fill);
    Ok((Rgba::new(w, h, px), format!("{} combined", names.join(" "))))
}
