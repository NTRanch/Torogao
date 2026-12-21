#!/usr/bin/env bash
# maji-iki play-session: staged native-play validation for the
# Maji_Iki clean-room build (RE completeness contract, closure
# census S1.14). Developed 2026-12-20 by the play-prep lane; home
# of record: crates/torogao-maji-iki/harness/play-session.sh in
# the torogao tree.
#
# WHAT THIS SCRIPT IS
#   Everything up to the play itself, in executable form:
#   stage 1 (always): build the title binaries and run the
#     harness battery natively (smoke twin-run, replay checksum,
#     scripted playthrough). This is HARNESS evidence and the
#     script says so in its own log - the contract expressly
#     excludes harness runs as play evidence.
#   stage 2 (the play): launch the game PLAYER binary in a
#     private Xvfb display (never the operator's live session,
#     editor, or terminal), drive it with scripted input, and
#     capture the display to a phone-playable MP4 plus a session
#     log. Everything the script starts, it stops (trap on EXIT).
#
# PLAYER STATE (2026-12-20): no player binary exists in the
# fleet for this title - the title crate ships harness binaries
# only (maji-iki-smoke / maji-iki-replay / maji-iki-playthrough)
# and the core's PresentationEngine produces state, not pixels.
# Until a `maji-iki-play` binary (or $MAJI_IKI_PLAYER) exists,
# stage 2 cannot run: the script writes BLOCKED-NO-PLAYER as
# its result and exits 3. A blocked run is a result, never a
# silent pass (estate silent-check rule).
#
# The play itself is an Owner-present act (closure census
# Addendum A.3 item 10). This script stages and, when a player
# exists, executes the capture mechanics; it does not certify
# the play gate - the evidence lands in the session dir for the
# census act to record.
#
# Usage:
#   play-session.sh [--check] [--play] [--duration <s>]
# Env:
#   MAJI_IKI_WT       torogao worktree (default: derived from
#                     this script's location, ../../.. from the
#                     crate harness dir; else $HOME/.GH/NTRanch/torogao)
#   MAJI_IKI_CSV_DIR  completed CSV dir (S5 output of record)
#   MAJI_IKI_S1_DIR   frozen sprite-part/1 dir (S1 output of record)
#   MAJI_IKI_GHOSTPOP_HOME  ghostpop package home for the title's
#                     schisma prove checks (default: the restore
#                     seat ~/.local/share/pax/maji-s1-restore-20261219/ghostpop-home;
#                     without it, 2 of the 8 prove checks cannot
#                     be judged on the machine and the script
#                     says so instead of failing the stage)
#   MAJI_IKI_PLAYER   explicit player binary path (stage 2)
#   MAJI_IKI_OUT      session output root
#                     (default: ~/.local/share/pax/maji-iki-play-sessions)
set -u

MODE="check"
DURATION=120
while [ $# -gt 0 ]; do
  case "$1" in
    --check) MODE="check" ;;
    --play) MODE="play" ;;
    --duration) DURATION="${2:?--duration needs a value}"; shift ;;
    *) echo "unknown arg: $1" >&2; exit 2 ;;
  esac
  shift
done

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
WT="${MAJI_IKI_WT:-}"
if [ -z "$WT" ]; then
  if [ -f "$SCRIPT_DIR/../../../Cargo.toml" ]; then
    WT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
  else
    WT="$HOME/.GH/NTRanch/torogao"
  fi
fi
CSV_DIR="${MAJI_IKI_CSV_DIR:-}"
S1_DIR="${MAJI_IKI_S1_DIR:-}"
OUT_ROOT="${MAJI_IKI_OUT:-$HOME/.local/share/pax/maji-iki-play-sessions}"
STAMP="$(date +%Y%m%d-%H%M%S)"
OUT="$OUT_ROOT/$STAMP"
mkdir -p "$OUT"
LOG="$OUT/session.log"
STATUS="$OUT/STATUS"
exec > >(tee -a "$LOG") 2>&1

echo "maji-iki play-session $STAMP mode=$MODE"
echo "worktree: $WT"
echo "NOTE: stage 1 output is harness evidence, NOT play evidence (census S1.14)."

block() { # block <code> <reason...>
  local code="$1"; shift
  echo "BLOCKED: $*" | tee "$STATUS"
  exit "$code"
}

# ---- tool probes (named, never silent) -------------------------------
for tool in cargo ffmpeg; do
  command -v "$tool" >/dev/null 2>&1 || block 3 "missing tool: $tool"
done
if [ "$MODE" = "play" ]; then
  for tool in Xvfb xdotool; do
    command -v "$tool" >/dev/null 2>&1 || block 3 "missing tool for --play: $tool"
  done
fi

# ---- data dirs ---------------------------------------------------------
[ -n "$CSV_DIR" ] || block 3 "MAJI_IKI_CSV_DIR unset (S5 CSV dir of record required)"
[ -n "$S1_DIR" ] || block 3 "MAJI_IKI_S1_DIR unset (S1 frozen-docs dir of record required)"
[ -f "$CSV_DIR/Prof_Text_csv.csv" ] || block 3 "CSV dir lacks Prof_Text_csv.csv: $CSV_DIR"
[ -f "$S1_DIR/pose-8602.json" ] || block 3 "S1 dir lacks pose-8602.json: $S1_DIR"
echo "data: csv=$CSV_DIR s1=$S1_DIR"

# ---- stage 1: build + harness battery (native) -------------------------
export PATH="$HOME/.cargo/bin:$PATH"
cd "$WT" || block 3 "worktree not found: $WT"
echo "=== stage 1: cargo build -p torogao-maji-iki --bins ==="
cargo build -p torogao-maji-iki --bins || block 3 "cargo build failed"
BIN="$WT/target/debug"
[ -x "$BIN/maji-iki-smoke" ] || block 3 "maji-iki-smoke missing after build"

