//! The figure on a sparse grid: which grid points are solid. Only 8³ bricks near a surface exist;
//! everything else is all inside or all outside, which a flood from the outside tells apart. The
//! flood also fills closed voids, where resin would be trapped and no one would ever look.

use glam::{IVec3, Vec3};
use sky_data::game::progress::Progress;

use crate::par;
use crate::shape::{Shape, Union};

pub const SIDE: i32 = 8;
const CELLS: usize = 512;
const NONE: u32 = u32::MAX;

pub struct Brick {
    pub at: IVec3,
    /// Signed distance at each grid point, in mm.
    pub d: Box<[f32; CELLS]>,
    pub solid: Box<[bool; CELLS]>,
    /// Parts and struts close enough to matter here.
    pub parts: Vec<u32>,
    pub struts: Vec<u32>,
}

pub struct Field {
    /// Position of grid point (0, 0, 0).
    pub origin: Vec3,
    pub cell: f32,
    /// Bricks along each axis.
    pub dims: IVec3,
    index: Vec<u32>,
    /// Solid state of places without a brick, set by [`Field::flood`].
    far_solid: Vec<bool>,
    pub bricks: Vec<Brick>,
}

fn local(p: IVec3) -> usize {
    (p.x + SIDE * (p.y + SIDE * p.z)) as usize
}

fn unlocal(i: usize) -> IVec3 {
    let i = i as i32;
    IVec3::new(i % SIDE, i / SIDE % SIDE, i / (SIDE * SIDE))
}

const STEPS: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

/// Piece number of each point of a brick, 0 for air.
pub type Labels = Box<[u32; CELLS]>;

impl Field {
    pub fn build(shape: &Shape, cell: f32, progress: &Progress) -> anyhow::Result<Field> {
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for p in &shape.source.parts {
            let (a, b) = p.bvh.bounds();
            lo = lo.min(a);
            hi = hi.max(b);
        }
        for s in &shape.struts {
            let (a, b) = s.bounds();
            lo = lo.min(a);
            hi = hi.max(b);
        }
        // Room for the thickest growth, hole caps and one empty brick all round.
        let pad = Vec3::splat(shape.band * 2.0 + cell * (SIDE + 2) as f32) + (hi - lo) * 0.03;
        let origin = lo - pad;
        let dims = ((hi + pad - origin) / (cell * SIDE as f32)).ceil().as_ivec3() + 1;
        let total = dims.x as i64 * dims.y as i64 * dims.z as i64;
        anyhow::ensure!(total < 60_000_000, "The figure is too large for this detail");
        let mut field = Field {
            origin,
            cell,
            dims,
            index: vec![NONE; total as usize],
            far_solid: vec![false; total as usize],
            bricks: Vec::new(),
        };

        let mut wanted: Vec<u32> = Vec::new();
        for part in &shape.source.parts {
            for t in 0..part.tris.len() as u32 {
                let [a, b, c] = part.corners(t);
                let g = part.tris[t as usize].iter().map(|&i| part.grow[i as usize]).fold(0.0, f32::max);
                field.want(&mut wanted, a.min(b).min(c), a.max(b).max(c), g + cell * 2.5);
            }
            for (a, b) in &part.holes {
                field.want(&mut wanted, *a, *b, (*b - *a).length() * 0.2 + cell * 2.5);
            }
        }
        field.add_bricks(shape, wanted, progress)?;
        Ok(field)
    }

    /// Marks the bricks overlapping a box.
    fn want(&mut self, list: &mut Vec<u32>, lo: Vec3, hi: Vec3, pad: f32) {
        let side = self.cell * SIDE as f32;
        let a = ((lo - pad - self.origin) / side).floor().as_ivec3().max(IVec3::ZERO);
        let b = ((hi + pad - self.origin) / side).floor().as_ivec3().min(self.dims - 1);
        for z in a.z..=b.z {
            for y in a.y..=b.y {
                for x in a.x..=b.x {
                    let i = self.slot(IVec3::new(x, y, z));
                    if self.index[i] == NONE {
                        // Reserved; the real number follows in `add_bricks`.
                        self.index[i] = NONE - 1;
                        list.push(i as u32);
                    }
                }
            }
        }
    }

