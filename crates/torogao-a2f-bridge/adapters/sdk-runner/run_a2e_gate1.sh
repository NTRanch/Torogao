#!/bin/bash
# Follow-on run: the moment the A2E weights exist on primo, this runs
# the whole Gate 1 comparison — prep the A2E samples model, run the
# Gate 1 sentence through A2E -> A2F with a live emotion vector, and
# measure the upper-face channels against Gate 1's zero-emotion
# baseline (gate1/mark_weights.json).
#
# After this script: import gate1-a2e/mark_weights_a2e.json with the
# bridge importer (--allow-unmapped for the 16 tongue channels, as
# Gate 1), bake onto the test face, census, and render stills at the
# measured peaks — the same verdict-pack shape as gate1-pack/.
set -e
B=/home/phaedrus/.local/share/pax/audio2face-bridge-20261129
source $B/toolchain/env.sh
A2E_MODEL=$B/sdk/_data/generated/audio2emotion-sdk/samples/model/model.json
if [ ! -f "$A2E_MODEL" ]; then
  bash $B/runner/prep_a2e_model.sh
fi
mkdir -p $B/gate1-a2e
# The A6000 (SM 8.6) is CUDA device 0 under this mask; both TRT
# engines (Mark + A2E) were built for it under the same recipe.
export CUDA_VISIBLE_DEVICES=1
# Device-order pin (2026-11-29, A2E follow-on): CUDA default order
# (FASTEST_FIRST) enumerates the A6000 as index 0 and the 4070 as
# index 1 on this box, so the mask alone selects the 4070. PCI_BUS_ID
# order makes index 1 the A6000 (04:00.0), which is what the mask
# intends. Without this, prep built a 0-byte engine on the 4070
# (tactics needed 9-12 GB > 7.8 GB) and the run died downstream.
export CUDA_DEVICE_ORDER=PCI_BUS_ID
$B/runner/a2e_a2f_run \
  --bundle $B/sdk/_data/generated/audio2face-sdk/samples/data/mark/model.json \
  --a2e-model $A2E_MODEL \
  --audio $B/gate1/test_sentence_16k.wav \
  --names $B/runner/names_mark_skin_tongue.txt \
  --out $B/gate1-a2e/mark_weights_a2e.json \
  --emotion-out $B/gate1-a2e/emotions.csv
$PYTHON $B/runner/measure_upper_face.py \
  $B/gate1/mark_weights.json $B/gate1-a2e/mark_weights_a2e.json
