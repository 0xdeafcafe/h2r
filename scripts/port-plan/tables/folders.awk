# Folder choices never change package ownership. First match within the crate wins.
BEGIN {FS=OFS="\t"}
function fail(msg){print FILENAME ":" FNR ": " msg > "/dev/stderr";exit 1}
FILENAME==ARGV[1] {
    if(FNR==1){if($0!="crate\tpattern\tfolder")fail("invalid folder header"); next}
    if(NF!=3 || !$1 || !$2 || $3!~/^[a-z][a-z0-9_]*$/ || $3~/^(shared|common|misc|utils|mod|self|crate|super)$/)fail("invalid folder rule")
    count[$1]++; key=$1 SUBSEP count[$1]
    pattern[key]=$2; folder[key]=$3; line[key]=FNR; next
}
FNR==1 {
    if($0!="module\tcrate\tside\tevidence" && $0!="module\tcrate\tside\tevidence\tfolder")fail("invalid module header")
    print $1,$2,$3,$4,"folder";next
}
{
    if(NF<4 || NF>5 || seen[$1]++)fail("invalid module row")
    sub(/, tables\/folders.tsv:[0-9]+$/,"",$4)
    name=$1;sub(/^.*:/,"",name)
    dest=""
    for(i=1;i<=count[$2];i++){
        key=$2 SUBSEP i
        if(name ~ pattern[key]){dest=folder[key];$4=$4 ", tables/folders.tsv:" line[key];break}
    }
    print $1,$2,$3,$4,dest
}
