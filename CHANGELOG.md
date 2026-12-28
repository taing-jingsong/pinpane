# Changelog

All notable changes to Pinpane are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `pinpane list --json` and `sessions --json` include the app's `bundle_id`.

### Changed

- Session restore no longer picks one of several windows with the same title: none is floated, and the entry
  stays saved. Apps are matched by bundle ID when it is known.
- The log says why a floating window ended by itself. It no longer contains window titles or search words, so
  it is safer to post in a bug report.
- Closing all floating windows (⌃⌥⌘X, the menu, `pinpane close --all`) also stops a restore still in
  progress. Windows it hadn't reopened yet stay saved for the next start.

### Fixed

- Session restore no longer loses the saved windows when the config file is invalid, Screen Recording
  permission is missing, or a window can't be told apart or floated: they stay saved for the next start.
- A broken `sessions.json` is copied to `sessions.json.bak1` (then `.bak2`…) before a new list is saved. If
  it can't be read or copied, it is left untouched.
- Two floating crops of one window both come back to it; the second could show another window of the app.
- A restored screen region follows its display when displays are rearranged, and isn't floated while that
  display is missing. It could show a different display.
- The background process serves at most 32 connections at once and drops a client that doesn't send its
  request within 5 seconds, so a stuck script can't pile up work in it.
- Floating windows no longer close when the screen locks or the display turns off, and moving a window no longer
  closes its bubble. Floating screen regions still end when the display turns off.
- A floating window now ends when the last window of a running app closes. It stayed open, frozen.
- Pinpane no longer freezes for moments while the app behind a bubble or a minimized window hangs.

## [0.10.1] - 2026-12-28

### Added

- CI: fmt, clippy and tests on GitHub Actions (macOS) for every push to main and every pull request.
- Docs: a shorter README, a user guide (`docs/guide.md`), troubleshooting (`docs/troubleshooting.md`)
  and `CONTRIBUTING.md`.
- Debug builds started with `PINPANE_SCREENSHOTS=1` show floating windows in screenshots, for the docs.
- `SECURITY.md`, issue and pull request templates.

### Changed

- The release zip is ad-hoc signed and no longer contains personal details. macOS asks for the
  permissions again after updating.

### Fixed

- Opening `Pinpane.app` from Finder, Spotlight or Login Items starts Pinpane and shows its menu bar
  icon. Before, it quit at once without showing anything.

## [0.10.0] - 2026-12-25

### Added

- App icon (a window with a pin), shown in System Settings, permission prompts, Login Items and
  Finder. `scripts/make-icon.sh` redraws `assets/Pinpane.icns`.
- `scripts/bundle-macos.sh --release`: optimized, signed app zipped to
  `target/Pinpane-<version>.zip` (not notarized), with download instructions in the README.
- `docs/compatibility.md`: tested macOS versions, apps and browsers, and what isn't tested.

## [0.9.1] - 2026-12-25

### Fixed

- Session restore: a window whose saved crop or bubble no longer applies is restored once, not
  floated again every 5 s; a window closed while its app keeps running is no longer restored
  (only ones whose app quit, as at logout); a saved position on a display that is no longer
  connected is ignored, so the window opens centered instead of off-screen.
- A window picker left alone for 2 minutes is put away, instead of staying on screen and
  ignoring the choice.
- Float a Region: a drag that starts on the hint label in the middle now selects too.
- "did not start within 5 s" now names the log file, `$TMPDIR/pinpane-daemon.log`.

### Removed

- `pinpane debug pick-capture` (the E7 spike; `pinpane open --pick` does the same).

## [0.9.0] - 2026-12-25

### Added

- Fade on hover: a floating window turns almost transparent while the pointer is over it, to
  show what's behind. Per window from the right-click or menu bar menu, `--fade on|off` on
  `open`/`set`, or `fade = true` in the config for new windows. Not on video windows.
- Float a region of the screen instead of a window: `pinpane open --region X,Y,W,H` (points
  from the main display's top-left corner), or `--region` alone to drag out a rectangle (Esc
  cancels). Also "Float a Region…" in the menu bar and the terminal menu. Regions are restored
  with the session.

## [0.8.0] - 2026-12-25

### Added

- Saved settings in `~/Library/Application Support/Pinpane/config.toml` (optional): the size and
  opacity of new floating windows, and whether Float Video uses Picture in Picture. Flags still
  win. `pinpane config` shows the file and the settings in effect; `pinpane doctor` checks it.
- Right-click (or ⌃-click) a floating window for its menu: media controls on video windows,
  opacity, click-through, bubble, close. The same menu as the window's entry in the menu bar.
- Session restore: with `restore = true` under `[general]` in the config, the floating windows
  open when Pinpane stopped (quit, `pinpane stop`, logout) come back at the next start, in the
  same place, found by app and title. Video windows are not restored.
- `pinpane login on|off` starts Pinpane when you log in.

## [0.7.1] - 2026-12-25

### Fixed

