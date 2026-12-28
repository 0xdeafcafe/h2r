#!/usr/bin/env bash
# Captures six seconds of HUD-less gameplay per level from your own disc.
# h2 serve renders off-screen into scratch, and the agent API waits for
# gameplay, hides the HUD and queues a timed controller move. No window opens.
#
#   scripts/readme-video.sh --out-image <dir> [--disc <iso>]
#       [--only <name>[,<name>]] [--dest <dir>] [--settle <seconds>]
#       [--size WxH] [--scale 2-6] [--store <data dir>]
#
# Clips are one frame per tick (30 fps): display frames between scenes
# are not captured into clip slots (docs/engine/frame-scene/frame-scene.md, section 7).
# The image must be built with the same H2_OPT (default 2).
# Requires h2 (or $H2), jq and a GPU. Pass --dest to keep the frame folders
# somewhere else, then pass that directory to scripts/readme-art.sh --frames.
# Commit only the final documentation media under docs/images/** (Git LFS).
#
# Scenes: oldmombasa, deltaapproach, ascension (campaign and multiplayer
# levels with a stick pan and walk), then the staged scenes of
# scripts/readme-scenes.sh: clankers, firefight, forge, siege, superbounce
# (its header says how each starts and what moves).
#
# Mix scenes play one game's level with other games' parts, as the README's
# "Mix and match" section runs them. They need Halo 1 and Halo 3 already
# imported: each boots on an APFS clone of --store (default: $H2_DATA, else
# the data root of `h2 play`), with no import, and a settings file holding
# only the scene's game.sandbox keys (docs/games/h1/asset-store.md, "Settings").
#
#   scene             level            settings
#   mix-oldmombasa    03a_oldmombasa   game.sandbox=halo1, campaign=halo1
#   mix-cartographer  halo1_b30             characters=halo2, campaign.weapons=halo3
#   mix-guardian      halo3_guardian   hud=halo1, gameplay=halo1
#   mix-coagulation   coagulation      vehicles=halo3, weapons=halo1
#
# daynight: the README's lead picture. Coagulation from the fixed view of
# readme-screenshots.sh's coagulation.jpg, under Lighting Dynamic, with the
# clock (render.sun: time and speed) running one whole day through the
# clip, from 06:00 back to 06:00, so the loop has no seam.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
. "$root/scripts/readme-scenes.sh"
mix_names=(mix-oldmombasa mix-cartographer mix-guardian mix-coagulation)
mix_levels=(03a_oldmombasa halo1_b30 halo3_guardian coagulation)
mix_sets=(
  "game.sandbox=halo1 game.sandbox.campaign=halo1 game.sandbox.physics=halo1"
  "game.sandbox.characters=halo2 game.sandbox.campaign.weapons=halo3"
  "game.sandbox.hud=halo1 game.sandbox.gameplay=halo1 game.sandbox.physics=halo1"
  "game.sandbox.vehicles=halo3 game.sandbox.weapons=halo1"
)
names=(oldmombasa deltaapproach ascension "${scene_names[@]}" "${mix_names[@]}")
levels=(03a_oldmombasa 05a_deltaapproach ascension "${scene_levels[@]}" "${mix_levels[@]}")
preps=("" "" "" "${scene_preps[@]}" "" "" "" "")
acts=("" "" "" "${scene_acts[@]}" "" "" "" "")
drives=(pad pad pad "${scene_drives[@]}" pad pad pad pad)
huds=(0 0 0 "${scene_huds[@]}" 1 1 1 1)
sets=("" "" "" "${scene_names[@]/*/}" "${mix_sets[@]}")
stores=(0 0 0 "${scene_names[@]/*/0}" 1 1 1 1)
views=("" "" "" "${scene_names[@]/*/}" "" "" "" "")
# The lead picture: the same view as coagulation.jpg, the player's own
# graphics settings for a dynamic sky, and a day in the clip.
coagulation_view='{"eye":[39,-57,5],"yaw":5.10,"pitch":-0.10,"fov":88}'
names+=(daynight)
levels+=(coagulation)
preps+=("")
acts+=(daynight)
drives+=(none)
huds+=(0)
sets+=("graphics.lighting=dynamic graphics.clouds=on graphics.glamour=on graphics.reflections=full graphics.sun_glare=on graphics.lod_distance=highest graphics.texture_filtering=16x graphics.anti_aliasing=edge")
stores+=(1)
views+=("$coagulation_view")
clip_ticks=180

