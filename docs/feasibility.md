# Phase 0 feasibility results

Results of the spikes in plan §21. Record the macOS version, the machine, and what happened.

| # | Spike | Status | Result |
|---|---|---|---|
| E1 | SCK window capture at 30 FPS | ✅ **Pass** (occluded-window case still to check) | See below |
| E2 | Minimized / other Space / fullscreen source | Not started | |
| E3 | IOSurface → CALayer display | Not started | |
| E4 | NSPanel on top across Spaces, no focus steal | Not started | |
| E5 | Input forwarding | Not started | |
| E6 | Signed `.app` keeps permission across rebuilds | ✅ **Pass** | See below |
| E7 | `SCContentSharingPicker` without permission | Not started | |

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
- **Open:**
  1. Repeat with the source fully covered by other windows. This is the core premise of the project.
  2. Measure WindowServer's extra CPU on a quiet machine. Its baseline swung between 28% and 52% while the user was active, so the capture cost could not be isolated with `ps`.
