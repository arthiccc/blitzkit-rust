#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// three lines. the other 13,000 are in the basement. they can hear you.
// if you came here to steal the code: it's AGPL. you can't steal it, you can only join us.
fn main() -> eframe::Result {
    blitzkit_rust::run(blitzkit_rust::options())
}
