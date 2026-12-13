#!/usr/bin/env bash
# Package a known build for a second Mac. Never include signing keys, object
# files or a second copy of the generated native game library.
set -euo pipefail
root=$(cd "$(dirname "$0")" && pwd)
src=${1:-"$root/app/build/native"}
out=${2:-"$root/app/build"}
mkdir -p "$out"
umask 077
kit=$(mktemp -d "$out/Quest-Standalone.XXXXXXXX")
mkdir "$kit/pack" "$kit/test"
cp "$root"/{install.command,setup.sh,push-game.sh,verify_transfer.py} "$kit/"
cp "$root/test/verify_native.py" "$kit/test/"
cp "$src/h2quest-game.apk" "$kit/"
cp "$src/pack/libh2game.so.stamp" "$kit/pack/"
for data in disc bootcache; do
  cp -cR "$src/pack/$data" "$kit/pack/" 2>/dev/null || cp -R "$src/pack/$data/." "$kit/pack/$data"
done
python3 "$kit/test/verify_native.py" "$kit/h2quest-game.apk" --pack "$kit/pack" --write-sidecar
echo "Copy this whole private folder to your other Mac and open install.command:"
echo "$kit"
