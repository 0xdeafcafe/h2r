#!/bin/bash
# Normalize private Zword inputs. Never infer a class from a function label.
set -euo pipefail
export LC_ALL=C
umask 077
dir=$(cd "$(dirname "$0")" && pwd)
knowledge=$1
annotations=$2
signatures=$3
types=$4
stage=$5
jq -r -f "$dir/facts.jq" "$knowledge" > "$stage/records"
awk -f "$dir/facts.awk" "$signatures" "$types" "$dir/symbols.tsv" "$stage/records" > "$stage/facts"
{
    printf 'kind\tindex\trecord\tsize\tsource\tfield\toffset\twidth\tstorage\tcount\tof\n'
    cat "$stage/records"
} > "$stage/knowledge.tsv"
rm "$stage/records"
jq -r '.points[] | . as $point | .args[] | [$point.addr,$point.name,.name,.loc] | @tsv' "$knowledge" > "$stage/args"
awk -F '\t' '
BEGIN{OFS=FS;print "entry","point","argument","location","annotation","source"}
FILENAME==ARGV[1]{
    if($0!~/^0x[0-9a-fA-F]+,"[^"]+",/)next
    split($0,b,"\"");sub(/,$/,"",b[1]);k=tolower(substr(b[1],3))
    if(b[2]~/^[a-zA-Z0-9_:.$?@-]+$/){name[k]=b[2];line[k]=FNR}
    next
}
{ k=sprintf("%08x",$1);print k,$2,$3,$4,name[k],"h2-knowledge.json:points." $2 (line[k]?", annotations.csv:" line[k]:"") }
' "$annotations" "$stage/args" > "$stage/arguments.tsv"
rm "$stage/args"
