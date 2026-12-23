# Pinpane

Rust CLI + macOS app that floats a live, always-on-top view of any window. Plan and status:
`docs/PROJECT_PLAN.md` (§26 = current state and next steps). Spike results and platform facts:
`docs/feasibility.md`. Setup and troubleshooting: `docs/development.md`.

## Layout

- `crates/pinpane-core`: platform-independent types (`window.rs`, `geometry.rs`) and the macOS
  backend under `src/macos/` (`capture.rs` ScreenCaptureKit, `overlay.rs` NSPanel, `input.rs`
  experimental input). Uses objc2 0.6 / objc2-* 0.3 bindings.
- `crates/pinpane-cli`: the `pinpane` binary (clap). Commands run in the background process,
  `daemon.rs` (`Pinpane.app daemon`, Unix socket, JSON lines, sessions); `ipc.rs` is the protocol
  and client, which starts the daemon on demand. `debug.rs` holds the Phase 0 spike commands (`pinpane debug capture|poke`, hidden).
- `scripts/bundle-macos.sh`: builds, bundles and signs `target/macos/Pinpane.app`.
- `tests/fixtures/e5-input.html`: page that counts received input events (spike E5).

## Commands

```bash
cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
scripts/bundle-macos.sh                 # build + sign the app (needed after code changes)
target/macos/Pinpane.app/Contents/MacOS/pinpane list   # CLI → daemon (started on demand)
target/macos/Pinpane.app/Contents/MacOS/pinpane stop   # after rebuilding: the old daemon keeps running
scripts/bundle-macos.sh --run debug capture <ID>        # debug commands run in-process: use --run
```

## macOS gotchas (each cost real debugging time)

- Anything that captures must run inside the signed `Pinpane.app`: macOS gives Screen Recording
  permission to the launching app. Never run capture via `cargo run`.
- Always sign with the same certificate (the script picks it automatically). A different signature
  makes macOS drop the permission while System Settings still shows it enabled.
- Never write the app's output into the repo: it is under ~/Documents (protected), and launching
  fails with `-10810`. Use `$TMPDIR`.
- Never `tccutil reset All dev.pinpane.app`: it also removes folder access. Reset only `ScreenCapture`.
- SCStream needs a WindowServer connection (`CGMainDisplayID()` or NSApplication) or it asserts
  `CGS_REQUIRE_INIT`.
- The user's terminal is fullscreen on its own Space, so other windows are usually on another
  Space: `list_windows(false)` won't see them. Look up by ID or use `list_windows(true)`.
- Pinpane's panel is excluded from screenshots (`sharingType = None`): visual checks need the user.
- Background mouse events (`CGEventPostToPid`) are ignored by apps; keys work (spike E5).

## Rules

- Never send input events to the user's real windows; use throwaway fixtures.
- Exit codes (0/1/2/3/4/5) are public interface: don't change them.
- No private macOS APIs outside `#[cfg(debug_assertions)]` diagnostics.
