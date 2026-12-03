#!/bin/zsh
# The Java-free build: CMake + ninja compile the native side, aapt2 and
# apksigner package it. No Gradle, no JVM - the only Java-adjacent thing
# is the debug keystore, which ~/.android/debug.keystore already holds
# on a machine that has ever built an Android app (keytool generates one
# in a pinch, once).
#
#   platform/quest/build.sh          -> app/build/manual/h2quest.apk
#   adb install -r platform/quest/app/build/manual/h2quest.apk
set -e

SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
NDK="$SDK/ndk/27.0.12077973"
BT="$SDK/build-tools/34.0.0"
PLATFORM="$SDK/platforms/android-34/android.jar"
KEYSTORE="${HOME}/.android/debug.keystore"

ROOT="$(cd "$(dirname "$0")" && pwd)"
OUT="$ROOT/app/build/manual"
BUILD="$OUT/cmake"

TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/darwin-x86_64"
CMAKE="$SDK/cmake/3.22.1/bin/cmake"
NINJA="$SDK/cmake/3.22.1/bin/ninja"

rm -rf "$OUT"
mkdir -p "$OUT"

echo "== native (cmake + ninja, no jvm)"
"$CMAKE" -S "$ROOT/app/src/main/cpp" -B "$BUILD" \
  -DCMAKE_SYSTEM_NAME=Android \
  -DCMAKE_ANDROID_NDK="$NDK" \
  -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
  -DCMAKE_MAKE_PROGRAM="$NINJA" \
  -DANDROID_ABI=arm64-v8a \
  -DANDROID_PLATFORM=android-32 \
  -GNinja -DH2QUEST_PORT=8771
"$CMAKE" --build "$BUILD" --target h2quest openxr_loader

echo "== package (aapt2 + zip + apksigner, no jvm)"
# aapt2 wants the package attribute the AGP build injects from its
# namespace; the source manifest stays AGP-shaped and the copy takes it.
sed 's|<manifest |<manifest package="com.h2recomp.quest" |' \
  "$ROOT/app/src/main/AndroidManifest.xml" > "$OUT/AndroidManifest.xml"
"$BT/aapt2" compile --dir "$ROOT/app/src/main/res" -o "$OUT/res.zip"
"$BT/aapt2" link -o "$OUT/h2quest.unsigned.apk" \
  -I "$PLATFORM" \
  --manifest "$OUT/AndroidManifest.xml" \
  --min-sdk-version 32 --target-sdk-version 34 \
  "$OUT/res.zip"

mkdir -p "$OUT/stage/lib/arm64-v8a"
cp "$BUILD/libh2quest.so" "$BUILD/openxr/src/loader/libopenxr_loader.so" \
   "$OUT/stage/lib/arm64-v8a/"
(cd "$OUT/stage" && zip -q -r "$OUT/h2quest.unsigned.apk" lib)

"$BT/zipalign" -f 4 "$OUT/h2quest.unsigned.apk" "$OUT/h2quest.aligned.apk"
"$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass pass:android \
  --out "$OUT/h2quest.apk" "$OUT/h2quest.aligned.apk"

echo "== done: $OUT/h2quest.apk"
