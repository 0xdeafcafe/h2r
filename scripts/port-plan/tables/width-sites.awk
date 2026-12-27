# The site export records memory operands only. A narrow operand on a
# widened field is an audit candidate, not proof of truncation in Rust.
BEGIN {
    FS=OFS="\t"
    print "entry","instruction","type","field","offset","access_bytes","access","rust_type","source"
}
FILENAME==ARGV[1] {
    if(FNR==1) next
    if($2 in owner && owner[$2]!=$1) exit 1
    owner[$2]=owner[$1]=$1
    next
}
FILENAME==ARGV[2] {
    if($7~/^override:widen /){
        key=$1 SUBSEP $3
        name[key]=$2;ty[key]=$5;proof[key]=$7
        for(i=$3;i<$3+$4;i++) field[$1,i]=key
    }
    next
}
FNR==1 {if($0!="entry\tinstruction\tregion\tview\toffset\twidth\taccess\ttarget")exit 1;next}
$4 in owner {
    t=owner[$4]
    for(i=$5;i<$5+$6;i++){
        if(!((t,i) in field))continue
        k=field[t,i]
        if(last[k]==FNR)continue
        last[k]=FNR
        print $1,$2,t,name[k],$5,$6,$7,ty[k],proof[k]
    }
}
