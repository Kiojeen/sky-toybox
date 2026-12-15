//! Turns a vertex shader into a flat list of steps on numbered registers. Functions are put in
//! the place of their calls, and phis become moves on the way into a block.

use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;

use super::maths;
use super::module::{Id, Module, Type, class, op};

/// Steps of the finished program. A register holds one scalar of every vertex that runs along.
pub enum Step {
    /// To, from.
    Move(Vec<(u32, u32)>),
    One(maths::One, u32, u32, u32),
    Two(maths::Two, u32, u32, u32, u32),
    Three(maths::Three, u32, [u32; 3], u32),
    /// As `Three` on whole vectors: the function gets all parts of one vertex.
    Whole { f: maths::Whole, number: u32, to: u32, out: u32, from: Vec<(u32, u32)> },
    /// `a` (rows by inner) times `b` (inner by columns), both by columns.
    Product { to: u32, a: u32, rows: u32, inner: u32, b: u32, columns: u32 },
    Scale { to: u32, a: u32, by: u32, n: u32 },
    Select { to: u32, on: u32, each: bool, yes: u32, no: u32, n: u32 },
    /// Reads a block: byte place and kind of each part, and steps by registers.
    Load { to: u32, block: u32, parts: Vec<(u32, Kind)>, by: Vec<(u32, u32)> },
    /// Registers read or written at a place that is only known while running.
    Fetch { to: u32, from: u32, n: u32, by: Vec<(u32, u32)>, size: u32 },
    Store { to: u32, from: u32, n: u32, by: Vec<(u32, u32)>, size: u32 },
    Jump(usize),
    Fork(u32, usize, usize),
    Switch(u32, Vec<(u32, usize)>, usize),
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Half,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Bound { set: u32, binding: u32 },
    Push,
}

#[derive(Clone, Debug)]
pub struct Port {
    pub location: u32,
    pub name: String,
    pub reg: u32,
    pub words: u32,
    /// Whole numbers, which vertex data gives as they are.
    pub whole: bool,
}

pub struct Program {
    pub steps: Vec<Step>,
    pub regs: u32,
    pub preset: Vec<(u32, u32)>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    /// Built-in inputs: number and register.
    pub given: Vec<(u32, u32)>,
    pub position: u32,
    /// Matrix times vector with four rows: result and vector.
    pub products: Vec<(u32, u32)>,
    pub blocks: Vec<Where>,
    /// It reads textures, which are taken as empty here.
    pub samples: bool,
}

/// Limits for programs no shader of a game comes near.
const MOST_REGS: u32 = 1 << 18;
const MOST_STEPS: usize = 1 << 18;

#[derive(Clone, Debug)]
enum Base {
    /// Registers, and how many there are from `at` 0.
    Regs(u32, u32),
    Block(u32),
}

/// What a pointer points at.
#[derive(Clone, Debug)]
struct Place {
    base: Base,
    /// In registers, or in bytes for a block.
    at: u32,
    by: Vec<(u32, u32)>,
    ty: Id,
    /// Within a block: bytes between a matrix's columns (or rows), and between a vector's parts.
    matrix: (u32, bool),
    part: Option<u32>,
}

#[derive(Clone, Debug)]
enum Value {
    Reg(u32),
    Place(Place),
    Nothing,
}

type Phis = HashMap<Id, Vec<(u32, u32, Vec<(Id, Id)>)>>;

struct Scope {
    values: HashMap<Id, Value>,
    phis: Phis,
    labels: HashMap<Id, usize>,
    /// Steps that jump to labels not yet reached: step, which of its targets, label.
    open: Vec<(usize, usize, Id)>,
    /// Jumps to the end of the function.
    ends: Vec<usize>,
    result: Option<u32>,
}

struct Builder<'m> {
    m: &'m Module,
    p: Program,
    globals: HashMap<Id, Value>,
}

pub fn compile(m: &Module) -> Result<Program> {
    let mut b = Builder {
        m,
        p: Program {
            steps: Vec::new(),
            regs: 0,
            preset: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            given: Vec::new(),
            position: u32::MAX,
            products: Vec::new(),
            blocks: Vec::new(),
            samples: false,
        },
        globals: HashMap::new(),
    };
    for v in &m.variables {
        let value = b.global(v)?;
        b.globals.insert(v.id, value);
    }
    b.function(m.entry, &[], 0)?;
    b.p.steps.push(Step::End);
    ensure!(b.p.position != u32::MAX, "the shader gives no position");
    b.p.check()?;
    Ok(b.p)
}

