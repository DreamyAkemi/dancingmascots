//! Dancing Mascots, native edition. Stage 2: one transparent mascot window.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    win::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The window part of Dancing Mascots (native) only runs on Windows. Run `cargo test` to test the core.");
}
