# Compatibility

What Pinpane has been tested on, and what is known not to work. Tested on one Mac: Apple
silicon, macOS 26.5. The details and measurements are in [feasibility.md](feasibility.md).

## macOS

| Version | Status |
|---|---|
| macOS 26 | ✅ Tested (26.5) |
| macOS 15.2 – 25 | Should work; not tested |
| macOS 14 – 15.1 | Should work, except `--pick` / Pick a Window…, which needs 15.2 (Pinpane says so) |
| macOS 13 and older | ❌ Not supported (the app requires macOS 14) |

Intel Macs: should work, not tested.

## Floating a window

| Source | Live view | Scroll / ⌘-click forwarding | Notes |
|---|---|---|---|
| Native Mac apps (TextEdit, Notes, Finder, QuickTime) | ✅ ~30 FPS, also covered or on another desktop | ✅ | |
| Chrome, Brave, Edge, Arc, Vivaldi | ✅ on another desktop; ⚠️ stutters when covered on the desktop you're looking at | ❌ | Stops drawing ~2 min after it is hidden, unless started with `--disable-backgrounding-occluded-windows` (`pinpane doctor` checks) |
| Safari | ✅ while visible | ❌ | Turns black ~2 min after it is hidden; no fix |
| Electron apps (VS Code tested) | ✅ | ❌ | |
| DRM video (Netflix, Apple TV+) | ❌ black, by design | – | |

A minimized source freezes on its last frame and comes back live when restored. A resized source
reshapes the floating window.

## Video windows (`pinpane video`)

| Browser | Status |
|---|---|
| Chrome, Brave | ✅ Tested (YouTube, local files), Picture in Picture and crop mode |
| Edge, Arc, Vivaldi, Chromium | Should work (same scripting interface); not tested |
| Safari, Firefox | ❌ Not supported |

Needs the browser's **View → Developer → Allow JavaScript from Apple Events** and, the first
time, permission for Pinpane to control the browser.

## Not tested

- More than one display (regions and the region selector on a second screen, unplugging a display
  while windows float: a restored window then opens centered).
- Changing display scaling while a window floats.
- A real logout and login with `restore = true` (stop and start was tested).
- Installing the release zip on another Mac.