impl Program {
    /// Every register and target a step names is there, so running it cannot go astray. Only a
    /// module that breaks SPIR-V's rules fails this.
    fn check(&self) -> Result<()> {
        let inside = |at: u32, n: u32| at.checked_add(n).is_some_and(|end| end <= self.regs);
        let target = |t: usize| t < self.steps.len();
        let by = |by: &[(u32, u32)]| by.iter().all(|b| inside(b.0, 1));
        for s in &self.steps {
            let good = match s {
                Step::Move(parts) => parts.iter().all(|p| inside(p.0, 1) && inside(p.1, 1)),
                Step::One(_, to, a, n) => inside(*to, *n) && inside(*a, *n),
                Step::Two(_, to, a, b, n) => [to, a, b].iter().all(|r| inside(**r, *n)),
                Step::Three(_, to, from, n) => inside(*to, *n) && from.iter().all(|r| inside(*r, *n)),
                Step::Whole { number, to, out, from, .. } => {
                    let given: u32 = from.iter().map(|f| f.1).sum();
                    inside(*to, *out) && *out <= 4 && from.iter().all(|f| inside(f.0, f.1)) && maths::fits(*number, given as usize, *out as usize)
                }
                Step::Product { to, a, rows, inner, b, columns } => {
                    rows.max(inner).max(columns) <= &16 && inside(*to, rows * columns) && inside(*a, rows * inner) && inside(*b, inner * columns)
                }
                Step::Scale { to, a, by, n } => inside(*to, *n) && inside(*a, *n) && inside(*by, 1),
                Step::Select { to, on, each, yes, no, n } => [to, yes, no].iter().all(|r| inside(**r, *n)) && inside(*on, if *each { *n } else { 1 }),
                Step::Load { to, parts, by: b, .. } => inside(*to, parts.len() as u32) && by(b),
                Step::Fetch { to, from, n, by: b, size } => inside(*to, *n) && inside(*from, *size) && by(b),
                Step::Store { to, from, n, by: b, size } => inside(*to, *size) && inside(*from, *n) && by(b),
                Step::Jump(t) => target(*t),
                Step::Fork(on, a, b) => inside(*on, 1) && target(*a) && target(*b),
                Step::Switch(on, cases, other) => inside(*on, 1) && target(*other) && cases.iter().all(|c| target(c.1)),
                Step::End => true,
            };
            ensure!(good, "a step with parts that are not there");
        }
        let ports = self.inputs.iter().chain(&self.outputs).all(|p| inside(p.reg, p.words));
        let products = self.products.iter().all(|p| inside(p.0, 4) && inside(p.1, 4));
        ensure!(ports && products && inside(self.position, 4) && self.given.iter().all(|g| inside(g.1, 1)), "a port without registers");
        ensure!(self.preset.iter().all(|p| inside(p.0, 1)), "a constant without registers");
        Ok(())
    }
}

/// The type of a value, for the operations whose shape depends on their operands.
fn type_of(m: &Module, types: &HashMap<Id, Id>, id: Id) -> Result<Id> {
    types.get(&id).copied().or_else(|| m.constants.get(&id).map(|c| c.0)).with_context(|| format!("value {id} has no type"))
}

/// Bytes of a scalar in a block.
fn scalar_bytes(m: &Module, ty: Id) -> Result<u32> {
    Ok(match m.ty(ty)? {
        Type::Float { bits } | Type::Int { bits, .. } => bits / 8,
        Type::Vector(of, _) => scalar_bytes(m, *of)?,
        t => bail!("{t:?} is not a scalar"),
    })
}

