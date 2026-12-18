//! crew-hands for Windows: works in chosen apps in the background (card 1322, Kabil 18 Dec: "its not just for mac it should work in windows as well").
//! The twin of desktop/hands/main.swift: Valnivo Crew's app starts it with the control and ends it with it; one JSON line in, one out. It reads and
//! operates windows through UI Automation and takes pictures of single windows. It never moves the mouse (no SendInput), never uses the clipboard,
//! never brings a window forward, and sends key messages only to the one control it means.
#![cfg_attr(not(windows), allow(dead_code))]
mod rules;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    win::main();
    #[cfg(not(windows))]
    eprintln!("Windows only");
}
