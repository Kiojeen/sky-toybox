//! What a command buffer will draw. Only filled while the app waits for a frame.

use ash::vk;
use capture::Pass;
use std::sync::Arc;

use crate::sets::Set;

/// Whose draws are looked at, as a sorted list of vertex shaders.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Filter {
    #[default]
    Nothing,
    All,
    Only(Vec<u64>),
}

impl Filter {
    pub fn has(&self, shader: u64) -> bool {
        match self {
            Self::Nothing => false,
            Self::All => true,
            Self::Only(list) => list.binary_search(&shader).is_ok(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VertexBuffer {
    pub buffer: vk::Buffer,
    pub offset: u64,
    pub size: u64,
    /// Given with the buffer instead of with the pipeline.
    pub stride: Option<u32>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct IndexBuffer {
    pub buffer: vk::Buffer,
    pub offset: u64,
    pub size: u64,
    pub ty: vk::IndexType,
}

#[derive(Clone)]
pub enum BoundSet {
    Set { set: vk::DescriptorSet, offsets: Vec<u32> },
    /// Written into the command buffer itself.
    Pushed(Arc<Set>),
}

/// Parts of the state are shared between draws until one of them changes.
#[derive(Clone, Default)]
pub struct State {
    pub pipeline: vk::Pipeline,
    /// The pipeline's draws are looked at.
    wanted: bool,
    pub vertices: Arc<Vec<VertexBuffer>>,
    pub indices: Option<IndexBuffer>,
    pub sets: Arc<Vec<Option<BoundSet>>>,
    pub push: Arc<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Count {
    Direct { count: u32, first: u32, vertex_offset: i32, instances: u32, first_instance: u32 },
    /// The numbers lie in a buffer.
    Indirect { buffer: vk::Buffer, offset: u64, draws: u32, stride: u32 },
}

pub struct Drawn {
    pub state: State,
    pub indexed: bool,
    pub count: Count,
}

pub enum Event {
    Pass(Pass),
    Draw(Box<Drawn>),
    /// Runs secondary command buffers.
    Run(Vec<vk::CommandBuffer>),
}

/// More draws than any frame has; a guard for memory.
const MOST: usize = 200_000;

pub struct Recording {
    filter: Arc<Filter>,
    state: State,
    /// Subpasses of the running pass still to come.
    later: std::collections::VecDeque<Pass>,
    pub events: Vec<Event>,
    /// Draws of shaders nobody asked about.
    pub left_out: u32,
    /// Draws whose number of draws only the graphics card knows.
    pub uncounted: u32,
}

impl Recording {
    pub fn new(filter: Arc<Filter>) -> Self {
        Self { filter, state: State::default(), later: Default::default(), events: Vec::new(), left_out: 0, uncounted: 0 }
    }

    pub fn pipeline(&mut self, pipeline: vk::Pipeline, vertex: u64) {
        self.state.pipeline = pipeline;
        self.state.wanted = self.filter.has(vertex);
    }

    pub fn vertices(&mut self, first: u32, buffers: impl Iterator<Item = VertexBuffer>) {
        let v = Arc::make_mut(&mut self.state.vertices);
        for (i, b) in buffers.enumerate() {
            let at = first as usize + i;
            if at >= 64 {
                return;
            }
            if v.len() <= at {
                v.resize(at + 1, VertexBuffer::default());
            }
            v[at] = b;
        }
    }

    pub fn indices(&mut self, b: IndexBuffer) {
        self.state.indices = Some(b);
    }

    pub fn set(&mut self, at: u32, set: BoundSet) {
        let at = at as usize;
        if at >= 32 {
            return;
        }
        let v = Arc::make_mut(&mut self.state.sets);
        if v.len() <= at {
            v.resize(at + 1, None);
        }
        v[at] = Some(set);
    }

    /// The set pushed at `at` so far, to write more of it.
    pub fn pushed(&self, at: u32) -> Option<Set> {
        match self.state.sets.get(at as usize) {
            Some(Some(BoundSet::Pushed(s))) => Some((**s).clone()),
            _ => None,
        }
    }

    pub fn push(&mut self, offset: u32, bytes: &[u8]) {
        let (at, end) = (offset as usize, offset as usize + bytes.len());
        if end > 4096 {
            return;
        }
        let p = Arc::make_mut(&mut self.state.push);
        if p.len() < end {
            p.resize(end, 0);
        }
        p[at..end].copy_from_slice(bytes);
    }

    pub fn pass(&mut self, pass: Pass) {
        self.later.clear();
        self.events.push(Event::Pass(pass));
    }

    /// A pass with its subpasses, of which the first begins.
    pub fn passes(&mut self, subpasses: Vec<Pass>) {
        self.later = subpasses.into();
        self.next_subpass();
    }

    pub fn next_subpass(&mut self) {
        let pass = self.later.pop_front().unwrap_or_default();
        self.events.push(Event::Pass(pass));
    }

    pub fn run(&mut self, others: &[vk::CommandBuffer]) {
        self.events.push(Event::Run(others.to_vec()));
    }

    pub fn draw(&mut self, indexed: bool, count: Count) {
        if !self.state.wanted {
            self.left_out += 1;
            return;
        }
        let nothing = match count {
            Count::Direct { count, instances, .. } => count == 0 || instances == 0,
            Count::Indirect { draws, .. } => draws == 0,
        };
        if !nothing && self.events.len() < MOST {
            self.events.push(Event::Draw(Box::new(Drawn { state: self.state.clone(), indexed, count })));
        }
    }

    pub fn draw_uncounted(&mut self) {
        if self.state.wanted {
            self.uncounted += 1;
        } else {
            self.left_out += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::vk::Handle;

    const ONE: Count = Count::Direct { count: 3, first: 0, vertex_offset: 0, instances: 1, first_instance: 0 };

    fn draws(r: &Recording) -> Vec<&Drawn> {
        r.events.iter().filter_map(|e| if let Event::Draw(d) = e { Some(&**d) } else { None }).collect()
    }

    #[test]
    fn a_draw_keeps_the_state_it_was_made_with() {
        let mut r = Recording::new(Arc::new(Filter::Only(vec![5, 9])));
        r.pipeline(vk::Pipeline::from_raw(1), 9);
        r.push(4, &[1, 2]);
        r.draw(false, ONE);
        r.push(4, &[3]);
        r.vertices(1, [VertexBuffer { size: 7, ..Default::default() }].into_iter());
        r.draw(false, ONE);
        r.pipeline(vk::Pipeline::from_raw(2), 6);
        r.draw(false, ONE);
        r.pipeline(vk::Pipeline::from_raw(1), 5);
        r.draw(false, Count::Direct { count: 0, first: 0, vertex_offset: 0, instances: 1, first_instance: 0 });
        let d = draws(&r);
        assert_eq!((d.len(), r.left_out), (2, 1), "shader 6 was not asked for, and the empty draw draws nothing");
        assert_eq!((d[0].state.push.as_slice(), d[1].state.push.as_slice()), ([0, 0, 0, 0, 1, 2].as_slice(), [0, 0, 0, 0, 3, 2].as_slice()));
        assert_eq!((d[0].state.vertices.len(), d[1].state.vertices.len()), (0, 2));
    }
}