impl Builder<'_> {
    fn room(&mut self, n: usize) -> Result<u32> {
        let at = self.p.regs;
        self.p.regs = at.checked_add(n as u32).filter(|r| *r <= MOST_REGS).context("the shader needs too many registers")?;
        Ok(at)
    }

    fn step(&mut self, s: Step) -> Result<usize> {
        ensure!(self.p.steps.len() < MOST_STEPS, "the shader is too long");
        self.p.steps.push(s);
        Ok(self.p.steps.len() - 1)
    }

    fn global(&mut self, v: &super::module::Variable) -> Result<Value> {
        let m = self.m;
        let marks = m.mark(v.id);
        let place = |base| Value::Place(Place { base, at: 0, by: Vec::new(), ty: v.ty, matrix: (16, false), part: None });
        Ok(match v.class {
            class::UNIFORM | class::STORAGE_BUFFER | class::PUSH_CONSTANT => {
                let what = match (marks.set, marks.binding) {
                    _ if v.class == class::PUSH_CONSTANT => Where::Push,
                    (Some(set), Some(binding)) => Where::Bound { set, binding },
                    _ => bail!("a block bound to nothing"),
                };
                self.p.blocks.push(what);
                place(Base::Block(self.p.blocks.len() as u32 - 1))
            }
            class::INPUT | class::OUTPUT | class::PRIVATE => {
                let words = m.words(v.ty)?;
                let reg = self.room(words)?;
                if let Some((_, w)) = v.start.and_then(|s| m.constants.get(&s)) {
                    self.p.preset.extend(w.iter().zip(reg..).map(|(w, r)| (r, *w)));
                }
                if v.class != class::PRIVATE {
                    self.port(v.ty, v.class == class::INPUT, &marks, m.names.get(&v.id), reg)?;
                }
                place(Base::Regs(reg, words as u32))
            }
            class::UNIFORM_CONSTANT => Value::Nothing,
            c => bail!("storage class {c}"),
        })
    }

    /// Notes what an input or output variable stands for.
    fn port(&mut self, ty: Id, input: bool, marks: &super::module::Marks, name: Option<&String>, reg: u32) -> Result<()> {
        const POSITION: u32 = 0;
        let m = self.m;
        if let Some(b) = marks.builtin {
            if input {
                self.p.given.push((b, reg));
            } else if b == POSITION {
                self.p.position = reg;
            }
            return Ok(());
        }
        let words = m.words(ty)? as u32;
        if let Some(location) = marks.location {
            let mut of = ty;
            while let Type::Vector(i, _) | Type::Matrix(i, _) | Type::Array(i, _) = m.ty(of)? {
                of = *i;
            }
            let whole = matches!(m.ty(of)?, Type::Int { .. });
            let port = Port { location, name: name.cloned().unwrap_or_default(), reg, words, whole };
            if input { &mut self.p.inputs } else { &mut self.p.outputs }.push(port);
        } else if let Type::Struct(members) = m.ty(ty)? {
            // `gl_PerVertex`, or a block of outputs.
            let mut at = reg;
            for (i, member) in members.iter().enumerate() {
                let name = m.member_names.get(&(ty, i as u32));
                self.port(*member, input, &m.member_mark(ty, i as u32), name, at)?;
                at += m.words(*member)? as u32;
            }
        }
        Ok(())
    }

    fn value(&mut self, s: &Scope, id: Id) -> Result<Value> {
        if let Some(v) = s.values.get(&id).or_else(|| self.globals.get(&id)) {
            return Ok(v.clone());
        }
        let (_, words) = self.m.constants.get(&id).with_context(|| format!("value {id} is not there"))?;
        let reg = self.room(words.len())?;
        self.p.preset.extend(words.iter().zip(reg..).map(|(w, r)| (r, *w)));
        self.globals.insert(id, Value::Reg(reg));
        Ok(Value::Reg(reg))
    }

    fn reg(&mut self, s: &Scope, id: Id) -> Result<u32> {
        match self.value(s, id)? {
            Value::Reg(r) => Ok(r),
            // A texture or sampler handed on; whatever reads it is taken as empty.
            Value::Nothing => Ok(0),
            Value::Place(_) => bail!("a pointer used as a value"),
        }
    }

    fn function(&mut self, id: Id, args: &[Value], depth: u32) -> Result<Option<u32>> {
        ensure!(depth < 32, "functions nested too deep");
        let m = self.m;
        let body = m.functions.get(&id).with_context(|| format!("function {id} is not there"))?;
        let mut s = Scope { values: HashMap::new(), phis: HashMap::new(), labels: HashMap::new(), open: Vec::new(), ends: Vec::new(), result: None };
        let mut types: HashMap<Id, Id> = HashMap::new();

        // Registers first, as a phi may name a value that comes later.
        let (mut block, mut parameters) = (0, args.iter());
        for at in body {
            let (kind, a) = m.instruction(at);
            let first_two = || Ok::<_, anyhow::Error>((*a.first().context("no type")?, *a.get(1).context("no number")?));
            match kind {
                op::FUNCTION => {
                    let words = m.words(first_two()?.0)?;
                    s.result = (words > 0).then(|| self.room(words)).transpose()?;
                }
                // OpFunctionParameter
                55 => {
                    let (ty, id) = first_two()?;
                    s.values.insert(id, parameters.next().context("too few arguments")?.clone());
                    types.insert(id, ty);
                }
                // OpLabel
                248 => block = *a.first().context("a block without a number")?,
                op::VARIABLE => {
                    let (ty, id) = first_two()?;
                    let Type::Pointer(ty) = m.ty(ty)? else { bail!("a variable that is not a pointer") };
                    let words = m.words(*ty)?;
                    let reg = self.room(words)?;
                    let base = Base::Regs(reg, words as u32);
                    s.values.insert(id, Value::Place(Place { base, at: 0, by: Vec::new(), ty: *ty, matrix: (16, false), part: None }));
                }
                1 | 12 | 57 | 61 | 65 | 66 | 77..=84 | 86..=107 | 109..=126 | 127..=152 | 154..=191 | 194..=205 | 245 | 400 => {
                    let (ty, id) = first_two()?;
                    types.insert(id, ty);
                    let value = match m.ty(ty)? {
                        Type::Opaque | Type::Pointer(_) | Type::Void => Value::Nothing,
                        _ => {
                            let words = m.words(ty)?;
                            let reg = self.room(words)?;
                            if kind == 245 {
                                let from = a[2..].as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect();
                                s.phis.entry(block).or_default().push((reg, words as u32, from));
                            }
                            Value::Reg(reg)
                        }
                    };
                    s.values.insert(id, value);
                }
                _ => {}
            }
        }

        let mut block = 0;
        for at in body {
            let (kind, a) = m.instruction(at);
            match kind {
                248 => {
                    block = a[0];
                    s.labels.insert(block, self.p.steps.len());
                }
                // Variables with a start value get it each time the function runs.
                op::VARIABLE => {
                    if let (Some(start), Some(Value::Place(Place { base: Base::Regs(to, n), .. }))) = (a.get(3), s.values.get(&a[1]).cloned()) {
                        let from = self.reg(&s, *start)?;
                        self.step(Step::Move((0..n).map(|i| (to + i, from + i)).collect()))?;
                    }
                }
                // OpBranch
                249 => self.edge(&mut s, block, *a.first().context("a branch to nowhere")?)?,
                250 => {
                    ensure!(a.len() >= 3, "a branch to nowhere");
                    let on = self.reg(&s, a[0])?;
                    let fork = self.step(Step::Fork(on, 0, 0))?;
                    for (which, label) in [(0, a[1]), (1, a[2])] {
                        self.aim(fork, which);
                        self.edge(&mut s, block, label)?;
                    }
                }
                251 => {
                    ensure!(a.len() >= 2, "a switch to nowhere");
                    let on = self.reg(&s, a[0])?;
                    let cases: Vec<(u32, u32)> = a[2..].as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect();
                    let switch = self.step(Step::Switch(on, cases.iter().map(|c| (c.0, 0)).collect(), 0))?;
                    for (which, label) in std::iter::once(a[1]).chain(cases.iter().map(|c| c.1)).enumerate() {
                        self.aim(switch, which);
                        self.edge(&mut s, block, label)?;
                    }
                }
                // OpReturn, OpReturnValue
                253 | 254 => {
                    if let (254, Some(to)) = (kind, s.result) {
                        let from = self.reg(&s, a[0])?;
                        let n = m.words(type_of(m, &types, a[0])?)? as u32;
                        self.step(Step::Move((0..n).map(|i| (to + i, from + i)).collect()))?;
                    }
                    let jump = self.step(Step::Jump(0))?;
                    s.ends.push(jump);
                }
                // OpKill and OpUnreachable do not come up in vertices that are drawn.
                252 | 255 => {
                    let jump = self.step(Step::Jump(0))?;
                    s.ends.push(jump);
                }
                57 => {
                    let args = a[3..].iter().map(|v| self.value(&s, *v)).collect::<Result<Vec<_>>>()?;
                    let got = self.function(a[2], &args, depth + 1)?;
                    if let (Some(from), Some(Value::Reg(to))) = (got, s.values.get(&a[1]).cloned()) {
                        let n = m.words(a[0])? as u32;
                        self.step(Step::Move((0..n).map(|i| (to + i, from + i)).collect()))?;
                    }
                }
                _ => self.plain(&mut s, &types, kind, a).with_context(|| format!("instruction {kind}"))?,
            }
        }
        let end = self.p.steps.len();
        for (step, which, label) in std::mem::take(&mut s.open) {
            let to = *s.labels.get(&label).context("a branch to nowhere")?;
            self.aim_at(step, which, to);
        }
        for jump in s.ends {
            self.aim_at(jump, 0, end);
        }
        Ok(s.result)
    }

    /// Points a target of a step at the next step.
    fn aim(&mut self, step: usize, which: usize) {
        let here = self.p.steps.len();
        self.aim_at(step, which, here);
    }

    fn aim_at(&mut self, step: usize, which: usize, to: usize) {
        match (&mut self.p.steps[step], which) {
            (Step::Jump(t) | Step::Fork(_, t, _) | Step::Switch(_, _, t), 0) | (Step::Fork(_, _, t), _) => *t = to,
            (Step::Switch(_, cases, _), i) => cases[i - 1].1 = to,
            _ => {}
        }
    }

    /// The way from one block into another: its phis get their values, then it begins.
    fn edge(&mut self, s: &mut Scope, from: Id, to: Id) -> Result<()> {
        let (mut read, mut write) = (Vec::new(), Vec::new());
        for (reg, n, sources) in s.phis.get(&to).cloned().unwrap_or_default() {
            let (id, _) = sources.iter().find(|p| p.1 == from).context("a phi without this way in")?;
            let source = self.reg(s, *id)?;
            // By way of registers of their own, as one phi may read another's old value.
            let between = self.room(n as usize)?;
            for i in 0..n {
                read.push((between + i, source + i));
                write.push((reg + i, between + i));
            }
        }
        if !read.is_empty() {
            self.step(Step::Move(read))?;
            self.step(Step::Move(write))?;
        }
        let jump = self.step(Step::Jump(0))?;
        s.open.push((jump, 0, to));
        Ok(())
    }

    /// Follows the indices of an access chain from a place.
    fn chain(&mut self, s: &Scope, mut p: Place, indices: &[Id]) -> Result<Place> {
        let m = self.m;
        for id in indices {
            let fixed = m.constants.get(id).and_then(|c| c.1.first().copied());
            let in_block = matches!(p.base, Base::Block(_));
            let (ty, stride) = match m.ty(p.ty)? {
                Type::Struct(members) => {
                    let i = fixed.context("a struct member that is not fixed")?;
                    let ty = *members.get(i as usize).context("no such member")?;
                    if in_block {
                        let marks = m.member_mark(p.ty, i);
                        p.at += marks.offset.context("a member without a place")?;
                        if let Some(stride) = marks.matrix_stride {
                            p.matrix = (stride, marks.row_major);
                        }
                    } else {
                        for before in &members[..i as usize] {
                            p.at += m.words(*before)? as u32;
                        }
                    }
                    p.ty = ty;
                    continue;
                }
                Type::Array(of, _) | Type::Endless(of) => {
                    let stride = if in_block { m.mark(p.ty).array_stride.context("an array without a stride")? } else { m.words(*of)? as u32 };
                    (*of, stride)
                }
                Type::Matrix(of, _) => {
                    let stride = match (in_block, p.matrix) {
                        (false, _) => m.words(*of)? as u32,
                        (true, (stride, false)) => stride,
                        (true, (stride, true)) => {
                            p.part = Some(stride);
                            scalar_bytes(m, *of)?
                        }
                    };
                    (*of, stride)
                }
                Type::Vector(of, _) => (*of, if in_block { p.part.map_or_else(|| scalar_bytes(m, *of), Ok)? } else { 1 }),
                t => bail!("{t:?} has no parts"),
            };
            p.ty = ty;
            match fixed {
                Some(i) => p.at = i.checked_mul(stride).and_then(|o| p.at.checked_add(o)).context("an index is too large")?,
                None => {
                    let r = self.reg(s, *id)?;
                    p.by.push((r, stride));
                }
            }
        }
        Ok(p)
    }

    /// Byte places of all scalars of a value in a block.
    fn parts(&self, ty: Id, at: u32, matrix: (u32, bool), part: Option<u32>, out: &mut Vec<(u32, Kind)>) -> Result<()> {
        let m = self.m;
        ensure!(out.len() < 4096, "too much read at once");
        match m.ty(ty)? {
            Type::Vector(of, n) => {
                let step = part.map_or_else(|| scalar_bytes(m, *of), Ok)?;
                (0..*n).try_for_each(|i| self.parts(*of, at + i * step, matrix, None, out))
            }
            Type::Matrix(of, n) => (0..*n).try_for_each(|i| match matrix {
                (stride, false) => self.parts(*of, at + i * stride, matrix, None, out),
                (stride, true) => self.parts(*of, at + i * scalar_bytes(m, *of)?, matrix, Some(stride), out),
            }),
            Type::Array(of, n) => {
                let stride = m.mark(ty).array_stride.context("an array without a stride")?;
                (0..*n).try_for_each(|i| self.parts(*of, at + i * stride, matrix, None, out))
            }
            Type::Struct(members) => {
                for (i, member) in members.iter().enumerate() {
                    let marks = m.member_mark(ty, i as u32);
                    let matrix = marks.matrix_stride.map_or(matrix, |s| (s, marks.row_major));
                    self.parts(*member, at + marks.offset.context("a member without a place")?, matrix, None, out)?;
                }
                Ok(())
            }
            Type::Float { bits: 16 } => {
                out.push((at, Kind::Half));
                Ok(())
            }
            Type::Float { bits: 32 } | Type::Int { bits: 32, .. } => {
                out.push((at, Kind::Word));
                Ok(())
            }
            t => bail!("{t:?} in a block"),
        }
    }

    /// Everything but control flow.
    fn plain(&mut self, s: &mut Scope, types: &HashMap<Id, Id>, kind: u16, a: &[u32]) -> Result<()> {
        let m = self.m;
        let arg = |i: usize| a.get(i).copied().context("an operand is missing");
        // Lines, names, merges and the like have no effect here.
        if matches!(kind, 0 | 8 | 317 | 246 | 247 | 54 | 55 | 1 | 245) {
            return Ok(());
        }
        if kind == 62 {
            let Value::Place(p) = self.value(s, arg(0)?)? else { bail!("a store to nothing") };
            let Base::Regs(base, size) = p.base else { bail!("a store to a buffer") };
            let (from, n) = (self.reg(s, arg(1)?)?, m.words(p.ty)? as u32);
            ensure!(p.at + n <= size, "a store past the end");
            let step = if p.by.is_empty() {
                Step::Move((0..n).map(|i| (base + p.at + i, from + i)).collect())
            } else {
                Step::Store { to: base + p.at, from, n, by: p.by, size: size - p.at }
            };
            self.step(step)?;
            return Ok(());
        }
        let (ty, id) = (arg(0)?, arg(1)?);
        if matches!(kind, 65 | 66) {
            if let Value::Place(p) = self.value(s, arg(2)?)? {
                let p = self.chain(s, p, &a[3..])?;
                s.values.insert(id, Value::Place(p));
            }
            return Ok(());
        }
        // Textures and samplers, and pointers copied about.
        let to = match s.values.get(&id) {
            Some(Value::Reg(r)) => *r,
            _ if matches!(kind, 83) => {
                let v = self.value(s, arg(2)?)?;
                s.values.insert(id, v);
                return Ok(());
            }
            _ => return Ok(()),
        };
        let n = m.words(ty)? as u32;
        let words = |id: Id| -> Result<u32> { Ok(m.words(type_of(m, types, id)?)? as u32) };
        let step = match kind {
            61 => {
                let Value::Place(p) = self.value(s, arg(2)?)? else { bail!("a load from nothing") };
                match p.base {
                    Base::Regs(base, size) if p.by.is_empty() => {
                        ensure!(p.at + n <= size, "a load past the end");
                        Step::Move((0..n).map(|i| (to + i, base + p.at + i)).collect())
                    }
                    Base::Regs(base, size) => Step::Fetch { to, from: base + p.at, n, by: p.by, size: size.saturating_sub(p.at) },
                    Base::Block(block) => {
                        let mut parts = Vec::new();
                        self.parts(p.ty, p.at, p.matrix, p.part, &mut parts)?;
                        Step::Load { to, block, parts, by: p.by }
                    }
                }
            }
            // OpVectorExtractDynamic, OpVectorInsertDynamic
            77 => {
                let (from, size) = (self.reg(s, arg(2)?)?, words(arg(2)?)?);
                Step::Fetch { to, from, n: 1, by: vec![(self.reg(s, arg(3)?)?, 1)], size }
            }
            78 => {
                let (from, part, by) = (self.reg(s, arg(2)?)?, self.reg(s, arg(3)?)?, self.reg(s, arg(4)?)?);
                self.step(Step::Move((0..n).map(|i| (to + i, from + i)).collect()))?;
                Step::Store { to, from: part, n: 1, by: vec![(by, 1)], size: n }
            }
            // OpVectorShuffle
            79 => {
                let (x, y, nx) = (self.reg(s, arg(2)?)?, self.reg(s, arg(3)?)?, words(arg(2)?)?);
                let pick = |c: u32| if c < nx { x + c } else if c == u32::MAX { x } else { y + (c - nx) };
                Step::Move(a[4..].iter().zip(to..).map(|(c, to)| (to, pick(*c))).collect())
            }
            // OpCompositeConstruct
            80 => {
                let mut moves = Vec::new();
                for part in &a[2..] {
                    let (from, n) = (self.reg(s, *part)?, words(*part)?);
                    moves.extend((0..n).map(|i| (0, from + i)));
                }
                ensure!(moves.len() == n as usize, "a value made of too little");
                Step::Move(moves.iter().zip(to..).map(|(m, to)| (to, m.1)).collect())
            }
            // OpCompositeExtract, OpCompositeInsert
            81 => {
                let (from, (at, _)) = (self.reg(s, arg(2)?)?, self.inside(type_of(m, types, arg(2)?)?, &a[3..])?);
                Step::Move((0..n).map(|i| (to + i, from + at + i)).collect())
            }
            82 => {
                let (part, whole) = (self.reg(s, arg(2)?)?, self.reg(s, arg(3)?)?);
                let (at, size) = self.inside(ty, &a[4..])?;
                self.step(Step::Move((0..n).map(|i| (to + i, whole + i)).collect()))?;
                Step::Move((0..size).map(|i| (to + at + i, part + i)).collect())
            }
            // OpCopyObject, OpCopyLogical, and conversions that change nothing here: between
            // 32-bit and 16-bit floats, and bit casts.
            83 | 400 | 115 | 124 => {
                let from = self.reg(s, arg(2)?)?;
                Step::Move((0..n).map(|i| (to + i, from + i)).collect())
            }
            // OpTranspose
            84 => {
                let Type::Matrix(column, columns) = *m.ty(ty)? else { bail!("the transpose of something else") };
                let (from, rows) = (self.reg(s, arg(2)?)?, m.words(column)? as u32);
                Step::Move((0..columns).flat_map(|c| (0..rows).map(move |r| (to + c * rows + r, from + r * columns + c))).collect())
            }
            // Everything that reads a texture.
            86..=107 => {
                self.p.samples = true;
                let zero = self.room(1)?;
                Step::Move((0..n).map(|i| (to + i, zero)).collect())
            }
            142 | 143 => Step::Scale { to, a: self.reg(s, arg(2)?)?, by: self.reg(s, arg(3)?)?, n },
            // Vector, matrix and dot products are one operation with different shapes.
            144..=146 | 148 => {
                let (x, y) = (self.reg(s, arg(2)?)?, self.reg(s, arg(3)?)?);
                let (nx, ny) = (words(arg(2)?)?, words(arg(3)?)?);
                let (rows, inner, columns) = match kind {
                    144 => (1, nx, n),
                    145 => (n, ny, 1),
                    148 => (1, nx, 1),
                    _ => {
                        let Type::Matrix(column, columns) = *m.ty(ty)? else { bail!("a product of something else") };
                        let rows = m.words(column)? as u32;
                        (rows, nx / rows.max(1), columns)
                    }
                };
                ensure!(rows * inner == nx && inner * columns == ny, "shapes that do not fit");
                if kind != 146 && n == 4 && inner == 4 {
                    self.p.products.push((to, if kind == 145 { y } else { x }));
                }
                Step::Product { to, a: x, rows, inner, b: y, columns }
            }
            // OpOuterProduct
            147 => Step::Product { to, a: self.reg(s, arg(2)?)?, rows: words(arg(2)?)?, inner: 1, b: self.reg(s, arg(3)?)?, columns: words(arg(3)?)? },
            // OpAny, OpAll
            154 | 155 => {
                let f: maths::Whole = if kind == 154 { |v, o| o[0] = u32::from(v.iter().any(|b| *b != 0)) } else { |v, o| o[0] = u32::from(v.iter().all(|b| *b != 0)) };
                Step::Whole { f, number: u32::from(kind), to, out: 1, from: vec![(self.reg(s, arg(2)?)?, words(arg(2)?)?)] }
            }
            169 => {
                let each = words(arg(2)?)? > 1;
                Step::Select { to, on: self.reg(s, arg(2)?)?, each, yes: self.reg(s, arg(3)?)?, no: self.reg(s, arg(4)?)?, n }
            }
            12 => {
                ensure!(Some(arg(2)?) == m.glsl, "functions that are not GLSL's");
                let from = a[4..].iter().map(|v| Ok((self.reg(s, *v)?, words(*v)?))).collect::<Result<Vec<_>>>()?;
                self.extended(arg(3)?, to, n, from)?
            }
            _ => {
                let x = self.reg(s, arg(2)?)?;
                if let Some(f) = maths::one(kind) {
                    Step::One(f, to, x, n)
                } else if let Some(f) = maths::two(kind) {
                    Step::Two(f, to, x, self.reg(s, arg(3)?)?, n)
                } else if let Some(f) = maths::bits(kind) {
                    // Bit fields: the offset and count are the same for all parts.
                    let from = a[2..].iter().map(|v| Ok((self.reg(s, *v)?, words(*v)?))).collect::<Result<Vec<_>>>()?;
                    Step::Whole { f, number: u32::from(kind), to, out: n, from }
                } else {
                    bail!("not known here");
                }
            }
        };
        self.step(step)?;
        Ok(())
    }

    /// A function of the GLSL set.
    fn extended(&self, number: u32, to: u32, n: u32, from: Vec<(u32, u32)>) -> Result<Step> {
        let at = |i: usize| from.get(i).filter(|f| f.1 == n).map(|f| f.0).context("an operand is missing");
        let f = number;
        Ok(if let Some(f) = maths::ext_one(f) {
            Step::One(f, to, at(0)?, n)
        } else if let Some(f) = maths::ext_two(f) {
            Step::Two(f, to, at(0)?, at(1)?, n)
        } else if let Some(f) = maths::ext_three(f) {
            Step::Three(f, to, [at(0)?, at(1)?, at(2)?], n)
        } else if let Some(f) = maths::ext_whole(f) {
            Step::Whole { f, number, to, out: n, from }
        } else {
            bail!("function {number} is not known here")
        })
    }

    /// Place and size of a part named by fixed indices.
    fn inside(&self, mut ty: Id, indices: &[u32]) -> Result<(u32, u32)> {
        let m = self.m;
        let mut at = 0;
        for &i in indices {
            let of = match m.ty(ty)? {
                Type::Struct(members) => {
                    for before in members.get(..i as usize).context("no such member")? {
                        at += m.words(*before)? as u32;
                    }
                    ty = *members.get(i as usize).context("no such member")?;
                    continue;
                }
                Type::Vector(of, n) | Type::Matrix(of, n) | Type::Array(of, n) if i < *n => *of,
                t => bail!("{t:?} has no part {i}"),
            };
            at += i * m.words(of)? as u32;
            ty = of;
        }
        Ok((at, m.words(ty)? as u32))
    }
}