usage() {
  cat <<'EOT'
Usage: scripts/readme-video.sh --out-image <dir> [--disc <iso>] [--only <names>]
                               [--dest <dir>] [--settle <seconds>]
                               [--size WxH] [--scale 2-6] [--store <dir>]

  --out-image <dir>  game image built with the same H2_OPT (default: 2), required
  --disc <iso>       your disc image (default: $H2_DISC, else disc/halo2.iso)
  --only <names>     comma-separated names (oldmombasa, deltaapproach, ascension,
                     clankers, firefight, forge, siege, superbounce,
                     mix-oldmombasa, mix-cartographer, mix-guardian, mix-coagulation,
                     daynight)
  --dest <dir>       where to save frame folders (default: docs/images/readme/frames)
  --settle <s>       gameplay seconds before the move (default: 20)
  --size WxH        exact crop and output size, e.g. 3840x2160
  --scale 2-6       render scale (default: $H2_RENDER_SCALE or enough for --size, at least 2)
  --store <dir>      data root with Halo 1 and Halo 3 imported, cloned for the mix scenes
                     (default: $H2_DATA, else the data root of `h2 play`)
EOT
}

fail() { echo "$*" >&2; exit 1; }

image=""
disc="${H2_DISC:-$root/disc/halo2.iso}"
only=""
dest="$root/docs/images/readme/frames"
settle=20
scale="${H2_RENDER_SCALE:-}"
fps=30
size=""
store="${H2_DATA:-$HOME/Library/Application Support/h2recomp/data}"
while (($# > 0)); do
  case "$1" in
    --out-image) image="${2:?--out-image needs a directory}"; shift 2 ;;
    --disc) disc="${2:?--disc needs an ISO path}"; shift 2 ;;
    --only) only="${2:?--only needs a list of levels}"; shift 2 ;;
    --dest) dest="${2:?--dest needs a directory}"; shift 2 ;;
    --settle) settle="${2:?--settle needs seconds}"; shift 2 ;;
    --scale) scale="${2:?--scale needs a render scale}"; shift 2 ;;
    --size) size="${2:?--size needs WxH}"; shift 2 ;;
    --store) store="${2:?--store needs a data directory}"; shift 2 ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done

[[ -n "$image" && -d "$image" ]] || fail "pass the built image with --out-image <dir>"
[[ -f "$disc" ]] || fail "no disc image at $disc (set H2_DISC or pass --disc)"
required_scale=2
if [[ -n "$size" ]]; then
  [[ "$size" =~ ^([1-9][0-9]{0,3})x([1-9][0-9]{0,3})$ ]] || fail "--size must be WxH"
  width="${BASH_REMATCH[1]}" height="${BASH_REMATCH[2]}"
  while ((width > 640 * required_scale || height > 480 * required_scale)); do
    ((required_scale += 1))
  done
  ((required_scale <= 6)) || fail "--size must fit the 3840x2880 view at scale 6"
fi
scale="${scale:-$required_scale}"
[[ "$scale" =~ ^[2-6]$ ]] || fail "--scale must be an integer from 2 to 6"
((scale >= required_scale)) || fail "--size needs a render scale of at least $required_scale"
[[ "$settle" =~ ^[0-9]+([.][0-9]+)?$ ]] || fail "--settle must be a nonnegative number of seconds"
if [[ -n "$only" ]]; then
  IFS=, read -r -a requested <<< "$only"
  for name in "${requested[@]}"; do
    [[ " ${names[*]} " == *" $name "* && -n "$name" ]] || fail "unknown level: $name"
  done
fi

h2="$(command -v "${H2:-h2}")" || fail "no h2 on PATH (set H2 or install the CLI)"
h2="$(cd "$(dirname "$h2")" && pwd)/$(basename "$h2")"
command -v jq >/dev/null || fail "needs jq (brew install jq)"
disc="$(cd "$(dirname "$disc")" && pwd)/$(basename "$disc")"
image="$(cd "$image" && pwd)"
settle_ticks="$(jq -n --argjson seconds "$settle" '($seconds * 30) | round')"
features="${H2_FEATURES:-}"

mkdir -p "$dest"
# Stage the raw PNGs outside the checkout until the clip is complete.
scratch="$(mktemp -d "${TMPDIR:?set TMPDIR to a scratch directory}/rv.XXXXXX")"
serve_pid=""
serve_log=""
staging=""
clip_dir=""
stop_serve() {
  if [[ -n "$serve_pid" ]]; then
    kill "$serve_pid" 2>/dev/null || true
    wait "$serve_pid" 2>/dev/null || true
    serve_pid=""
  fi
}

