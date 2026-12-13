"""Read the same small standalone launch report as Studio's USB check."""

import argparse
import os
import re
import subprocess
import sys

# One snapshot, even if the cable is moved. Keep the full log, device ID,
# game data and filenames out of the diagnostic output.
QUERY = r"""
case "$(getprop ro.product.model)" in
    *Quest*) ;;
    *) echo other-device; exit 0 ;;
esac
pkg=com.h2recomp.quest.game
files=/sdcard/Android/data/$pkg/files
pm path "$pkg" | grep -q '^package:' || { echo no-app; exit 0; }
[ -s "$files/libh2game.so.stamp" ] && [ -s "$files/disc/default.xbe" ] &&
    [ -s "$files/disc/maps/mainmenu.map" ] || { echo no-data; exit 0; }
echo "since=$(date +%s)"
echo "pid=$(pidof -s "$pkg")"
if [ -f "$files/quest-launch.txt" ]; then
    head -c 48 "$files/quest-launch.txt"
fi
"""


def snapshot(adb):
    result = subprocess.run([*adb, "shell", QUERY], capture_output=True, text=True, timeout=10)
    if result.returncode:
        if "unauthorized" in result.stderr:
            raise SystemExit("Allow USB debugging in the headset, then check again.")
        raise SystemExit("Cannot read Quest status. Connect one authorised USB headset and wake it.")
    text = result.stdout.replace("\r\n", "\n").strip()
    if text == "other-device":
        raise SystemExit("The selected USB device is not a Quest.")
    if text == "no-app":
        raise SystemExit("H2 Standalone is missing. Install the standalone kit on this Quest.")
    if text == "no-data":
        raise SystemExit("Game files are incomplete. Close the app and rerun the installer or just quest-data.")
    parsed = re.fullmatch(r"since=([0-9]{1,12})\npid=([1-9][0-9]{0,9})?(?:\n(starting|failed|frame) ([0-9]{1,20}))?", text)
    if not parsed:
        raise SystemExit("Could not verify the Quest launch report. Reopen H2 Standalone and check again.")
    return parsed.groups()


def check(after_install):
    # Only the installer waits. It pins ANDROID_SERIAL and push-game.sh moves
    # the old report aside before publishing the new pack's stamp.
    selected = bool(os.environ.get("ANDROID_SERIAL"))
    if after_install and not selected:
        raise SystemExit("No headset selected for launch verification.")
    adb = ["adb"] if selected else ["adb", "-d"]
    since, pid, state, ms = snapshot(adb)
    print("Found H2 Standalone, its install stamp and menu files.")
    if after_install and pid and state in (None, "starting"):
        print("Put on the headset. Waiting up to 45 seconds for a game frame…", flush=True)
        # Logcat is only a wakeup. Read back the actual marker even on
        # unsupported filters, timeout or early exit. Never clear the log.
        try:
            subprocess.run([*adb, "logcat", "--pid=" + pid, "-T", since + ".000",
                            "-v", "raw", "-m", "1", "-e",
                            "^First local game frame presented$|^standalone: |^render thread done:",
                            "h2quest:I", "*:S"], timeout=45, stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL)
        except subprocess.TimeoutExpired:
            pass
        _, current, state, ms = snapshot(adb)
        if current and current != pid:
            raise SystemExit("H2 Standalone restarted during launch. Check again with the headset awake.")
        pid = current
    print("App is running." if pid else "App is closed.")
    if state == "failed":
        raise SystemExit("The game reported a startup or runtime error. Check the headset error card or just quest-debug.")
    if state == "frame":
        print(f"Last launch reached a game frame in {int(ms) / 1000:.2f} s.")
        if not after_install or pid:
            return
    elif state == "starting":
        print("The game started but has not recorded a frame.")
    else:
        print("No game frame recorded.")
    raise SystemExit("Launch unconfirmed. Open H2 Standalone and use check.command or make quest-check. No reinstall needed for this check.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--after-install", action="store_true")
    try:
        check(parser.parse_args().after_install)
    except (OSError, subprocess.TimeoutExpired):
        print("Could not read the headset. Check ADB and the USB connection.", file=sys.stderr)
        sys.exit(1)
