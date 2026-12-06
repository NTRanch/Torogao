#!/usr/bin/env bash
# Builds the vendored OptCuts stage binary and its
# Triangle-replacement crate. See README.md / PATCHES.md.
set -euo pipefail
cd "$(dirname "$0")"

# 1. The triangulation crate (patch 3) — a standalone cargo package;
#    its release staticlib is linked into OptCuts_bin.
cargo build --release --manifest-path ../triangulate/Cargo.toml

# 2. The C++ binary. Clang, as in the study build (study patch 3 was
#    a build-invocation patch: pip-venv CMake 3.27.9 + Clang 23,
#    -std=c++14; the estate CMake needs nothing version-specific, so
#    the system CMake is used — deviation named in PATCHES.md).
CC=clang CXX=clang++ cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build -j "$(nproc)"

echo "built: $(pwd)/build/OptCuts_bin"
