#!/usr/bin/env bash
# Renders the editor guide's screenshots (docs/apps/studio/guide/editor-guide.md) with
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
# Variants and packages are saved under a scratch data root, never your own.
# A shot that fails (a target no longer drawn) is named and skipped, its old
# picture left as it is, and the script exits 1 at its end.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

usage() {
  cat <<'EOF'
Usage: scripts/editor-screenshots.sh [--disc <iso>] [--only <name>] [--out <dir>]

  --disc <iso>    the disc image (default: $H2_DISC, else disc/halo2.iso)
  --only <name>   render only this shot (e.g. scenario-weapon); several,
                  comma-separated, share one scratch data root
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

## Starting and the layout

# A disc open: its levels in the toolbar's Open a level, none open yet.
detail maps-list --do 'click ##studio-bar>##bar-maps' --crop '##studio-bar>##bar-maps' --crop 'win:##Popup'
# The window: a multiplayer map framed, nothing selected.
shot window --pick ascension
# The window's regions, numbered.
shot layout-regions "${asc[@]}" --do "$console" "${regions[@]}"
# Dragging Properties by its title onto Level: where it would dock.
shot layout-drag "${asc[@]}" \
  --do 'move pane-world-properties>###properties; down; move win:###pane-world-level; wait 8'
# Dropped there, it is a tab beside Level.
shot layout-docked "${asc[@]}" \
  --do 'move pane-world-properties>###properties; down; move win:###pane-world-level; wait 8; up'
# View > Layout > Reset layout puts it back.
shot layout-reset "${asc[@]}" \
  --do 'move pane-world-properties>###properties; down; move win:###pane-world-level; wait 8; up; click ##menu-row>VIEW; hover ###menu-group-layout; hover ###menu-reset-layout'
# The menus.
detail menu-file "${asc[@]}" --do 'click ##menu-row>FILE; hover ###menu-save' $(menu FILE)
detail menu-edit "${asc[@]}" --nudge 0,0,0.5 --do 'click ##menu-row>EDIT; hover ###menu-allow-growth' \
  $(menu EDIT) --crop 'win:##Tooltip'
detail menu-view "${asc[@]}" --do 'click ##menu-row>VIEW; hover ###menu-frame-all' $(menu VIEW)

## Scenario

# Level: a group open, the search, a thing's menu and a group's.
detail outliner-open --pick ascension --do 'click pane-world-level>###netgame_equipment' --crop 'win:###pane-world-level'
detail outliner-filter --pick ascension \
  --do 'click pane-world-level>##find-in-level; type sniper' --crop 'win:###pane-world-level'
detail outliner-menu "${asc[@]}" \
  --do 'rclick pane-world-level>###place:netgame_equipment:0' \
  --crop 'win:###pane-world-level' --crop 'win:##Popup' --crop-height 420
detail outliner-add --pick ascension --do 'rclick pane-world-level>###netgame_equipment' \
  --crop 'win:###pane-world-level' --crop 'win:##Popup' --crop-height 330
# Edit > Delete with nothing selected says why it is off.
detail delete-refused --pick ascension --do 'click ##menu-row>EDIT; hover ###menu-delete' \
  $(menu EDIT) --crop 'win:##Tooltip'
# Properties for each kind of placement.
detail inspector-equipment "${asc[@]}" --crop 'win:###pane-world-properties' --crop-height 360
detail inspector-spawn --pick ascension --select startinglocations:0 --crop 'win:###pane-world-properties' --crop-height 330
detail inspector-flag --pick ascension --select netgameflags:0 --crop 'win:###pane-world-properties' --crop-height 300
detail inspector-vehicle --pick 03a_oldmombasa --select vehicles:0 --crop 'win:###pane-world-properties' --crop-height 330
detail inspector-scenery --pick ascension --select scenery:0 --crop 'win:###pane-world-properties' --crop-height 330
# What a field does, on hovering its name.
detail inspector-field-help "${asc[@]}" --do 'hover pane-world-properties>###placed-respawn-time-name' \
  --crop 'win:###pane-world-properties' --crop 'win:##Tooltip' --crop-height 300
# The gizmo, moving and rotating: each tool's button, as its key (G, R) would
# start moving or turning the selection.
move='click strip-world>##move'
near=(--pick ascension --select netgameequipment:0 --focus --camera 40,30,10)
shot gizmo-move "${near[@]}" --do "$move" --crop 'win:###screen-world'
shot gizmo-rotate "${near[@]}" --do 'click strip-world>##rotate' --crop 'win:###screen-world'
# The same weapon spawn after a move of two units (gizmo-move is before).
shot move-after "${near[@]}" --nudge 2,0,0 --do "$move" --crop 'win:###screen-world'
# Undo in the Edit menu, then the Console after it.
detail undo-menu "${asc[@]}" --nudge 2,0,0 --do 'click ##menu-row>EDIT; hover ###menu-undo' $(menu EDIT)
detail undo-log "${asc[@]}" --nudge 2,0,0 --do "$console; click ##menu-row>EDIT; click ###menu-undo" \
  --crop 'win:###pane-window-console' --crop-height 100
# Unsaved changes, asked on quit.
shot unsaved-prompt "${asc[@]}" --dialog unsaved
# A weapon spawn selected, with the move gizmo.
shot scenario-weapon --pick coagulation --select netgameequipment:3 --focus --camera 40,30,22 --do "$move"
# More maps.
shot scenario-lockout --pick lockout --select netgameequipment:0 --focus --camera 40,35,25
shot scenario-zanzibar --pick zanzibar --select vehicles:0 --focus --camera 220,25,30
shot scenario-midship --pick midship --select netgameflags:0 --focus --camera 30,30,30
shot scenario-headlong --pick headlong --select vehicles:0 --focus --camera 140,30,30
shot scenario-beavercreek --pick beavercreek --select netgameequipment:0 --focus --camera 60,35,28

## Halo 1

h1="${H1_ISO:-$(dirname "$disc")/halo1.iso}"
if [[ -f "$h1" ]]; then
  ln -s "$(cd "$(dirname "$h1")" && pwd)/$(basename "$h1")" "$scratch/disc/halo1.iso"
  h1=disc/halo1.iso
  # Open a level's Halo 1 tab.
  detail maps-groups --halo1 "$h1" --do 'click ##studio-bar>##bar-maps; click ##Popup>Halo 1###here-tabs' \
    --crop '##studio-bar>##bar-maps' --crop 'win:##Popup'
  # A Halo 1 map, read-only.
  shot halo1-map --halo1 "$h1" --halo1-map bloodgulch --select startinglocations:0 --focus --camera 40,35,40
  detail halo1-banner --halo1 "$h1" --halo1-map bloodgulch --crop 'win:###bench-scenario' --crop-height 260
fi

## HUD

# Lockout's Master Chief HUD with the shield meter selected.
shot hud-masterchief --hud-map lockout --hud masterchief

if ((${#failed[@]} > 0)); then
  echo "${#failed[@]} not rendered: ${failed[*]}" >&2
  exit 1
fi
