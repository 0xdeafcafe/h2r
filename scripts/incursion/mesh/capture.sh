#!/bin/bash
# H2_STUDIO must point at an already running private, offline Ick session.
set -euo pipefail
: "${H2_STUDIO:?provide the private Ick socket}"
out=${1:?output directory}
h2=${H2_BIN:-h2}
mkdir "$out"
"$h2" studio session.methods '{"prefix":"director.","brief":true}' |
  jq -e 'any(.[]; .name=="director.incursion" and .status=="ready")' >/dev/null
for kind in freight landing shore; do
  for scale in compact wide; do
    for exit in tunnel pass; do
      request=$(jq -nc --arg k "$kind" --arg s "$scale" --arg e "$exit" \
        '{action:"geometry",index:1,design:{kind:$k,scale:$s,exit:$e,side:"north",approach:"split"}}')
      "$h2" studio director.incursion "$request" > "$out/$kind-$scale-$exit.json"
    done
  done
done
