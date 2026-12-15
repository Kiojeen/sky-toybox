//! One frame: which draws it has, what they read, and where the copy of that lies.

use ash::vk::{self, Handle};
use capture::{Ask, Binding, Block, Bound, BufferSlice, Content, Done, Draw, ImageInfo, Resource, Scene, probe};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use crate::copy::{self, Landing, MipPart, Picture, Region};
use crate::device::{Device, Tables};
use crate::maps::{Map, held};
use crate::record::{BoundSet, Count, Drawn, Event, Filter, Recording};
use crate::resources::View;
use crate::sets::Slot;

/// What the worker waits for.
pub enum Phase {
    Idle,
    /// Command buffers are looked at; the frame begins when this many more have been shown, so
    /// all of its command buffers were filled under watch.
    Armed {
        shows: u32,
        taking: Box<Taking>,
    },
    Taking(Box<Taking>),
    Finished(Box<Taking>),
}

/// A copy sent off with one of the program's batches.
pub struct Sent {
    pub fence: vk::Fence,
    pub state: Arc<AtomicU8>,
}

pub const ON_ITS_WAY: u8 = 0;
pub const SUBMITTED: u8 = 1;
pub const FAILED: u8 = 2;

/// Where a block's bytes are.
#[derive(Clone)]
enum Source {
    Here(Arc<Vec<u8>>),
    Landed { at: u64, size: u64 },
    Missing,
}

/// Bytes of one constant block at most; Vulkan's own usual limit.
const UNIFORM: u64 = 64 << 10;
/// Larger storage blocks are only sent when asked for.
const STORAGE: u64 = 256 << 10;
/// Elements of an array of descriptors that are reported.
const ELEMENTS: u32 = 8;
/// Vertices of a draw whose indices are not known here.
const SHORT_INDICES: u64 = 65_536;
/// Draws from one indirect command.
const INDIRECT: u32 = 1024;
/// Draws in one answer.
const MOST_DRAWS: usize = 60_000;
/// Copies of neighbouring blocks become one when no more than this lies between them.
const GAP: u64 = 512;
/// Every copy starts on a multiple of this, as compressed textures need.
const ALIGN: u64 = 16;

/// What goes first when not everything fits: constants, then the data that changes most.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Constants,
    Open,
    Shaded,
}

struct Indirect {
    draw: usize,
    block: u32,
    draws: u32,
    stride: u32,
    indexed: bool,
}

/// Something asked for, on its way.
enum Coming {
    Slice(BufferSlice, u64),
    Image { image: u64, probe: bool, first_mip: u32, mips: Vec<(u64, u64)> },
}

/// What one batch needs copied.
#[derive(Default)]
struct Plan {
    blocks: Vec<(Rank, vk::Buffer, u64, u64, u32)>,
    regions: Vec<Region>,
    pictures: Vec<Picture>,
    buffers: Map<vk::Buffer>,
    views: Map<(View, vk::ImageLayout)>,
}

pub struct Taking {
    pub landing: Landing,
    pub pools: HashMap<u32, vk::CommandPool>,
    pub sent: Vec<Sent>,
    pub cost: Duration,
    used: u64,
    scene: Scene,
    sources: Vec<Source>,
    coming: Vec<Coming>,
    indirect: Vec<Indirect>,
    done: Done,
    budget: u64,
    slices: Vec<(u64, u64, u64)>,
    images: Vec<(u64, u32)>,
    frame: u64,

    pipeline_at: Map<u32>,
    image_at: Map<u32>,
    block_at: HashMap<(u64, u64, u64), u32>,
    push_at: Option<(Arc<Vec<u8>>, u32)>,
}

impl Taking {
    pub fn new(ask: &Ask, landing: Landing, pools: HashMap<u32, vk::CommandPool>, frame: u64, screen: [u32; 2]) -> Self {
        Self {
            landing,
            pools,
            sent: Vec::new(),
            cost: Duration::ZERO,
            used: 0,
            scene: Scene { ask: ask.id, frame, screen, ..Default::default() },
            sources: Vec::new(),
            coming: Vec::new(),
            indirect: Vec::new(),
            done: Done { ask: ask.id, ..Default::default() },
            budget: ask.budget,
            slices: ask.slices.clone(),
            images: ask.images.iter().map(|i| (i.image, i.side)).collect(),
            frame,
            pipeline_at: Map::default(),
            image_at: Map::default(),
            block_at: HashMap::new(),
            push_at: None,
        }
    }

