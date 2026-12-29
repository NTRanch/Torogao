#!/bin/sh
# Fetch the pinned MediaPipe Tasks native library (libmediapipe.so)
# from the official mediapipe wheel on PyPI and verify SHA-256 pins
# for both the wheel and the extracted library. The library is NOT
# committed to the repo (licence: Apache-2.0, MediaPipe). The Rust
# estimator (crates/torogao-mocap-estimate) dlopens this library at
# runtime; it is the same native library the former Python route's
# Tasks API called, provisioned the same way fetch_models.sh
# provisions the models.
set -eu
cd "$(dirname "$0")"
mkdir -p lib
wheel=mediapipe-1.2.3-py3-none-manylinux_2_28_x86_64.whl
url=https://files.pythonhosted.org/packages/31/2a/5217e7c5d9984f71fedcc6b33862f6141178ac598d06b0d4b81ea647b9fc/$wheel
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -sSL -o "$tmp/$wheel" "$url"
echo "1fcda646cc7b96f73453acc416ce31d0fba287d0f1fc095865272a7ea6986497  $tmp/$wheel" | sha256sum -c
unzip -o -q -j "$tmp/$wheel" 'mediapipe/tasks/c/libmediapipe.so' -d "$tmp"
cp "$tmp/libmediapipe.so" lib/libmediapipe.so
echo "7ce8b23159d3fd4e8b727e35afbfb35f3d45d6bde1ec11cc01c316b3bf469f63  lib/libmediapipe.so" | sha256sum -c
echo "mediapipe native library pinned and verified"
