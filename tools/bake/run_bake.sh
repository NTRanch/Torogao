#!/bin/bash
# run_bake.sh -- run the E1 creator bake (DESIGN section 2),
# native route (class-5 bench replacement, 2026-12-28: the
# Blender bake_creator.py was replaced by creator_bake in
# crates/torogao-meshfit, operating on the chassis GLB of
# record — the canonical base's own GLB export of the
# chassis .blend).
#
# Usage: run_bake.sh <record.json> <out-dir>
#
# Produces <out-dir>/bake.glb, sidecar.json and gate.json.
# No Blender is involved; the .blend working file the old
# route saved is not emitted (its only GLB-visible content,
# the channel colours, lands in the GLB extras table).
# Environment overrides: CREATOR_BAKE, CANONICAL_BASE,
# CHASSIS_GLB, CENSUS, BAKE_GATE.
set -euo pipefail
RECORD=$1
OUT=$2
BAKE=${CREATOR_BAKE:-creator_bake}
BASE=${CANONICAL_BASE:-$HOME/.local/share/pax/prima-canonical-base-20261124}
CHASSIS=${CHASSIS_GLB:-$BASE/base-template-v2/export/prima-rung6.glb}
CENSUS=${CENSUS:-$BASE/evidence/rung4b-census.json}
TOOLS=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$OUT"
"$BAKE" "$CHASSIS" "$CENSUS" "$RECORD" "$TOOLS/retopo_routes.json" \
  "$OUT/bake.glb" "$OUT/sidecar.json"
"${BAKE_GATE:-bake-gate}" "$OUT/bake.glb" "$RECORD" > "$OUT/gate.json"
echo "BAKE_OK $OUT"
