#!/bin/sh
# Write only to the app's reserved, unpublished Incoming directory.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
case "$1" in
  ios) incoming=Documents/Games/Incoming ;;
  tvos) incoming=Library/Caches/Games/Incoming ;;
  *) exit 2 ;;
esac
device=$2
bundle=$3
iso=$4
mappack=$5
halo1=${6:-}
halo3=${7:-}
customdata=${8:-}
custom=${9:-}
# Refuse unrelated files before touching a device. The app also checks the
# directory tree, menu and XBE stamp. Offsets match crates/formats/xiso.
found=0
for offset in 0 $((0x18300000)) $((0x0FD90000)) $((0x02080000)); do
  magic=$(dd if="$iso" bs=4096 skip=$(((offset + 32 * 2048) / 4096)) count=1 2>/dev/null | head -c 20)
  if [ "$magic" = "MICROSOFT*XBOX*MEDIA" ]; then
    found=1
    break
  fi
done
if [ "$found" != 1 ]; then
  echo "Expected a Halo 2 disc image with an XDVDFS volume descriptor." >&2
  exit 1
fi
stage=$(mktemp -d "${TMPDIR:?}/h2-data.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/Incoming"
printf 'pending\n' >"$stage/Incoming/ready"
if [ -n "$mappack$halo1$halo3$custom" ]; then
  "$here/pack-maps.sh" "$iso" "$mappack" "$stage/Incoming/h2data" "$halo1" "$halo3" "$customdata" "$custom"
fi
send() {
  xcrun devicectl device copy to --device "$device" --domain-type appDataContainer \
    --domain-identifier "$bundle" --source "$1" --destination "$2" --remove-existing-content "$3"
}
# Clear any abandoned transfer (including its marker), never the live game.
send "$stage/Incoming" "$incoming" true
send "$iso" "$incoming/halo2.iso" false
stat -f '%z' "$iso" >"$stage/ready"
send "$stage/ready" "$incoming/ready" false
echo "Staged $incoming. Reopen the external build to validate and load the game."
