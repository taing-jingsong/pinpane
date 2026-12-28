# Implementation plan: v0.11 and v0.12

Written 2026-12-28 at v0.10.1; revised the same day after a second review, again checked against the
source. v0.11 makes floating windows and saved sessions dependable; v0.12 adds named layouts. Each step is
one reviewable change, approved before the next.

**Status (2026-12-28):** steps 1, 6, 2 and 3 are done, and all but 6 were also tried in the running app (macOS
26.5.2), except a start without Screen Recording permission and a real second display. Step 4: the
logging is implemented, spike E14 is partly run (`docs/feasibility.md`), and the watchdog bugs it found are fixed. Everything else: not started. Order: 1, 6, 2, 3, 4, 5, 7.

## Findings

Line numbers are for commit `91ad411`. "Confirmed" means it follows from the code; none has been
reproduced in the running app.

### Confirmed defects

1. **A config mistake erases the saved windows.** An invalid `config.toml` turns restore off without a log
   line (`daemon.rs:122`), and two seconds later `save_sessions` writes an empty list (`daemon.rs:713`).
2. **An unreadable `sessions.json` is erased.** `restore::load` (`restore.rs:33`) turns every error into an
   empty list, which is then saved over the file.
3. **Missing Screen Recording permission erases the saved windows.** `restore_pending` ignores
   the error from `list_windows` (`daemon.rs:727`), drops the list after 2 minutes (`daemon.rs:733`), and
   the next save removes it from disk. This matters for updates: release builds are ad-hoc signed, so macOS
   can forget the permission each time.
4. **Restore can float the wrong window.** `restore::find` (`restore.rs:75`) skips windows already floated,
   then accepts the app's only *remaining* one. Two floating crops of window A, with window B of
   the same app open, come back as A and B. A test asserts this fallback (`restore.rs:128`).
5. **A region can show a different display.** `start_region` takes any display containing the rectangle
   (`capture.rs:282`), and `Saved` stores no display. After a rearrangement, a restored region can show
   something the user never chose.
6. **Every capture stop ends the session, and the reason is lost.** `overlay.rs:893` passes on any error;
   `daemon.rs:655` only checks that there was one. A bubble that can't resume always reports "source
   closed" (`overlay.rs:427`).
7. **IPC work is not bounded.** Each connection gets a thread with no limit (`daemon.rs:130`), and replies have no
   write timeout. If a thread can't be created, `thread::spawn` panics and ends the listener. If `accept`
   keeps failing, `flatten()` spins.
8. **Window titles reach the log**: whole failed requests (`daemon.rs:155`), restore messages
   (`daemon.rs:734`, `758`, `778`, `790`) and "several windows match" errors.

### Potential risks, to test

- Sleep, lock or display changes may close floating windows, through a stream stop or through the one-second
  watchdog (`overlay.rs:443`) if Accessibility reports no window while locked.
- The watchdog asks Accessibility on the main thread (`overlay.rs:463`). For a bubble or a minimized source
  that is once a second, so a hung source app could stall every floating window.
- A capture start that times out after 10 s is abandoned, not stopped, and may still report later.
- AppKit can keep a closed panel alive, and with it the last frame in its layer.

### Pending restores and periodic saves

A save *during* the 2 minutes is safe: `merge` adds the pending windows to every list it writes. They are lost
only when the 2 minutes end. That is right for a window that no longer exists, wrong in finding 3.

## v0.11: reliability

### Step 1. Never erase saved windows by mistake (findings 1–3): implemented

Files: `restore.rs`, `daemon.rs`.

`restore::Store` holds the path, whether the file may be written, and what it holds now, as separate
fields. Startup decides once:

| At startup | Pending list | Reopen | Saving |
|---|---|---|---|
| No `sessions.json` | empty | – | on |
| Valid file, `restore = true` | loaded | yes | on |
| Valid file, `restore = false` | empty | no | on: the file now follows the current windows, as before |
| Valid file, invalid config | loaded | no | on: every save still includes the old list |
| Broken JSON, backup made | empty | – | on |
| Broken JSON, backup failed | empty | – | **off** until Pinpane restarts |
| File can't be read | empty | – | **off** until Pinpane restarts |

- **Kept is not restoring.** `RESTORING` is true only while the 2-minute search runs. With an invalid config the
  search never starts, so those entries can't be reopened or expire.
- **When an entry is forgotten:** only if its app had no windows at the last look *and* every look at the window
  list worked. One failed look keeps everything. Unclear matches and windows or regions that failed to open
  (permission, missing display, capture error) always stay saved.
