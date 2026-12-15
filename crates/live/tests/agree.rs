//! The app's shader interpreter against the graphics card, on the game's own vertex shaders.

mod card;

use ash::vk;
use card::{Card, Given, Reads, code, instructions};
use live::shaders::files;
use live::spirv::{LANES, Shader, Where};

/// The same module, writing each vertex's position to a buffer as well. `None` when it has no
/// position to write.
fn with_feedback(code: &[u32]) -> Option<Vec<u32>> {
    const CAPABILITY: u32 = 17;
    const ENTRY: u32 = 15;
    const MODE: u32 = 16;
    const VARIABLE: u32 = 59;
    const POINTER: u32 = 32;
    let op = |op: u32, rest: &[u32]| [&[(rest.len() as u32 + 1) << 16 | op], rest].concat();
    let all: Vec<(u32, &[u32])> = instructions(code).collect();
    let main = all.iter().find(|i| i.0 == ENTRY)?.1[1];
    // `BuiltIn Position`, on a member of a block or on a variable of its own.
    let member = all.iter().find(|(o, a)| *o == 72 && a.len() == 4 && a[2] == 11 && a[3] == 0).map(|i| (i.1[0], i.1[1]));
    let (variable, offset) = match member {
        Some((block, n)) => {
            let pointer = all.iter().find(|(o, a)| *o == POINTER && a[1] == 3 && a[2] == block)?.1[0];
            (all.iter().find(|(o, a)| *o == VARIABLE && a[0] == pointer)?.1[1], op(72, &[block, n, 35, 0]))
        }
        None => {
            let v = all.iter().find(|(o, a)| *o == 71 && a.len() == 3 && a[1] == 11 && a[2] == 0)?.1[0];
            (v, op(71, &[v, 35, 0]))
        }
    };
    let mut out = code[..5].to_vec();
    let (mut able, mut decorated) = (false, false);
    for (o, a) in &all {
        if *o != CAPABILITY && !able {
            out.extend(op(CAPABILITY, &[53]));
            able = true;
        }
        if matches!(o, 71 | 72) && !decorated {
            out.extend([offset.clone(), op(71, &[variable, 36, 0]), op(71, &[variable, 37, 16])].concat());
            decorated = true;
        }
        out.extend(op(*o, a));
        if *o == ENTRY {
            out.extend(op(MODE, &[main, 11]));
        }
    }
    Some(out)
}

/// Numbers that look like data: small, and never zero.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        0.1 + (self.0 >> 12) as f32 / (1 << 20) as f32 * 1.5
    }
}

