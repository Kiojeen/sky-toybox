//! Where a kid can stand, and how placements sit in the scene.
use super::*;

impl AvatarRenderState {
    /// With "Map Matched" lighting and a level loaded: the level's light at the camera target.
    pub(super) fn level_atmosphere(&self, lighting: LightingPreset, camera: &OrbitCamera) -> Option<MapAtmosphere> {
        (lighting == LightingPreset::AutoFromMap).then(|| self.level.atmosphere(camera.target)).flatten()
    }

    pub fn map_layer_world_bounds(&self) -> Vec<(usize, Vec3, Vec3)> {
        self.map_parts
            .iter()
            .filter_map(|mp| mp.custom_layer_idx.map(|idx| (idx, mp.world_bbox.0, mp.world_bbox.1)))
            .collect()
    }

    /// Downward vertical raycast against all visible loaded map/stage meshes at `(x, z)`
    /// starting below `max_y`, returning the highest walkable surface `y`.
    pub fn map_floor_height_at(&self, x: f32, z: f32, max_y: f32) -> Option<f32> {
        self.map_floor_height_without(x, z, max_y, &[])
    }

    /// [`Self::map_floor_height_at`] as if the scene's layers in `skip` were not there.
    pub fn map_floor_height_without(&self, x: f32, z: f32, max_y: f32, skip: &[usize]) -> Option<f32> {
        let mut best_y: Option<f32> = None;
        for mp in &self.map_parts {
            if mp.blended || mp.custom_layer_idx.is_some_and(|i| skip.contains(&i)) {
                continue;
            }
            let (bmin, bmax) = mp.world_bbox;
            if x < bmin.x - 0.1
                || x > bmax.x + 0.1
                || z < bmin.z - 0.1
                || z > bmax.z + 0.1
                || bmin.y > max_y
            {
                continue;
            }
            if let Some(best) = best_y
                && bmax.y <= best {
                    continue;
                }
            if let Some(grid) = &mp.floor_grid {
                for t in grid.candidates(x, z) {
                    if let Some(hy) = floor_hit(t, x, z)
                        && hy <= max_y
                        && best_y.is_none_or(|b| hy > b)
                    {
                        best_y = Some(hy);
                    }
                }
                continue;
            }
            let pos = &mp.mesh.positions;
            for tri in mp.mesh.indices.as_chunks::<3>().0 {
                let t = [
                    mp.world_model.transform_point3(pos[tri[0] as usize]),
                    mp.world_model.transform_point3(pos[tri[1] as usize]),
                    mp.world_model.transform_point3(pos[tri[2] as usize]),
                ];
                if let Some(hy) = floor_hit(&t, x, z)
                    && hy <= max_y
                    && best_y.is_none_or(|b| hy > b)
                {
                    best_y = Some(hy);
                }
            }
        }
        best_y
    }

}
/// Height of world triangle `t` above `(x, z)`, if the point is inside it and the triangle is
/// walkable (no steeper than about 70 degrees).
pub(super) fn floor_hit(t: &[Vec3; 3], x: f32, z: f32) -> Option<f32> {
    let [p0, p1, p2] = *t;
    if x < p0.x.min(p1.x).min(p2.x) || x > p0.x.max(p1.x).max(p2.x) {
        return None;
    }
    if z < p0.z.min(p1.z).min(p2.z) || z > p0.z.max(p1.z).max(p2.z) {
        return None;
    }
    let denom = (p1.z - p2.z) * (p0.x - p2.x) + (p2.x - p1.x) * (p0.z - p2.z);
    if denom.abs() < 1e-6 {
        return None;
    }
    let w0 = ((p1.z - p2.z) * (x - p2.x) + (p2.x - p1.x) * (z - p2.z)) / denom;
    let w1 = ((p2.z - p0.z) * (x - p2.x) + (p0.x - p2.x) * (z - p2.z)) / denom;
    let w2 = 1.0 - w0 - w1;
    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
        return None;
    }
    // Skip near-vertical walls.
    let n = (p1 - p0).cross(p2 - p0);
    if n.y.abs() < n.length() * 0.35 {
        return None;
    }
    Some(w0 * p0.y + w1 * p1.y + w2 * p2.y)
}

/// World-space triangles of a large map part bucketed by XZ cell, so floor queries (every
/// frame while walking) don't scan a whole level's terrain.
pub(super) struct FloorGrid {
    pub(super) min: Vec2,
    pub(super) inv_cell: f32,
    pub(super) nx: usize,
    pub(super) nz: usize,
    /// Cell `c`'s triangles are `cell_tris[cell_start[c]..cell_start[c + 1]]`.
    pub(super) cell_start: Vec<u32>,
    pub(super) cell_tris: Vec<u32>,
    pub(super) tris: Vec<[Vec3; 3]>,
}