echo "=== harness: smoke twin-run ==="
"$BIN/maji-iki-smoke" > "$OUT/smoke-1.txt" 2>/dev/null
"$BIN/maji-iki-smoke" > "$OUT/smoke-2.txt" 2>/dev/null
cmp -s "$OUT/smoke-1.txt" "$OUT/smoke-2.txt" || block 3 "smoke twin-run diverged"
cat "$OUT/smoke-1.txt"

echo "=== harness: replay checksum ==="
"$BIN/maji-iki-replay" | tee "$OUT/replay.txt"
rg -q "checksum=20dff6dbfebf5e65" "$OUT/replay.txt" \
  || block 3 "replay checksum mismatch (see replay.txt)"

echo "=== harness: scripted playthrough (6 phases / 59 steps) ==="
"$BIN/maji-iki-playthrough" "$CSV_DIR" "$S1_DIR" | tee "$OUT/playthrough.txt"
rg -q "maji-iki-playthrough: PASS" "$OUT/playthrough.txt" \
  || block 3 "playthrough battery failed (see playthrough.txt)"

echo "=== harness: schisma prove (title embedding, env-wired) ==="
GHOSTPOP_HOME="${MAJI_IKI_GHOSTPOP_HOME:-$HOME/.local/share/pax/maji-s1-restore-20261219/ghostpop-home}"
if [ -d "$GHOSTPOP_HOME" ]; then
  MAJI_IKI_CSV_DIR="$CSV_DIR" MAJI_IKI_S1_DIR="$S1_DIR" \
    MAJI_IKI_GHOSTPOP_HOME="$GHOSTPOP_HOME" \
    "$BIN/maji-iki-smoke" prove 2>&1 | tee "$OUT/prove.txt"
  rg -q "PASS — 8 pass, 0 fail, 0 error" "$OUT/prove.txt" \
    || block 3 "prove verdict not 8/8 (see prove.txt)"
else
  echo "prove: SKIPPED-NO-GHOSTPOP - $GHOSTPOP_HOME absent; frame-ghost/frame-pop checks unjudgeable on this machine (6/8 state, named, not hidden)" \
    | tee "$OUT/prove.txt"
fi
echo "stage 1: harness battery PASS (harness evidence only)"

if [ "$MODE" = "check" ]; then
  echo "STAGE-OK player=absent play=not-run" > "$STATUS"
  echo "check complete: stage 1 green; stage 2 awaits a player binary."
  exit 0
fi

# ---- stage 2: the play (isolated capture) ------------------------------
PLAYER="${MAJI_IKI_PLAYER:-}"
if [ -z "$PLAYER" ]; then
  for cand in "$BIN/maji-iki-play" "$WT/target/release/maji-iki-play"; do
    [ -x "$cand" ] && PLAYER="$cand" && break
  done
fi
[ -n "$PLAYER" ] && [ -x "$PLAYER" ] \
  || block 3 "NO-PLAYER: no maji-iki-play binary in the tree and MAJI_IKI_PLAYER unset - the title has no player front-end yet; stage 2 cannot run"

DISP_NUM=99
while [ -e "/tmp/.X${DISP_NUM}-lock" ]; do DISP_NUM=$((DISP_NUM+1)); done
export DISPLAY=":$DISP_NUM"
XVFB_PID=""; PLAYER_PID=""; FFMPEG_PID=""
cleanup() {
  [ -n "$FFMPEG_PID" ] && kill "$FFMPEG_PID" 2>/dev/null
  [ -n "$PLAYER_PID" ] && kill "$PLAYER_PID" 2>/dev/null
  [ -n "$XVFB_PID" ] && kill "$XVFB_PID" 2>/dev/null
}
trap cleanup EXIT

echo "=== stage 2: isolated play capture (Xvfb $DISPLAY, ${DURATION}s) ==="
Xvfb "$DISPLAY" -screen 0 1280x720x24 > "$OUT/xvfb.log" 2>&1 &
XVFB_PID=$!
sleep 2
MAJI_IKI_CSV_DIR="$CSV_DIR" MAJI_IKI_S1_DIR="$S1_DIR" \
  "$PLAYER" > "$OUT/player.log" 2>&1 &
PLAYER_PID=$!
sleep 3
kill -0 "$PLAYER_PID" 2>/dev/null || block 3 "player exited during startup (see player.log)"
ffmpeg -y -f x11grab -video_size 1280x720 -framerate 30 -i "$DISPLAY" \
  -t "$DURATION" -c:v libx264 -pix_fmt yuv420p -movflags +faststart \
  "$OUT/play.mp4" > "$OUT/ffmpeg.log" 2>&1 &
FFMPEG_PID=$!
# Scripted input: neutral navigation keys on a fixed cadence.
# The follow-on play act replaces this with the Owner-directed
# scenario; the keys below only prove input reaches the player.
# Key delivery: focus the player window once, then send
# plain XTEST keys. `xdotool key --window` synthesises
# XSendEvent events, which winit never receives; XTEST
# input after a real focus is what the player sees.
WID="$(xdotool search --name . | head -1)"
[ -n "$WID" ] && xdotool windowfocus --sync "$WID" 2>/dev/null || true
for i in $(seq 1 6); do
  sleep 10
  xdotool key Return 2>/dev/null || true
done
wait "$FFMPEG_PID" 2>/dev/null; FFMPEG_PID=""
kill "$PLAYER_PID" 2>/dev/null; PLAYER_PID=""
[ -s "$OUT/play.mp4" ] || block 3 "capture produced no MP4"
echo "PLAY-CAPTURED $OUT/play.mp4" > "$STATUS"
echo "stage 2 complete: $OUT/play.mp4"
