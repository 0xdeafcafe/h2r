#!/bin/sh
# Arguments: repository, host target directory, generated seed, H2 ISO,
# Map Pack ISO, H1 ISO, H3 ISO, then optionally the data root holding
# custom maps and their package names, comma separated (Studio's maps
# under <data>/maps). Use empty strings for unselected content.
# Every builder replaces its entire generated seed, including on a return
# to just Halo 2. A converter failure leaves the previous seed intact.
set -eu
repo=$1
target=$2
seed=$3
iso=$4
mappack=$5
halo1=$6
halo3=$7
customdata=${8:-}
custom=${9:-}
case "$seed" in
  */bootcache/h2data|*/Incoming/h2data) ;;
  *) echo "Expected a generated device seed directory: $seed" >&2; exit 2 ;;
esac
if [ -L "${seed%/*}" ] || [ -L "$seed" ]; then
  echo "Refusing linked device seed: $seed" >&2
  exit 1
fi
if [ -n "$custom" ]; then
  case "$customdata" in
    /*) [ -d "$customdata/maps" ] || { echo "No custom maps folder at $customdata/maps" >&2; exit 1; } ;;
    *) echo "Custom maps need the absolute data root that holds them" >&2; exit 2 ;;
  esac
fi
if [ -z "$mappack$halo1$halo3$custom" ]; then
  rm -rf "$seed"
  exit 0
fi

work=$(mktemp -d "${TMPDIR:?}/h2-device-import.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
data=$work/data
stage=$work/seed
mkdir "$data" "$stage"
export CARGO_INCREMENTAL=0 H2_TIER=clang
export H2_OBJ_CACHE="${H2_OBJ_CACHE:-$HOME/Library/Caches/h2recomp/obj}"
# Keep any implicit data writes isolated too. Never read desktop tags,
# saves or settings as a source for the device.
export H2_DATA="$data" H2_DISC="$iso"
set --
if [ -n "$mappack" ]; then set -- -p map-pack --bin device-mappack; fi
if [ -n "$halo1$halo3" ]; then set -- "$@" -p cli --bin h2 -p h2-tools --bin h2-tools; fi
# Custom maps alone are copied as they are: nothing to build.
if [ "$#" -gt 0 ]; then
  (cd "$repo" && scripts/agent-build cargo build --locked --release --target-dir "$target" "$@")
fi
h2=$target/release/h2

games=
if [ -n "$mappack" ]; then
  echo "Packaging Multiplayer Map Pack from $mappack"
  "$target/release/device-mappack" "$mappack" "$data"
  offers="disk/Partition1/TDATA/4D530064/\$c"
  [ -d "$data/$offers" ] || { echo 'Map Pack has no offers' >&2; exit 1; }
  mkdir -p "$stage/${offers%/*}"
  mv "$data/$offers" "$stage/$offers"
fi
if [ -n "$halo1$halo3" ]; then
  echo "Extracting Halo 2 templates for the selected imports"
  "$h2" tags extract "$iso" --no-h2x --out "$data/tags"
  [ -s "$data/tags/repo.txt" ] && [ -s "$data/tags/extract.toml" ] &&
    [ -d "$data/tags/raw" ] && [ -d "$data/tags/tags" ] ||
    { echo "Incomplete Halo 2 tag store" >&2; exit 1; }
  if [ -n "$halo1" ]; then
    # An explicit empty CE directory excludes unrelated h1pc*/ neighbours.
    # The device pack does not launch Studio to render extra menu pictures.
    mkdir "$work/empty"
    "$h2" import halo1 "$halo1" --data "$data" --disc "$iso" --ce "$work/empty" --no-cards
    games=" halo1"
  fi
  if [ -n "$halo3" ]; then
    "$h2" import halo3 "$halo3" --data "$data"
    games="$games halo3"
  fi
  # Filter conversion logs, memo files and unrelated output. The store
  # itself includes the shared Halo 2 templates used by converted levels.
  for game in halo1 halo3; do
    if [ "$game" = halo1 ] && [ -z "$halo1" ]; then continue; fi
    if [ "$game" = halo3 ] && [ -z "$halo3" ]; then continue; fi
    [ -d "$data/tags/tags/$game" ] && [ -s "$data/tags/$game/index" ] &&
      [ -s "$data/tags/$game/revision" ] && [ -s "$data/tags/$game/sources.txt" ] &&
      [ -n "$(find "$data/tags/$game/levels" -name '*.toml' -type f -print -quit)" ] ||
      { echo "No imported $game levels in the device store" >&2; exit 1; }
    mkdir -p "$stage/tags/$game"
    for name in levels index revision converter sources.txt; do
      if [ -e "$data/tags/$game/$name" ]; then
        mv "$data/tags/$game/$name" "$stage/tags/$game/"
      fi
    done
  done
  for name in tags raw maps repo.txt extract.toml assets.idx groups.txt strings.txt; do
    if [ -e "$data/tags/$name" ]; then mv "$data/tags/$name" "$stage/tags/"; fi
  done
  if [ -n "$halo1" ]; then
    for name in h1/weapon-glyphs.h1wg campaigns/halo1 'game-variants/Halo 1 Rally.h2variant' \
        'game-variants/Halo 1 Team Race.h2variant' 'game-variants/Halo 1 Team Rally.h2variant'; do
      if [ -e "$data/$name" ]; then
        mkdir -p "$stage/${name%/*}"
        mv "$data/$name" "$stage/$name"
      fi
    done
  fi
  if [ -n "$halo3" ]; then
    if [ -f "$data/h3/weapon-glyphs.h3wg" ]; then
      mkdir "$stage/h3"
      mv "$data/h3/weapon-glyphs.h3wg" "$stage/h3/"
    fi
    for name in materials lightmaps; do
      if [ -d "$data/$name" ]; then mv "$data/$name" "$stage/"; fi
    done
  fi