impl FloorGrid {
    /// Parts with fewer triangles are scanned directly.
    const MIN_TRIANGLES: usize = 4096;

    pub(super) fn build(mesh: &GameMesh, model: Mat4) -> Option<Self> {
        if mesh.indices.len() / 3 < Self::MIN_TRIANGLES {
            return None;
        }
        let pos = &mesh.positions;
        let tris: Vec<[Vec3; 3]> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|tri| tri.iter().all(|&i| (i as usize) < pos.len()))
            .map(|tri| tri.map(|i| model.transform_point3(pos[i as usize])))
            .filter(|t| {
                let n = (t[1] - t[0]).cross(t[2] - t[0]);
                n.y.abs() >= n.length() * 0.35 && n.y.abs() > 1e-9
            })
            .collect();
        if tris.is_empty() {
            return None;
        }
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for t in &tris {
            for p in t {
                lo = lo.min(Vec2::new(p.x, p.z));
                hi = hi.max(Vec2::new(p.x, p.z));
            }
        }
        let size = (hi - lo).max(Vec2::splat(1.0));
        // About four triangles per cell, cells no smaller than 2 units, at most 512 a side.
        let cell = (size.x * size.y / (tris.len() as f32 / 4.0)).sqrt().max(2.0);
        let nx = ((size.x / cell).ceil() as usize).clamp(1, 512);
        let nz = ((size.y / cell).ceil() as usize).clamp(1, 512);
        let inv_cell = (nx as f32 / size.x).min(nz as f32 / size.y);
        let range = |t: &[Vec3; 3]| {
            let cx = |v: f32| (((v - lo.x) * inv_cell) as usize).min(nx - 1);
            let cz = |v: f32| (((v - lo.y) * inv_cell) as usize).min(nz - 1);
            let (x0, x1) = (t[0].x.min(t[1].x).min(t[2].x), t[0].x.max(t[1].x).max(t[2].x));
            let (z0, z1) = (t[0].z.min(t[1].z).min(t[2].z), t[0].z.max(t[1].z).max(t[2].z));
            (cx(x0)..=cx(x1), cz(z0)..=cz(z1))
        };
        let mut counts = vec![0u32; nx * nz + 1];
        for t in &tris {
            let (xs, zs) = range(t);
            for z in zs {
                for x in xs.clone() {
                    counts[z * nx + x] += 1;
                }
            }
        }
        let mut cell_start = Vec::with_capacity(counts.len());
        let mut acc = 0u32;
        for c in &counts {
            cell_start.push(acc);
            acc += c;
        }
        let mut fill = cell_start.clone();
        let mut cell_tris = vec![0u32; acc as usize];
        for (ti, t) in tris.iter().enumerate() {
            let (xs, zs) = range(t);
            for z in zs {
                for x in xs.clone() {
                    let c = z * nx + x;
                    cell_tris[fill[c] as usize] = ti as u32;
                    fill[c] += 1;
                }
            }
        }
        Some(Self { min: lo, inv_cell, nx, nz, cell_start, cell_tris, tris })
    }

    /// Triangles whose bounds may cover `(x, z)`.
    pub(super) fn candidates(&self, x: f32, z: f32) -> impl Iterator<Item = &[Vec3; 3]> {
        let fx = (x - self.min.x) * self.inv_cell;
        let fz = (z - self.min.y) * self.inv_cell;
        let cell = (fx >= 0.0 && fz >= 0.0 && fx <= self.nx as f32 && fz <= self.nz as f32)
            .then(|| (fz as usize).min(self.nz - 1) * self.nx + (fx as usize).min(self.nx - 1));
        let range = cell.map_or(0..0, |c| self.cell_start[c] as usize..self.cell_start[c + 1] as usize);
        self.cell_tris[range].iter().map(|&i| &self.tris[i as usize])
    }
}

/// Geometry/material identity of a placement: everything except its transform and outliner metadata.
/// Two placements with the same key share the same GPU buffers and bind group contents.
pub(super) fn map_geometry_key(p: &MapMeshPlacement) -> MapMeshPlacement {
    MapMeshPlacement {
        offset: [0.0; 3],
        scale: 1.0,
        rot_x_deg: 0.0,
        rot_y_deg: 0.0,
        rot_z_deg: 0.0,
        target_height: None,
        world_matrix: None,
        label: None,
        group_id: None,
        surface: None,
        item: None,
        locked: false,
        ..p.clone()
    }
}

