#!/bin/bash
# Regenerate the Mark samples data with its TRT engine built for the
# A6000 (SM 8.6). The 2026-11-29 Gate 1 regeneration ran under
# CUDA_VISIBLE_DEVICES=1 alone, which on this box (CUDA FASTEST_FIRST
# order: A6000=0, 4070=1) selected the 4070 — its engine plan is
# compute 8.9 and refuses to deserialize on the A6000. PCI_BUS_ID
# order + mask 1 makes device 0 the A6000. See BUILD-LOG A2E section.
set -e
B=/home/phaedrus/.local/share/pax/audio2face-bridge-20261129
source $B/toolchain/env.sh
export PYTHONPATH="$B/sdk/audio2x-common/scripts:$B/sdk/audio2face-sdk/scripts${PYTHONPATH:+:$PYTHONPATH}"
export CUDA_VISIBLE_DEVICES=1
export CUDA_DEVICE_ORDER=PCI_BUS_ID
cd $B/sdk/audio2face-sdk/scripts
$PYTHON $B/gate1/gen_mark.py
ls -l $B/sdk/_data/generated/audio2face-sdk/samples/data/mark/network.trt
