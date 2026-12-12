#!/usr/bin/env bash
# Renders the README's game and Studio screenshots (docs/images/readme/) from your
# own disc image. For each level it starts a headless `h2 serve` that writes
# frames off-screen (H2_BOOT_GFX), waits for gameplay through the agent API,
# lets the level settle, requests a frame and converts it to a JPEG (macOS
# `sips`). No window opens. It never builds: pass the image you built.
#
#   scripts/readme-screenshots.sh --only studio --editor target/release/h2-editor [--disc <iso>]
#   scripts/readme-screenshots.sh --out-image <image dir> [--disc <iso>]
#       [--only <name>[,<name>]] [--dest <dir>] [--settle <seconds>]
#
# Shots (name = file name without .jpg; level = H2_LEVEL):
#   coagulation, zanzibar, midship   fixed views in widescreen
#   oldmombasa-4x      03a_oldmombasa
#   deltaapproach-4x   05a_deltaapproach
#   ascension-4x       ascension
#   clankers-4x        ascension, a Clanker plays the local seat
#   firefight-4x       the Firefight probe map on Coagulation, Elites vs a Clanker
#   forge-4x           the Forge monitor over Ascension
#   siege-4x           the Siege script on Zanzibar, a Clanker attacking
#   superbounce-4x     the Superbounce script on Ascension, a bounce under way
# The last five are staged by scripts/readme-scenes.sh (its header says how
# each starts); they need jq and `h2 rules build`, and keep the HUD on where
# it is the point (forge, siege, superbounce).
#
# The fixed views render at 2560x1440, the others at 4x. H2_OPT=2 must match the
# image's build. Use `h2` from $H2 or $PATH, with jq and Python 3.
# The frames come from a scratch folder that is deleted on exit. The JPEGs
# supply fallback art to scripts/readme-art.sh when a level has no clip
# from scripts/readme-video.sh. Commit documentation shots only under
# docs/images/** (Git LFS), as described in CONTRIBUTING.md.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

usage() {
  cat <<'EOT'
Usage: scripts/readme-screenshots.sh --only studio [--editor <path>] [--disc <iso>] [--dest <dir>]
       scripts/readme-screenshots.sh --out-image <dir> [--disc <iso>] [--only <names>]
                                     [--dest <dir>] [--settle <seconds>]

  --out-image <dir>  the image you built for `h2 serve` (game shots only)
  --disc <iso>       the disc image (default: $H2_DISC, else disc/halo2.iso)
  --only <names>     comma-separated game shots (default: all game shots)
                     or studio alone
  --editor <path>    Studio executable (default: h2-editor on PATH)
  --dest <dir>       where to write (default: docs/images/readme)
  --settle <s>       seconds of gameplay before the frame is taken (default 20)
  -h, --help         show this help
EOT
}

disc="${H2_DISC:-$root/disc/halo2.iso}"
image=""
editor="h2-editor"
only=""
dest="$root/docs/images/readme"
settle=20
while (($# > 0)); do
  case "$1" in
    --out-image) image="$2"; shift 2 ;;
    --disc) disc="$2"; shift 2 ;;
    --editor) editor="$2"; shift 2 ;;
    --only) only="$2"; shift 2 ;;
    --dest) dest="$2"; shift 2 ;;
    --settle) settle="$2"; shift 2 ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done

if [[ ! -f "$disc" ]]; then
  echo "no disc image at $disc (set H2_DISC or pass --disc)" >&2
  exit 1
