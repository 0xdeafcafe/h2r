#!/usr/bin/env bash
# Offline pointer restoration and target selection. No Git or Homebrew calls.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/device-assets.sh"
work=$(mktemp -d "${TMPDIR:?}/device-assets.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
cd "$work"
export PATH="$work/bin:$PATH"
mkdir bin .git
cat >bin/brew <<'BREW'
#!/bin/bash
[[ "$*" == 'install git-lfs' ]] || exit 1
touch installed
BREW
cat >bin/git <<'GIT'
#!/bin/bash
set -eu
case "$*" in
  "lfs version") [[ -e installed ]] ;;
  "config --get filter.lfs.clean") exit 0 ;;
  "lfs ls-files "*)
    if [[ -e pointer ]]; then echo 'cf87466592 - placeholder.png'
    else echo 'cf87466592 * restored.png'; fi ;;
  "lfs pull "*)
    echo "$*" >> pulls
    if [[ ! -e missing ]]; then mv pointer materialized; fi ;;
  *) echo "Unexpected Git call $*" >&2; exit 1 ;;
esac
GIT
chmod +x bin/*
touch pointer
if bash "$script" ios 2>/dev/null; then exit 1; fi
[[ ! -e installed ]]
bash "$script" ios setup
[[ -e installed && -e materialized ]]
bash "$script" ios
[[ $(wc -l <pulls) -eq 1 ]]
grep -Fqx 'lfs pull --include=ship/platform/ios/**,content/**,crates/** --exclude=' pulls
touch pointer missing
if bash "$script" tvos setup 2>why; then exit 1; fi
grep -q 'Missing tvos assets' why
grep -Fqx 'lfs pull --include=ship/platform/tvos/**,content/**,crates/** --exclude=' pulls
mv missing recovered
bash "$script" viewer setup
grep -Fqx 'lfs pull --include=ship/platform/quest/app/src/main/res/** --exclude=' pulls
touch pointer
bash "$script" game setup
grep -Fqx 'lfs pull --include=ship/platform/quest/app/src/main/res/**,content/**,crates/** --exclude=' pulls
echo 'Device asset fixtures passed'
