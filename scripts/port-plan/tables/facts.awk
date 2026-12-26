# Raw signatures are authoritative for spelling. A type is joined only
# through an exact layout family AND source path. Suffixes disambiguate
# duplicate record names in the knowledge export.
BEGIN {
    FS=OFS="\t"
    bytes["u8"]=bytes["i8"]=1
    bytes["u16"]=bytes["i16"]=2
    bytes["u32"]=bytes["i32"]=bytes["f32"]=4
    bytes["u64"]=bytes["i64"]=bytes["f64"]=8
}
FILENAME==ARGV[1] {
    if(FNR==1)next
    text=$4
    while(match(text,/(struct|class) [[:alnum:]_]+/)){
        id=substr(text,RSTART,RLENGTH);sub(/^.* /,"",id)
        if(!(id in sig))sig[id]=FNR
        text=substr(text,RSTART+RLENGTH)
    }
    next
}
FILENAME==ARGV[2]{if($3=="handle")rust[$2]=$1;next}
FILENAME==ARGV[3]{
    if(FNR==1 || !($1 in sig))next
    key=$3 SUBSEP $4
    symbol[key]=$1;owner[key]=($1 in rust?rust[$1]:$2)
    crate[key]=$5;side[key]=$6
    next
}
{
    path=$5;sub(/:[0-9]+$/,"",path);sub(/^crates\/[a-z-]+\//,"",path)
    key=$3 SUBSEP path
    if(!(key in symbol) && $1=="structs"){
        base=$3;sub(/_.*/,"",base);key=base SUBSEP path
    }
    if(!(key in symbol))next
    t=owner[key];id=symbol[key];s=$5 ", h2-knowledge.json:" $1 "[" $2 "], signatures.tsv:" sig[id]
    if($6==""){
        if(t in span && span[t]!=$4){print "conflicting knowledge spans for " t >"/dev/stderr";exit 1}
        span[t]=$4
        print "owner",t,id,$4,crate[key],side[key],s
        next
    }
    ty=$9;count=$10
    if(ty=="datum")ty="u32"
    if(ty~/^(ref|block|bytes|data|struct)$/){ty="u8";count=$8}
    if(!(ty in bytes) || count*bytes[ty]!=$8 || $7<0 || $7+$8>$4 || $6!~/^[a-zA-Z_][a-zA-Z_0-9]*$/)next
    if(count>1)ty="[" ty "; " count "]"
    ptr=""
    if((t=="ObjectHeaderDatum" && $6=="body") || (t=="ObjectDatum" && $6~/^(next_sibling|first_child|parent|next_root)$/))ptr="ObjectDatum"
    if(t=="ActorDatum" && $6=="unit")ptr="UnitDatum"
    if(t=="UnitDatum" && $6=="actor")ptr="ActorDatum"
    print "field",t,$6,$7,$8,ty,ptr,s
}
