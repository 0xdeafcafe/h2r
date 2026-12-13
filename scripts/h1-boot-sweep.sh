#!/bin/sh
# Boots every level `h2 import halo1` put in the store. Campaign missions
# need a local player's body, so use play for them and serve for MP. Run by the
# coordinator after the import (docs/games/h1-runtime/parity.md "Boot
# sweep"). Lanes do not run it.
#
#   H2_DISC=halo2.iso H2_IMAGE=<image dir> H2_DATA=<data root> scripts/h1-boot-sweep.sh [stem...]
#
# With no stem it takes every level entry under $H2_DATA/tags/halo1/levels.
# SWEEP_SANDBOXES overrides the list of presets. A campaign boot must
# produce a live unit on the requested map with a clean script fault list.
set -eu
: "${H2_DISC:?path to the Halo 2 disc}" "${H2_IMAGE:?prebuilt image directory}"
: "${H2_DATA:?data root with the imported tag store}"
h2bin=${H2_BIN:-h2}
ticks=${SWEEP_TICKS:-600}
defaults="halo1 halo2"
if [ -r "$H2_DATA/tags/halo3/converter" ]; then defaults="$defaults halo3"; fi
sandboxes=${SWEEP_SANDBOXES:-$defaults}
work=$(mktemp -d "${TMPDIR:?}/boot-sweep.XXXXXX")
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
wait_for_socket() {
    # Subscribe before checking the path so a fast boot cannot race the wait.
    python3 - "$socket" "$pid" <<'PY'
import os, pathlib, select, signal, sys

path = pathlib.Path(sys.argv[1])
pid = int(sys.argv[2])
signal.alarm(120)
if hasattr(select, "kqueue"):
    queue = select.kqueue()
    directory = os.open(path.parent, os.O_RDONLY)
    queue.control([
        select.kevent(directory, filter=select.KQ_FILTER_VNODE,
                      flags=select.KQ_EV_ADD | select.KQ_EV_CLEAR,
                      fflags=select.KQ_NOTE_WRITE),
        select.kevent(pid, filter=select.KQ_FILTER_PROC,
                      flags=select.KQ_EV_ADD, fflags=select.KQ_NOTE_EXIT)
    ], 0)
    while not path.is_socket():
        if any(e.filter == select.KQ_FILTER_PROC for e in queue.control([], 2)):
            sys.exit(1)
else:
    import ctypes
    libc = ctypes.CDLL(None)
    watch = libc.inotify_init()
    if watch < 0 or libc.inotify_add_watch(watch, os.fsencode(path.parent), 0x100) < 0:
        sys.exit("Cannot watch socket directory")
    process = os.pidfd_open(pid)
    while not path.is_socket():
        if process in select.select([watch, process], [], [])[0]:
            sys.exit(1)
        os.read(watch, 4096)
PY
}
mkdir "$work/settings"
export H2_TIER=clang H2_OPT=${H2_OPT:-2} H2_DIFFICULTY=normal
export H2_OBJ_CACHE=${H2_OBJ_CACHE:-$HOME/Library/Caches/h2recomp/obj}
unset H2_SIM H2_BOTS H2_MAP_DIR H2_LEVEL
if [ $# -gt 0 ]; then
    stems=$*
else
    stems=
    for f in "$H2_DATA"/tags/halo1/levels/*.toml; do
        [ -e "$f" ] || continue
        stems="$stems $(basename "$f" .toml)"
    done
fi
[ -n "$stems" ] || { printf 'No Halo 1 levels under %s/tags/halo1/levels: run h2 import halo1\n' "$H2_DATA" >&2; exit 1; }
printf 'Boot sweep logs: %s\n' "$work"
printf 'stem\tsandbox\tstate\tledger_loops\tarms\tfirst_panic\n'
failed=0
for stem in $stems; do
  manifest="$H2_DATA/tags/halo1/levels/$stem.toml"
  [ -r "$manifest" ] || { printf 'Missing level %s\n' "$stem" >&2; failed=1; continue; }
  campaign=no
  if grep -q '^kind = "campaign"$' "$manifest"; then campaign=yes; fi
  for sandbox in $sandboxes; do
    run="$stem-$sandbox"
    log="$work/$run.log"
    socket="$work/h.sock"
    if [ "$campaign" = yes ]; then
        H2_AGENT=$socket "$h2bin" play "$H2_DISC" --out "$H2_IMAGE" --data "$H2_DATA" \
            --level "halo1_$stem" --difficulty normal --no-import --no-movies --no-audio --no-gamepads --unpaced \
            --set "game.sandbox.campaign=$sandbox" --set game.sandbox.characters=sandbox \
            --set game.sandbox.campaign.hud=sandbox --set game.sandbox.campaign.gameplay=sandbox \
            --set game.sandbox.campaign.weapons=sandbox --set game.sandbox.campaign.vehicles=sandbox \
            --set game.sandbox.campaign.bipeds=sandbox >"$log" 2>&1 &
    else
        H2_LEVEL="halo1_$stem" "$h2bin" serve "$H2_DISC" --out "$H2_IMAGE" --data "$H2_DATA" --settings "$work/settings" \
            --no-import --set "game.sandbox=$sandbox" --socket "$socket" >"$log" 2>&1 &
    fi
    pid=$!
    state=ok loops=- arms=-
    ask() { "$h2bin" agent --socket "$socket" --timeout 310 "$@" 2>&1; }
    # Wait for the socket, then for the level and its first ticks.
    if wait_for_socket && ask session.wait "{\"until\":{\"map\":\"$stem\",\"phase\":\"gameplay\",\"map_ticks\":$ticks},\"timeout_ms\":300000}" >"$work/$run.wait" 2>&1; then
        if [ "$campaign" = yes ]; then
            # A player can still be riding at the first gameplay tick. An
            # unsuccessful landing can rewind to the cinematic checkpoint.
            if ! ask session.wait '{"until":{"ticks":240},"timeout_ms":120000}' >"$work/$run.landing" ||
               ! python3 - "$work/$run.wait" "$work/$run.landing" <<'PY'
import json, sys
before, after = [json.load(open(file))["at"] for file in sys.argv[1:]]
sys.exit(not (before["activation"] == after["activation"]
              and after["phase"] == "gameplay"
              and after["tick"] >= before["tick"] + 240))
PY
            then
                state=interrupted
            elif ! ask world.object '{"id":"player.0"}' >"$work/$run.player" ||
               ! grep -q '"unit": *"' "$work/$run.player" || ! grep -q '"pos": *\[' "$work/$run.player"; then
                state=no-player
            elif ! ask hs.faults '{}' >"$work/$run.faults" || ! grep -q '"faults": *\[\]' "$work/$run.faults"; then
                state=script
            elif [ "$stem" = a30 ] || [ "$stem" = a50 ]; then
                if ! python3 "$(dirname "$0")/h1-opening-contacts.py" "$h2bin" "$socket" "$stem" >"$work/$run.contacts" 2>&1; then
                    state=contacts
                fi
            fi
        fi
        loops=$(ask sim.ledger '{}' | sed -n 's/.*"loops": *\([0-9]*\).*/\1/p' | head -1)
        arms=$(ask sim.arms '{}' | tr -d '\n' | cut -c1-120)
    else
        state=boot
    fi
    panic=$(grep -m1 -i 'panicked at\|unimplemented\|not implemented' "$log" | cut -c1-200 || :)
    if [ -n "$panic" ]; then
        [ "$state" = ok ] && state=panic
    fi
    [ "$state" = ok ] || failed=1
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$stem" "$sandbox" "$state" "${loops:--}" "$arms" "${panic:--}"
    stop
    rm -f "$socket"
  done
done
exit "$failed"
