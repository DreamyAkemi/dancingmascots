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
| 5 | Multi-monitor, pause on fullscreen, launch at startup, tempo history graph | built (the decision rule and settings are tested; the windows are not) |
| 4 | Control panel and tray icon (the panel window only exists while open, so idle memory stays tiny), several mascots, saved settings | built, **needs a test on Windows** (settings file logic is tested; the windows can only be tested by running them) |
| 5 | Multi-monitor, pause on fullscreen, launch at startup, installer | |

## Trying it

Download `DancingMascots-native-windows` from the **Actions** tab (open the latest green **Native build**
run, not "Build Windows app", which is the Electron one) and run `dancing-mascots-native.exe`. Windows may
warn about an unknown publisher the first time: *More info, then Run anyway*.

- The **control panel** opens on first run. Add GIFs with **Add GIFs...** or by dropping them on the panel
  (or drag a `.gif` onto the .exe). Each mascot gets its own on/off switch, speed, flip and "loop looks right
  at" tempo.
- **Listen to** chooses which output device it hears (for example your music device, so voice chat doesn't
  make it dance), or follows the Windows default. It follows the music's tempo, with a manual BPM and a
  half/double-time correction if detection is off.
- Closing the panel keeps the mascots dancing; the **tray icon** (near the clock) brings it back, and its
  right-click menu switches mascots on and off or quits.
- **Layers, Rainmeter-style:** the **Mascots stay** setting and each mascot's own **Layer** choose between
  above other windows, like a normal window (others can cover them), and behind all windows (just above the
  desktop). A mascot's own layer overrides the setting for all mascots. **Lock mascots** makes clicks pass straight through them (unlock from
  the panel or the tray menu).
- **Pause and hide while an app is fullscreen**, per monitor: a game or video on one screen doesn't hide
  the mascots on another. It looks for a fullscreen app *anywhere* on the monitor, not just the window you
  are using, so the mascots stay paused while the game runs behind a window you raised, and come back
  only when the game is gone or minimized. **Start with Windows** adds the app to your Startup apps (it then starts
  quietly in the tray). **Bring all to the main screen** rescues mascots that ended up off-screen, and
  mascots are moved back by themselves if a monitor is unplugged. Right-click a mascot, then
  **Move to monitor**, to send it to another screen.
- **Tempo history...** opens a graph of the last three minutes (tempo in use, raw detections, silence).
- **Prefer the faster tempo** makes drum & bass and other fast music read at full tempo (174, not 87). Off
  by default, because some real songs are slow. The status line always shows the double-time value too.
- On the mascots themselves: drag to move, scroll over the opaque part to resize (or use **Smaller /
  Bigger** in the panel), right-click for a small menu.
- Everything is remembered in `%APPDATA%\DancingMascotsNative\config.json`.
- `dancing-mascots-native.exe --list-devices` shows the output devices.

## Working on it

```
cd native
cargo test           # runs on any OS
cargo build --release
```

Windows-only code is compile-checked from Linux with `cargo check --target x86_64-pc-windows-gnu`.