    /// Notes the draws of one batch, and fills a command buffer that copies what they read.
    pub fn batch(&mut self, d: &Device, family: u32, commands: &[vk::CommandBuffer]) -> Option<vk::CommandBuffer> {
        let pool = *self.pools.get(&family)?;
        let mut plan = Plan::default();
        for c in commands {
            self.walk(d, *c, &mut plan, 0);
        }
        if plan.buffers.is_empty() && plan.blocks.is_empty() && plan.views.is_empty() {
            return None;
        }
        self.place_blocks(&mut plan);
        self.place_slices(d, &mut plan);
        self.place_images(&mut plan);
        if plan.regions.is_empty() && plan.pictures.is_empty() {
            return None;
        }
        copy::commands(d, pool, self.landing.buffer, &plan.regions, &plan.pictures)
    }

    fn walk(&mut self, d: &Device, commands: vk::CommandBuffer, plan: &mut Plan, depth: u32) {
        // Taken out, as the commands it runs may be in the same part of the table.
        let Some(r) = d.tables.recordings.take(commands.as_raw()) else {
            self.done.unseen += 1;
            return;
        };
        self.done.left_out += r.left_out;
        self.done.indirect += r.uncounted;
        for e in &r.events {
            match e {
                Event::Pass(p) => self.scene.passes.push(p.clone()),
                Event::Draw(drawn) if self.scene.draws.len() < MOST_DRAWS => self.draw(d, drawn, plan),
                Event::Draw(_) => self.done.left_out += 1,
                // Commands run by commands cannot run others, so this is as deep as it goes.
                Event::Run(others) if depth == 0 => others.iter().for_each(|c| self.walk(d, *c, plan, 1)),
                Event::Run(_) => {}
            }
        }
        d.tables.recordings.put(commands.as_raw(), r);
    }

