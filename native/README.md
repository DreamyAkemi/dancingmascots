# Dancing Mascots, native edition (work in progress)

A rewrite of Dancing Mascots in Rust with **no browser engine**: one small `.exe`, a few MB of memory per
mascot, real per-pixel transparent windows (no white boxes), and the ability to listen to **any chosen output
device**. The Electron app in the repository root keeps shipping as 1.x until this reaches parity.

## Stages

| # | Stage | Status |
| --- | --- | --- |
| 1 | **Tempo engine**: port of `src/shared/tempo.js`, same tests plus a "120 BPM must not read as 60" test | done (`src/tempo.rs`, `tests/tempo.rs`) |
| 2 | One transparent mascot window playing a GIF (Win32 layered window, GIF frames pre-scaled to the shown size). Speed comes from a BPM you set; real audio is stage 3 | built, **needs a test on Windows** |
| 3 | Audio capture with an output-device picker (WASAPI loopback through `cpal`), FFT and spectral flux, silence handling, reconnect after device changes | |
| 4 | Control panel and tray icon (the panel window only exists while open, so idle memory stays tiny) | |
| 5 | Multi-monitor, pause on fullscreen, launch at startup, installer | |

## Trying stage 2

Download `DancingMascots-native-windows` from the **Actions** tab (latest green "Native build" run) and
either drag a `.gif` onto `dancing-mascots-native.exe`, or run it from a terminal:

```
dancing-mascots-native.exe file.gif --bpm 128 --base-bpm 120 --width 260
```

Drag to move, scroll to resize, right-click for the menu (tempo, pause, flip, quit). Clicks pass through
the transparent parts of the picture.

## Working on it

```
cd native
cargo test           # runs on any OS
cargo build --release
```

Windows-only code is compile-checked from Linux with `cargo check --target x86_64-pc-windows-gnu`.
