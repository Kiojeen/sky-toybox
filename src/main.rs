// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// iPhone and iPad start the program itself, as a computer does.
#[cfg(target_os = "ios")]
fn main() -> eframe::Result {
    toybox::run_ios()
}

#[cfg(not(target_os = "ios"))]
fn main() -> eframe::Result {
    // Programs that make films with the app start it this way; see docs/agents.md.
    let first = std::env::args_os().nth(1);
    if first.as_ref().is_some_and(|a| a == "mcp") {
        std::process::exit(toybox::serve());
    }
    // A status bar asks how the sheet being played in the game stands, or stops it.
    if first.as_ref().is_some_and(|a| a == "music") {
        let rest: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(toybox::music_command(&rest));
    }
    // Desktops open a project by naming its file.
    toybox::run(first.and_then(|f| std::path::absolute(f).ok()))
}
