# Bind by declaration and source path. Never match an array by stride alone.
function fail(s){bad=1; print "datum: " s > "/dev/stderr";exit 1}
function bind(r,t,file,bytes,capacity,crate,proof){
    type[r]=t; path[r]="crates/engine/" crate "/src/" file ".rs"
    size[t]=bytes; limit[t]=capacity; dest[t]=crate; evidence[t]=proof
}
function ai(r,t,file,bytes,capacity) {
    bind(r,t,file_root file,bytes,capacity,"sim-ai","crates/engine/sim-ai/src/records/" file ".rs:1, crates/engine/sim-ai/src/limits.rs:87-104")
}
function field(t,name,pos,w,ty,src,   j,k){
    if(name !~ /^[a-zA-Z_][a-zA-Z0-9_]*$/ || pos<0 || w<1 || pos+w>size[t])fail(t "." name)
    k=t SUBSEP name
    if(k in rows)fail("duplicate " name)
    for(j=pos;j<pos+w;j++)if(used[t,j]++)fail("overlap " t "." name)
    rows[k]=t OFS name OFS pos OFS w OFS ty OFS "" OFS src OFS "" OFS ""
}
BEGIN {
    FS=OFS="\t"; owners=out "/owners";fields=out "/fields"
    file_root="records/"
    ai("CommandScript","CommandScriptDatum","command_script",212,40)
    ai("CsRecord","JointCommandScriptDatum","cs_record",140,10)
    ai("Swarm","SwarmDatum","swarm",52,32)
    ai("Squad","SquadDatum","squad",152,335)
    ai("SquadGroup","SquadGroupDatum","squad_group",56,100)
    ai("Flock","FlockDatum","flock",40,10)
    ai("FiringSet","DynamicFiringPointDatum","firing_set",1156,15)
    ai("Joint","JointStateDatum","joint",188,20)
    ai("Vocalisation","VocalizationRecordDatum","vocalisation",84,15)
    ai("RecordedAnimation","RecordedAnimationDatum","recorded_animation",160,1)
    ai("Track","TrackingDatum","track",292,100)
    bind("Player_records","PlayerDatum","records",540,16,"sim-players","crates/engine/sim-players/src/lib.rs:44-45")
    bind("Effect","EffectDatum","table",400,256,"sim-effects","crates/hooking/guest-layout/src/points.rs:1328")
    bind("LightRecord","LightDatum","lights",272,350,"sim-objects","crates/engine/sim-objects/src/lights.rs:38-44,89-107")
    width["u8"]=width["i8"]=1; width["u16"]=width["i16"]=2
    width["u32"]=width["i32"]=width["f32"]=4
}
FILENAME==ARGV[1] {
    if($1!="structs" || !($3 in type))next
    r=$3;t=type[r];file=$5;sub(/:[0-9]+$/,"",file)
    if(file!=path[r])next
    if(NF!=11 || $4!=size[t])fail("catalog mismatch " r)
    if($6==""){
        if(t in proof)fail("duplicate record " r)
        proof[t]=$5 ", h2-knowledge.json:structs[" $2 "], " evidence[t]
        field(t,"salt",0,2,"u16",$5 ", salt_bytes = 2")
        next
    }
    ty=$9
    if(!(ty in width) || $10*width[ty]!=$8)next
    if($10>1)ty="[" ty "; " $10 "]"
    field(t,$6,$7,$8,ty,$5 ", h2-knowledge.json:structs[" $2 "]")
    next
}
FILENAME==ARGV[2] {
    if(NF!=8)fail("owner schema")
    t=$1;seen[t]=1;original[$2]=t
    if(t in proof){
        if(($3!="" && $3!=size[t]) || ($7!="" && $7!="datum_array") || ($8!="" && $8!=limit[t]))fail("owner mismatch " t)
        $3=size[t];$4=dest[t];$5="simulation";$7="datum_array";$8=limit[t]
        if(!index($6,proof[t]))$6=$6 ", " proof[t]
    }
    print >owners;next
}
{
    if(NF!=9)fail("field schema")
    if($1 in proof){
        if(($1,$2) in rows && rows[$1,$2]==$0)next
        conflict=(($1,$2) in rows)
        for(j=$3;j<$3+$4;j++)if(($1,j) in used)conflict=1
        if(conflict){
            if($7~/^view_fields[.]tsv:[0-9]+$/ && $8=="" && $9=="")next
            fail("field conflict " $1 "." $2)
        }
    }
    print >fields
}
END{
    if(bad)exit 1
    for(t in proof)if(!(t in seen)){
        if(t in original)fail("ambiguous array name " t)
        print t,t,size[t],dest[t],"simulation",proof[t],"datum_array",limit[t] >owners
    }
    for(k in rows){
        split(k,b,SUBSEP)
        if(!(b[1] in proof))fail("missing declaration " b[1])
        print rows[k] >fields
    }
}
