## Dancing Mascots 2.0

Dancing GIFs on your desktop that move to the tempo of whatever you're listening to. Version 2 is a
complete rewrite as a small native Windows program: **one `.exe`, no install, no web browser inside.**

### Download

**`DancingMascots-v2.0.0.exe`** below. Put it anywhere and run it. Windows 10 or 11, 64-bit.

Windows may warn about an "Unknown publisher" because the app isn't signed with a paid certificate:
click **More info**, then **Run anyway**.

### What's new compared to 1.x

- **A tiny, fast program** instead of a bundled browser. Each mascot is a real transparent window drawn
  directly by Windows, so there are no white boxes and no restart tricks.
- **Choose exactly which output device it listens to**, for example your music device, so voice chat
  doesn't make the mascots dance. It reconnects by itself if the device changes.
- **Layers, Rainmeter-style:** above other windows, like a normal window, or behind everything, for all
  mascots or one by one.
- **Pauses and hides on a monitor while an app is fullscreen there**, even if you raise another window.
- **Lock** mascots so clicks pass through them. Multi-monitor aware, with **Move to monitor**.
- **Tempo history graph**, a half/double-time correction, and a "prefer the faster tempo" option for
  drum & bass and other fast music.
- **Start with Windows**, quietly in the tray.

### Not in 2.0 yet

The beat bounce from 1.x, and an installer. The older Electron version (1.0.1) stays available under
Releases; its source is in the git history (tag `v1.0.1`).

See the [README](https://github.com/DreamyAkemi/dancingmascots#readme) for a full guide.
