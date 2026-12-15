use super::*;

fn compiled(wgsl: &str) -> Vec<u32> {
    let m = naga::front::wgsl::parse_str(wgsl).unwrap();
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).unwrap();
    let options = naga::back::spv::Options { flags: naga::back::spv::WriterFlags::empty(), ..Default::default() };
    naga::back::spv::write_vec(&m, &info, &options, None).unwrap()
}

fn words(v: [f32; 4]) -> [u32; 4] {
    v.map(f32::to_bits)
}

fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn near(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() < 1e-4 * x.abs().max(1.0), "{a:?} is not {b:?}");
    }
}

#[test]
fn a_placed_vertex_gives_its_place_in_the_world() {
    let shader = Shader::new(
        &compiled(
            r"
struct Object { model: mat4x4f }
struct Frame { view: mat4x4f, proj: mat4x4f }
@group(0) @binding(0) var<uniform> object: Object;
@group(0) @binding(2) var<uniform> frame: Frame;
struct Out { @builtin(position) at: vec4f, @location(3) normal: vec3f }
fn turn(m: mat4x4f, n: vec3f) -> vec3f { return normalize((m * vec4f(n, 0.0)).xyz); }
@vertex fn v(@location(0) at: vec3f, @location(5) n: vec3f) -> Out {
    let world = object.model * vec4f(at, 1.0);
    let view_proj = frame.proj * frame.view;
    return Out(view_proj * world, turn(object.model, n));
}",
        ),
        &[],
    )
    .unwrap();
    assert_eq!(shader.blocks(), [Where::Bound { set: 0, binding: 0 }, Where::Bound { set: 0, binding: 2 }]);
    assert_eq!(shader.inputs().iter().map(|i| (i.location, i.words)).collect::<Vec<_>>(), [(0, 3), (5, 3)]);
    let model = glam::Mat4::from_rotation_y(0.7) * glam::Mat4::from_translation(glam::vec3(3.0, 4.0, -5.0));
    let view = glam::Mat4::look_at_rh(glam::vec3(1.0, 2.0, 9.0), glam::Vec3::ZERO, glam::Vec3::Y);
    let proj = glam::Mat4::perspective_infinite_reverse_rh(1.0, 1.5, 0.1);
    let object = bytes(&model.to_cols_array());
    let frame = bytes(&[view.to_cols_array(), proj.to_cols_array()].concat());
    let mut m = shader.machine();
    for lane in 0..LANES {
        m.set_input(0, lane, words([lane as f32, 1.0, 2.0, 0.0]));
        m.set_input(1, lane, words([0.0, 2.0, 0.0, 0.0]));
    }
    m.run(LANES, &[&object, &frame]).unwrap();
    for lane in [0, 1, 37, LANES - 1] {
        let world = model * glam::vec4(lane as f32, 1.0, 2.0, 1.0);
        near(&m.before_camera(lane).unwrap(), &world.to_array());
        near(&m.position(lane), &(proj * view * world).to_array());
        near(&m.output(0, lane), &[0.0, 1.0, 0.0, 0.0]);
    }
}

