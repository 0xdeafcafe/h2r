#!/bin/sh
# Copy the disc and launch data. --install also installs the matching APK.
# Set ANDROID_SERIAL if adb sees more than one device.
set -eu
install=no
if [ "${1:-}" = --install ]; then
    install=yes
    shift
fi
if [ "$#" -gt 1 ]; then
    echo "usage: push-game.sh [--install] [pack-directory]" >&2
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
# Pin every call to one headset, even if another device is plugged in
# between the APK install and the disc transfer.
if [ -z "${ANDROID_SERIAL:-}" ]; then
    ANDROID_SERIAL=$("$adb" -d get-serialno)
    [ -n "$ANDROID_SERIAL" ] && [ "$ANDROID_SERIAL" != unknown ] || exit 1
    export ANDROID_SERIAL
fi
case "$("$adb" shell getprop ro.product.model)" in
    *Quest*) ;;
    *) echo "Select one authorised Quest headset for installation." >&2; exit 1 ;;
esac
if [ "$install" = yes ]; then
    if "$adb" shell pidof "$package" >/dev/null; then
        echo "Close H2 Standalone before installing an update." >&2
        exit 1
    fi
    apk="$(dirname "$pack")/h2quest-game.apk"
    [ -s "$apk" ] || { echo "Missing standalone APK at $apk" >&2; exit 1; }
    # A portable kit carries the builder's checksum. Never ignore a broken
    # receipt or fall back to another install path after a failed check.
    if [ -e "$apk.sha256" ] || [ -L "$apk.sha256" ]; then
        python3 "$root/test/verify_native.py" "$apk" --pack "$pack" --check-sidecar
    else
        python3 "$root/test/verify_native.py" "$apk" --pack "$pack"
    fi
    "$adb" install -r "$apk"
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
# Keep the last launch report separate from the new installation. The
# player's saves live in h2data and the writable cache in h2boot-cache.
"$adb" shell "mkdir -p $files && if [ -f $files/$stamp ]; then mv -f $files/$stamp $files/$stamp.pending; fi"
"$adb" push --sync "$pack/disc" "$pack/bootcache" "$files/"
python3 "$root/verify_transfer.py" "$adb" "$files" "$pack"
"$adb" push "$pack/$stamp" "$files/$stamp.pending"
"$adb" shell "if [ -f $files/quest-launch.txt ]; then mv -f $files/quest-launch.txt $files/quest-launch.previous || exit 1; fi; mv -f $files/$stamp.pending $files/$stamp"
echo "Quest game files installed in $files"