- **No duplicates:** `merge` leaves out a pending entry when the same app, title, crop and region is already listed.
- **Close all** (hotkey, menu, CLI) closes what is open and stops the search. Entries not reopened yet stay saved.
- **Backups:** a hard link to the first free `sessions.json.bakN`. The system refuses to link over an existing file,
  and the next save replaces the original by rename, so the old content stays in the backup.

Known limits: an app opened later than 2 minutes after login still loses its entry, as before. Unclear entries, such as
browser windows whose title changed, are tried again at every start until one matches or Pinpane starts with
`restore = false`.

Tests: every table row, existing backup kept, failed backup with repeated saves, new windows with an invalid config,
repeated merges, retry after a failed write. The search itself needs AppKit and permission: check it by hand.

By hand, with the real files copied aside: a config typo and a restart, then a new window, then fix and restart;
start without Screen Recording permission, wait 2 minutes, and check that `sessions.json` still has the windows.

### Step 2. Restore only the right source (findings 4 and 5): implemented

Files: `restore.rs`, `daemon.rs`, `capture.rs`, `macos.rs`.

What the source does today: regions are saved in **global** points from the main display's top-left
(`capture.rs:255`) and made display-relative only when capture starts. Negative coordinates work, since the check
uses each display's own frame. Retina is handled by the filter's scale. A moved display is not handled.

- **Windows:** identity is app, title and crop. A source is taken only for the *same crop*, so two crops of one window
  both return to it. An exact title comes first; the fallback applies only if the app has one window in total.
- **The single-window fallback is a guess**, kept because titles change often. Say so in the guide.
- **Several windows with the saved title are unclear**: none is floated, and the entry stays saved. This is
  stricter than today, which takes the first.
- **Bundle ID:** `WindowInfo` has none, but `to_info` already holds the `SCRunningApplication` that does. Add it as an
  optional field and prefer it over the app name. `list --json` gains a field.
- **Regions:** save the display's UUID (public `CGDisplayCreateUUIDFromDisplayID`) and its frame, next to the
  region's global coordinates; restore moves the region by as much as the display moved. Global coordinates
  stay in the file so 0.10.1 can still read it. The display is recorded when the capture starts, because a
  capture stays with its display. If the display is missing, or the region no longer fits after a
  resolution change, it stays saved and isn't floated.
- **Order:** entries whose exact title is open are restored first, so a guess can't take their window.
- **Old regions without a UUID** restore by global coordinates, as today, and are logged. They stay without a UUID in
  later saves, because the display is only assumed. Floating the region again gives it one.

Tests: two crops of one window with a second window open; several windows with one title; a renamed single window; a
region on a moved, missing, swapped, resized or negative-origin display; an old region stays without a UUID.

### Step 3. Bound IPC work (finding 7): implemented

File: `daemon.rs`.

- At most 32 connections at once, counted with one atomic; further ones are closed at once.
- Create threads with `thread::Builder`, so failure is logged, not a panic. Pause briefly after a failed `accept`.
- The permit is a value that frees its slot when dropped. It moves into the thread's closure, so a failed thread
  start, an early return and a panic all release it.
- Add a 5 s write timeout, and one 5 s deadline for the whole request. Today's timeout restarts with every
  byte, so a slow client could hold a connection for hours.
- Queued main-thread work is then bounded: `on_main` waits (`exec_sync`), so each connection has at most one job
  queued. A client that disconnects leaves only the job it already sent.

Tests: the limit; release on success, early return and failed thread start; malformed, incomplete and slow requests; a
client gone before the reply. By hand: 100 idle connections, after which `pinpane sessions` still works.

### Step 4. Log why windows close, then run spike E14 (findings 6 and 8)

Files: `daemon.rs`, `overlay.rs`, `capture.rs`, `docs/feasibility.md`.

- For each close the user didn't ask for, log: session ID, source kind (window, picked, region, video), origin
  (stream stopped, watchdog, resume failed), error domain and raw code. The mapping of codes to errors doesn't
  check the domain yet: E14 records which one macOS sends, and step 5 uses it.
- Remove titles and search text from the log: command name and error kind instead of the raw request, app name
  only in restore messages. Test this formatting.

Then run E14 with throwaway windows and record macOS version, hardware, capture type, expected and actual
result, code, and how many of three tries behaved the same:

- **System:** sleep/wake once and five times in a row; lock over a minute; display unplugged (holding the source,
  the floating window, or a region); scaling change.
