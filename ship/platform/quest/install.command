#!/bin/bash
# Finder entry point for a verified Quest kit. No repository or JDK needed.
set -euo pipefail
root=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
kit=$root
viewer=false
if [[ -s "$root/h2quest.apk" && -s "$root/h2quest.apk.sha256" ]]; then
    viewer=true
    cd "$root"
    [[ "$(shasum -a 256 h2quest.apk)" == "$(cat h2quest.apk.sha256)" ]] || {
        echo "Viewer checksum mismatch. Copy a fresh kit from the build Mac." >&2
        exit 1
    }
elif [[ ! -f "$kit/h2quest-game.apk" && -d "$root/app/build/native" ]]; then
    kit=$root/app/build/native
fi
if [[ "$viewer" = false && ( ! -s "$kit/h2quest-game.apk" || ! -s "$kit/h2quest-game.apk.sha256" || ! -d "$kit/pack" ) ]]; then
    echo "Incomplete Quest kit. Keep the APK, checksum and pack folder together." >&2
    exit 1
fi

source "$root/setup.sh"
quest_setup adb
echo "Connect one Quest by USB and allow USB debugging in the headset."
if [[ -z "${ANDROID_SERIAL:-}" ]]; then
    ANDROID_SERIAL=$(adb -d get-serialno) || {
        echo "Could not select a USB headset. Check the cable and USB debugging prompt, then retry." >&2
        exit 1
    }
fi
if [[ -z "$ANDROID_SERIAL" || "$ANDROID_SERIAL" == unknown ]]; then
    echo "No authorized Quest found. Allow USB debugging and retry." >&2
    exit 1
fi
export ANDROID_SERIAL
if [[ "$viewer" = true ]]; then
    [[ "$(adb shell getprop ro.product.model)" = *Quest* ]] || { echo "Select a Quest headset." >&2; exit 1; }
    adb install -r "$kit/h2quest.apk"
    exec adb shell am start -W -n com.h2recomp.quest/android.app.NativeActivity
fi
sh "$root/push-game.sh" --install "$kit/pack"
echo "Launching H2 Standalone on the headset."
adb shell am start -W -n com.h2recomp.quest.game/android.app.NativeActivity
exec "$root/quest-tools.sh" check-launch --after-install