    fn slot(&self, b: IVec3) -> usize {
        (b.x + self.dims.x * (b.y + self.dims.y * b.z)) as usize
    }

    fn brick_of_slot(&self, i: usize) -> IVec3 {
        let i = i as i32;
        IVec3::new(i % self.dims.x, i / self.dims.x % self.dims.y, i / (self.dims.x * self.dims.y))
    }

    pub fn point(&self, p: IVec3) -> Vec3 {
        self.origin + p.as_vec3() * self.cell
    }

    fn add_bricks(&mut self, shape: &Shape, mut wanted: Vec<u32>, progress: &Progress) -> anyhow::Result<()> {
        wanted.sort_unstable();
        anyhow::ensure!(self.bricks.len() + wanted.len() < 350_000, "The figure is too complex for this detail; choose a lower one");
        progress.set_stage("Filling the figure", par::steps(wanted.len(), 32));
        let list: Vec<IVec3> = wanted.iter().map(|&i| self.brick_of_slot(i as usize)).collect();
        let made = par::map(list.len(), 32, progress, |i| self.fill(shape, list[i]))?;
        for (slot, brick) in wanted.iter().zip(made) {
            self.index[*slot as usize] = self.bricks.len() as u32;
            self.bricks.push(brick);
        }
        Ok(())
    }

    fn fill(&self, shape: &Shape, at: IVec3) -> Brick {
        let lo = self.point(at * SIDE);
        let hi = self.point(at * SIDE + SIDE - 1);
        let (parts, struts) = shape.near(lo, hi);
        let mut all: Vec<Union> = (0..CELLS).map(|_| Union::new(shape.band, shape.blend)).collect();
        for &part in &parts {
            let closed = shape.source.parts[part as usize].holes.is_empty();
            // Inside or outside carries over between grid points when no surface lies between
            // them, which spares most winding numbers.
            let mut clear = [0.0f32; CELLS];
            let mut within = [false; CELLS];
            for i in 0..CELLS {
                let l = unlocal(i);
                let mut known = None;
                if closed {
                    for (step, back) in [(l.x, 1), (l.y, SIDE), (l.z, SIDE * SIDE)] {
                        if step > 0 && clear[i - back as usize] > self.cell * 1.01 {
                            known = Some(within[i - back as usize]);
                        }
                    }
                }
                let (v, inside) = shape.part_value(part, self.point(at * SIDE + l), known);
                within[i] = inside;
                // The touched point is nearest once the growth is taken off; another one with
                // less growth may be nearer, but by no more than that growth.
                clear[i] = match &v.touch {
                    Some(_) if !inside => v.d,
                    Some(t) => 2.0 * shape.source.place(t).distance(self.point(at * SIDE + l)) + v.d,
                    None => 0.0,
                };
                // Nothing within the band: the surface is at least that far, less the growth.
                if v.touch.is_none() {
                    clear[i] = self.cell * 2.0;
                }
                all[i].add(v);
            }
        }
        let mut d = Box::new([0.0f32; CELLS]);
        for (i, mut u) in all.into_iter().enumerate() {
            shape.add_struts(&mut u, self.point(at * SIDE + unlocal(i)), &struts);
            d[i] = u.finish().d;
        }
        Brick { at, d, solid: Box::new([false; CELLS]), parts, struts }
    }

    /// Adds struts to an existing field and brings the bricks around them up to date.
    pub fn add_struts(&mut self, shape: &Shape, first: usize, progress: &Progress) -> anyhow::Result<()> {
        let mut wanted = Vec::new();
        for s in &shape.struts[first..] {
            let (lo, hi) = s.bounds();
            self.want(&mut wanted, lo, hi, self.cell * 2.5);
        }
        let pad = self.cell * 2.5 + shape.band;
        for b in &mut self.bricks {
            let lo = self.origin + (b.at * SIDE).as_vec3() * self.cell;
            let hi = lo + self.cell * (SIDE - 1) as f32;
            for (i, s) in shape.struts.iter().enumerate().skip(first) {
                let (a, z) = s.bounds();
                if !((a - pad).cmple(hi).all() && (z + pad).cmpge(lo).all()) {
                    continue;
                }
                b.struts.push(i as u32);
                for k in 0..CELLS {
                    let mut u = Union::new(b.d[k], 0.0);
                    shape.add_struts(&mut u, lo + unlocal(k).as_vec3() * self.cell, &[i as u32]);
                    b.d[k] = u.finish().d;
                }
            }
        }
        self.add_bricks(shape, wanted, progress)
    }

