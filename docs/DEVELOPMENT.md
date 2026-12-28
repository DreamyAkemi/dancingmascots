# Development

Notes for people who want to build the app or work on the code.

## The native app (version 2.x, in `native/`)

Written in Rust. Needs [Rust](https://rustup.rs) (stable) on Windows 10/11 to run; the core logic and tests
also build on Linux and macOS.

```
cd native
cargo test                 # the tests (tempo, listening chain, GIFs, settings, fullscreen rule)
cargo build --release      # produces target/release/dancing-mascots-native.exe on Windows
```

The Windows-only code can be compile-checked from Linux with
`rustup target add x86_64-pc-windows-gnu && cargo check --target x86_64-pc-windows-gnu`.

### Code map

| File | Role |
| --- | --- |
| `src/tempo.rs` | Tempo and beat tracking (comb filter, hold-the-last-confident-tempo, optional double-time preference) |
| `src/analyser.rs` | Turns audio into tempo readings: mono mix, FFT, spectral flux, silence handling |
| `src/gifload.rs`, `src/scale.rs` | GIF decoding and compositing, scaling to the shown size, playback timing |
| `src/config.rs` | The saved settings and mascot library (JSON, validated on load) |
| `src/fullscreen.rs` | The rule for "another app is fullscreen on this monitor" |
| `src/audio.rs` | Windows audio capture (WASAPI loopback through `cpal`) with automatic reconnecting |
| `src/win/` | The Windows app: mascot windows, control panel, tray icon, tempo graph, screens, startup entry |

Everything that doesn't touch Windows lives in the library crate (`mascots_core`) and is covered by tests in
`native/tests/`.

### Releases

GitHub Actions (`.github/workflows/native.yml`) builds and tests on Windows for every push. Pushing a tag
like `v2.0.0` also publishes a GitHub release with the `.exe` and `native/RELEASE_NOTES.md`.

## The older Electron app (version 1.x, in `src/`)

No longer developed. Needs [Node.js](https://nodejs.org) 20+.

```
npm install
npm start          # run it
npm test           # tempo and fullscreen-rule tests
npm run dist       # installer and portable .exe in dist/
```

Its workflow (`.github/workflows/build.yml`) only runs for `v1.*` tags or by hand.
