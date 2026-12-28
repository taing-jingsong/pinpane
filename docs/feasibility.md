# Phase 0 feasibility results

Results of the spikes in plan §21. Record the macOS version, the machine, and what happened.

| # | Spike | Status | Result |
|---|---|---|---|
| E1 | SCK window capture at 30 FPS | ✅ **Pass** (covered on the visible desktop: Chromium stalls, native apps fine) | See below |
| E2 | Minimized / other Space / fullscreen source | ✅ **Pass** (resize gap fixed; fullscreen itself not run) | See below |
| E3 | IOSurface → CALayer display | ✅ **Pass** | See below |
| E4 | NSPanel on top across Spaces, no focus steal | ✅ **Pass** | See below |
| E5 | Input forwarding | ❌ **Fail for mouse**, ✅ keys work | See below |
| E6 | Signed `.app` keeps permission across rebuilds | ✅ **Pass** | See below |
| E7 | `SCContentSharingPicker` without permission | ✅ **Pass** | See below |

**Phase 0 exit criteria (plan §21): E1, E3, E4 and E6 pass → met on 2026-12-23.** E5 still decides the scope of interactive mode (Phase 5).

## E6: permission identity

Environment: macOS 26.5.2, Rust 1.100.1.

- 2026-12-23. The bare `pinpane-detect` binary, run from the Claude Code shell, gets `SCStreamErrorUserDeclined` (-3801), because the permission belongs to the launching app. Pinpane reports this as exit code 3 with a clear message. ✅ Error path works.
- 2026-12-23. `scripts/bundle-macos.sh --run` launches `Pinpane.app` (bundle ID `dev.pinpane.app`) through LaunchServices, so macOS treats Pinpane as the responsible app. It was ad-hoc signed because no stable identity exists yet.
- 2026-12-23. Permission kept being denied while System Settings showed Pinpane enabled (`CGPreflightScreenCaptureAccess()` = false). Pinpane really was the responsible process (checked with a debug-only diagnostic). **Cause:** builds alternated between ad-hoc and Apple Development signatures, depending on whether `PINPANE_SIGN_IDENTITY` was set in that shell. The permission was granted to one signature and checked against the other. **Fix:** the script now always picks the same certificate on its own.
- 2026-12-23. `open` then failed with -10810. **Cause:** `--stdout` pointed into the repo under ~/Documents, a protected folder; `tccutil reset All` had removed Pinpane's folder access. **Fix:** log to `$TMPDIR`. Also: update the bundle in place, and replace the binary with a new file rather than overwriting it.
- 2026-12-23. **Result: pass.** Three rebuilds in a row with the same certificate; each run listed windows with no new permission request. A copy of the app in a different folder also kept the permission, so it is tied to the signature, not the path.

**Lessons for the product (plan §8.5):** always sign with one fixed identity; never write to protected folders without asking; never reset all of Pinpane's permissions.

## E1: live window capture

Environment: macOS 26.5.2, Rust 1.100.1, debug build. Command: `scripts/bundle-macos.sh --run capture <ID> 8`.

- 2026-12-23. Captured a VS Code window (893×1031 points) at native Retina size **1786×2062 px**, capped at 30 FPS:

  | Metric | Result | Target (§17) |
  |---|---|---|
  | Frame rate | **29.3 FPS** average (28–31) | 30 FPS |
  | Pinpane process CPU | **1.8%** | < 5% |
  | Pinpane memory (peak RSS) | **21.8 MB** | < 150 MB active |

