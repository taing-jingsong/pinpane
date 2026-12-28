#!/usr/bin/env bash
# Build the pinpane CLI, wrap it in target/Pinpane.app and sign it with a stable identity,
# so macOS keeps Screen Recording permission across rebuilds (plan §8.5, spike E6).
#
# Usage:  scripts/bundle-macos.sh [--run [ARGS...] | --release]
#   --run      also launch the app with ARGS and print its output
#              e.g. scripts/bundle-macos.sh --run open --window-id 12345
#   --release  optimized build in target/macos-release/, zipped to target/Pinpane-<version>.zip
#              (not notarized: other Macs block it until allowed, see docs/development.md)
# Env:    PINPANE_SIGN_IDENTITY  signing identity name (default: "Pinpane Dev")
set -euo pipefail

cd "$(dirname "$0")/.."
IDENTITY="${PINPANE_SIGN_IDENTITY:-Pinpane Dev}" # falls back to Apple Development, see below
APP=target/macos/Pinpane.app
BIN=pinpane
VERSION=0.10.1
PROFILE=debug
if [[ "${1:-}" == "--release" ]]; then
    APP=target/macos-release/Pinpane.app # not the dev app: a running daemon uses that one
    PROFILE=release
    # Keep this Mac's user name and folders out of the published binary.
    export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build"
fi
# Not inside the repo: ~/Documents etc. are protected folders, and macOS refuses to launch
# Pinpane with output there unless it has that permission too (error -10810).
LOG="${TMPDIR:-/tmp/}pinpane.log"

cargo build --bin "$BIN" $([[ $PROFILE == release ]] && echo --release)

# Update in place: deleting and recreating the bundle makes LaunchServices refuse to open it (error -10810).
mkdir -p "$APP/Contents/MacOS"
# New files, not overwrites (macOS caches signatures per file); also drops renamed leftovers,
# which would make the bundle signature invalid.
rm -f "$APP/Contents/MacOS/"*
cp "target/$PROFILE/$BIN" "$APP/Contents/MacOS/$BIN"
mkdir -p "$APP/Contents/Resources"
cp assets/Pinpane.icns "$APP/Contents/Resources/Pinpane.icns" # drawn by scripts/make-icon.sh

# LSUIElement: no Dock icon. The bundle ID is what macOS attaches the permission to: never change it.
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>          <string>dev.pinpane.app</string>
    <key>CFBundleName</key>                <string>Pinpane</string>
    <key>CFBundleExecutable</key>          <string>$BIN</string>
    <key>CFBundleIconFile</key>            <string>Pinpane</string>
    <key>CFBundlePackageType</key>         <string>APPL</string>
    <key>CFBundleShortVersionString</key>  <string>$VERSION</string>
    <key>CFBundleVersion</key>             <string>1</string>
    <key>LSMinimumSystemVersion</key>      <string>14.0</string>
    <key>LSUIElement</key>                 <true/>
    <key>NSAppleEventsUsageDescription</key> <string>Pinpane controls videos in your browser (play, pause, seek, volume) when you use its video controls.</string>
</dict>
</plist>
PLIST
plutil -lint -s "$APP/Contents/Info.plist"

# Use the named identity, else the first valid Apple Development one. Never silently vary:
# a different signature makes macOS treat Pinpane as a new app and drop its permission.
IDENTITIES=$(security find-identity -v -p codesigning)
SIGN_ID=$(grep -F "\"$IDENTITY" <<<"$IDENTITIES" | awk 'NR==1{print $2}' || true)
[[ -z "$SIGN_ID" && -z "${PINPANE_SIGN_IDENTITY:-}" ]] &&
    SIGN_ID=$(grep -F '"Apple Development:' <<<"$IDENTITIES" | awk 'NR==1{print $2}' || true)

if [[ -n "$SIGN_ID" ]]; then
    codesign --force --sign "$SIGN_ID" --identifier dev.pinpane.app "$APP"
    echo "Signed with certificate $SIGN_ID."
else
    codesign --force --sign - --identifier dev.pinpane.app "$APP"
    echo "WARNING: identity \"$IDENTITY\" not found; signed ad-hoc." >&2
    echo "         macOS will forget the Screen Recording permission on every rebuild." >&2
    echo "         See docs/development.md → Signing identity." >&2
fi
echo "Built $APP"

if [[ $PROFILE == release ]]; then
    ZIP="target/Pinpane-$VERSION.zip"
    rm -f "$ZIP"
    ditto -c -k --keepParent "$APP" "$ZIP" # ditto keeps the signature intact; zip may not
    echo "Wrote $ZIP"
fi

if [[ "${1:-}" == "--run" ]]; then
    shift
    # Launch through LaunchServices so Pinpane, not the terminal, is the responsible process.
    : > "$LOG" # open --stdout appends; start each run with an empty log
    # "Unable to block on application" only means Pinpane exited before open could wait: ignore it.
    open -W -n --stdout "$LOG" --stderr "$LOG" "$APP" --args "$@" 2>/dev/null || true
    sleep 1 # let the app finish writing
    cat "$LOG"
fi
