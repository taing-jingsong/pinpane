#!/usr/bin/env bash
# Regenerates assets/Pinpane.icns from scripts/make-icon.swift (only when the design changes).
set -euo pipefail
cd "$(dirname "$0")/.."
SET="${TMPDIR:-/tmp/}Pinpane.iconset"
rm -rf "$SET" && mkdir -p "$SET"
swift scripts/make-icon.swift "$SET"
iconutil -c icns "$SET" -o assets/Pinpane.icns
rm -rf "$SET"
echo "Wrote assets/Pinpane.icns"