fi
# A custom map is its package: the manifest and the files it names, each
# hashed file checked against the hash on the line after it (the writer's
# order, content::Manifest::files), then the newest lightmap bundle of each
# of its BSPs. docs/formats/content/maps.md, docs/apps/studio/home.md.
pack_custom() {
  case "$1" in
    ''|cache|*[!A-Za-z0-9_-]*) echo "Invalid custom map name: $1" >&2; exit 2 ;;
  esac
  [ "${#1}" -le 64 ] || { echo "Custom map name over 64 characters: $1" >&2; exit 2; }
  from=$customdata/maps/$1
  if [ -L "$from" ] || [ ! -d "$from" ] || [ -L "$from/manifest.toml" ] || [ ! -s "$from/manifest.toml" ]; then
    echo "Custom map $1 is missing: no package at $from" >&2
    exit 1
  fi
  to=$stage/maps/$1
  mkdir -p "$to"
  cp "$from/manifest.toml" "$to/"
  file=
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      'file = "'*'"'|'document_file = "'*'"'|'image = "'*'"')
        file=${line#*= \"}
        file=${file%\"}
        case "/$file/" in
          *[!A-Za-z0-9_./-]*|*/.*|//*) echo "Custom map $1 names an unsafe file: $file" >&2; exit 1 ;;
        esac
        if [ -L "$from/$file" ] || [ ! -f "$from/$file" ]; then
          echo "Custom map $1 is missing $file: build or save it again in Studio" >&2
          exit 1
        fi
        mkdir -p "$(dirname "$to/$file")"
        cp "$from/$file" "$to/$file"
        continue ;;
      'sha256 = "'*'"')
        if [ -n "$file" ]; then
          want=${line#*= \"}
          want=$(printf '%s' "${want%\"}" | tr A-F a-f)
          got=$(shasum -a 256 "$from/$file" | cut -d ' ' -f 1)
          if [ "$got" != "$want" ]; then
            echo "Custom map $1 is stale: $file changed since its manifest was written. Build or save it again in Studio" >&2
            exit 1
          fi
        fi ;;
    esac
    file=
  done < "$from/manifest.toml"
  base=$(sed -n '/^\[base\]$/,/^\[/s/^map = "\([A-Za-z0-9_-]*\)"$/\1/p' "$from/manifest.toml" | tr "[:upper:]" "[:lower:]")
  [ -n "$base" ] || { echo "Custom map $1 has no [base] map" >&2; exit 1; }
  for bsp in "$customdata/lightmaps/$base"-bsp*; do
    [ -d "$bsp" ] && [ ! -L "$bsp" ] || continue
    case "${bsp##*-bsp}" in ''|*[!0-9]*) continue ;; esac
    newest=
    for bundle in "$bsp"/*.h2lm; do
      case "${bundle##*/}" in *[!0-9a-f]*.h2lm) continue ;; esac
      [ "${#bundle}" -eq $((${#bsp} + 70)) ] && [ -f "$bundle" ] && [ ! -L "$bundle" ] || continue
      if [ -z "$newest" ] || [ "$bundle" -nt "$newest" ]; then newest=$bundle; fi
    done
    if [ -n "$newest" ]; then
      mkdir -p "$stage/lightmaps/${bsp##*/}"
      cp "$newest" "$stage/lightmaps/${bsp##*/}/"
    fi
  done
  echo "Packaged custom map $1"
}
if [ -n "$custom" ]; then
  old_ifs=$IFS
  IFS=,
  set -f
  # shellcheck disable=SC2086 # Split the comma-separated names, unglobbed.
  set -- $custom
  set +f
  IFS=$old_ifs
  for name do pack_custom "$name"; done
  games="$games maps"
fi
if [ -n "$games" ]; then
  generation=$(uuidgen | tr -d - | tr A-Z a-z)
  printf 'v1 %s%s\n' "$generation" "$games" > "$stage/device-imports"
fi
if [ -n "$(find "$stage" -type l -print -quit)" ]; then
  echo "Refusing linked files in the device content" >&2
  exit 1
fi
mkdir -p "${seed%/*}"
rm -rf "$seed"
mv "$stage" "$seed"
