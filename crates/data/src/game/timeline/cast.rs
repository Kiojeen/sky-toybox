//! The characters of a level that its timelines move and animate: spirits, guides, the people of
//! quests. Each `Npc` object says who it is (`defName`, the `NpcDefs` name), what it wears, piece by
//! piece, and where it stands as the level starts. Some are placeholders that the level makes into
//! someone with `Npc_SetDef` before a cut scene: Home's `season_03` is each season's guide in turn.

use crate::game::events::refs;
use crate::game::tgcl::{FieldsExt, Object};
use std::collections::{BTreeMap, HashSet};
use crate::kid::catalog::OutfitSlot;
use glam::{Mat4, Vec3};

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
    /// What the level's `Npc_SetDef` nodes make it, each once, in file order.
    pub defs: Vec<String>,
    /// Places in metres the level sends it to by other ways than timelines (a quest's
    /// `Npc_Teleport`, `Npc_Appear`, `TransformNpc`, `Npc_WalkTo`): many stand parked under the
    /// ground until one of these brings them where their cut scene is.
    pub places: Vec<Vec3>,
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
    let defs = set_defs(nodes);
    let places = sent_to(nodes);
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
            defs: defs.get(&node).cloned().unwrap_or_default(),
            places: places.get(&node).cloned().unwrap_or_default(),
        });
    }
    out
}

/// The steps that send a character somewhere, and the field that says where.
const SENDS: [(&str, &str); 4] = [("Npc_Teleport", "position"), ("Npc_Appear", "appearPos"), ("TransformNpc", "target"), ("Npc_WalkTo", "target")];

/// Where the level's steps send each character, by its node, each place once.
fn sent_to(nodes: &[Object]) -> BTreeMap<usize, Vec<Vec3>> {
    let mut out: BTreeMap<usize, Vec<Vec3>> = BTreeMap::new();
    for o in nodes {
        let Some((_, field)) = SENDS.iter().find(|(c, _)| *c == o.class) else { continue };
        let Some(&npc) = refs(&o.fields, "npc").first().filter(|&&n| nodes.get(n).is_some_and(|c| c.class == "Npc")) else { continue };
        let Some(at) = refs(&o.fields, field).first().and_then(|&n| place(nodes, n, 0)) else { continue };
        let list = out.entry(npc).or_default();
        if !list.iter().any(|p| p.distance(at) < 0.01) {
            list.push(at);
        }
    }
    out
}

/// Where a node is: a marker, anything with a transform, or the first of a group.
fn place(nodes: &[Object], n: usize, depth: usize) -> Option<Vec3> {
    let o = nodes.get(n)?;
    if o.class == "Clump" {
        return (depth < 4).then(|| refs(&o.fields, "data").into_iter().find_map(|m| place(nodes, m, depth + 1))).flatten();
    }
    o.fields.vec4("pos").map(|p| p.truncate()).or_else(|| o.fields.mat4("transform").map(|m| m.w_axis.truncate()))
}

/// Which `NpcDefs` names the level's `Npc_SetDef` nodes give each character, by its node.
fn set_defs(nodes: &[Object]) -> BTreeMap<usize, Vec<String>> {
    let mut out: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for o in nodes.iter().filter(|o| o.class == "Npc_SetDef") {
        let Some(def) = o.fields.str("defName").map(str::trim).filter(|d| !d.is_empty()) else { continue };
        let mut open: Vec<usize> = refs(&o.fields, "npc");
        open.extend(refs(&o.fields, "npcs"));
        let mut seen = HashSet::new();
        while let Some(n) = open.pop() {
            match nodes.get(n) {
                Some(g) if seen.insert(n) && g.class == "Clump" => open.extend(refs(&g.fields, "data")),
                Some(c) if c.class == "Npc" => {
                    let list = out.entry(n).or_default();
                    if !list.iter().any(|d| d == def) {
                        list.push(def.to_owned());
                    }
                }
                _ => {}
            }
        }
    }
    out
}
