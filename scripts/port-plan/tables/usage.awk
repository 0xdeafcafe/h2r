# Join a frozen usage export to the generated tables. This is a report only.
# An inferred pointer is not evidence that an address is safe to dereference.
BEGIN {
    FS=OFS="\t"
    print "type","offset","width","sites","status","owner","field","pointee","evidence"
}
function fail(s){print "usage: " s > "/dev/stderr";exit 1}
FILENAME==ARGV[1]{
    if(NF!=8)fail("owner schema")
    if(FNR==1)next
    if($2 in alias && alias[$2]!=$1)fail("ambiguous alias " $2)
    alias[$2]=$1;known[$1]=1
    if($7=="device")device[$1]=1
    next
}
FILENAME==ARGV[2]{
    if(NF!=9)fail("field schema")
    if(FNR==1)next
    k=$1 SUBSEP $3 SUBSEP $4
    if(k in name)fail("ambiguous field " $1 "." $2)
    name[k]=$2;ptr[k]=$6;src[k]=$7
    next
}
FILENAME==ARGV[3]{
    if(FNR==1){
        if($0!="type\tfield\toffset\twidth\treads\twrites\tpointee\tstatus\tfunctions")fail("usage header")
        next
    }
    if(NF!=9 || $3!~/^-?[0-9]+$/ || $4!~/^[1-9][0-9]*$/ || $5!~/^[0-9]+$/ || $6!~/^[0-9]+$/)fail("row " FNR)
    t=($1 in known?$1:alias[$1])
    k=t SUBSEP $3 SUBSEP $4
    status=$8;fieldName=pointee=evidence=""
    if(t in device)status="device"
    else if(status=="declared from usage"){
        if(!(k in name))status="unresolved"
        else{
            fieldName=name[k];pointee=ptr[k];evidence=src[k]
            status="matched"
            if($7!="" && pointee!="" && $7!=pointee && alias[$7]!=pointee)status="pointer disagreement"
        }
    }
    print $1,$3,$4,$5+$6,status,t,fieldName,pointee,evidence
}
