// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Some(code) = warm_display_lib::try_cli() {
        std::process::exit(code);
    }
    warm_display_lib::run();
}
