#!/bin/bash
# Usage: sites.sh EXPORT TABLES. Inputs must come from the same export.
set -euo pipefail
export LC_ALL=C
umask 077
export_dir=$1
out=$2
(cd "$export_dir" && cksum index.tsv view_fields.tsv) | cmp - "$out/export.cksum" || {
    echo "Regenerate tables for this export before counting sites" >&2
    exit 1
}
stage=$(mktemp -d "$out/.sites.XXXXXXXX")
awk -F '\t' -v out="$stage" '
BEGIN {OFS=FS}
function fail(s){print FILENAME ":" FNR ": " s > "/dev/stderr"; failed=1;exit 1}
FILENAME==ARGV[1]{
    if(FNR==1 && ($1!="type"||$2!="original"))fail("invalid owners")
    if(FNR>1){
        if($2 in owner && owner[$2]!=$1)fail("ambiguous owner")
        owner[$2]=$1;owner[$1]=$1
    }
    next
}
FILENAME==ARGV[2]{
    if(FNR==1 && ($3!="offset"||$4!="width"))fail("invalid fields")
    if(FNR>1)width[$1,$3]=$4
    next
}
FNR==1 {
    if($0!="entry\tinstruction\tregion\tview\toffset\twidth\taccess\ttarget")fail("invalid site header")
    next
}
NF!=8 || $8!~/^[01]$/ || $7!~/^(r|w|rw)$/ || $6!~/^[0-9]+$/ {fail("invalid site")}
$8==1 && $3=="object" {
    total++
    if($4==""){noView++;next}
    if(!($4 in owner)){unknown++;unplaced[$4]++;next}
    t=owner[$4];seen[t]++
    if(!( (t,$5) in width)){missing[t]++;noField++;next}
    if(width[t,$5]!=$6){wrong[t]++;mismatch++;next}
    matched[t]++;covered++
}
END {
    if(failed || !total)exit 1
    for(t in seen)print t,seen[t],matched[t]+0,missing[t]+0,wrong[t]+0 >(out "/rows")
    for(v in unplaced)print v,unplaced[v] >(out "/unplaced")
    print "target_object_sites","matched","no_view","unknown_owner","no_field","wrong_width"
    print total,covered+0,noView+0,unknown+0,noField+0,mismatch+0
}' "$out/owners.tsv" "$out/fields.tsv" "$export_dir/region_sites.tsv" > "$stage/object-coverage.tsv"
touch "$stage/rows" "$stage/unplaced"
{
    printf 'type\tsites\tmatched\tno_field\twrong_width\n'
    sort -k2,2nr -k1,1 "$stage/rows"
} > "$stage/object-ranked.tsv"
{
    printf 'view\tsites\n'
    sort -k2,2nr -k1,1 "$stage/unplaced"
} > "$stage/unplaced.tsv"
awk -f "$(dirname "$0")/width-sites.awk" "$out/owners.tsv" "$out/fields.tsv" "$export_dir/region_sites.tsv" > "$stage/width-review.tsv"
cat "$stage/object-coverage.tsv"
mv "$stage"/*.tsv "$out/"
rm "$stage/rows" "$stage/unplaced"
rmdir "$stage"
