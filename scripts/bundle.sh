#!/bin/bash
# Assembles dist/AudioNotes.app from the release binaries and signs it.
#   scripts/bundle.sh <app binary> <mcp binary> <version> <sign identity>
set -euo pipefail
BIN="$1"; MCP="$2"; VERSION="$3"; IDENTITY="$4"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/dist/AudioNotes.app"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Helpers" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/audio-notes"
cp "$MCP" "$APP/Contents/Helpers/audionotes-mcp"
sed "s/__VERSION__/$VERSION/g" "$ROOT/packaging/Info.plist" > "$APP/Contents/Info.plist"
if [ -f "$ROOT/packaging/AppIcon.icns" ]; then
  cp "$ROOT/packaging/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
fi
printf 'APPL????' > "$APP/Contents/PkgInfo"

if [ "$IDENTITY" = "-" ]; then
  echo "warning: ad-hoc signing; privacy permissions will be asked again after every rebuild" >&2
fi
# Inside out, not --deep: that would give the MCP server the app's entitlements.
codesign --force --timestamp=none --identifier dev.audionotes.mcp \
  --sign "$IDENTITY" "$APP/Contents/Helpers/audionotes-mcp"
codesign --force --timestamp=none \
  --entitlements "$ROOT/packaging/entitlements.plist" \
  --sign "$IDENTITY" "$APP"
echo "Built $APP"
