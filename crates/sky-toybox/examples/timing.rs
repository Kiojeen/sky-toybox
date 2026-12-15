//! Where start-up time goes: `cargo run --profile quick --example timing`.

use std::time::Instant;

fn step<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    println!("{name:<34} {:>8.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    out
}

fn main() {
    let root = sky_data::game::install::find_install(std::env::var_os("SKY_PATH").map(std::path::PathBuf::from).as_deref()).expect("no Sky install");
    let data = root.join("data");
    let mut catalog = step("outfit catalogue", || sky_data::kid::catalog::AssetCatalog::load(&root).unwrap());
    let swatches = step("swatch colours", || sky_suggest::closet_swatches(&catalog));
    sky_suggest::apply_swatches(&mut catalog, &swatches);
    step("style index", || sky_suggest::StyleIndex::new(&catalog));
    let mut anims = step("animation list", || sky_data::kid::anim::AnimLibrary::load(&data).unwrap());
    step("wind layers", || sky_data::kid::wind::WindLayers::from_library(&mut anims));
    step("install index", || sky_data::game::GameInstall::open(&root).unwrap());
    step("stage mesh list", || sky_render::stage::maps::discover_stage_meshes(&data));
    step("world texture index", || sky_render::stage::maps::build_world_mesh_texture_index(&data));
    let gpu = step("device", || sky_render::headless::gpu().unwrap());
    step("stage renderer", || sky_render::stage::AvatarRenderState::new(&gpu));
    step("stage renderer again", || sky_render::stage::AvatarRenderState::new(&gpu));
}
