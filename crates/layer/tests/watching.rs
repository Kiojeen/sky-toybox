//! Runs a program of our own under the layer and checks what comes out, word by word. The
//! program is this test itself, started again with the layer on.

mod program;

use capture::channel::{Door, Link};
use capture::{Ask, BufferSlice, Content, Done, Draw, ImageAsk, Message, Resource, Scene, Which, probe, shader_hash};
use program::{ALL, INDICES, LIFT, MIPS, SIDE, STEP, VERTEX, constants, picture, vertices};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CHILD: &str = "TOYBOX_TEST_PROGRAM";

/// Not a test of its own: the program the others start.
#[test]
fn the_program() {
    let Some(how) = std::env::var_os(CHILD) else { return };
    // Draws until whoever started it closes its input.
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        let _ = tell.send(());
    });
    let start = Instant::now();
    let go_on = || told.try_recv().is_err() && start.elapsed() < Duration::from_secs(60);
    match program::run(how == "window", go_on) {
        Some(p) => println!("picture {:016x}", p.iter().fold(7u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))),
        None => println!("no card"),
    }
}

/// The library cargo has built for this test, and a manifest beside it.
fn layer_folder() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let deps = exe.parent().unwrap();
    let name = format!("{}toybox_live{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX);
    let library = [deps.join(&name), deps.parent().unwrap().join(&name)].into_iter().find(|p| p.exists()).expect("the layer's library");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("layer");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = format!(
        r#"{{"file_format_version": "1.2.0", "layer": {{"name": "VK_LAYER_TOYBOX_live", "type": "GLOBAL", "library_path": "{}",
            "api_version": "1.4.0", "implementation_version": "1", "description": "test"}}}}"#,
        library.display().to_string().replace('\\', "\\\\")
    );
    std::fs::write(dir.join("toybox_live.json"), manifest).unwrap();
    dir
}

fn start(how: &str, layer: bool, channel: &Path) -> Child {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "the_program", "--nocapture"]).env(CHILD, how).env(capture::CHANNEL_OVERRIDE, channel);
    if layer {
        c.env("VK_ADD_LAYER_PATH", layer_folder()).env("VK_IMPLICIT_LAYER_PATH", layer_folder().join("none")).env("VK_INSTANCE_LAYERS", "VK_LAYER_TOYBOX_live");
    }
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap()
}

/// Lets the program end, and returns what it said about its last picture.
fn end(mut c: Child) -> String {
    drop(c.stdin.take());
    let out = c.wait_with_output().unwrap();
    assert!(out.status.success(), "the program failed: {}", out.status);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    // The test harness may print its own words on the same line.
    let at = text.find("picture ").or_else(|| text.find("no card")).expect("a word about the picture");
    text[at..].lines().next().unwrap().to_owned()
}

fn ask(link: &mut Link, ask: Ask) -> (Option<Scene>, Vec<Content>, Done) {
    link.send(&Message::Ask(ask)).unwrap();
    let (mut scene, mut contents) = (None, Vec::new());
    let start = Instant::now();
    loop {
        match link.receive(&|| start.elapsed() < Duration::from_secs(20)).unwrap().expect("an answer in time") {
            Message::Scene(s) => scene = Some(*s),
            Message::Content(c) => contents.push(c),
            Message::Done(d) => return (scene, contents, d),
            m => panic!("{m:?}"),
        }
    }
}

