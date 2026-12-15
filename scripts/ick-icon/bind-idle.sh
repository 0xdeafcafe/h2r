#!/bin/bash
# Apply the portrait's facial keys to the clips a spawned biped chooses.
# Use a dedicated local package and a private Studio session on 01b_spacestation.
# Usage: bind-idle.sh <render.sh output> <private package id> <map output folder>
set -euo pipefail
: "${H2_STUDIO:?select the private Studio socket}"
keys=${1:?supply the portrait directory}/source/keys.ndjson
package=${2:?supply a dedicated local package id}
out=${3:?supply an output directory outside Git}
mkdir -p "$out"
out=$(cd "$out" && pwd)
if git -C "$out" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    echo "Choose a directory outside Git for the local map." >&2
    exit 1
fi
jq -se 'length == 27 and all(.[]; .frame == 0)' "$keys" >/dev/null
graph=$(jq -nc --arg tag 'jmad:objects\characters\cortana\cortana' '{tag:$tag}')
clips=$(h2 studio anim.list "$graph" | jq -ce '
    [.animations[] | select(.type=="base" and (.name|startswith("combat:unarmed:idle:var"))) | .index]
    | select(length>0)')
for i in $(jq -r '.[]' <<< "$clips"); do
    # Leave all other tracks, including the body motion, on the original timeline.
    clip=$(h2 studio anim.read "$(jq -c --argjson i "$i" '.+{animation:$i,keys:false}' <<< "$graph")" |
        jq -ce 'select(.doc!=null) | {doc,frames}')
    jq -nr --argjson c "$clip" --slurpfile keys "$keys" --arg package "$package" '
        ("anim.keys "+({doc:$c.doc,op:"delete",from:0,to:($c.frames-1),nodes:[$keys[].node]}|tojson)),
        ($keys[] | "anim.key "+(.doc=$c.doc|tojson)),
        ("anim.save "+({doc:$c.doc,package:$package}|tojson))' | h2 studio - | tail -1
done
id=$(jq -nc --arg id "$package" '{id:$id}')
h2 studio package.check "$id" | jq -e 'if .ok then . else error(.findings|tostring) end'
h2 studio --timeout 100 package.build "$(jq -c --arg out "$out" '.+{map:"01b_spacestation",out:$out}' <<< "$id")" |
    jq -e 'select(.maps|length==1) | select(.maps[0].touched and .maps[0].problems==[])'
