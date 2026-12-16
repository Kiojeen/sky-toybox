// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    // Programs that make films with the app start it this way; see docs/agents.md.
    let first = std::env::args_os().nth(1);
    if first.as_ref().is_some_and(|a| a == "mcp") {
        std::process::exit(toybox::agent::serve());
    }
    // Desktops open a project by naming its file.
    toybox::app::run(first.and_then(|f| std::path::absolute(f).ok()))
}