#[test]
fn bones_loops_and_branches() {
    let shader = Shader::new(
        &compiled(
            r"
struct Bones { count: u32, all: array<mat4x4f, 8> }
@group(1) @binding(4) var<uniform> bones: Bones;
var<private> table: array<f32, 4> = array<f32, 4>(1.0, 2.0, 4.0, 8.0);
fn pick(i: u32) -> f32 {
    switch i { case 0u: { return 10.0; } case 1u, 2u: { return 20.0; } default: { return 30.0; } }
}
@vertex fn v(@location(0) at: vec3f, @location(1) which: vec4u, @location(2) weights: vec4f, @builtin(vertex_index) n: u32) -> @builtin(position) vec4f {
    var sum = vec4f();
    for (var i = 0u; i < bones.count; i++) {
        if weights[i] == 0.0 { continue; }
        sum += weights[i] * (bones.all[which[i]] * vec4f(at, 1.0));
    }
    var bits = 0.0;
    var left = n;
    while left > 0u { bits += f32(left & 1u); left = left >> 1u; }
    return vec4f(sum.xyz, pick(n % 5u) + bits + table[n % 4u]);
}",
        ),
        &[],
    )
    .unwrap();
    let bones: Vec<glam::Mat4> = (0..8).map(|i| glam::Mat4::from_translation(glam::vec3(i as f32, 0.0, 1.0)) * glam::Mat4::from_rotation_x(i as f32)).collect();
    let mut block = 3u32.to_le_bytes().to_vec();
    block.extend([0; 12]);
    block.extend(bones.iter().flat_map(|b| bytes(&b.to_cols_array())));
    let mut m = shader.machine();
    let weights = |l: usize| if l.is_multiple_of(3) { [1.0, 0.0, 0.0, 0.5] } else { [0.25, 0.5, 0.25, 0.0] };
    for lane in 0..LANES {
        m.set_input(0, lane, words([1.0, 2.0, lane as f32, 0.0]));
        m.set_input(1, lane, [lane as u32 % 8, 5, 7, 1]);
        m.set_input(2, lane, words(weights(lane)));
        m.set_numbers(lane, lane as u32, 0);
    }
    m.run(LANES, &[&block]).unwrap();
    for lane in 0..LANES {
        let at = glam::vec4(1.0, 2.0, lane as f32, 1.0);
        let w = weights(lane);
        let sum = w[0] * (bones[lane % 8] * at) + w[1] * (bones[5] * at) + w[2] * (bones[7] * at);
        let pick = [10.0, 20.0, 20.0, 30.0, 30.0][lane % 5];
        let last = pick + lane.count_ones() as f32 + [1.0, 2.0, 4.0, 8.0][lane % 4];
        near(&m.position(lane), &[sum.x, sum.y, sum.z, last]);
    }
}

#[test]
fn arithmetic_agrees_with_the_language() {
    let shader = Shader::new(
        &compiled(
            r"
struct Out { @builtin(position) at: vec4f, @location(0) a: vec4f, @location(1) b: vec4f, @location(2) c: vec4f, @location(3) d: vec4f }
@vertex fn v(@location(0) p: vec4f) -> Out {
    let m = mat2x2f(p.xy, p.zw);
    let t = transpose(m) * p.xy;
    let packed = unpack2x16float(pack2x16float(p.xy));
    let i = vec2i(p.xy * 10.0);
    return Out(
        p.wzyx * 2.0,
        vec4f(t, packed),
        vec4f(cross(p.xyz, p.yzw), distance(p.xy, p.zw)),
        vec4f(vec2f(i / 3), vec2f(i % 3)),
        vec4f(mix(p.x, p.y, 0.25), smoothstep(0.0, 2.0, p.x), clamp(p.z, 0.0, 1.0), select(1.0, 2.0, all(p.xy > p.zw))),
    );
}",
        ),
        &[],
    )
    .unwrap();
    let mut m = shader.machine();
    let p = |l: usize| glam::vec4(l as f32 * 0.5 - 3.0, 1.5, -(l as f32) * 0.125, 2.0);
    (0..LANES).for_each(|l| m.set_input(0, l, words(p(l).to_array())));
    m.run(LANES, &[]).unwrap();
    for l in 0..LANES {
        let p = p(l);
        near(&m.position(l), &[4.0, p.z * 2.0, 3.0, p.x * 2.0]);
        // The rows of the transpose are the columns of the matrix.
        near(&m.output(0, l), &[p.x * p.x + p.y * p.y, p.z * p.x + p.w * p.y, p.x, p.y]);
        let cross = p.truncate().cross(glam::vec3(p.y, p.z, p.w));
        let between = glam::vec2(p.x, p.y).distance(glam::vec2(p.z, p.w));
        near(&m.output(1, l), &[cross.x, cross.y, cross.z, between]);
        let (i, j) = ((p.x * 10.0) as i32, 15);
        near(&m.output(2, l), &[(i / 3) as f32, (j / 3) as f32, (i % 3) as f32, (j % 3) as f32]);
        let s = (p.x / 2.0).clamp(0.0, 1.0);
        let all = p.x > p.z && p.y > p.w;
        near(&m.output(3, l), &[p.x * 0.75 + p.y * 0.25, s * s * (3.0 - 2.0 * s), p.z.clamp(0.0, 1.0), if all { 2.0 } else { 1.0 }]);
    }
}

