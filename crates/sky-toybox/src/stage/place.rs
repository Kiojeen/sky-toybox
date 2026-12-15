//! Adding things to a scene: kids, closet props, pieces of scenery.

use super::Selection;
use super::Stage;
use crate::core::Library;
use crate::core::project::{Kid, Project};
use glam::Vec3;
use sky_data::kid::catalog::{AssetCatalog, OutfitItem, OutfitSlot};
use sky_data::scene::{MapMeshPlacement, StageMeshEntry};
use sky_render::stage::maps::infer_world_mesh_texture;
use std::collections::HashMap;

/// What can be dragged around the app, from lists onto the stage, the timeline and lists.
#[derive(Clone, Debug, PartialEq)]
pub enum Dragged {
    /// A world mesh by name.
    Scenery(String),
    /// A closet prop by item name.
    Prop(String),
    /// Any closet item, to wear.
    Item(String),
    /// A new kid, or a copy of the selected one.
    Kid { copy: bool },
    Emote { label: String, clips: Vec<sky_film::ClipRef> },
    Level(String),
    Texture(String),
    Sound { bank: String, name: String, secs: f32 },
}

impl Dragged {
    pub fn label(&self) -> String {
        match self {
            Self::Scenery(n) => pretty_name(n),
            Self::Prop(n) | Self::Item(n) | Self::Texture(n) | Self::Level(n) => pretty_name(n),
            Self::Kid { copy: false } => "New kid".into(),
            Self::Kid { copy: true } => "Copy of the kid".into(),
            Self::Emote { label, .. } => label.clone(),
            Self::Sound { name, .. } => name.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Structures,
    Rocks,
    Plants,
    Statues,
    Lights,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Self::Structures, Self::Plants, Self::Rocks, Self::Statues, Self::Lights];

    pub fn label(self) -> &'static str {
        match self {
            Self::Structures => "Structures",
            Self::Rocks => "Rocks",
            Self::Plants => "Plants",
            Self::Statues => "Statues and creatures",
            Self::Lights => "Lights",
        }
    }

    /// From the words the game uses in mesh names.
    pub fn of(mesh: &str) -> Self {
        let m = mesh.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
        if has(&["rock", "stone", "boulder", "cliff", "pebble", "crystal"]) {
            Self::Rocks
        } else if has(&["tree", "bush", "plant", "flower", "grass", "fern", "leaf", "vine"]) {
            Self::Plants
        } else if has(&["statue", "ancestor", "idol", "elder", "spirit", "manta", "bird"]) {
            Self::Statues
        } else if has(&["candle", "lantern", "torch", "lamp", "brazier", "fire", "flame", "light"]) {
            Self::Lights
        } else {
            Self::Structures
        }
    }

    /// Height a new piece is fitted to, in studio units. Meshes come in many scales.
    fn height(self) -> f32 {
        match self {
            Self::Rocks => 4.8,
            Self::Plants => 18.0,
            Self::Statues => 14.0,
            Self::Lights => 4.5,
            Self::Structures => 9.0,
        }
    }
}

pub fn scenery(entry: &StageMeshEntry, textures: &HashMap<String, String>, at: [f32; 3]) -> MapMeshPlacement {
    MapMeshPlacement {
        mesh_name: entry.name.clone(),
        custom_path: Some(entry.path.clone()),
        diffuse_tex: infer_world_mesh_texture(&entry.name, textures),
        tint: [0.96, 0.95, 0.93],
        target_height: Some(Kind::of(&entry.name).height()),
        offset: at,
        ..Default::default()
    }
}

pub fn can_place(item: &OutfitItem) -> bool {
    item.slot == OutfitSlot::Prop && !matches!(item.raw.mesh.trim(), "" | "None" | "Outfit_None") && !item.name.ends_with("_None")
}

pub fn closet_prop(name: &str, catalog: &AssetCatalog, at: [f32; 3]) -> Option<MapMeshPlacement> {
    let item = catalog.items.get(*catalog.by_name.get(name)?)?;
    let height = match item.raw.mesh.as_str() {
        "Prop_Umbrella" => Some(9.5),
        m if m.contains("Backpack") => Some(3.2),
        _ => None,
    };
    Some(MapMeshPlacement {
        mesh_name: format!("outfit:{}", item.name),
        diffuse_tex: item.raw.diffuse_tex.clone(),
        tint: [1.0; 3],
        target_height: height,
        offset: at,
        label: Some(item.display_name.clone()),
        ..Default::default()
    })
}

impl Stage {
    /// A free spot on the ground beside the selected kid, going round it as props are added.
    pub fn free_spot(&self, project: &Project) -> [f32; 3] {
        let scene = project.scene();
        let kid = scene.active_kid().map_or(Vec3::ZERO, |k| Vec3::from(k.at.offset));
        let a = scene.props.len() as f32 * 0.9 + 0.4;
        let p = kid + Vec3::new(a.cos() * 9.0, 0.0, a.sin() * 7.0 + 2.5);
        [p.x, self.floor(p.x, p.z, p.y + 12.0).unwrap_or(p.y), p.z]
    }