    fn draw(&mut self, d: &Device, drawn: &Drawn, plan: &mut Plan) {
        let t = &d.tables;
        let s = &drawn.state;
        let Some(pipeline) = self.pipeline(t, s.pipeline) else { return };
        if self.scene.passes.is_empty() {
            // Commands that go on with a pass begun elsewhere.
            self.scene.passes.push(Default::default());
        }
        let mut out = Draw { pass: self.scene.passes.len() as u32 - 1, pipeline, ..Default::default() };
        if let Count::Direct { count, first, vertex_offset, instances, first_instance } = drawn.count {
            (out.count, out.first, out.vertex_offset) = (count, first, vertex_offset);
            (out.instances, out.first_instance) = (instances, first_instance);
        }

        let indirect = matches!(drawn.count, Count::Indirect { .. });
        for b in &self.scene.pipelines[pipeline as usize].bindings.clone() {
            let Some(v) = s.vertices.get(b.slot as usize).filter(|v| v.buffer != vk::Buffer::null()) else { continue };
            let stride = v.stride.unwrap_or(b.stride);
            let step = u64::from(stride);
            // The bytes before the draw's first element, and those it can reach from there.
            let (skip, reach) = if indirect {
                (0, u64::MAX)
            } else if b.per_instance {
                (i64::from(out.first_instance) * step as i64, u64::from(out.instances) * step.max(1))
            } else if drawn.indexed {
                (i64::from(out.vertex_offset) * step as i64, u64::from(out.count).min(SHORT_INDICES) * step)
            } else {
                (i64::from(out.first) * step as i64, u64::from(out.count) * step)
            };
            let Some(at) = v.offset.checked_add_signed(skip) else { continue };
            // An attribute may reach past its stride.
            let reach = reach.saturating_add(64);
            let slice = self.slice(t, v.buffer, at, v.size.saturating_sub(at - v.offset.min(at)), reach, plan);
            out.vertices.extend(slice.map(|slice| Binding { slot: b.slot, stride, slice }));
        }
        if let Some(i) = s.indices.filter(|_| drawn.indexed) {
            let width = match i.ty {
                vk::IndexType::UINT32 => 4,
                vk::IndexType::UINT16 => 2,
                // Bytes as indices are not worth a case of their own.
                _ => return,
            };
            let (skip, reach) = if indirect { (0, u64::MAX) } else { (u64::from(out.first) * width, u64::from(out.count) * width) };
            let Some(slice) = self.slice(t, i.buffer, i.offset + skip, i.size.saturating_sub(skip), reach, plan) else { return };
            // Other than for vertices, the number is known, so the slice ends where the draw does.
            let slice = BufferSlice { size: slice.size.min(reach), ..slice };
            out.indices = Some((slice, width == 4));
        }

        for (at, set) in s.sets.iter().enumerate() {
            let Some(set) = set else { continue };
            let mut add = |slots: &mut dyn Iterator<Item = (u32, u32, Slot)>| {
                for (binding, element, slot) in slots {
                    let what = match slot {
                        Slot::Empty => continue,
                        Slot::Buffer { buffer, offset, range, storage, .. } => self.block(t, buffer, offset, range, storage, plan),
                        Slot::Image { view, layout } => self.image(t, view, layout, plan),
                    };
                    if let Some(what) = what {
                        out.bound.push(Bound { set: at as u8, binding: binding as u16, element: element as u16, what });
                    }
                }
            };
            match set {
                BoundSet::Pushed(s) => add(&mut s.filled(&[], ELEMENTS)),
                BoundSet::Set { set, offsets } => {
                    let slots: Vec<_> = t.sets.with(set.as_raw(), |s| s.filled(offsets, ELEMENTS).collect()).unwrap_or_default();
                    add(&mut slots.into_iter());
                }
            }
        }
        if !s.push.is_empty() {
            let known = self.push_at.as_ref().filter(|(p, _)| Arc::ptr_eq(p, &s.push)).map(|p| p.1);
            out.push = Some(known.unwrap_or_else(|| {
                let at = self.source(Source::Here(s.push.clone()));
                self.push_at = Some((s.push.clone(), at));
                at
            }));
        }
        if let Count::Indirect { buffer, offset, draws, stride } = drawn.count {
            let draws = draws.min(INDIRECT);
            let each = if drawn.indexed { 20 } else { 16 };
            let stride = if draws == 1 { each } else { stride.max(each) };
            let size = u64::from(draws - 1) * u64::from(stride) + u64::from(each);
            let Some(Resource::Slice(BufferSlice { block: Some(block), .. })) = self.block(t, buffer, offset, size, true, plan) else { return };
            self.indirect.push(Indirect { draw: self.scene.draws.len(), block, draws, stride, indexed: drawn.indexed });
        }
        self.scene.draws.push(out);
    }

    fn pipeline(&mut self, t: &Tables, p: vk::Pipeline) -> Option<u32> {
        if let Some(at) = self.pipeline_at.get(&p.as_raw()) {
            return Some(*at);
        }
        let d = t.pipelines.with(p.as_raw(), |p| p.described())?;
        self.scene.pipelines.push(d);
        let at = self.scene.pipelines.len() as u32 - 1;
        self.pipeline_at.insert(p.as_raw(), at);
        Some(at)
    }

    fn source(&mut self, s: Source) -> u32 {
        self.sources.push(s);
        self.sources.len() as u32 - 1
    }

    /// The block for this part of a buffer, copied once however many draws read it.
    fn copied(&mut self, id: u64, buffer: vk::Buffer, at: u64, size: u64, rank: Rank, plan: &mut Plan) -> u32 {
        if let Some(b) = self.block_at.get(&(id, at, size)) {
            return *b;
        }
        let b = self.source(Source::Missing);
        self.block_at.insert((id, at, size), b);
        plan.blocks.push((rank, buffer, at, size, b));
        b
    }

    /// Vertices or indices from `at`. `most` is what the program bound, `reach` what the draw
    /// uses of it as far as can be told.
    fn slice(&mut self, t: &Tables, buffer: vk::Buffer, at: u64, most: u64, reach: u64, plan: &mut Plan) -> Option<BufferSlice> {
        let frame = self.frame;
        let (mut slice, rank, reach) = t.buffers.with(buffer.as_raw(), |b| {
            let size = most.min(b.size.checked_sub(at)?);
            let reach = reach.min(size);
            let rank = (b.readable && b.restless()).then_some(if b.open { Rank::Open } else { Rank::Shaded });
            let serial = if b.restless() { frame } else { b.serial(at, reach) };
            Some((BufferSlice { buffer: b.id, offset: at, size, serial, block: None }, rank, reach))
        })??;
        if slice.size == 0 {
            return None;
        }
        plan.buffers.insert(slice.buffer, buffer);
        if let Some(rank) = rank {
            slice.block = Some(self.copied(slice.buffer, buffer, at, reach, rank, plan));
        }
        Some(slice)
    }

