#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    blitzkit_rust::run(blitzkit_rust::options(), None)
}
