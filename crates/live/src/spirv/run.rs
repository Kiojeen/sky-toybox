//! Runs a compiled shader over many vertices at once.

use anyhow::{Result, bail};

use super::compile::{Kind, Program, Step};
use super::module::half;

/// Vertices that run along together.
pub const LANES: usize = 64;

/// Steps a batch may take before it counts as stuck.
const MOST: usize = 1 << 20;

type Lane = [u32; LANES];

pub struct Machine<'p> {
    p: &'p Program,
    regs: Vec<Lane>,
    /// A whole batch, kept while it runs vertex by vertex.
    kept: Vec<Lane>,
}

enum End {
    Done,
    /// The vertices want to go different ways.
    Split,
}

impl<'p> Machine<'p> {
    pub fn new(p: &'p Program) -> Self {
        Self { p, regs: vec![[0; LANES]; p.regs as usize], kept: Vec::new() }
    }

    /// The words of an input for one vertex; `index` is into [`super::Shader::inputs`].
    pub fn set_input(&mut self, index: usize, lane: usize, value: [u32; 4]) {
        let i = &self.p.inputs[index];
        for (r, v) in (i.reg..i.reg + i.words.min(4)).zip(value) {
            self.regs[r as usize][lane] = v;
        }
    }

    /// Numbers of the vertex and the instance, as `gl_VertexIndex` and `gl_InstanceIndex`.
    pub fn set_numbers(&mut self, lane: usize, vertex: u32, instance: u32) {
        for &(b, r) in &self.p.given {
            match b {
                42 | 5 => self.regs[r as usize][lane] = vertex,
                43 | 6 => self.regs[r as usize][lane] = instance,
                _ => {}
            }
        }
    }

    /// Runs the first `lanes` vertices. `blocks` as [`super::Shader::blocks`] lists them; what is
    /// missing from one reads as zero.
    pub fn run(&mut self, lanes: usize, blocks: &[&[u8]]) -> Result<()> {
        let lanes = lanes.min(LANES);
        for &(r, w) in &self.p.preset {
            self.regs[r as usize] = [w; LANES];
        }
        let inputs = || {
            let ports = self.p.inputs.iter().map(|i| (i.reg, i.words));
            ports.chain(self.p.given.iter().map(|g| (g.1, 1))).flat_map(|(r, n)| r..r + n).collect::<Vec<u32>>()
        };
        let inputs = inputs();
        self.kept.clear();
        self.kept.extend(inputs.iter().map(|r| self.regs[*r as usize]));
        if let End::Done = self.go(lanes, blocks)? {
            return Ok(());
        }
        // One by one, with the results gathered beside.
        let results: Vec<u32> = self.results();
        let given = std::mem::take(&mut self.kept);
        let mut gathered = vec![[0u32; LANES]; results.len()];
        for lane in 0..lanes {
            for &(r, w) in &self.p.preset {
                self.regs[r as usize][0] = w;
            }
            for (r, k) in inputs.iter().zip(&given) {
                self.regs[*r as usize][0] = k[lane];
            }
            if let End::Split = self.go(1, blocks)? {
                bail!("one vertex went two ways");
            }
            for (g, r) in gathered.iter_mut().zip(&results) {
                g[lane] = self.regs[*r as usize][0];
            }
        }
        for (g, r) in gathered.iter().zip(&results) {
            self.regs[*r as usize] = *g;
        }
        self.kept = given;
        Ok(())
    }

    /// Every register someone may ask for afterwards.
    fn results(&self) -> Vec<u32> {
        let p = self.p;
        let mut all: Vec<u32> = (p.position..p.position + 4).collect();
        all.extend(p.outputs.iter().flat_map(|o| o.reg..o.reg + o.words));
        all.extend(p.products.iter().flat_map(|(to, v)| (*to..to + 4).chain(*v..v + 4)));
        all
    }

    pub fn position(&self, lane: usize) -> [f32; 4] {
        self.floats(self.p.position, lane)
    }

    pub fn output(&self, index: usize, lane: usize) -> [f32; 4] {
        let o = &self.p.outputs[index];
        std::array::from_fn(|i| if (i as u32) < o.words { f32::from_bits(self.regs[o.reg as usize + i][lane]) } else { 0.0 })
    }

    fn floats(&self, reg: u32, lane: usize) -> [f32; 4] {
        std::array::from_fn(|i| f32::from_bits(self.regs[reg as usize + i][lane]))
    }

    /// The vector that a matrix turned into the position: the place in the world, when the last
    /// matrix is the camera's. Shaders may still change the depth afterwards.
    pub fn before_camera(&self, lane: usize) -> Option<[f32; 4]> {
        let at = self.position(lane);
        let same = |a: f32, b: f32| (a - b).abs() <= 1e-5 * a.abs().max(b.abs()).max(1e-3);
        self.p.products.iter().rev().find_map(|&(to, v)| {
            let got = self.floats(to, lane);
            (same(got[0], at[0]) && same(got[1], at[1]) && same(got[3], at[3])).then(|| self.floats(v, lane))
        })
    }

