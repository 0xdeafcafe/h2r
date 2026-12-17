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
        "$root/quest-tools.sh" verify-native "$apk" --pack "$pack" --check-sidecar
    else
        "$root/quest-tools.sh" verify-native "$apk" --pack "$pack"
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

# Keep the stamp out of the launch path while updating the disc. Stage
# the entire generated bootcache independently: adb --sync overlays folders,
# so a smaller selection would otherwise inherit old imported levels.
incoming=.h2-pack-$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
stage=$files/$incoming
"$adb" shell "mkdir -p $files && mkdir $stage && if [ -f $files/$stamp ]; then mv -f $files/$stamp $files/$stamp.pending; fi"
trap '"$adb" shell "rm -rf $stage" || true' EXIT
"$root/quest-tools.sh" verify-transfer "$adb" "$files" "$pack" "$incoming" prepare
"$adb" push --sync "$pack/disc" "$files/"
"$adb" push "$pack/bootcache" "$stage/"
"$root/quest-tools.sh" verify-transfer "$adb" "$files" "$pack" "$incoming"
"$adb" push "$pack/$stamp" "$files/$stamp.pending"
# The app is neither the owner of the copied files nor in their ext_data_rw
# group, and reads them from the real filesystem. Every directory the USB
# shell makes under Android/data is drwxrws--- there, which the app cannot
# enter, so open both trees to it before the stamp lets it launch.
"$adb" shell "chmod -R a+rX $files/disc $stage/bootcache && chmod a+r $files/$stamp.pending"
# The old cache stays intact until verification succeeds. Restore it on a
# failed publish. Never move files/h2data (player saves) or h2boot-cache.
# A lost connection during publication leaves the backup on the device.
trap - EXIT
"$adb" shell "set -e; cd $files
if [ -f quest-launch.txt ]; then mv -f quest-launch.txt quest-launch.previous; fi
if [ -d bootcache ]; then mv bootcache $incoming/previous; fi
if mv $incoming/bootcache bootcache; then
  if mv -f $stamp.pending $stamp; then
    rm -rf $incoming
    exit 0
  fi
  mv bootcache $incoming/bootcache
fi
if [ -d $incoming/previous ]; then mv $incoming/previous bootcache; fi
exit 1"
echo "Quest game files installed in $files"