    fn block(&mut self, t: &Tables, buffer: vk::Buffer, at: u64, range: u64, storage: bool, plan: &mut Plan) -> Option<Resource> {
        let frame = self.frame;
        let mut readable = false;
        let mut slice = t.buffers.with(buffer.as_raw(), |b| {
            let size = range.min(b.size.checked_sub(at)?);
            let size = if storage { size } else { size.min(UNIFORM) };
            readable = b.readable;
            let serial = if b.restless() { frame } else { b.serial(at, size) };
            Some(BufferSlice { buffer: b.id, offset: at, size, serial, block: None })
        })??;
        if slice.size == 0 {
            return None;
        }
        plan.buffers.insert(slice.buffer, buffer);
        if readable && slice.size <= if storage { STORAGE } else { UNIFORM } {
            slice.block = Some(self.copied(slice.buffer, buffer, at, slice.size, Rank::Constants, plan));
        }
        Some(Resource::Slice(slice))
    }

    fn image(&mut self, t: &Tables, view: vk::ImageView, layout: vk::ImageLayout, plan: &mut Plan) -> Option<Resource> {
        let v = t.views.with(view.as_raw(), |v| *v)?;
        plan.views.entry(v.id).or_insert((v, layout));
        if let Some(at) = self.image_at.get(&v.id) {
            return Some(Resource::Image(*at));
        }
        let i = t.images.with(v.image.as_raw(), |i| *i);
        // A layout the copy could not bring the texture back to means it is drawn into, too.
        let still = matches!(
            layout,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL | vk::ImageLayout::GENERAL | vk::ImageLayout::READ_ONLY_OPTIMAL | vk::ImageLayout::TRANSFER_SRC_OPTIMAL
        );
        let info = ImageInfo {
            image: v.id,
            format: v.format.as_raw() as u32,
            size: i.map_or([0; 2], |i| probe::mip_size(i.size, v.first_mip)),
            mips: v.mips,
            readable: still && v.aspect == vk::ImageAspectFlags::COLOR && i.is_some_and(|i| i.readable && v.layer < i.layers),
        };
        self.scene.images.push(info);
        let at = self.scene.images.len() as u32 - 1;
        self.image_at.insert(v.id, at);
        Some(Resource::Image(at))
    }

    fn land(&mut self, size: u64) -> Option<u64> {
        let at = self.used;
        let end = at.checked_add(size)?.checked_next_multiple_of(ALIGN)?;
        if end > self.landing.size {
            self.done.waiting += 1;
            return None;
        }
        self.used = end;
        self.done.copied += size;
        Some(at)
    }

    /// Finds room for the blocks, with neighbours together.
    fn place_blocks(&mut self, plan: &mut Plan) {
        plan.blocks.sort_unstable_by_key(|b| (b.0, b.1.as_raw(), b.2));
        let mut rest = plan.blocks.as_slice();
        while let Some(&(rank, buffer, from, size, _)) = rest.first() {
            let mut end = from + size;
            let mut n = 1;
            while let Some(b) = rest.get(n).filter(|b| b.0 == rank && b.1 == buffer && b.2 <= end + GAP) {
                end = end.max(b.2 + b.3);
                n += 1;
            }
            if let Some(to) = self.land(end - from) {
                plan.regions.push(Region { from: buffer, at: from, size: end - from, to });
                for b in &rest[..n] {
                    self.sources[b.4 as usize] = Source::Landed { at: to + (b.2 - from), size: b.3 };
                }
            }
            rest = &rest[n..];
        }
    }

    fn spend(&mut self, size: u64) -> Option<u64> {
        if size > self.budget {
            self.done.waiting += 1;
            return None;
        }
        let at = self.land(size)?;
        self.budget -= size;
        Some(at)
    }

