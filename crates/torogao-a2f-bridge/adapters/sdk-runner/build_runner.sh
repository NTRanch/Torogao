#!/bin/bash
# Build the Gate 1 blendshape-weight runner against the pinned toolchain.
# The LD_LIBRARY_PATH prefix is load-bearing: GNU ld resolves the NVIDIA
# libs DT_NEEDED stubs (librt/libpthread/libdl) through LD_LIBRARY_PATH,
# and the host /usr/lib/librt.so.1 is ABI-incompatible with the sysroot
# glibc 2.39 chosen for this link. Stubs live in toolchain/linkstubs.
set -e
B=/home/phaedrus/.local/share/pax/audio2face-bridge-20261129
source $B/toolchain/env.sh
cd $B/runner
LD_LIBRARY_PATH=$B/toolchain/linkstubs:$LD_LIBRARY_PATH \
$B/toolchain/bin/g++14 -std=c++17 -O2 a2f_blendshape_run.cpp -o a2f_blendshape_run \
  -Wl,-rpath,$B/toolchain/trt-root/lib \
  -Wl,-rpath,$B/toolchain/cuda-12.9/lib64 \
  -Wl,-rpath,$B/sdk/_build/release/audio2x-sdk/lib \
  -I$B/sdk/audio2face-sdk/include -I$B/sdk/audio2x-common/include \
  -I$B/toolchain/cuda-12.9/include -I$B/toolchain/trt-root/include \
  $B/sdk/_build/release/audio2face-sdk/source/audio2face-core/libaudio2face-core.a \
  $B/sdk/_build/release/audio2x-common/lib/libaudio2x-common.a \
  $B/sdk/_build/release/audio2emotion-sdk/lib/libaudio2emotion-core.a \
  ~/.cache/packman/chk/cnpy/20180601-0-cci-linux-x86_64-static-release/lib/libcnpy.a \
  -L$B/sdk/_build/release/audio2x-sdk/lib -laudio2x \
  -L$B/toolchain/trt-root/lib -lnvinfer -lnvinfer_plugin -lnvonnxparser \
  -L$B/toolchain/cuda-12.9/lib64 -lcudart -lcublas -lcurand -lz -ldl -lpthread
