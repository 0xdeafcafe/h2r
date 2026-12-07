#!/bin/zsh
# CMake and Ninja build the native app. The Android SDK packages it and
# signs it with ~/.android/debug.keystore.
#
#   ship/platform/quest/build.sh          -> app/build/manual/h2quest.apk
#   adb install -r ship/platform/quest/app/build/manual/h2quest.apk
set -e -o pipefail

SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
NDK="$SDK/ndk/27.0.12077973"
BT="$SDK/build-tools/34.0.0"
PLATFORM="$SDK/platforms/android-34/android.jar"
KEYSTORE="${HOME}/.android/debug.keystore"

ROOT="$(cd "$(dirname "$0")" && pwd)"
OUT="$ROOT/app/build/manual"

CMAKE="$SDK/cmake/3.22.1/bin/cmake"
NINJA="$SDK/cmake/3.22.1/bin/ninja"

# Hold one lock across the native build and APK publication. Keep the lock
# file in place so queued invocations always lock the same inode.
mkdir -p "$OUT"
: >> "$OUT/.build.lock"
zmodload zsh/system
zsystem flock "$OUT/.build.lock"

configure=(
  -S "$ROOT/app/src/main/cpp"
  -DCMAKE_SYSTEM_NAME=Android
  -DCMAKE_ANDROID_NDK="$NDK"
  -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake"
  -DCMAKE_MAKE_PROGRAM="$NINJA"
  -DANDROID_ABI=arm64-v8a
  -DANDROID_PLATFORM=android-32
  -GNinja -DH2QUEST_PORT=8771
)
# CMake caches the compiler, toolchain and initial compiler flags.
key=$(printf '%s\0' "$CMAKE" "${configure[@]}" "${CFLAGS-}" "${CXXFLAGS-}" "${LDFLAGS-}" | shasum -a 256)
BUILD="$OUT/cmake-${key%% *}"

echo "== native (cmake + ninja)"
if [[ ! -f "$BUILD/build.ninja" ]]; then
  "$CMAKE" "${configure[@]}" -B "$BUILD"
fi
"$CMAKE" --build "$BUILD" --target h2quest openxr_loader

echo "== package (aapt2 + zip + apksigner)"
# Stage beside the final APK so the rename publishes a complete file.
PACKAGE=$(mktemp -d "$OUT/package.XXXXXXXX")
trap 'rm -rf -- "$PACKAGE"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

# aapt2 wants the package attribute the AGP build injects from its
# namespace; the source manifest stays AGP-shaped and the copy takes it.
sed 's|<manifest |<manifest package="com.h2recomp.quest" |' \
  "$ROOT/app/src/main/AndroidManifest.xml" > "$PACKAGE/AndroidManifest.xml"
"$BT/aapt2" compile --dir "$ROOT/app/src/main/res" -o "$PACKAGE/res.zip"
"$BT/aapt2" link -o "$PACKAGE/h2quest.unsigned.apk" \
  -I "$PLATFORM" \
  --manifest "$PACKAGE/AndroidManifest.xml" \
  --min-sdk-version 32 --target-sdk-version 34 \
  "$PACKAGE/res.zip"

mkdir -p "$PACKAGE/stage/lib/arm64-v8a"
cp "$BUILD/libh2quest.so" "$BUILD/openxr/src/loader/libopenxr_loader.so" \
   "$PACKAGE/stage/lib/arm64-v8a/"
(cd "$PACKAGE/stage" && zip -q -r "$PACKAGE/h2quest.unsigned.apk" lib)

"$BT/zipalign" -f 4 "$PACKAGE/h2quest.unsigned.apk" "$PACKAGE/h2quest.aligned.apk"
"$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass pass:android \
  --out "$PACKAGE/h2quest.apk" "$PACKAGE/h2quest.aligned.apk"
"$BT/apksigner" verify "$PACKAGE/h2quest.apk"
mv -f "$PACKAGE/h2quest.apk" "$OUT/h2quest.apk"
# apksigner writes the v4 signature beside the APK; `adb install` streams an
# incremental install against it, so it must be this build's, never an older one.
if [ -f "$PACKAGE/h2quest.apk.idsig" ]; then
	mv -f "$PACKAGE/h2quest.apk.idsig" "$OUT/h2quest.apk.idsig"
else
	rm -f "$OUT/h2quest.apk.idsig"
fi

echo "== done: $OUT/h2quest.apk"
