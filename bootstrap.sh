#!/usr/bin/env bash
# === SIGIL ===============================================
# File:      bootstrap.sh
# Purpose:   Get the chronicle and memchron binaries into any fresh Claude session
# Author:    Claude (Sonnet 5.5, claude.ai chat)
# Operator:  Odin Nash
# Created:   2026-12-16   Version: 0.1.0
# Language:  Thin shell glue (downloads, verifies and builds Rust binaries; no other logic)
#            Rust cannot run before its own binary exists, so this is the one bootstrap
#            exception. Pending Odin's explicit approval of the exception, per Law 2.
# Tags:      #order-of-sonata #thread-chronicle
# Mend:      3-attempt self-healing protocol applies (attempt 1: release, attempt 2: source build,
#            attempt 3: stop and report)
# ===========================================================
#
# Usage:   bash bootstrap.sh
# Config:  CHRONICLE_REPO  repo URL        (default: the GitHub repo below)
#          CHRONICLE_TAG   release tag     (default: v0.1.0)
#          CHRONICLE_BIN   install dir     (default: $HOME/bin)
#          BINS            which to fetch  (default: "chronicle memchron")
# Log:     $HOME/chronicle-bootstrap.log (verbose, timestamped)

set -u
REPO="${CHRONICLE_REPO:-https://github.com/The-Sovereign-Forge/chronicle-tools}"
TAG="${CHRONICLE_TAG:-v0.1.0}"
DEST="${CHRONICLE_BIN:-$HOME/bin}"
BINS="${BINS:-chronicle memchron}"
LOG="$HOME/chronicle-bootstrap.log"
mkdir -p "$DEST"

log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*" | tee -a "$LOG" >&2; }
have_all() { for b in $BINS; do [ -x "$DEST/$b" ] || return 1; done; }

# Attempt 1: prebuilt release (fast path)
attempt_release() {
  log "ATTEMPT 1: prebuilt release $TAG from $REPO"
  local tmp; tmp="$(mktemp -d)"
  local base="$REPO/releases/download/$TAG"
  curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS" || { log "FAIL 1: could not fetch SHA256SUMS (no release yet, or network blocked)"; return 1; }
  for b in $BINS; do
    curl -fsSL "$base/$b-linux-x86_64" -o "$tmp/$b-linux-x86_64" || { log "FAIL 1: download of $b failed"; return 1; }
  done
  ( cd "$tmp" && grep -E " ($(echo $BINS | sed 's/ /|/g'))-linux-x86_64\$" SHA256SUMS | sha256sum -c - ) >>"$LOG" 2>&1 \
    || { log "FAIL 1: checksum mismatch, refusing to install"; return 1; }
  for b in $BINS; do install -m 755 "$tmp/$b-linux-x86_64" "$DEST/$b"; done
  log "OK 1: installed from release"
}

# Attempt 2: refactored path, build from source
attempt_source() {
  log "ATTEMPT 2: build from source (reason for refactor: attempt 1 failed, see above)"
  command -v cargo >/dev/null 2>&1 || { log "installing cargo via apt"; apt-get install -y cargo >>"$LOG" 2>&1 || { log "FAIL 2: apt install cargo failed"; return 1; }; }
  local src; src="$(mktemp -d)"
  git clone --depth 1 "$REPO" "$src/repo" >>"$LOG" 2>&1 || { log "FAIL 2: git clone failed"; return 1; }
  for b in $BINS; do
    local dir="$src/repo/docs/memchron"
    [ "$b" = "chronicle" ] && dir="$src/repo/docs/thread-chronicle/chronicle-src"
    log "building $b in $dir"
    ( cd "$dir" && cargo build --release >>"$LOG" 2>&1 ) || { log "FAIL 2: cargo build of $b failed"; return 1; }
    install -m 755 "$dir/target/release/$b" "$DEST/$b"
  done
  log "OK 2: built from source"
}

attempt_release || attempt_source || {
  log "ATTEMPT 3: STOP. Both paths failed. Full details are in $LOG. Hand that file to Odin."
  exit 1
}
have_all && log "DONE: $(for b in $BINS; do echo -n "$DEST/$b "; done)" || { log "FAIL: binaries missing after install"; exit 1; }
