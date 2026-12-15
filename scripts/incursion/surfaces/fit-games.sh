#!/bin/bash
# Six independent material studies. Re-run as the three Studio inventories fill.
set -euo pipefail
export LC_ALL=C
filters=$(cd "$(dirname "$0")" && pwd)
root=$(cd "${1:?supply the directory with haloN-inventory.json and haloN/*.json}" && pwd)
work=$(mktemp -d "$TMPDIR/incursion-full.XXXXXXXX")
go build -o "$work/train" "$filters/train.go"
cd "$root"
shopt -s nullglob
mkdir -p surfaces
incomplete=0
for game in halo1 halo2 halo3; do
  inventory="$game-inventory.json"
  problem=""
  if [[ ! -s "$inventory" ]]; then
    problem="missing inventory"
  elif ! jq -es --arg g "$game" '
      length==1 and (.[0] | type=="array" and length>0 and
      all(.[]; (.game==null or .game==$g) and (.mode=="sp" or .mode=="mp") and
        ((has("custom")|not) or (.custom|type=="boolean")) and
        (.map | type=="string" and test("^[a-zA-Z0-9_-]+$") and
         ((test("^halo[123]_")|not) or startswith($g+"_")))) and
      (length==(unique_by(.map|ascii_downcase|ltrimstr($g+"_"))|length)))
    ' "$inventory" >/dev/null; then
    problem="invalid inventory or duplicate map"
  fi
  if [[ -z "$problem" ]]; then
    jq -c 'sort_by(.map)[] | {map,mode,status,reason,source,custom:(.custom//false),
      materials:(.materials//.material_count),area,triangles}' "$inventory" > "$work/entries"
    for file in "$game"/*.json; do
      name=${file##*/}
      if ! jq -se --arg m "${name%.json}" 'any(.[]; .map==$m)' "$work/entries" >/dev/null; then
        problem="unlisted survey $file"
        break
      fi
    done
  fi
  if [[ -n "$problem" ]]; then
    echo "$inventory: $problem" >&2
    : > "$work/entries"
  fi
  for mode in sp mp; do
    dest="surfaces/$game/$mode"
    batch="$work/$game/$mode"
    mkdir -p "$batch/replay" "$dest"
    : > "$batch/game.jsonl"
    : > "$batch/maps"
    jq -rc --arg m "$mode" 'select(.mode==$m)' "$work/entries" > "$batch/inventory"
    while IFS= read -r row; do
      map=$(jq -r '.map' <<< "$row")
      file="$game/$map.json"
      issue=""
      status_name=$(jq -r 'if .custom then "custom" else .status end' <<< "$row")
      if [[ "$status_name" == nonplayable || "$status_name" == custom ]]; then
        jq -c '.+{included:false}' <<< "$row" >> "$batch/maps"
        continue
      elif [[ "$status_name" != ok ]]; then
        issue="inventory status is not ok"
      elif [[ ! -s "$file" ]]; then
        issue="missing survey"
      elif ! jq -es --arg m "$map" --arg game "$game" --argjson row "$row" '
         length==1 and (.[0] | .map==$m and (.game==null or .game==$game) and
         (.mode==null or .mode==$row.mode) and has("bsp") and .bsp==null and .failed==0 and
         .truncated==false and (.area|type=="number" and isfinite and .>0) and
         ($row.materials==null or $row.materials==(.materials|length)) and
         ($row.triangles==null or $row.triangles==([.materials[].triangles]|add)) and
         ($row.area==null or ((.area-$row.area)|fabs)<=.area*0.000001) and
         (.materials | type=="array" and length>0 and
           (length==(unique_by(.shader|ascii_downcase|gsub("\\\\";"/"))|length)) and
           all(.[]; (.shader|type=="string" and length>0) and
             (.area|type=="number" and isfinite and .>=0) and
             (.triangles|type=="number" and isfinite and .>0 and .==floor) and
             (.share|type=="number" and isfinite and .>=0 and .<=1.000001)) and
           (((map(.share)|add)-1)|fabs)<0.000001))
         ' "$file" >/dev/null ||
         ! jq -c --arg mode "$mode" -f "$filters/normalize.jq" "$file" > "$batch/rows"; then
        issue="invalid survey"
      fi
      if [[ -n "$issue" ]]; then
        echo "$game/$mode/$map: $issue" >&2
        jq -c --arg issue "$issue" '.+{included:false,issue:$issue}' <<< "$row" >> "$batch/maps"
        continue
      fi
      jq -c --slurpfile rows "$batch/rows" --argjson row "$row" '{
        map,source:$row.source,status:"ok",included:true,area,materials:(.materials|length),retained:($rows|length),
        retained_area:([$rows[].area]|add//0),unknown:([$rows[]|select(.faction=="unknown")]|length)
      }' "$file" >> "$batch/maps"
      cat "$batch/rows" >> "$batch/game.jsonl"
    done < "$batch/inventory"
    jq -s --arg game "$game" --arg mode "$mode" --arg problem "$problem" '
      map(select(.custom)|.map) as $custom |
      map(select(.status!="nonplayable" and (.custom|not))) as $playable |
      {game:$game,mode:$mode,expected:($playable|length),included:(map(select(.included))|length),
       nonplayable:(length-($playable|length)-($custom|length)),
       custom:($custom|length),custom_maps:$custom,
       complete:(length>0 and all($playable[];.included)),maps:.}
      + (if $problem!="" then {reason:$problem} elif length==0 then {reason:"no inventory entries for mode"} else {} end)
    ' "$batch/maps" > "$batch/coverage.json"
    if ! jq -e '.complete' "$batch/coverage.json" >/dev/null; then
      incomplete=1
      echo "$game/$mode: incomplete coverage" >&2
    fi
    (
      cd "$batch"
      "$work/train" -game "$game" -mode "$mode" -save cells.json > train.log
      (cd replay && "$work/train" -game "$game" -mode "$mode" -replay ../cells.json >/dev/null)
      cmp profile.json replay/profile.json
      jq -c --slurpfile c coverage.json '{
         game,mode,complete:$c[0].complete,expected:$c[0].expected,included:$c[0].included,nonplayable:$c[0].nonplayable,
         custom:$c[0].custom,custom_maps:$c[0].custom_maps,
         available,counts,held_out,test_game,support,direct_context_groups,unsupported_holdout_cells
      }' profile.json >> "$work/summary"
    )
    for file in game.jsonl coverage.json profile.json cells.json train.log; do
      cp "$batch/$file" "$dest/$file.tmp"
      mv "$dest/$file.tmp" "$dest/$file"
    done
  done
done
jq -s . "$work/summary" > surfaces/summary.json.tmp
mv surfaces/summary.json.tmp surfaces/summary.json
cat surfaces/summary.json
exit "$incomplete"
