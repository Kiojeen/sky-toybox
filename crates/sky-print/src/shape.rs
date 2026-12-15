//! The figure as one continuous function: negative inside the solid, positive outside. It unites
//! every part, thickened where it is too thin, with struts and posts.

use glam::Vec3;

use crate::bvh::{Near, mix3};
use crate::source::Source;

/// Cloth and its lining are at most this far apart (mm).
const LAYERS: f32 = 0.6;

/// A capsule with two radii: struts to loose pieces and the support post.
#[derive(Clone, Copy, Debug)]
pub struct Strut {
    pub a: Vec3,
    pub b: Vec3,
    pub ra: f32,
    pub rb: f32,
}

impl Strut {
    /// Signed distance and its direction.
    pub fn eval(&self, p: Vec3) -> (f32, Vec3) {
        let ab = self.b - self.a;
        let t = ((p - self.a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
        let to = p - (self.a + ab * t);
        (to.length() - (self.ra + (self.rb - self.ra) * t), to.normalize_or(Vec3::Z))
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        let r = Vec3::splat(self.ra.max(self.rb));
        (self.a.min(self.b) - r, self.a.max(self.b) + r)
    }
}

/// The surface that decides a value: which part and where on it.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub part: u32,
    pub tri: u32,
    pub bary: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Value {
    /// Signed distance, valid near the surface.
    pub d: f32,
    /// Direction in which it grows: the outward normal at the surface.
    pub grad: Vec3,
    pub touch: Option<Touch>,
}

pub struct Shape<'a> {
    pub source: &'a Source,
    pub struts: Vec<Strut>,
    /// Width of the rounded crease between parts; 0 for a sharp union.
    pub blend: f32,
    /// Distances beyond this are cut off.
    pub band: f32,
    /// What is hollowed out.
    pub cavity: Option<crate::hollow::Cavity>,
}

impl Shape<'_> {
    /// Parts and struts that can matter inside a box.
    pub fn near(&self, lo: Vec3, hi: Vec3) -> (Vec<u32>, Vec<u32>) {
        let pad = Vec3::splat(self.band);
        let hits = |(a, b): (Vec3, Vec3), extra: f32| {
            (a - pad - extra).cmple(hi).all() && (b + pad + extra).cmpge(lo).all()
        };
        let parts = (0..self.source.parts.len() as u32)
            .filter(|&i| {
                let p = &self.source.parts[i as usize];
                // The cap over a hole bulges a little out of the part's box.
                let bulge = p.holes.iter().map(|h| (h.1 - h.0).length() * 0.2).fold(0.0, f32::max);
                hits(p.bvh.bounds(), bulge)
            })
            .collect();
        let struts = (0..self.struts.len() as u32).filter(|&i| hits(self.struts[i as usize].bounds(), 0.0)).collect();
        (parts, struts)
    }

    /// One part's own signed value; `inside` skips the winding number when the caller knows it.
    pub fn part_value(&self, part: u32, p: Vec3, inside: Option<bool>) -> (Value, bool) {
        let source = &self.source.parts[part as usize];
        let near = source.bvh.nearest(p, self.band);
        let outside = Value { d: self.band, grad: Vec3::ZERO, touch: None };
        if !source.solid {
            let Some(n) = near else {
                return (outside, false);
            };
            return (outward(source, part, p, &n, false), false);
        }
        let closed = source.holes.is_empty();
        let wind = if closed && inside.is_some() { None } else { Some(source.bvh.winding(p)) };
        let within = wind.map(|w| w > 0.5).or(inside).unwrap_or(false);
        let mut v = match &near {
            Some(n) => outward(source, part, p, n, within),
            None if within => Value { d: -self.band, ..outside },
            None => outside,
        };
        // Over a hole there is no surface to measure: the winding number fades from 1 to 0 there,
        // and that slope stands in for the distance.
        if !closed && let Some(w) = wind {
            let slope = (0.5 - w) * 8.0 * self.band;
            if slope.abs() < v.d.abs() {
                let e = self.band * 0.1;
                let g = |d: Vec3| source.bvh.winding(p - d * e) - source.bvh.winding(p + d * e);
                v = Value { d: slope, grad: Vec3::new(g(Vec3::X), g(Vec3::Y), g(Vec3::Z)).normalize_or_zero(), touch: v.touch };
            }
        }
        (v, within)
    }

