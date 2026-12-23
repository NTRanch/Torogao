#!/usr/bin/env bash
# Lanhua leg-4 verification build — Gradle-free APK packaging
# (debug-signed), adapted from the torogao-maji-iki-android
# pipeline of record (itself from torogao-coin-android): every
# version is RESOLVED from what is installed and echoed, never
# assumed. Deviations from the Maji script, named: (1) the APK
# carries NO game data — the bundle (143 MB) and asset pack
# (1.5 GB) are staged into the app's files dir by the run
# script via run-as (the manifest is debuggable=true for
# exactly this); (2) no assets stage step.
#
# Pipeline: cargo-ndk builds liblanhua_android.so for both
# ABIs -> aapt2 links the manifest against android.jar -> the
# .so files are added under lib/<abi>/ stored (uncompressed,
# page-aligned via zipalign -p) -> apksigner signs with a
# DEBUG keystore. Debug signing is for the leg-4
# sideload/emulator proof only.
#
# Run from the torogao workspace root, through a login shell
# (bash -lc) so the tree-pinned toolchain resolves.
set -euo pipefail

SDK="${ANDROID_SDK_ROOT:-/opt/android-sdk}"
PKG="crates/lanhua-android/packaging"
OUT="$PKG/out"
KEYSTORE="$PKG/debug.keystore"

BT="$(ls -d "$SDK"/build-tools/*/ | sort -V | tail -1)"
JAR="$(ls -d "$SDK"/platforms/*/ | sort -V | tail -1)android.jar"
echo "build-tools: $BT"
echo "platform jar: $JAR"

# NDK 28 resolution (the coin pipeline's pin).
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

echo "== cargo-ndk build (arm64-v8a + x86_64, release) =="
cargo ndk -t arm64-v8a -t x86_64 build --release -p lanhua-android

mkdir -p "$OUT/lib/arm64-v8a" "$OUT/lib/x86_64"
cp target/aarch64-linux-android/release/liblanhua_android.so "$OUT/lib/arm64-v8a/"
cp target/x86_64-linux-android/release/liblanhua_android.so "$OUT/lib/x86_64/"

for abi in arm64-v8a x86_64; do
    case $abi in
        arm64-v8a) TRIPLE=aarch64-linux-android ;;
        x86_64)    TRIPLE=x86_64-linux-android ;;
    esac
    CXXLIB="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/$TRIPLE/libc++_shared.so"
    if [ -f "$CXXLIB" ] && grep -q 'libc++_shared' "$OUT/lib/$abi/liblanhua_android.so"; then
        cp "$CXXLIB" "$OUT/lib/$abi/"
        echo "bundled libc++_shared.so for $abi (linked by the shell)"
    fi
done

echo "== aapt2 link (manifest) =="
"$BT/aapt2" link \
    -I "$JAR" \
    --manifest "$PKG/AndroidManifest.xml" \
    --auto-add-overlay \
    -o "$OUT/unsigned.apk"

echo "== add native libs (stored) + align =="
(cd "$OUT" && zip -q -0 unsigned.apk lib/arm64-v8a/liblanhua_android.so lib/x86_64/liblanhua_android.so)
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
    --out "$OUT/lanhua-verify-debug.apk" "$OUT/aligned.apk"

echo "== verify =="
"$BT/apksigner" verify --print-certs "$OUT/lanhua-verify-debug.apk"
"$BT/aapt2" dump badging "$OUT/lanhua-verify-debug.apk" | head -5
ls -l "$OUT/lanhua-verify-debug.apk"
sha256sum "$OUT/lanhua-verify-debug.apk"
echo "APK-DONE"
