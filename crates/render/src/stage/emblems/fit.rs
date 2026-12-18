//! The small maths under the emblems: a low-order curve through a few points, and the highest the
//! cloth reaches over a convex outline.
use super::*;

/// A curve of at most the second order in a parameter, through a few points of a stripe.
#[derive(Clone, Copy, Debug)]
pub(super) struct Poly {
    /// The parameter the curve is centred on, which keeps the sums small.
    mid: f32,
    c: [Vec3; 3],
}

impl Poly {
    /// The curve of at most `order` that is the least squares fit to `values` at `params`; a fit
    /// through fewer points than it needs is of a lower order, through one is that point.
    pub(super) fn fit(params: &[f32], values: &[Vec3], order: usize) -> Self {
        let n = params.len().min(values.len());
        if n == 0 {
            return Self { mid: 0.0, c: [Vec3::ZERO; 3] };
        }
        let mid = params[..n].iter().sum::<f32>() / n as f32;
        let mean = values[..n].iter().sum::<Vec3>() / n as f32;
        let order = order.min(2).min(n - 1);
        // The normal equations of the basis 1, t, t squared; the rows of the orders that are not
        // fitted are left as the identity so that they come out zero.
        let (mut a, mut b) = ([[0.0f32; 3]; 3], [Vec3::ZERO; 3]);
        for k in 0..n {
            let t = params[k] - mid;
            let basis = [1.0, t, t * t];
            for i in 0..=order {
                for j in 0..=order {
                    a[i][j] += basis[i] * basis[j];
                }
                b[i] += values[k] * basis[i];
            }
        }
        for i in order + 1..3 {
            a[i][i] = 1.0;
        }
        let a = Mat3::from_cols_array_2d(&a);
        if a.determinant().abs() < 1e-9 {
            return Self { mid, c: [mean, Vec3::ZERO, Vec3::ZERO] };
        }
        let inverse = a.inverse();
        // `a` is symmetric, so it does not matter which way it was filled.
        let mut c = [Vec3::ZERO; 3];
        for axis in 0..3 {
            let rhs = Vec3::new(b[0][axis], b[1][axis], b[2][axis]);
            let solved = inverse * rhs;
            for (i, ci) in c.iter_mut().enumerate() {
                ci[axis] = solved[i];
            }
        }
        Self { mid, c }
    }

    /// The curve at `t`.
    pub(super) fn at(&self, t: f32) -> Vec3 {
        let t = t - self.mid;
        self.c[0] + self.c[1] * t + self.c[2] * (t * t)
    }

    /// Which way the curve goes at `t`, for a step of one in the parameter.
    pub(super) fn slope(&self, t: f32) -> Vec3 {
        self.c[1] + self.c[2] * (2.0 * (t - self.mid))
    }
}

/// One side of a convex outline: a point is inside when `normal` dotted with it is at most `reach`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Edge {
    normal: Vec2,
    reach: f32,
}

/// The sides of the convex hull of `points`, each moved out by `margin`.
pub(super) fn hull_edges(points: &[Vec2], margin: f32) -> Vec<Edge> {
    let mut sorted: Vec<Vec2> = points.iter().copied().filter(|p| p.is_finite()).collect();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    sorted.dedup();
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    // Andrew's monotone chain, counter-clockwise.
    let mut hull: Vec<Vec2> = Vec::new();
    if sorted.len() >= 3 {
        let backwards: Vec<Vec2> = sorted.iter().rev().copied().collect();
        for chain in [&sorted, &backwards] {
            let start = hull.len();
            for &p in chain {
                while hull.len() >= start + 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
                    hull.pop();
                }
                hull.push(p);
            }
            hull.pop();
        }
    }
    if hull.len() < 3 {
        // A line or a point: the box round it.
        let (lo, hi) = sorted.iter().fold((Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)), |(l, h), p| (l.min(*p), h.max(*p)));
        if !lo.is_finite() || !hi.is_finite() {
            return Vec::new();
        }
        hull = vec![lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
    }
    (0..hull.len())
        .filter_map(|i| {
            let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
            let side = b - a;
            let normal = Vec2::new(side.y, -side.x).normalize_or_zero();
            (normal != Vec2::ZERO).then(|| Edge { normal, reach: normal.dot(a) + margin })
        })
        .collect()
}

/// The highest `z` of the triangle (corners in x, y, z) over the outline, or `None` when none of
/// it is inside. The height is linear on the triangle, so it is highest at a corner of what is left
/// after the triangle is cut to the outline. `a` and `b` are working space.
pub(super) fn tallest_over(tri: [Vec3; 3], edges: &[Edge], a: &mut Vec<Vec3>, b: &mut Vec<Vec3>) -> Option<f32> {
    a.clear();
    a.extend(tri);
    for e in edges {
        b.clear();
        for i in 0..a.len() {
            let (p, q) = (a[i], a[(i + 1) % a.len()]);
            let (dp, dq) = (e.normal.dot(p.truncate()) - e.reach, e.normal.dot(q.truncate()) - e.reach);
            if dp <= 0.0 {
                b.push(p);
            }
            if (dp < 0.0 && dq > 0.0) || (dp > 0.0 && dq < 0.0) {
                b.push(p + (q - p) * (dp / (dp - dq)));
            }
        }
        std::mem::swap(a, b);
        if a.is_empty() {
            return None;
        }
    }
    a.iter().map(|p| p.z).reduce(f32::max)
}
