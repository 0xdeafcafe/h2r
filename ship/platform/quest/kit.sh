#!/usr/bin/env bash
# Package a known build for a second Mac. Never include signing keys, object
# files or a second copy of the generated native game library.
set -euo pipefail
root=$(cd "$(dirname "$0")" && pwd)
if [ "${1:-}" = --viewer ]; then
  src=${2:-"$root/app/build/manual"}
  out=${3:-"$root/app/build"}
  mkdir -p "$out"
  umask 077
  kit=$(mktemp -d "$out/Quest-Viewer.XXXXXXXX")
  cp "$root"/{install.command,setup.sh} "$src/h2quest.apk" "$kit/"
  cd "$kit"
  sdk=${ANDROID_HOME:-"$HOME/Library/Android/sdk"}
  "$sdk/build-tools/34.0.0/apksigner" verify h2quest.apk
  "$sdk/build-tools/34.0.0/aapt2" dump badging h2quest.apk | grep "^package: name='com.h2recomp.quest'" >/dev/null
  if unzip -Z1 h2quest.apk | grep -Ei '\.(dex|class|jar)$' >/dev/null; then
    echo "Unexpected Android bytecode in native viewer" >&2
    exit 1
  fi
  shasum -a 256 h2quest.apk > h2quest.apk.sha256
  echo "Copy the whole viewer folder to the other Mac and open install.command:"
  echo "$kit"
  exit 0
fi
src=${1:-"$root/app/build/native"}
out=${2:-"$root/app/build"}
mkdir -p "$out"
umask 077
kit=$(mktemp -d "$out/Quest-Standalone.XXXXXXXX")
mkdir "$kit/pack" "$kit/test"
cp "$root"/{install.command,check.command,check_launch.py,setup.sh,push-game.sh,verify_transfer.py} "$kit/"
cp "$root/test/verify_native.py" "$kit/test/"
cp "$src/h2quest-game.apk" "$kit/"
cp "$src/pack/libh2game.so.stamp" "$kit/pack/"
for data in disc bootcache; do
  cp -cR "$src/pack/$data" "$kit/pack/" 2>/dev/null || cp -R "$src/pack/$data/." "$kit/pack/$data"
done
python3 "$kit/test/verify_native.py" "$kit/h2quest-game.apk" --pack "$kit/pack" --write-sidecar
echo "Copy this whole private folder to your other Mac and open install.command:"
echo "$kit"