- A floating window follows its source's size: after the source is resized or goes fullscreen,
  it shows the new size sharply and takes the new shape (it kept the old size before).
- Double-click (jump to the source) and ⌘-click / scroll on a picked window work without Screen
  Recording permission; they beeped before.

## [0.7.0] - 2026-12-25

### Added

- The background process logs to `$TMPDIR/pinpane-daemon.log` (start, stop, failed commands,
  video windows that lose their page, crashes); `pinpane doctor` shows the path. It starts afresh
  past 1 MB.
- A window chosen with `pinpane open --pick` or the menu bar's Pick a Window… floats without
  Screen Recording permission (captured through the macOS picker). Everything else still needs
  it; `pinpane doctor` says so when it's missing.

## [0.6.0] - 2026-12-24

Pick a window by clicking it, and tab completion for the command line.

### Added

- `--pick` (on `open` and `video`), "Pick a Window…" in the menu bar and "Pick a window" in the
  terminal menu: click the window to float in the macOS window picker (macOS 15.2 or later).
- `pinpane completions zsh|bash|fish|elvish|powershell` prints a tab-completion script (see
  `docs/development.md`).

## [0.5.0] - 2026-12-24

Video mode: float just the video from a browser, as Picture in Picture that follows you to every
desktop, with media controls. Plus menus in the menu bar and in the terminal.

### Added

- ⌘-click a button in a floating window's picture to press it in the source window, in native
  Mac apps on a desktop that is showing. Pinpane beeps when there is nothing to press there (web
  pages, Chrome and Electron apps).
- `pinpane doctor` lists running Chromium browsers (Chrome, Brave, Edge, Arc, Chromium, Vivaldi)
  and warns when one was started without `--disable-backgrounding-occluded-windows`: without it,
  a floating video freezes about 2 minutes after the browser window is hidden.
- `pinpane open --video` floats only the video playing in a Chromium browser window, found
  through the browser's "Allow JavaScript from Apple Events" setting. Measured once at open: the
  crop does not follow later scrolling or resizing. Copy-protected (DRM) video, pages without a
  video and other browsers are refused with a clear message.
- A `--video` floating window shows a media bar while the pointer is over it: back 10 s,
  play/pause, forward 10 s, mute, and the time. Once a second Pinpane re-reads the page, so the
  crop follows the video when the page scrolls or the browser window is resized.
- `pinpane media toggle|back|forward|mute [ID]` controls the video of a `--video` session, and
  hotkeys ⌃⌥⌘Space (play/pause), ⌃⌥⌘← and ⌃⌥⌘→ (10 s back and forward) control the newest one.
- The menu bar menu manages floating windows: float any window or a browser video, and per
  floating window play/pause, seek, mute, opacity, click-through, bubble and close. A Status
  submenu shows permissions and browsers that would freeze hidden videos. Errors show in an
  alert.
- `pinpane` without a command, in a terminal, opens an arrow-key menu: float a window or a
  video from a filterable list, manage floating windows, check setup. In scripts it still prints
  the help and exits 2.
- `pinpane open brave` floats the window whose app name or title contains the words (a list to
  choose from in a terminal when several match), and `pinpane video brave` is `open --video`.
- `set`, `close` and `media` take no session ID when only one window (one video window for
  `media`) floats; in a terminal, Pinpane asks which one when there are several.
- `pinpane sessions` marks video windows.
- When a `--video` window's tab goes to the background, the floating window says so instead of
  showing the tab now in front, and media buttons do nothing until the tab is back.
- Picture in Picture windows (and other titled floating windows) can be listed and floated.
- `--video` (and `pinpane video`, Float Video in both menus) now opens the browser's Picture in
  Picture and floats that: only the video, still playing when you switch tabs, on every desktop.
  Media controls reach the video's tab whichever tab is in front, and closing the floating
  window leaves Picture in Picture. `--no-pip` crops the browser window as before. When the
  video is in a tab that isn't in front, Pinpane names that tab (browsers only let the tab in
  front start Picture in Picture).

### Fixed

- A crop is checked against the source window's current size, not its size when floating
  started, so a window that grew can be cropped to its new area.

### Known limitations

- Video mode works with Chromium browsers (Chrome, Brave, Edge, Vivaldi, Chromium; Arc
  untested) and needs the browser's View → Developer → Allow JavaScript from Apple Events.
- Start the browser with `--disable-backgrounding-occluded-windows` (`pinpane doctor` checks),
  or a hidden video freezes after about 2 minutes.
- Picture in Picture starts only from the tab in front; its sharpness is limited by the size of
  the browser's Picture in Picture window.
- Starting Picture in Picture or unmuted playback presses one key in the background, which types
  an "x" if a text field in the page has focus.
- Copy-protected (DRM) video can't be floated; videos inside embedded players aren't found.
- After installing a new build, run `pinpane stop` so the old background process is replaced.

## [0.4.0] - 2026-12-23

Floating windows start to talk back: jump to the source and scroll it from the picture.

