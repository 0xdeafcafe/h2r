#!/usr/bin/env bash
# Run from the checkout root before compiling embedded assets or app icons.
# A portable Quest installer only needs adb and never enters this script.
set -euo pipefail
target=$1
case "$target" in
    ios|tvos) paths="ship/platform/$target/**,content/**,crates/**" ;;
    game) paths='ship/platform/quest/app/src/main/res/**,content/**,crates/**' ;;
    viewer) paths='ship/platform/quest/app/src/main/res/**' ;;
    *) echo "Unknown device asset target: $target" >&2; exit 2 ;;
esac
# A source archive with materialized assets needs no Git installation.
[[ -e .git ]] || exit 0
if ! git lfs version >/dev/null 2>&1; then
    if [[ ${2:-} == setup ]] && command -v brew >/dev/null; then
        brew install git-lfs
    else
        echo 'Install Git LFS or run device Setup with Homebrew available.' >&2
        exit 1
    fi
fi
if ! git config --get filter.lfs.clean >/dev/null; then
    git lfs install --local --skip-repo
fi
# A dash marks a pointer, an asterisk a materialized file. Never overwrite
# modified files. Keep an inaccessible LFS store from breaking an offline build.
listing=$(git lfs ls-files --include="$paths" --exclude="")
if grep -Eq '^[[:xdigit:]]+ - ' <<<"$listing"; then
    echo "Restoring $target assets from Git LFS"
    git lfs pull --include="$paths" --exclude=""
    listing=$(git lfs ls-files --include="$paths" --exclude="")
    if grep -Eq '^[[:xdigit:]]+ - ' <<<"$listing"; then
        echo "Missing $target assets. Check Git LFS access for this checkout." >&2
        exit 1
    fi
fi
