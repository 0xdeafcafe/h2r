#!/bin/sh
# Arguments: repository, host target directory, generated seed, H2 ISO,
# Map Pack ISO, H1 ISO, H3 ISO. Use empty strings for unselected discs.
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
case "$seed" in
  */bootcache/h2data|*/Incoming/h2data) ;;
  *) echo "Expected a generated device seed directory: $seed" >&2; exit 2 ;;
esac
if [ -L "${seed%/*}" ] || [ -L "$seed" ]; then
  echo "Refusing linked device seed: $seed" >&2
  exit 1
fi
if [ -z "$mappack$halo1$halo3" ]; then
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
(cd "$repo" && scripts/agent-build cargo build --locked --release --target-dir "$target" "$@")
h2=$target/release/h2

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
  games=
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
  generation=$(python3 -I -c 'import uuid; print(uuid.uuid4().hex)')
  printf 'v1 %s%s\n' "$generation" "$games" > "$stage/device-imports"
fi
if [ -n "$(find "$stage" -type l -print -quit)" ]; then
  echo "Refusing linked files in the device content" >&2
  exit 1
fi
mkdir -p "${seed%/*}"
rm -rf "$seed"
mv "$stage" "$seed"
