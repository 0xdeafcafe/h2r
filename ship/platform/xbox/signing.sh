# shellcheck shell=sh
# Sourced by device.sh and the native Xbox packager. Never initialise keys
# in a checkout, follow key symlinks or overwrite an incomplete identity.
xbox_check_signing_dir() (
  dir=$1
  while [ "$dir" != / ] && [ "${dir%/}" != "$dir" ]; do dir=${dir%/}; done
  case "$dir" in
    /*/.|*/..|/) echo "Xbox signing needs a dedicated folder" >&2; exit 2 ;;
    /*) ;;
    *) echo "Xbox signing needs an absolute folder path" >&2; exit 2 ;;
  esac
  if [ -L "$dir" ] || [ ! -d "$dir" ]; then
    echo "Choose an Xbox signing folder, not a symlink" >&2; exit 2
  fi
  cd -P "$dir" || exit 2
  [ -r . ] || { echo "Choose a readable Xbox signing folder" >&2; exit 2; }
  if git rev-parse --git-dir >/dev/null 2>&1; then
    echo "Keep Xbox signing keys outside Git checkouts" >&2; exit 2
  fi
  empty=true
  for entry in .[!.]* ..?* *; do
    if [ -L "$entry" ]; then
      echo "Xbox signing folders cannot contain symlinks" >&2; exit 2
    fi
    if [ -e "$entry" ]; then empty=false; fi
  done
  if [ "$empty" = true ]; then exit 0; fi
  for file in h2recomp.pfx h2recomp.cer cert.pem; do
    if [ ! -f "$file" ] || [ ! -s "$file" ]; then
      echo "Choose an empty folder or an existing Xbox identity with h2recomp.pfx, h2recomp.cer and cert.pem" >&2
      exit 2
    fi
  done
)
