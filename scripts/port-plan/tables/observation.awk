# The two observations have different parent offsets but one prop_state layout.
# sim-ai/src/l2.rs:161-186 bounds the record. The two bytes copied after it by
# perception.rs:857 are outside the record.
function fail(s){bad=1;print "observation: " s > "/dev/stderr";exit 1}
BEGIN{
    FS=OFS="\t";base["PropDatum"]=88;base["TrackingDatum"]=4
    src="crates/engine/sim-ai/src/l2.rs:161-186, perception.rs:844-855, 0025d690"
}
FILENAME==ARGV[1]{
    if($1=="PropState" && $2=="prop_state")active=1
    if($1=="PropState"){
        if(($3!="" && $3!=106)||($7!="" && $7!="embedded"))fail("inconsistent layout")
        $3=106;$7="embedded";$6=$6 ", " src
    }
    sizes[$1]=$3
    print > owners;next
}
{
    if(!active){print;next}
    if($1 in base){
        start=base[$1]
        if($3<start+106 && $3+$4>start){
            if($3<start || $3+$4>start+106)fail("crossing field " $1 "." $2)
            $3-=start;$7=$7 ", " $1 "+" start ", " src;$1="PropState"
            if($2~/^o[0-9a-f]+$/)$2=sprintf("unknown_0x%x",$3)
        }
    }
    if($1=="PropState"){
        if($3<0 || $3+$4>106 || $4<=0)fail("invalid field " $2)
        key=$4 FS $5 FS $6 FS $8 FS $9
        if($3 in prior && prior[$3]==key){
            split(record[$3],prev,FS)
            if($2~/^unknown_0x/)$2=prev[2]
            if(prev[2]!~/^unknown_0x/ && prev[2]!=$2)fail("conflicting names at " $3)
            $7=prev[7] ", " $7
            record[$3]=$0
            next
        }
        prior[$3]=key
        for(i=$3;i<$3+$4;i++)if(used[i]++)fail("inconsistent fields at " i)
        record[$3]=$0
        next
    }
    print
}
END{
    if(bad)exit 1
    for(i in record)print record[i]
    if(active)for(t in base)if(t in sizes){
        if(sizes[t]+0<base[t]+106)fail("short record " t)
        print t,"observation",base[t],106,"PropState","",src,"",""
    }
}
