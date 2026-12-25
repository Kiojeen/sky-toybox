//! `ShaderDefs.lua`: the game's list of shaders, each with its draw group, its source files and
//! the switches (`defines`) it is compiled with, e.g.
//!
//! ```lua
//! resource "Shader" "MeshSl" { group = "Opaque", vs = "Mesh.vert", fs = "Mesh.frag", defines="SELF_LIT COLOR_UNIFORM" }
//! ```
//!
//! The switches say what a level's material does with its parameters: `COLOR_UNIFORM` multiplies
//! the surface by `u_diffuseColor`, `SELF_LIT` lets bright parts glow, `BAKED` reads the light
//! baked into the level. Read from the shaders' own reflection lists and their code, so these
//! hold for the shaders that read `Mesh.frag` and `DirectionalLighting.frag`.

use std::collections::HashMap;
use std::path::Path;

/// The switches of one shader that matter for how a level surface looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Defines {
    /// `COLOR_UNIFORM`: the colour is multiplied by `u_diffuseColor`. Shaders without it carry
    /// the parameter all the same (the level editor writes it everywhere) and ignore it.
    pub colour: bool,
    /// `SELF_LIT`: parts brighter than `1 - u_selfLit.x` glow (see `mesh.wgsl`).
    pub self_lit: bool,
    /// `NO_UV`: no texture is read; the surface is its colour alone.
    pub no_uv: bool,
    /// `DAZZLECHAM`: the surface turns into its `u_chamTex` picture as far as `u_chamAmount` says,
    /// with a band of `u_chamColor` where it turns (see `mesh.wgsl`).
    pub dazzle: bool,
    /// `CHAM` alone: a shimmer of `u_chamColor` without a picture of its own. Not drawn.
    pub cham: bool,
    /// Drawn by `Mesh.frag`, whose glow also takes the vertices marked as glowing and
    /// `u_glowIntensity`; the `DirectionalLighting` shaders take neither.
    pub mesh: bool,
}

impl Defines {
    fn parse(list: &str, fs: &str) -> Self {
        let has = |d: &str| list.split_whitespace().any(|w| w == d);
        Self {
            colour: has("COLOR_UNIFORM"),
            self_lit: has("SELF_LIT"),
            no_uv: has("NO_UV"),
            dazzle: has("DAZZLECHAM"),
            cham: has("CHAM"),
            mesh: fs == "Mesh.frag",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderDef {
    /// The pass it is drawn in: `Opaque`, `OpaqueTwoFace`, `Blended`, `Decal`...
    pub group: String,
    /// Fragment shader file, e.g. `Mesh.frag`.
    pub fs: String,
    pub defines: Defines,
}

#[derive(Clone, Debug, Default)]
pub struct ShaderDefs {
    by_name: HashMap<String, ShaderDef>,
}

impl ShaderDefs {
    /// Reads `ShaderDefs.lua`; a missing file gives an empty list.
    pub fn load(path: &Path) -> Self {
        crate::files::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut by_name = HashMap::new();
        for line in text.lines() {
            let line = line.trim_start();
            let Some(rest) = line.strip_prefix("resource \"Shader\" \"") else { continue };
            let Some((name, tail)) = rest.split_once('"') else { continue };
            // A comment after the closing brace may mention other fields.
            let body = tail.split("--").next().unwrap_or(tail);
            let field = |key: &str| -> String {
                body.split(',')
                    .filter_map(|part| part.split_once('='))
                    .find(|(k, _)| k.trim().trim_start_matches('{').trim() == key)
                    .and_then(|(_, v)| v.split('"').nth(1))
                    .unwrap_or("")
                    .to_string()
            };
            // The first one wins: platform blocks come after the shared list.
            let fs = field("fs");
            let defines = Defines::parse(&field("defines"), &fs);
            by_name.entry(name.to_string()).or_insert_with(|| ShaderDef { group: field("group"), fs, defines });
        }
        Self { by_name }
    }

    pub fn get(&self, name: &str) -> Option<&ShaderDef> {
        self.by_name.get(name)
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up shaders in the file's layout: odd spacing, a comment, a later entry of the same name.
    #[test]
    fn reads_groups_files_and_switches() {
        let text = r#"
-- one comment line
resource "Shader" "Blur"		{ vs = "Blur.vert", fs = "Blur.frag" }
resource "Shader" "Shiny"   { group = "Opaque", vs = "Mesh.vert", fs = "Mesh.frag", defines="COLOR_UNIFORM SELF_LIT" }
resource "Shader" "Banner" { group = "Opaque", fs = "Mesh.frag", defines="WAVE SELF_LIT" } -- was defines = "NO_UV"
resource "Shader" "Mural" { group = "Blended", fs = "Mesh.frag", defines = "ALPHA DAZZLECHAM" }
resource "Shader" "Plain" { group = "Opaque", fs = "Lighting.frag", defines="NO_UV COLOR_UNIFORM" }
resource "Shader" "Shiny" { group = "Blended", fs = "Other.frag", defines="" }
"#;
        let defs = ShaderDefs::parse(text);
        assert_eq!(defs.len(), 5);
        let shiny = defs.get("Shiny").unwrap();
        assert_eq!((shiny.group.as_str(), shiny.fs.as_str()), ("Opaque", "Mesh.frag"), "the first entry wins");
        assert_eq!(shiny.defines, Defines { colour: true, self_lit: true, mesh: true, ..Default::default() });
        assert!(!defs.get("Banner").unwrap().defines.no_uv, "a comment is not a field");
        let mural = defs.get("Mural").unwrap().defines;
        assert!(mural.dazzle && !mural.cham);
        let plain = defs.get("Plain").unwrap().defines;
        assert!(plain.no_uv && plain.colour && !plain.mesh);
        assert_eq!(defs.get("Blur").unwrap().defines, Defines::default());
        assert!(defs.get("Missing").is_none());
    }
}
