# A layout view can end before the allocation does. Only observed allocation
# lengths replace those prefixes. Preserve every symbol/view alias.
function fail(s){bad=1;print "records: " s > "/dev/stderr";exit 1}
function record(t,prior,total,source,crate,side,storage){
    prefix[t]=prior; size[t]=total; proof[t]=source
    dest[t]=crate; domain[t]=side; kind[t]=storage
}
function member(t,name,offset,width,ty,source,    k,i){
    if(!(t in present))return
    if(size[t]!="" && offset+width>size[t])fail(t "." name)
    k=t SUBSEP name
    for(i=offset;i<offset+width;i++)if(used[t,i]++)fail("overlap " name)
    row[k]=t OFS name OFS offset OFS width OFS ty OFS "" OFS source OFS "" OFS ""
}
BEGIN {
    FS=OFS="\t"
    owners=out "/owners";fields=out "/fields"
    record("GameTime",12,36,"00146550 allocates 36 at GAME_TIME")
    record("GameGlobals",4396,4608,"00137c20 clears 1152 words at GAME_GLOBALS")
    record("PlayerGlobals",28,304,"0014b4b0 allocates 0x130 at PLAYER_GLOBALS")
    stream="crates/engine/sim-net/src/stream.rs:5-43"
    actor="crates/engine/sim-ai/src/records/actor.rs:12-15,533-547"
    vec="crates/engine/sim-core/src/math.rs:13, 00194870 real_vector3d"
    record("Bitstream","","",stream,"sim-net","simulation")
    record("BehaviorState","",64,actor,"sim-ai","simulation","embedded")
    record("RealVector3d","",12,vec,"sim-core","shared","embedded")
    matrix="crates/engine/sim-core/src/math.rs:15-24"
    record("RealMatrix4x3","",52,matrix,"sim-core","shared","embedded")
}
FILENAME==ARGV[1] {
    if(NF!=8)fail("owner schema")
    if($1=="D3d" && $2=="D3D")next
    t=$1;present[t]=1
    if(t in proof){
        if(size[t]!=""){
            if($3!="" && $3!=prefix[t] && $3!=size[t])fail("conflicting size " t)
            $3=size[t]
        }
        if(dest[t]!=""){$4=dest[t];$5=domain[t]}
        if(kind[t]!="")$7=kind[t]
        if(!index($6,proof[t]))$6=$6 ", " proof[t]
    }
    print > owners
    next
}
FNR==1 {
    member("GameTime","speed",12,4,"f32","docs/retail/live-gamestate.md:92")
    member("GameGlobals","end_delay_ticks",4396,4,"i32","docs/retail/live-gamestate.md:88")
    member("PlayerGlobals","local_players",12,16,"[u32; 4]","crates/hooking/guest-layout/src/game.rs:129-130")
    member("PlayerGlobals","machine_ids",48,96,"[u8; 96]","crates/engine/engine/src/game_seam/results.rs:179-181, 16 six-byte IDs")
    member("Bitstream","data",0,4,"u32","001957d0 buffer pointer, " stream)
    member("Bitstream","size",4,4,"i32","001957d0 byte count, " stream)
    member("Bitstream","mode",12,4,"i32",stream)
    member("Bitstream","pos",16,4,"i32",stream)
    member("Bitstream","error",20,1,"u8","001947a0 clears, 001946f0 tests")
    member("Bitstream","marker_count",24,4,"i32","00194710 decrements before load")
    member("Bitstream","markers",28,16,"[i32; 4]","00194710, " stream)
    member("Bitstream","last_rollback_bits",44,4,"i32",stream)
    member("Bitstream","rollbacks",48,4,"i32",stream)
    member("BehaviorState","behaviour",0,2,"i16",actor)
    member("BehaviorState","state",2,2,"i16",actor)
    member("BehaviorState","start_tick",8,4,"u32","crates/engine/sim-ai/src/behaviour/table.rs:459-475")
    member("RealVector3d","x",0,4,"f32",vec)
    member("RealVector3d","y",4,4,"f32",vec)
    member("RealVector3d","z",8,4,"f32",vec)
    member("RealMatrix4x3","scale",0,4,"f32",matrix)
    member("RealMatrix4x3","forward",4,12,"[f32; 3]",matrix)
    member("RealMatrix4x3","left",16,12,"[f32; 3]",matrix)
    member("RealMatrix4x3","up",28,12,"[f32; 3]",matrix)
    member("RealMatrix4x3","position",40,12,"[f32; 3]",matrix)
    datum="crates/hooking/guest-layout/src/datum.rs:20-51"
    member("DataArray","name",0,32,"[u8; 32]",datum)
    member("DataArray","alignment_bits",40,1,"u8",datum)
    member("DataArray","valid",41,1,"u8",datum)
    member("DataArray","flags",42,1,"u8",datum)
    member("DataArray","signature",44,4,"u32",datum)
    member("DataArray","allocator",48,4,"u32",datum)
    member("DataArray","free_scan_start",52,4,"i32",datum)
    member("DataArray","next_salt",64,2,"u16",datum)
    session="crates/live/bots/src/phantom/session.rs:51-65"
    member("NetworkSession","host_peer",64,4,"i32",session)
    member("NetworkSession","leader_peer",80,4,"i32",session)
    member("NetworkSession","local_peer",29400,4,"i32",session)
    member("NetworkSession","changes",30232,4,"u32","crates/apps/boot/src/session_members.rs:580-584")
    member("NetworkSession","parameter_updates",18808,4,"u32","crates/apps/boot/src/session_members.rs:18-19")
    print > fields;next
}
{
    if(NF!=9)fail("field schema")
    if($1=="D3d" || $6=="D3d")fail("namespace used as a type")
    if(($1,$2) in row && $0==row[$1,$2])next
    if(($1,$2) in row && row[$1,$2]!="")fail("conflicting name " $1 "." $2)
    for(i=$3;i<$3+$4;i++)if(($1,i) in used)fail("overlap " $1 "." $2)
    print > fields
}
END{if(bad)exit 1;for(k in row)if(row[k]!="")print row[k] > fields}
