//! Flames and candles of a level (`Flame`, `CandleObject`). The game makes them itself, so no mesh
//! or material in the level's files says what they look like; `docs/lighting.md` has what is known.

use glam::{Mat4, Vec2, Vec3, Vec4};

use super::level::{Blend, MaterialParams, PlacedObject, ShaderFamily, Special};
use super::tgcl::{Fields, FieldsExt};

/// Mesh name of the card every flame is drawn on. It is 1 high about the wick, and no file.
pub const CARD: &str = "<flame>";
/// Shader names of what is made here.
pub const FLAME: &str = "Flame";
pub const CANDLE: &str = "Candle";

/// The card: how far it reaches sideways, below the wick and above it, for a flame of size 1.
pub const CARD_HALF: f32 = 0.2;
pub const CARD_FOOT: f32 = -0.09;
pub const CARD_TOP: f32 = 0.91;

/// A candle's flame next to one of size 1.
const CANDLE_FLAME: f32 = 0.35;

/// Mesh and height of the wick, by `kCandleMesh`: default, ground, player, premium, ancestor,
/// note, season, (7 is not used), the two treasure candles, memory.
fn candle_mesh(kind: u32) -> (&'static str, f32) {
    match kind {
        2 => ("CandlePlayer", 0.22),
        4 => ("CandleAncestor", 0.26),
        8 => ("CandleTreasure_01", 0.54),
        9 => ("CandleTreasure_02", 0.85),
        _ => ("CandleDefault", 0.31),
    }
}

fn flame(at: Vec3, size: f32, enabled: bool) -> PlacedObject {
    PlacedObject {
        guid: 0,
        mesh: CARD.into(),
        shader: FLAME.into(),
        family: ShaderFamily::Translucent,
        transform: Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(size)),
        params: MaterialParams {
            special: Some(Special::Flame { outer: Vec3::new(1.0, 0.25, 0.04), inner: Vec3::new(1.0, 0.6, 0.2) }),
            blend: Some(Blend::ReadyOver),
            ..plain()
        },
        enabled,
        is_cloud: false,
        terrain_material: None,
        beamo: false,
    }
}

fn plain() -> MaterialParams {
    MaterialParams { diffuse1_scale: 1.0, normal_scale: 1.0, uv_scale: Vec2::ZERO, ..Default::default() }
}

/// What a `Flame` or `CandleObject` node puts into the level. A flame that is out comes switched off:
/// an event can light it.
pub fn placed(class: &str, f: &Fields) -> Vec<PlacedObject> {
    let Some(transform) = f.mat4("transform").filter(|t| t.is_finite()) else { return Vec::new() };
    let on = |key: &str, other: bool| f.bool(key).unwrap_or(other);
    let size = transform.determinant().abs().cbrt();
    if !(0.01..100.0).contains(&size) {
        return Vec::new();
    }
    let (enabled, at) = (on("enabled", true), transform.w_axis.truncate());
    if class == "Flame" {
        return if on("shouldRender", true) { vec![flame(at, size, enabled && on("lit", true))] } else { Vec::new() };
    }
    let (mesh, wick) = candle_mesh(f.u32("meshType").unwrap_or(0));
    let mut out = vec![PlacedObject {
        guid: f.u32("bstGuid").unwrap_or(0),
        mesh: mesh.into(),
        shader: CANDLE.into(),
        family: ShaderFamily::Lit,
        transform,
        params: MaterialParams { color: Some(Vec4::new(0.9, 0.82, 0.72, 1.0)), ..plain() },
        enabled,
        is_cloud: false,
        terrain_material: None,
        beamo: false,
    }];
    out.push(flame(transform.transform_point3(Vec3::Y * wick), size * CANDLE_FLAME, enabled && on("lit", false)));
    out
}

#[cfg(test)]
mod tests {
    use super::super::tgcl::Value;
    use super::*;

    fn node(size: f32, flags: &[(&str, u8)]) -> Fields {
        let m = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)) * Mat4::from_scale(Vec3::splat(size));
        let mut f = Fields::new();
        f.insert("transform".into(), Value::Raw(m.to_cols_array().iter().flat_map(|v| v.to_le_bytes()).collect()));
        f.extend(flags.iter().map(|(k, v)| (k.to_string(), Value::Raw(vec![*v]))));
        f
    }

    #[test]
    fn a_lit_candle_has_its_flame_on_the_wick() {
        let lit = placed("CandleObject", &node(2.0, &[("lit", 1)]));
        assert_eq!(lit.len(), 2);
        assert!((lit[1].transform.w_axis.truncate() - Vec3::new(1.0, 2.62, 3.0)).length() < 1e-4);
        assert!(lit[1].enabled && !placed("CandleObject", &node(2.0, &[("lit", 0)]))[1].enabled);
    }

    #[test]
    fn flames_that_are_out_are_left_out() {
        assert_eq!(placed("Flame", &node(0.5, &[("lit", 1), ("shouldRender", 1)])).len(), 1);
        assert!(!placed("Flame", &node(0.5, &[("lit", 0)]))[0].enabled);
        assert!(placed("Flame", &node(0.5, &[("shouldRender", 0)])).is_empty());
        assert!(placed("Flame", &node(0.0, &[("lit", 1)])).is_empty());
    }
}
