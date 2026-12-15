#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ ${1:-} == --help ]]; then
    cat <<'HELP'
Slone · SwiftUI menu bar storage manager for macOS 15+
Use the macOS 26 SDK or newer. No packages or network access required.

  ./build.sh                   Build and ad-hoc sign dist/Slone.app
  ./build.sh OUTPUT            Choose an output directory
  ./build.sh OUTPUT test       Run disposable scanner and recovery tests

Set SLONE_PREVIEWS to an existing folder to render UI fixtures during tests.
The bundle targets this Mac's architecture. Distribution requires a unique
bundle ID, Developer ID signing and notarization.
HELP
    exit
fi
out="${1:-$PWD/dist}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
export MACOSX_DEPLOYMENT_TARGET=15.0
flags=(-swift-version 5 -parse-as-library -j 1 -module-cache-path "${TMPDIR:-$out}/slone-modules" -import-objc-header Sources/Walker.h)
if [[ ${2:-} == test ]]; then
    xcrun swiftc "${flags[@]}" -D TESTING Sources/*.swift Tests/*.swift -o "$out/SloneTests"
    "$out/SloneTests"
    exit
fi
app="$out/Slone.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
xcrun swiftc "${flags[@]}" -O -whole-module-optimization Sources/*.swift -o "$app/MacOS/Slone"
cp Info.plist "$app/Info.plist"
scratch=$(mktemp -d "${TMPDIR:-$out}/slone-icon.XXXXXXXX")
xcrun swiftc "${flags[@]}" Sources/Mark.swift Artwork/Icon.swift -o "$scratch/icon"
"$scratch/icon" "$scratch/Slone.iconset"
iconutil -c icns "$scratch/Slone.iconset" -o "$app/Resources/Slone.icns"
codesign --force --sign - "$out/Slone.app"
echo "$out/Slone.app"