/// World matrix of a stage placement.
/// The model of a placement with a `world_matrix` (level pieces): that matrix, moved,
/// turned and scaled by the user's edits.
pub(crate) fn world_matrix_model(placement: &MapMeshPlacement) -> Option<Mat4> {
    let wm = placement.world_matrix?;
    let raw_mat = Mat4::from_cols_array(&wm);
    let base_off = Vec3::new(wm[12], wm[13], wm[14]);
    let delta_off = Vec3::from(placement.offset) - base_off;
    let user_rot = Quat::from_euler(
        EulerRot::YXZ,
        placement.rot_y_deg.to_radians(),
        placement.rot_x_deg.to_radians(),
        placement.rot_z_deg.to_radians(),
    );
    Some(
        Mat4::from_translation(base_off + delta_off)
            * Mat4::from_quat(user_rot)
            * Mat4::from_scale(Vec3::splat(placement.scale))
            * Mat4::from_translation(-base_off)
            * raw_mat,
    )
}

pub(super) fn map_placement_model(mesh: &GameMesh, placement: &MapMeshPlacement) -> Mat4 {
    if let Some(model) = world_matrix_model(placement) {
        model
    } else {
        let extent = mesh.bbox_max - mesh.bbox_min;
        let height = extent.y.abs().max(extent.x.abs().max(extent.z.abs())).max(0.5);
        let fit_scale = placement
            .target_height
            .map(|target| (target / height).clamp(0.05, 8.0))
            .unwrap_or(1.0)
            * placement.scale;

        let center_xz = Vec3::new(
            (mesh.bbox_min.x + mesh.bbox_max.x) * 0.5,
            mesh.bbox_min.y,
            (mesh.bbox_min.z + mesh.bbox_max.z) * 0.5,
        );
        let rot = Quat::from_euler(
            EulerRot::YXZ,
            placement.rot_y_deg.to_radians(),
            placement.rot_x_deg.to_radians(),
            placement.rot_z_deg.to_radians(),
        );
        Mat4::from_translation(Vec3::from(placement.offset))
            * Mat4::from_quat(rot)
            * Mat4::from_scale(Vec3::splat(fit_scale))
            * Mat4::from_translation(-center_xz)
    }
}

/// World-space AABB of a mesh's local bounds under `model`.
/// The kids stand on the pedestal at the origin (radius 6.7). Built-in set pieces keep at
/// least this horizontal distance from it so statues and trees never cut through a kid.
pub(super) const STAGE_CLEAR_RADIUS: f32 = 9.0;
/// Height band (world units) a kid occupies; geometry outside it (the floor slab under the
/// pedestal, a canopy far overhead) does not count.
pub(super) const STAGE_CLEAR_Y: (f32, f32) = (-0.5, 14.0);

/// `model` moved horizontally, away from the origin, until no vertex of `mesh` in the kid's
/// height band is closer than `STAGE_CLEAR_RADIUS`. Floor pieces are left alone.
pub(super) fn clear_of_stage(mesh: &GameMesh, model: Mat4) -> Mat4 {
    let stride = (mesh.positions.len() / 40_000).max(1);
    let mut shift = Vec3::ZERO;
    for _ in 0..6 {
        let mut nearest = f32::INFINITY;
        let mut sum = Vec2::ZERO;
        let mut count = 0u32;
        for p in mesh.positions.iter().step_by(stride) {
            let w = model.transform_point3(*p) + shift;
            if w.y < STAGE_CLEAR_Y.0 || w.y > STAGE_CLEAR_Y.1 {
                continue;
            }
            let h = Vec2::new(w.x, w.z);
            nearest = nearest.min(h.length());
            sum += h;
            count += 1;
        }
        if count == 0 || nearest >= STAGE_CLEAR_RADIUS - 0.01 {
            break;
        }
        let away = (sum / count as f32).try_normalize().unwrap_or(Vec2::Y);
        let step = STAGE_CLEAR_RADIUS - nearest + 0.25;
        shift += Vec3::new(away.x, 0.0, away.y) * step;
    }
    if shift == Vec3::ZERO {
        model
    } else {
        Mat4::from_translation(shift) * model
    }
}

pub(super) fn world_bbox_of(mesh: &GameMesh, model: Mat4) -> (Vec3, Vec3) {
    let mut w_min = Vec3::splat(f32::INFINITY);
    let mut w_max = Vec3::splat(f32::NEG_INFINITY);
    for cx in [mesh.bbox_min.x, mesh.bbox_max.x] {
        for cy in [mesh.bbox_min.y, mesh.bbox_max.y] {
            for cz in [mesh.bbox_min.z, mesh.bbox_max.z] {
                let wp = model.transform_point3(Vec3::new(cx, cy, cz));
                w_min = w_min.min(wp);
                w_max = w_max.max(wp);
            }
        }
    }
    (w_min, w_max)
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
            let pos = &p.mesh.positions;
            for tri in p.mesh.indices.as_chunks::<3>().0 {
                let [Some(a), Some(b), Some(c)] = tri.map(|i| pos.get(i as usize)) else { continue };
                if let Some(t) = ray_triangle(o, d, *a, *b, *c)
                    && best.is_none_or(|(_, b)| t < b)
                {
                    best = p.custom_layer_idx.map(|i| (i, t));
                }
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