- Every callback carried pixels, even though the window looked static (probably the blinking cursor). Do not assume "static window = no frames".
- **Gotcha:** `SCStream` asserts `CGS_REQUIRE_INIT` in a process without a WindowServer connection. Until there is an `NSApplication` (spike E3), calling `CGMainDisplayID()` first fixes it.
- **Covered source (2026-12-24).** Fixture: `$TMPDIR/pinpane-e10` (video + a counter redrawn every frame) in a throwaway Chrome started with `--disable-backgrounding-occluded-windows`, fully covered by a second Chrome window. Command: `scripts/bundle-macos.sh --run debug capture <ID> 25`. A recorder in the page counted, per second, Chrome's draws (`requestAnimationFrame`) and video frames shown.

  | Case | Capture | Chrome during the run |
  |---|---|---|
  | On another desktop, not covered | 29.6 FPS | — |
  | On another desktop, fully covered | 29.5 FPS | — |
  | **On the desktop being looked at, fully covered** (user switched there) | **11.0 FPS average, bursts of 0–2 FPS lasting up to 7 s**, between bursts of 17–29 | 120 draws/s and 30 video frames/s every second |

  Chrome kept drawing the whole time, yet frames did not reach the capture.

  **Native app, same test (2026-12-25):** QuickTime Player looping `clip.mp4` (muted), fully covered by a throwaway Chrome window, user on that desktop: **25.3 FPS average**, 28–30 FPS for most seconds; the short dips (seconds 10, 12, 21–23) line up with the desktop switches. Not covered, on another desktop: 29.5 FPS.

  **Conclusion:** macOS keeps delivering a covered window's frames on the visible desktop. The drop is Chrome's own: it stops presenting finished frames to a window it sees as occluded, while its page keeps running (`--disable-backgrounding-occluded-windows` only keeps the page running). Pinpane's core premise holds for native apps; for Chromium, keep the source on another desktop (or use `--video`, whose PiP window is a separate window).
- **Open:**
  1. Chromium covered on the visible desktop: does a sliver left uncovered, or a Chrome switch, keep it at full rate?
  2. Measure WindowServer's extra CPU on a quiet machine. Its baseline swung between 28% and 52% while the user was active, so the capture cost could not be isolated with `ps`.

## E3 + E4: floating window

Command: `scripts/bundle-macos.sh --run float <ID>` (the binary was renamed from `pinpane-detect` to `pinpane`).

Implementation: non-activating `NSPanel` at floating level, `CanJoinAllSpaces | FullScreenAuxiliary`, `sharingType = None`, aspect ratio locked to the source. Frames go into a single latest-frame slot on the capture queue; the main thread is woken at most once per pending frame and sets the frame's IOSurface as the layer's `contents` (zero-copy, no Metal).

- 2026-12-23. Floating a 900×565-point VS Code window: runs with no errors, **~2% CPU, ~45 MB** (AppKit adds ~23 MB over capture alone).
- Renaming the executable inside the bundle kept the Screen Recording permission: it is tied to the bundle ID and certificate, not the file name.
- Gotcha: leftover executables in `Contents/MacOS` make the bundle signature invalid (launch fails with POSIX error 163). The script now clears that folder on each build.
- Pinpane's panel is excluded from screenshots (`sharingType = None`), so the visual checks below need a person.

**Visual checks (2026-12-23, done by the user on macOS 26.5.2): all passed.** Metal is not needed (§8.4).

| Check | Spike | Result |
|---|---|---|
| Panel shows the live window content, and it updates (type in the source) | E3 | ✅ |
| Movement looks smooth; latency is not noticeable | E3 | ✅ |
| Stays above other windows when you click another app | E4 | ✅ |
| Clicking or dragging the panel does not take focus from the app you are typing in | E4 | ✅ |
| Follows you to another Space (desktop) | E4 | ✅ |
| Stays visible above an app in fullscreen | E4 | ✅ |
| Resizing keeps the aspect ratio | §8.3 | ✅ |
| Closing the panel quits Pinpane | — | ✅ |

## E5: input forwarding with `CGEventPostToPid`

Environment: macOS 26.5.2. Pinpane has Accessibility permission. Targets visible but unfocused (Finder frontmost). Tool: `pinpane poke <ID> click|click-tagged|scroll|key`; fixture `tests/fixtures/e5-input.html` counts the events that reach the page. Verified with window screenshots before and after each event.

