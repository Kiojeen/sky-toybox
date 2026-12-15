//! Terrain materials.
//!
//! The game registers a fixed table of terrain materials in code (one entry
//! per material id): which terrain shader to use, its triplanar normal maps,
//! a default colour, metalness, roughness and UV scale. A level's
//! `LevelMaterial` objects then override the colour. The values below were
//! read from that registration table in the game executable.

use glam::Vec3;

/// The terrain shader family a material uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TerrainKind {
    /// `RockFaceSh`: flat colour with triplanar `...Sh` normal/occlusion maps.
    Rock,
    /// `SandSh`: rippled sand with view-dependent sparkle.
    Sand,
    /// `SnowSh`: snow with soft subsurface look and sparkle.
    Snow,
    /// `GrassSh`: grass and moss with noisy blended edges.
    Grass,
    /// `CloudSh`: cloud banks baked into the terrain.
    Cloud,
}

impl TerrainKind {
    pub fn index(self) -> u32 {
        match self {
            Self::Rock => 0,
            Self::Sand => 1,
            Self::Snow => 2,
            Self::Grass => 3,
            Self::Cloud => 4,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TerrainMaterialDef {
    pub kind: TerrainKind,
    /// Texture for the top (XZ) projection, or the primary normal map.
    pub top: &'static str,
    /// Texture for the side (XY/ZY) projections, or the secondary normal map.
    pub side: &'static str,
    /// Mask texture (sand/grass edges).
    pub mask: &'static str,
    pub color: Vec3,
    pub metalness: f32,
    pub roughness: f32,
    pub uv_scale: f32,
}

/// Hue in radians, saturation, value -> linear RGB (the game's colour helper).
fn hsv(h: f32, s: f32, v: f32) -> Vec3 {
    let h6 = (h / std::f32::consts::TAU).rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - ((h6 % 2.0) - 1.0).abs());
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Vec3::new(r, g, b) + Vec3::splat(v - c)
}

#[allow(clippy::too_many_arguments)]
fn rock(top: &'static str, side: &'static str, h: f32, s: f32, v: f32, metal: f32, rough: f32, uv: f32) -> TerrainMaterialDef {
    TerrainMaterialDef {
        kind: TerrainKind::Rock,
        top,
        side,
        mask: "",
        color: hsv(h, s, v),
        metalness: metal,
        roughness: rough,
        uv_scale: uv,
    }
}

/// The engine's built-in definition for a terrain material id.
// Hues are the engine's own literals (radians); some happen to be near PI/6 or PI/2.
#[allow(clippy::approx_constant)]
pub fn builtin(id: u8) -> TerrainMaterialDef {
    use std::f32::consts::PI;
    match id {
        1 => rock("RockHeightCliffSh", "RockHeightCliffSh", 3.0369, 0.25, 0.16, 0.0, 1.0, 0.425),
        5 | 30 => rock("WoodSh", "WoodSh", 0.6109, 0.0, 0.4, 0.0, 0.65, 0.1),
        7 | 8 => rock("WoodPlankSh", "WoodPlankSh", 0.6109, 0.9, 0.2, 0.0, 0.5, 0.5),
        17 => rock("SoilSh", "SoilSh", 3.3336, 0.24, 0.01, 0.0, 0.9, 0.45),
        18 => rock("CliffSh", "CliffSh", 3.3336, 0.24, 0.35, 0.0, 1.0, 0.25),
        19 => rock("CliffSh", "CliffSh", 3.0369, 0.25, 0.2, 0.0, 1.0, 0.45),
        20 => rock("WallSh", "WallSh", 0.6109, 0.0, 0.7, 0.1, 0.95, 0.25),
        21 => rock("GoldSh", "GoldSh", 0.6109, 1.0, 0.7, 1.0, 0.05, 1.0),
        22 => rock("GlacierSh", "GlacierSh", 3.2289, 0.225, 0.65, 0.025, 0.05, 0.175),
        23 => rock("TileCeilingSh", "TileCeilingSh", PI, 0.0, 0.5, 0.0, 1.0, 0.5),
        24 => rock("TileFloorSh", "WallSh", 3.0369, 0.25, 0.12, 0.1, 1.0, 0.25),
        25 => rock("TileFloorSh", "CliffSh", PI, 0.0, 0.5, 0.0, 0.75, 0.15),
        26 => rock("BrickSh", "BrickSh", 3.0369, 0.25, 0.16, 0.0, 1.0, 0.3),
        27 => rock("SoilSh", "SoilSh", 3.3336, 0.24, 0.01, 0.0, 0.25, 0.45),
        28 => rock("CliffWetSh", "CliffWetSh", PI, 0.42, 0.1, 0.0, 0.25, 0.25),
        29 => rock("WallSh", "WallSh", 0.6109, 0.0, 0.7, 0.0, 0.95, 1.0),
        32..=34 | 36 => {
            let (h, s, v) = match id {
                33 => (0.5236, 0.05, 0.2),
                36 => (2.967, 0.03, 0.4),
                _ => (2.967, 0.05, 0.4),
            };
            TerrainMaterialDef {
                kind: TerrainKind::Sand,
                top: "Noise3Ch",
                side: "Noise3Ch",
                mask: "SandMask",
                color: hsv(h, s, v),
                metalness: 0.0,
                roughness: 0.5,
                uv_scale: 0.25,
            }
        }
        35 => TerrainMaterialDef {
            kind: TerrainKind::Snow,
            top: "Noise3Ch",
            side: "OceanNormal",
            mask: "SandMask",
            color: hsv(0.5236, 0.0, 0.7),
            metalness: 0.0,
            roughness: 0.5,
            uv_scale: 0.25,
        },
        48..=53 => {
            let (h, s, v) = match id {
                49 => (1.7453, 0.3, 0.25),
                50 => (1.5708, 0.4, 0.37),
                _ => (1.6232, 0.4, 0.25),
            };
            TerrainMaterialDef {
                kind: TerrainKind::Grass,
                top: "GrassNorTex0",
                side: "GrassNorTex1",
                mask: "GrassMask",
                color: hsv(h, s, v),
                metalness: 0.075,
                roughness: 0.8,
                uv_scale: 1.0,
            }
        }
        80 => TerrainMaterialDef {
            kind: TerrainKind::Cloud,
            top: "",
            side: "",
            mask: "",
            color: hsv(2.356, 0.0, 0.7),
            metalness: 0.0,
            roughness: 1.0,
            uv_scale: 1.0,
        },
        _ => rock("CliffSh", "CliffSh", 3.0369, 0.25, 0.16, 0.0, 1.0, 0.425),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_matches_known_values() {
        assert!((hsv(0.0, 0.0, 0.5) - Vec3::splat(0.5)).length() < 1e-5);
        assert!((hsv(0.0, 1.0, 1.0) - Vec3::X).length() < 1e-5);
        let g = hsv(std::f32::consts::TAU / 3.0, 1.0, 1.0);
        assert!((g - Vec3::Y).length() < 1e-4);
    }

    #[test]
    fn known_kinds() {
        assert_eq!(builtin(16).kind, TerrainKind::Rock);
        assert_eq!(builtin(32).kind, TerrainKind::Sand);
        assert_eq!(builtin(35).kind, TerrainKind::Snow);
        assert_eq!(builtin(48).kind, TerrainKind::Grass);
        assert_eq!(builtin(80).kind, TerrainKind::Cloud);
    }
}
