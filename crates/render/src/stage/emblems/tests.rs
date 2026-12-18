use super::*;
use crate::particles::StarShape;

/// A cape cloth: a flat grid across x and y facing along z, 8 by 8 squares of one unit, carried by
/// two bones that share it out smoothly from the top (bone 0) to the bottom (bone 1).
struct Grid {
    positions: Vec<Vec3>,
    bones: Vec<[u8; 4]>,
    weights: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Grid {
    fn new() -> Self {
        let mut grid = Self { positions: Vec::new(), bones: Vec::new(), weights: Vec::new(), indices: Vec::new() };
        for j in 0..=8 {
            for i in 0..=8 {
                let y = j as f32 - 4.0;
                grid.positions.push(Vec3::new(i as f32 - 4.0, y, 0.0));
                let low = ((4.0 - y) / 8.0).clamp(0.0, 1.0);
                grid.bones.push([0, 1, 0, 0]);
                grid.weights.push([1.0 - low, low, 0.0, 0.0]);
            }
        }
        for j in 0..8u32 {
            for i in 0..8u32 {
                let a = j * 9 + i;
                grid.indices.extend([a, a + 1, a + 9, a + 1, a + 10, a + 9]);
            }
        }
        grid
    }

    /// The same cloth with every vertex pushed out of the plane by up to `amount` in a way that has
    /// no pattern, as on a cape of fur.
    fn lumpy(amount: f32) -> Self {
        let mut grid = Self::new();
        for (v, p) in grid.positions.iter_mut().enumerate() {
            let noise = ((v as f32 * 12.9898).sin() * 43758.547).fract();
            p.z += amount * (noise * 2.0 - 1.0);
        }
        grid
    }

    fn cloth(&self) -> Cloth<'_> {
        Cloth { positions: &self.positions, bones: &self.bones, weights: &self.weights, indices: &self.indices }
    }

    /// The cloth posed by the bones: the vertices as `skin_custom_vertices` makes them.
    fn posed(&self, skin: &[Mat4]) -> Vec<Vec3> {
        (0..self.positions.len())
            .map(|v| {
                Pin { at: self.positions[v], bones: self.bones[v], weights: self.weights[v] }.posed(skin)
            })
            .collect()
    }
}

fn diamond() -> StarShape {
    StarShape { points: vec![[0.0, 0.5], [0.5, 0.0], [0.0, -0.5], [-0.5, 0.0]], indices: vec![0, 1, 2, 0, 2, 3] }
}

fn fx(place: Mat4) -> Vec<OutfitFxKind> {
    vec![OutfitFxKind::CapeStars { places: vec![place], shapes: vec![diamond(), diamond()] }]
}

/// Weights of `a`, `b` and `c` for the point of their triangle that is nearest to `p`.
fn closest_weights(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let den = 1.0 / (va + vb + vc);
    let (v, w) = (vb * den, vc * den);
    [1.0 - v - w, v, w]
}

