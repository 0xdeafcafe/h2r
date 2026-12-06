#!/usr/bin/env bash
# Checks the Halo 3 game type scripts (content/halo3/rules, docs/formats/rules/halo3-game-types.md):
# `h2 rules check` on each script, `h2 rules settings` on the settings scripts, and
# `h2 rules run` of each scenario in content/halo3/rules/scenarios against its
# `.expected` output. A scenario is named for its script: `h3_vip_takedown.json` runs
# `h3_vip.rules`.
#
#   scripts/h3-rules-check.sh            check; exit 1 on a difference
#   scripts/h3-rules-check.sh --bless    write the `.expected` files (read them before you commit)
#
# Env: H2 is the command that runs `rules` (default: h2, else h2-tools).
set -uo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
dir="$root/content/halo3/rules"
bless=0
[[ "${1:-}" == "--bless" ]] && bless=1
h2="${H2:-}"
if [[ -z "$h2" ]]; then
  if command -v h2 >/dev/null 2>&1 && h2 rules caps >/dev/null 2>&1; then h2="h2"; else h2="h2-tools"; fi
fi
fail=0
for script in "$dir"/h3_*.rules; do
  stem="$(basename "$script" .rules)"
  if ! "$h2" rules check "$script" >/dev/null 2>"$TMPDIR/h3-check.err"; then
    echo "FAIL check $stem: $(head -1 "$TMPDIR/h3-check.err")"; fail=1
  fi
  if grep -q '^uses ' "$script"; then
    got="$("$h2" rules settings "$script" 2>&1 | awk 'NR > 1 && /script$/ { $1 = $1; print }')"
    want="$dir/scenarios/$stem.settings"
    if (( bless )); then printf '%s\n' "$got" > "$want"; elif [[ "$got" != "$(cat "$want" 2>/dev/null)" ]]; then
      echo "FAIL settings $stem"; fail=1
    fi
  fi
done
for scenario in "$dir"/scenarios/*.json; do
  name="$(basename "$scenario" .json)"
  stem="$name"
  while [[ -n "$stem" && ! -f "$dir/$stem.rules" ]]; do
    [[ "$stem" == *_* ]] || break
    stem="${stem%_*}"
  done
  if [[ ! -f "$dir/$stem.rules" ]]; then echo "FAIL $name: no script"; fail=1; continue; fi
  got="$("$h2" rules run "$dir/$stem.rules" --scenario "$scenario" --trace 2>&1)"
  want="$dir/scenarios/$name.expected"
  if (( bless )); then printf '%s\n' "$got" > "$want"; elif [[ "$got" != "$(cat "$want" 2>/dev/null)" ]]; then
    echo "FAIL scenario $name"; fail=1
  fi
done
(( fail )) && exit 1
(( bless )) && echo "blessed" || echo "ok"
