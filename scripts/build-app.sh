#!/bin/bash
# Builds the app: Rust static library -> Swift bindings -> SwiftUI executable.
#   scripts/build-app.sh [debug|release]
# A release build also builds the MCP server that ships inside the app
# (target/release/audionotes-mcp).
# Prints the path of the executable on the last line.
set -euo pipefail
PROFILE="${1:-debug}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
. scripts/rust-env.sh
export MACOSX_DEPLOYMENT_TARGET=14.2
# Shown in the settings and the log; "+" means with changes not committed.
AN_COMMIT="$(git rev-parse --short HEAD 2>/dev/null || true)"
if [ -n "$AN_COMMIT" ] && [ -n "$(git status --porcelain)" ]; then AN_COMMIT="$AN_COMMIT+"; fi
export AN_COMMIT

FLAGS=(); [ "$PROFILE" = release ] && FLAGS=(--release)
cargo build -p an-bridge --lib ${FLAGS[@]+"${FLAGS[@]}"} >&2
if [ "$PROFILE" = release ]; then cargo build -p an-mcp --release >&2; fi
export AN_RUST_LIB_DIR="$ROOT/target/$PROFILE"
LIB="$AN_RUST_LIB_DIR/liban_bridge.a"

# Bindings: regenerate when the interface may have changed, but only touch
# the generated files when their content did (keeps Swift builds incremental).
STAMP="$ROOT/target/bindings-$PROFILE.stamp"
GEN="$ROOT/macos/Generated"
if [ ! -f "$GEN/AudioNotesCore/AudioNotesCore.swift" ] || [ "$LIB" -nt "$STAMP" ]; then
  TMP="$(mktemp -d)"
  cargo run -q -p uniffi-bindgen -- \
    generate --no-format --language swift --out-dir "$TMP" "$LIB" >&2
  mkdir -p "$GEN/AudioNotesCore" "$GEN/AudioNotesCoreFFI"
  put() { cmp -s "$1" "$2" || cp "$1" "$2"; }
  put "$TMP/AudioNotesCore.swift" "$GEN/AudioNotesCore/AudioNotesCore.swift"
  put "$TMP/AudioNotesCoreFFI.h" "$GEN/AudioNotesCoreFFI/AudioNotesCoreFFI.h"
  put "$TMP/AudioNotesCoreFFI.modulemap" "$GEN/AudioNotesCoreFFI/module.modulemap"
  rm -r "$TMP"
  touch "$STAMP"
fi

SWIFT=(swift build --package-path "$ROOT/macos" --scratch-path "$ROOT/target/swift" -c "$PROFILE" --product audio-notes)
EXE="$("${SWIFT[@]}" --show-bin-path)/audio-notes"
# SwiftPM does not notice a changed static library: relink by hand.
if [ -f "$EXE" ] && [ "$LIB" -nt "$EXE" ]; then rm "$EXE"; fi
"${SWIFT[@]}" >&2
echo "$EXE"