fi
disc="$(cd "$(dirname "$disc")" && pwd)/$(basename "$disc")"
mkdir -p "$dest"
# Short names: the agent socket path must fit in SUN_LEN (104 bytes).
scratch="$(mktemp -d "${TMPDIR:-/tmp}/rs.XXXXXX")"
serve_pid=""
cleanup() {
  if [[ -n "$serve_pid" ]]; then
    kill "$serve_pid" 2>/dev/null || true
    wait "$serve_pid" 2>/dev/null || true
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT

command -v jq >/dev/null || { echo "needs jq (brew install jq)" >&2; exit 1; }
command -v python3 >/dev/null || { echo "needs Python 3" >&2; exit 1; }

wait_for_agent() {
  # Wait for creation of the socket, or for the game to exit.
  python3 - "$1" "$serve_pid" <<'PYWAIT'
import os, select, sys, time
sock, pid = sys.argv[1:]
queue = select.kqueue()
directory = os.open(os.path.dirname(sock), os.O_RDONLY)
queue.control([
    select.kevent(directory, filter=select.KQ_FILTER_VNODE,
                  flags=select.KQ_EV_ADD | select.KQ_EV_CLEAR, fflags=select.KQ_NOTE_WRITE),
    select.kevent(int(pid), filter=select.KQ_FILTER_PROC,
                  flags=select.KQ_EV_ADD, fflags=select.KQ_NOTE_EXIT),
], 0)
end = time.monotonic() + 600
while not os.path.exists(sock):
    events = queue.control(None, 2, max(0, end - time.monotonic()))
    if not events or any(e.filter == select.KQ_FILTER_PROC for e in events):
        sys.exit("no agent socket")
PYWAIT
}

# Open one level in a private workspace. Only the final image goes into Git.
if [[ "$only" == studio ]]; then
  export H2_STUDIO="$scratch/editor.sock" H2_DATA="$scratch/data"
  # Run from scratch so Studio does not auto-import a checkout's disc/ folder.
  editor="$(command -v "$editor")" || { echo "pass --editor with the path to h2-editor" >&2; exit 1; }
  [[ "$editor" = /* ]] || editor="$PWD/$editor"
  "${H2:-h2}" tags extract "$disc" --maps 03a_oldmombasa --out "$H2_DATA/tags"
  (
    cd "$scratch"
    unset H2_DISC
    exec "$editor" --serve --disc "$disc" --data "$H2_DATA" --socket "$H2_STUDIO"
  ) >"$scratch/editor.log" 2>&1 &
  serve_pid=$!
  wait_for_agent "$H2_STUDIO" || { tail -20 "$scratch/editor.log" >&2; exit 1; }
  # Start indexing while the level loads. The first draw selects World.
  studio_call() {
    "$editor" call "$@" --timeout 600
  }
  studio_call workspace.status '{}' >/dev/null
  studio_call shell.open '{"map":"03a_oldmombasa"}' >/dev/null
  capture="$(jq -nc --arg out "$scratch/studio.png" '{out:$out, size:[1600,1000], frames:8}')"
  studio_call shell.capture "$(jq -nc --arg out "$scratch/start.png" '{out:$out, size:[1200,800], frames:2}')" >/dev/null
  tag='jmad:objects\vehicles\warthog\warthog'
  studio_call shell.open "$(jq -nc --arg tag "$tag" '{tag:$tag}')" | jq -e '.tab.front' >/dev/null
  studio_call chain.open "$(jq -nc --arg address "tag:$tag" '{address:$address}')" | jq -e '.link' >/dev/null
  studio_call shell.capture "$capture" | jq -e '.path' >/dev/null
  studio_call chain.get | jq -e --arg address "tag:$tag" '.bench.address == $address' >/dev/null
  cp "$scratch/studio.png" "$dest/studio.png"
  echo "wrote $dest/studio.png"
  exit 0
fi

if [[ -z "$image" || ! -d "$image" ]]; then
  echo "pass the built image with --out-image <dir>" >&2
  exit 1
fi
image="$(cd "$image" && pwd)"
command -v sips >/dev/null || { echo "needs macOS sips to convert the frames" >&2; exit 1; }
h2="${H2:-h2}"
command -v "$h2" >/dev/null || { echo "no h2 on PATH (set H2 or cargo install)" >&2; exit 1; }

. "$root/scripts/readme-scenes.sh"

# The scene helpers' view of the agent API.
agent() { "$h2" agent --timeout 610 --socket "$1" "${@:2}"; }
agent_wait() { agent "$1" wait "$2" 600000; }

wanted() {
  [[ -z "$only" || ",$only," == *",$1,"* ]]
}

# shot <name> <level> [prep act hud view]
shot() {
  local name="$1" level="$2" prep="${3:-}" act="${4:-}" hud="${5:-0}" view="${6:-}" nav=1
  wanted "$name" || return 0
  local gfx="$scratch/$name" sock="$scratch/$name.sock"
  local options=() size=2560x1920
  if [[ -n "$view" ]]; then
    size=2560x1440
    nav=0
    options=(--no-import --no-mappack --no-halo1 --no-halo3)
  fi
  mkdir -p "$gfx"
  echo "$name: starting $level at $size"
  env H2_OPT=2 H2_LEVEL="$level" H2_RESOLUTION="$size" H2_TIER=clang \
    H2_BOTS_NAV_AUTO="$nav" H2_BOOT_GFX="$gfx" H2_BOOT_GFX_EVERY=never \
    "$h2" serve "$disc" --out "$image" --socket "$sock" --data "$scratch/data-$name" \
    ${options[@]+"${options[@]}"} >"$scratch/$name.log" 2>&1 &
  serve_pid=$!
  wait_for_agent "$sock" || { tail -20 "$scratch/$name.log" >&2; exit 1; }
  agent_wait "$sock" '{"phase":"gameplay","map_ticks":30}' >/dev/null
  if [[ -n "$prep" ]]; then "prep_$prep" "$sock"; fi
  sleep "$settle"
  if [[ -n "$prep$act" && "$hud" != 1 ]]; then agent "$sock" cheat.set '{"name":"hide_hud","value":true}' >/dev/null; fi
  # What the scene stages starts here; a few seconds later the frame shows it.
  if [[ -n "$act" ]]; then "act_$act" "$sock"; sleep 4; fi
  if [[ -n "$view" ]]; then agent "$sock" render.view "$view" >/dev/null; fi
  local frame
  frame="$(agent "$sock" render.capture '{}' | jq -er .path)"
  sips -s format jpeg -s formatOptions 87 "$frame" --out "$dest/$name.jpg" >/dev/null
  echo "wrote $dest/$name.jpg (from $(basename "$frame"))"
  kill "$serve_pid" 2>/dev/null || true
  wait "$serve_pid" 2>/dev/null || true
  serve_pid=""
}

# Fixed spectator cameras keep the composition independent of the player spawn.
shot coagulation coagulation "" "" 0 '{"eye":[39,-57,5],"yaw":5.10,"pitch":-0.10,"fov":88}'
shot zanzibar zanzibar "" "" 0 '{"eye":[10.83,34.7,-1.82],"yaw":4.4,"pitch":0.09,"fov":75}'
shot midship midship "" "" 0 '{"eye":[-8,5,3],"yaw":5.79,"pitch":-0.06,"fov":90}'
shot oldmombasa-4x 03a_oldmombasa
shot deltaapproach-4x 05a_deltaapproach
shot ascension-4x ascension
for ((n = 0; n < ${#scene_names[@]}; n++)); do
  shot "${scene_names[n]}-4x" "${scene_levels[n]}" "${scene_preps[n]}" "${scene_acts[n]}" "${scene_huds[n]}"
done
