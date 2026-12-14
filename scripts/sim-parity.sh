#!/usr/bin/env bash
# Run the sim parity harness over the captured traces and print each map and
# scenario against its first divergence (docs/engine/sim-rewrite.md,
# "Verification ladder", rung 2b).
#
#   scripts/sim-parity.sh [DIR]
#
# DIR holds the .h2pt traces (default: $H2_AGENT_OUT or the h2recomp cache
# directory, then sim-parity/). Needs the base XBE: $H2_XBE, else disc/default.xbe.
# H2_SIM_PARITY_TICKS caps the ticks per trace (K), H2_SIM_PARITY_ONLY keeps the
# traces whose name contains it, H2_SIM_PARITY_STEPS caps the lifted steps a
# tick may take.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cache="${H2_AGENT_OUT:-$HOME/Library/Caches/h2recomp}"
dir="$(cd "${1:-$cache/sim-parity}" && pwd)"
export H2_SIM_PARITY_DIR="$dir"
export H2_XBE="${H2_XBE:-$root/disc/default.xbe}"
[[ -f "$H2_XBE" ]] || { echo "no base XBE at $H2_XBE" >&2; exit 2; }
out="$(mktemp -t sim-parity.XXXXXX)"
trap 'rm -f "$out"' EXIT

cd "$root"
set +e
cargo test --release --locked -p engine --features differential --test it \
  sim_parity::sim_parity_over_traces -- --ignored --nocapture --exact >"$out" 2>&1
status=$?
set -e
if ! grep -q $'^sim-parity\t' "$out"; then
  cat "$out" >&2
  echo "the harness printed no rows (exit $status)" >&2
  exit "${status/#0/1}"
fi

grep $'^sim-parity\t' "$out" | LC_ALL=C sort -t $'\t' -k3,3 -k4,4 -s |
  awk -F'\t' '
    function pad(s, w) { while (length(s) < w) s = s " "; return s }
    function add(a, b, c, d, e, f) { n++; r1[n]=a; r2[n]=b; r3[n]=c; r4[n]=d; r5[n]=e; r6[n]=f
      if (length(a) > w[1]) w[1]=length(a); if (length(b) > w[2]) w[2]=length(b)
      if (length(c) > w[3]) w[3]=length(c); if (length(d) > w[4]) w[4]=length(d); if (length(e) > w[5]) w[5]=length(e) }
    FNR == NR {
      if ($0 ~ /^#/ || $1 == "scenario" || $0 ~ /^[ \t\r\n]*$/) next
      ns++; sc[ns] = $1; sm[ns] = $2; next
    }
    {
      detail = $7; for (i = 8; i <= NF; i++) detail = detail "\t" $i
      seen[$3] = 1
      rows++
      pending[rows] = $2 "\t" ($3 == "" ? "-" : $3) "\t" $4 "\t" $5 "\t" $6 "\t" ($5 == "clean" ? "-" : detail)
    }
    END {
      add("map", "scenario", "trace", "result", "ticks", "first divergence")
      for (i = 1; i <= rows; i++) { split(pending[i], p, "\t"); add(p[1], p[2], p[3], p[4], p[5], p[6]) }
      for (i = 1; i <= ns; i++) if (!(sc[i] in seen)) add(sm[i], sc[i], "-", "not captured", "0", "-")
      for (i = 1; i <= n; i++)
        print pad(r1[i], w[1]) "  " pad(r2[i], w[2]) "  " pad(r3[i], w[3]) "  " pad(r4[i], w[4]) "  " pad(r5[i], w[5]) "  " r6[i]
    }' "$root/scripts/sim-parity-scenarios.tsv" -
exit "$status"
