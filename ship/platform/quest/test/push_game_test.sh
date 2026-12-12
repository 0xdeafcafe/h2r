#!/bin/sh
# Host-only check of push-game.sh with a recording adb.
set -eu
push=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)/push-game.sh
scratch=$(mktemp -d "${TMPDIR:?}/quest-push.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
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
    "shell pm") [ "${FAIL:-}" != missing ] && echo package:/data/app/base.apk ;;
    "shell pidof") [ "${FAIL:-}" = running ] || [ "${FAIL:-}" = first ] ;;
    "shell test") [ "${FAIL:-}" = running ] ;;
    "shell mkdir"*) exit 0 ;;
    "push --sync") [ "$#" = 5 ] && [ -d "$3" ] && [ -d "$4" ] && [ "${FAIL:-}" != transfer ] ;;
    "push "*) [ "$#" = 3 ] && [ -f "$2" ] && [ "${FAIL:-}" != stamp ] ;;
    "shell mv") exit 0 ;;
    *) exit 1 ;;
esac
ADB
chmod +x "$scratch/adb"
for fail in missing running transfer stamp; do
    : > "$ADB_LOG"
    if FAIL=$fail "$push" "$pack" > /dev/null 2>&1; then
        echo "Unexpected success for $fail" >&2
        exit 1
    fi
    if grep -q '^shell mv ' "$ADB_LOG"; then exit 1; fi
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
[ "$(tail -1 "$ADB_LOG")" = "shell mv -f $files/$stamp.pending $files/$stamp" ]
[ "$(grep -c '^push ' "$ADB_LOG")" = 2 ]
: > "$ADB_LOG"
echo 'image target x86_64-unknown-linux-gnu' > "$pack/$stamp"
if "$push" "$pack" >/dev/null 2>&1; then exit 1; fi
[ ! -s "$ADB_LOG" ]
echo 'Quest disc deployment passed'
