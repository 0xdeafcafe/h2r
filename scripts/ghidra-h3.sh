#!/usr/bin/env bash
# Imports Halo 3's Xbox 360 default.xex into a Ghidra project (XEXLoaderWV,
# installed by scripts/setup-ghidra.sh), analyses it, and writes the function
# list as a TSV. No PDB or MAP is ever given to the loader.
#   scripts/ghidra-h3.sh [--project-dir DIR] [--out FILE] [--no-analysis] [--export-only] XEX
# Defaults: project disc/ghidra/h3, output disc/ghidra/halo3-functions.tsv.
# Analysis is long. --export-only reopens a project that already holds the XEX
# (no import, no analysis) and writes the TSV again.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
project_dir="$root/disc/ghidra/h3"
out="$root/disc/ghidra/halo3-functions.tsv"
analysis=1
export_only=0
xex=""

usage() {
  cat <<EOF
usage: scripts/ghidra-h3.sh [--project-dir DIR] [--out FILE] [--no-analysis] [--export-only] XEX
  XEX               path to Halo 3's default.xex
  --project-dir DIR Ghidra project folder (default disc/ghidra/h3); the project is named h3
  --out FILE        functions TSV (default disc/ghidra/halo3-functions.tsv)
  --no-analysis     import only (loader smoke test)
  --export-only     reopen the project's existing program and write the TSV
Env: GHIDRA_HEADLESS_MAXMEM (default 8G), JAVA_HOME (JDK 21+).
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --project-dir) project_dir="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    --no-analysis) analysis=0; shift ;;
    --export-only) export_only=1; shift ;;
    -h|--help) usage; exit 0 ;;
    -*) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    *) [[ -z "$xex" ]] || { echo "one XEX only" >&2; exit 2; }; xex="$1"; shift ;;
  esac
done
[[ -n "$xex" ]] || { usage >&2; exit 2; }
[[ -f "$xex" ]] || { echo "no such file: $xex" >&2; exit 1; }

ghidra="$root/.tools/ghidra_12.1.4_PUBLIC"
headless="$ghidra/support/analyzeHeadless"
[[ -x "$headless" && -d "$ghidra/Ghidra/Extensions/XEXLoaderWV" ]] \
  || { echo "run scripts/setup-ghidra.sh first (needs the XEXLoaderWV loader)" >&2; exit 1; }
export JAVA_HOME="${JAVA_HOME:-$(/usr/libexec/java_home -v 21+ 2>/dev/null || true)}"
[[ -n "$JAVA_HOME" ]] || { echo "need a JDK 21+ (set JAVA_HOME)" >&2; exit 1; }
export GHIDRA_HEADLESS_MAXMEM="${GHIDRA_HEADLESS_MAXMEM:-8G}"

mkdir -p "$project_dir" "$(dirname "$out")"
project_dir="$(cd "$project_dir" && pwd)"
out="$(cd "$(dirname "$out")" && pwd)/$(basename "$out")"
name="$(basename "$xex")"
scripts="$root/scripts/ghidra-scripts"

if [[ $export_only -eq 1 ]]; then
  "$headless" "$project_dir" h3 -process "$name" -noanalysis \
    -scriptPath "$scripts" -postScript ExportFunctions.java "$out"
else
  flags=()
  [[ $analysis -eq 1 ]] || flags+=(-noanalysis)
  "$headless" "$project_dir" h3 -import "$xex" -overwrite ${flags[@]+"${flags[@]}"} \
    -scriptPath "$scripts" -postScript ExportFunctions.java "$out"
fi
# Ghidra exits 0 when a post-script fails; the TSV is the proof it ran.
[[ -s "$out" ]] || { echo "no functions written to $out" >&2; exit 1; }
echo "functions: $out"
