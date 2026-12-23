#!/usr/bin/env bash
# Installs Ghidra and XEXLoaderWV for scripts/ghidra-h3.sh in .tools/.
# The loader only works on the exact Ghidra version it was built for, so
# both are pinned here. Re-running is a no-op once installed.
set -euo pipefail

GHIDRA_VERSION=12.1.4
GHIDRA_URL=https://github.com/NationalSecurityAgency/ghidra/releases/download/Ghidra_12.1.4_build/ghidra_12.1.4_PUBLIC_20260921.zip
GHIDRA_SHA256=ddac49f903da9d5bac833e5cc79395098b9c33cfd3279be5f31bd00387d2d4db
# XEXLoaderWV (Xbox 360 XEX loader) has no release for 12.1.4, and an
# extension only loads in the exact Ghidra it was built for, so it is built
# from the source commit of its 12.1.3 release (same API).
XEX_COMMIT=4bcf58da4caa5260644fc19f5eef5ccde3b7ff46
XEX_URL=https://codeload.github.com/zeroKilo/XEXLoaderWV/zip/$XEX_COMMIT
XEX_SHA256=6235d5cb5caab2d294d243e4396eda164e57a37561e6b594de4aa10a1de47a5a

root="$(cd "$(dirname "$0")/.." && pwd)"
tools="$root/.tools"
ghidra="$tools/ghidra_${GHIDRA_VERSION}_PUBLIC"
mkdir -p "$tools/downloads"

fetch() { # url sha256 dest
  if [[ ! -f "$3" ]]; then
    echo "downloading $(basename "$3")"
    # -C - resumes a partial download from an earlier run.
    curl -fL -C - --retry 5 --progress-bar -o "$3.part" "$1"
    mv "$3.part" "$3"
  fi
  echo "$2  $3" | shasum -a 256 -c - >/dev/null || { echo "checksum mismatch: $3" >&2; rm -f "$3"; exit 1; }
}

fetch "$GHIDRA_URL" "$GHIDRA_SHA256" "$tools/downloads/ghidra.zip"

if [[ ! -d "$ghidra" ]]; then
  echo "unpacking ghidra"
  unzip -q "$tools/downloads/ghidra.zip" -d "$tools"
fi

if [[ ! -d "$ghidra/Ghidra/Extensions/XEXLoaderWV" ]]; then
  fetch "$XEX_URL" "$XEX_SHA256" "$tools/downloads/xexloaderwv-$XEX_COMMIT.zip"
  echo "building XEX loader"
  # Ghidra's own gradle wrapper builds it; needs a JDK 21+.
  export JAVA_HOME="${JAVA_HOME:-$(/usr/libexec/java_home -v 21+ 2>/dev/null || true)}"
  [[ -n "$JAVA_HOME" ]] || { echo "need a JDK 21+ (set JAVA_HOME)" >&2; exit 1; }
  src="$(mktemp -d "$tools/xexloaderwv.XXXXXX")"
  unzip -q "$tools/downloads/xexloaderwv-$XEX_COMMIT.zip" -d "$src"
  (cd "$src"/*/XEXLoaderWV && "$ghidra/support/gradle/gradlew" -p . -q "-PGHIDRA_INSTALL_DIR=$ghidra" buildExtension)
  unzip -q "$src"/*/XEXLoaderWV/dist/*.zip -d "$ghidra/Ghidra/Extensions"
  rm -rf "$src"
fi

# The release zip has no macOS decompiler binary; build it once.
if [[ "$(uname)" == Darwin ]] && ! find "$ghidra/Ghidra/Features/Decompiler" -name decompile -path "*os/mac*" 2>/dev/null | grep -q .; then
  echo "building decompiler natives (one-off, a few minutes)"
  (cd "$ghidra/support/gradle" && ./gradlew buildNatives -q)
fi

echo "ghidra ready: $ghidra"
echo "GUI: $ghidra/ghidraRun"
echo "Halo 3 import: scripts/ghidra-h3.sh --help"
