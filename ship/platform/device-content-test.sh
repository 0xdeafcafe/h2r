#!/bin/sh
# Exercise the platform import routes with synthetic discs and a fake host.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# Neither host tool should make a Mac build the desktop game or fast tier.
for helper in device-pack map-pack; do
  graph=$(python3 "$here/../../scripts/crate-graph.py" closure "$helper" --default)
  if printf '%s\n' "$graph" | grep -E '[[:space:]](app|boot|cli|game|h2host|native-render|clif)([[:space:]]|$)'; then
    echo "Unexpected game dependency in $helper" >&2
    exit 1
  fi
done
scratch=$(mktemp -d "${TMPDIR:?}/device-content.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
repo="$scratch/example repo"
host="$repo/target dir"
seed=$repo/bootcache/h2data
mkdir -p "$repo/scripts" "$host/release" "$repo/discs"
h2="$repo/discs/Halo 2.iso"
h1="$repo/discs/Halo 1.iso"
h3="$repo/discs/Halo 3.iso"
mp="$repo/discs/Map Pack.iso"
touch "$h1" "$h2" "$h3" "$mp"
cat > "$repo/scripts/agent-build" <<'BUILD'
#!/bin/sh
set -eu
[ "$1 $2 $3 $4" = 'cargo build --locked --release' ]
echo "$*" >> "$LOG"
BUILD
cat > "$host/release/device-mappack" <<'MAPPACK'
#!/bin/sh
set -eu
[ "$1" = "$DISCS/Map Pack.iso" ] && [ "$2" = "$H2_DATA" ] && [ "$2" != "$PLAYER" ] || exit 3
cd "$2"
mkdir -p "disk/Partition1/TDATA/4D530064/\$c/offer"
echo map > "disk/Partition1/TDATA/4D530064/\$c/offer/example.map"
touch disk/save
MAPPACK
chmod +x "$host/release/device-mappack"
cat > "$host/release/h2" <<'IMPORT'
#!/bin/sh
set -eu
echo "$*" >> "$LOG"
[ "$H2_DATA" != "$PLAYER" ]
[ "$H2_DISC" = "$DISCS/Halo 2.iso" ]
cd "$H2_DATA"
touch settings.toml
case "$1 $2" in
  'tags extract')
    [ "$3" = "$H2_DISC" ] && [ "$4 $5" = '--no-h2x --out' ] && [ "$6" = "$H2_DATA/tags" ] || exit 4
    mkdir -p tags/tags tags/raw tags/maps
    echo 'h2 tag repository' > tags/repo.txt
    echo tags > tags/extract.toml
    touch tags/unrelated ;;
  'import halo1'|'import halo3')
    [ -f tags/extract.toml ] && [ "$4" = --data ] && [ "$5" = "$H2_DATA" ] || exit 5
    mkdir -p "tags/$2/levels" "tags/tags/$2"
    echo revision > "tags/$2/revision"
    echo source > "tags/$2/sources.txt"
    echo level > "tags/$2/levels/one.toml"
    echo digest > "tags/$2/index"
    touch "tags/$2/import.log"
    if [ "$2" = halo1 ]; then
      [ "$3" = "$DISCS/Halo 1.iso" ] && [ "$6" = --disc ] && [ "$7" = "$H2_DISC" ] &&
        [ "$8" = --ce ] && [ -d "$9" ] && [ "${10}" = --no-cards ] || exit 6
      mkdir -p campaigns/halo1/cards h1 game-variants
      touch campaigns/halo1/cards/a10.png h1/weapon-glyphs.h1wg 'game-variants/Halo 1 Rally.h2variant' game-variants/player.h2variant
    else
      [ "$3" = "$DISCS/Halo 3.iso" ] && [ "$#" = 5 ] || exit 7
      mkdir -p lightmaps/example-bsp0 materials/example-bsp0 h3
      touch materials/example-bsp0/textures.h2tp lightmaps/example-bsp0/transport.h2gi h3/weapon-glyphs.h3wg
    fi
    if [ "${FAIL:-}" = empty ]; then : > "tags/$2/revision"; fi
    [ "${FAIL:-}" != "$2" ] || exit 8 ;;
  *) exit 9 ;;
esac
IMPORT
chmod +x "$repo/scripts/agent-build" "$host/release/h2"
export LOG="$scratch/log" DISCS="$repo/discs" PLAYER="$scratch/desktop"
export H2_DATA="$PLAYER"
mkdir "$PLAYER"
echo private > "$PLAYER/settings.toml"
pack() { "$here/pack-content.sh" "$repo" "$host" "$seed" "$h2" "$@"; }
# shellcheck disable=SC2016 # These expressions run in the target shell.
for shell in sh zsh; do
  "$shell" -ec '. "$1"; device_build_args quest --halo3 "$2" --mappack "$3" --maps all --halo1 "$4"; [ "$maps" = all ] && [ "$halo3" = "$2" ] && [ "$mappack" = "$3" ] && [ "$halo1" = "$4" ]' \
    test "$here/device-content.sh" "$h3" "$mp" "$h1"
  if "$shell" -ec '. "$1"; device_build_args quest --maps demo --halo1 "$2"' test "$here/device-content.sh" "$h1" 2>/dev/null; then exit 1; fi
done
pack "$mp" "$h1" "$h3"
grep -Eq '^v1 [0-9a-f]{32} halo1 halo3$' "$seed/device-imports"
grep -q -- '-p h2-tools --bin h2-tools' "$LOG"
for name in "disk/Partition1/TDATA/4D530064/\$c/offer/example.map" tags/repo.txt tags/extract.toml tags/halo1/index tags/halo3/index \
    campaigns/halo1/cards/a10.png 'game-variants/Halo 1 Rally.h2variant' h1/weapon-glyphs.h1wg h3/weapon-glyphs.h3wg \
    materials/example-bsp0/textures.h2tp lightmaps/example-bsp0/transport.h2gi; do
  [ -f "$seed/$name" ] || { echo "Missing $name" >&2; exit 1; }
done
for name in disk/save tags/unrelated settings.toml tags/halo1/import.log game-variants/player.h2variant; do
  [ ! -e "$seed/$name" ]
done
receipt=$(cat "$seed/device-imports")
for failure in halo3 empty; do
  if (export FAIL="$failure"; pack '' '' "$h3" 2>/dev/null); then exit 1; fi
done
[ "$receipt" = "$(cat "$seed/device-imports")" ]
pack '' '' "$h3"
grep -Eq '^v1 [0-9a-f]{32} halo3$' "$seed/device-imports"
[ ! -e "$seed/tags/halo1" ] && [ ! -e "$seed/disk" ] && [ ! -e "$seed/h1" ] || exit 1
: > "$LOG"
pack "$mp" '' ''
grep -q -- '-p map-pack --bin device-mappack' "$LOG"
if grep -Eq -- '-p cli|h2-tools' "$LOG"; then exit 1; fi
[ ! -e "$seed/tags" ] && [ ! -e "$seed/device-imports" ] || exit 1
pack '' '' ''
[ ! -e "$seed" ]
seed=$repo/Incoming/h2data
pack '' "$h1" ''
grep -Eq '^v1 [0-9a-f]{32} halo1$' "$seed/device-imports"
[ "$(cat "$PLAYER/settings.toml")" = private ]
echo 'Device import packaging passed'