/// The distance from `p` to the nearest triangle of the cloth, and how far it is out along the
/// side of that triangle that faces back in the bind pose (negative when the point is inside it),
/// among the triangles of the back of the cape.
pub(super) fn gap(p: Vec3, positions: &[Vec3], bind: &[Vec3], indices: &[u32]) -> (f32, f32) {
    indices
        .chunks_exact(3)
        .filter_map(|t| {
            let corner = |v: &[Vec3]| [t[0], t[1], t[2]].map(|i| v[i as usize]);
            let [a, b, c] = corner(positions);
            let [ba, bb, bc] = corner(bind);
            // Only the back of the cape: an emblem is not on a rim or a fold's far side.
            let facing = (bb - ba).cross(bc - ba).normalize_or_zero().z;
            if facing.abs() < BACK_FACING {
                return None;
            }
            let w = closest_weights(p, a, b, c);
            let at = a * w[0] + b * w[1] + c * w[2];
            let n = (b - a).cross(c - a).normalize_or_zero() * facing.signum();
            Some(((p - at).length(), (p - at).dot(n)))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

/// Five emblems one unit apart down the middle of the cloth, as on a cape.
fn stripe() -> Vec<OutfitFxKind> {
    let places = (0..5).map(|k| Mat4::from_translation(Vec3::new(0.0, 2.0 - k as f32, 0.0))).collect();
    vec![OutfitFxKind::CapeStars { places, shapes: vec![diamond(), diamond()] }]
}

/// How far the middles of the frames are off the best line through them, and how much of that is
/// across the cloth (along x here).
fn off_the_line(frames: &[Frame]) -> (f32, f32) {
    let points: Vec<Vec3> = frames.iter().map(|f| f.centre).collect();
    let mean = points.iter().sum::<Vec3>() / points.len() as f32;
    let dir = (points[points.len() - 1] - points[0]).normalize();
    let (mut all, mut across) = (0.0f32, 0.0f32);
    for p in &points {
        let d = *p - mean;
        let off = d - dir * d.dot(dir);
        all = all.max(off.length());
        across = across.max(off.x.abs());
    }
    (all, across)
}

#[test]
fn an_emblem_lies_a_lift_over_the_cloth_it_was_placed_on() {
    let grid = Grid::new();
    let place = Mat4::from_translation(Vec3::new(0.3, 0.2, 0.3));
    let emblems = Emblems::attach(&fx(place), Mat4::IDENTITY, &grid.cloth());
    let (mut v, mut i) = (Vec::new(), Vec::new());
    emblems.append(CapeLevel::default(), &[Mat4::IDENTITY; 2], &Mat4::IDENTITY, &mut v, &mut i);
    assert_eq!(v.len(), 8, "the emblem and its frame");
    assert_eq!(i.len(), 12);
    // The place floated over the cloth; the emblem was brought down to it.
    let on = |k: usize| Vec3::from(v[k].pos);
    assert!(on(0).abs_diff_eq(Vec3::new(0.3, 0.7, LIFT), 1e-4), "{:?}", on(0));
    assert!(on(1).abs_diff_eq(Vec3::new(0.8, 0.2, LIFT), 1e-4));
}

#[test]
fn an_emblem_follows_the_cloth_when_it_moves_and_bends() {
    let grid = Grid::new();
    let place = Mat4::from_translation(Vec3::new(0.3, 0.2, 0.0));
    let emblems = Emblems::attach(&fx(place), Mat4::IDENTITY, &grid.cloth());
    // The cloth below swings out and the whole cape is turned and moved.
    let skin = [Mat4::IDENTITY, Mat4::from_rotation_x(0.9)];
    let posed = grid.posed(&skin);
    let to_world = Mat4::from_translation(Vec3::new(5.0, 2.0, -1.0)) * Mat4::from_rotation_y(1.1);
    let (mut v, mut i) = (Vec::new(), Vec::new());
    emblems.append(CapeLevel::default(), &skin, &to_world, &mut v, &mut i);
    let inverse = to_world.inverse();
    for vertex in &v {
        let local = inverse.transform_point3(Vec3::from(vertex.pos));
        let (distance, out) = gap(local, &posed, &grid.positions, &grid.indices);
        assert!(distance < 0.2 && out > 0.0, "{distance} {out}");
    }
}

#[test]
fn a_cape_with_no_weights_or_no_pose_keeps_its_emblems_where_they_were_put() {
    let grid = Grid::new();
    let (mut v, mut i) = (Vec::new(), Vec::new());
    // No pose yet.
    let emblems = Emblems::attach(&fx(Mat4::IDENTITY), Mat4::IDENTITY, &grid.cloth());
    emblems.append(CapeLevel::default(), &[], &Mat4::IDENTITY, &mut v, &mut i);
    assert_eq!(v.len(), 8);
    assert!(v.iter().all(|p| Vec3::from(p.pos).z.abs() < 0.1));
    // A cape with no skinning.
    let (bones, weights) = (vec![[0; 4]; 81], vec![[0.0; 4]; 81]);
    let cloth = Cloth { positions: &grid.positions, bones: &bones, weights: &weights, indices: &grid.indices };
    v.clear();
    Emblems::attach(&fx(Mat4::IDENTITY), Mat4::IDENTITY, &cloth).append(CapeLevel::default(), &[Mat4::IDENTITY], &Mat4::IDENTITY, &mut v, &mut i);
    assert_eq!(v.len(), 8);
    // A cape with no emblem place is not an error either.
    v.clear();
    Emblems::attach(&[], Mat4::IDENTITY, &grid.cloth()).append(CapeLevel::default(), &[], &Mat4::IDENTITY, &mut v, &mut i);
    assert!(v.is_empty());
    // Nor is one whose cloth is nowhere near them.
    let far = Mat4::from_translation(Vec3::new(40.0, 40.0, 40.0));
    Emblems::attach(&fx(far), Mat4::IDENTITY, &grid.cloth()).append(CapeLevel::default(), &[Mat4::IDENTITY; 2], &Mat4::IDENTITY, &mut v, &mut i);
    assert!(v.iter().all(|p| Vec3::from(p.pos).is_finite()));
}

#[test]
fn the_stripe_stays_straight_on_a_rough_cloth_at_rest_and_turned() {
    let grid = Grid::lumpy(0.08);
    let emblems = Emblems::attach(&stripe(), Mat4::IDENTITY, &grid.cloth());
    let turned = Mat4::from_rotation_y(-1.0) * Mat4::from_translation(Vec3::new(3.0, 1.0, 0.0));
    for (skin, turn) in [(vec![], Mat4::IDENTITY), (vec![Mat4::from_rotation_x(0.6); 2], Mat4::from_rotation_x(0.6)), (vec![turned; 2], turned)] {
        let frames = emblems.frames(&skin);
        assert_eq!(frames.len(), 5);
        // Taken back to where the cloth was, the middles are on a line across the cloth, and the lifts
        // over the lumps only move them out of it.
        let back: Vec<Frame> = frames
            .iter()
            .map(|f| Frame { centre: turn.inverse().transform_point3(f.centre), ..*f })
            .collect();
        let (all, across) = off_the_line(&back);
        assert!(all < 0.3, "{all}");
        assert!(across < 0.01, "{across}");
        // Spaced as they were put, a unit apart, down the stripe.
        for pair in back.windows(2) {
            let step = (pair[0].centre - pair[1].centre).truncate().length();
            assert!((step - 1.0).abs() < 0.05, "{step}");
        }
    }
}

#[test]
fn the_stripe_bends_smoothly_with_the_cloth_and_never_zigzags() {
    let grid = Grid::lumpy(0.08);
    let emblems = Emblems::attach(&stripe(), Mat4::IDENTITY, &grid.cloth());
    // The lower half of the cape swings out sideways and back.
    let skin = [Mat4::IDENTITY, Mat4::from_rotation_y(0.7) * Mat4::from_rotation_x(0.4)];
    let frames = emblems.frames(&skin);
    let c: Vec<Vec3> = frames.iter().map(|f| f.centre).collect();
    // A smooth curve has second differences that change slowly: here that they all have one sign and
    // are small next to the step.
    let second: Vec<Vec3> = (1..4).map(|k| c[k - 1] - c[k] * 2.0 + c[k + 1]).collect();
    for d in &second {
        assert!(d.length() < 0.35, "{d:?}");
    }
    for k in 0..5 {
        // They all face about the same way, and up the stripe.
        assert!(frames[k].normal.dot(frames[2].normal) > 0.8, "{k}");
        assert!(frames[k].up.dot((c[0] - c[4]).normalize()) > 0.9, "{k}");
        // Each frame is a frame.
        let f = frames[k];
        assert!(f.side.dot(f.up).abs() < 1e-4 && f.up.dot(f.normal).abs() < 1e-4 && (f.side.length() - 1.0).abs() < 1e-4);
        assert!(f.side.cross(f.up).dot(f.normal) > 0.99, "right-handed, as drawn");
    }
}

#[test]
fn an_emblem_is_one_rigid_shape_and_is_not_torn_by_the_cloth() {
    let grid = Grid::lumpy(0.12);
    let emblems = Emblems::attach(&stripe(), Mat4::IDENTITY, &grid.cloth());
    let (mut bind, mut i0) = (Vec::new(), Vec::new());
    emblems.append(CapeLevel::default(), &[], &Mat4::IDENTITY, &mut bind, &mut i0);
    let skin = [Mat4::from_rotation_y(0.3), Mat4::from_rotation_y(-0.3) * Mat4::from_rotation_x(0.9)];
    let (mut posed, mut i1) = (Vec::new(), Vec::new());
    emblems.append(CapeLevel::default(), &skin, &Mat4::from_rotation_z(0.4), &mut posed, &mut i1);
    assert_eq!(i0, i1);
    assert_eq!(bind.len(), posed.len());
    for t in i0.chunks_exact(3) {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let at = |v: &[ParticleVertexGpu], k: usize| Vec3::from(v[t[k] as usize].pos);
            let (was, now) = (at(&bind, a).distance(at(&bind, b)), at(&posed, a).distance(at(&posed, b)));
            assert!((was - now).abs() < 1e-3, "{was} {now}");
        }
    }
    // And it is flat: all the points of an emblem are in one plane.
    let frames = emblems.frames(&skin);
    for (k, f) in frames.iter().enumerate() {
        for p in &posed[k * 8..k * 8 + 4] {
            let p = Mat4::from_rotation_z(0.4).inverse().transform_point3(Vec3::from(p.pos));
            assert!((p - f.centre).dot(f.normal).abs() < 1e-3);
        }
    }
}

#[test]
fn an_emblem_clears_every_lump_under_it_flat_and_bent() {
    let grid = Grid::lumpy(0.15);
    let emblems = Emblems::attach(&stripe(), Mat4::IDENTITY, &grid.cloth());
    for skin in [vec![], vec![Mat4::IDENTITY, Mat4::from_rotation_x(0.9)], vec![Mat4::from_rotation_y(0.4), Mat4::from_rotation_y(-0.5) * Mat4::from_rotation_x(0.3)]] {
        let posed = if skin.is_empty() { grid.positions.clone() } else { grid.posed(&skin) };
        let frames = emblems.frames(&skin);
        for f in &frames {
            for p in &posed {
                let d = *p - f.centre;
                let (x, y, h) = (d.dot(f.side), d.dot(f.up), d.dot(f.normal));
                // The cloth under the diamond is below its plane by at least the lift.
                if x.abs() + y.abs() < 0.5 {
                    assert!(h < -LIFT * 0.99, "a lump {h} high at {x}, {y}");
                }
            }
        }
    }
}

#[test]
fn a_curve_through_the_middles_keeps_what_it_is_given() {
    use super::fit::Poly;
    let ts = [0.0, 1.0, 2.0, 3.0, 4.0];
    let exact: Vec<Vec3> = ts.iter().map(|t| Vec3::new(1.0 + 0.5 * t, -2.0 * t + 0.25 * t * t, 3.0)).collect();
    let fit = Poly::fit(&ts, &exact, 2);
    for (t, p) in ts.iter().zip(&exact) {
        assert!(fit.at(*t).abs_diff_eq(*p, 1e-3), "{t}");
    }
    assert!(fit.slope(0.0).abs_diff_eq(Vec3::new(0.5, -2.0, 0.0), 1e-3));
    // A zigzag is smoothed to a line through the middle, and one point is itself.
    let zigzag: Vec<Vec3> = ts.iter().enumerate().map(|(k, t)| Vec3::new(if k % 2 == 0 { 0.1 } else { -0.1 }, *t, 0.0)).collect();
    let line = Poly::fit(&ts, &zigzag, 1);
    assert!(ts.iter().all(|t| line.at(*t).x.abs() < 0.1));
    assert!(Poly::fit(&[2.0], &[Vec3::X], 2).at(7.0).abs_diff_eq(Vec3::X, 1e-6));
    assert_eq!(Poly::fit(&[], &[], 2).at(1.0), Vec3::ZERO);
}

#[test]
fn the_cloth_is_cut_to_the_outline_and_the_highest_corner_wins() {
    use super::fit::{hull_edges, tallest_over};
    let outline = hull_edges(&[Vec2::new(0.0, 0.5), Vec2::new(0.5, 0.0), Vec2::new(0.0, -0.5), Vec2::new(-0.5, 0.0), Vec2::ZERO], 0.0);
    assert_eq!(outline.len(), 4);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    // A big triangle that slopes up across the whole outline: its height at the edge of the diamond
    // is what counts, not the height of its far corners.
    let tri = [Vec3::new(-5.0, -5.0, -5.0), Vec3::new(5.0, -5.0, 5.0), Vec3::new(0.0, 5.0, 0.0)];
    let top = tallest_over(tri, &outline, &mut a, &mut b).expect("it is under the outline");
    assert!(top < 1.0 && top > -0.1, "{top}");
    // One that is not under it at all.
    let away = [Vec3::new(2.0, 2.0, 1.0), Vec3::new(3.0, 2.0, 1.0), Vec3::new(2.0, 3.0, 1.0)];
    assert!(tallest_over(away, &outline, &mut a, &mut b).is_none());
}
