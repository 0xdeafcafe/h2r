#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ ${1:-} == --help ]]; then
    cat <<'HELP'
Springclean · SwiftUI menu bar storage manager for macOS 15+
Use the macOS 26 SDK or newer. No packages or network access required.

  ./build.sh                   Build and ad-hoc sign dist/Springclean.app
  ./build.sh OUTPUT            Choose an output directory
  ./build.sh OUTPUT test       Run disposable scanner and recovery tests

The bundle targets this Mac's architecture. Distribution requires a unique
bundle ID, Developer ID signing and notarization.
HELP
    exit
fi
out="${1:-$PWD/dist}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
export MACOSX_DEPLOYMENT_TARGET=15.0
flags=(-swift-version 5 -parse-as-library -j 1 -module-cache-path "${TMPDIR:-$out}/springclean-modules" -import-objc-header Sources/Walker.h)
if [[ ${2:-} == test ]]; then
    cp Rules.json "$out/Rules.json"
    xcrun swiftc "${flags[@]}" -D TESTING Sources/*.swift Tests/*.swift -o "$out/SpringcleanTests"
    "$out/SpringcleanTests" "${3:-}"
    exit
fi
app="$out/Springclean.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
xcrun swiftc "${flags[@]}" -O -whole-module-optimization Sources/*.swift -o "$app/MacOS/Springclean"
cp Info.plist "$app/Info.plist"
cp Rules.json "$app/Resources/Rules.json"
scratch=$(mktemp -d "${TMPDIR:-$out}/springclean-icon.XXXXXXXX")
xcrun swiftc "${flags[@]}" Artwork/Mark.swift Artwork/Icon.swift -o "$scratch/icon"
"$scratch/icon" "$scratch/Springclean.iconset"
iconutil -c icns "$scratch/Springclean.iconset" -o "$app/Resources/Springclean.icns"
codesign --force --sign - "$out/Springclean.app"
echo "$out/Springclean.app"