- **Source:** minimize and restore; fullscreen and Spaces changes; ten minutes of static content; window closed;
  app quit; app hung while its window is a bubble.
- **User:** permission turned off; macOS "Stop Sharing".
- **Several:** five windows interrupted together. Repeat sleep and lock for picked, bubble and video windows.

Measure a baseline too (release build, documented Mac): CPU and memory when idle, with one, five and ten
windows, five bubbles, and after 50 open/close cycles. Record it; optimize only if something stands out.

Done when each event has a recorded result. **Events that close nothing get no recovery code**, and each problem gets
its own fix:

| Observed | Fix |
|---|---|
| ScreenCaptureKit stopped the stream | Step 5 |
| The watchdog closed a live window | Correct the watchdog's check; no capture restart |
| An Accessibility call blocked the main thread | Move that check to the panel's existing Accessibility thread |
| The user or a permission change ended it | Nothing: ending is right |

### Step 5. Recover from temporary stops (only what E14 shows)

Files: `capture.rs`, `overlay.rs`. Skip if E14 finds nothing to recover.

- **What to retry:** one function maps domain and code to retry or end, listing only codes E14 showed to be
  temporary. Everything else ends the session, always including `-3801` (permission) and `-3817`
  (stopped by the user).
- **State:** one optional value in `Inner`: attempt number and seconds to wait. None means running. Restarting is a
  synchronous call on the main thread, so it needs no third state unless starting becomes asynchronous.
- **Timing:** the existing watchdog retries after about 1, 2, 5, 10 and 30 s, then ends with the last error. The
  attempt count resets only after 60 s of steady capture, so short successes can't loop forever.
- **Restart:** keep the original `SCContentFilter` and start with it, which skips the slow window lookup and works
  for picked windows. A region finds its display again by UUID. Reapply the crop without resizing the panel and
  reset the callback counter.
- **Old callbacks**, one by one:
  - *Stop and error* (`overlay.rs:893`) are the same callback and jump to the main thread: needs a generation number.
  - *Frames* go to the same layer, and one already queued by `Display::push` (`capture.rs:64`) can land after the
    swap: switch the old `Display` off when its capture is replaced.
  - *Crop updates* are waited for, and their completion only writes to a channel (`capture.rs:386`): already safe.
  - *Startup* is the same, except after the 10 s timeout. Its completion must then stop the stream and release it,
    since nothing else holds it.
- **Borrows:** swap the capture inside a short `RefCell` borrow and drop the old one after it, as
  the daemon does for panels. Hold no borrow while calling AppKit or ScreenCaptureKit.
- **Display:** cover the picture with "Reconnecting…" through the existing notice, so a stale frame can't pass for a
  live one. Video windows clear their notice every second (`daemon.rs:924`), so recovery takes precedence.
- **Clearing:** when a session ends, empty the layer, since AppKit may keep the closed panel.
- **Cancelling:** closing drops the panel, which stops its watchdog; quitting ends the process. Neither needs new
  code, but both are tested.

Acceptance:

- The E14 events that closed windows no longer do; ID, position, crop and video controls are unchanged.
- Permission removal, "Stop Sharing", closing the source, closing the window and quitting mid-recovery never
  restart a capture.
- With five windows interrupted together, no main-thread stall is over 250 ms (a proposed limit). If it is
  exceeded, start captures asynchronously and hand the result to the main thread, checked by generation.
- Unit tests: retry decision per code and domain, delays, the 60 s reset, and stale generations.

### Step 6. CI hardening: done

Files: `ci.yml`, new `dependabot.yml`.

- `permissions: contents: read`; actions pinned to SHAs with the version in a comment (`rust-toolchain` then also
  needs `toolchain: stable`); `--locked` on clippy and tests.
- One packaging step: `PINPANE_SIGN_IDENTITY=- scripts/bundle-macos.sh --release`, then `codesign --verify --strict` and
  check that `pinpane --version` matches the bundle's version.
- Dependabot monthly, grouped, for Cargo and Actions. Turn on the repository's vulnerability alerts, off
  today; they read `Cargo.lock`, so no audit job is needed.

Done when a pull request is green.

### Step 7. Release v0.11.0

- Bump the crates and `VERSION` in `scripts/bundle-macos.sh`. Update the changelog, guide §9, troubleshooting,
  compatibility and `PROJECT_PLAN.md` §26.
- Treat the final zip as the release candidate and publish that same file, with its SHA-256, only after it passes:
  install v0.10.1, set a config and float a window, a crop and a region; stop; update; start. Nothing is lost
  before *and* after granting the permission again. Then list, open, close, bubble and restore once each.

