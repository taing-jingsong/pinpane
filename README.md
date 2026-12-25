# Pinpane

Pin a live view of any window on top of your desktop, like Android's floating windows, for macOS and Windows. Driven from the command line, written in Rust, and entirely local: no telemetry, no cloud.

> **Status: early preview (v0.1 in progress), macOS 14+ only.** See [docs/PROJECT_PLAN.md](docs/PROJECT_PLAN.md) for the plan.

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

```bash
pinpane list                    # windows on this desktop, and how many are elsewhere (--all: every desktop, --json: JSON)
pinpane open --app Safari       # float a live view; prints its session ID and returns
pinpane open --title "build log" --first
pinpane open --window-id 12345 --width 640 --height 400
pinpane open --app Notes --opacity 0.6 --click-through on
pinpane open --app Terminal --crop 0,28,600,200   # only part: X,Y,WIDTH,HEIGHT in points from the top-left
pinpane set 1 --opacity 1 --click-through off   # change a floating window later (--crop off: whole window)
pinpane set 1 --bubble on       # shrink it to a bubble (or click its yellow button); click the bubble to restore
pinpane sessions                # floating windows (--json: JSON)
pinpane close 1                 # close one (--all: every one)
pinpane start | stop            # background process (other commands start it when needed)
pinpane panic                   # emergency stop: kill it right away, even if it hangs
```

While Pinpane runs, a pin icon in the menu bar offers **Close All Floating Windows** and **Quit Pinpane**, and two global hotkeys work in any app:

- **⌃⌥⌘F** floats the window you're looking at.
- **⌃⌥⌘X** closes every floating window.

`pinpane doctor` shows whether each hotkey is registered or taken by another app.

The floating window stays on top, follows you across desktops and fullscreen apps, never takes focus, and is hidden from screenshots and screen sharing. It closes by itself when the source window closes, and snaps flush to a screen edge or corner when you drop it within 20 points of one. Double-click its picture to jump to the source window: Pinpane brings it to the front, switching desktops if needed (this needs Accessibility permission, which macOS asks for the first time). Scrolling over the picture scrolls the source window, and ⌘-clicking a button in the picture presses it, in native Mac apps such as TextEdit, Notes and Finder; web pages, Chrome and Electron apps (VS Code, Slack) don't work this way, and neither does a source window on a desktop you're not looking at (Pinpane beeps when there is nothing to press). With `--click-through on`, clicks go to the windows behind it, so you can't move or close it with the mouse: use `pinpane set <ID> --click-through off`, `pinpane close` or ⌃⌥⌘X.

**Exit codes:** `0` ok · `1` error · `2` usage error · `3` permission missing · `4` window or session not found · `5` background process unreachable.

## Known limitations

- macOS only; Windows is planned (plan §9).
- Plain clicks don't reach the source app; ⌘-clicks (buttons only) and scrolls reach it only in native Mac apps (see [docs/feasibility.md](docs/feasibility.md), spikes E5 and E8).
- Protected content (e.g. DRM video) shows black, by design.
- Browsers stop drawing a window nobody can see about 2 minutes after it is hidden, so a floating video freezes or goes blank. Chrome, Brave, Edge, Arc, Chromium and Vivaldi keep drawing when started with `--disable-backgrounding-occluded-windows`: quit the browser, then run `open -a "Brave Browser" --args --disable-backgrounding-occluded-windows` (the switch lasts until the browser quits). `pinpane doctor` shows which running browsers have it. Safari has no such option (spike E10).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
