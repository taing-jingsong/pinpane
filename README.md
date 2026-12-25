# Pinpane

Pin a live view of any window, video or screen region on top of your desktop, like Android's floating windows. Driven from the command line or the menu bar, written in Rust, and entirely local: no telemetry, no cloud.

> **Status: preview (v0.9), macOS 14+ only.** Windows is planned. See [docs/PROJECT_PLAN.md](docs/PROJECT_PLAN.md) for the plan.

## Install (download)

Pinpane isn't notarized by Apple yet, so macOS blocks a downloaded copy at first:

1. Unzip `Pinpane-<version>.zip` and move `Pinpane.app` to `/Applications`.
2. Allow it once: `xattr -dr com.apple.quarantine /Applications/Pinpane.app`, or try to open it,
   then click **Open Anyway** in System Settings → Privacy & Security.
3. Link the command: `ln -sf /Applications/Pinpane.app/Contents/MacOS/pinpane ~/.local/bin/pinpane`,
   then run `pinpane doctor`.

## Install (from source)

```bash
scripts/bundle-macos.sh                       # builds and signs target/macos/Pinpane.app
mkdir -p ~/.local/bin                         # any folder on your PATH works
ln -sf "$PWD/target/macos/Pinpane.app/Contents/MacOS/pinpane" ~/.local/bin/pinpane
pinpane doctor                                # checks permissions
```

Link the binary, don't copy it: it must stay inside `Pinpane.app`, so macOS gives the permissions to Pinpane. If `pinpane` is not found, add `~/.local/bin` to your PATH (`export PATH="$HOME/.local/bin:$PATH"` in `~/.zshrc`). Rebuilding with the script updates the linked app in place.

The first run asks for Screen Recording permission for **Pinpane**. Without it, `pinpane open --pick` (or the menu bar's Pick a Window…) still floats the window you click. Signing setup and troubleshooting: [docs/development.md](docs/development.md).

## Use

Run `pinpane` on its own for a menu: float a window, a video or a region, or manage the floating ones. Or use the commands:

```bash
pinpane list                    # windows on this desktop (--all: every desktop, --json: JSON)
pinpane open safari             # float a live view of a window matching these words; prints its session ID
pinpane open --pick             # click the window in the macOS window picker
pinpane open --region           # drag out a rectangle of the screen (or --region X,Y,W,H)
pinpane video brave             # only the video playing in a browser window, in Picture in Picture
pinpane open --app Notes --opacity 0.6 --fade on --width 640
pinpane open --app Terminal --crop 0,28,600,200   # only part: X,Y,WIDTH,HEIGHT in points from the top-left
pinpane set 1 --opacity 1 --click-through on      # change a floating window later (--crop off, --bubble on, --fade off)
pinpane media toggle            # play/pause the video window (back, forward, mute)
pinpane sessions                # floating windows (--json: JSON)
pinpane close 1                 # close one (--all: every one)
pinpane start | stop            # background process (other commands start it when needed)
pinpane panic                   # emergency stop: kill it right away, even if it hangs
```

`pinpane <command> --help` lists every option. Tab completion: `pinpane completions zsh` (also bash, fish, elvish, powershell), see [docs/development.md](docs/development.md).

### The floating window

- Stays on top, follows you across desktops and fullscreen apps, never takes focus, and is hidden from screenshots and screen sharing.
- Follows its source: it reshapes when the source is resized, freezes while it is minimized, and closes when it closes.
- Snaps flush to a screen edge or corner when you drop it within 20 points of one.
- **Right-click** it for its menu: opacity, click-through, fade on hover, bubble, close, and media controls on video windows.
- **Double-click** the picture to jump to the source window, switching desktops if needed.
- **Scroll** over it to scroll the source, and **⌘-click** a button in it to press it. This works in native Mac apps such as TextEdit, Notes and Finder, not in web pages, Chrome or Electron apps (VS Code, Slack). Double-click, scroll and ⌘-click need Accessibility permission, which macOS asks for the first time.
- **Fade on hover** (`--fade on`) makes it almost transparent while the pointer is over it, so you can see what's behind.
- **Click-through** (`--click-through on`) sends clicks to the windows behind it, so you can't move or close it with the mouse: use `pinpane set <ID> --click-through off`, `pinpane close` or ⌃⌥⌘X.

### Menu bar and hotkeys

While Pinpane runs, a pin icon in the menu bar lists the floating windows and offers Pick a Window…, Float a Region…, Float Window, Float Video, a Status submenu (permissions, browsers), Close All Floating Windows and Quit Pinpane. Global hotkeys work in any app:

| Hotkey | Does |
|---|---|
| ⌃⌥⌘F | Float the window you're looking at |
| ⌃⌥⌘X | Close every floating window |
| ⌃⌥⌘Space | Play/pause the newest video window |
| ⌃⌥⌘← / → | Back / forward 10 s in it |

`pinpane doctor` shows whether each hotkey is registered or taken by another app.

### Video windows

`pinpane video <words>` (or `open --video`) floats only the video playing in a Chromium browser (Chrome, Brave, Edge, Arc, Vivaldi, Chromium). It uses the browser's Picture in Picture, so it keeps playing when you switch tabs, with a play/pause bar on hover. It needs the browser's **View → Developer → Allow JavaScript from Apple Events**. `--no-pip` crops the browser window to the video instead.

### Settings, restore and login

- `~/Library/Application Support/Pinpane/config.toml` sets defaults for new floating windows: size, opacity, fade, and whether video uses Picture in Picture. `pinpane config` shows the path, the settings in effect, and an example to copy.
- With `restore = true` under `[general]`, floating windows come back with their position and look when Pinpane starts again.
- `pinpane login on` starts Pinpane when you log in (`off` undoes it).

Details: [docs/development.md](docs/development.md).

**Exit codes:** `0` ok · `1` error · `2` usage error · `3` permission missing · `4` window or session not found · `5` background process unreachable.

## Known limitations

What was tested on which macOS versions and apps: [docs/compatibility.md](docs/compatibility.md).

- macOS only; Windows is planned (plan §9).
- Plain clicks don't reach the source app; ⌘-clicks (buttons only) and scrolls reach it only in native Mac apps (see [docs/feasibility.md](docs/feasibility.md), spikes E5 and E8).
- Protected content (e.g. DRM video) shows black, by design.
- Chromium browsers hold back frames of a window that is covered on the desktop you're looking at, so its floating view stutters. Keep the source on another desktop, or use `pinpane video` (spike E1).
- Browsers stop drawing a window nobody can see about 2 minutes after it is hidden, so a floating browser window freezes or goes blank. Chrome, Brave, Edge, Arc, Chromium and Vivaldi keep drawing when started with `--disable-backgrounding-occluded-windows`: quit the browser, then run `open -a "Brave Browser" --args --disable-backgrounding-occluded-windows` (the switch lasts until the browser quits). `pinpane doctor` shows which running browsers have it. Safari has no such option (spike E10).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
