//! Common printers and packing pieces onto a plate.

use glam::{Vec2, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct Bed {
    pub name: &'static str,
    /// Width, depth and height in mm.
    pub size: [f32; 3],
    pub resin: bool,
}

const fn bed(name: &'static str, x: f32, y: f32, z: f32, resin: bool) -> Bed {
    Bed { name, size: [x, y, z], resin }
}

pub const BEDS: [Bed; 16] = [
    bed("Bambu Lab A1 mini", 180.0, 180.0, 180.0, false),
    bed("Bambu Lab A1, P1, X1", 256.0, 256.0, 256.0, false),
    bed("Bambu Lab H2D", 325.0, 320.0, 325.0, false),
    bed("Prusa MINI+", 180.0, 180.0, 180.0, false),
    bed("Prusa MK4S", 250.0, 210.0, 220.0, false),
    bed("Prusa CORE One", 250.0, 220.0, 270.0, false),
    bed("Prusa XL", 360.0, 360.0, 360.0, false),
    bed("Creality Ender-3", 220.0, 220.0, 250.0, false),
    bed("Creality K1", 220.0, 220.0, 250.0, false),
    bed("Creality K1 Max", 300.0, 300.0, 300.0, false),
    bed("Anycubic Kobra 2", 220.0, 220.0, 250.0, false),
    bed("Phrozen Sonic Mini 8K", 165.0, 72.0, 180.0, true),
    bed("Phrozen Sonic Mighty 8K", 218.0, 123.0, 235.0, true),
    bed("Elegoo Mars 4 Ultra", 153.0, 77.0, 165.0, true),
    bed("Elegoo Saturn 3", 218.0, 122.0, 250.0, true),
    bed("Anycubic Photon Mono M5s", 218.0, 123.0, 200.0, true),
];

impl Bed {
    /// Whether one piece fits, turned by a quarter if that helps.
    pub fn holds(&self, size: Vec3) -> bool {
        let [x, y, z] = self.size;
        size.z <= z && ((size.x <= x && size.y <= y) || (size.y <= x && size.x <= y))
    }
}

/// Room between pieces on a plate.
const GAP: f32 = 6.0;

/// Places pieces side by side in rows, the deepest first, centred on the origin. Returns the
/// middle of each piece, or `None` when they do not fit into `width` × `depth`.
pub fn arrange(sizes: &[Vec3], width: f32, depth: f32) -> Option<Vec<Vec2>> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|&a, &b| sizes[b].y.total_cmp(&sizes[a].y));
    let mut out = vec![Vec2::ZERO; sizes.len()];
    let (mut x, mut y, mut row) = (0.0f32, 0.0f32, 0.0f32);
    let mut used = Vec2::ZERO;
    for &i in &order {
        let s = sizes[i];
        if x > 0.0 && x + s.x > width {
            y += row + GAP;
            x = 0.0;
            row = 0.0;
        }
        if s.x > width || y + s.y > depth {
            return None;
        }
        out[i] = Vec2::new(x + s.x / 2.0, y + s.y / 2.0);
        used = used.max(Vec2::new(x + s.x, y + s.y));
        x += s.x + GAP;
        row = row.max(s.y);
    }
    out.iter_mut().for_each(|p| *p -= used / 2.0);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_are_packed_without_overlap() {
        let s = [Vec3::new(60.0, 40.0, 9.0), Vec3::new(60.0, 50.0, 9.0), Vec3::new(30.0, 30.0, 9.0)];
        let p = arrange(&s, 140.0, 140.0).unwrap();
        for i in 0..3 {
            for j in 0..i {
                let gap = (p[i] - p[j]).abs() - (s[i] + s[j]).truncate() / 2.0;
                assert!(gap.max_element() >= GAP - 0.01);
            }
        }
        assert!(arrange(&s, 70.0, 100.0).is_none());
        assert_eq!(arrange(&s[..1], 100.0, 100.0).unwrap()[0], Vec2::ZERO);
    }
}
