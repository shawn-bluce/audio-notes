#!/bin/bash
# Assembles dist/AudioNotes.app from the release binary and signs it.
#   scripts/bundle.sh <binary> <version> <sign identity>
set -euo pipefail
BIN="$1"; VERSION="$2"; IDENTITY="$3"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/dist/AudioNotes.app"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/audio-notes"
sed "s/__VERSION__/$VERSION/g" "$ROOT/packaging/Info.plist" > "$APP/Contents/Info.plist"
if [ -f "$ROOT/packaging/AppIcon.icns" ]; then
  cp "$ROOT/packaging/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
fi
printf 'APPL????' > "$APP/Contents/PkgInfo"

if [ "$IDENTITY" = "-" ]; then
  echo "warning: ad-hoc signing; privacy permissions will be asked again after every rebuild" >&2
fi
codesign --force --deep --timestamp=none \
  --entitlements "$ROOT/packaging/entitlements.plist" \
  --sign "$IDENTITY" "$APP"
echo "Built $APP"
