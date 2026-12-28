<div align="center">

<img src="assets/icon.png" width="96" alt="Dancing Mascots icon">

# Dancing Mascots

**Your favourite dancing GIFs, living on your desktop and grooving to whatever you're listening to.**

<img width="473" height="434" alt="Dancing Mascots demo" src="https://github.com/user-attachments/assets/940705ea-c26d-4476-880e-3e113505bcf5" />

</div>

Load any looping GIFs, drop them anywhere on your screen, and they dance in time with your music. Faster
songs make them dance faster, slower songs slow them down, and when the music stops they freeze.
It works with Spotify, YouTube, games, anything that plays through your speakers or headphones.

## Features

- **Dances to the beat.** Detects the tempo of the sound on your PC and matches each GIF's speed to it.
- **You choose what it listens to.** Pick any output device, for example your music device, so voice chat
  on another device never makes them dance.
- **As many mascots as you like.** Move, resize, flip and speed up each one individually, on any monitor.
- **Layers, like Rainmeter.** Above other windows, like a normal window, or behind everything: for all
  mascots, or one by one.
- **Stays out of the way.** Lock them so clicks pass through, hide them automatically while a game or
  video is fullscreen on their monitor, start with Windows quietly in the tray.
- **Tiny.** One small `.exe` with nothing to install and no browser inside.
- **Private.** No account, no internet connection, nothing recorded or collected.

## Download

1. Go to the [**Releases** page](https://github.com/DreamyAkemi/dancingmascots/releases) and download the
   latest **`DancingMascots-v2.x.x.exe`**.
2. Put it anywhere you like and run it. Windows 10 or 11 (64-bit) is required.

> **"Windows protected your PC" / "Unknown publisher"?** The app isn't signed with a paid certificate, so
> Windows shows this for any new app. Click **More info**, then **Run anyway**.

## Getting started

1. **Run the app.** The control panel opens.
2. **Add some GIFs.** Click **Add GIFs...**, or drop `.gif` files onto the panel (or onto the `.exe`).
3. **Play some music.** The status at the top says what it hears and the tempo it found.
4. **Arrange them.** Drag a mascot to move it, scroll over it (or use **Smaller / Bigger**) to resize it.

Close the panel and the mascots keep dancing. The tray icon (near the clock) brings the panel back, and its
right-click menu switches mascots on and off, locks them, or quits.

> **Tip:** GIFs with a **transparent background** look best, because they dance directly on your desktop.
> A GIF with a solid background shows up as a rectangle. The app comes with no GIFs: bring your own.

## The control panel

### Sound and tempo

| Control | What it does |
| --- | --- |
| **Listen to** | The output device it hears. *Follow the Windows default output* tracks whatever Windows uses; or pick a specific device. It reconnects by itself if the device changes. |
| **Follow the music's tempo / Manual** | Use the detected tempo, or type your own BPM. |
| **If the tempo looks wrong** | **½×** or **2×** fixes a detection that is half or double the real tempo. |
| **Prefer the faster tempo** | For fast music (drum & bass, hardstyle...) that would otherwise read as half its tempo, e.g. 87 instead of 174. Off by default, because some real songs are slow. |
| **All mascots' speed** | Makes every mascot faster or slower. |
| **Tempo history...** | A graph of the last three minutes: the tempo in use, the raw detections, and silences. |

The status line always shows the detected tempo and what the double-time reading would be.

### Behaviour

| Option | What it does |
| --- | --- |
| **Mascots stay** | The layer for all mascots: *above other windows*, *like a normal window* (others can cover them), or *behind all windows* (just above the desktop). |
| **Lock mascots** | Clicks pass straight through them. Unlock here or from the tray menu. |
| **Pause and hide while an app is fullscreen** | Per monitor. A fullscreen game or video on one screen doesn't hide the mascots on another. They come back when the app closes or is minimized. |
| **Start with Windows** | Starts the app quietly in the tray when you log in. |

### Each mascot

| Control | What it does |
| --- | --- |
| **Show on desktop / Flip** | Switch a mascot on or off, or mirror it. |
| **Smaller / Bigger** | Resize it. (Scrolling over the mascot works too.) |
| **Layer** | Its own layer, or *Same as all mascots*. |
| **Speed** | Makes this one mascot faster or slower than the others. |
| **Loop looks right at ... BPM** | The tempo at which this GIF looks right at normal speed (120 by default). Raise it for a GIF that is already fast, lower it for a slow one. |
| **Bring all to the main screen** | Gathers every mascot onto your main monitor. |

**On the mascot itself:** drag to move, scroll over the picture to resize, and right-click for flip, lock,
*Move to monitor*, hide, and the panel. Clicks pass through the transparent parts of a GIF.

## Troubleshooting

**The mascots don't move.**
Look at the status line at the top of the panel. *"Listening to ..."* with a tempo means it hears sound. If it
says *"No sound on ..."*, your music is playing on a different device than the one it listens to: open
**Listen to** and pick the device your music uses (or make that device the Windows default output).

**They dance at the wrong speed.**
Try **½×** or **2×**, or **Prefer the faster tempo** for fast music, or tap in your own BPM with **Manual**.
Songs with tempo changes or no clear beat are hard to read; during a beatless intro or breakdown the app
holds the last tempo it was sure about.

**The mascots vanish while I play a game.**
That is **Pause and hide while an app is fullscreen**. Untick it to keep them showing.

**A mascot is off-screen or I can't click it.**
Click **Bring all to the main screen**. If clicks pass through mascots, **Lock mascots** is on: untick it in
the panel or the tray menu.

**A GIF has a white or black box around it.**
It probably has a solid background baked into the picture (chat apps and some download sites flatten
transparency when a GIF is re-saved). Try the original file.

**Where is my panel?**
Click the app's icon in the system tray (near the clock; you may need the little ^ arrow).

## Keeping it light

Memory and processor use grow with a GIF's width x height x number of frames, and mascots are shown at
around 250 to 300 pixels. A GIF much bigger than that carries detail you never see: resizing it to about
300 px (for example with ezgif.com's *Resize* and *Optimize* tools) makes it cheaper with no visible
difference. Switch off mascots you aren't using, too.

## Privacy

Dancing Mascots works entirely on your PC. It never connects to the internet. It listens to the sound your PC
plays only to measure its beat and tempo; nothing is recorded or stored. Your settings are one small file in
`%APPDATA%\DancingMascotsNative`.

## Uninstalling

Untick **Start with Windows**, quit from the tray menu, then delete the `.exe` and the
`%APPDATA%\DancingMascotsNative` folder.

## The older version

The first version (1.x) was built with Electron (a browser engine inside the app) and is still available
under [Releases](https://github.com/DreamyAkemi/dancingmascots/releases) as v1.0.1. It is no longer developed,
and its source code lives on in the git history (tag `v1.0.1`).

## Credits and license

Made by [DreamyAkemi](https://github.com/DreamyAkemi) with help from Claude. Free and open source under the
[MIT license](LICENSE). Built in Rust with [cpal](https://github.com/RustAudio/cpal),
[windows-rs](https://github.com/microsoft/windows-rs), [gif](https://github.com/image-rs/image-gif),
[realfft](https://github.com/HEnquist/realfft) and [serde](https://serde.rs/).

Want to build it or help out? See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).
