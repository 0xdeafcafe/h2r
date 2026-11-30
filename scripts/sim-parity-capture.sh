#!/usr/bin/env bash
# Capture one sim parity trace from the running game (docs/rewrites/sim-rewrite.md,
# "Verification ladder", rung 2b; docs/extensions/agent/agent-api-sim.md, "sim.parity").
#
#   scripts/sim-parity-capture.sh SCENARIO [TICKS] [NAME]
#
# SCENARIO is a row of scripts/sim-parity-scenarios.tsv; TICKS defaults to its
# ticks column; NAME to SCENARIO-<date>-<time>. Set the moment up in the game
# first, then run this and play the scenario while it captures. It:
#   1. saves a machine snapshot NAME (state.save), the start to recapture from;
#   2. records the input from there as the input log NAME (input.record);
#   3. traces the next TICKS Rust ticks to <agent out>/sim-parity/NAME.h2pt
#      (sim.parity.capture), and waits for it to finish;
#   4. stops the input log.
# State load NAME plus input.replay NAME reproduces the run for a recapture.
# Uses the game `h2 agent` reaches ($H2_AGENT or the default socket).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
list="$here/sim-parity-scenarios.tsv"
scenario="${1:?usage: $0 SCENARIO [TICKS] [NAME]}"
row="$(awk -F'\t' -v s="$scenario" '$1 == s { print; exit }' "$list")"
if [[ -z "$row" ]]; then
  echo "no scenario $scenario in $list; the scenarios:" >&2
  awk -F'\t' '!/^#/ && $1 != "scenario" { print "  " $1 }' "$list" >&2
  exit 2
fi
ticks="${2:-$(cut -f3 <<<"$row")}"
name="${3:-$scenario-$(date +%Y%m%d-%H%M%S)}"
h2=(h2 agent)

field() {
  python3 -I -c 'import json,sys; v=json.load(sys.stdin); print(v.get(sys.argv[1], v.get("result", {}).get(sys.argv[1], "")) if isinstance(v, dict) else "")' "$1"
}

echo "scenario $scenario on $(cut -f2 <<<"$row"): $(cut -f4 <<<"$row")"
if ! "${h2[@]}" state save "$name" replace >/dev/null; then
  echo "warning: no machine snapshot (state.save refused); the trace does not need it" >&2
fi
"${h2[@]}" input.record "{\"name\":\"$name\",\"replace\":true}" >/dev/null
"${h2[@]}" sim.parity.capture "{\"name\":\"$name\",\"scenario\":\"$scenario\",\"ticks\":$ticks,\"replace\":true}" >/dev/null
echo "capturing $ticks ticks as $name: play the scenario now"
while :; do
  status="$("${h2[@]}" sim.parity.status)"
  [[ "$(field active <<<"$status")" == "True" ]] || break
  sleep 1
done
"${h2[@]}" input.stop >/dev/null || true
error="$(field error <<<"$status")"
echo "$(field ticks <<<"$status") ticks in $(field path <<<"$status")"
if [[ -n "$error" ]]; then
  echo "capture stopped short: $error" >&2
  exit 1
fi
