//! Which of a level's placed objects a captured draw is, so the app can draw its own.

use glam::{Mat4, Vec3};
use std::collections::HashMap;

/// An object of the level as the app has placed it.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    /// The app's number for it.
    pub object: usize,
    pub transform: Mat4,
    /// Indices of its mesh.
    pub indices: u32,
    pub min: Vec3,
    pub max: Vec3,
}

/// The objects of a level by where they are.
#[derive(Default)]
pub struct LevelIndex {
    all: Vec<Placed>,
    by_place: HashMap<[i32; 3], Vec<u32>>,
    by_middle: HashMap<[i32; 3], Vec<u32>>,
    by_count: HashMap<u32, Vec<u32>>,
}

/// Side of the boxes places are sorted into, in metres.
const CELL: f32 = 2.0;
/// How far an object of the level may have moved and still be taken for the same one.
const MOVED: f32 = 60.0;

fn cell(p: Vec3) -> [i32; 3] {
    (p / CELL).floor().to_array().map(|f| f as i32)
}

fn near<'a>(map: &'a HashMap<[i32; 3], Vec<u32>>, p: Vec3) -> impl Iterator<Item = u32> + 'a {
    // The half of the box a point is in says which neighbours can matter.
    let (lo, hi) = (cell(p - CELL * 0.25), cell(p + CELL * 0.25));
    let cells = (lo[0]..=hi[0]).flat_map(move |x| (lo[1]..=hi[1]).flat_map(move |y| (lo[2]..=hi[2]).map(move |z| [x, y, z])));
    cells.filter_map(|c| map.get(&c)).flatten().copied()
}

/// The same matrix, but for rounding.
fn same(a: &Mat4, b: &Mat4) -> bool {
    let (a, b) = (a.to_cols_array(), b.to_cols_array());
    a.iter().zip(&b).enumerate().all(|(i, (a, b))| (a - b).abs() <= if i >= 12 { 0.01 + 1e-5 * b.abs() } else { 1e-3 * (1.0 + b.abs()) })
}

impl LevelIndex {
    pub fn new(all: impl IntoIterator<Item = Placed>) -> Self {
        let mut out = Self { all: all.into_iter().collect(), ..Default::default() };
        for (i, p) in (0u32..).zip(&out.all) {
            out.by_place.entry(cell(p.transform.w_axis.truncate())).or_default().push(i);
            out.by_middle.entry(cell((p.min + p.max) * 0.5)).or_default().push(i);
            out.by_count.entry(p.indices).or_default().push(i);
        }
        out
    }

    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn get(&self, n: usize) -> &Placed {
        &self.all[n]
    }

    /// The object drawn with this matrix and this many indices. The numbers of both are for
    /// [`Self::get`].
    pub fn at(&self, model: &Mat4, indices: u32) -> Option<usize> {
        let here = near(&self.by_place, model.w_axis.truncate()).filter(|i| same(&self.all[*i as usize].transform, model));
        let mut other = None;
        let mut others = 0;
        for i in here {
            if self.all[i as usize].indices == indices {
                return Some(i as usize);
            }
            other = Some(i as usize);
            others += 1;
        }
        // One object alone in its place, drawn with a simpler mesh from afar. Many are placed at
        // the origin, which says nothing.
        other.filter(|_| others == 1 && !same(model, &Mat4::IDENTITY))
    }

    /// The object whose box this is, for geometry that came without a matrix.
    pub fn filling(&self, min: Vec3, max: Vec3, indices: u32) -> Option<usize> {
        let size = max - min;
        let slack = 0.05 + 0.02 * size.max_element();
        near(&self.by_middle, (min + max) * 0.5).map(|i| i as usize).find(|i| {
            let p = &self.all[*i];
            let inside = (min - p.min).min_element() > -slack && (p.max - max).min_element() > -slack;
            // The app's box of a turned object is larger than the object.
            let fits = if p.indices == indices { size.max_element() > 0.4 * (p.max - p.min).max_element() } else { ((p.max - p.min) - size).max_element() < slack };
            inside && fits
        })
    }

    /// The object that now stands elsewhere: the nearest of the same mesh that the game does not
    /// draw in its own place.
    pub fn moved(&self, model: &Mat4, indices: u32, taken: &dyn Fn(usize) -> bool) -> Option<usize> {
        // Small meshes are too alike to tell by their size.
        if indices < 60 {
            return None;
        }
        let at = model.w_axis.truncate();
        let scale = |m: &Mat4| m.x_axis.truncate().length();
        let all = self.by_count.get(&indices)?.iter().map(|i| *i as usize);
        let all = all.filter(|i| !taken(*i) && (scale(&self.all[*i].transform) - scale(model)).abs() < 0.02 * scale(model).max(0.01));
        all.map(|i| (self.all[i].transform.w_axis.truncate().distance(at), i)).filter(|d| d.0 < MOVED).min_by(|a, b| a.0.total_cmp(&b.0)).map(|d| d.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(object: usize, at: Vec3, indices: u32) -> Placed {
        Placed { object, transform: Mat4::from_translation(at), indices, min: at - 1.0, max: at + 1.0 }
    }

    #[test]
    fn objects_are_found_by_place_and_mesh() {
        let l = LevelIndex::new([
            placed(0, Vec3::ZERO, 30),
            placed(1, Vec3::ZERO, 90),
            placed(2, Vec3::new(1000.0, 4.0, -3.999), 300),
            placed(3, Vec3::new(1010.0, 4.0, -4.0), 300),
        ]);
        assert_eq!(l.at(&Mat4::IDENTITY, 90), Some(1));
        assert_eq!(l.at(&Mat4::IDENTITY, 31), None, "any of the two at the origin");
        assert_eq!(l.at(&Mat4::from_translation(Vec3::new(1000.001, 4.0, -4.001)), 300), Some(2));
        assert_eq!(l.at(&Mat4::from_translation(Vec3::new(1000.0, 4.0, -4.0)), 120), Some(2), "a simpler mesh");
        assert_eq!(l.at(&Mat4::from_translation(Vec3::new(1000.2, 4.0, -4.0)), 300), None);
        let turned = Mat4::from_translation(Vec3::new(1000.0, 4.0, -4.0)) * Mat4::from_rotation_y(0.1);
        assert_eq!(l.at(&turned, 300), None);
        assert_eq!(l.moved(&turned, 300, &|i| i == 3), Some(2));
        assert_eq!(l.moved(&turned, 300, &|i| i == 2), Some(3));
        assert_eq!(l.moved(&(turned * Mat4::from_scale(Vec3::splat(2.0))), 300, &|_| false), None);
        assert_eq!(l.moved(&turned, 30, &|_| false), None, "too small to tell");
    }

    #[test]
    fn baked_geometry_is_found_by_its_box() {
        let l = LevelIndex::new([placed(0, Vec3::new(50.0, 0.0, 0.0), 300)]);
        let at = |x: f32, r: f32| (Vec3::new(50.0 + x, 0.0, 0.0) - r, Vec3::new(50.0 + x, 0.0, 0.0) + r);
        let (a, b) = at(0.0, 1.0);
        assert_eq!(l.filling(a, b, 12), Some(0));
        let (a, b) = at(0.0, 0.7);
        assert_eq!((l.filling(a, b, 300), l.filling(a, b, 12)), (Some(0), None), "a turned mesh is smaller than its box");
        let (a, b) = at(0.5, 1.0);
        assert_eq!(l.filling(a, b, 300), None);
    }
}
