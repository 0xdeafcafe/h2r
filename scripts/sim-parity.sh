#!/usr/bin/env bash
# Run the sim parity harness over the captured traces and print each map and
# scenario against its first divergence (docs/rewrites/sim-rewrite.md,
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

python3 -I - "$root/scripts/sim-parity-scenarios.tsv" "$out" <<'EOF'
import sys

scenarios = []
for line in open(sys.argv[1]):
    if line.startswith("#") or line.startswith("scenario\t") or not line.strip():
        continue
    s, m, _ticks, _do = line.rstrip("\n").split("\t", 3)
    scenarios.append((s, m))
rows = []
for line in open(sys.argv[2]):
    if line.startswith("sim-parity\t"):
        _, m, s, name, status, ticks, detail = line.rstrip("\n").split("\t", 6)
        rows.append((m, s, name, status, ticks, detail))
seen = {r[1] for r in rows}
table = [("map", "scenario", "trace", "result", "ticks", "first divergence")]
for m, s, name, status, ticks, detail in sorted(rows, key=lambda r: (r[1], r[2])):
    table.append((m, s or "-", name, status, ticks, "-" if status == "clean" else detail))
for s, m in scenarios:
    if s not in seen:
        table.append((m, s, "-", "not captured", "0", "-"))
widths = [max(len(r[i]) for r in table) for i in range(5)]
for r in table:
    print("  ".join(c.ljust(w) for c, w in zip(r[:5], widths)) + "  " + r[5])
EOF
exit "$status"