cleanup() {
  local status=$?
  stop_serve
  if ((status != 0)) && [[ -f "$serve_log" ]]; then tail -20 "$serve_log" >&2; fi
  if [[ -n "$staging" ]]; then
    if [[ -e "$staging/previous" && ! -e "$clip_dir" ]]; then
      mv "$staging/previous" "$clip_dir" || {
        echo "previous clip saved at $staging/previous" >&2
        staging=""
      }
    fi
    if [[ -n "$staging" ]]; then rm -rf "$staging"; fi
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

agent() {
  # The Unix socket path must fit in sun_path, even when TMPDIR is long.
  (cd "$scratch" && "$h2" agent --socket "$1" --timeout 1810 "${@:2}")
}

# session.wait answers TIMEOUT after at most 600 s, so a long wait (a level
# intro while the bots build nav meshes) is retried in 600 s slices for up
# to 30 minutes.
agent_wait() {
  local socket="$1" until="$2" slice out
  for ((slice = 0; slice < 3; slice++)); do
    if out="$(agent "$socket" wait "$until" 600000 2>&1)"; then
      printf '%s\n' "$out"
      return 0
    fi
    grep -q 'timed out before the condition held' <<< "$out" || { printf '%s\n' "$out" >&2; return 1; }
  done
  printf '%s\n' "$out" >&2
  return 1
}

# act_daynight <socket> <clip ticks>: the clock runs one day (24 clock
# hours) in the clip's ticks, so its last frame leads back into its first.
# The clip starts about two seconds after this call, near 06:00.
act_daynight() {
  local speed
  speed="$(jq -n --argjson ticks "$2" '24 / ($ticks / 30)')"
  agent "$1" render.sun "$(jq -cn --argjson speed "$speed" \
    '(6 - 2 * $speed) as $t | {time: (if $t < 0 then $t + 24 else $t end), speed: $speed}')" >/dev/null
}

capture() {
  local name="$1" level="$2" prep="$3" act="$4" drive="$5" hud="$6" set="$7" clone="$8" view="$9"
  local gfx="$scratch/$1" socket="$1.sock" nav=0 kv
  # A day takes the longest clip a capture allows (10 s).
  local clip_ticks="$clip_ticks"
  [[ "$name" == daynight ]] && clip_ticks=300
  local clip_frames=$((clip_ticks * fps / 30))
  local -a options=(--no-mappack --no-halo1 --no-halo3)
  local i ready map tick start_tick capture_tick params queued armed clip_id result recorded
  # A Clanker playing the seat needs the level's nav mesh, built on the way in.
  [[ "$drive" == bot ]] && nav=1
  serve_log="$scratch/$name.log"
  mkdir "$gfx"
  if [[ "$clone" == 1 ]]; then
    # A mix scene: the imported stores, cloned, with no import.
    [[ -d "$store/tags/halo1" && -d "$store/tags/halo3" ]] ||
      fail "$name: no Halo 1 and Halo 3 import in $store (pass --store)"
    cp -cR "$store" "$scratch/data-$name"
    options=(--no-import --no-mappack)
  fi
  if [[ -n "$set" ]]; then
    # Only the scene's own settings.
    mkdir "$scratch/settings-$name"
    for kv in $set; do
      "$h2" settings --data "$scratch/settings-$name" set "$kv" >/dev/null
    done
    options+=(--settings "$scratch/settings-$name")
  fi
  echo "$name: starting $level at ${scale}x, $fps fps${size:+, $size output}"
  (
    cd "$scratch"
    unset H2_RESOLUTION
    if [[ -n "$size" ]]; then export H2_RESOLUTION="$size"; fi
    exec env H2_OPT="${H2_OPT:-2}" H2_LEVEL="$level" H2_RENDER_SCALE="$scale" H2_FPS="$fps" \
      H2_FEATURES="$features" H2_BOTS_NAV_AUTO="$nav" \
      H2_BOOT_GFX="$gfx" H2_BOOT_GFX_EVERY=never H2_BOOT_GFX_LIGHTING_AB=0 \
      H2_BOOT_GFX_SHADOWS=0 H2_BOOT_GFX_BETWEEN=0 \
      "$h2" serve "$disc" --out "$image" --socket "$socket" \
      --data "$scratch/data-$name" "${options[@]}"
  ) >"$serve_log" 2>&1 &
  serve_pid=$!

  for ((i = 0; i < 600; i++)); do
    [[ -S "$scratch/$socket" ]] && break
    kill -0 "$serve_pid" 2>/dev/null || fail "$name: serve exited before it opened the agent socket"
    sleep 1
  done
  [[ -S "$scratch/$socket" ]] || fail "$name: timed out waiting for the agent socket"

  ready="$(agent_wait "$socket" '{"phase":"gameplay","map_ticks":30}')"
  map="$(jq -er '.at.map' <<< "$ready")"
  if [[ -n "$prep" ]]; then
    scene_map=""
    "prep_$prep" "$socket"
    [[ -z "$scene_map" ]] || map="$scene_map"
  fi
  agent_wait "$socket" "$(jq -cn --arg map "$map" --argjson ticks "$settle_ticks" \
    '{phase:"gameplay", $map, $ticks}')" >/dev/null
  if [[ "$hud" != 1 ]]; then agent "$socket" cheat.set '{"name":"hide_hud","value":true}' >/dev/null; fi
  if [[ -n "$view" ]]; then agent "$socket" render.view "$view" >/dev/null; fi
  # What the scene stages starts here, so it is under way when the clip is.
  if [[ -n "$act" ]]; then "act_$act" "$socket" "$clip_ticks"; fi
  tick="$(agent "$socket" status | jq -er '.at.tick')"
  start_tick=$((tick + 60))
  capture_tick="$start_tick"
  armed="$(agent "$socket" render.capture_clip "$(jq -cn --argjson tick "$capture_tick" \
    --argjson ticks "$clip_ticks" --argjson fps "$fps" '{$tick, $ticks, $fps}')")"
  clip_id="$(jq -ce '{id}' <<< "$armed")"

  if [[ "$drive" == pad ]]; then
    # One stick sample per game tick. The cosine ramps occupy the first and
    # last second, with a steady pan and walk in between. The Forge scene
    # presses A twice, to pick an aimed thing up and put it down.
    params="$(jq -cn --argjson start "$start_tick" --argjson count "$clip_ticks" --arg name "$name" '
      {at_tick:$start, steps:[range($count) as $i |
        ([$i, $count - 1 - $i, 30] | min) as $ramp |
        ((1 - (($ramp / 30 * 3.141592653589793) | cos)) / 2) as $ease |
        {left:[0, $ease * 0.34], right:[$ease * 0.32, 0], ticks:1}
        + (if $name == "forge" and ($i == 60 or $i == 120) then {buttons:["a"]} else {} end)]}')"
    queued="$(agent "$socket" input.pad "$params")"
    jq -e --argjson count "$clip_ticks" '.open and .queued == $count' <<< "$queued" >/dev/null \
      || fail "$name: player one's pad is not open or the move was not queued"
  fi

  # The renderer permits two guest frames in flight. Give the last
  # capture and its replays time to drain before querying the PNG writer.
  agent_wait "$socket" "$(jq -cn --arg map "$map" \
    --argjson tick "$((capture_tick + clip_ticks + 3))" '{phase:"gameplay", $map, $tick}')" \
    >/dev/null
  # The PNGs are written on their own thread, which can trail the game.
  for ((i = 0; i < 300; i++)); do
    result="$(agent "$socket" render.capture_clip.status "$clip_id")" || break
    jq -e '.written == .frames' <<< "$result" >/dev/null && break
    sleep 1
  done
  if [[ -z "${result:-}" ]] ||
     ! jq -e --argjson count "$clip_frames" '.written == $count and .frames == $count' \
       <<< "$result" >/dev/null; then
    agent "$socket" render.stats >&2 || true
    fail "$name: expected $clip_frames display frames at $fps fps"
  fi
  recorded="$(jq -er '.path' <<< "$result")"
  stop_serve

  clip_dir="$dest/$name"
  staging="$(mktemp -d "$dest/.$name.XXXXXX")"
  mv "$recorded" "$staging/clip"
  jq -n --argjson fps "$fps" '{$fps}' > "$staging/clip/capture.json"
  # Replace the clip only once all of its frames are ready to publish.
  if [[ -e "$clip_dir" ]]; then mv "$clip_dir" "$staging/previous"; fi
  mv "$staging/clip" "$clip_dir"
  rm -rf "$staging"
  staging=""
  rm -rf "$gfx" "$scratch/data-$name" "$scratch/settings-$name"
  echo "wrote $dest/$name ($clip_frames frames at $fps fps)"
}

for ((i = 0; i < ${#names[@]}; i++)); do
  if [[ -z "$only" || ",$only," == *",${names[i]},"* ]]; then
    capture "${names[i]}" "${levels[i]}" "${preps[i]}" "${acts[i]}" "${drives[i]}" "${huds[i]}" \
      "${sets[i]}" "${stores[i]}" "${views[i]}"
  fi
done
