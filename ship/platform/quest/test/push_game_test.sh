#!/bin/sh
# Host-only check of push-game.sh with a recording adb.
set -eu
source_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
: "${TMPDIR:?}"
scratch=$(mktemp -d "${TMPDIR%/}/quest-push.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
push="$scratch/push-game.sh"
cp "$source_dir/push-game.sh" "$source_dir/verify_transfer.py" "$scratch/"
mkdir "$scratch/test"
echo 'import os, sys
assert sys.argv[1:] == [os.path.join(os.environ["APK_DIR"], "h2quest-game.apk"), "--pack", os.path.join(os.environ["APK_DIR"], "game pack")]
sys.exit(int(os.environ.get("FAIL") == "verify"))' > "$scratch/test/verify_native.py"
export APK_DIR="$scratch"
unset ANDROID_SERIAL
pack="$scratch/game pack"
mkdir -p "$pack/disc/maps" "$pack/bootcache"
echo image > "$pack/disc/default.xbe"
echo menu > "$pack/disc/maps/mainmenu.map"
echo 'image target aarch64-linux-android32' > "$pack/libh2game.so.stamp"
export PATH="$scratch:$PATH" ADB_LOG="$scratch/log"
cat > "$scratch/adb" <<'ADB'
#!/bin/sh
set -eu
echo "$*" >> "$ADB_LOG"
case "$1 $2" in
    "-d get-serialno") echo test-serial ;;
    "shell getprop") [ "$ANDROID_SERIAL" = test-serial ]; if [ "${FAIL:-}" = wrong ]; then echo Phone; else echo "Quest 3"; fi ;;
    "install -r") [ "$ANDROID_SERIAL" = test-serial ] && [ "${FAIL:-}" != install ] ;;
    "shell pm") [ "${FAIL:-}" != missing ] && echo package:/data/app/base.apk ;;
    "shell pidof") [ "${FAIL:-}" = running ] || [ "${FAIL:-}" = first ] ;;
    "shell test") [ "${FAIL:-}" = running ] ;;
    "shell mkdir"*) exit 0 ;;
    "shell cd "*)
        cd "$APK_DIR/game pack"
        [ "${FAIL:-}" != checksum ] || exit 1
        shasum -a 256 disc/default.xbe
        if [ "${FAIL:-}" = corrupted ] || { [ "${FAIL:-}" = repair ] && [ ! -f "$APK_DIR/retried" ]; }; then
            echo 'bad  disc/maps/mainmenu.map'
        else
            shasum -a 256 disc/maps/mainmenu.map
        fi ;;
    "push "*/disc/maps/mainmenu.map) touch "$APK_DIR/retried" ;;
    "push --sync") [ "$#" = 5 ] && [ -d "$3" ] && [ -d "$4" ] && [ "${FAIL:-}" != transfer ] ;;
    "push "*) [ "$#" = 3 ] && [ -f "$2" ] && [ "${FAIL:-}" != stamp ] ;;
    "shell if "*) exit 0 ;;
    *) exit 1 ;;
esac
ADB
chmod +x "$scratch/adb"
echo apk > "$scratch/h2quest-game.apk"
for fail in wrong running verify install; do
    : > "$ADB_LOG"
    if FAIL=$fail "$push" --install "$pack" >/dev/null 2>&1; then exit 1; fi
    if grep -q '^push ' "$ADB_LOG"; then exit 1; fi
    if [ "$fail" != install ] && grep -q '^install ' "$ADB_LOG"; then exit 1; fi
done
: > "$ADB_LOG"
"$push" --install "$pack" >/dev/null
grep -Fqx "install -r $scratch/h2quest-game.apk" "$ADB_LOG"
grep -Fqx "push --sync $pack/disc $pack/bootcache /sdcard/Android/data/com.h2recomp.quest.game/files/" "$ADB_LOG"
FAIL=repair "$push" "$pack" > /dev/null
grep -Fqx "push $pack/disc/maps/mainmenu.map /sdcard/Android/data/com.h2recomp.quest.game/files/disc/maps/mainmenu.map" "$ADB_LOG"
for fail in missing running transfer stamp checksum corrupted; do
    : > "$ADB_LOG"
    if FAIL=$fail "$push" "$pack" > /dev/null 2>&1; then
        echo "Unexpected success for $fail" >&2
        exit 1
    fi
    if grep -q '^shell if ' "$ADB_LOG"; then exit 1; fi
    case "$fail" in
        missing|running) if grep -q '^push ' "$ADB_LOG"; then exit 1; fi ;;
    esac
done
: > "$ADB_LOG"
FAIL=first "$push" "$pack" >/dev/null
files=/sdcard/Android/data/com.h2recomp.quest.game/files
stamp=libh2game.so.stamp
grep -Fqx "push --sync $pack/disc $pack/bootcache $files/" "$ADB_LOG"
grep -Fqx "push $pack/$stamp $files/$stamp.pending" "$ADB_LOG"
tail -1 "$ADB_LOG" | grep -Fq "mv -f $files/quest-launch.txt $files/quest-launch.previous"
tail -1 "$ADB_LOG" | grep -Fq "mv -f $files/$stamp.pending $files/$stamp"
[ "$(grep -c '^push ' "$ADB_LOG")" = 2 ]
: > "$ADB_LOG"
echo 'image target x86_64-unknown-linux-gnu' > "$pack/$stamp"
if "$push" "$pack" >/dev/null 2>&1; then exit 1; fi
[ ! -s "$ADB_LOG" ]
echo 'Quest disc deployment passed'
