#!/bin/bash
# run_bake.sh -- run the E1 creator bake (DESIGN section 2).
#
# Usage: run_bake.sh <record.json> <out-dir>
#
# Produces <out-dir>/bake.glb, bake.blend, sidecar.json and
# gate.json. CPU only; the OFFICIAL Blender build (the
# chassis carries IK -- the Arch build segfaults on it).
# Environment overrides: BLENDER, CANONICAL_BASE, CHASSIS,
# CENSUS.
set -euo pipefail
RECORD=$1
OUT=$2
BLENDER=${BLENDER:-$HOME/.cache/azoth/blender-official/blender-5.3.0-linux-x64/blender}
BASE=${CANONICAL_BASE:-$HOME/.local/share/pax/prima-canonical-base-20261124}
CHASSIS=${CHASSIS:-$BASE/base-template-v2/chassis/prima-base-rung6.blend}
CENSUS=${CENSUS:-$BASE/evidence/rung4b-census.json}
TOOLS=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$OUT"
"$BLENDER" --background --factory-startup --python "$TOOLS/bake_creator.py" -- \
  "$CHASSIS" "$CENSUS" "$RECORD" "$TOOLS/retopo_routes.json" \
  "$OUT/bake.glb" "$OUT/bake.blend" "$OUT/sidecar.json"
python3 "$TOOLS/bake_gate.py" "$OUT/bake.glb" "$RECORD" > "$OUT/gate.json"
echo "BAKE_OK $OUT"
