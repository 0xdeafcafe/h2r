#!/bin/sh
# Fills ship/platform/<tvos|ios>/build/ for that Xcode project (docs/apps/h2host/tvos.md,
# docs/apps/h2host/ios.md):
#
#   ship/platform/apple/build.sh tvos|ios /abs/path/to/disc/halo2.iso [--no-module]
#       [--maps demo|all|external] [--mappack /abs/path/to/mappack.iso]
#
#   build/libh2host.a        the runtime (crates/apps/h2host), cross-compiled
#   build/h2game.framework   the game, lifted, emitted and compiled for the device
#   build/disc/              the disc files (the whole game by default)
#   build/bootcache/         the XBE's analysis, so the first launch skips it
#   build/bootcache/h2data/  with --maps all and --mappack: the map pack as
#                            nine 1.0 content packages (h2 import-mappack),
#                            copied into the app's data root at launch
#
# --maps external leaves the disc in the app data container.
# --maps demo bundles the menu, The Heretic and Zanzibar
# (h2host::layout::DISC_FILES, about 1 GB); --maps all (the default) bundles the whole disc
# and, with --mappack, the Multiplayer Map Pack (7 GB or more; docs/apps/cli/
# building.md). Going back to demo removes what all added.
#
# --no-module keeps an existing h2game.framework (the slow part: about
# 400 MB of C and several minutes of clang; rebuild it whenever the
# generator or the runtime ABI changes, or the app refuses the stamp).
#
# std for aarch64-apple-tvos (tier 3) and aarch64-apple-ios is built from
# source (-Zbuild-std) with the pinned compiler and RUSTC_BOOTSTRAP=1, which
# needs the rust-src component (`rustup component add rust-src`; Homebrew's
# rust ships it, but no prebuilt std for either). The Mac build is unaffected.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
platform=${1:?usage: build.sh tvos|ios /abs/path/to/halo2.iso [--no-module] [--maps demo|all|external] [--mappack ISO]}
shift
iso=${1:?usage: build.sh tvos|ios /abs/path/to/halo2.iso [--no-module] [--maps demo|all|external] [--mappack ISO]}
shift
case "$platform" in
  # Keep the versions in step with emit::compile's *_DEPLOYMENT_TARGET and
  # each project.yml.
  tvos) triple=aarch64-apple-tvos; export TVOS_DEPLOYMENT_TARGET=17.0 ;;
  ios) triple=aarch64-apple-ios; export IPHONEOS_DEPLOYMENT_TARGET=17.0 ;;
  *) echo "build.sh: platform must be tvos or ios, not $platform" >&2; exit 2 ;;
esac
pack_args=
maps=all
mappack=
while [ $# -gt 0 ]; do
  case "$1" in
    --no-module) pack_args=--no-module ;;
    --maps)
      maps=${2:?build.sh: --maps needs demo, all or external}
      shift ;;
    --mappack)
      mappack=${2:?build.sh: --mappack needs a path}
      shift ;;
    *) echo "build.sh: unknown argument $1" >&2; exit 2 ;;
  esac
  shift
done
case "$maps" in
  demo | all | external) ;;
  *) echo "build.sh: --maps must be demo, all or external, not $maps" >&2; exit 2 ;;
esac
if [ -n "$mappack" ]; then
  [ "$maps" = all ] || { echo "build.sh: --mappack needs --maps all" >&2; exit 2; }
  [ -f "$mappack" ] || { echo "build.sh: no map pack disc at $mappack" >&2; exit 2; }
fi
out=$root/ship/platform/$platform/build
mkdir -p "$out"
# Separate target directories: the cross build's RUSTC_BOOTSTRAP would
# otherwise invalidate the host build's artifacts, and back.
cross_target=${H2_APPLE_TARGET_DIR:-$root/target/$platform-cross}
host_target=${H2_APPLE_HOST_TARGET_DIR:-${CARGO_TARGET_DIR:-$root/target}}

# Resolve inputs before changing directories, including paths with spaces.
iso=$(cd "$(dirname "$iso")" && printf '%s/%s' "$PWD" "$(basename "$iso")")
[ -f "$iso" ] || { echo "Missing Halo 2 disc: $iso" >&2; exit 2; }
if [ -n "$mappack" ]; then
  mappack=$(cd "$(dirname "$mappack")" && printf '%s/%s' "$PWD" "$(basename "$mappack")")
fi
cd "$root"
export CARGO_INCREMENTAL=0 H2_TIER=clang
export H2_OBJ_CACHE="${H2_OBJ_CACHE:-$HOME/Library/Caches/h2recomp/obj}"
# The code-generation defaults must agree with the device at launch.
unset H2_OPT
echo "Building the $triple runtime"
RUSTC_BOOTSTRAP=1 scripts/agent-build cargo build --locked -Zbuild-std=std,panic_abort \
  --target-dir "$cross_target" --target "$triple" --release -p h2host
cp "$cross_target/$triple/release/libh2host.a" "$out/libh2host.a"

echo "Packing $maps maps and the game module"
scripts/agent-build cargo build --locked --release --target-dir "$host_target" -p h2host --example pack
"$host_target/release/examples/pack" "$iso" "$out" --platform "$platform" --maps "$maps" $pack_args

# Build a fresh device seed outside the bundle. Publish only a successful
# import, with no desktop tag store or unrelated player data.
seed=$out/bootcache/h2data
if [ -n "$mappack" ]; then
  stage=$(mktemp -d "${TMPDIR:?}/h2-mappack.XXXXXXXX")
  trap 'rm -rf "$stage"' EXIT
  "$here/pack-maps.sh" "$iso" "$mappack" "$stage"
  rm -rf "$seed"
  mkdir -p "$seed"
  mv "$stage/disk" "$seed/"
else
  rm -rf "$seed"
fi

set -- h2game.framework/h2game h2game.framework/h2game.stamp
if [ "$maps" != external ]; then set -- "$@" disc/default.xbe disc/maps/mainmenu.map; fi
for file do
  [ -s "$out/$file" ] || { echo "Missing build/$file. Rebuild without module=skip." >&2; exit 1; }
done
du -sh "$out"/* | sed 's/^/build.sh: /'
