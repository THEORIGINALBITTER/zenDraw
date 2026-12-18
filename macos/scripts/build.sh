#!/bin/zsh
# Baut zenDraw.app im Ordner build/ (Release, ad-hoc signiert).
set -euo pipefail
cd "$(dirname "$0")/.."

swift build -c release
BIN="$(swift build -c release --show-bin-path)/zenDraw"

APP="build/zenDraw.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$BIN" "$APP/Contents/MacOS/zenDraw"
cp Resources/Info.plist "$APP/Contents/Info.plist"
strip -x "$APP/Contents/MacOS/zenDraw" 2>/dev/null || true
codesign --force --sign - "$APP"

echo "Fertig: $APP ($(du -sh "$APP" | cut -f1))"
