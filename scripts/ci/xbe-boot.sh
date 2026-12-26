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
cp "$xbe" "$dir/disc/default.xbe"; xbe="$dir/disc/default.xbe"
log="$dir/boot.log"
H2_OPT=0 H2_TIER=clang H2_OBJ_CACHE="$dir/obj" H2_BOOT_STOP_AT_PRESENT=$presents \
  "$h2" run "$xbe" --out "$dir/img" --data "$dir/data" --tier clang >"$log" 2>&1
code=$?
grep -E '^(emit:|build:|tier:|render:|stop:)' "$log" | cut -c1-200
fail() {
  echo "xbe-boot: $1" >&2
  grep -E 'panicked at' -A2 "$log" | head -12 >&2
  tail -30 "$log" | cut -c1-200 >&2
  exit 1
}
[ $code -eq 0 ] || fail "h2 run exited $code"
grep -q 'panicked at' "$log" && fail "a panic"
grep -qE "^render: .*; $presents swaps" "$log" || fail "did not reach present $presents"
echo "xbe-boot: booted to present $presents with no DVD"
