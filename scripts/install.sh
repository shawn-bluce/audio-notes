#!/bin/bash
# Replaces the installed app.
#   scripts/install.sh <AudioNotes.app> <folder>
# Quits the installed app first, but never while it is recording. Other
# copies (debug builds, dist/) are left alone.
set -euo pipefail
APP="$1"; DIR="$2"
TARGET="$DIR/AudioNotes.app"
EXE="$TARGET/Contents/MacOS/audio-notes"

running() { ps -axo pid=,comm= | awk -v exe="$EXE" '{ pid = $1; sub(/^ *[0-9]+ /, ""); if ($0 == exe) print pid }'; }

PIDS="$(running)"
for pid in $PIDS; do
  # The journal stays open until the recording is saved.
  if lsof -p "$pid" -Fn 2>/dev/null | grep -q '/journal/'; then
    echo "AudioNotes 正在录音，没有安装。请先结束录音，再运行一次。" >&2
    exit 1
  fi
done
for pid in $PIDS; do kill "$pid" 2>/dev/null || true; done
for _ in $(seq 50); do
  [ -z "$(running)" ] && break
  sleep 0.2
done
if [ -n "$(running)" ]; then
  echo "AudioNotes 没有退出，没有安装。请手动退出后再运行一次。" >&2
  exit 1
fi

rm -rf "$TARGET"
ditto "$APP" "$TARGET"
echo "Installed $TARGET"
[ -z "$PIDS" ] || echo "AudioNotes 已退出，请重新打开。"
