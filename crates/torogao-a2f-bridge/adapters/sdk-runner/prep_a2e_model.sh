#!/bin/bash
# Prepare the Audio2Emotion samples model (model.json + network.trt)
# from the downloaded HF folder, using the SDK's OWN generator
# (audio2emotion-sdk/scripts/gen_sample_data.py — copies the repo's
# model.json/model_config.json/network_info.json/trt_info.json and
# converts network.onnx -> network.trt via audio2x.trt).
#
# The TRT engine is device-bound: TRT_DEVICE is hardcoded 0 in the
# SDK's audio2x/common.py, so the conversion runs under
# CUDA_VISIBLE_DEVICES=1, making the A6000 (SM 8.6) device 0 — the
# same recipe that regenerated the Gate 1 Mark engine for the A6000.
set -e
B=/home/phaedrus/.local/share/pax/audio2face-bridge-20261129
source $B/toolchain/env.sh
DL=$B/sdk/_data/audio2emotion-models/audio2emotion-v2.2
for f in network.onnx network_info.json model_config.json trt_info.json model.json; do
  if [ ! -f "$DL/$f" ]; then
    echo "MISSING: $DL/$f"
    echo "Download nvidia/Audio2Emotion-v2.2 into $DL first (gated repo — see the A2E section of BUILD-LOG.md)."
    exit 1
  fi
done
export PYTHONPATH="$B/sdk/audio2x-common/scripts:$B/sdk/audio2emotion-sdk/scripts${PYTHONPATH:+:$PYTHONPATH}"
export CUDA_VISIBLE_DEVICES=1
# Device-order pin (2026-11-29, A2E follow-on): CUDA default order
# (FASTEST_FIRST) enumerates the A6000 as index 0 and the 4070 as
# index 1 on this box, so the mask alone selects the 4070. PCI_BUS_ID
# order makes index 1 the A6000 (04:00.0), which is what the mask
# intends. Without this, prep built a 0-byte engine on the 4070
# (tactics needed 9-12 GB > 7.8 GB) and the run died downstream.
export CUDA_DEVICE_ORDER=PCI_BUS_ID
cd $B/sdk/audio2emotion-sdk/scripts
$PYTHON gen_sample_data.py
OUT=$B/sdk/_data/generated/audio2emotion-sdk/samples/model
ls -l "$OUT"
test -f "$OUT/model.json" && test -f "$OUT/network.trt" && echo "A2E samples model ready: $OUT"
