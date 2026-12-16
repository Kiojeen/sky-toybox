//! The messages. Shaders are named by [`crate::shader_hash`], buffers and textures by a number
//! the layer gives each one when it is made and never uses again, formats by Vulkan's numbers.

use crate::wire::{Broken, Read, Reader, Writer};

pub const MAGIC: u32 = u32::from_le_bytes(*b"TBLV");
pub const VERSION: u16 = 2;
/// Magic, version, kind, length.
pub const HEADER: usize = 16;
/// No message may be larger. The layer keeps its answers far below this.
pub const LARGEST: u64 = 256 << 20;

/// Sent once by the layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hello {
    /// File name of the program, without its folder.
    pub program: String,
    /// The graphics card.
    pub device: String,
    /// Vulkan version the program asked for.
    pub api: u32,
}

/// Whose draws to report.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Which {
    /// As the last ask on this connection said; nothing before the first that says.
    #[default]
    Same,
    /// Every draw. For programs of our own.
    All,
    /// Only those whose vertex shader is in the list. Nothing else is looked at.
    Only(Vec<u64>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub id: u32,
    pub draws: Which,
    /// Parts of buffers to send the next time something is drawn from them.
    pub slices: Vec<(u64, u64, u64)>,
    pub images: Vec<ImageAsk>,
    /// Vertex shaders whose code is wanted.
    pub shaders: Vec<u64>,
    /// Bytes of buffers and textures to send at most; what does not fit has to be asked for again.
    pub budget: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageAsk {
    pub image: u64,
    /// 0 for the few texels of [`crate::probe`], else the longest side of the largest mip to send.
    pub side: u32,
}

/// One frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub ask: u32,
    /// Frames shown since the program started.
    pub frame: u64,
    /// The window, or zero when the program draws into pictures only.
    pub screen: [u32; 2],
    pub passes: Vec<Pass>,
    pub pipelines: Vec<Pipeline>,
    /// Constant and storage blocks, and data the program writes anew each frame, as they were
    /// when the frame was sent off.
    pub blocks: Vec<Block>,
    pub images: Vec<ImageInfo>,
    /// In drawing order.
    pub draws: Vec<Draw>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block(pub Vec<u8>);

/// Where draws went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pass {
    pub size: [u32; 2],
    pub colour: Vec<u32>,
    /// 0 without a depth buffer.
    pub depth: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pipeline {
    pub vertex: u64,
    /// 0 without a fragment shader.
    pub fragment: u64,
    /// `VkPrimitiveTopology`.
    pub topology: u8,
    pub blends: bool,
    /// `VkBlendFactor` of the colour drawn and of what is there, when it blends.
    pub factors: [u8; 2],
    pub depth_test: bool,
    pub depth_write: bool,
    pub bindings: Vec<VertexBinding>,
    pub attributes: Vec<Attribute>,
    /// Specialisation constants of the vertex shader.
    pub constants: Vec<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VertexBinding {
    pub slot: u32,
    pub stride: u32,
    pub per_instance: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Attribute {
    pub location: u32,
    pub slot: u32,
    pub format: u32,
    pub offset: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageInfo {
    /// Counts views, so a part of a texture that is bound by itself has its own number.
    pub image: u64,
    pub format: u32,
    pub size: [u32; 2],
    pub mips: u32,
    /// The layer can copy from it.
    pub readable: bool,
}

/// Part of a buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BufferSlice {
    pub buffer: u64,
    pub offset: u64,
    pub size: u64,
    /// Grows when the program writes to this part, so what was sent before can be kept.
    pub serial: u64,
    /// Its first bytes are already here, in [`Scene::blocks`]. An empty block did not fit.
    pub block: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draw {
    pub pass: u32,
    pub pipeline: u32,
    pub vertices: Vec<Binding>,
    /// With `true` for 32-bit indices.
    pub indices: Option<(BufferSlice, bool)>,
    /// Vertices or indices.
    pub count: u32,
    pub first: u32,
    pub vertex_offset: i32,
    pub instances: u32,
    pub first_instance: u32,
    pub bound: Vec<Bound>,
    /// Push constants, in [`Scene::blocks`].
    pub push: Option<u32>,
}

/// A vertex buffer as a draw has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Binding {
    pub slot: u32,
    pub stride: u32,
    /// Starts at the draw's vertex 0, so index values count from here: the vertex offset, the
    /// first vertex or the first instance is already in it. Runs to the end of what is bound;
    /// a block that comes with it holds only the part the draw is likely to read.
    pub slice: BufferSlice,
}

/// Something a shader can read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bound {
    pub set: u8,
    pub binding: u16,
    /// Within an array.
    pub element: u16,
    pub what: Resource,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resource {
    Slice(BufferSlice),
    /// Index into [`Scene::images`].
    Image(u32),
}

/// Something that was asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Slice { slice: BufferSlice, bytes: Vec<u8> },
    /// Tightly packed mips from `first_mip` down, of layer 0; or the probe.
    Image { image: u64, probe: bool, first_mip: u32, mips: Vec<Vec<u8>> },
    Shader { hash: u64, code: Vec<u32> },
}

/// The end of an answer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Done {
    pub ask: u32,
    /// No frame came: the program is paused, loading or hidden.
    pub idle: bool,
    /// Time the program's own threads spent in the layer for this answer, in microseconds.
    pub cost_us: u32,
    /// Bytes copied on the graphics card.
    pub copied: u64,
    /// Command lists of the frame that were filled before the layer was watching.
    pub unseen: u32,
    /// Draws left out because of [`Ask::draws`].
    pub left_out: u32,
    /// Draws whose arguments only the graphics card knows.
    pub indirect: u32,
    /// Things asked for that did not fit the budget.
    pub waiting: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Hello(Hello),
    Ask(Ask),
    Scene(Box<Scene>),
    Content(Content),
    Done(Done),
}

impl Message {
    fn kind(&self) -> u16 {
        match self {
            Self::Hello(_) => 1,
            Self::Ask(_) => 2,
            Self::Scene(_) => 3,
            Self::Content(_) => 4,
            Self::Done(_) => 5,
        }
    }

    /// The message with its header.
    pub fn pack(&self) -> Vec<u8> {
        let mut w = Writer(Vec::with_capacity(256));
        w.u32(MAGIC);
        w.u16(VERSION);
        w.u16(self.kind());
        w.u64(0);
        match self {
            Self::Hello(m) => {
                w.text(&m.program);
                w.text(&m.device);
                w.u32(m.api);
            }
            Self::Ask(m) => write_ask(&mut w, m),
            Self::Scene(m) => write_scene(&mut w, m),
            Self::Content(m) => write_content(&mut w, m),
            Self::Done(m) => {
                w.u32(m.ask);
                w.flag(m.idle);
                w.u32(m.cost_us);
                w.u64(m.copied);
                w.u32(m.unseen);
                w.u32(m.left_out);
                w.u32(m.indirect);
                w.u32(m.waiting);
            }
        }
        let len = (w.0.len() - HEADER) as u64;
        w.0[8..16].copy_from_slice(&len.to_le_bytes());
        w.0
    }

    /// Kind and length from a header.
    pub fn header(bytes: &[u8; HEADER]) -> Read<(u16, u64)> {
        let mut r = Reader(bytes);
        let magic = r.u32()?;
        if magic != MAGIC {
            return Err(Broken::Value("sender", u64::from(magic)));
        }
        let version = r.u16()?;
        if version != VERSION {
            return Err(Broken::Value("version", u64::from(version)));
        }
        let (kind, len) = (r.u16()?, r.u64()?);
        if len > LARGEST {
            return Err(Broken::Size(len));
        }
        Ok((kind, len))
    }

    /// What follows a header.
    pub fn unpack(kind: u16, body: &[u8]) -> Read<Self> {
        let mut r = Reader(body);
        let out = match kind {
            1 => Self::Hello(Hello { program: r.text()?, device: r.text()?, api: r.u32()? }),
            2 => Self::Ask(read_ask(&mut r)?),
            3 => Self::Scene(Box::new(read_scene(&mut r)?)),
            4 => Self::Content(read_content(&mut r)?),
            5 => Self::Done(Done {
                ask: r.u32()?,
                idle: r.flag()?,
                cost_us: r.u32()?,
                copied: r.u64()?,
                unseen: r.u32()?,
                left_out: r.u32()?,
                indirect: r.u32()?,
                waiting: r.u32()?,
            }),
            k => return Err(Broken::Value("kind", u64::from(k))),
        };
        r.end()?;
        Ok(out)
    }
}

fn write_ask(w: &mut Writer, m: &Ask) {
    w.u32(m.id);
    match &m.draws {
        Which::Same => w.u8(0),
        Which::All => w.u8(1),
        Which::Only(list) => {
            w.u8(2);
            w.list(list, |w, h| w.u64(*h));
        }
    }
    w.list(&m.slices, |w, (b, o, s)| {
        w.u64(*b);
        w.u64(*o);
        w.u64(*s);
    });
    w.list(&m.images, |w, i| {
        w.u64(i.image);
        w.u32(i.side);
    });
    w.list(&m.shaders, |w, h| w.u64(*h));
    w.u64(m.budget);
}

fn read_ask(r: &mut Reader) -> Read<Ask> {
    Ok(Ask {
        id: r.u32()?,
        draws: match r.u8()? {
            0 => Which::Same,
            1 => Which::All,
            2 => Which::Only(r.list(8, |r| r.u64())?),
            v => return Err(Broken::Value("choice of draws", u64::from(v))),
        },
        slices: r.list(24, |r| Ok((r.u64()?, r.u64()?, r.u64()?)))?,
        images: r.list(12, |r| Ok(ImageAsk { image: r.u64()?, side: r.u32()? }))?,
        shaders: r.list(8, |r| r.u64())?,
        budget: r.u64()?,
    })
}

fn write_slice(w: &mut Writer, s: &BufferSlice) {
    w.u64(s.buffer);
    w.u64(s.offset);
    w.u64(s.size);
    w.u64(s.serial);
    w.u32(s.block.unwrap_or(u32::MAX));
}

fn read_slice(r: &mut Reader) -> Read<BufferSlice> {
    Ok(BufferSlice {
        buffer: r.u64()?,
        offset: r.u64()?,
        size: r.u64()?,
        serial: r.u64()?,
        block: Some(r.u32()?).filter(|b| *b != u32::MAX),
    })
}

/// Bytes a [`BufferSlice`] takes.
const SLICE: usize = 36;

fn write_scene(w: &mut Writer, m: &Scene) {
    w.u32(m.ask);
    w.u64(m.frame);
    w.u32(m.screen[0]);
    w.u32(m.screen[1]);
    w.list(&m.passes, |w, p| {
        w.u32(p.size[0]);
        w.u32(p.size[1]);
        w.list(&p.colour, |w, c| w.u32(*c));
        w.u32(p.depth);
    });
    w.list(&m.pipelines, |w, p| {
        w.u64(p.vertex);
        w.u64(p.fragment);
        w.u8(p.topology);
        w.flag(p.blends);
        w.u8(p.factors[0]);
        w.u8(p.factors[1]);
        w.flag(p.depth_test);
        w.flag(p.depth_write);
        w.list(&p.bindings, |w, b| {
            w.u32(b.slot);
            w.u32(b.stride);
            w.flag(b.per_instance);
        });
        w.list(&p.attributes, |w, a| {
            w.u32(a.location);
            w.u32(a.slot);
            w.u32(a.format);
            w.u32(a.offset);
        });
        w.list(&p.constants, |w, (id, v)| {
            w.u32(*id);
            w.u32(*v);
        });
    });
    w.list(&m.blocks, |w, b| w.bytes(&b.0));
    w.list(&m.images, |w, i| {
        w.u64(i.image);
        w.u32(i.format);
        w.u32(i.size[0]);
        w.u32(i.size[1]);
        w.u32(i.mips);
        w.flag(i.readable);
    });
    w.list(&m.draws, |w, d| {
        w.u32(d.pass);
        w.u32(d.pipeline);
        w.list(&d.vertices, |w, b| {
            w.u32(b.slot);
            w.u32(b.stride);
            write_slice(w, &b.slice);
        });
        w.option(&d.indices, |w, (s, wide)| {
            write_slice(w, s);
            w.flag(*wide);
        });
        w.u32(d.count);
        w.u32(d.first);
        w.i32(d.vertex_offset);
        w.u32(d.instances);
        w.u32(d.first_instance);
        w.list(&d.bound, |w, b| {
            w.u8(b.set);
            w.u16(b.binding);
            w.u16(b.element);
            match &b.what {
                Resource::Slice(s) => {
                    w.u8(0);
                    write_slice(w, s);
                }
                Resource::Image(i) => {
                    w.u8(1);
                    w.u32(*i);
                }
            }
        });
        w.option(&d.push, |w, p| w.u32(*p));
    });
}

fn read_scene(r: &mut Reader) -> Read<Scene> {
    let scene = Scene {
        ask: r.u32()?,
        frame: r.u64()?,
        screen: [r.u32()?, r.u32()?],
        passes: r.list(16, |r| Ok(Pass { size: [r.u32()?, r.u32()?], colour: r.list(4, |r| r.u32())?, depth: r.u32()? }))?,
        pipelines: r.list(32, read_pipeline)?,
        blocks: r.list(8, |r| Ok(Block(r.bytes()?.to_vec())))?,
        images: r.list(25, |r| {
            Ok(ImageInfo { image: r.u64()?, format: r.u32()?, size: [r.u32()?, r.u32()?], mips: r.u32()?, readable: r.flag()? })
        })?,
        draws: r.list(38, read_draw)?,
    };
    // Everything that points into another list points at something.
    let fits = |i: Option<u32>, n: usize| i.is_none_or(|i| (i as usize) < n);
    let slice = |s: &BufferSlice| fits(s.block, scene.blocks.len());
    for d in &scene.draws {
        let good = fits(Some(d.pass), scene.passes.len())
            && fits(Some(d.pipeline), scene.pipelines.len())
            && fits(d.push, scene.blocks.len())
            && d.vertices.iter().all(|b| slice(&b.slice))
            && d.indices.iter().all(|(s, _)| slice(s))
            && d.bound.iter().all(|b| match &b.what {
                Resource::Slice(s) => slice(s),
                Resource::Image(i) => fits(Some(*i), scene.images.len()),
            });
        if !good {
            return Err(Broken::Value("reference", u64::from(d.pipeline)));
        }
    }
    Ok(scene)
}

fn read_pipeline(r: &mut Reader) -> Read<Pipeline> {
    Ok(Pipeline {
        vertex: r.u64()?,
        fragment: r.u64()?,
        topology: r.u8()?,
        blends: r.flag()?,
        factors: [r.u8()?, r.u8()?],
        depth_test: r.flag()?,
        depth_write: r.flag()?,
        bindings: r.list(9, |r| Ok(VertexBinding { slot: r.u32()?, stride: r.u32()?, per_instance: r.flag()? }))?,
        attributes: r.list(16, |r| Ok(Attribute { location: r.u32()?, slot: r.u32()?, format: r.u32()?, offset: r.u32()? }))?,
        constants: r.list(8, |r| Ok((r.u32()?, r.u32()?)))?,
    })
}

fn read_draw(r: &mut Reader) -> Read<Draw> {
    Ok(Draw {
        pass: r.u32()?,
        pipeline: r.u32()?,
        vertices: r.list(8 + SLICE, |r| Ok(Binding { slot: r.u32()?, stride: r.u32()?, slice: read_slice(r)? }))?,
        indices: r.option(|r| Ok((read_slice(r)?, r.flag()?)))?,
        count: r.u32()?,
        first: r.u32()?,
        vertex_offset: r.i32()?,
        instances: r.u32()?,
        first_instance: r.u32()?,
        bound: r.list(10, |r| {
            Ok(Bound {
                set: r.u8()?,
                binding: r.u16()?,
                element: r.u16()?,
                what: match r.u8()? {
                    0 => Resource::Slice(read_slice(r)?),
                    1 => Resource::Image(r.u32()?),
                    v => return Err(Broken::Value("resource", u64::from(v))),
                },
            })
        })?,
        push: r.option(|r| r.u32())?,
    })
}

fn write_content(w: &mut Writer, m: &Content) {
    match m {
        Content::Slice { slice, bytes } => {
            w.u8(0);
            write_slice(w, slice);
            w.bytes(bytes);
        }
        Content::Image { image, probe, first_mip, mips } => {
            w.u8(1);
            w.u64(*image);
            w.flag(*probe);
            w.u32(*first_mip);
            w.list(mips, |w, m| w.bytes(m));
        }
        Content::Shader { hash, code } => {
            w.u8(2);
            w.u64(*hash);
            w.list(code, |w, c| w.u32(*c));
        }
    }
}

fn read_content(r: &mut Reader) -> Read<Content> {
    Ok(match r.u8()? {
        0 => Content::Slice { slice: read_slice(r)?, bytes: r.bytes()?.to_vec() },
        1 => Content::Image {
            image: r.u64()?,
            probe: r.flag()?,
            first_mip: r.u32()?,
            mips: r.list(8, |r| Ok(r.bytes()?.to_vec()))?,
        },
        2 => Content::Shader { hash: r.u64()?, code: r.list(4, |r| r.u32())? },
        v => return Err(Broken::Value("content", u64::from(v))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<Message> {
        let slice = BufferSlice { buffer: 9, offset: 256, size: 64, serial: 3, block: Some(0) };
        vec![
            Message::Hello(Hello { program: "a.exe".into(), device: "Card".into(), api: 7 }),
            Message::Ask(Ask {
                id: 4,
                draws: Which::Only(vec![1, 2]),
                slices: vec![(1, 2, 3)],
                images: vec![ImageAsk { image: 5, side: 512 }],
                shaders: vec![8],
                budget: 1 << 20,
            }),
            Message::Scene(Box::new(Scene {
                ask: 4,
                frame: 99,
                screen: [1920, 1080],
                passes: vec![Pass { size: [1920, 1080], colour: vec![97], depth: 126 }],
                pipelines: vec![Pipeline {
                    vertex: 1,
                    fragment: 2,
                    topology: 3,
                    depth_test: true,
                    bindings: vec![VertexBinding { slot: 0, stride: 16, per_instance: false }],
                    attributes: vec![Attribute { location: 0, slot: 0, format: 106, offset: 0 }],
                    constants: vec![(0, 1)],
                    ..Default::default()
                }],
                blocks: vec![Block(vec![1, 2, 3])],
                images: vec![ImageInfo { image: 5, format: 145, size: [64, 64], mips: 7, readable: true }],
                draws: vec![Draw {
                    vertices: vec![Binding { slot: 0, stride: 16, slice }],
                    indices: Some((slice, false)),
                    count: 3,
                    vertex_offset: -2,
                    instances: 1,
                    bound: vec![
                        Bound { set: 0, binding: 2, element: 0, what: Resource::Slice(slice) },
                        Bound { set: 0, binding: 8, element: 0, what: Resource::Image(0) },
                    ],
                    push: Some(0),
                    ..Default::default()
                }],
            })),
            Message::Content(Content::Slice { slice: BufferSlice { block: None, ..slice }, bytes: vec![5; 64] }),
            Message::Content(Content::Image { image: 5, probe: true, first_mip: 2, mips: vec![vec![1; 16]] }),
            Message::Content(Content::Shader { hash: 8, code: vec![1, 2, 3] }),
            Message::Done(Done { ask: 4, cost_us: 120, copied: 64, ..Default::default() }),
        ]
    }

    fn unpack(bytes: &[u8]) -> Read<Message> {
        let (kind, len) = Message::header(bytes.first_chunk().ok_or(Broken::Short)?)?;
        let body = bytes.get(HEADER..HEADER + len as usize).ok_or(Broken::Short)?;
        Message::unpack(kind, body)
    }

    #[test]
    fn messages_come_back_as_they_went() {
        for m in samples() {
            assert_eq!(unpack(&m.pack()), Ok(m));
        }
    }

    /// Cut short anywhere, or with any one byte changed, a message is read or refused but
    /// never panics and never makes room for what it does not hold.
    #[test]
    fn damaged_messages_are_refused() {
        for m in samples() {
            let good = m.pack();
            for n in 0..good.len() {
                assert!(unpack(&good[..n]).is_err(), "{n}");
                for v in [0, 1, 0x7f, 0xff] {
                    let mut bad = good.clone();
                    bad[n] = v;
                    let _ = unpack(&bad);
                }
            }
        }
    }

    #[test]
    fn a_draw_cannot_point_outside_its_scene() {
        let mut scene = Scene { draws: vec![Draw::default()], ..Default::default() };
        assert!(unpack(&Message::Scene(Box::new(scene.clone())).pack()).is_err());
        scene.passes.push(Pass::default());
        scene.pipelines.push(Pipeline::default());
        assert!(unpack(&Message::Scene(Box::new(scene.clone())).pack()).is_ok());
        scene.draws[0].push = Some(0);
        assert!(unpack(&Message::Scene(Box::new(scene)).pack()).is_err());
    }

    #[test]
    fn other_versions_are_refused() {
        let mut m = Message::Done(Done::default()).pack();
        m[4] = 200;
        assert_eq!(unpack(&m), Err(Broken::Value("version", 200)));
    }
}