    /// Solid state of any grid point.
    pub fn solid(&self, p: IVec3) -> bool {
        let b = p.div_euclid(IVec3::splat(SIDE));
        if b.cmplt(IVec3::ZERO).any() || b.cmpge(self.dims).any() {
            return false;
        }
        let slot = self.slot(b);
        match self.index[slot] {
            NONE => self.far_solid[slot],
            i => self.bricks[i as usize].solid[local(p - b * SIDE)],
        }
    }

    pub fn distance(&self, p: IVec3) -> Option<f32> {
        let (i, l) = self.locate(p)?;
        Some(self.bricks[i as usize].d[l])
    }

    fn locate(&self, p: IVec3) -> Option<(u32, usize)> {
        let b = p.div_euclid(IVec3::splat(SIDE));
        if b.cmplt(IVec3::ZERO).any() || b.cmpge(self.dims).any() {
            return None;
        }
        match self.index[self.slot(b)] {
            NONE => None,
            i => Some((i, local(p - b * SIDE))),
        }
    }

    /// Everything a flood from the edge of the grid cannot reach becomes solid. With `keep` the
    /// walls are the current solid points, otherwise the signs of the distances.
    pub fn flood(&mut self, keep: bool) {
        if !keep {
            for b in &mut self.bricks {
                for k in 0..CELLS {
                    b.solid[k] = b.d[k] < 0.0;
                }
            }
        }
        // `true` until the flood arrives.
        let mut dry: Vec<Box<[bool; CELLS]>> = self.bricks.iter().map(|_| Box::new([true; CELLS])).collect();
        self.far_solid.fill(true);
        let mut far: Vec<u32> = Vec::new();
        let mut near: Vec<(u32, u16)> = Vec::new();
        for slot in 0..self.index.len() {
            let b = self.brick_of_slot(slot);
            let edge = b.cmpeq(IVec3::ZERO).any() || b.cmpeq(self.dims - 1).any();
            if edge && self.index[slot] == NONE {
                self.far_solid[slot] = false;
                far.push(slot as u32);
            }
        }
        loop {
            if let Some((bi, k)) = near.pop() {
                let at = self.bricks[bi as usize].at;
                let l = unlocal(k as usize);
                for step in STEPS {
                    let n = l + step;
                    if n.cmpge(IVec3::ZERO).all() && n.cmplt(IVec3::splat(SIDE)).all() {
                        let i = local(n);
                        if dry[bi as usize][i] && !self.bricks[bi as usize].solid[i] {
                            dry[bi as usize][i] = false;
                            near.push((bi, i as u16));
                        }
                        continue;
                    }
                    let b = at + step;
                    if b.cmplt(IVec3::ZERO).any() || b.cmpge(self.dims).any() {
                        continue;
                    }
                    let slot = self.slot(b);
                    match self.index[slot] {
                        NONE => {
                            if self.far_solid[slot] {
                                self.far_solid[slot] = false;
                                far.push(slot as u32);
                            }
                        }
                        other => {
                            let i = local(n.rem_euclid(IVec3::splat(SIDE)));
                            if dry[other as usize][i] && !self.bricks[other as usize].solid[i] {
                                dry[other as usize][i] = false;
                                near.push((other, i as u16));
                            }
                        }
                    }
                }
            } else if let Some(slot) = far.pop() {
                let b = self.brick_of_slot(slot as usize);
                for step in STEPS {
                    let n = b + step;
                    if n.cmplt(IVec3::ZERO).any() || n.cmpge(self.dims).any() {
                        continue;
                    }
                    let slot = self.slot(n);
                    match self.index[slot] {
                        NONE => {
                            if self.far_solid[slot] {
                                self.far_solid[slot] = false;
                                far.push(slot as u32);
                            }
                        }
                        other => {
                            // The whole touching face is next to open air.
                            for u in 0..SIDE {
                                for v in 0..SIDE {
                                    let l = if step.x != 0 {
                                        IVec3::new(if step.x > 0 { 0 } else { SIDE - 1 }, u, v)
                                    } else if step.y != 0 {
                                        IVec3::new(u, if step.y > 0 { 0 } else { SIDE - 1 }, v)
                                    } else {
                                        IVec3::new(u, v, if step.z > 0 { 0 } else { SIDE - 1 })
                                    };
                                    let i = local(l);
                                    if dry[other as usize][i] && !self.bricks[other as usize].solid[i] {
                                        dry[other as usize][i] = false;
                                        near.push((other, i as u16));
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                break;
            }
        }
        for (b, dry) in self.bricks.iter_mut().zip(dry) {
            b.solid = dry;
        }
    }

    /// Adds bricks wherever the solid meets open air outside the existing ones (the caps over
    /// holes can bulge further than expected). Returns how many were needed.
    pub fn close_borders(&mut self, shape: &Shape, progress: &Progress) -> anyhow::Result<usize> {
        let mut wanted = Vec::new();
        for bi in 0..self.bricks.len() {
            let at = self.bricks[bi].at;
            for n in 0..27 {
                let step = IVec3::new(n % 3 - 1, n / 3 % 3 - 1, n / 9 - 1);
                let b = at + step;
                if step == IVec3::ZERO || b.cmplt(IVec3::ZERO).any() || b.cmpge(self.dims).any() {
                    continue;
                }
                let slot = self.slot(b);
                if self.index[slot] != NONE {
                    continue;
                }
                let far = self.far_solid[slot];
                let range = |s: i32| if s > 0 { SIDE - 1..SIDE } else if s < 0 { 0..1 } else { 0..SIDE };
                let solid = &self.bricks[bi].solid;
                let differs = range(step.z).any(|z| {
                    range(step.y).any(|y| range(step.x).any(|x| solid[local(IVec3::new(x, y, z))] != far))
                });
                if differs {
                    self.index[slot] = NONE - 1;
                    wanted.push(slot as u32);
                }
            }
        }
        let n = wanted.len();
        if n > 0 {
            self.add_bricks(shape, wanted, progress)?;
        }
        Ok(n)
    }

    /// Fills grid points until no two solid or empty cells touch only along an edge or at a
    /// corner. The boundary of such a set is always a clean two-sided surface ("well-composed"
    /// sets, Latecki 1997), so whatever is extracted from it is manifold. Returns how many points
    /// were filled.
    pub fn untangle(&mut self) -> usize {
        let mut queue: Vec<IVec3> = Vec::new();
        for b in &self.bricks {
            let first = b.solid[0];
            let mixed = b.solid.iter().any(|s| *s != first);
            for k in 0..CELLS {
                let l = unlocal(k);
                // Inside a uniform brick only blocks reaching into a neighbour can matter.
                if mixed || l.cmpeq(IVec3::splat(SIDE - 1)).any() {
                    queue.push(b.at * SIDE + l);
                }
            }
        }
        let mut filled = 0;
        while let Some(p) = queue.pop() {
            let mut s = [false; 8];
            for (i, v) in s.iter_mut().enumerate() {
                *v = self.solid(p + corner(i));
            }
            let count = s.iter().filter(|v| **v).count();
            if count == 0 || count == 8 {
                continue;
            }
            let Some(candidates) = tangle(&s) else {
                continue;
            };
            let best = candidates
                .into_iter()
                .filter(|&i| !s[i])
                .map(|i| p + corner(i))
                .min_by(|a, b| {
                    let d = |q: &IVec3| self.distance(*q).unwrap_or(f32::MAX);
                    d(a).total_cmp(&d(b))
                });
            let Some(q) = best else { continue };
            let Some((bi, l)) = self.locate(q) else { continue };
            self.bricks[bi as usize].solid[l] = true;
            filled += 1;
            for i in 0..8 {
                queue.push(q - corner(i));
            }
        }
        filled
    }

    /// Fills slits too thin for the grid to show as more than a row of pinholes: every empty
    /// point that is not part of an empty 2×2×2 block.
    pub fn close_slits(&mut self, progress: &Progress) -> anyhow::Result<()> {
        let field = &*self;
        let filled = par::map(field.bricks.len(), 64, progress, |bi| {
            let b = &field.bricks[bi];
            let mut out: Vec<u16> = Vec::new();
            if b.solid.iter().all(|s| *s) || !b.solid.iter().any(|s| *s) {
                return out;
            }
            for k in 0..CELLS {
                if b.solid[k] {
                    continue;
                }
                let p = b.at * SIDE + unlocal(k);
                let roomy = (0..8).any(|o| (0..8).all(|i| !field.solid(p - corner(o) + corner(i))));
                if !roomy {
                    out.push(k as u16);
                }
            }
            out
        })?;
        for (b, list) in self.bricks.iter_mut().zip(filled) {
            for k in list {
                b.solid[k as usize] = true;
            }
        }
        Ok(())
    }

    /// Numbers the separate solid pieces. Returns per-brick labels (0 for empty) and, for each
    /// piece from 1 up, its number of grid points and one point of it.
    pub fn pieces(&self) -> (Vec<Labels>, Vec<(usize, IVec3)>) {
        let mut labels: Vec<Box<[u32; CELLS]>> = self.bricks.iter().map(|_| Box::new([0; CELLS])).collect();
        let mut far = vec![0u32; self.index.len()];
        let mut found = Vec::new();
        let mut stack: Vec<IVec3> = Vec::new();
        for bi in 0..self.bricks.len() {
            for k in 0..CELLS {
                if !self.bricks[bi].solid[k] || labels[bi][k] != 0 {
                    continue;
                }
                let name = found.len() as u32 + 1;
                let start = self.bricks[bi].at * SIDE + unlocal(k);
                let mut count = 0usize;
                labels[bi][k] = name;
                stack.push(start);
                while let Some(p) = stack.pop() {
                    let here = self.locate(p);
                    count += if here.is_some() { 1 } else { CELLS };
                    // Without a brick the whole block is one solid lump; step over it at once.
                    let visit = |q: IVec3, labels: &mut Vec<Box<[u32; CELLS]>>, far: &mut Vec<u32>, stack: &mut Vec<IVec3>| {
                        if let Some((b, l)) = self.locate(q) {
                            if self.bricks[b as usize].solid[l] && labels[b as usize][l] == 0 {
                                labels[b as usize][l] = name;
                                stack.push(q);
                            }
                            return;
                        }
                        let b = q.div_euclid(IVec3::splat(SIDE));
                        if b.cmplt(IVec3::ZERO).any() || b.cmpge(self.dims).any() {
                            return;
                        }
                        let slot = self.slot(b);
                        if self.far_solid[slot] && far[slot] == 0 {
                            far[slot] = name;
                            stack.push(b * SIDE);
                        }
                    };
                    if here.is_some() {
                        for step in STEPS {
                            visit(p + step, &mut labels, &mut far, &mut stack);
                        }
                    } else {
                        for step in STEPS {
                            for u in 0..SIDE {
                                for v in 0..SIDE {
                                    let side = |s: i32| if s > 0 { SIDE } else { -1 };
                                    let l = if step.x != 0 {
                                        IVec3::new(side(step.x), u, v)
                                    } else if step.y != 0 {
                                        IVec3::new(u, side(step.y), v)
                                    } else {
                                        IVec3::new(u, v, side(step.z))
                                    };
                                    visit(p + l, &mut labels, &mut far, &mut stack);
                                }
                            }
                        }
                    }
                }
                found.push((count, start));
            }
        }
        (labels, found)
    }

    /// Takes the cavity out of the solid. Bricks are added where it reaches into places that had
    /// none because they were solid all through.
    pub fn carve(&mut self, shape: &Shape, progress: &Progress) -> anyhow::Result<()> {
        let Some(cavity) = &shape.cavity else { return Ok(()) };
        let mut wanted = Vec::new();
        for slot in 0..self.index.len() {
            if self.index[slot] != NONE || !self.far_solid[slot] {
                continue;
            }
            let half = self.cell * SIDE as f32 / 2.0;
            let middle = self.point(self.brick_of_slot(slot) * SIDE) + half;
            if cavity.eval(middle).0 < half * 1.8 + self.cell * 2.0 {
                self.index[slot] = NONE - 1;
                wanted.push(slot as u32);
            }
        }
        let first = self.bricks.len();
        self.add_bricks(shape, wanted, progress)?;
        for b in &mut self.bricks[first..] {
            b.solid.fill(true);
        }
        let (origin, cell) = (self.origin, self.cell);
        for b in &mut self.bricks {
            for k in 0..CELLS {
                let c = cavity.eval(origin + (b.at * SIDE + unlocal(k)).as_vec3() * cell).0;
                b.d[k] = b.d[k].max(-c);
                if c < 0.0 {
                    b.solid[k] = false;
                }
            }
        }
        Ok(())
    }

    /// Empties every grid point of the named pieces.
    pub fn remove(&mut self, labels: &[Labels], gone: &[bool]) {
        for (b, l) in self.bricks.iter_mut().zip(labels) {
            for k in 0..CELLS {
                if l[k] != 0 && gone[l[k] as usize - 1] {
                    b.solid[k] = false;
                    b.d[k] = b.d[k].abs().max(self.cell * 0.1);
                }
            }
        }
    }

    pub fn each_solid(&self, labels: &[Labels], mut f: impl FnMut(u32, Vec3)) {
        for (b, l) in self.bricks.iter().zip(labels) {
            for k in 0..CELLS {
                if l[k] != 0 {
                    f(l[k], self.point(b.at * SIDE + unlocal(k)));
                }
            }
        }
    }

    /// Grid cells (named by their lowest point) with both solid and empty corners, per brick.
    pub fn surface_cells(&self, brick: usize) -> Vec<(IVec3, [bool; 8])> {
        let b = &self.bricks[brick];
        let mut out = Vec::new();
        for k in 0..CELLS {
            let l = unlocal(k);
            let inner = l.cmplt(IVec3::splat(SIDE - 1)).all();
            let s: [bool; 8] = std::array::from_fn(|i| {
                if inner { b.solid[local(l + corner(i))] } else { self.solid(b.at * SIDE + l + corner(i)) }
            });
            if s.iter().any(|v| *v != s[0]) {
                out.push((b.at * SIDE + l, s));
            }
        }
        out
    }

    pub fn brick_at(&self, p: IVec3) -> Option<(u32, usize)> {
        self.locate(p)
    }
}

/// Offset of corner `i` of a grid cell.
pub fn corner(i: usize) -> IVec3 {
    IVec3::new((i & 1) as i32, (i >> 1 & 1) as i32, (i >> 2 & 1) as i32)
}

/// The corners of a 2×2×2 block that form a forbidden diagonal, or `None` for a clean block.
fn tangle(s: &[bool; 8]) -> Option<Vec<usize>> {
    for axis in 0..3 {
        let (u, v) = (1 << ((axis + 1) % 3), 1 << ((axis + 2) % 3));
        for side in [0, 1 << axis] {
            let f = [side, side | u, side | v, side | u | v];
            if s[f[0]] == s[f[3]] && s[f[1]] == s[f[2]] && s[f[0]] != s[f[1]] {
                return Some(f.to_vec());
            }
        }
    }
    let count = s.iter().filter(|v| **v).count();
    if count == 2 || count == 6 {
        let odd = count == 2;
        for i in 0..4 {
            if s[i] == odd && s[7 - i] == odd {
                return Some((0..8).collect());
            }
        }
    }
    None
}