    fn go(&mut self, lanes: usize, blocks: &[&[u8]]) -> Result<End> {
        let r = &mut self.regs;
        let mut at = 0;
        let (mut all, mut out) = (Vec::with_capacity(16), [0u32; 16]);
        for _ in 0..MOST {
            match &self.p.steps[at] {
                Step::Move(parts) => {
                    for &(to, from) in parts {
                        r[to as usize] = r[from as usize];
                    }
                }
                Step::One(f, to, a, n) => {
                    for i in 0..*n {
                        let a = r[(a + i) as usize];
                        let to = &mut r[(to + i) as usize];
                        for l in 0..lanes {
                            to[l] = f(a[l]);
                        }
                    }
                }
                Step::Two(f, to, a, b, n) => {
                    for i in 0..*n {
                        let (a, b) = (r[(a + i) as usize], r[(b + i) as usize]);
                        let to = &mut r[(to + i) as usize];
                        for l in 0..lanes {
                            to[l] = f(a[l], b[l]);
                        }
                    }
                }
                Step::Three(f, to, from, n) => {
                    for i in 0..*n {
                        let [a, b, c] = from.map(|x| r[(x + i) as usize]);
                        let to = &mut r[(to + i) as usize];
                        for l in 0..lanes {
                            to[l] = f(a[l], b[l], c[l]);
                        }
                    }
                }
                Step::Whole { f, to, out: n, from, .. } => {
                    let n = (*n as usize).min(out.len());
                    for l in 0..lanes {
                        all.clear();
                        all.extend(from.iter().flat_map(|(a, n)| *a..a + n).map(|x| r[x as usize][l]));
                        f(&all, &mut out[..n]);
                        for (i, v) in out[..n].iter().enumerate() {
                            r[*to as usize + i][l] = *v;
                        }
                    }
                }
                Step::Product { to, a, rows, inner, b, columns } => {
                    for c in 0..*columns {
                        for row in 0..*rows {
                            let mut sum = [0f32; LANES];
                            for k in 0..*inner {
                                let (x, y) = (&r[(a + k * rows + row) as usize], &r[(b + c * inner + k) as usize]);
                                for l in 0..lanes {
                                    sum[l] += f32::from_bits(x[l]) * f32::from_bits(y[l]);
                                }
                            }
                            r[(to + c * rows + row) as usize] = sum.map(f32::to_bits);
                        }
                    }
                }
                Step::Scale { to, a, by, n } => {
                    let by = r[*by as usize];
                    for i in 0..*n {
                        let a = r[(a + i) as usize];
                        let to = &mut r[(to + i) as usize];
                        for l in 0..lanes {
                            to[l] = (f32::from_bits(a[l]) * f32::from_bits(by[l])).to_bits();
                        }
                    }
                }
                Step::Select { to, on, each, yes, no, n } => {
                    for i in 0..*n {
                        let on = r[(on + if *each { i } else { 0 }) as usize];
                        let (a, b) = (r[(yes + i) as usize], r[(no + i) as usize]);
                        let to = &mut r[(to + i) as usize];
                        for l in 0..lanes {
                            to[l] = if on[l] != 0 { a[l] } else { b[l] };
                        }
                    }
                }
                Step::Load { to, block, parts, by } => {
                    let data = blocks.get(*block as usize).copied().unwrap_or_default();
                    let read = |at: u64, kind: Kind| {
                        let bytes = usize::try_from(at).ok().and_then(|at| data.get(at..)).unwrap_or_default();
                        match kind {
                            Kind::Word => bytes.first_chunk::<4>().map_or(0, |b| u32::from_le_bytes(*b)),
                            Kind::Half => bytes.first_chunk::<2>().map_or(0, |b| half(u16::from_le_bytes(*b)).to_bits()),
                        }
                    };
                    if by.is_empty() {
                        for (i, (at, kind)) in parts.iter().enumerate() {
                            r[*to as usize + i] = [read(u64::from(*at), *kind); LANES];
                        }
                    } else {
                        for l in 0..lanes {
                            let base: u64 = by.iter().map(|(x, stride)| u64::from(r[*x as usize][l]) * u64::from(*stride)).sum();
                            for (i, (at, kind)) in parts.iter().enumerate() {
                                r[*to as usize + i][l] = read(base + u64::from(*at), *kind);
                            }
                        }
                    }
                }
                Step::Fetch { to, from, n, by, size } => {
                    for l in 0..lanes {
                        let base: u64 = by.iter().map(|(x, stride)| u64::from(r[*x as usize][l]) * u64::from(*stride)).sum();
                        for i in 0..*n {
                            let at = base + u64::from(i);
                            r[(to + i) as usize][l] = if at < u64::from(*size) { r[*from as usize + at as usize][l] } else { 0 };
                        }
                    }
                }
                Step::Store { to, from, n, by, size } => {
                    for l in 0..lanes {
                        let base: u64 = by.iter().map(|(x, stride)| u64::from(r[*x as usize][l]) * u64::from(*stride)).sum();
                        for i in 0..*n {
                            let at = base + u64::from(i);
                            if at < u64::from(*size) {
                                r[*to as usize + at as usize][l] = r[(from + i) as usize][l];
                            }
                        }
                    }
                }
                Step::Jump(to) => {
                    at = *to;
                    continue;
                }
                Step::Fork(on, yes, no) => {
                    let on = &r[*on as usize][..lanes];
                    let first = on[0] != 0;
                    if on.iter().any(|v| (*v != 0) != first) {
                        return Ok(End::Split);
                    }
                    at = if first { *yes } else { *no };
                    continue;
                }
                Step::Switch(on, cases, other) => {
                    let on = &r[*on as usize][..lanes];
                    let way = |v: u32| cases.iter().find(|c| c.0 == v).map_or(*other, |c| c.1);
                    let first = way(on[0]);
                    if on.iter().any(|v| way(*v) != first) {
                        return Ok(End::Split);
                    }
                    at = first;
                    continue;
                }
                Step::End => return Ok(End::Done),
            }
            at += 1;
        }
        bail!("the shader does not end")
    }
}
