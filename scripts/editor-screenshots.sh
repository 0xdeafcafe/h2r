#!/usr/bin/env bash
# Renders the pictures of Studio in the docs (docs/apps/studio/editor.md,
# docs/apps/studio/editor/headless-screenshots.md and the crate README) with
# h2studio's headless --screenshot mode against your own disc image, and
# writes them to docs/images/editor/. No window opens and the game does not
# run.
#
#   scripts/editor-screenshots.sh                  use disc/halo2.iso
#   scripts/editor-screenshots.sh --disc <iso>     use another image
#   scripts/editor-screenshots.sh --only <name>    render one shot
#   scripts/editor-screenshots.sh --out <dir>      write somewhere else
#
# Every shot renders at 1600x1000 points at scale 2 (3200x2000 pixels).
# Whole-window shots and crops of the 3D view become JPEGs (macOS `sips`,
# quality 82, at most 1600 wide); crops of panels, menus and tooltips stay
# PNG at full resolution so their text reads. The steps (--do), crops
# (--crop) and numbered callouts (--callout) are h2studio's own flags;
# crates/apps/studio/src/script.rs describes the targets. Run a shot by hand
# with H2_EDITOR_PROBE=1 to list the windows and widgets it can aim at.
# A shot that fails (a target no longer drawn) is named and skipped, its old
# picture left as it is, and the script exits 1 at its end.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

usage() {
  cat <<'EOF'
Usage: scripts/editor-screenshots.sh [--disc <iso>] [--only <name>] [--out <dir>]

  --disc <iso>    the disc image (default: $H2_DISC, else disc/halo2.iso)
  --only <name>   render only this shot (e.g. window), or several,
                  comma-separated
  --out <dir>     where to write (default: docs/images/editor)
  -h, --help      show this help
EOF
}

disc="${H2_DISC:-$root/disc/halo2.iso}"
only=""
out="$root/docs/images/editor"
while (($# > 0)); do
  case "$1" in
    --disc)
      disc="$2"
      shift 2
      ;;
    --only)
      only="$2"
      shift 2
      ;;
    --out)
      out="$2"
      shift 2
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      usage >&2
      exit 2
      ;;
  esac
done

if [[ ! -f "$disc" ]]; then
  echo "no disc image at $disc (set H2_DISC or pass --disc)" >&2
  exit 1
fi
disc="$(cd "$(dirname "$disc")" && pwd)/$(basename "$disc")"
if ! command -v sips >/dev/null; then
  echo "needs macOS sips to scale and compress the shots" >&2
  exit 1
fi

mkdir -p "$out"
scratch="$(mktemp -d "${TMPDIR:-/tmp}/editor-screenshots.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT

cargo build --release -p studio
bin="${CARGO_TARGET_DIR:-$root/target}/release/h2studio"

# Run from the scratch folder with the discs linked into it, so the paths
# the shots show are short (disc/halo2.iso, data/maps).
mkdir -p "$scratch/disc"
ln -s "$disc" "$scratch/disc/halo2.iso"
render() {
  local png
  png="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
  (cd "$scratch" && "$bin" --disc disc/halo2.iso --data data --size 1600x1000 --scale 2 \
    --screenshot "$png" "${@:2}" >/dev/null)
}

wanted() {
  [[ -z "$only" || ",$only," == *",$1,"* ]]
}

# The shots that did not render.
failed=()
miss() {
  echo "failed: $1" >&2
  failed+=("$1")
}

# shot <name> <h2studio flags...>: the whole window, or a crop of the 3D
# view, as a JPEG at most 1600 wide.
shot() {
  local name="$1"
  shift
  wanted "$name" || return 0
  local png="$scratch/$name.png"
  render "$png" "$@" || {
    miss "$name"
    return 0
  }
  sips -s format jpeg -s formatOptions 82 -Z 1600 "$png" --out "$out/$name.jpg" >/dev/null
  echo "wrote $out/$name.jpg"
}

# detail <name> <h2studio flags with --crop...>: a crop of panels, menus or
# tooltips, as a PNG at full resolution.
detail() {
  local name="$1"
  shift
  wanted "$name" || return 0
  render "$scratch/$name.png" "$@" || {
    miss "$name"
    return 0
  }
  mv "$scratch/$name.png" "$out/$name.png"
  echo "wrote $out/$name.png"
}

# The layout's regions, numbered.
regions=(
  --callout 'win:##menu-row=1' --callout 'win:##studio-bar=2' --callout 'win:###pane-world-level=3'
  --callout 'win:###screen-world=4' --callout 'win:###pane-world-properties=5' --callout 'win:###pane-window-console=6'
  --callout 'win:##status-row=7'
)
# The Console starts put away: its tab at the foot slides it out, and its pin
# docks it.
console='click ##edge-row>###edge-console; click ##console-Pin'
# Ascension with a weapon spawn selected and in view.
asc=(--pick ascension --select netgameequipment:0 --focus --camera 40,35,25)
# A menu and its title, as the menu row writes it (FILE).
menu() { echo "--crop" "##menu-row>$1" "--crop" "win:##Popup"; }

# The window: a multiplayer map framed, nothing selected.
shot window --pick ascension
# The window's regions, numbered.
shot layout-regions "${asc[@]}" --do "$console" "${regions[@]}"
# A menu, cropped to it.
detail menu-view "${asc[@]}" --do 'click ##menu-row>VIEW; hover ###menu-frame-all' $(menu VIEW)

if ((${#failed[@]} > 0)); then
  echo "${#failed[@]} not rendered: ${failed[*]}" >&2
  exit 1
fi