    pub fn eval(&self, p: Vec3, parts: &[u32], struts: &[u32]) -> Value {
        let mut all = Union::new(self.band, self.blend);
        for &i in parts {
            all.add(self.part_value(i, p, None).0);
        }
        self.add_struts(&mut all, p, struts);
        let v = all.finish();
        if let Some(c) = &self.cavity {
            let inner = c.eval(p);
            if -inner.0 > v.d {
                return Value { d: -inner.0, grad: -inner.1, touch: None };
            }
        }
        v
    }

    pub fn add_struts(&self, all: &mut Union, p: Vec3, struts: &[u32]) {
        for &i in struts {
            let (d, grad) = self.struts[i as usize].eval(p);
            all.add(Value { d: d.min(self.band), grad, touch: None });
        }
    }
}

/// The value next to a triangle, pushed out by the growth there.
fn outward(source: &crate::source::Part, part: u32, p: Vec3, n: &Near, within: bool) -> Value {
    let grow = n.distance - n.value;
    let touch = Some(Touch { part, tri: n.tri, bary: n.bary });
    let face = source.face_normal(n.tri);
    let away = p - n.point;
    if within {
        let grad = if n.distance > 1e-3 { -away / n.distance } else { face };
        // The nearest triangle was chosen for the grown distance; inside, plain depth counts.
        return Value { d: -n.distance - grow, grad, touch };
    }
    let grad = if n.distance > 1e-3 { away / n.distance } else { face };
    Value { d: n.value, grad, touch }
}

/// Running minimum over parts, optionally with a rounded crease (quadratic smooth minimum).
pub struct Union {
    best: Value,
    blend: f32,
}

impl Union {
    pub fn new(band: f32, blend: f32) -> Self {
        Self { best: Value { d: band, grad: Vec3::ZERO, touch: None }, blend }
    }

    pub fn add(&mut self, v: Value) {
        let (lo, hi) = if v.d < self.best.d { (v, self.best) } else { (self.best, v) };
        self.best = lo;
        // Only where both surfaces are close and neither is buried: creases, not overlaps.
        if self.blend > 0.0 && hi.d - lo.d < self.blend && hi.grad != Vec3::ZERO {
            let h = 1.0 - (hi.d - lo.d) / self.blend;
            self.best.d = lo.d - h * h * self.blend * 0.25;
            self.best.grad = lo.grad.lerp(hi.grad, h * 0.5).normalize_or(lo.grad);
        }
    }

    pub fn finish(self) -> Value {
        self.best
    }
}

impl Source {
    /// The nearest painted surface to a point of the finished figure, and its colour. Where cloth
    /// and lining lie on top of each other, the one facing along `normal` counts.
    pub fn color_at(&self, p: Vec3, normal: Vec3, parts: &[u32]) -> Option<[u8; 3]> {
        let nearest = |limit: f32, dir: Vec3| {
            let mut best: Option<(u32, Near)> = None;
            for &i in parts {
                let limit = best.as_ref().map_or(limit, |b| b.1.value);
                if let Some(n) = self.parts[i as usize].bvh.nearest_facing(p, limit, dir) {
                    best = Some((i, n));
                }
            }
            best
        };
        let (mut i, mut n) = nearest(f32::MAX, Vec3::ZERO)?;
        if self.parts[i as usize].face_normal(n.tri).dot(normal) < 0.0
            && let Some(other) = nearest(n.value + LAYERS, normal)
        {
            (i, n) = other;
        }
        let part = &self.parts[i as usize];
        Some(part.color(&self.paints[part.paint as usize], n.tri, n.bary))
    }

    /// Where a touch lies in space.
    pub fn place(&self, t: &Touch) -> Vec3 {
        let part = &self.parts[t.part as usize];
        mix3(t.bary, part.corners(t.tri))
    }
}
