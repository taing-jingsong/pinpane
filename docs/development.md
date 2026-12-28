# Development

## macOS: run inside the app bundle

Run Pinpane as `Pinpane.app`, not as a bare binary. macOS gives Screen Recording permission to the app that launches a program. A bare binary borrows your terminal's permission, and an unsigned build loses it on every rebuild (plan §8.5).

```bash
scripts/bundle-macos.sh --run list    # build, bundle, sign, then run `pinpane list` inside the app
```

On the first run, macOS asks for Screen Recording permission for **Pinpane**. If the request doesn't appear, or you denied it, enable Pinpane in System Settings → Privacy & Security → Screen & System Audio Recording, then run the script again.

## Signing identity

The permission sticks only if every build is signed with the **same certificate**. Pick one option, once:

**Option A: Apple Development certificate (free, recommended).**
Xcode → Settings → Accounts → select your Apple ID → Manage Certificates → **+** → Apple Development.

The script finds it on its own. Set `PINPANE_SIGN_IDENTITY` only to choose a different certificate.

**Option B: self-signed certificate (no Apple ID).**
Keychain Access → Certificate Assistant → Create a Certificate…
Name: `Pinpane Dev`, Identity Type: Self-Signed Root, Certificate Type: **Code Signing** → Create.
The script uses `Pinpane Dev` by default, so no variable is needed.

The script uses `Pinpane Dev` first, then the first valid Apple Development certificate. If it prints `signed ad-hoc`, no identity was found and the permission will reset on every rebuild.

**Changed the signing identity?** macOS ties the permission to the old signature, so Pinpane still shows as enabled but gets denied. Reset Pinpane's entry only (nothing else is affected), run the app again, and grant it again:

```bash
tccutil reset ScreenCapture dev.pinpane.app
```

## Background process log

The background process writes `$TMPDIR/pinpane-daemon.log` (`pinpane doctor` prints the path):
start and stop, every failed command (its name, not its arguments), why a floating window ended when you
didn't close it, a video window's first error of a kind, and panics. Window titles and search words are left
out, because people post the log in bug reports. It starts afresh once it passes 1 MB. (`$TMPDIR/pinpane.log` is the bundle script's
`--run` output, emptied on each run.)

Why a window ended is one of:

| Log | Meaning |
|---|---|
| `stream stopped: <domain> <code>` | ScreenCaptureKit ended the capture; codes are in Apple's `SCStreamError` |
| `watchdog: macOS no longer lists the window` | The source window is gone |
| `watchdog: its app no longer has the window` | Closed, though macOS still lists it for up to ~30 s |
| `bubble could not resume: …`, `bubble failed: …` | The capture didn't restart or pause |

## Saved settings

Optional file `~/Library/Application Support/Pinpane/config.toml`; `pinpane config` prints its path, the settings in effect, or an example when it doesn't exist:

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

The background process reads it at every open, so edits apply right away. Flags (`--width`, `--height`, `--opacity`, `--fade`, `--no-pip`) win. A mistake in the file (unknown key, value out of range, broken TOML) makes opening fail with the file's line; `pinpane doctor` flags it.

## Session restore and login

`pinpane login on` adds `~/Library/LaunchAgents/dev.pinpane.login.plist`, which starts the background process at login through `/usr/bin/open` (so permissions stay Pinpane's); `pinpane login off` removes it.

The background process keeps the open floating windows in `~/Library/Application Support/Pinpane/sessions.json` (rewritten within 2 s of a change). Closing a window removes it; quitting, `pinpane stop`, logout, or the source app quitting first keep it. With `restore = true`, the next start reopens each window whose app and title match (or the app's only window), retrying every 5 s for 2 minutes; the log says what was restored or skipped. Video windows aren't saved.

## Tab completion

`pinpane completions zsh|bash|fish|elvish|powershell` prints a completion script. For zsh:

```bash
mkdir -p ~/.zfunc && pinpane completions zsh > ~/.zfunc/_pinpane
# once, in ~/.zshrc, before `compinit`:  fpath=(~/.zfunc $fpath)
```

Open a new terminal (or `exec zsh`). Re-run the first line after commands or options change.

## Release build

`scripts/bundle-macos.sh --release` builds the optimized app in `target/macos-release/` (about
3 MB instead of 13) and zips it to `target/Pinpane-<version>.zip` with `ditto`, which keeps the
signature intact. Bump `VERSION` in the script with the crates' version.

For a zip to publish, use `PINPANE_SIGN_IDENTITY=- scripts/bundle-macos.sh --release`: ad-hoc signed,
because an Apple Development certificate shows your email address to everyone who downloads the app.
The cost: macOS forgets the app's permissions on every update.

The zip is not notarized (that needs a paid Apple Developer ID), so Gatekeeper rejects a downloaded
copy until the user allows it; the README's "Install" says how.

## Screenshots for the docs

Floating windows are hidden from screenshots and recordings. A **debug** build started with
`PINPANE_SCREENSHOTS=1` shows them (release builds ignore it):

```bash
pinpane stop                                   # the variable is read when the background process starts
PINPANE_SCREENSHOTS=1 target/macos/Pinpane.app/Contents/MacOS/pinpane open --pick
```

Stop it again afterwards (`pinpane stop`) so floating windows go back to being hidden.

## Checks before a commit

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| "permission denied" while Pinpane shows as enabled in System Settings | The permission was granted to a build with a different signature (e.g. ad-hoc) | `tccutil reset ScreenCapture dev.pinpane.app`, run again, grant again |
| `_LSOpenURLsWithCompletionHandler() failed with error -10810` | macOS refused to launch Pinpane, e.g. because its output went to a protected folder (~/Documents, ~/Desktop, ~/Downloads) | The script writes its log to `$TMPDIR`; keep it there |
| `Unable to block on application` | Pinpane finished before `open -W` could wait for it | Harmless |

Do not run `tccutil reset All dev.pinpane.app`: it also removes Pinpane's other permissions, such as folder access.