### Added

- Jump to source: double-click a floating window's picture to bring the real window to the front,
  switching desktops if needed. Needs Accessibility permission; `pinpane doctor` shows it.
- Scroll-through: scrolling over a floating window scrolls the source window, in native Mac apps
  (not web pages, Chrome or Electron apps), when the source is on a desktop that is showing.

### Fixed

- A floating window, or bubble, whose source window closed stayed open while the source app kept
  running. Pinpane now closes it within about 2 seconds (about 30 seconds without Accessibility
  permission). A minimized source keeps its floating window.

### Known limitations

- Clicks do not reach the source app; scrolling works only in native Mac apps on a desktop that
  is showing.
- A crop does not follow the source window if it is resized later.
- Snapping distance, bubble size and hotkeys are fixed; there is no config file yet.
- After installing a new build, run `pinpane stop` so the old background process is replaced.

## [0.3.0] - 2026-12-23

Floating windows become adjustable: see-through, click-through, cropped, snapped to edges, or
shrunk to a bubble.

### Added

- `pinpane set <ID> --opacity <0.1–1> --click-through on|off --crop X,Y,W,H|off`, and the same
  options on `pinpane open`. Cropping shows only part of the window; the floating window takes
  its shape.
- Bubbles: a floating window's yellow button (or `--bubble on`) shrinks it to the app's icon,
  which docks to the nearer screen side and can be dragged. Click it to restore the window where
  it was. Capture pauses meanwhile. `pinpane sessions` marks bubbles.
- Floating windows snap to a screen edge or corner when dropped within 20 points of it.

### Changed

- `pinpane list` says how many windows are on other desktops, so a fullscreen terminal no
  longer looks like the only window.

### Known limitations

- Preview only: clicks and scrolls do not reach the source app (spike E5).
- A crop does not follow the source window if it is resized later.
- Snapping distance, bubble size and hotkeys are fixed; there is no config file yet.
- After installing a new build, run `pinpane stop` so the old background process is replaced.

## [0.2.0] - 2026-12-23

Pinpane becomes a background utility: commands return right away, and floating windows stay
until you close them.

### Added

- Background process: `pinpane start` and `pinpane stop`. It runs inside Pinpane.app and listens
  on a Unix socket only the current user can reach.
- `pinpane sessions [--json]` and `pinpane close <ID>|--all`.
- Menu bar item with "Close All Floating Windows" and "Quit Pinpane".
- `pinpane panic`: kills the background process without talking to it.
- Global hotkeys: ⌃⌥⌘F floats the front window, ⌃⌥⌘X closes every floating window.
  `pinpane doctor` reports whether each one is registered.
- Exit code `5`: background process unreachable. Exit code `4` also covers unknown session IDs.

### Changed

- Commands run in the background process, so `pinpane open` returns right away with a session
  ID, and output is printed live. This fixes the two known limitations of 0.1.0.
- The floating window closing, or its source window closing, ends that session only.
- Hidden `debug` commands now run in the calling process; use `scripts/bundle-macos.sh --run`.

### Known limitations

- Preview only: clicks and scrolls do not reach the source app (spike E5).
- Hotkeys are fixed; there is no config file yet.
- After installing a new build, run `pinpane stop` so the old background process is replaced.

## [0.1.0] - 2026-12-23

First preview release: float a live view of any window on macOS 14+.

### Added

- `pinpane list [--json] [--all]`: list windows on this desktop, or on all desktops.
- `pinpane open --window-id | --app | --title [--first] [--width --height]`: float a live,
  always-on-top view of a window. It follows you across desktops and fullscreen apps, never
  takes focus, keeps the source's aspect ratio, and is hidden from screenshots and screen sharing.
  It closes by itself when the source window closes.
- `pinpane doctor`: check macOS version and permissions.
- Stable exit codes: `0` ok, `1` error, `2` usage error, `3` permission missing, `4` window not found.
- `scripts/bundle-macos.sh`: build and sign `Pinpane.app` so permissions persist across rebuilds.

### Known limitations

- macOS only.
- Preview only: clicks and scrolls do not reach the source app (spike E5).
- `pinpane open` runs until the floating window is closed; Ctrl-C does not close it.
- Command output appears when the command finishes.

[Unreleased]: https://github.com/taing-jingsong/pinpane/compare/v0.10.1...HEAD
[0.10.1]: https://github.com/taing-jingsong/pinpane/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/taing-jingsong/pinpane/compare/v0.9.1...v0.10.0
[0.9.1]: https://github.com/taing-jingsong/pinpane/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/taing-jingsong/pinpane/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/taing-jingsong/pinpane/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/taing-jingsong/pinpane/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/taing-jingsong/pinpane/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/taing-jingsong/pinpane/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/taing-jingsong/pinpane/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/taing-jingsong/pinpane/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/taing-jingsong/pinpane/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/taing-jingsong/pinpane/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/taing-jingsong/pinpane/releases/tag/v0.1.0
