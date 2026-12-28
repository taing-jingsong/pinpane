<p align="center"><img src="docs/images/icon.png" width="128" alt="Pinpane icon"></p>

<h1 align="center">Pinpane</h1>

<p align="center">Pin a live view of any window, video or screen region on top of your Mac's desktop.</p>

<p align="center">
  <a href="https://github.com/taing-jingsong/pinpane/actions/workflows/ci.yml"><img src="https://github.com/taing-jingsong/pinpane/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/macOS-14%2B-blue" alt="macOS 14+">
  <img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green" alt="License: MIT or Apache-2.0">
</p>

<!-- Hero GIF goes here once recorded: <p align="center"><img src="docs/images/demo.gif" width="720" alt="Floating a window with Pinpane"></p> -->

Keep an eye on a build log, a chat, a dashboard or a video while you work in another app or on another desktop. Pinpane floats a small, always-on-top copy of it that updates live, never steals focus, and stays out of your screenshots and screen sharing.

- **Any window**: from the terminal, the menu bar, a hotkey, or the macOS window picker.
- **Just the video**: a browser video in Picture in Picture, with play/pause on hover.
- **A screen region**: drag out a rectangle and float it.
- **Yours to tune**: opacity, fade on hover, click-through, crop, a small bubble, snapping to screen edges.
- **Comes back**: optional restore of your floating windows after a restart or login.
- **Local**: written in Rust, no telemetry, no account, no network.

> **Status: preview (v0.10), macOS only.** A Windows version is planned.

## Install

Needs macOS 14 or later on a Mac with Apple silicon.

1. Download `Pinpane-<version>.zip` from [Releases](https://github.com/taing-jingsong/pinpane/releases), unzip it and move `Pinpane.app` to `/Applications`.
2. Pinpane isn't notarized by Apple yet, so allow it once:
   `xattr -dr com.apple.quarantine /Applications/Pinpane.app`
   (or try to open it, then click **Open Anyway** in System Settings → Privacy & Security).
3. Open Pinpane. It has no window or Dock icon: look for the **pin icon in the menu bar**.
4. For the terminal, add the command to your PATH:
   ```bash
   mkdir -p ~/.local/bin && ln -sf /Applications/Pinpane.app/Contents/MacOS/pinpane ~/.local/bin/pinpane
   pinpane doctor
   ```

Link the command, don't copy it: it must stay inside `Pinpane.app` so macOS gives the permissions to Pinpane. After an update, macOS may ask for the permissions again ([how to reset them](docs/troubleshooting.md#permission-missing-exit-code-3)). Building from source: [CONTRIBUTING.md](CONTRIBUTING.md).

## Quick start

**From the menu bar:** click the pin icon, choose **Pick a Window…**, then click any window.

<img src="docs/images/menubar.png" width="320" alt="Pinpane's menu bar menu">

**From the terminal:**

```bash
pinpane                  # a menu: float a window, a video or a region, manage floating ones
pinpane open --pick      # click any window to float it
pinpane open safari      # or name it
```

<img src="docs/images/terminal-menu.png" width="480" alt="The pinpane terminal menu">

Drag the floating window anywhere; it snaps to screen edges. **Right-click** it for opacity, fade, bubble and close. **Double-click** it to jump to the source window. **⌃⌥⌘X** closes all of them.

The first run asks for **Screen Recording** permission. Without it, `--pick` still works.

## Learn more

- [User guide](docs/guide.md): a step-by-step tutorial, then every command, the floating window, video, regions, hotkeys, settings, restore.
- [Troubleshooting](docs/troubleshooting.md): permissions, frozen or blank browser windows, the background process.
- [Compatibility](docs/compatibility.md): what was tested on which macOS versions and apps.
- [Contributing](CONTRIBUTING.md), [development notes](docs/development.md) and [changelog](CHANGELOG.md).
- [Security](SECURITY.md): what Pinpane can access, and how to report a vulnerability.

## Known limitations

- Plain clicks don't reach the source app. Scrolling and ⌘-clicking buttons work in native Mac apps only.
- Protected content (DRM video) shows black, by design.
- Browsers stop drawing a hidden window after about 2 minutes; see [Troubleshooting](docs/troubleshooting.md#a-floating-browser-window-freezes-or-goes-blank).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