#[test]
fn specialisation_constants_take_the_given_value() {
    let op = |op: u32, rest: &[u32]| [&[((rest.len() as u32 + 1) << 16) | op], rest].concat();
    // A shader whose position is the constant with number 7, four times; by itself it is 2.
    let code = [
        vec![0x0723_0203, 0x0001_0000, 0, 12, 0],
        op(15, &[0, 10, 0x0000_0076, 4]),
        op(71, &[4, 11, 0]),
        op(71, &[5, 1, 7]),
        op(19, &[8]),
        op(33, &[9, 8]),
        op(22, &[1, 32]),
        op(23, &[2, 1, 4]),
        op(32, &[3, 3, 2]),
        op(50, &[1, 5, 2f32.to_bits()]),
        op(51, &[2, 6, 5, 5, 5, 5]),
        op(59, &[3, 4, 3]),
        op(54, &[8, 10, 0, 9]),
        op(248, &[11]),
        op(62, &[4, 6]),
        op(253, &[]),
        op(56, &[]),
    ]
    .concat();
    for (given, want) in [(vec![], 2.0), (vec![(7, 0.5f32.to_bits())], 0.5), (vec![(6, 0)], 2.0)] {
        let shader = Shader::new(&code, &given).unwrap();
        let mut m = shader.machine();
        m.run(1, &[]).unwrap();
        assert_eq!(m.position(0), [want; 4]);
    }
}

#[test]
fn a_shader_that_never_ends_is_given_up() {
    let code = compiled("@vertex fn v(@location(0) p: vec4f) -> @builtin(position) vec4f { var q = p; loop { q += p; if q.x < -1.0 { break; } } return q; }");
    let shader = Shader::new(&code, &[]).unwrap();
    let mut m = shader.machine();
    m.set_input(0, 0, words([0.0; 4]));
    assert!(m.run(1, &[]).is_err());
}

/// Every vertex shader of the install can be run, and damaged ones never panic.
#[test]
fn every_shader_of_the_game_runs() {
    let Some(root) = data::testing::game_root("every_shader_of_the_game_runs") else { return };
    let files = crate::shaders::files(&data::game::install::resolve_assets_dir(&root));
    let vertex: Vec<_> = files.into_iter().filter(|f| f.to_string_lossy().ends_with(".vs.spv")).collect();
    assert!(vertex.len() > 500, "{} shaders", vertex.len());
    let (mut direct, mut failed) = (0, Vec::new());
    for (n, f) in vertex.iter().enumerate() {
        let bytes = std::fs::read(f).unwrap();
        let mut code: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let shader = match Shader::new(&code, &[]) {
            Ok(s) => s,
            Err(e) => {
                failed.push(format!("{name}: {e:#}"));
                continue;
            }
        };
        // Blocks of plausible numbers: a wrong read would be seen as a fault, not as a value.
        let block = bytes_of_ones();
        let blocks = vec![&block[..]; shader.blocks().len()];
        let mut m = shader.machine();
        for lane in 0..LANES {
            (0..shader.inputs().len()).for_each(|i| m.set_input(i, lane, words([lane as f32 * 0.01, 0.5, 0.25, 1.0])));
            m.set_numbers(lane, lane as u32, 0);
        }
        match m.run(LANES, &blocks) {
            Ok(()) => direct += usize::from(m.before_camera(0).is_some()),
            Err(e) => failed.push(format!("{name}: {e:#}")),
        }
        // A word changed here and there.
        if n % 25 == 0 {
            for k in (5..code.len()).step_by(37) {
                let was = std::mem::replace(&mut code[k], (k as u32).wrapping_mul(0x9e37_79b9) >> (k % 32));
                if let Ok(s) = Shader::new(&code, &[]) {
                    let blocks = vec![&block[..]; s.blocks().len()];
                    let _ = s.machine().run(1, &blocks);
                }
                code[k] = was;
            }
        }
    }
    println!("{} shaders, {direct} end with the camera's matrix, {} cannot be run", vertex.len(), failed.len());
    failed.iter().take(20).for_each(|f| println!("{f}"));
    assert!(failed.len() * 50 < vertex.len(), "too many cannot be run");
    assert!(direct * 2 > vertex.len());
}

fn bytes_of_ones() -> Vec<u8> {
    bytes(&(0..1024).map(|i| if i % 5 == 0 { 1.0 } else { 0.1 }).collect::<Vec<_>>())
}
