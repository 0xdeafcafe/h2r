# shellcheck shell=bash
# Helpers for the root justfile (docs/apps/cli/building.md). Sourced by its
# recipes, from the repository root; not run on its own.
#
# Recipes take key=value arguments (`just tvos maps=all module=skip`).
# h2_args reads them into shell variables named after the key, refusing
# keys the recipe does not take:
#
#   h2_args "maps module" "$@"
#
# The inputs (`iso`, `mappack`) come from, in order: the recipe's argument,
# the justfile variable (`just iso=PATH tvos`, exported as $iso/$mappack,
# set from H2_ISO, else H2_DISC, and H2_MAPPACK), then disc/halo2.iso and
# disc/mappack.iso when they exist.

h2_die() {
  echo "just: $*" >&2
  exit 2
}

h2_args() {
  local allowed=" $1 " a key
  shift
  for a in "$@"; do
    case "$a" in
      *=*) key=${a%%=*} ;;
      *) h2_die "expected key=value, not '$a' (this recipe takes:$allowed)" ;;
    esac
    case "$allowed" in
      *" $key "*) ;;
      *) h2_die "unknown argument '$key' (this recipe takes:$allowed)" ;;
    esac
    printf -v "$key" '%s' "${a#*=}"
  done
}

# An absolute path for $1, which must exist.
h2_abs() {
  (cd "$(dirname "$1")" && printf '%s/%s\n' "$(pwd -P)" "$(basename "$1")")
}

# Sets $iso to the Halo 2 disc image's absolute path, or stops with how to
# give one.
h2_iso() {
  if [ -z "${iso:-}" ] && [ -f disc/halo2.iso ]; then
    iso=disc/halo2.iso
  fi
  if [ -z "${iso:-}" ]; then
    h2_die "no Halo 2 disc image: put yours at disc/halo2.iso (cp -c ~/Downloads/your.iso disc/halo2.iso), or pass iso=PATH, or set H2_ISO"
  fi
  [ -f "$iso" ] || h2_die "no disc image at $iso (from iso=, H2_ISO or H2_DISC)"
  iso=$(h2_abs "$iso")
}

# Sets $mappack to the Multiplayer Map Pack disc's absolute path, or to
# nothing when there is none. H2_MAPPACK=0/false/no/off means none, as it
# does for `h2 play`.
h2_mappack() {
  case "$(printf '%s' "${mappack:-}" | tr '[:upper:]' '[:lower:]')" in
    0 | false | no | off)
      mappack=
      return ;;
  esac
  if [ -z "${mappack:-}" ] && [ -f disc/mappack.iso ]; then
    mappack=disc/mappack.iso
  fi
  if [ -n "${mappack:-}" ]; then
    [ -f "$mappack" ] || h2_die "no map pack disc at $mappack (from mappack= or H2_MAPPACK)"
    mappack=$(h2_abs "$mappack")
  fi
}

# Selects one Cargo unit set for both map import and play.
h2_mac_play_args() {
  case "${profile:-play}" in
    dev | play | release) ;;
    *) h2_die "profile must be dev, play or release, not '$profile'" ;;
  esac
  play_cargo=(cargo run --profile "${profile:-play}" -p cli --bin h2)
  case "${perf:-off}" in
    on) play_cargo+=(--features perf) ;;
    off) ;;
    *) h2_die "perf must be on or off, not '$perf'" ;;
  esac
  case "${timings:-off}" in
    on) play_cargo+=(--timings) ;;
    off) play_cargo+=(-q) ;;
    *) h2_die "timings must be on or off, not '$timings'" ;;
  esac
}

# Checks maps= and module=, and fills $build_args for platform/*/build.sh.
h2_build_args() {
  build_args=()
  case "${module:-build}" in
    build) ;;
    skip) build_args+=(--no-module) ;;
    *) h2_die "module must be build or skip, not '$module'" ;;
  esac
  case "${maps:-demo}" in
    demo) if [ "${maps:-}" = demo ]; then build_args+=(--maps demo); fi ;;
    all) build_args+=(--maps all) ;;
    external)
      case "${target:-}" in
        ios|tvos) build_args+=(--maps external) ;;
        *) h2_die "maps=external requires an Apple target" ;;
      esac ;;
    *) h2_die "maps must be demo or all (also external on Apple), not '$maps'" ;;
  esac
}

