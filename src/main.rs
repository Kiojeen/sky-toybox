// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    // Programs that make films with the app start it this way; see docs/agents.md.
    if std::env::args().nth(1).is_some_and(|a| a == "mcp") {
        std::process::exit(toybox::agent::serve());
    }
    toybox::app::run()
}
