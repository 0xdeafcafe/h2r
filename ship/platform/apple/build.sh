#!/bin/sh
# Fills ship/platform/<tvos|ios>/build/ for that Xcode project (docs/apps/h2host/tvos.md,
# docs/apps/h2host/ios.md):
#
#   ship/platform/apple/build.sh tvos|ios /abs/path/to/disc/halo2.iso [--no-module]
#       [--maps demo|all|external] [--mappack ISO] [--halo1 ISO] [--halo3 ISO]
#
#   build/libh2host.a        the runtime (crates/apps/h2host), cross-compiled
#   build/h2game.framework   the game, lifted, emitted and compiled for the device
#   build/disc/              the disc files (the whole game by default)
#   build/bootcache/         the XBE's analysis, so the first launch skips it
#   build/bootcache/h2data/  with --maps all: the selected Map Pack offers,
#                            Halo 1 levels and Halo 3 multiplayer levels,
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
platform=${1:?usage: build.sh tvos|ios /abs/path/to/halo2.iso [--no-module] [--maps demo|all|external] [--mappack ISO] [--halo1 ISO] [--halo3 ISO]}
shift
iso=${1:?usage: build.sh tvos|ios /abs/path/to/halo2.iso [--no-module] [--maps demo|all|external] [--mappack ISO] [--halo1 ISO] [--halo3 ISO]}
shift
case "$platform" in
  # Keep the versions in step with emit::compile's *_DEPLOYMENT_TARGET and
  # each project.yml.
  tvos) triple=aarch64-apple-tvos; export TVOS_DEPLOYMENT_TARGET=17.0 ;;
  ios) triple=aarch64-apple-ios; export IPHONEOS_DEPLOYMENT_TARGET=17.0 ;;
  *) echo "build.sh: platform must be tvos or ios, not $platform" >&2; exit 2 ;;
esac
# shellcheck source=ship/platform/device-content.sh
. "$here/../device-content.sh"
device_build_args "$platform" "$@"
out=$root/ship/platform/$platform/build
mkdir -p "$out"
# Separate target directories: the cross build's RUSTC_BOOTSTRAP would
# otherwise invalidate the host build's artifacts, and back.
cross_target=${H2_APPLE_TARGET_DIR:-$root/target/$platform-cross}
host_target=${H2_APPLE_HOST_TARGET_DIR:-${CARGO_TARGET_DIR:-$root/target}}

# Resolve inputs before changing directories, including paths with spaces.
iso=$(device_disc "$iso")
cd "$root"
bash ship/platform/device-assets.sh "$platform"
export CARGO_INCREMENTAL=0 H2_TIER=clang
export H2_OBJ_CACHE="${H2_OBJ_CACHE:-$HOME/Library/Caches/h2recomp/obj}"
# The code-generation defaults must agree with the device at launch.
unset H2_OPT
echo "Building the $triple runtime"
RUSTC_BOOTSTRAP=1 scripts/agent-build cargo build --locked -Zbuild-std=std,panic_abort \
  --target-dir "$cross_target" --target "$triple" --release -p h2host
cp "$cross_target/$triple/release/libh2host.a" "$out/libh2host.a"

echo "Packing $maps maps and the game module"
scripts/agent-build cargo build --locked --release --target-dir "$host_target" -p device-pack
"$host_target/release/device-pack" "$iso" "$out" --platform "$platform" --maps "$maps" $pack_args

"$here/../pack-content.sh" "$root" "$host_target" "$out/bootcache/h2data" "$iso" "$mappack" "$halo1" "$halo3" "$customdata" "$custom"

set -- h2game.framework/h2game h2game.framework/h2game.stamp
if [ "$maps" != external ]; then set -- "$@" disc/default.xbe disc/maps/mainmenu.map; fi
for file do
  [ -s "$out/$file" ] || { echo "Missing build/$file. Rebuild without module=skip." >&2; exit 1; }
done
du -sh "$out"/* | sed 's/^/build.sh: /'
