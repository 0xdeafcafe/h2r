#!/bin/sh
# Install the disc and its launch data after installing h2quest-game.apk.
# Set ANDROID_SERIAL if adb sees more than one device.
set -eu
if [ "$#" -gt 1 ]; then
    echo "usage: push-game.sh [pack-directory]" >&2
    exit 2
fi
root=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
pack=${1:-"$root/app/build/native/pack"}
package=com.h2recomp.quest.game
files=/sdcard/Android/data/$package/files
stamp=libh2game.so.stamp

if [ ! -s "$pack/disc/default.xbe" ] || [ ! -s "$pack/disc/maps/mainmenu.map" ] ||
   [ ! -d "$pack/bootcache" ] || [ ! -s "$pack/$stamp" ] ||
   ! grep -q ' target aarch64-linux-android32$' "$pack/$stamp"; then
    echo "Incomplete Quest pack in $pack. Build the native APK and pack from the same disc." >&2
    exit 1
fi
if command -v adb >/dev/null 2>&1; then
    adb=adb
else
    adb=${ANDROID_HOME:-"$HOME/Library/Android/sdk"}/platform-tools/adb
fi
if ! "$adb" shell pm path "$package" | grep -q '^package:'; then
    echo "Connect one authorized headset and install h2quest-game.apk first." >&2
    exit 1
fi
# The first-launch card can stay open during a first or interrupted push.
# A running guest always has a stamp and might be reading the mounted disc.
if "$adb" shell pidof "$package" >/dev/null && "$adb" shell test -f "$files/$stamp"; then
    echo "Close the standalone Quest game before updating its disc." >&2
    exit 1
fi

# A partial update must not boot. Move the previous stamp out of the
# launch path and publish the new one only after both transfers succeed.
# Only ever touch the installed disc, the seed cache and the stamp. The
# player's saves live in h2data and the writable cache in h2boot-cache.
"$adb" shell "mkdir -p $files && if [ -f $files/$stamp ]; then mv -f $files/$stamp $files/$stamp.pending; fi"
"$adb" push --sync "$pack/disc" "$pack/bootcache" "$files/"
"$adb" push "$pack/$stamp" "$files/$stamp.pending"
"$adb" shell mv -f "$files/$stamp.pending" "$files/$stamp"
echo "Quest game files installed in $files"
