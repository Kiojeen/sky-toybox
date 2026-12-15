//! `MapDefs.json`: realms, their levels and the landmarks shown on the map.

use anyhow::Result;
use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Landmark {
    /// `Dawn_Plateau`. Map shrines in the levels refer to it.
    pub id: String,
    /// The map's realm, e.g. `Dawn`.
    pub realm: String,
    /// Level folder it is in.
    pub level: String,
    /// String key of the title; see [`super::strings::Strings::plain`].
    pub title_key: String,
    /// Icon region on the map atlas (`UIMapAtlas.lua`). Often empty.
    pub icon: String,
    /// Position on the map sheet, per cent from the top left.
    pub map_pos: [f32; 2],
    pub is_temple: bool,
}

#[derive(Deserialize)]
struct RawLayer {
    #[serde(default)]
    name: String,
    #[serde(default)]
    data: serde_json::Value,
}

#[derive(Deserialize)]
struct RawRealm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    landmarks: Vec<RawLandmark>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLandmark {
    name: String,
    #[serde(default)]
    loc_name: Option<String>,
    #[serde(default)]
    level_name: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    pos_x: f32,
    #[serde(default)]
    pos_y: f32,
    #[serde(default)]
    is_temple: bool,
}

pub fn load(resources: &Path) -> Result<Vec<Landmark>> {
    Ok(landmarks(super::source::read_list(&resources.join("MapDefs.json"))?))
}

fn landmarks(layers: Vec<RawLayer>) -> Vec<Landmark> {
    let realms = layers.into_iter().filter(|l| l.name == "Realms").filter_map(|l| match l.data {
        serde_json::Value::Array(rows) => Some(rows),
        _ => None,
    });
    let mut out = Vec::new();
    for realm in realms.flatten().filter_map(|r| serde_json::from_value::<RawRealm>(r).ok()) {
        for mark in realm.landmarks {
            out.push(Landmark {
                id: mark.name,
                realm: realm.name.clone(),
                level: mark.level_name.unwrap_or_default(),
                title_key: mark.loc_name.unwrap_or_default(),
                icon: mark.icon.unwrap_or_default(),
                map_pos: [mark.pos_x, mark.pos_y],
                is_temple: mark.is_temple,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_realm_layer_only() {
        let json = br#"[
            {"name":"Paths","data":[{"name":"x"}]},
            {"name":"Realms","data":[{"name":"North","posX":1,"landmarks":[
                {"name":"Cave","locName":"title_cave_01","levelName":"NorthCave","posX":4.5,"posY":2,"icon":null,"isTemple":true},
                {"name":"Bare"}]}, 7]}]"#;
        let marks = landmarks(super::super::source::parse_list(json).unwrap());
        assert_eq!(marks.len(), 2);
        assert_eq!((marks[0].realm.as_str(), marks[0].level.as_str()), ("North", "NorthCave"));
        assert_eq!(marks[0].map_pos, [4.5, 2.0]);
        assert!(marks[0].is_temple && marks[1].title_key.is_empty());
    }
}
