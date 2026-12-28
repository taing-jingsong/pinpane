# Troubleshooting

Start with `pinpane doctor`: it checks permissions, hotkeys, running browsers and the config file,
and says how to fix what it finds.

## macOS says Pinpane "can't be opened" or is damaged

Pinpane isn't notarized by Apple yet. Allow it once:

```bash
xattr -dr com.apple.quarantine /Applications/Pinpane.app
```

or try to open it, then click **Open Anyway** in System Settings → Privacy & Security.

## "permission missing" (exit code 3)

Pinpane needs **Screen Recording** to list and float windows by name. Enable Pinpane in System
Settings → Privacy & Security → Screen & System Audio Recording, then try again. Without it,
`pinpane open --pick` (or the menu bar's Pick a Window…) still works.

**Enabled, but still denied?** The permission belongs to an older copy of Pinpane with a different
signature (after reinstalling or building it yourself). Reset Pinpane's entry only, then grant it
again:

```bash
tccutil reset ScreenCapture dev.pinpane.app
```

Don't use `tccutil reset All`: it also removes Pinpane's other permissions.

## Double-click, scroll or ⌘-click do nothing

They need **Accessibility** permission (System Settings → Privacy & Security → Accessibility).
Scroll and ⌘-click only reach native Mac apps; web pages, Chrome and Electron apps (VS Code, Slack)
ignore them.

## A floating browser window freezes or goes blank

Browsers stop drawing a window nobody can see about 2 minutes after it is hidden. Chrome, Brave,
Edge, Arc, Vivaldi and Chromium keep drawing when started with a switch. Quit the browser, then:

```bash
open -a "Brave Browser" --args --disable-backgrounding-occluded-windows
```

The switch lasts until the browser quits; `pinpane doctor` shows which running browsers have it.
Safari has no such option. For videos, `pinpane video` avoids the problem.

## A floating Chrome window stutters

Chromium browsers hold back frames of a window that is covered on the desktop you're looking at.
Keep the source window on another desktop, or use `pinpane video` for videos.

## `pinpane video` fails

- Turn on **View → Developer → Allow JavaScript from Apple Events** in the browser.
- The first time, macOS asks whether Pinpane may control the browser: allow it (System Settings →
  Privacy & Security → Automation).
- It works in Chromium browsers only (Chrome, Brave, Edge, Arc, Vivaldi, Chromium), and needs a
  `<video>` playing in the tab.

## A video shows black

Protected (DRM) content, such as some streaming services, is blacked out by macOS for every screen
capture. That's by design and can't be worked around.

## A hotkey doesn't work

Another app may have taken it first: `pinpane doctor` shows each hotkey as ok or taken.

## "background process did not start" or "unreachable" (exit code 5)

Pinpane runs a background process that owns the floating windows. Look at its log, whose path
`pinpane doctor` prints (`$TMPDIR/pinpane-daemon.log`). If it hangs:

```bash
pinpane panic                # kill it right away
pinpane start                # start it again
```

## A floating window can't be moved or closed

It's probably in click-through mode, so the mouse goes to the window behind it. Use
`pinpane set <ID> --click-through off`, the menu bar's entry for it, or ⌃⌥⌘X to close all.

## The config file is rejected

Opening fails with the file's path and line. Run `pinpane config` to see the valid keys and values,
or delete `~/Library/Application Support/Pinpane/config.toml` to go back to the defaults.

## My floating windows didn't come back

Restore needs `restore = true` under `[general]`, a valid config file and Screen Recording permission. The
log (`pinpane doctor` prints its path) says what was missing. Fix it, then run `pinpane stop` and
`pinpane start`: the saved windows are kept meanwhile.

A broken list is copied to `sessions.json.bak1` (then `.bak2`…) in `~/Library/Application Support/Pinpane`.

Still stuck? Open an issue with the output of `pinpane doctor` and the end of the log.
