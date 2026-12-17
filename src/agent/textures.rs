//! The game's textures: a list to search, and single ones saved as pictures into a folder of the
//! user's choosing.

use super::find::{fits, like};
use super::rpc::Reply;
use super::Director;
use anyhow::{Context as _, Result, bail, ensure};
use data::game::Progress;
use data::game::texture::decode::TexCache;
use data::game::texture::items::Items;
use data::game::texture::save::{Options, export_batch};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportTexture {
    /// As `find textures` lists it: `tex:Name` or `sprite:Name`, or the name alone when only one has it.
    texture: String,
    /// A folder of the person's own, as a full path.
    folder: PathBuf,
    #[serde(default)]
    overwrite: bool,
}

impl Director {
    pub(super) fn texture_items(&mut self) -> Result<Arc<Items>> {
        if let Some(i) = &self.textures {
            return Ok(i.clone());
        }
        let catalog = self.lib.textures.clone().context("the textures are not there")?;
        let items = Arc::new(Items::new(catalog, None));
        self.textures = Some(items.clone());
        Ok(items)
    }

    /// Lines for `find textures`.
    pub(super) fn texture_lines(&mut self, q: &str) -> Result<Vec<String>> {
        let items = self.texture_items()?;
        Ok(items
            .items
            .iter()
            .filter(|i| fits(q, &[&i.search]))
            .map(|i| format!("{}: {}x{}, {}, {}{}", i.key, i.width, i.height, i.format, i.category.label(), if i.surfaces > 1 { format!(", {} layers", i.surfaces) } else { String::new() }))
            .collect())
    }

    pub fn export_texture(&mut self, e: ExportTexture) -> Result<Reply> {
        let items = self.texture_items()?;
        let want = e.texture.trim();
        let same = |s: &str| s.eq_ignore_ascii_case(want);
        let found: Vec<usize> = match items.items.iter().position(|i| same(&i.key)) {
            Some(i) => vec![i],
            None => items.items.iter().enumerate().filter(|(_, i)| same(&i.name)).map(|(n, _)| n).collect(),
        };
        let i = match found[..] {
            [one] => one,
            [] => bail!("there is no texture {want}{}", like(want, items.items.iter().map(|i| i.key.as_str()))),
            _ => bail!("several textures are called {want}: {}", found.iter().take(8).map(|n| items.items[*n].key.as_str()).collect::<Vec<_>>().join(", ")),
        };
        ensure!(e.folder.is_absolute(), "give the folder as a full path");
        // Looked at before anything is made: never into the game, and never over a file unasked.
        self.keep_out(&e.folder)?;
        std::fs::create_dir_all(&e.folder).with_context(|| format!("could not make {}", e.folder.display()))?;
        let opts = Options { overwrite: e.overwrite, ..Options::default() };
        let (written, errors) = export_batch(&TexCache::new(2), &items, &[i], &e.folder, &opts, &Progress::default());
        ensure!(errors.is_empty(), "{}", errors.join("; "));
        let it = &items.items[i];
        Ok(format!("Saved {} ({}x{}, {}).", written.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "), it.width, it.height, it.format).into())
    }
}