#[test]
fn the_interpreter_and_the_card_put_vertices_in_the_same_places() {
    let Some(root) = data::testing::game_root("the_interpreter_and_the_card_put_vertices_in_the_same_places") else { return };
    let Some(card) = Card::open(true) else {
        eprintln!("SKIPPED: no card that writes vertices back");
        return;
    };
    let assets = data::game::install::resolve_assets_dir(&root);
    let vertex: Vec<_> = files(&assets).into_iter().filter(|f| f.to_string_lossy().ends_with("13f.win.vs.spv")).collect();
    let blanks = card.blanks();
    let mut dice = Dice(7);
    const BLOCK: usize = 64 << 10;
    let block: Vec<f32> = (0..BLOCK / 4).map(|_| dice.roll()).collect();
    let block_bytes: Vec<u8> = block.iter().flat_map(|f| f.to_le_bytes()).collect();
    let constants = card.buffer(BLOCK as u64, vk::BufferUsageFlags::UNIFORM_BUFFER | vk::BufferUsageFlags::STORAGE_BUFFER, true);
    constants.write(0, &block_bytes);
    let out = card.buffer((LANES * 16) as u64, vk::BufferUsageFlags::TRANSFORM_FEEDBACK_BUFFER_EXT, true);
    let data = card.buffer((LANES * 16 * 32) as u64, vk::BufferUsageFlags::VERTEX_BUFFER, true);
    let (mut same, mut skipped, mut wrong) = (0, 0, Vec::new());
    for f in &vertex {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let code = code(f);
        // A loop over made-up numbers could hang the card. Few shaders have one.
        let loops = instructions(&code).any(|(o, _)| o == 246);
        let (Ok(shader), Some(patched)) = (Shader::new(&code, &[]), with_feedback(&code)) else {
            skipped += 1;
            continue;
        };
        if loops || shader.inputs().len() > 32 {
            skipped += 1;
            continue;
        }
        let mut machine = shader.machine();
        let mut attributes = Vec::new();
        for (i, port) in shader.inputs().iter().enumerate() {
            for lane in 0..LANES {
                let v: [u32; 4] = std::array::from_fn(|_| if port.whole { (dice.roll() * 3.0) as u32 } else { dice.roll().to_bits() });
                machine.set_input(i, lane, v);
                data.write((lane * 32 + i) * 16, &v.map(u32::to_le_bytes).concat());
            }
            let signed = instructions(&code).find(|(o, a)| *o == 71 && a[1] == 30 && a[2] == port.location && input(&code, a[0])).is_some_and(|(_, a)| is_signed(&code, a[0]));
            let format = match (port.whole, signed) {
                (false, _) => vk::Format::R32G32B32A32_SFLOAT,
                (_, true) => vk::Format::R32G32B32A32_SINT,
                _ => vk::Format::R32G32B32A32_UINT,
            };
            attributes.push((port.location, 0, format, i as u32 * 16));
        }
        (0..LANES).for_each(|l| machine.set_numbers(l, l as u32, 0));
        let blocks: Vec<&[u8]> = shader.blocks().iter().map(|w| if matches!(w, Where::Push) { &[][..] } else { &block_bytes }).collect();
        if machine.run(LANES, &blocks).is_err() {
            skipped += 1;
            continue;
        }
        let Some(p) = card.program(&patched, None, &[(32 * 16, false)], &attributes, false) else {
            skipped += 1;
            continue;
        };
        let sets = card.sets(&p, &|s| match s.reads {
            Reads::Texture(dim) => Given::Texture(blanks[dim as usize - 1]),
            _ => Given::Buffer(constants, BLOCK as u64),
        });
        let dynamic = vec![0; p.slots.iter().filter(|s| s.reads == Reads::Constants).count()];
        let feedback = card.feedback.as_ref().unwrap();
        card.run(|c| unsafe {
            let area = vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: 1, height: 1 } };
            card.device.cmd_begin_rendering(c, &vk::RenderingInfo::default().render_area(area).layer_count(1));
            card.device.cmd_set_viewport(c, 0, &[vk::Viewport { width: 1.0, height: 1.0, max_depth: 1.0, ..Default::default() }]);
            card.device.cmd_set_scissor(c, 0, &[area]);
            card.device.cmd_bind_pipeline(c, vk::PipelineBindPoint::GRAPHICS, p.pipeline);
            card.device.cmd_bind_descriptor_sets(c, vk::PipelineBindPoint::GRAPHICS, p.layout, 0, &sets, &dynamic);
            card.device.cmd_bind_vertex_buffers(c, 0, &[data.raw], &[0]);
            (feedback.fp().cmd_bind_transform_feedback_buffers_ext)(c, 0, 1, &out.raw, &0, &vk::WHOLE_SIZE);
            (feedback.fp().cmd_begin_transform_feedback_ext)(c, 0, 0, std::ptr::null(), std::ptr::null());
            card.device.cmd_draw(c, LANES as u32, 1, 0, 0);
            (feedback.fp().cmd_end_transform_feedback_ext)(c, 0, 0, std::ptr::null(), std::ptr::null());
            card.device.cmd_end_rendering(c);
        });
        let got: Vec<f32> = out.read(LANES * 16).as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let mut worst = 0f32;
        for l in 0..LANES {
            let (a, b) = (machine.position(l), &got[l * 4..l * 4 + 4]);
            let size = b.iter().fold(1e-3f32, |m, v| m.max(v.abs()));
            for (a, b) in a.iter().zip(b) {
                // Where one gives no number the other need not either.
                if a.is_finite() && b.is_finite() && size.is_finite() {
                    worst = worst.max((a - b).abs() / size);
                }
            }
        }
        if worst < 2e-3 { same += 1 } else { wrong.push((worst, name)) }
        unsafe { card.device.destroy_pipeline(p.pipeline, None) };
    }
    wrong.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("{same} agree, {} do not, {skipped} not tried", wrong.len());
    wrong.iter().take(40).for_each(|w| println!("{:10.4} {}", w.0, w.1));
    assert!(same > 300 && wrong.len() * 50 < same, "too many disagree");
}

/// The variable is an input.
fn input(code: &[u32], id: u32) -> bool {
    instructions(code).any(|(o, a)| o == 59 && a[1] == id && a[2] == 1)
}

fn is_signed(code: &[u32], id: u32) -> bool {
    let find = |want: u32| instructions(code).find(|(o, a)| matches!(o, 21..=23 | 32) && a[0] == want).map(|(o, a)| (o, a.to_vec()));
    let Some(pointer) = instructions(code).find(|(o, a)| *o == 59 && a[1] == id).map(|(_, a)| a[0]) else { return false };
    let mut at = find(pointer).map(|p| p.1[2]);
    while let Some(id) = at {
        match find(id) {
            Some((23, a)) => at = Some(a[1]),
            Some((21, a)) => return a[2] == 1,
            _ => return false,
        }
    }
    false
}
