#!/bin/sh
# Boots every level `h2 import halo1` put in the store, one headless serve
# each per sandbox on the fast tier, and prints one row per run. Run by the
# coordinator after the import (docs/extensions/h1-runtime/parity.md "Boot
# sweep"). Lanes do not run it.
#
#   H2_DISC=halo2.iso H2_IMAGE=<image dir> H2_DATA=<data root> scripts/h1-boot-sweep.sh [stem...]
#
# With no stem it takes every level entry under $H2_DATA/tags/halo1/levels.
# SWEEP_SANDBOXES (default `native halo2`) are the `game.sandbox` values
# each level boots in. Row: stem, sandbox, state (ok, boot, panic), the sim
# ledger's loop count, the sim arms, the first panic line.
set -eu
: "${H2_DISC:?path to the Halo 2 disc}" "${H2_IMAGE:?prebuilt image directory}"
: "${H2_DATA:?data root with the imported tag store}"
h2bin=${H2_BIN:-h2}
ticks=${SWEEP_TICKS:-600}
sandboxes=${SWEEP_SANDBOXES:-native halo2}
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
mkdir "$work/settings"
export H2_TIER=fast H2_OPT=${H2_OPT:-2} H2_DIFFICULTY=normal
unset H2_SIM H2_BOTS H2_MAP_DIR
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
  for sandbox in $sandboxes; do
    run="$stem-$sandbox"
    log="$work/$run.log"
    socket="$work/$run.sock"
    H2_LEVEL=$stem "$h2bin" serve "$H2_DISC" --out "$H2_IMAGE" --data "$H2_DATA" --settings "$work/settings" \
        --no-halo1 --no-mappack --set "game.sandbox=$sandbox" --socket "$socket" >"$log" 2>&1 &
    pid=$!
    state=ok loops=- arms=-
    ask() { "$h2bin" agent "$@" --socket "$socket" 2>&1; }
    # Wait for the socket, then for the level and its first ticks.
    n=0
    while [ ! -S "$socket" ] && kill -0 "$pid" 2>/dev/null && [ $n -lt 600 ]; do
        sleep 0.2
        n=$((n + 1))
    done
    if ask session.wait "{\"until\":{\"phase\":\"gameplay\",\"map_ticks\":$ticks},\"timeout_ms\":300000}" >"$work/$run.wait" 2>&1; then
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
