//! crew-hands for Windows: works in chosen apps in the background, beside the person's own work.
//! The twin of desktop/hands/main.swift: Valnivo Crew's app starts it with the control and ends it with it; one JSON line in, one out. It reads and
//! operates windows through UI Automation and takes pictures of single windows. It never uses the clipboard, never keeps a window in front, and
//! sends key messages only to the one control it means. The real mouse and keyboard (real.rs) only after the person's yes, until they touch theirs.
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
