//! What a ray through the scene meets: things under the pointer, walls behind the camera.

use super::*;

/// Triangles of a mesh that follow each other in its list, and boxes over each other in the next
/// level up, that share a box.
const RUN: usize = 16;

/// Boxes around the runs of a mesh's triangles, in levels: the triangles of a mesh that follow each
/// other lie together, so whole runs can be passed over. Made in one go through the list, which is
/// quick enough to wait for a mesh's first ray.
#[derive(Debug, Default)]
pub(super) struct Runs {
    /// The boxes of [`RUN`] triangles first, then those of [`RUN`] of these, up to a single one.
    levels: Vec<Vec<(Vec3, Vec3)>>,
}

impl Runs {
    pub(super) fn of(positions: &[Vec3], indices: &[u32]) -> Self {
        const NOTHING: (Vec3, Vec3) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let join = |a: (Vec3, Vec3), b: (Vec3, Vec3)| (a.0.min(b.0), a.1.max(b.1));
        let first: Vec<_> = indices
            .chunks(RUN * 3)
            .map(|run| run.iter().filter_map(|i| positions.get(*i as usize)).fold(NOTHING, |b, p| join(b, (*p, *p))))
            .collect();
        let mut levels = vec![first];
        while let Some(last) = levels.last().filter(|l| l.len() > 1) {
            let next = last.chunks(RUN).map(|c| c.iter().copied().fold(NOTHING, join)).collect();
            levels.push(next);
        }
        Self { levels }
    }

    /// How far along `o + d * t` the mesh is met first, if that is before `most`.
    fn nearest(&self, (positions, indices): (&[Vec3], &[u32]), o: Vec3, d: Vec3, most: f32) -> Option<f32> {
        let mut best = most;
        self.look(self.levels.len() - 1, 0, (positions, indices), o, d, &mut best);
        (best < most).then_some(best)
    }

    /// Looks through the boxes of `level` from `from` on that share a box one level up.
    fn look(&self, level: usize, from: usize, mesh: (&[Vec3], &[u32]), o: Vec3, d: Vec3, best: &mut f32) {
        let (positions, indices) = mesh;
        let inv = d.recip();
        let boxes = &self.levels[level];
        for (i, (lo, hi)) in boxes.iter().enumerate().skip(from).take(RUN) {
            let (a, b) = ((*lo - o) * inv, (*hi - o) * inv);
            // f32's min and max leave out what is not a number: a ray along the side of a box.
            let (mut enter, mut leave) = (0.0f32, *best);
            for k in 0..3 {
                enter = enter.max(a[k].min(b[k]));
                leave = leave.min(a[k].max(b[k]));
            }
            // A little room for rounding at the edges of flat boxes.
            if enter > leave * 1.0001 + 1e-4 || lo.x > hi.x {
                continue;
            }
            if level > 0 {
                self.look(level - 1, i * RUN, mesh, o, d, best);
                continue;
            }
            let run = i * RUN * 3..((i + 1) * RUN * 3).min(indices.len());
            for tri in indices[run].as_chunks::<3>().0 {
                let [Some(a), Some(b), Some(c)] = tri.map(|i| positions.get(i as usize)) else { continue };
                if let Some(t) = ray_triangle(o, d, *a, *b, *c).filter(|t| *t < *best) {
                    *best = t;
                }
            }
        }
    }
}

impl AvatarRenderState {
    /// The nearest placed thing along a ray: its index in the list given to `sync_map` and the
    /// distance. See-through pieces are passed over, as are the faces of a part the ray starts in.
    pub fn pick(&self, from: Vec3, dir: Vec3) -> Option<(usize, f32)> {
        self.pick_without(from, dir, &[])
    }

    /// [`Self::pick`] through the layers in `skip`.
    pub fn pick_without(&self, from: Vec3, dir: Vec3, skip: &[usize]) -> Option<(usize, f32)> {
        let mut near: Vec<(f32, &GpuMapPart)> = self
            .map_parts
            .iter()
            .filter(|p| p.custom_layer_idx.is_some_and(|i| !skip.contains(&i)) && !p.blended)
            .filter_map(|p| Some((ray_box(from, dir, p.world_bbox.0, p.world_bbox.1)?, p)))
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best: Option<(usize, f32)> = None;
        for (enter, p) in near {
            if best.is_some_and(|(_, t)| enter > t) {
                break;
            }
            let inv = p.world_model.inverse();
            // Not normalised, so that distances stay in world units.
            let (o, d) = (inv.transform_point3(from), inv.transform_vector3(dir));
            let runs = p.runs.get_or_init(|| Runs::of(&p.mesh.positions, &p.mesh.indices));
            if let Some(t) = runs.nearest((&p.mesh.positions, &p.mesh.indices), o, d, best.map_or(f32::INFINITY, |(_, t)| t)) {
                best = p.custom_layer_idx.map(|i| (i, t));
            }
        }
        best
    }
}

/// Distance at which a ray enters a box; 0 from inside.
pub fn ray_box(from: Vec3, dir: Vec3, lo: Vec3, hi: Vec3) -> Option<f32> {
    let inv = dir.recip();
    let (a, b) = ((lo - from) * inv, (hi - from) * inv);
    let enter = a.min(b).max_element().max(0.0);
    (enter <= a.max(b).min_element()).then_some(enter)
}

/// Both sides count.
fn ray_triangle(o: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let (e1, e2) = (b - a, c - a);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = (o - a) / det;
    let u = s.dot(p);
    let q = s.cross(e1);
    let v = d.dot(q);
    let t = e2.dot(q);
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-4).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_find_what_looking_at_every_triangle_finds() {
        let mut seed = 7u32;
        let mut roll = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        for n in [1, 15, 16, 17, 300, 5000] {
            let (mut positions, mut indices) = (Vec::new(), Vec::new());
            for i in 0..n {
                // A bumpy floor in strips, as meshes are, with a few triangles anywhere.
                let base = if i % 97 == 0 { Vec3::new(roll(), roll(), roll()) * 60.0 } else { Vec3::new((i % 60) as f32, 0.0, (i / 60) as f32) };
                for _ in 0..3 {
                    indices.push(positions.len() as u32);
                    positions.push(base + Vec3::new(roll(), roll() * 0.4, roll()) * 1.5);
                }
            }
            let runs = Runs::of(&positions, &indices);
            let mut met = 0;
            for k in 0..400 {
                let from = Vec3::new(roll() * 60.0, roll() * 30.0 - 5.0, roll() * 60.0);
                let dir = if k % 5 == 0 { -Vec3::Y } else { Vec3::new(roll() - 0.5, roll() - 0.8, roll() - 0.5) };
                let each = indices.as_chunks::<3>().0.iter().filter_map(|t| {
                    let [a, b, c] = t.map(|i| positions[i as usize]);
                    ray_triangle(from, dir, a, b, c)
                });
                let want = each.min_by(f32::total_cmp);
                met += usize::from(want.is_some());
                assert_eq!(runs.nearest((&positions, &indices), from, dir, f32::INFINITY), want, "{n} triangles, ray {k}");
            }
            assert!(n < 5000 || met > 30, "{met}");
        }
        assert_eq!(Runs::of(&[], &[]).nearest((&[], &[]), Vec3::ZERO, Vec3::Y, 9.0), None);
    }
}