    /// What was asked for of the buffers this batch draws from.
    fn place_slices(&mut self, d: &Device, plan: &mut Plan) {
        let frame = self.frame;
        let mut later = Vec::new();
        for (id, at, size) in std::mem::take(&mut self.slices) {
            let Some(buffer) = plan.buffers.get(&id).copied() else {
                later.push((id, at, size));
                continue;
            };
            let slice = d.tables.buffers.with(buffer.as_raw(), |b| {
                let fits = b.id == id && b.readable && size > 0 && at.checked_add(size).is_some_and(|end| end <= b.size);
                let serial = if b.restless() { frame } else { b.serial(at, size) };
                fits.then_some(BufferSlice { buffer: id, offset: at, size, serial, block: None })
            });
            let Some(Some(slice)) = slice else { continue };
            if let Some(to) = self.spend(size) {
                plan.regions.push(Region { from: buffer, at, size, to });
                self.coming.push(Coming::Slice(slice, to));
            }
        }
        self.slices = later;
        plan.regions.sort_by_key(|r| r.from.as_raw());
    }

    /// What was asked for of the textures this batch draws with.
    fn place_images(&mut self, plan: &mut Plan) {
        let mut later = Vec::new();
        for (id, side) in std::mem::take(&mut self.images) {
            let Some((view, layout)) = plan.views.get(&id).copied() else {
                later.push((id, side));
                continue;
            };
            let Some(info) = self.image_at.get(&id).map(|i| self.scene.images[*i as usize]).filter(|i| i.readable) else { continue };
            let parts: Vec<(u32, [u32; 2], [u32; 2])> = if side == 0 {
                let r = probe::region(info.size, info.mips);
                vec![(r.mip, r.at, r.size)]
            } else {
                let fits = |m: &u32| probe::mip_size(info.size, *m).into_iter().max() <= Some(side);
                let first = (0..info.mips).find(fits).unwrap_or(info.mips - 1);
                (first..info.mips).map(|m| (m, [0, 0], probe::mip_size(info.size, m))).collect()
            };
            // Each starts on a multiple of ALIGN of its own.
            let sizes: Option<Vec<u64>> = parts.iter().map(|p| probe::bytes(info.format, p.2[0], p.2[1])).collect();
            let Some(sizes) = sizes else { continue };
            let all = sizes.iter().map(|s| s.next_multiple_of(ALIGN)).sum();
            let Some(mut to) = self.spend(all) else { continue };
            let mut mips = Vec::new();
            let mut copies = Vec::new();
            for ((mip, at, size), bytes) in parts.iter().zip(&sizes) {
                mips.push((to, *bytes));
                copies.push(MipPart { mip: view.first_mip + mip, at: *at, size: *size, to });
                to += bytes.next_multiple_of(ALIGN);
            }
            self.coming.push(Coming::Image { image: id, probe: side == 0, first_mip: parts[0].0, mips });
            plan.pictures.push(Picture { image: view.image, layout, layer: view.layer, parts: copies });
        }
        self.images = later;
        // One texture seen through two views is turned once for each, one after the other.
        let mut seen = std::collections::HashSet::new();
        plan.pictures.retain(|p| seen.insert((p.image.as_raw(), p.layer)));
    }

    /// The answer, once every copy has arrived.
    pub fn answer(mut self) -> (Scene, Vec<Content>, Done, Landing, HashMap<u32, vk::CommandPool>) {
        let landing = &self.landing;
        let bytes = |s: &Source| match s {
            Source::Here(b) => b.to_vec(),
            Source::Landed { at, size } => landing.bytes(*at, *size).to_vec(),
            Source::Missing => Vec::new(),
        };
        self.scene.blocks = self.sources.iter().map(|s| Block(bytes(s))).collect();
        expand(&mut self.scene, &self.indirect);
        let contents = self
            .coming
            .iter()
            .map(|c| match c {
                Coming::Slice(slice, at) => Content::Slice { slice: *slice, bytes: landing.bytes(*at, slice.size).to_vec() },
                Coming::Image { image, probe, first_mip, mips } => {
                    let mips = mips.iter().map(|(at, size)| landing.bytes(*at, *size).to_vec()).collect();
                    Content::Image { image: *image, probe: *probe, first_mip: *first_mip, mips }
                }
            })
            .collect();
        self.done.cost_us = self.cost.as_micros().min(u128::from(u32::MAX)) as u32;
        (self.scene, contents, self.done, self.landing, self.pools)
    }

