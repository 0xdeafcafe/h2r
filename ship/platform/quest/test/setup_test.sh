#!/usr/bin/env bash
# Offline test of the first-run paths. No real brew, sdkmanager or headset.
set -euo pipefail
cd "$(dirname "$0")/.."
. ./setup.sh
work=$(mktemp -d "${TMPDIR:?}/quest-setup.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
export HOME="$work/home" ANDROID_HOME="$work/android sdk" JAVA_HOME="$work/jdk" LOG="$work/log"
unset H2_ANDROID_NDK
mkdir -p "$work/bin" "$JAVA_HOME/bin" "$HOME"
cat > "$work/bin/brew" <<'BREW'
#!/bin/bash
set -eu
echo "brew $*" >> "$LOG"
case "$*" in
  "install --cask android-platform-tools") cp /usr/bin/true "$HOME/bin/adb" ;;
  *) exit 99 ;;
esac
BREW
mkdir "$HOME/bin"
echo '#!/bin/sh
echo "openjdk version \"21.0.1\"" >&2' >"$JAVA_HOME/bin/java"
# shellcheck disable=SC2016 # Expanded by the fake keytool.
echo '#!/bin/sh
echo keytool >> "$LOG"
echo key > "$HOME/.android/debug.keystore"' >"$JAVA_HOME/bin/keytool"
chmod +x "$work/bin/brew" "$JAVA_HOME/bin/"*
export PATH="$HOME/bin:$work/bin:/usr/bin:/bin"
# Test missing adb independently of an Android SDK or a JDK.
quest_adb
quest_adb
[ "$(cat "$LOG")" = "brew install --cask android-platform-tools" ]
mkdir -p "$ANDROID_HOME/cmdline-tools/latest/bin"
cat > "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" <<'MANAGER'
#!/bin/bash
set -eu
[ "$1" = "--sdk_root=$ANDROID_HOME" ] && [ "$2" = --install ] || exit 9
echo "$*" >> "$LOG"
if [ "${DECLINE:-0}" = 1 ]; then exit 0; fi
cd "$ANDROID_HOME"
mkdir -p platforms/android-34 build-tools/34.0.0 cmake/3.22.1/bin \
  "$H2_ANDROID_NDK"/{build/cmake,toolchains/llvm/prebuilt/darwin-x86_64/bin}
echo jar > platforms/android-34/android.jar
touch "$H2_ANDROID_NDK/build/cmake/android.toolchain.cmake"
for f in build-tools/34.0.0/{zipalign,apksigner,aapt2} cmake/3.22.1/bin/{cmake,ninja} \
  "$H2_ANDROID_NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android32-clang"; do
  cp /usr/bin/true "$f"
done
MANAGER
chmod +x "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager"
if DECLINE=1 quest_setup viewer 2>"$work/why"; then exit 1; fi
grep -q 'license' "$work/why"
[ ! -f "$HOME/.android/debug.keystore" ]
quest_setup viewer
grep -q 'platforms;android-34 build-tools;34.0.0 cmake;3.22.1 ndk;27.0.12077973' "$LOG"
[ "$(grep -c keytool "$LOG")" = 1 ]
cp "$LOG" "$work/first"
quest_setup viewer
quest_setup adb
cmp "$LOG" "$work/first"
echo 'Quest setup passed'
