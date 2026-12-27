#!/bin/sh
# Builds the clang module from a bare default.xbe at H2_OPT=0 and boots it
# with no DVD to a fixed present (.github/workflows/xbe.yml,
# docs/dev/xbe-ci.md). Usage: xbe-boot.sh <h2> <default.xbe> <work dir>.
# Passes when nothing panics and the game drew up to the present limit. The
# full log stays in <work dir>; only the summary lines are printed, and the
# tail on a failure.
set -u
h2=$1; xbe=$2; dir=$3
presents=${XBE_BOOT_PRESENTS:-2000}
mkdir -p "$dir/data" "$dir/disc"
# On its own: the game imports any disc it finds beside the executable.
cp "$xbe" "$dir/disc/default.xbe" || exit 1
xbe="$dir/disc/default.xbe"
log="$dir/boot.log"
H2_OPT=0 H2_TIER=clang H2_OBJ_CACHE="$dir/obj" H2_BOOT_STOP_AT_PRESENT=$presents \
  "$h2" run "$xbe" --out "$dir/img" --data "$dir/data" --tier clang >"$log" 2>&1
code=$?
# The converted job publishes only this fixed vocabulary. Never print
# the matched input, which can include addresses and guest data.
LC_ALL=C awk -v code="$code" '
  /^emit:/ { emit=1 }
  /^build:/ { build=1 }
  /^registered [1-9][0-9]* entries/ { registered=1 }
  /^tier:/ { tier=1 }
  /panicked at/ { panic=1 }
  /^stop:/ { stop="other" }
  /^stop: .*Unmodelled/ { stop="unmodelled" }
  /^stop: .*Fault/ { stop="fault" }
  /^stop: SliceLimit/ { stop="slice_limit" }
  END {
    printf "xbe-boot: exit=%d emit=%d build=%d registered=%d tier=%d panic=%d stop=%s\n", code, emit, build, registered, tier, panic, (stop ? stop : "absent")
  }
' "$log" > "$dir/diagnostics.txt"
grep -E '^(emit:|build:|registered |tier:|render:|stop:)' "$log" | cut -c1-200
fail() {
  echo "xbe-boot: $1" >&2
  grep -E 'panicked at' -A2 "$log" | head -12 >&2
  tail -30 "$log" | cut -c1-200 >&2
  exit 1
}
[ $code -eq 0 ] || fail "h2 run exited $code"
grep -q 'panicked at' "$log" && fail "a panic"
swaps=$(sed -nE 's/^render: .*; ([0-9]+) swaps.*/\1/p' "$log" | tail -1)
# The run can finish one more swap before the limit stops it.
[ "${swaps:-0}" -ge "$presents" ] || fail "did not reach present $presents (${swaps:-0} swaps)"
echo "xbe-boot: booted to present $presents with no DVD"
