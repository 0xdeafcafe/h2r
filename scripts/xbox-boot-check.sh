#!/bin/sh
# Boots each map file written for the original Xbox in this build, with what
# this build adds switched off, as Studio's Preview as does
# (docs/apps/studio/xbox-export.md, "Tried on the original's loader"). A map
# passes when its player has a body after SWEEP_TICKS ticks of play. Run by
# the coordinator, one game at a time. Lanes do not run it.
#
#   H2_DISC=halo2.iso H2_IMAGE=<image dir> scripts/xbox-boot-check.sh MAP_FILE...
#
# A file's name is its map's: ascension.map stands in for the disc's own, and
# <name>_xbox.map, as Studio names an export, is <name>.
set -eu
: "${H2_DISC:?path to the Halo 2 disc}" "${H2_IMAGE:?prebuilt image directory}"
[ $# -gt 0 ] || { printf 'usage: %s MAP_FILE...\n' "$0" >&2; exit 2; }
h2bin=${H2_BIN:-h2}
ticks=${SWEEP_TICKS:-600}
work=$(mktemp -d "${TMPDIR:?}/xbox-boot.XXXXXX")
pid=
stop() {
    if [ -n "$pid" ]; then
        kill "$pid" 2>/dev/null || :
        wait "$pid" 2>/dev/null || :
        pid=
    fi
}
trap 'stop' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export H2_TIER=clang H2_OPT=${H2_OPT:-2} H2_DIFFICULTY=normal
export H2_OBJ_CACHE=${H2_OBJ_CACHE:-$HOME/Library/Caches/h2recomp/obj}
unset H2_SIM H2_BOTS H2_LEVEL
# This and the --set below are ORIGINAL_OFF and ORIGINAL_SETS of
# crates/apps/studio/src/play/launch.rs: change both together.
export H2_FEATURES=-rules,-game-variants,-pogo,-superbounce,-superbounce-assist,-match-time-of-day,-medal-announcer
printf 'Boot check logs: %s\n' "$work"
printf 'map\tstate\tfirst_panic\n'
failed=0
for file in "$@"; do
    [ -r "$file" ] || { printf 'No map file %s\n' "$file" >&2; failed=1; continue; }
    name=$(basename "$file" .map)
    name=${name%_xbox}
    log="$work/$name.log"
    socket="$work/x.sock"
    mkdir -p "$work/$name" "$work/data"
    cp "$file" "$work/$name/$name.map"
    # A level of the campaign has type 0 in its header (+0x140).
    variant="--variant slayer"
    if [ "$(od -An -tu1 -j320 -N1 "$file" | tr -d ' ')" = 0 ]; then variant="--difficulty normal"; fi
    # shellcheck disable=SC2086 # two words
    H2_AGENT=$socket H2_MAP_DIR="$work/$name" "$h2bin" play "$H2_DISC" --out "$H2_IMAGE" --data "$work/data" \
        --level "$name" $variant --no-import --no-movies --no-audio --no-gamepads --aspect 4:3 \
        --set graphics.preset=retail --set graphics.lighting=retail --set graphics.clouds=off \
        --set graphics.fov=70 --set graphics.lod_distance=retail --set graphics.hud_position=centered \
        --set graphics.fps=30 --set game.sandbox=native >"$log" 2>&1 &
    pid=$!
    state=ok
    ask() { "$h2bin" agent --socket "$socket" --timeout 310 "$@" 2>&1; }
    if ! "$(dirname "$0")/agent-drive" wait-socket "$socket" "$pid" ||
       ! ask session.wait "{\"until\":{\"map\":\"$name\",\"phase\":\"gameplay\",\"map_ticks\":$ticks},\"timeout_ms\":300000}" >"$work/$name.wait"
    then
        state=boot
    elif ! ask world.object '{"id":"player.0"}' >"$work/$name.player" ||
         ! grep -q '"unit": *"' "$work/$name.player" || ! grep -q '"pos": *\[' "$work/$name.player"
    then
        state=no-player
    fi
    panic=$(grep -m1 -i 'panicked at\|unimplemented\|not implemented' "$log" | cut -c1-200 || :)
    if [ -n "$panic" ] && [ "$state" = ok ]; then state=panic; fi
    [ "$state" = ok ] || failed=1
    printf '%s\t%s\t%s\n' "$name" "$state" "${panic:--}"
    stop
    rm -f "$socket" "$work/$name/$name.map"
done
exit "$failed"
