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
start and stop, every failed command with its request, a video window's first error of a kind,
and panics. It starts afresh once it passes 1 MB. (`$TMPDIR/pinpane.log` is the bundle script's
`--run` output, emptied on each run.)

## Tab completion

`pinpane completions zsh|bash|fish|elvish|powershell` prints a completion script. For zsh:

```bash
mkdir -p ~/.zfunc && pinpane completions zsh > ~/.zfunc/_pinpane
# once, in ~/.zshrc, before `compinit`:  fpath=(~/.zfunc $fpath)
```

Open a new terminal (or `exec zsh`). Re-run the first line after commands or options change.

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
