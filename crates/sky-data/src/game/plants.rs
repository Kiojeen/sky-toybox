//! Grass blades and flowers: `FlowerPatch` objects. A patch is a volume in the level; on the
//! ground of one terrain material inside it, plants grow at a given density.

use glam::{Quat, Vec3, Vec4};

use super::tgcl::{Fields, FieldsExt};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PatchShape {
    EntireLevel,
    Sphere,
    Cube,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlantKind {
    /// A round blossom that floats a little above the ground (`kFlowerPatchType_Circle`).
    Flower,
    /// A blade of grass.
    Blade,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlantPatch {
    pub shape: PatchShape,
    pub kind: PlantKind,
    /// The terrain material the plants grow on.
    pub material: u8,
    pub center: Vec3,
    /// Half the extent along the patch's own axes, metres.
    pub half: Vec3,
    pub rotation: Quat,
    /// Plants per square metre.
    pub density: f32,
    /// How unevenly they stand: 0 is an even lawn.
    pub noisiness: f32,
    /// Across, metres.
    pub size: (f32, f32),
    /// Above the ground, metres.
    pub height: (f32, f32),
    /// Linear colours; each plant takes one between the two.
    pub color: (Vec3, Vec3),
    /// How far they are grown when the level opens, 0 to 1. Events grow the rest.
    pub grown: f32,
}

impl PlantPatch {
    /// `None` for a patch that is switched off or grows nothing.
    pub fn from_fields(f: &Fields) -> Option<Self> {
        let num = |key: &str, or: f32| f.f32(key).filter(|v| v.is_finite()).unwrap_or(or).max(0.0);
        let vec = |key: &str, or: Vec4| f.vec4(key).filter(|v| v.is_finite()).unwrap_or(or);
        let range = |lo: &str, hi: &str| {
            let (a, b) = (num(lo, 0.0), num(hi, 0.0));
            (a.min(b), a.max(b))
        };
        let patch = Self {
            shape: match f.u32("shape") {
                Some(1) => PatchShape::Sphere,
                Some(2) => PatchShape::Cube,
                _ => PatchShape::EntireLevel,
            },
            kind: if f.u32("type") == Some(1) { PlantKind::Blade } else { PlantKind::Flower },
            material: f.u8("material")?,
            center: vec("pos", Vec4::ZERO).truncate(),
            half: vec("scale", Vec4::ONE).truncate().abs(),
            rotation: Quat::from_vec4(vec("quat", Vec4::W).try_normalize().unwrap_or(Vec4::W)),
            density: num("density", 0.0),
            noisiness: num("noisiness", 0.0),
            size: range("sizeMin", "sizeMax"),
            height: range("heightMin", "heightMax"),
            color: (vec("colorMin", Vec4::ONE).truncate().max(Vec3::ZERO), vec("colorMax", Vec4::ONE).truncate().max(Vec3::ZERO)),
            grown: num("growPercentage", 1.0).min(1.0),
        };
        let grows = f.bool("enabled").unwrap_or(true) && patch.density > 0.0 && patch.grown > 0.0;
        grows.then_some(patch)
    }

    pub fn contains(&self, p: Vec3) -> bool {
        if self.shape == PatchShape::EntireLevel {
            return true;
        }
        let q = self.rotation.inverse() * (p - self.center) / self.half.max(Vec3::splat(1e-4));
        match self.shape {
            PatchShape::Cube => q.abs().max_element() <= 1.0,
            _ => q.length_squared() <= 1.0,
        }
    }

    /// World box around the patch.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        if self.shape == PatchShape::EntireLevel {
            return (Vec3::splat(f32::MIN), Vec3::splat(f32::MAX));
        }
        let axis = |v: Vec3| (self.rotation * v).abs();
        let r = axis(Vec3::X * self.half.x) + axis(Vec3::Y * self.half.y) + axis(Vec3::Z * self.half.z);
        (self.center - r, self.center + r)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tgcl::Value;
    use super::*;

    fn patch(shape: u32) -> Fields {
        let mut f = Fields::new();
        let mut put = |k: &str, v: &[f32]| f.insert(k.into(), Value::Raw(v.iter().flat_map(|x| x.to_le_bytes()).collect()));
        put("pos", &[10.0, 0.0, 0.0, 0.0]);
        put("scale", &[2.0, 1.0, 1.0, 0.0]);
        put("density", &[5.0]);
        f.insert("shape".into(), Value::Raw(shape.to_le_bytes().to_vec()));
        f.insert("material".into(), Value::Raw(vec![48]));
        f
    }

    #[test]
    fn a_patch_covers_its_shape() {
        let ball = PlantPatch::from_fields(&patch(1)).unwrap();
        let cube = PlantPatch::from_fields(&patch(2)).unwrap();
        let corner = Vec3::new(11.9, 0.9, 0.9);
        assert!(cube.contains(corner) && !ball.contains(corner));
        assert!(ball.contains(Vec3::new(11.9, 0.0, 0.0)) && !ball.contains(Vec3::new(12.1, 0.0, 0.0)));
        assert_eq!(cube.bounds(), (Vec3::new(8.0, -1.0, -1.0), Vec3::new(12.0, 1.0, 1.0)));
        assert!(PlantPatch::from_fields(&patch(0)).unwrap().contains(Vec3::splat(1e6)));
    }

    #[test]
    fn a_patch_that_grows_nothing_is_dropped() {
        let mut f = patch(1);
        f.insert("enabled".into(), Value::Raw(vec![0]));
        assert_eq!(PlantPatch::from_fields(&f), None);
        assert_eq!(PlantPatch::from_fields(&Fields::new()), None);
    }
}