    /// Adds a piece by name: world scenery, or a prop from the closet.
    pub fn add_prop(&mut self, project: &mut Project, lib: &Library, name: &str, at: Option<[f32; 3]>) -> bool {
        let at = at.unwrap_or_else(|| self.free_spot(project));
        let made = match lib.stage_meshes.iter().find(|m| m.name == name) {
            Some(e) => Some(scenery(e, &lib.world_textures, at)),
            None => lib.outfits.as_ref().and_then(|c| closet_prop(name, c, at)),
        };
        let Some(p) = made else { return false };
        let scene = project.scene_mut();
        scene.props.push(p);
        self.selection = Selection::Prop(scene.props.len() - 1);
        true
    }

    /// Adds a kid, or a copy of the selected one, and selects it.
    pub fn add_kid(&mut self, project: &mut Project, copy: bool, at: Option<[f32; 3]>) -> u64 {
        let name = project.scene().free_kid_name();
        let last = project.scene().active_kid().map(|k| k.at);
        let mut kid = match project.scene().active_kid().filter(|_| copy).cloned() {
            Some(k) => Kid { id: project.new_id(), name, visible: true, ..k },
            None => project.new_kid(name),
        };
        kid.at.offset = at.unwrap_or_else(|| {
            let p = last.map_or(Vec3::ZERO, |t| Vec3::from(t.offset)) + Vec3::X * 9.0;
            [p.x, self.floor(p.x, p.z, p.y + 12.0).unwrap_or(p.y), p.z]
        });
        let id = kid.id;
        let scene = project.scene_mut();
        scene.kids.push(kid);
        scene.active = id;
        self.selection = Selection::Kid;
        id
    }

    pub fn delete_kid(&mut self, project: &mut Project, id: u64) {
        let scene = project.scene_mut();
        let Some(i) = scene.kids.iter().position(|k| k.id == id) else { return };
        scene.kids.remove(i);
        if scene.active == id {
            scene.active = scene.kids.get(i.min(scene.kids.len().saturating_sub(1))).map_or(0, |k| k.id);
        }
        self.selection = Selection::Kid;
    }

    /// Deletes the selected prop, hides the selected level piece, or deletes the selected kid
    /// when another is left.
    pub fn delete_selection(&mut self, project: &mut Project) {
        let scene = project.scene_mut();
        match self.selection {
            Selection::Prop(i) if i < scene.props.len() => {
                scene.props.remove(i);
                self.selection = Selection::Kid;
            }
            Selection::Piece(i) => {
                if let Some(l) = &mut scene.level {
                    l.hidden.insert(i);
                }
                self.selection = Selection::Kid;
            }
            Selection::Kid if scene.kids.len() > 1 => {
                let id = scene.active;
                self.delete_kid(project, id);
            }
            _ => {}
        }
    }

    /// Copies the selected prop or kid. A level piece becomes a prop of the scene's own, which
    /// can be moved and changed freely.
    pub fn duplicate_selection(&mut self, project: &mut Project) {
        match self.selection {
            Selection::Kid => {
                self.add_kid(project, true, None);
            }
            Selection::Prop(i) => {
                let scene = project.scene_mut();
                let Some(mut p) = scene.props.get(i).cloned() else { return };
                p.offset[0] += 3.0;
                scene.props.push(p);
                self.selection = Selection::Prop(scene.props.len() - 1);
            }
            Selection::Piece(i) => {
                let Some(p) = self.set.pieces().get(i) else { return };
                if p.mesh_name.contains(':') {
                    self.notes.push(Ok("Terrain and clouds belong to the level and cannot be copied".into()));
                    return;
                }
                let mut p = MapMeshPlacement { level_piece: None, ..p.clone() };
                p.offset[0] += 3.0;
                let scene = project.scene_mut();
                scene.props.push(p);
                self.selection = Selection::Prop(scene.props.len() - 1);
            }
        }
    }
}

/// "AP03_tree-largeA" as a person would write it: "AP03 tree large A".
pub fn pretty_name(raw: &str) -> String {
    let raw = raw.strip_prefix("outfit:").unwrap_or(raw);
    let mut out = String::with_capacity(raw.len() + 8);
    let chars: Vec<char> = raw.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if matches!(c, '_' | '-') {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            continue;
        }
        let before = i.checked_sub(1).map(|j| chars[j]);
        let after = chars.get(i + 1);
        let new_word = match before {
            Some(b) if c.is_uppercase() => b.is_lowercase() || (b.is_uppercase() && after.is_some_and(|a| a.is_lowercase())),
            Some(b) if c.is_ascii_digit() => b.is_lowercase(),
            _ => false,
        };
        if new_word && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(c);
    }
    out.trim().to_owned()
}

/// A placed thing's name in lists.
pub fn prop_name(p: &MapMeshPlacement) -> String {
    p.label.clone().unwrap_or_else(|| pretty_name(&p.mesh_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_names_become_words() {
        assert_eq!(pretty_name("RainTreeLargeA"), "Rain Tree Large A");
        assert_eq!(pretty_name("AP03_Prop-chair2"), "AP03 Prop chair 2");
        assert_eq!(pretty_name("outfit:Prop_Umbrella"), "Prop Umbrella");
        assert_eq!(pretty_name("__"), "");
    }

    #[test]
    fn kinds_follow_the_names() {
        assert_eq!(Kind::of("CliffRockA"), Kind::Rocks);
        assert_eq!(Kind::of("DawnLantern"), Kind::Lights);
        assert_eq!(Kind::of("Bridge"), Kind::Structures);
    }
}