fn floats(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

fn block(s: &Scene, b: &BufferSlice) -> Vec<f32> {
    floats(&s.blocks[b.block.expect("sent along") as usize].0)
}

fn slice_at(d: &Draw, binding: u16) -> BufferSlice {
    match d.bound.iter().find(|b| b.binding == binding).map(|b| b.what) {
        Some(Resource::Slice(s)) => s,
        other => panic!("{other:?}"),
    }
}

/// The program's draws in order: index or not, count, first, vertex offset, instances, and which
/// of its things.
const DRAWS: [(bool, u32, u32, i32, u32, u32, u32); 5] =
    [(true, 6, 0, 0, 1, 0, 1), (true, 6, 0, 4, 2, 0, 2), (true, 6, 0, 0, 1, 0, 3), (true, 3, 3, 4, 1, 1, 3), (false, 3, 4, 0, 1, 0, 5)];

fn check(s: &Scene) {
    assert_eq!(s.draws.len(), DRAWS.len());
    assert_eq!(s.pipelines.len(), 1, "the other shader was not asked about");
    let p = &s.pipelines[0];
    assert_eq!((p.vertex, p.topology, p.attributes.len()), (shader_hash(&program::plain()), 3, 3));
    for (d, (indexed, count, first, vertex_offset, instances, first_instance, thing)) in s.draws.iter().zip(DRAWS) {
        assert_eq!((d.indices.is_some(), d.count, d.first, d.vertex_offset), (indexed, count, first, vertex_offset));
        assert_eq!((d.instances, d.first_instance), (instances, first_instance));
        assert_eq!(s.passes[d.pass as usize].colour, [37], "R8G8B8A8_UNORM");
        // Written by the program's own hand, at an offset given with the set.
        assert_eq!(block(s, &slice_at(d, 0)), constants(thing));
        assert_eq!(slice_at(d, 0).offset, u64::from(thing) * STEP);
        // Written by a command in the same batch.
        assert_eq!(block(s, &slice_at(d, 1)), ALL);
        assert_eq!(floats(&s.blocks[d.push.unwrap() as usize].0), [thing as f32, 0.0, 0.0, 1.0]);
        // Rewritten every frame, so sent without being asked for.
        let lift = d.vertices.iter().find(|b| b.slot == 1).unwrap();
        if thing == 2 {
            assert_eq!(block(s, &lift.slice)[..2], [0.0, LIFT]);
        }
        let v = d.vertices.iter().find(|b| b.slot == 0).unwrap();
        let start = if indexed { vertex_offset as u64 } else { u64::from(first) };
        assert_eq!((v.stride, v.slice.offset), (VERTEX as u32, 512 + start * VERTEX as u64));
        assert_eq!(v.slice.block, None, "never changes, so only sent when asked for");
        assert!(v.slice.serial > 0);
        if let Some((i, wide)) = &d.indices {
            assert_eq!((i.offset, i.size, *wide), (128 + u64::from(first) * 2, u64::from(count) * 2, false));
        }
    }
    assert_eq!(s.images.len(), 1);
    let i = s.images[0];
    assert_eq!((i.size, i.mips, i.readable), ([SIDE, SIDE], MIPS, true));
}

fn watch(how: &str) {
    let channel = std::env::temp_dir().join(format!("toybox-{}-{how}", std::process::id())).join("channel");
    let channel = if cfg!(windows) { PathBuf::from(format!(r"\\.\pipe\toybox-{}-{how}", std::process::id())) } else { channel };
    let plain = end(start(how, false, &channel));
    if plain == "no card" {
        return;
    }
    // SAFETY: the tests of this file that use the channel run one after the other.
    unsafe { std::env::set_var(capture::CHANNEL_OVERRIDE, &channel) };
    let mut door = Door::open().unwrap();
    let child = start(how, true, &channel);
    let begun = Instant::now();
    let mut link = loop {
        if let Some(l) = door.answer().unwrap() {
            break l;
        }
        assert!(begun.elapsed() < Duration::from_secs(20), "the layer never came");
    };
    let Some(Message::Hello(hello)) = link.receive(&|| true).unwrap() else { panic!("a greeting") };
    assert!(!hello.device.is_empty());

    // Before anything is asked for, nothing is looked at.
    let (scene, _, done) = ask(&mut link, Ask { id: 1, ..Default::default() });
    assert!(scene.is_none() && done.idle);

    let only = Which::Only(vec![3, shader_hash(&program::plain())]);
    let (scene, contents, done) = ask(&mut link, Ask { id: 2, draws: only, shaders: vec![shader_hash(&program::plain())], ..Default::default() });
    assert_eq!(contents, [Content::Shader { hash: shader_hash(&program::plain()), code: program::plain() }]);
    assert_eq!((done.ask, done.idle, done.left_out, done.waiting, done.unseen, done.indirect), (2, false, 1, 0, 0, 0));
    let scene = scene.unwrap();
    check(&scene);
    if how == "window" && scene.screen != [0, 0] {
        assert_eq!(scene.screen, [program::SCREEN; 2]);
    }

    // The things that never change, as the first answer named them.
    let v = scene.draws[0].vertices.iter().find(|b| b.slot == 0).unwrap().slice;
    let i = scene.draws[0].indices.unwrap().0;
    let image = scene.images[0].image;
    let want = Ask {
        id: 3,
        slices: vec![(v.buffer, v.offset, vertices().len() as u64), (i.buffer, i.offset, i.size), (999_999, 0, 16), (v.buffer, v.offset, 1 << 40)],
        images: vec![ImageAsk { image, side: 0 }],
        budget: 1 << 20,
        ..Default::default()
    };
    let (again, contents, done) = ask(&mut link, want.clone());
    check(&again.unwrap());
    assert_eq!(done.waiting, 0);
    let slices: Vec<_> = contents.iter().filter_map(|c| if let Content::Slice { slice, bytes } = c { Some((slice.buffer, bytes.clone())) } else { None }).collect();
    assert_eq!(slices, [(v.buffer, vertices()), (i.buffer, INDICES.map(u16::to_le_bytes).concat())]);
    let probed: Vec<_> = contents.iter().filter(|c| matches!(c, Content::Image { .. })).collect();
    let r = probe::region([SIDE, SIDE], MIPS);
    assert_eq!((r.mip, r.size), (0, [SIDE, SIDE]));
    let first = picture()[..(SIDE * SIDE * 4) as usize].to_vec();
    assert_eq!(probed, [&Content::Image { image, probe: true, first_mip: 0, mips: vec![first] }]);

    // Smaller mips only: 320 bytes, beside 128 of vertices. First with too little room for both.
    let images = vec![ImageAsk { image, side: 8 }];
    let mut small = Ask { id: 4, images, slices: want.slices[..1].to_vec(), budget: 400, ..Default::default() };
    let (_, contents, done) = ask(&mut link, small.clone());
    assert_eq!((contents.len(), done.waiting), (1, 1));
    small.budget = 448;
    let (_, contents, done) = ask(&mut link, small);
    assert_eq!((contents.len(), done.waiting), (2, 0));
    let Some(Content::Image { first_mip: 1, probe: false, mips, .. }) = contents.last() else { panic!("{contents:?}") };
    assert_eq!(mips.concat(), picture()[(SIDE * SIDE * 4) as usize..]);
    println!("{how} {:?} on {}: {} µs on the program's thread for a frame", scene.screen, hello.device, done.cost_us);
    end_and_compare(child, link, &plain);
    drop(door);
}

fn end_and_compare(child: Child, link: Link, plain: &str) {
    assert_eq!(end(child), plain, "the layer must not change the picture");
    drop(link);
}

#[test]
fn a_program_is_seen_as_it_draws() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    for how in ["pictures", "window"] {
        watch(how);
    }
}