    pub fn failed(self) -> (Landing, HashMap<u32, vk::CommandPool>) {
        (self.landing, self.pools)
    }
}

/// Puts the draws whose numbers lay in a buffer in the place of the command that made them.
fn expand(scene: &mut Scene, indirect: &[Indirect]) {
    if indirect.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(scene.draws.len());
    let mut next = indirect.iter().peekable();
    for (i, draw) in std::mem::take(&mut scene.draws).into_iter().enumerate() {
        let Some(n) = next.next_if(|n| n.draw == i) else {
            out.push(draw);
            continue;
        };
        let args = scene.blocks[n.block as usize].0.as_slice();
        let per_instance = |slot: u32| scene.pipelines[draw.pipeline as usize].bindings.iter().any(|b| b.slot == slot && b.per_instance);
        for k in 0..n.draws as usize {
            let word = |w: usize| args.get(k * n.stride as usize + w * 4..).and_then(|b| b.first_chunk::<4>()).map_or(0, |b| u32::from_le_bytes(*b));
            let mut d = draw.clone();
            (d.count, d.instances, d.first) = (word(0), word(1), word(2));
            (d.vertex_offset, d.first_instance) = if n.indexed { (word(3) as i32, word(4)) } else { (0, word(3)) };
            if d.count == 0 || d.instances == 0 {
                continue;
            }
            let skip = |s: &mut BufferSlice, by: i64| {
                let at = s.offset.checked_add_signed(by).unwrap_or(s.offset);
                s.size = s.size.saturating_sub(at.saturating_sub(s.offset));
                s.offset = at;
                s.block = s.block.filter(|_| by == 0);
            };
            for b in &mut d.vertices {
                let first = match (per_instance(b.slot), n.indexed) {
                    (true, _) => i64::from(d.first_instance),
                    (false, true) => i64::from(d.vertex_offset),
                    (false, false) => i64::from(d.first),
                };
                skip(&mut b.slice, first * i64::from(b.stride));
            }
            if let Some((s, wide)) = &mut d.indices {
                let width = if *wide { 4 } else { 2 };
                skip(s, i64::from(d.first) * width);
                s.size = s.size.min(u64::from(d.count) * width as u64);
            }
            out.push(d);
        }
    }
    scene.draws = out;
}

/// One frame has ended and the next begins.
pub fn turn(d: &Device) {
    if !d.busy.load(Ordering::Acquire) {
        return;
    }
    let mut phase = held(&d.phase);
    *phase = match std::mem::replace(&mut *phase, Phase::Idle) {
        Phase::Armed { shows: 0 | 1, taking } => Phase::Taking(taking),
        Phase::Armed { shows, taking } => Phase::Armed { shows: shows - 1, taking },
        Phase::Taking(t) => {
            finished(d);
            Phase::Finished(t)
        }
        p => p,
    };
    d.bell.notify_all();
}

/// Stops looking at command buffers.
pub fn finished(d: &Device) {
    d.watching.store(false, Ordering::Release);
    d.busy.store(false, Ordering::Release);
    d.tables.recordings.clear();
}

/// Starts looking at command buffers.
pub fn arm(d: &Device, filter: Arc<Filter>, taking: Box<Taking>) {
    let mut phase = held(&d.phase);
    d.tables.recordings.clear();
    *held(&d.filter) = filter;
    *phase = Phase::Armed { shows: 2, taking };
    d.watching.store(true, Ordering::Release);
    d.busy.store(true, Ordering::Release);
}

/// For a program without a window: whether this batch was filled under watch and draws something,
/// and so can stand for a frame.
pub fn whole(d: &Device, commands: &[vk::CommandBuffer]) -> bool {
    let draws = |r: &mut Recording| r.events.iter().any(|e| matches!(e, Event::Draw(_) | Event::Run(_)));
    let seen: Vec<Option<bool>> = commands.iter().map(|c| d.tables.recordings.with(c.as_raw(), draws)).collect();
    seen.iter().all(Option::is_some) && seen.contains(&Some(true))
}
