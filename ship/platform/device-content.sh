# shellcheck shell=sh
# shellcheck disable=SC2034 # pack_args is returned to Apple and Xbox callers.
# Shared by Apple, Xbox and Quest build scripts (sh and zsh).
# Resolve relative disc paths before changing directories.
device_disc() {
  [ -f "$1" ] || { echo "build.sh: missing disc at $1" >&2; return 2; }
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s/%s\n' "$PWD" "$1" ;;
  esac
}

device_build_args() {
  device_target=$1
  shift
  maps=all
  pack_args=
  mappack=
  halo1=
  halo3=
  customdata=
  custom=
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --no-module)
        [ "$device_target" != quest ] || { echo "Quest requires its native module" >&2; return 2; }
        pack_args=--no-module ;;
      --maps) maps=${2:?--maps needs a selection}; shift ;;
      --mappack) mappack=$(device_disc "${2:?--mappack needs a path}"); shift ;;
      --halo1) halo1=$(device_disc "${2:?--halo1 needs a path}"); shift ;;
      --halo3) halo3=$(device_disc "${2:?--halo3 needs a path}"); shift ;;
      --custom-data)
        customdata=${2:?--custom-data needs the data root}
        case "$customdata" in /*) ;; *) echo "build.sh: --custom-data needs an absolute path" >&2; return 2 ;; esac
        shift ;;
      --custom) custom=${2:?--custom needs map names}; shift ;;
      *) echo "build.sh: unknown argument $1" >&2; return 2 ;;
    esac
    shift
  done
  case "$maps:$device_target" in
    all:*) ;;
    demo:*|external:ios|external:tvos)
      if [ -n "$mappack$halo1$halo3$custom" ]; then
        echo "build.sh: --mappack, --halo1, --halo3 and --custom require --maps all" >&2
        return 2
      fi ;;
    *) echo "build.sh: invalid --maps $maps for $device_target" >&2; return 2 ;;
  esac
  if [ -n "$custom" ] && [ -z "$customdata" ]; then
    echo "build.sh: --custom needs --custom-data" >&2
    return 2
  fi
}
