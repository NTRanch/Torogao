#!/usr/bin/env bash
# run_smoke.sh -- TRELLIS.2 -> meshfit end-to-end smoke.
#
# Chains the two halves of the bridge exactly as they are run in
# production: the native runner (trellis2-native/1) generates a
# donor GLB + run record from one locked design view, and the
# meshfit standalone intake (trellis-intake/1) admits the pair
# -- definition-bound, provenance-carrying, frozen at S0.
#
# The generation step is the gated one: production conditioning
# is the gated DINOv3 intake, admitted only through a directory
# carrying intake-pin.json + model.safetensors whose hash the
# runner verifies against the pin before any GPU work. While no
# such directory can be presented, the runner refuses by name
# (conditioning_unavailable, exit 2) and this script stops there
# -- the refusal is the harness working, not failing. Once a
# pin-carrying directory exists (the governed models-home intake,
# or a Hugging Face snapshot of facebook/dinov3-vitl16-pretrain-
# lvd1689m completed after the Owner presents the HF credential
# on primo, with an intake-pin.json written for it), this script
# runs unchanged.
#
# Usage:
#   run_smoke.sh --image IMG --dinov3-dir DIR --out-dir DIR
#                [--meshfit PATH] [--python PATH]
#                [--seed-structure N] [--seed-shape N]
#
# --python defaults to $TRELLIS2_RUNNER_PYTHON, then python3.
# The interpreter of record is named in README.md (Paths).
# --meshfit defaults to the meshfit binary on PATH.
set -euo pipefail

IMAGE="" DINOV3_DIR="" OUT_DIR="" MESHFIT="${MESHFIT:-meshfit}"
PYTHON="${TRELLIS2_RUNNER_PYTHON:-python3}"
SEED_SS=56 SEED_SHAPE=42
while [ $# -gt 0 ]; do
  case "$1" in
    --image) IMAGE="$2"; shift 2;;
    --dinov3-dir) DINOV3_DIR="$2"; shift 2;;
    --out-dir) OUT_DIR="$2"; shift 2;;
    --meshfit) MESHFIT="$2"; shift 2;;
    --python) PYTHON="$2"; shift 2;;
    --seed-structure) SEED_SS="$2"; shift 2;;
    --seed-shape) SEED_SHAPE="$2"; shift 2;;
    *) echo "run_smoke: unknown argument $1" >&2; exit 1;;
  esac
done
[ -n "$IMAGE" ] && [ -n "$DINOV3_DIR" ] && [ -n "$OUT_DIR" ] || {
  echo "usage: run_smoke.sh --image IMG --dinov3-dir DIR --out-dir DIR [--meshfit PATH] [--python PATH] [--seed-structure N] [--seed-shape N]" >&2
  exit 1
}

RUNNER="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/trellis2_runner.py"
mkdir -p "$OUT_DIR"
GLB="$OUT_DIR/donor.glb"
RECORD="$OUT_DIR/run-record.json"
INTAKE="$OUT_DIR/intake.json"
PARAMS="$OUT_DIR/params.json"
printf '{"seed_ss": %s, "seed_shape_lr": %s, "seed_shape_hr": %s}\n' \
  "$SEED_SS" "$SEED_SHAPE" "$SEED_SHAPE" > "$PARAMS"

echo "== generation: $RUNNER"
echo "   image=$IMAGE dinov3-dir=$DINOV3_DIR python=$PYTHON"
set +e
"$PYTHON" "$RUNNER" --input "$IMAGE" --output "$GLB" \
  --record "$RECORD" --dinov3-dir "$DINOV3_DIR" \
  --params-json "$PARAMS"
rc=$?
set -e
if [ "$rc" -eq 2 ]; then
  echo "run_smoke: the runner refused by name (see the record at $RECORD);" >&2
  echo "run_smoke: the generation step is gated -- this is the named stop." >&2
  exit 2
fi
[ "$rc" -eq 0 ] || { echo "run_smoke: runner exited $rc" >&2; exit "$rc"; }

echo "== intake: $MESHFIT trellis-intake"
"$MESHFIT" trellis-intake --glb "$GLB" --record "$RECORD" \
  --runner "$RUNNER" --out "$INTAKE" > /dev/null

python3 - "$INTAKE" <<'PYEOF'
import json, sys
d = json.load(open(sys.argv[1]))
assert d["intake_version"] == "trellis-intake/1", d["intake_version"]
assert d["production"] is True, "smoke run must be a production run"
assert d["runner_hash_verified"] is True, "runner hash must bind to the file"
c = d["freeze"]["census"]
assert c["face_count"] > 0, "empty census"
print("SMOKE PASS: definition", d["definition_sha256"])
print("  freeze sha256:", d["freeze"]["sha256"])
print("  census: %d vertices, %d faces, watertight %s"
      % (c["vertex_count"], c["face_count"], c["watertight"]))
PYEOF
