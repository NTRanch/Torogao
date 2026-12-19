#!/usr/bin/env bash
# three-target-probe.sh - S0 gate probe: build the title shell
# (torogao-hypnosis + torogao-hypnosis-core only) for Linux,
# Android, and Windows, and report each artefact's SHA-256.
# A step counts only when its artefact exists after the build.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
# Build-space rule: artefacts land on bulk2, never the root pool.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/mnt/bulk2/pax-seats/hypnosis-master-build-20261219/target}"
CRATE_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WS_ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
cd "$WS_ROOT"

NDK_ROOT="${ANDROID_NDK_ROOT:-/opt/android-sdk/ndk/27.2.12479018}"
ANDROID_LINKER="$NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android21-clang"
ANDROID_AR="$NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ar"

echo "== linux (x86_64-unknown-linux-gnu) =="
cargo build -p torogao-hypnosis --target x86_64-unknown-linux-gnu
test -f "$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/debug/hypnosis-smoke"
sha256sum "$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/debug/hypnosis-smoke"

echo "== android (aarch64-linux-android, NDK r27c) =="
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ANDROID_LINKER" \
AR_aarch64_linux_android="$ANDROID_AR" \
cargo build -p torogao-hypnosis --target aarch64-linux-android
test -f "$CARGO_TARGET_DIR/aarch64-linux-android/debug/hypnosis-smoke"
sha256sum "$CARGO_TARGET_DIR/aarch64-linux-android/debug/hypnosis-smoke"

echo "== windows (x86_64-pc-windows-gnu) =="
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=/usr/bin/x86_64-w64-mingw32-gcc \
cargo build -p torogao-hypnosis --target x86_64-pc-windows-gnu
test -f "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/debug/hypnosis-smoke.exe"
sha256sum "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/debug/hypnosis-smoke.exe"

echo "three-target-probe: PASS (all three artefacts built)"
