#!/bin/sh
# Host-only check of push-game.sh with a recording adb.
set -eu
source_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
: "${TMPDIR:?}"
scratch=$(mktemp -d "${TMPDIR%/}/quest-push.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
push="$scratch/push-game.sh"
cp "$source_dir/push-game.sh" "$source_dir/quest-tools.sh" "$scratch/"
# The real transfer verifier; verify-native is a stub that checks its arguments.
(cd "$source_dir/../devtools" && go build -o "$scratch/h2quest-tools-real" ./cmd/h2quest-tools)
cat > "$scratch/h2quest-tools" <<'TOOLS'
#!/bin/sh
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
case "$1" in
    verify-native)
        shift
        [ "$*" = "$APK_DIR/h2quest-game.apk --pack $APK_DIR/game pack" ] || exit 99
        [ "${FAIL:-}" != verify ] ;;
    *) exec "$here/h2quest-tools-real" "$@" ;;
esac
TOOLS
chmod +x "$scratch/h2quest-tools"
export APK_DIR="$scratch"
unset ANDROID_SERIAL
pack="$scratch/game pack"
mkdir -p "$pack/disc/maps" "$pack/bootcache" "$pack/disc/fonts/Owner's type; 1"
echo image > "$pack/disc/default.xbe"
echo menu > "$pack/disc/maps/mainmenu.map"
echo 'image target aarch64-linux-android32' > "$pack/libh2game.so.stamp"
export PATH="$scratch:$PATH" ADB_LOG="$scratch/log"
files=/sdcard/Android/data/com.h2recomp.quest.game/files
stamp=libh2game.so.stamp
export MOCK_FILES="$scratch/remote" DEVICE_PATH="$files"
mkdir -p "$MOCK_FILES/bootcache/h2data" "$MOCK_FILES/h2data" "$MOCK_FILES/h2boot-cache"
echo old > "$MOCK_FILES/bootcache/h2data/stale"
echo save > "$MOCK_FILES/h2data/player"
echo cache > "$MOCK_FILES/h2boot-cache/private"
mkdir -p "$pack/bootcache/h2data/game-variants"
echo content > "$pack/bootcache/h2data/game-variants/Halo 1 Team Race.h2variant"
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
    "shell mkdir"*|"shell rm"*|"shell set"*|"shell cd "*|"shell chmod"*)
        case "${FAIL:-}:$2" in
            checksum:*"find disc"*|mkdir:*"mkdir -p disc"*) exit 1 ;;
        esac
        # Run the actual remote directory switch and rollback on a fixture.
        command=$(printf '%s' "$2" | sed "s|$DEVICE_PATH|$MOCK_FILES|g")
        if [ "${FAIL:-}" = publish ] && [ "${2%% *}" = set ]; then
            command=$(printf '%s' "$command" | sed 's/if mv -f libh2game.so.stamp.pending/if false/')
        fi
        sh -c "$command" ;;
    "push --sync")
        [ "$#" = 4 ] && [ "$4" = "$DEVICE_PATH/" ] || exit 1
        [ "${FAIL:-}" != transfer ] || exit 1
        [ -d "$MOCK_FILES/disc/maps" ] && [ -d "$MOCK_FILES/disc/fonts/Owner's type; 1" ] ||
            { echo "remote secure_mkdirs failed: Operation not permitted" >&2; exit 1; }
        cp -R "$3/." "$MOCK_FILES/disc/"
        # Like the Quest, a directory the USB shell copied to is drwxrws---:
        # the app is neither the owner nor in its group.
        chmod 770 "$MOCK_FILES/disc/maps"
        case "${FAIL:-}" in
            corrupted|repair) echo bad > "$MOCK_FILES/disc/maps/mainmenu.map" ;;
        esac ;;
    "push "*)
        [ "${3#"$DEVICE_PATH"/}" != "$3" ] || exit 1
        to=$MOCK_FILES/${3#"$DEVICE_PATH"/}
        case "$2" in
            */bootcache)
                [ -d "${to}bootcache" ] || exit 1
                if [ -d "$2/h2data" ]; then [ -d "${to}bootcache/h2data/game-variants" ] || exit 1; fi
                cp -R "$2/." "${to}bootcache/"
                if [ -d "${to}bootcache/h2data" ]; then chmod 770 "${to}bootcache/h2data"; fi
                if [ "${FAIL:-}" = extra ]; then echo bad > "${to}bootcache/unexpected"; fi ;;
            */disc/maps/mainmenu.map) if [ "${FAIL:-}" != corrupted ]; then cp "$2" "$to"; fi ;;
            */libh2game.so.stamp) [ "${FAIL:-}" != stamp ] && cp "$2" "$to" ;;
            *) exit 1 ;;
        esac ;;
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
grep -Fqx "push --sync $pack/disc $files/" "$ADB_LOG"
[ ! -e "$MOCK_FILES/bootcache/h2data/stale" ]
[ -s "$MOCK_FILES/bootcache/h2data/game-variants/Halo 1 Team Race.h2variant" ]
# The app can enter every pushed directory and read the stamp: the push
# opened them before the stamp was published.
opened=$(grep -Fn -- "shell chmod -R a+rX $files/disc $files/.h2-pack-" "$ADB_LOG" | head -n 1 | cut -d: -f1)
published=$(grep -Fn -- "shell set -e; cd $files" "$ADB_LOG" | head -n 1 | cut -d: -f1)
[ -n "$opened" ] && [ -n "$published" ] && [ "$opened" -lt "$published" ]
grep -Fq -- "&& chmod a+r $files/$stamp.pending" "$ADB_LOG"
[ -z "$(find "$MOCK_FILES/disc" "$MOCK_FILES/bootcache" -type d ! -perm -o=rx)" ]
mv "$pack/bootcache/h2data" "$scratch/previous"
FAIL=repair "$push" "$pack" > /dev/null
grep -Fqx "push $pack/disc/maps/mainmenu.map /sdcard/Android/data/com.h2recomp.quest.game/files/disc/maps/mainmenu.map" "$ADB_LOG"
[ ! -e "$MOCK_FILES/bootcache/h2data" ]
echo retained > "$MOCK_FILES/bootcache/retained"
for fail in missing running mkdir transfer stamp checksum corrupted extra publish; do
    : > "$ADB_LOG"
    if FAIL=$fail "$push" "$pack" > /dev/null 2>&1; then
        echo "Unexpected success for $fail" >&2
        exit 1
    fi
    [ -s "$MOCK_FILES/bootcache/retained" ]
    case "$fail" in
        missing|running|mkdir) if grep -q '^push ' "$ADB_LOG"; then exit 1; fi ;;
    esac
done
: > "$ADB_LOG"
FAIL=first "$push" "$pack" >/dev/null
grep -Fqx "push --sync $pack/disc $files/" "$ADB_LOG"
grep -Fq "push $pack/bootcache $files/.h2-pack-" "$ADB_LOG"
grep -Fqx "push $pack/$stamp $files/$stamp.pending" "$ADB_LOG"
cmp "$pack/$stamp" "$MOCK_FILES/$stamp"
[ "$(cat "$MOCK_FILES/h2data/player")" = save ]
[ "$(cat "$MOCK_FILES/h2boot-cache/private")" = cache ]
[ ! -e "$MOCK_FILES/bootcache/retained" ]
[ "$(grep -c '^push ' "$ADB_LOG")" = 3 ]
: > "$ADB_LOG"
echo 'image target x86_64-unknown-linux-gnu' > "$pack/$stamp"
if "$push" "$pack" >/dev/null 2>&1; then exit 1; fi
[ ! -s "$ADB_LOG" ]
echo 'Quest disc deployment passed'
