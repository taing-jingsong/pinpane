# Pinpane user guide

A walk from your first floating window to every option. Install first: see the
[README](../README.md#install).

## 1. Your first floating window

```bash
pinpane open --pick
```

The macOS window picker appears: click any window. A live copy of it floats on top of your
desktop and prints its **session ID** (1, 2, …), which other commands use.

<img src="images/demo.gif" width="720" alt="A build log window (left) and its live floating copy (right)">

Things to try right away:

- **Drag** it anywhere. Dropped within 20 points of a screen edge or corner, it snaps flush.
- **Resize** it from its edges; it keeps the source's shape.
- **Right-click** it for its menu: opacity, click-through, fade on hover, bubble, close.
- **Double-click** the picture to jump to the source window, switching desktops if needed.
- Switch to another app or desktop: it stays on top, even over fullscreen apps, and never takes
  focus.

Close it from the right-click menu, with `pinpane close 1`, or close everything with **⌃⌥⌘X**.

The first run asks for **Screen Recording** permission for Pinpane. Grant it to name windows
from the terminal (step 2); `--pick` works without it.

## 2. Choosing windows from the terminal

```bash
pinpane list                 # windows on this desktop (--all: every desktop, --json: JSON)
pinpane open safari          # a window whose app or title matches (--first if several do)
pinpane open --app Notes     # a window of this app
pinpane open --window-id 4512   # a window ID from `pinpane list`
```

Or run `pinpane` on its own for a menu: float a window, a video or a region, or manage the
floating ones.

<img src="images/terminal-menu.png" width="480" alt="The pinpane terminal menu">

`pinpane <command> --help` lists every option.

## 3. Shaping the floating window

Set options when opening, or change them later with `pinpane set <ID>`:

```bash
pinpane open --app Notes --opacity 0.6 --width 640
pinpane set 1 --opacity 1
pinpane set 1 --fade on              # almost transparent while the pointer is over it
pinpane set 1 --click-through on     # clicks go to the windows behind it
pinpane set 1 --bubble on            # shrink to a bubble with the app's icon; click it to restore
```

- **Crop** to part of the source: `--crop X,Y,WIDTH,HEIGHT` in points from the source's top-left,
  e.g. `pinpane open --app Terminal --crop 0,28,600,200`. `pinpane set 1 --crop off` shows it all.
- **Click-through** means the mouse can't move or close it either: undo it with
  `pinpane set <ID> --click-through off`, the menu bar, or ⌃⌥⌘X.

The floating window follows its source: it reshapes when the source is resized, freezes while the
source is minimized, and closes when the source closes.

## 4. Reaching into the source

- **Scroll** over the floating window to scroll the source.
- **⌘-click** a button in it to press that button in the source.

Both work in native Mac apps (TextEdit, Notes, Finder, …), not in web pages, Chrome or Electron
apps (VS Code, Slack). Plain clicks never reach the source. Double-click, scroll and ⌘-click need
**Accessibility** permission, which macOS asks for the first time.

## 5. Videos

```bash
pinpane video youtube        # same as: pinpane open --video youtube
```

Floats only the video playing in a Chromium browser window (Chrome, Brave, Edge, Arc, Vivaldi,
Chromium), using the browser's Picture in Picture. It keeps playing when you switch tabs, and
shows a play/pause bar when the pointer is over it.

One-time setup in the browser: **View → Developer → Allow JavaScript from Apple Events**.

Control it from anywhere:

```bash
pinpane media toggle         # play/pause (also: back, forward, mute)
```

or with the hotkeys ⌃⌥⌘Space (play/pause) and ⌃⌥⌘← / → (10 s back / forward), which act on the
newest video window. `--no-pip` crops the browser window to the video instead of using Picture in
Picture.

## 6. Screen regions

```bash
pinpane open --region            # drag out a rectangle; Esc cancels
pinpane open --region 0,0,400,300   # or X,Y,WIDTH,HEIGHT in points from the main display's top-left
```

Floats a fixed part of the screen instead of a window: part of a dashboard, a chart, a corner of
another display.

## 7. The menu bar and hotkeys

Open `Pinpane.app` like any other app, or run any `pinpane` command that needs it, to start Pinpane.
It has no window or Dock icon of its own. While Pinpane runs, a pin icon in the menu bar lists the
floating windows (each with the same menu as its right-click) and offers Pick a Window…, Float a
Region…, Float Window, Float Video, a Status submenu (permissions, browsers), Close All Floating
Windows and Quit Pinpane.

<img src="images/menubar.png" width="320" alt="Pinpane's menu bar menu">

| Hotkey | Does |
|---|---|
| ⌃⌥⌘F | Float the window you're looking at |
| ⌃⌥⌘X | Close every floating window |
| ⌃⌥⌘Space | Play/pause the newest video window |
| ⌃⌥⌘← / → | Back / forward 10 s in it |

`pinpane doctor` shows whether each hotkey is registered or taken by another app.

## 8. Settings

Defaults for new floating windows live in
`~/Library/Application Support/Pinpane/config.toml`. The file is optional; `pinpane config` shows
its path, the settings in effect, or this example when it doesn't exist:

```toml
[general]
restore = false  # reopen the floating windows that were open when Pinpane stopped

[window]
width = 480      # maximum initial size of a new floating window, in points (at least 50)
height = 480
opacity = 1.0    # 0.1 to 1
fade = false     # turn almost transparent while the pointer is over the window

[video]
pip = true       # Float Video uses Picture in Picture (false: crop, like --no-pip)
```

Edits apply to the next window you open; no restart needed. Command-line flags win over the file.
A mistake in the file (unknown key, value out of range, broken TOML) makes opening fail with the
line number, and `pinpane doctor` flags it.

## 9. Restore and start at login

```bash
pinpane login on             # start Pinpane when you log in (off undoes it)
```

With `restore = true` under `[general]`, the floating windows that were open when Pinpane stopped
(quit, `pinpane stop`, logout) come back with their position and look. A window you closed
yourself doesn't come back. Pinpane looks for 2 minutes while apps start; video windows aren't restored.

- **Windows** are matched by app and title. If no title matches and the app has exactly one window, Pinpane
  takes that one: a guess, since titles change often. If several windows have the saved title, none is
  floated.
- **Screen regions** move along with their display. If it isn't connected, or the region no longer fits on
  it, the region isn't floated. Regions saved before v0.11 reopen at the same coordinates, on whichever
  display is there; float the region again to tie it to its display.

A saved window that can't be reopened stays saved for the next start, unless its app had no windows during
those 2 minutes. Closing all windows (⌃⌥⌘X) stops a restore still in progress. To forget all saved
windows, start Pinpane once with `restore = false`.

## 10. Command reference

| Command | Does |
|---|---|
| `pinpane` | Interactive menu |
| `pinpane list` | Windows that can be floated |
| `pinpane open …` | Float a window, `--pick`, `--region` or `--video` |
| `pinpane video …` | Float only a browser video |
| `pinpane sessions` | Floating windows (`--json`) |
| `pinpane set <ID> …` | Change opacity, crop, click-through, bubble, fade |
| `pinpane media …` | Control a video window |
| `pinpane close <ID>` | Close one (`--all`: every one) |
| `pinpane doctor` | Check permissions, hotkeys, browsers, config |
| `pinpane config` | Show the config file and settings in effect |
| `pinpane login on\|off` | Start at login |
| `pinpane start` / `stop` | The background process (other commands start it when needed) |
| `pinpane panic` | Kill the background process right away, even if it hangs |
| `pinpane completions <shell>` | Tab completion for zsh, bash, fish, elvish, powershell |

Tab completion for zsh:

```bash
mkdir -p ~/.zfunc && pinpane completions zsh > ~/.zfunc/_pinpane
# once, in ~/.zshrc, before `compinit`:  fpath=(~/.zfunc $fpath)
```

**Exit codes** (stable, for scripts): `0` ok · `1` error · `2` usage error · `3` permission
missing · `4` window or session not found · `5` background process unreachable.

Something not working? See [troubleshooting.md](troubleshooting.md).
