#!/bin/sh
# Scripted showcase of the Halo 3 sandbox in game (docs/games/h3/sandbox-audit.md, "Seeing it in game").
# Boots `h2 serve` headless on guardian and on riverworld under the halo3
# sandbox, drives weapons, grenades, movement and vehicles through `h2 agent`,
# takes screenshots and a probe report per step and writes summary-*.md.
#
#   H2_DISC=disc/halo2.iso H2_IMAGE=<image dir> scripts/h3-showcase.sh [guardian|riverworld|all]
#
# H2_OPT must match the image's build. H2_DATA, H2_BIN and SHOWCASE_OUT are
# optional. To drive a game you already run, set SHOWCASE_SOCKET=<its socket>
# and name the one phase it is on.
set -eu
phases=${1:-all}
[ "$phases" = all ] && phases="guardian riverworld"
h2bin=${H2_BIN:-h2}
out=${SHOWCASE_OUT:-${TMPDIR:-/tmp}/h3-showcase-$(date +%Y%m%d-%H%M%S)}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
pid=
stop() {
    if [ -n "$pid" ]; then
        kill "$pid" 2>/dev/null || :
        wait "$pid" 2>/dev/null || :
        pid=
    fi
}
trap stop EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
status=0
for phase in $phases; do
    sock=${SHOWCASE_SOCKET:-}
    if [ -z "$sock" ]; then
        : "${H2_DISC:?path to the Halo 2 disc}" "${H2_IMAGE:?prebuilt image directory}"
        sock="$out/$phase.sock"
        rm -f "$sock"
        # The preset alone leaves the six axes unlocked at native: write them all.
        sd="$out/settings"; mkdir -p "$sd"
        { printf '[game]\nsandbox = "halo3"\n'
          for a in hud weapons vehicles bipeds gameplay campaign; do printf '"sandbox.%s" = "halo3"\n' "$a"; done; } >"$sd/settings.toml"
        H2_OPT=${H2_OPT:-2} H2_LEVEL=$phase "$h2bin" serve "$H2_DISC" --out "$H2_IMAGE" \
            ${H2_DATA:+--data "$H2_DATA"} --settings "$sd" --socket "$sock" \
            >"$out/$phase-serve.log" 2>&1 &
        pid=$!
    fi
    "$h2bin" agent --socket "$sock" --timeout 190 session.wait \
        '{"until":{"phase":"gameplay","map_ticks":90},"timeout_ms":180000}' >/dev/null
    "$here/agent-drive" h3-showcase "$phase" "$sock" "$out" || status=1
    stop
    [ -n "${SHOWCASE_SOCKET:-}" ] && break
done
echo "showcase output: $out (summary-*.md, steps-*.json, per-step probe reports)"
exit $status
