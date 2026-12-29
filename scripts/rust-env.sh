# Sourced by the build scripts and the Makefile: puts the Rust toolchain pinned
# in mise.toml first in PATH. `mise exec` is not enough: with another Rust
# (Homebrew's) earlier in PATH, the pinned cargo would run that one's rustc.
for mise in "$(command -v mise 2>/dev/null)" "$HOME/.local/bin/mise" /opt/homebrew/bin/mise; do
  if [ -x "$mise" ]; then
    if rustc="$("$mise" which rustc 2>/dev/null)"; then
      PATH="$(dirname "$rustc"):$PATH"
      # rustup's cargo and rustc are proxies that need to be told the version.
      RUSTUP_TOOLCHAIN="$("$mise" current rust)"
      export PATH RUSTUP_TOOLCHAIN
    else
      echo "warning: run 'mise install' to get the Rust version pinned in mise.toml" >&2
    fi
    break
  fi
done
