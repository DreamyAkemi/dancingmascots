# Dancing Mascots, native edition (work in progress)

A rewrite of Dancing Mascots in Rust with **no browser engine**: one small `.exe`, a few MB of memory per
mascot, real per-pixel transparent windows (no white boxes), and the ability to listen to **any chosen output
device**. The Electron app in the repository root keeps shipping as 1.x until this reaches parity.

## Stages

| # | Stage | Status |
| --- | --- | --- |
| 1 | **Tempo engine**: port of `src/shared/tempo.js`, same tests plus a "120 BPM must not read as 60" test | done (`src/tempo.rs`, `tests/tempo.rs`) |
| 2 | One transparent mascot window playing a GIF (Win32 layered window, GIF frames pre-scaled to the shown size). Speed comes from a BPM you set; real audio is stage 3 | built, **needs a test on Windows** |
| 3 | Audio capture with an output-device picker (WASAPI loopback through `cpal`), FFT and spectral flux, silence handling, reconnect after device changes | built, **needs a test on Windows** (analysis tested with synthetic audio; the device code can only be tested by running it) |
| 4 | Control panel and tray icon (the panel window only exists while open, so idle memory stays tiny) | |
| 5 | Multi-monitor, pause on fullscreen, launch at startup, installer | |

## Trying stages 2 and 3

Download `DancingMascots-native-windows` from the **Actions** tab (latest green "Native build" run) and
either drag a `.gif` onto `dancing-mascots-native.exe`, or run it from a terminal:

```
dancing-mascots-native.exe file.gif [--device "SteelSeries Sonar - Media"] [--base-bpm 120] [--width 260]
dancing-mascots-native.exe --list-devices
```

By default it **follows the tempo of the music** playing on your Windows default output. Right-click the
mascot, then **Listen to** to pick any other output device (for example your music device, so voice chat
doesn't make it dance). The top of the menu says what it hears and what tempo it uses. It reconnects by
itself if the device changes or disappears. `--bpm 128` (or the menu) switches to a fixed tempo instead.

Drag to move, scroll to resize, right-click for the menu. Clicks pass through the transparent parts of
the picture.

## Working on it

```
cd native
cargo test           # runs on any OS
cargo build --release
```

Windows-only code is compile-checked from Linux with `cargo check --target x86_64-pc-windows-gnu`.
