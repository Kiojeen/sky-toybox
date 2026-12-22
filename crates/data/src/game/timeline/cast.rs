//! The characters of a level that its timelines move and animate: spirits, guides, the people of
//! quests. Each `Npc` object says who it is (`defName`, the `NpcDefs` name), what it wears, piece by
//! piece, and where it stands as the level starts.

use crate::game::tgcl::{FieldsExt, Object};
use crate::kid::catalog::OutfitSlot;
use glam::Mat4;

#[derive(Clone, Debug, PartialEq)]
pub struct Character {
    /// Index of its `Npc` object in the level's file, as [`super::Who::Npc`] has it.
    pub node: usize,
    /// The `NpcDefs` name; may be empty.
    pub def: String,
    /// Pieces by the names of the closet, those the object names.
    pub outfit: Vec<(OutfitSlot, String)>,
    /// Where it stands as the level starts, level metres.
    pub at: Mat4,
    /// The game's height dial and size, as `NpcDefs` has them.
    pub height: f32,
    pub scale: f32,
    /// Shown as the level starts.
    pub there: bool,
}

/// The object's field for each piece.
const SLOTS: [(&str, OutfitSlot); 10] = [
    ("body", OutfitSlot::Body),
    ("wing", OutfitSlot::Wing),
    ("hair", OutfitSlot::Hair),
    ("hat", OutfitSlot::Hat),
    ("mask", OutfitSlot::Mask),
    ("face", OutfitSlot::Face),
    ("horn", OutfitSlot::Horn),
    ("neck", OutfitSlot::Neck),
    ("feet", OutfitSlot::Feet),
    ("prop", OutfitSlot::Prop),
];

/// The level's characters, in file order. Those without a usable place are left out.
pub fn characters(nodes: &[Object]) -> Vec<Character> {
    let mut out = Vec::new();
    for (node, o) in nodes.iter().enumerate().filter(|(_, o)| o.class == "Npc") {
        let f = &o.fields;
        let Some(at) = f.mat4("transform") else { continue };
        let outfit = SLOTS
            .iter()
            .filter_map(|(key, s)| {
                let name = f.str(key).map(str::trim).filter(|n| !n.is_empty() && *n != "None")?;
                Some((*s, name.to_owned()))
            })
            .collect();
        out.push(Character {
            node,
            def: f.str("defName").unwrap_or("").trim().to_owned(),
            outfit,
            at,
            height: f.f32("height").unwrap_or(0.0),
            scale: f.f32("scale").filter(|s| *s > 0.01).unwrap_or(1.0),
            there: f.bool("enabled").unwrap_or(true),
        });
    }
    out
}
