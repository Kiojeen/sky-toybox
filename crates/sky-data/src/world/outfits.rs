//! A light index of `OutfitDefs.json` and `PlaceableDefs.json`: enough to resolve the hashes and
//! seasons other tables use. Names are the same as in [`crate::kid::catalog::AssetCatalog`].

use super::source::{EMPTY_HASH, fnv1a, read_list};
use crate::kid::catalog::OutfitSlot;
use anyhow::Result;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct OutfitDef {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub mesh: String,
    pub icon: String,
    /// `season_07`, `mischief_25`, or empty.
    pub season: String,
    pub shader: String,
    /// Shader used when a spirit wears the piece, e.g. `SpiritBody`.
    #[serde(rename = "spiritShader")]
    pub spirit_shader: String,
    #[serde(rename = "inCloset")]
    pub in_closet: bool,
}

impl OutfitDef {
    pub fn slot(&self) -> Option<OutfitSlot> {
        OutfitSlot::from_type_str(&self.kind)
    }
}

/// A prop that can be placed in the world.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct PropDef {
    pub name: String,
    /// The item that places it, e.g. `CharSkyKid_Prop_TeaTable`.
    pub outfit_name: String,
    pub mesh: String,
    /// The game's own shelf: `Tables`, `Plushies`, `LightsLarge`...
    pub category: String,
    pub shader: String,
}

#[derive(Clone, Debug, Default)]
pub struct OutfitIndex {
    pub outfits: Vec<OutfitDef>,
    pub props: Vec<PropDef>,
    by_hash: HashMap<u32, usize>,
}

impl OutfitIndex {
    pub fn load_outfits(resources: &Path) -> Result<Vec<OutfitDef>> {
        read_list(&resources.join("OutfitDefs.json"))
    }

    pub fn load_props(resources: &Path) -> Result<Vec<PropDef>> {
        read_list(&resources.join("PlaceableDefs.json"))
    }

    pub fn new(outfits: Vec<OutfitDef>, props: Vec<PropDef>) -> Self {
        let by_hash = outfits.iter().enumerate().map(|(i, o)| (fnv1a(&o.name), i)).collect();
        Self { outfits, props, by_hash }
    }

    /// The outfit a hashed id stands for. `None` for the empty slot and for unknown ids.
    pub fn by_hash(&self, hash: u32) -> Option<&OutfitDef> {
        if hash == EMPTY_HASH { None } else { self.by_hash.get(&hash).map(|&i| &self.outfits[i]) }
    }

    pub fn by_name(&self, name: &str) -> Option<&OutfitDef> {
        self.by_hash(fnv1a(name)).filter(|o| o.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_hashes_and_names() {
        let outfits = super::super::source::parse_list(
            br#"[{"name":"CharSkyKid_Hat_Test","type":"hat","inCloset":true,"season":"season_09"},{"name":"B","type":"odd"}]"#,
        )
        .unwrap();
        let index = OutfitIndex::new(outfits, Vec::new());
        let hat = index.by_hash(fnv1a("CharSkyKid_Hat_Test")).unwrap();
        assert_eq!(hat.slot(), Some(OutfitSlot::Hat));
        assert!(index.by_hash(EMPTY_HASH).is_none() && index.by_hash(7).is_none());
        assert_eq!(index.by_name("B").and_then(OutfitDef::slot), None);
    }
}
