#!/usr/bin/env bash
# three-target-probe.sh - S0 gate probe: build the title shell
# (torogao-maji-iki + torogao-maji-iki-core only) for Linux,
# Android, and Windows, and report each artefact's SHA-256.
# A step counts only when its artefact exists after the build.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
CRATE_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WS_ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
cd "$WS_ROOT"

NDK_ROOT="${ANDROID_NDK_ROOT:-/opt/android-sdk/ndk/27.2.12479018}"
ANDROID_LINKER="$NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android21-clang"
ANDROID_AR="$NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ar"

echo "== linux (x86_64-unknown-linux-gnu) =="
cargo build -p torogao-maji-iki --target x86_64-unknown-linux-gnu
test -f target/x86_64-unknown-linux-gnu/debug/maji-iki-smoke
sha256sum target/x86_64-unknown-linux-gnu/debug/maji-iki-smoke

echo "== android (aarch64-linux-android, NDK r27c) =="
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ANDROID_LINKER" \
AR_aarch64_linux_android="$ANDROID_AR" \
cargo build -p torogao-maji-iki --target aarch64-linux-android
test -f target/aarch64-linux-android/debug/maji-iki-smoke
sha256sum target/aarch64-linux-android/debug/maji-iki-smoke

echo "== windows (x86_64-pc-windows-gnu) =="
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=/usr/bin/x86_64-w64-mingw32-gcc \
cargo build -p torogao-maji-iki --target x86_64-pc-windows-gnu
test -f target/x86_64-pc-windows-gnu/debug/maji-iki-smoke.exe
sha256sum target/x86_64-pc-windows-gnu/debug/maji-iki-smoke.exe

echo "three-target-probe: PASS (all three artefacts built)"
