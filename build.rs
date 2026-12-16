//! Gives the program for Windows its icon and its version, as the system shows them.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut about = winresource::WindowsResource::new();
    about.set_icon("assets/icon.ico").set("ProductName", "Sky Toybox").set("FileDescription", "Sky Toybox");
    // Without the tool for it the app works all the same; packaging/windows/package.ps1 looks.
    if let Err(e) = about.compile() {
        println!("cargo::warning=no icon in the program: {e}");
    }
}
