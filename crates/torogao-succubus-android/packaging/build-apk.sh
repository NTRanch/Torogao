#!/usr/bin/env bash
# Delilah (Succubus Successor) verification build — Gradle-free
# APK packaging (debug-signed), adapted from the
# torogao-maji-iki-android pipeline of record: every version is
# RESOLVED from what is installed and echoed, never assumed.
# Deviations from the maji script, named: (1) crate/lib/APK
# names are this title's; (2) RUSTC_WRAPPER is emptied and
# SOURCE_DATE_EPOCH pinned before cargo runs — the primo
# Android trap of record (TOOLS.md): the cargo-ndk -> sccache
# chain can hand clang a set-but-empty SOURCE_DATE_EPOCH and
# fail C compiles (ring's, when a dependency carries one);
# bypassing the estate sccache wiring removes the injection
# path. The artefact is unchanged by either setting.
#
# Pipeline: cargo-ndk builds libtorogao_succubus_android.so
# for both ABIs (arm64-v8a is the estate's phone target;
# x86_64 is the AVD verification runtime's ABI) in one fat
# APK -> aapt2 links the manifest + assets against
# android.jar -> the .so files are added under lib/<abi>/
# stored (uncompressed, page-aligned via zipalign -p) ->
# apksigner signs with a DEBUG keystore. Debug signing is
# for the sideload/emulator proof only.
#
# Run from the torogao workspace root, through a login shell
# (bash -lc) so the tree-pinned toolchain resolves.
set -euo pipefail

export RUSTC_WRAPPER=
export SOURCE_DATE_EPOCH=1700000000

SDK="${ANDROID_SDK_ROOT:-/opt/android-sdk}"
PKG="crates/torogao-succubus-android/packaging"
OUT="$PKG/out"
KEYSTORE="$PKG/debug.keystore"
ASSETS="$PKG/assets-stage"

BT="$(ls -d "$SDK"/build-tools/*/ | sort -V | tail -1)"
JAR="$(ls -d "$SDK"/platforms/*/ | sort -V | tail -1)android.jar"
echo "build-tools: $BT"
echo "platform jar: $JAR"

# NDK 28 resolution (the coin pipeline's pin): the SDK's 28
# install wins; the standalone /opt/android-ndk is taken
# only if its revision is a 28 line.
NDK=""
for cand in "$SDK"/ndk/28.* /opt/android-ndk; do
    if [ -f "$cand/source.properties" ] && grep -q '^Pkg.Revision = 28\.' "$cand/source.properties"; then
        NDK="$cand"
        break
    fi
done
if [ -z "$NDK" ]; then
    echo "STOP: no NDK 28 resolved under $SDK/ndk or /opt/android-ndk" >&2
    exit 1
fi
export ANDROID_NDK_HOME="$NDK"
echo "ndk: $NDK ($(grep '^Pkg.Revision' "$NDK/source.properties"))"

[ -f "$ASSETS/succubus-assets.txt" ] || { echo "STOP: assets not staged (run stage-assets.sh first)" >&2; exit 1; }

echo "== cargo-ndk build (arm64-v8a + x86_64, release) =="
cargo ndk -t arm64-v8a -t x86_64 build --release -p torogao-succubus-android

mkdir -p "$OUT/lib/arm64-v8a" "$OUT/lib/x86_64"
cp target/aarch64-linux-android/release/libtorogao_succubus_android.so "$OUT/lib/arm64-v8a/"
cp target/x86_64-linux-android/release/libtorogao_succubus_android.so "$OUT/lib/x86_64/"

# A C++ runtime ships only if an ABI's .so links it (the
# coin pipeline's conditional, kept verbatim in effect).
for abi in arm64-v8a x86_64; do
    case $abi in
        arm64-v8a) TRIPLE=aarch64-linux-android ;;
        x86_64)    TRIPLE=x86_64-linux-android ;;
    esac
    CXXLIB="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/$TRIPLE/libc++_shared.so"
    if [ -f "$CXXLIB" ] && grep -q 'libc++_shared' "$OUT/lib/$abi/libtorogao_succubus_android.so"; then
        cp "$CXXLIB" "$OUT/lib/$abi/"
        echo "bundled libc++_shared.so for $abi (linked by the shell)"
    fi
done

echo "== aapt2 link (manifest + assets) =="
"$BT/aapt2" link \
    -I "$JAR" \
    --manifest "$PKG/AndroidManifest.xml" \
    -A "$ASSETS" \
    --auto-add-overlay \
    -o "$OUT/unsigned.apk"

echo "== add native libs (stored) + align =="
(cd "$OUT" && zip -q -0 unsigned.apk lib/arm64-v8a/libtorogao_succubus_android.so lib/x86_64/libtorogao_succubus_android.so)
for abi in arm64-v8a x86_64; do
    if [ -f "$OUT/lib/$abi/libc++_shared.so" ]; then
        (cd "$OUT" && zip -q -0 unsigned.apk "lib/$abi/libc++_shared.so")
    fi
done
"$BT/zipalign" -f -p 4 "$OUT/unsigned.apk" "$OUT/aligned.apk"

echo "== debug keystore + sign =="
if [ ! -f "$KEYSTORE" ]; then
    JH="${JAVA_HOME:-$(dirname "$(dirname "$(readlink -f "$(which java)")")")}"
    "$JH/bin/keytool" -genkeypair -v \
        -keystore "$KEYSTORE" -storepass android -keypass android \
        -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=Android Debug,O=Android,C=US"
fi
"$BT/apksigner" sign \
    --ks "$KEYSTORE" --ks-pass pass:android --key-pass pass:android \
    --out "$OUT/delilah-verify-debug.apk" "$OUT/aligned.apk"

echo "== verify =="
"$BT/apksigner" verify --print-certs "$OUT/delilah-verify-debug.apk"
"$BT/aapt2" dump badging "$OUT/delilah-verify-debug.apk" | head -5
ls -l "$OUT/delilah-verify-debug.apk"
sha256sum "$OUT/delilah-verify-debug.apk"
echo "APK-DONE"
