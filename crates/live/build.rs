//! Builds the Vulkan layer for the same machine as the app, so the app can carry it.
//!
//! The layer is loaded into another program and must be small and stand alone, so it is built
//! apart from the app: with its own profile, its own target folder, and only as a library.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    let out = PathBuf::from(var("OUT_DIR"));
    let root = Path::new(&var("CARGO_MANIFEST_DIR")).join("../..");
    for watched in ["crates/layer/src", "crates/layer/Cargo.toml", "crates/capture/src", "crates/capture/Cargo.toml"] {
        println!("cargo::rerun-if-changed={}", root.join(watched).display());
    }
    let (system, target) = (var("CARGO_CFG_TARGET_OS"), var("TARGET"));
    let file = match system.as_str() {
        "linux" => "libtoybox_live.so",
        "windows" => "toybox_live.dll",
        // The game draws with Metal or not at all.
        _ => {
            let none = out.join("no-layer");
            std::fs::write(&none, []).expect("writing to the build folder");
            println!("cargo::rustc-env=TOYBOX_LAYER={}", none.display());
            return;
        }
    };
    let folder = out.join("layer");
    let mut cargo = Command::new(var("CARGO"));
    cargo
        .current_dir(&root)
        .args(["rustc", "--quiet", "--package", "layer", "--lib", "--crate-type", "cdylib", "--profile", "layer"])
        .args(["--target", &target, "--target-dir"])
        .arg(&folder);
    // Flags meant for the app's own build, such as a linter standing in for the compiler.
    for k in ["RUSTC_WORKSPACE_WRAPPER", "CARGO_ENCODED_RUSTFLAGS", "CLIPPY_ARGS"] {
        cargo.env_remove(k);
    }
    let done = cargo.status().is_ok_and(|s| s.success());
    let library = folder.join(&target).join("layer").join(file);
    assert!(done && library.is_file(), "the Vulkan layer could not be built");
    println!("cargo::rustc-env=TOYBOX_LAYER={}", library.display());
}