## v0.12: named layouts

```bash
pinpane profile save <name> [--force]   # the floating windows open now
pinpane profile load <name>             # add the ones not open yet
pinpane profile list [--json]
pinpane profile show <name> [--json]
pinpane profile delete <name>
```

### Step 8. Save, list, show, delete

- One file per layout in `~/Library/Application Support/Pinpane/profiles/`, `{"version": 1, "windows": […]}` around the
  existing `Vec<Saved>`, written like `sessions.json`. An unknown version is refused with a clear message.
- Names: 1 to 64 of `a–z`, `0–9`, `-`, `_`; capitals become lowercase, because Mac disks normally ignore case. The
  daemon checks too, so a name can't point outside the folder.
- An existing name needs `--force`. Saving nothing is an error. Video windows are left out, and `save` says how many.

Tests: names, round trip, refused overwrite, unknown version, broken file.

### Step 9. Load

- **Checked first:** opacity, crop, region and frame values from the file go through the limits the CLI and config
  already use, before reaching AppKit. Session restore uses the same check.
- **Only adds.** Open windows are never moved, changed or closed.
- **Idempotent:** each entry first claims one open window with the same app, title and crop (or the same
  display and region). Only unclaimed entries are looked up, with step 2's rules. Counting claims keeps two windows
  with the same title from adding a third; it doesn't tell them apart, so an unclaimed one is reported as unclear.
- **Separate from startup restore:** `restore_found` takes a list and returns what is left; `load` tries once. A pending
  entry is *not* open and never blocks loading. If `load` floats a window that is also pending, that entry leaves the
  pending list in the same main-thread step, so restore can't float it twice. This holds whether the entry is being
  searched for (`RESTORING`) or only kept, so no separate "pending" result is needed.
- **Off-screen:** `set_frame` already centers a window whose saved place is on no screen, but accepts a one-pixel
  overlap. Require a grabbable part of the title bar instead.
- **Results per entry:** opened, already open, source missing, unclear, permission missing, capture failed.
- **Exit code**, all entries still being tried: `0` if every entry is open; else `3` if any lacked permission, `1` if
  any capture failed or a source was unclear (as `AmbiguousWindow` today), `4` if sources were only missing. An unknown layout is `1`. No code changes meaning.
- A "Load Layout" submenu in the menu bar when layouts exist.

Tests: claims (same title twice, several crops, a renamed window), loading twice adds nothing, exit codes, invalid
values, an entry that is also pending. By hand: a crop, a bubble and a region return in place, with and without the second display.

### Step 10. Release v0.12.0

As step 7, with the new commands in the guide.

## What the second review changed

**Accepted:** separate save protection, unique backups, wider E14 matrix, error domains, generation number, retry reset
rule, title-free logs, `--locked`, packaging check, upgrade test, baseline, versioned layouts, `--force`, `show`,
`--json`, display identity, per-entry results.

**Changed:**

- Invalid config: old windows stay pending instead of blocking all saves, which protects them and keeps new ones.
- Recovery state: waiting or not. "Restarting" can't be observed while starting is synchronous.
- Stale-frame hint: the existing notice covers the picture; a small badge would be new interface code.
- Release candidate: the final zip, tested before publishing, not a separate public version.

**Rejected:**

- An audit job: vulnerability alerts cover the same lockfile with nothing to maintain.
- Replace or apply modes for layouts: `pinpane close --all` before `load` does it.

**Already satisfied:** closing cancels a panel's timers (`Panel::drop`); quitting ends the process; atomic session
writes; saves during startup restore keep pending windows; a permission stop or "Stop Sharing" ends the session today.

## Separate decisions

- **Developer ID, notarization, Homebrew:** an independent milestone needing the maintainer's approval (99 USD a year).
  It would remove the "can't be opened" step and should let permissions survive updates.
- **Source app quits and reopens:** its floating window does not come back by itself. That is source tracking, not
  capture recovery, and is out of scope.

## Not planned

| Idea | Why not |
|---|---|
| Settings app | A non-goal in `PROJECT_PLAN.md` §1 |
| More crates, a general state machine | Two crates and one retry value are enough |
| Last-known-good config | Hides mistakes; a clear error is better |
| FPS modes, shared streams | No measurement asks for them; see step 4's baseline |
| Rules engine, events, plugins, MCP, tabs, palette | No user has asked |
| Windows, Linux | On hold: no Windows PC to test on |