| Event | Safari (WebKit) | TextEdit (AppKit) | Terminal | VS Code (Electron) |
|---|---|---|---|---|
| Scroll (300 px) | ❌ page did not move, `wheel 0` | ❌ did not move | – (no scrollback to show) | ❌ pixels identical |
| Left click | ❌ `mousedown 0` | ❌ caret did not move | not tested | not tested (user window) |
| Left click + window-ID fields 91/92 | ❌ `mousedown 0` | ❌ caret did not move | not tested | not tested |
| Key "x" | ✅ typed, into the **address bar** (Safari's focused field), not the page | ✅ typed at the caret | ✅ echoed by `cat` | not tested (user window) |
| Focus change | none | none | none | none |

**Conclusions (2026-12-23):**

1. **Mouse forwarding to a background app does not work** with public event APIs: neither clicks nor scrolls arrive, even with the window-ID fields set. That fails the E5 pass rule ("reliable in at least 2 of 3").
2. **Keyboard forwarding works in every app tested, without stealing focus**, but keys go to the app's *own* focused field, which may not be what the user sees in the floating window (Safari: address bar, not the page).
3. Not tested yet: Accessibility actions (`AXPress`, `AXScroll…`), and Strategy D (swap on interact). Both are possible follow-ups.

**Decision, per the plan §2 rule:** F12 (mouse interaction) → **P2, Strategy B/D only**. F13 (keyboard) stays **P1, experimental**, documented as "keys go to the app's focused field".

## E8: acting on the source through Accessibility

Environment: macOS 26.5.2, 2026-12-23. Pinpane has Accessibility permission. Targets in the background: covered by other windows or on another desktop, with Brave or VS Code frontmost. Tool: `pinpane debug ax <ID> raise | hit|press|scroll [FX FY]` (`crates/pinpane-core/src/macos/ax.rs`), run with `scripts/bundle-macos.sh --run`. Fixtures: a throwaway TextEdit document with 300 lines, and `tests/fixtures/e5-input.html` in Safari (it now has a "Press me" button). Results verified with window pictures (`screencapture -l`) and, for raise, by the user.

| Test | TextEdit (AppKit) | Safari page (WebKit) |
|---|---|---|
| Find the element at a point | ✅ by walking the window's element tree | ❌ the page has no accessibility children |
| Scroll: set the vertical scroll bar's `AXValue` | ✅ scrolled from line 1 to line 73 | not reachable |
| `AXPress` on a toolbar button | ✅ Bold turned on | not reachable |
| Focus stolen by scroll or press | ❌ never | – |
| Raise (Strategy D): `AXRaise` on the window + `AXFrontmost` on the app | ✅ the right window came to the front, from another desktop | not tested |

**Conclusions:**

1. **Native macOS apps can be scrolled and pressed in the background** through public Accessibility APIs, without taking focus. Scroll areas also offer `AXScrollUpByPage` / `AXScrollDownByPage`.
2. **`AXUIElementCopyElementAtPosition` is useless for Pinpane:** it hit-tests what is on screen, and the source is covered or elsewhere (it returned Safari's menu bar). Instead, find the accessibility window whose frame matches the captured window, then walk its children by frame.
3. **The first request to a background app often fails** (`-25204` or an empty window list) while it wakes up; a retry after 150 ms worked every time.
4. **Web content is out of reach:** Safari's page stayed empty even after setting `AXEnhancedUserInterface` (and `AXManualAccessibility` for Chromium). Likely the same for Chrome and Electron apps (VS Code). Not tested: Terminal, Notes, Finder.
5. **"Jump to source" works:** the window is matched by frame (no private window-ID API needed), then raised. Note: `frontmostApplication` read in a process without an event loop stays stale, so the tool's "after" line is wrong; the user confirmed the switch.

**Proposed scope (user to decide):** Phase 5 = jump to source (all apps) and Accessibility scrolling for native apps that expose it. Clicks inside the floating window and anything inside web content stay out of scope.

### Follow-up: noticing that a source window closed (2026-12-23)

ScreenCaptureKit does not stop the stream when one window closes while its app keeps running
(it does when the app quits). Measured on TextEdit, macOS 26:

| Signal | Live, other desktop | Minimized | Closed |
|---|---|---|---|
| Capture callbacks (idle frames included) | ~30/s | 0 | 0 |
| Listed by `CGWindowListCopyWindowInfo(OptionAll)` and `SCShareableContent` | yes | yes | yes, for ~30 s |
| `OptionIncludingWindow` for that ID | **no** (on-screen windows only) | no | no |
| App's `AXWindows` contains it | yes | yes | no |

Pinpane checks once a second: callbacks still arriving → alive; otherwise gone if the window server
no longer lists it, or if Accessibility shows the app no longer has it (two checks in a row, since a
minimizing window matches no frame mid-animation). Background tabs (Ghostty) never deliver a frame
and are missing from `AXWindows` too, so windows that never drew are not judged by Accessibility.

### Follow-up: scrolling a source on another desktop (2026-12-23)

- `AXWindows` lists only an app's windows on the desktops shown right now: with the TextEdit
  window on another desktop, TextEdit reported `[]`, so scroll-through cannot find its scroll area.
  No public API reaches windows on other desktops; window managers use a private one. Scrolling a
  source on another display's visible desktop is not affected.
- Accessibility calls to an app whose windows are all hidden can be slow (macOS throttles it).
  Each floating window makes its scroll calls on its own thread and sums the steps that pile up,
  so a slow app no longer freezes Pinpane.

## E10: video in a browser window nobody can see

Environment: macOS 26.5.2, 2026-12-23, Chrome 159 (throwaway profile), Safari, Brave (YouTube).
Fixture: a local page with a muted, looping 720p test video (`ffmpeg testsrc2`) and a status line
(`currentTime`, `requestAnimationFrame` count, `visibilityState`, dropped frames). Windows on
another desktop. Checked every 20 s by taking two window pictures 0.7 s apart and comparing them,
and by saving frames straight from a Pinpane capture stream.

| Test | Chrome | Safari |
|---|---|---|
| First ~100–120 s after the page loads | ✅ plays, ~30 new frames/s in the stream | ✅ plays |
| After that, still hidden | ❌ page stops painting; the video area becomes flat dark bands | ❌ page turns black |
| Same, Chrome started with `--disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling` | ✅ played for the whole 5-minute run | (no such option) ❌ |
| Same, `--disable-backgrounding-occluded-windows` alone | ✅ played for the whole 5-minute run | – |
| Brave / YouTube, seen through Pinpane | ❌ video area near-black, rest of the page drawn | – |
| Same, Brave started with `--disable-backgrounding-occluded-windows` (user test, 2026-12-24) | ✅ video stays sharp and live while Brave is on another desktop or behind a fullscreen app | – |

**Conclusions:**

1. **Browsers stop drawing a video window about 2 minutes after it stops being visible** on any
   screen (power saving for occluded windows). Recoveries happened in both browsers at the same
   moment, now and then, so something system-wide wakes them briefly.
2. **Pinpane's capture does not count as "visible"** and does not cause it: the failure continued
   with no floating windows open. ScreenCaptureKit just captures what the browser left behind.
3. **Chromium browsers can be kept drawing** with `--disable-backgrounding-occluded-windows` (the other two switches are not needed) (Chrome, Brave, Edge and Arc
   share them); the page then still reports `visibilityState = visible`. Safari has no equivalent.
4. Pixel format (`420v` by default, BGRA tried) and `includeChildWindows` make no difference.
5. Not measured: a source covered by other windows on the desktop being shown (the user's quick
   check passed, but within the first 2 minutes); minimized sources never deliver frames
   (see E8 follow-up).

**Consequences for video mode:** floating a video works for as long as the browser keeps drawing
it. For Chromium browsers Pinpane can tell the user how to start the browser with those switches
(`pinpane doctor` hint or a helper command); Safari videos on another desktop freeze after ~2
minutes. Keeping the source window partly visible on the desktop being shown avoids the problem in
any browser.

## E11: controlling a browser video through Apple Events JavaScript

**Question:** can Pinpane read and control a `<video>` in a Chromium browser window it floats
(play/pause, seek, speed, volume, and where the video sits in the window)?

**Setup (2026-12-24):** Chrome in a throwaway profile on the E10 fixture page, the user's own
Chrome not running. `osascript` from the terminal, then `pinpane debug js <ID> <code>` from inside
the signed app.

| Check | Result |
|---|---|
| Read state (`currentTime`, `duration`, `paused`, `volume`, `muted`, `playbackRate`, `getBoundingClientRect()`, `outerHeight − innerHeight`, `devicePixelRatio`) | works |
| `pause()`, `currentTime ± n`, `playbackRate = 2`, `volume`, `muted` | works |
| `play()` on a muted video | works |
| `play()` on an unmuted video the user never interacted with | **blocked**: `NotAllowedError … the user didn't interact with the document first` (autoplay rule; an Apple Event is not a user gesture) |
| Same, after one background key press to the window (`debug poke <ID> key`) | works: the key counts as interaction, focus stayed on the frontmost app |
| Latency | first call ~3.5 s (browser launch of the scripting bridge / permission prompt), then 0.14–0.23 s |
| "Allow JavaScript from Apple Events" off | error 12: "Executing JavaScript through AppleScript is turned off. To turn it on, … View > Developer > Allow JavaScript from Apple Events". Tab `URL` and `title` are still readable |
| Find the browser window for a CGWindowID | AppleScript window `bounds` `{320, 361, 820, 736}` = CG bounds `320,361 500×375`; browser window ids are not CGWindowIDs, so match by bounds (title as tie-break) |
| From inside Pinpane.app | works after the user allows "Pinpane wants access to control Google Chrome" (needs `NSAppleEventsUsageDescription`, now in the Info.plist; no entitlement, the app is not hardened-runtime signed) |

**Conclusions:**
1. Apple Events JavaScript gives full, exact control of any HTML5 video in Chromium browsers, fast
   enough for buttons and a progress bar (one call per action, poll a few times a second at most).
2. The browser name must be in the AppleScript source (`execute` is resolved per app), so Pinpane
   generates the script per browser and passes the JavaScript as an argument.
3. Two one-time steps per browser: the Automation prompt and the browser's "Allow JavaScript from
   Apple Events" setting. Both fail with clear, detectable errors that Pinpane can turn into
   instructions.
4. Unmuted `play()` needs page interaction first. Normally the user has clicked the video already;
   otherwise Pinpane can send one key press to the window (spike E5), or fall back to the site's
   own key.
5. Not tested: Safari's `do JavaScript` (same idea, separate setting in Safari's Develop menu),
   videos inside cross-origin iframes (embedded players), several videos on one page, and
   YouTube itself (its player wraps a normal `<video>`).

## E12: copy-protected (DRM) video

**Question:** does a DRM-protected video (Netflix, Disney+, Prime Video and the like) show up in a
capture, or is it blanked?

**Setup (2026-12-24):** throwaway Chrome profile (started with
`--disable-backgrounding-occluded-windows`, so E10 throttling is ruled out), the public dash.js
Widevine sample (`reference.dashif.org/dash.js/latest/samples/drm/widevine.html`, Axinom test
content, 640×360 H.264 CBCS). Started muted through Apple Events JavaScript (E11), window enlarged
to 1000×800, captured with `screencapture -l` (ScreenCaptureKit, like Pinpane).

**Result:** `requestMediaKeySystemAccess("com.widevine.alpha")` succeeds, the video plays
(`currentTime` 6.4 → 18.2 s, `readyState` 4, media keys attached), but the video area is solid
black in every capture (mean colour `#010101`; two captures a second apart are byte-identical).
The rest of the page (toolbar, text) captures normally. Clear video in the same profile captures
fine (E10).

**Conclusions:**
1. Protected video is blanked by the system's capture path, so Pinpane cannot float streaming
   services that use DRM: the floating window shows a black rectangle. This is by design on
   macOS and not something Pinpane can or should work around.
2. Video mode targets unprotected video: YouTube (ordinary videos), Vimeo, Twitch, course
   platforms, news sites, local files in the browser.
3. Controls through Apple Events JavaScript (E11) still work on a DRM page, so Pinpane can detect
   it (`video.mediaKeys !== null`) and say "protected video can't be shown" instead of showing a
   silent black box.
4. Not tested: Safari with FairPlay (expected black too), whether the user sees the picture on the
   real screen while it is blanked in captures (expected yes), YouTube Movies and paid rentals
   (DRM, so expected black).

## E13: Picture in Picture started by Pinpane, then floated

**Question:** `--video` crops the browser window, so switching tabs shows the other tab (a
browser draws only the tab in front). Can Pinpane start the browser's own Picture in Picture
(PiP) instead, and float that?

**Setup (2026-12-24):** throwaway Chrome profile (with `--disable-backgrounding-occluded-windows`),
E10 fixture in tab 1, a plain page in tab 2, Chrome on another desktop than the terminal.

| Check | Result |
|---|---|
| `video.requestPictureInPicture()` through Apple Events JavaScript, no interaction | ❌ `NotAllowedError: Must be handling a user gesture` |
| Same, right after one background key press (`debug poke <ID> key`) | ✅ PiP opens; the frontmost app stays frontmost |
| PiP window | separate Chrome window "Picture in Picture", level 3, 370×208 pt, on Chrome's desktop only: **not visible** from the terminal's fullscreen desktop |
| Tab 2 brought to the front | ✅ PiP keeps playing (`currentTime` 63.4 → 65.6 s) |
| Capture of the hidden PiP window (`debug capture`) | ✅ 29 FPS, 740×416 px |
| Muted video in a background tab, no PiP | Chrome pauses it by itself and resumes it when the tab returns |

**Conclusions:**
1. Pinpane can start PiP on its own: one background key press grants the user gesture, as for
   unmuted `play()` (E11).
2. PiP shows only the video and survives tab switches, but stays on the browser's desktop.
   Floating the PiP window with Pinpane adds every desktop, fullscreen apps and Pinpane's
   controls: the combination gives "Picture in Picture that follows you".
3. Sharpness is limited by the PiP window's size (captured at its pixels).
4. Starting from a tab that isn't in front: ❌. Switching to it with Apple Events while the
   browser is in the background leaves keyboard focus outside every page (background keys reach
   no tab), so the gesture doesn't count; bringing the browser forward would pull the user to its
   desktop. Pinpane names the tab instead. The same lost focus follows a scripted "new tab".
   Brave/YouTube from the front tab: ✅ (user test, 2026-12-24).
5. Not tested: PiP without the launch switch (expected to freeze like E10),
   resizing the PiP window from Pinpane, controlling the video while its tab is in the
   background (Apple Events JavaScript currently targets the active tab).

## E7: capture through the window picker without Screen Recording permission

Environment: macOS 26.5.2, 2026-12-25. Command: `pinpane debug pick-capture <secs>` (run with
`scripts/bundle-macos.sh --run`). It shows `SCContentSharingPicker`, keeps the
`SCContentFilter` the picker returns and starts an `SCStream` with it, skipping
`SCShareableContent` (the lookup that needs permission). Same window both runs.

| Screen Recording for `dev.pinpane.app` | Capture |
|---|---|
| Granted | ✅ works; FPS follows the window's changes |
| Reset (`tccutil reset ScreenCapture dev.pinpane.app`), no prompt accepted | ✅ **25.8 FPS** average, 1786×2062 px |

**Conclusions:**
1. A window the user picks in the system picker can be captured without Screen Recording
   permission, through the picker's own filter. `includedWindows` still gives its ID.
2. Without permission Pinpane can't list or look up windows itself, so only picked windows work:
   `pinpane open <words>`, `list`, `--video` (which finds the PiP window) still need permission.
3. Not tested: whether that filter survives the window being closed and reopened, or the daemon
   restarting (each pick gives a new filter; it can't be stored); a picked window's title and
   bounds without permission; macOS's "is sharing your screen" indicator while capturing.

## E2: minimized, other-desktop and resized source

Environment: macOS 26.5.2, 2026-12-25. Source: QuickTime Player looping a 1280×720 test clip
(`ffmpeg testsrc2`, `$TMPDIR/pinpane-e2`), window 640×360 pt on another desktop. Command:
`scripts/bundle-macos.sh --run debug capture <ID> <secs>`, with a floating window open on the same
source; minimize and resize by AppleScript.

| Source | Capture | Floating window |
|---|---|---|
| On another desktop | ~30 FPS (also E1) | ✅ |
| Minimized | 0 callbacks: frozen on the last frame | ✅ stays open (closed-window check: app still has the window) |
| Restored | back to ~30 FPS after a few slow seconds | ✅ |
| Grown to 1800×1012 pt | ✅ 30 FPS, but still **1280×720 px**: the size when capture started | Keeps the old aspect ratio and pixel size |

**Conclusions:**
1. Minimizing pauses the picture by itself (no frames arrive) and the session survives; no extra
   pause logic is needed. (One floating window closed during an early run: the user had closed
   it; not seen again in three tries.)
2. Pinpane never updates the capture size when the source changes size (plan §8 "handle
   source window resizing" was not built): a grown source was shown at its old pixel size, a
   shrunk one stretched. **Fixed:** the once-a-second check compares the source's size and, in
   whole-window mode, recaptures at the new size and reshapes the floating window (keeping its
   longer side). Test: source 640×360 → 1800×600 → 400×400 gave a 480×270 → 480×160 → 480×480
   floating window. Crops (manual, `--video`) keep their rectangle.
3. Fullscreen = the window resized onto its own desktop; both parts measured above. Not run
   for real because entering fullscreen by script switches the user's screen to that desktop.
4. `pinpane debug ax <ID> has` prints what the closed-window check sees.

## E14: what closes a floating window (in progress)

Environment: MacBook Pro (M1 Pro), macOS 26.5.2, built-in display, on power, 2026-12-28; dev build of step 4.
Sources: a small AppKit test app, plus TextEdit where named. Capture type: window. Codes are from
`com.apple.ScreenCaptureKit.SCStreamErrorDomain`.

| Event | Expected | Result | Tries |
|---|---|---|---|
| Minimized 8 s, then restored | Stays | ✅ stays | 3 of 3 |
| Fullscreen and back | Stays | ✅ stays | 3 of 3 |
| 10 minutes of static content | Stays | ✅ stays | 1 of 1 |
| App quit | Ends | ✅ ends, `-3815` | 3 of 3 |
| App killed with five windows floating | All end | ✅ all end, `-3815`; commands answered within 50 ms | 3 of 3 |
| One of several windows closed | Ends | ✅ ends after about 3 s (watchdog). One other try had not ended after 5 s; one TextEdit window ended with `-3815` while the app ran on | 5 of 6 within 5 s |
| App's **last** window closed, app still running | Ends | ❌ stays, frozen: test app over 85 s (once), 50 s and 40 s (three each); TextEdit over 15 s, the longest watched | 10 of 10 |
| Source window moved for 8 s, floating as a bubble | Stays | ❌ closed (watchdog); the same move with a normal floating window: stays, 3 of 3 | 2 of 2 |
| Screen locked | Stays | ❌ window closed 1 s later (watchdog), its source still open; bubble not tested (already closed), picked window, region and video stayed | 1 of 1 |
| Lid closed | Stays | ❌ picked window and video closed 3 s after the display turned off (watchdog; whether their sources stayed open wasn't checked); region stayed | 1 of 1 |
| macOS restarted `replayd`, its capture service (idle memory cleanup) | Stays | ❌ region ended, `-3805`; `replayd` was back within 0.1 s | 1 of 1 |
| App hung 5 to 10 s, its window a bubble | Stays, Pinpane responsive | ⚠️ stays, but the main thread **stalls about 1.5 s out of every 2** | 3 of 3 |
| App hung 6 s, its window minimized | Same | ⚠️ same stall | 1 of 1 |
| App hung 10 s, its window visible | Same | ✅ stays, commands answered within 90 ms | 1 of 1 |

**Not run yet:** sleep and lock again once the watchdog is fixed (once, five in a row, over a minute), scaling change, permission turned off,
"Stop Sharing". **Not possible here:** unplugging a
display (none connected).

**Conclusions so far:**
1. `-3805` ended a live region because macOS restarted its capture service: worth recovering in step 5.
   For windows, `-3815` always meant the source was gone: it must end the session.
2. The stall comes from `ax::has_window`, which the once-a-second check calls on the main thread when no frames
   arrive. Fix: ask on the panel's Accessibility thread.
3. A last window isn't noticed because `has_window` can't tell "no windows left" from "this app exposes none"
   (Ghostty), and macOS keeps listing the window. Possible fix: trust an empty list if the app exposed the window before.

4. The watchdog closes live windows. It compares the source's position in macOS's window list with the one its app
   reports, and the two disagree while a window moves. Bubbles always take this path. Fixed, see below.

### Follow-up: the watchdog fixed (2026-12-28)

What Accessibility says about a window, by keeping its element (`probe` on the test app):

| Source window | Element | In its app's `AXWindows` |
|---|---|---|
| Moving, minimized | valid | yes |
| Background tab, or on another desktop | valid | **no** |
| Closed, also the app's last | invalid (`-25202`) | no |
| App hung or quit | no answer (`-25204`) | no answer |
| Any, while the screen is locked or its display off | **invalid**, valid again after | the entries don't match |

The old check looked for the window in `AXWindows` by its frame, so moving it, leaving its desktop or locking could
count as closing. Pinpane now keeps the element and asks it, on the panel's Accessibility thread, and decides nothing
while `loginwindow` is the frontmost app. With that build:

| Event | Result | Tries |
|---|---|---|
| Source moved for 8 s, as a bubble | ✅ stays | 4 of 4 |
| App's last window closed | ✅ ends within 5 s | 3 of 3 |
| App hung 5 s: bubble / minimized | ✅ stays, commands answered within 100 ms | 3 of 3 / 1 of 1 |
| Display off 5 s, in a row: window, bubble, window on another desktop | ✅ stay | 5 of 5 |
| Display off: region | ❌ ends with `-3815` (its display is gone as a source) | 2 of 2 |
| Scaling 1800×1169 to 960×600 and back: window, bubble, another desktop, region | ✅ stay | 3 of 3 |
| Tabs merged, switched, one closed; minimized; fullscreen; quit | ✅ as expected | 1 of 1 |

So step 5 has two cases, both for live sources: `-3805` for any capture, and `-3815` **for regions only**.
Not checked: whether the picture moves again after waking (the floating window can't be captured by script), a
real sleep, a lock of over a minute, and the lid.

**Baseline** (release build, sources redrawing 30 times a second, 10 s samples; CPU is of one core):

| State | CPU | Memory footprint |
|---|---|---|
| Idle, just started | 0.0% | 11 MB |
| 1 window | 2.2% | 17 MB |
| 5 windows | 11.6% | 19 MB |
| 10 windows | 20.2% | 22 MB |
| 10 closed again | 0.0% | 35 MB |
| 5 bubbles | 1.0% | 35 MB |
| After 25 / 50 open and close cycles | 0.1% (after 50) | 32 / 32 MB |

Memory doesn't grow with repeated use; nothing here needs optimizing.
