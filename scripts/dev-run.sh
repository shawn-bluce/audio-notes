#!/bin/bash
# Runs the debug app against scratch dirs under target/ (never the real
# iCloud library). Extra env (AN_SCRIPT, AN_SNAPSHOT_DIR) passes through.
# Build first: scripts/build-app.sh debug
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export AUDIO_NOTES_LIBRARY="${AUDIO_NOTES_LIBRARY:-$ROOT/target/dev-library}"
export AUDIO_NOTES_LOCAL="${AUDIO_NOTES_LOCAL:-$ROOT/target/dev-local}"
mkdir -p "$AUDIO_NOTES_LIBRARY" "$AUDIO_NOTES_LOCAL"
exec "$ROOT/target/swift/debug/audio-notes" "$@"
