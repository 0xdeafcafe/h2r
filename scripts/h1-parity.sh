#!/bin/sh
# Run by the coordinator after h2, the game image and `h2 import halo1` are
# ready. It reads the import's levels from the tag store under $H2_DATA/tags.
set -eu
: "${H1_ISO:?path to the Halo 1 disc}" "${H2_DISC:?path to the Halo 2 disc}"
: "${H2_IMAGE:?prebuilt image directory}" "${H2_DATA:?data root with the imported tag store}"
h2bin=${H2_BIN:-h2}
work=$(mktemp -d "${TMPDIR:?}/parity.XXXXXX")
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
cat > "$work/round.toml" <<'TOML'
map = "bloodgulch"
game_type = "slayer"
pace = "realtime"
score_limit = 50
seed = 7
[[bot]]
name = "Reference seat"
[[bot]]
name = "Opponent"
TOML
export H2_OPT=2 H2_DIFFICULTY=normal H2_SNAPSHOTS="$work/snapshots"
unset H2_SIM H2_BOTS
failed=0
trial() {
    case_name=$1
    converted=$2
    phase=$3
    socket="$work/game.sock"
    log="$work/$case_name$phase.log"
    if [ "$phase" = "--round-only" ]; then
        export H2_SIM="$work/round.toml"
    else
        unset H2_SIM
    fi
    "$h2bin" serve "$H2_DISC" --out "$H2_IMAGE" --data "$H2_DATA" --settings "$work/settings" \
        --no-halo1 --no-mappack --set "game.sandbox=$sandbox" --socket "$socket" >"$log" 2>&1 &
    pid=$!
    if ! "$h2bin" parity "$H1_ISO" "$converted" "$case_name" "$socket" "$phase"; then
        printf 'Failed %s %s. Serve log: %s\n' "$case_name" "$phase" "$log" >&2
        failed=1
    fi
    stop
}
printf 'Parity serve logs: %s\n' "$work"
stored() {
    [ -r "$H2_DATA/tags/halo1/levels/$1.toml" ] || { printf 'Missing store level %s: run h2 import halo1\n' "$1" >&2; exit 1; }
}
# Each case is one store level built for one sandbox (`game.sandbox`,
# docs/tools/h1/asset-store.md "Settings"): Halo 1's own, then Halo 2's.
stored bloodgulch
export H2_LEVEL=bloodgulch
for pair in h1:native h2:halo2; do
    case_sandbox=${pair%%:*}
    sandbox=${pair#*:}
    trial "bloodgulch-$case_sandbox" "$H2_DATA" --round-only
    trial "bloodgulch-$case_sandbox" "$H2_DATA" --objects-only
done
stored a30
export H2_LEVEL=a30
sandbox=native
trial a30 "$H2_DATA" --objects-only
exit "$failed"
