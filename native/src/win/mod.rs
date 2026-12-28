//! The Windows application: mascot windows, control panel, tray icon.

mod app;
mod mascot;
mod panel;
mod tray;
mod util;

use crate::audio::{default_output_name, list_output_devices};

/// Entry point for Windows.
pub fn main() {
    // Command line: GIF files to add to the library (dragging a .gif onto the .exe does this),
    // or --list-devices to show the output devices.
    let mut gifs = Vec::new();
    for arg in std::env::args().skip(1) {
        if arg == "--list-devices" {
            let default = default_output_name().unwrap_or_default();
            let mut text = String::from("Output devices you can listen to:\n\n");
            for d in list_output_devices() {
                text += &format!("  {}{}\n", d, if d == default { "   (Windows default)" } else { "" });
            }
            util::message_box(&text, "Dancing Mascots (native)");
            return;
        }
        gifs.push(arg);
    }
    if let Err(e) = app::run(gifs) {
        util::message_box(&e, "Dancing Mascots (native): problem");
    }
}
