#!/bin/bash
# native.sh TARGET FUNCTIONS LEDGER PRIVATE_DIR [APPROVED_PROOFS]
set -euo pipefail
export LC_ALL=C
umask 077
dir=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$dir/../../.." && pwd)
abs(){ (cd "$(dirname "$1")" && printf '%s/%s\n' "$PWD" "$(basename "$1")"); }
targets=$(abs "$1")
graph=$(abs "$2")
ledger=$(abs "$3")
mkdir -p "$4"
out=$(cd "$4" && pwd)
case "$out/" in "$root/"*) echo 'Private output must be outside the repository' >&2; exit 1;; esac
proof=/dev/null
if [[ $# == 5 ]]; then proof=$(abs "$5"); fi
cd "$root"
rev=$(git rev-parse HEAD)
if [[ $proof != /dev/null ]]; then
    [[ -s "$proof" && -z $(git status --porcelain -- crates Cargo.toml Cargo.lock) ]] || exit 1
fi
stage=$(mktemp -d "$out/.native.XXXXXXXX")
trap 'rm -f "$stage"/{missing,owners,native.tsv,native-unresolved.tsv}; rmdir "$stage"' EXIT
: > "$stage/missing"
awk -v rev="$rev" -v unresolved="$stage/missing" -f "$dir/native.awk" "$targets" "$graph" "$ledger" "$proof" > "$stage/owners"
awk -F '\t' 'NR>1{print $6}' "$ledger" | sort -u | while read -r commit; do
    git merge-base --is-ancestor "$commit" "$rev" || exit 1
done
{ printf 'entry\tcrate\trust_path\tevidence\n'; sort "$stage/owners"; } > "$stage/native.tsv"
{ printf 'entry\treason\tevidence\n'; sort "$stage/missing"; } > "$stage/native-unresolved.tsv"
mv "$stage/native-unresolved.tsv" "$stage/native.tsv" "$out/"