# The paired physical devices for platform $1 (tvOS or iOS) that are not
# unavailable, one name per line.
h2_devices() {
  local json
  json=$(mktemp "${TMPDIR:-/tmp}/h2devices.XXXXXX")
  if xcrun devicectl list devices --quiet --json-output "$json" >/dev/null 2>&1; then
    jq -r --arg plat "$1" --arg dtype "${2:-}" --arg want "${3:-}" --arg mode "${4:-}" '
      .result.devices[]
      | (.hardwareProperties // {}) as $hw | (.connectionProperties // {}) as $conn
      | select($hw.platform == $plat and $hw.reality != "simulated")
      | select($conn.pairingState == "paired" and $conn.tunnelState != "unavailable")
      | .deviceProperties.name as $name
      | select($dtype == "" or (($hw.deviceType // "") | ascii_downcase) == $dtype)
      | select($want == "" or ($want == $name or $want == $hw.udid or $want == .identifier))
      | if $mode == "id" then (if ($hw.udid // "") != "" then $hw.udid else $name end) else $name end
    ' "$json"
  fi
  rm -f "$json"
}

# Resolve once so signing, installation and launch all address one device.
h2_device() {
  local found
  found=$(h2_devices "$1" "${2:-}" "${device:-}" id)
  case "$(printf '%s' "$found" | grep -c .)" in
    1) device=$found ;;
    0) h2_die "no paired $1 device is available${device:+ matching $device}. Connect ${2:-a device} and check xcrun devicectl list devices." ;;
    *) h2_die "more than one $1 device. Pick one with device=UDID:
$found" ;;
  esac
}

# The app's bundle id: PRODUCT_BUNDLE_IDENTIFIER from $1/Local.xcconfig when
# set there, else $2.
h2_bundle_id() {
  local id
  [ -f "$1/Local.xcconfig" ] || { printf '%s\n' "$2"; return; }
  id=$(sed -n 's/^[[:space:]]*PRODUCT_BUNDLE_IDENTIFIER[[:space:]]*=[[:space:]]*\([^[:space:]]*\).*/\1/p' "$1/Local.xcconfig" 2>/dev/null | tail -1)
  printf '%s\n' "${id:-$2}"
}

# Stops unless ship/platform/xbox is on this checkout.
h2_xbox() {
  [ -d ship/platform/xbox ] || h2_die "ship/platform/xbox is not on this checkout yet (the Xbox app is still on its branch)"
}

h2_size_warning() {
  local target=$1
  [ "${maps:-demo}" = all ] || return 0
  echo "just: maps=all bundles the whole disc${mappack:+ and the map pack}: 7 GB or more in ship/platform/$target/build, the app and on the device."
  if [ "$target" = tvos ]; then
    echo "just: on tvOS the map pack is copied into Caches, which tvOS may purge when short of space; the app copies it back at the next launch."
  fi
  if [ "$target" = xbox ]; then
    echo "just: on Xbox the map pack is copied into LocalState at the first launch (NTFS does not clone), so that launch takes longer."
  fi
  if [ "${maps:-demo}" = all ] && [ -z "${mappack:-}" ]; then
    echo "just: no map pack disc (disc/mappack.iso, mappack= or H2_MAPPACK): the disc's own maps only."
  fi
}

# Copies target/release/<bin> for each bin into $1, through a temporary file
# and a rename, so a running h2 or h2studio is never overwritten in place.
h2_install_bins() {
  local dir=$1 bin
  shift
  mkdir -p "$dir"
  for bin in "$@"; do
    cp "target/release/$bin" "$dir/.$bin.new"
    mv -f "$dir/.$bin.new" "$dir/$bin"
    echo "installed $dir/$bin"
  done
}

# Write ick.app, Studio's app for the Dock, for the h2 in $1 (macOS only):
# h2_install_app DIR [APP_DIR] [--dock]. An empty APP_DIR is ~/Applications.
h2_install_app() {
  local dir=$1 app_dir=${2:-}
  shift 2
  [ "$(uname -s)" = Darwin ] || return 0
  if ! "$dir/h2" update --help 2>/dev/null | grep -q -- --app-only; then
    h2_die "$dir/h2 is older than ick.app: run 'cargo h2 update' (or 'just update') first, then this again"
  fi
  local flags=(update --app-only --install "$dir")
  [ -n "$app_dir" ] && flags+=(--app-dir "$app_dir")
  "$dir/h2" "${flags[@]}" "$@"
}
