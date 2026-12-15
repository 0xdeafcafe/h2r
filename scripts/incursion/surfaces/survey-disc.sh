#!/bin/bash
# Run in the source root against a private Studio already serving its own clean data directory.
set -euo pipefail
filters=$(cd "$(dirname "$0")" && pwd)
d=${1:?supply a new survey output directory}
mkdir -p "$d"
[[ ! -e "$d/maps.json" && ! -e "$d/surveys" ]] || { echo "Use a fresh survey directory" >&2; exit 1; }
: "${H2_DISC:?Set H2_DISC to the local game disc image}"
: "${SURVEY_SOCKET:?Set SURVEY_SOCKET to a clean private Studio session}"
editor=${H2_EDITOR:-target/debug/h2-editor}
scratch=$(mktemp -d "$TMPDIR/map-study.XXXXXXXX")
studio_survey_call(){ "$editor" call --socket "$SURVEY_SOCKET" "$@"; }
studio_survey_call session.status '{}' > "$scratch/identity.json"
jq -e 'all(.docs[]; .open==false and .dirty==false)' "$scratch/identity.json" >/dev/null
studio_survey_call session.methods '{}' > "$scratch/methods.json"
jq -e 'any(.[]; .name=="geometry.survey" and .status=="ready")' "$scratch/methods.json" >/dev/null
studio_survey_call source.open "$(jq -nc --arg path "$H2_DISC" '{path:$path}')" > "$scratch/source.json"
studio_survey_call source.maps '{}' > "$scratch/maps.json"
mkdir -p "$d/surveys/halo2"
cp "$scratch/maps.json" "$d/maps.json"
jq -r '.map_entries[]|select(.group=="campaign" or .group=="multiplayer")|.map' "$d/maps.json" | while read -r m; do
  [[ $m =~ ^[a-zA-Z0-9_]+$ ]] || exit 1
  q=$(jq -nc --arg map "$m" '{map:$map}')
  studio_survey_call doc.open "$q" > "$scratch/$m.log"
  studio_survey_call geometry.survey "$q" > "$scratch/$m.json"
  jq -e --arg m "$m" '.map==$m and (.materials|type=="array") and .failed==0 and .truncated==false and .bsp==null' "$scratch/$m.json" >/dev/null
  mv "$scratch/$m.json" "$d/surveys/halo2/$m.json"
done
studio_survey_call doc.close '{"doc":"map"}'
bash "$filters/normalize.sh" "$d"
