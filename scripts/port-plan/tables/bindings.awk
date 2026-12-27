# Known pointer slots, distinct from embedded values and salted datum indices.
# Parse addresses from their owning Rust declarations, not from observed values.
function fail(s){bad=1;print "bindings: " s > "/dev/stderr";exit 1}
function number(s,    i,n){
    gsub(/_/,"",s)
    if(s~/^[0-9]+$/)return s+0
    if(s!~/^0x[0-9a-f]+$/)fail("bad literal " s)
    for(i=3;i<=length(s);i++)n=n*16+index("0123456789abcdef",substr(s,i,1))-1
    return n
}
function owner(t,original,bytes,crate,side,storage,src,capacity){
    if(!original)original=t
    if((t in known) || (original in alias))fail("duplicate owner " t)
    alias[original]=t;known[t]=1;size[t]=bytes;dest[t]=crate;domain[t]=side
    print t,original,bytes,crate,side,src,storage,capacity > owners
}
function reserve(t,n,pos,w,    i){
    if(!(t in known) || (t,n) in names || w<1 || pos<0 || (size[t]!="" && pos+w>size[t]))fail("invalid field " t "." n)
    for(i=pos;i<pos+w;i++)if(used[t,i]++)fail("overlap " t "." n)
    names[t,n]=1
}
function field(t,n,pos,ty,ptr,src,    w){
    w=width[ty]
    if(ptr!=""){
        if(ty!="u32")fail("nonword pointer " t "." n)
        needed[ptr]=1
    }
    reserve(t,n,pos,w)
    print t,n,pos,w,ty,ptr,src,"","" > fields
}
function link(t,n,pos,ptr,src){
    target[t,n]=ptr;at[t,n]=pos;why[t,n]=src
}
function pointerArray(t,n,pos,element,src,    slot){
    slot=element "Slot"
    if(!(slot in slots)){
        owner(slot,"",4,"sim-havok","simulation","embedded",src)
        field(slot,"value",0,"u32",element,src)
        slots[slot]=1
    }
    field(t,n,pos,"u32",slot,src)
    field(t,n "_count",pos+4,"i32","",src)
    field(t,n "_capacity_flags",pos+8,"u32","",src)
}
function extent(addr,w,    i){
    if(addr<1 || w<1 || addr+w>4294967296)fail("global extent")
    for(i=addr;i<addr+w;i++)if(taken[i]++)fail("overlapping global " addr)
}
function root(key,t,slot,    src){
    if(!(key in address) || !(t in known))fail("unresolved global " key " -> " t)
    src=location[key];if(slot=="")slot=t "Root"
    extent(address[key],4)
    owner(slot,"",4,dest[t],domain[t],"global",src)
    field(slot,"value",0,"u32",t,src)
    printf "%08x\t4\t%s\tvalue\tpointer\t\t\t%s\t%s\n",address[key],slot,t,src > globals
}
function constant(key,value){
    if(key in address)fail("duplicate constant " key)
    address[key]=number(value);location[key]=FILENAME ":" FNR
}
BEGIN{
    FS=OFS="\t";owners=out "/owners";fields=out "/fields";globals=out "/globals"
    width["u32"]=width["i32"]=width["f32"]=4
    width["u16"]=width["i16"]=2;width["u8"]=width["i8"]=1
    kernel="crates/runtime/kernel/src/threads.rs:573-578"
    hk="crates/engine/sim-havok/src/layout.rs"
    guest="crates/hooking/guest-layout/src/global.rs"
    net="crates/apps/boot/src/simulation_records.rs:1187-1215,1563-1583"
    layouts();catalogSetup()
    link("Kpcr","self_pcr",28,"Kpcr",kernel)
    link("Kpcr","prcb",32,"ProcessorControlBlock",kernel)
    link("Kpcr","current_thread",40,"KernelThread",kernel)
    link("HkWorld","world_fixed_island",44,"HkSimulationIsland",hk ":14-15")
    link("HkEntity","island",68,"HkSimulationIsland","crates/engine/sim-havok/src/island_ops.rs:36,187")
}
FILENAME==ARGV[1]{
    if(NF!=8)fail("owner schema")
    if(FNR>1){
        applyLayout($1)
        # guest-layout::Unit describes only a prefix. UnitPart spans
        # body +0x12c through +0x348, before biped and vehicle diverge.
        if($1=="UnitDatum"){
            if($3!="" && $3!=712 && $3!=840)fail("unit prefix changed")
            $3=840
            $6=$6 ", crates/engine/sim-objects/src/unit_part.rs:1-24"
        }
        if($1=="NewHudPersistentDashlightState"){
            if($7!="" && $7!="embedded")fail("dashlight storage conflict")
            $7="embedded"
        }
        if($1=="CandyMonitorManager"){
            if($7!="" && $7!="embedded")fail("equipment state storage conflict")
            $7="embedded"
        }
        if($1=="NetworkConnection"){
            if($7!="" && $7!="heap")fail("connection storage conflict")
            $7="heap"
        }
        if($1 in poolLimit){
            if(($7!="" && $7!="datum_array") || ($8!="" && $8!=poolLimit[$1]))fail("pool storage conflict " $1)
            $7="datum_array";$8=poolLimit[$1]
        }
        if($2 in alias && alias[$2]!=$1)fail("ambiguous alias " $2)
        alias[$2]=$1;known[$1]=1;size[$1]=$3;dest[$1]=$4;domain[$1]=$5
    }
    print >owners;next
}
FILENAME==ARGV[2]{
    if(NF!=9)fail("field schema")
    if(FNR>1){
        # The inferred session access at +0x745a in 0005c8f0 cannot be
        # part of a five-word address. Preserve strict checks on declared rows.
        if($1=="TransportAddress" && $7~/^view_fields[.]tsv:/ && $3>=size[$1])next
        if($1=="HkEntity" && $7~/^view_fields.tsv:/){
            if($2=="source" && $3==68)$2="island"
            if($2=="counter" && $3==6 && $4==2){$2="reference_count";$7=$7 ", crates/engine/sim-havok/src/island_ops.rs:40-41"}
            if($2=="limit" && $3==52 && $4==4){$2="property_count";$7=$7 ", crates/live/live-telemetry/src/havok.rs:185-189"}
        }
        reserve($1,$2,$3,$4)
        k=$1 SUBSEP $2
        if(k in target){
            if($3!=at[k] || $4!=4 || $5!="u32" || ($6!="" && $6!=target[k]) || $8!="" || $9!="")fail("pointer conflict " $1 "." $2)
            $6=target[k];$7=$7 ", " why[k]
        }
    }
    print >fields;next
}
FILENAME==ARGV[3]{
    if(NF!=9)fail("global schema")
    if(FNR>1)extent(number("0x" $1),$2)
    print >globals;next
}
FILENAME==ARGV[4]{
    if($1=="tags" && ($3=="tag_matg" || $3=="tag_hudg") && $6=="")
        owner($3=="tag_matg"?"TagMatg":"TagHudg",$3,$4,"sim-tags","shared","embedded",$5)
    if($1!="structs")next
    catalogField()
    if($3=="ScriptGlobals" && $5~/^crates\/engine\/sim-ai\/src\/records\/script_globals.rs:/){
        if($4!=36)fail("ScriptGlobals size")
        if($6=="")owner($3,"",$4,"sim-ai","simulation","global",$5)
        else if($8!=width[$9]*$10)fail("ScriptGlobals field width")
        else if($10>1)elements($3,$6,$7,$9,$10,$5)
        else field($3,$6,$7,$9,"",$5)
        next
    }
    if($3=="HudUser" && $5~/^crates\/engine\/sim-objects\/src\/damage_update.rs:/){
        if($4!=108)fail("HudUser size")
        if($6=="")owner($3,"",$4,"sim-objects","simulation","embedded",$5)
        else if($8!=width[$9] || $10!=1)fail("HudUser field width")
        else field($3,$6,$7,$9,"",$5)
        next
    }
    if($3=="AiGlobals" && $5~/^crates\/engine\/sim-ai\/src\/records\/ai_globals.rs:/)t="AiGlobals"
    else if($3=="TagIndex" && $5~/^crates\/hooking\/guest-layout\/src\/tag.rs:/)t="TagIndex"
    else next
    if($6==""){
        if(t=="AiGlobals")owner(t,"",$4,"sim-ai","simulation","global",$5)
        else owner(t,"",$4,"sim-tags","shared","heap",$5)
    }else{
        ty=($9=="datum"?"u32":$9)
        if(!(ty in width) || $10*width[ty]!=$8)fail("catalog type " t "." $6)
        if($10>1){ty="[" ty "; " $10 "]";width[ty]=$8}
        field(t,$6,$7,ty,(t=="TagIndex" && $6=="groups"?"TagGroupRecord":""),$5)
    }
    next
}
FILENAME==ARGV[5]{
    if(/^    [A-Z_]+ @ 0x/){split($0,b,/[ ;]+/);constant(b[2],b[4])}
    next
}
FILENAME==ARGV[6]{
    if(/^pub const MEMORY_SYSTEM: u32 = /){split($0,b,/[ ;]+/);constant("MEMORY_SYSTEM",b[6])}
    next
}
FILENAME==ARGV[7]{
    if(/^const ALLOCATOR: u32 = /){split($0,b,/[ ;]+/);constant("ALLOCATOR",b[5])}
    next
}
FILENAME==ARGV[8]{
    if(/^pub const AXIS_B: u32 = /){split($0,b,/[ ;]+/);constant("AXIS_B",b[6])}
    next
}
FILENAME==ARGV[9]{
    if(/^pub mod /)thread=($0~/^pub mod kthread /)
    if(thread && /^    pub const /){
        split($0,b,/[ :;]+/);key=b[4]
        if(key=="SIZE")owner("KernelThread","",number(b[7]),"kernel","platform","embedded",FILENAME ":" FNR)
        if(key~/^(STACK_BASE|STACK_LIMIT|KERNEL_STACK|TLS_DATA|STATE|PRIORITY|BASE_PRIORITY|SIGNAL_STATE)$/)
            field("KernelThread",tolower(key),number(b[7]),key~/^(STATE|PRIORITY|BASE_PRIORITY)$/?"u8":"u32","",FILENAME ":" FNR ", crates/runtime/kernel/src/threads.rs:1014-1046")
    }
    next
}
FILENAME==ARGV[10] && /^const (TRANSPORT_CHANNELS|RELIABLE_QUEUES): u32 = /{split($0,b,/[ :;]+/);constant(b[2],b[5])}
FILENAME==ARGV[12] && /^    pub const SCRIPT_GLOBALS: u32 = /{split($0,b,/[ ;]+/);constant("SCRIPT_GLOBALS",b[7])}
FILENAME==ARGV[13] && /^const HUD_USERS: u32 = /{split($0,b,/[ ;]+/);constant("HUD_USERS",b[5])}
END{
    if(bad)exit 1
    gameRoots()
    globalFields()
    displayAndScriptFields()
    mapFields()
    stateRecords()
    indexedRecords()
    stepRecords()
    moreStepRecords()
    indexedBuffers()
    indexedBitsets()
    platformRecords();networkRecords();screenRecords()
    owner("ProcessorControlBlock","","","kernel","platform","embedded",kernel)
    field("ProcessorControlBlock","current_thread",0,"u32","KernelThread",kernel)
    usageRecords()
    islandRecords()
    for(k in target)if(k in names)needed[target[k]]=1
    islands=hk ":7-18, crates/live/live-telemetry/src/havok.rs:160-177,276-283"
    pointerArray("HkWorld","active_islands",8,"HkSimulationIsland",islands)
    pointerArray("HkWorld","inactive_islands",20,"HkSimulationIsland",islands)
    pointerArray("HkSimulationIsland","entities",60,"HkEntity",islands)
    owner("ReplicationAllocatorHolder","","","sim-net","simulation","heap",net)
    owner("ReplicationAllocator","","","sim-net","simulation","heap",net)
    owner("ReplicationAllocatorMethods","","","sim-net","simulation","embedded",net)
    field("ReplicationAllocatorHolder","allocator",0,"u32","ReplicationAllocator",net)
    field("ReplicationAllocatorHolder","live_count",4,"u32","",net)
    field("ReplicationAllocator","methods",0,"u32","ReplicationAllocatorMethods",net)
    field("ReplicationAllocatorMethods","release",0,"u32","",net)
    field("ReplicationAllocatorMethods","query_size",4,"u32","",net)
    field("ReplicationAllocatorMethods","allocate",20,"u32","",net)
    field("ReplicationAllocatorMethods","reclaim",40,"u32","",net)
    mem="crates/engine/engine/src/havok_shell/memory.rs:3-5,78-99, " hk ":114-120"
    owner("HavokDispatcher","","","sim-havok","simulation","heap",mem)
    owner("HavokDispatchMethods","","","sim-havok","simulation","embedded",mem)
    field("HavokDispatcher","methods",0,"u32","HavokDispatchMethods",mem)
    field("HavokDispatcher","cursor",8,"u32","",mem)
    field("HavokDispatcher","remaining",12,"u32","",mem)
    field("HavokDispatcher","block",16,"u32","",mem)
    field("HavokDispatcher","payload",20,"u32","",mem)
    field("HavokDispatchMethods","allocate",16,"u32","","crates/engine/engine/src/havok_level_body.rs:59-61")
    field("HavokDispatchMethods","free",20,"u32","","crates/engine/engine/src/havok_level_body.rs:59-61")
    tag="crates/hooking/guest-layout/src/tags.rs:61-68"
    owner("TagGroupRecord","",12,"sim-tags","shared","embedded",tag)
    field("TagGroupRecord","group",0,"u32","",tag)
    field("TagGroupRecord","parent",4,"u32","",tag)
    field("TagGroupRecord","grandparent",8,"u32","",tag)
    owner("SimulationGlobals","","","sim-net","simulation","global",guest ":122-126")
    field("SimulationGlobals","mode",8,"u32","",guest ":122-126")
    field("SimulationGlobals","update_number",40,"u32","",guest ":122-126")
    field("SimulationGlobals","out_of_sync",44,"u8","",guest ":122-126")
    clock="crates/engine/engine/src/sim_tick.rs:1292-1303"
    owner("TickClock","","","sim-game","simulation","global",clock)
    field("TickClock","seconds",4,"f32","",clock)
    field("TickClock","remaining",20,"u32","",clock)
    owner("CinematicGlobals","",36,"sim-game","simulation","global",guest ":194-196")
    field("CinematicGlobals","playing",5,"u8","",guest ":194-196")
    root("ALLOCATOR","ReplicationAllocatorHolder");root("MEMORY_SYSTEM","HavokDispatcher")
    root("AXIS_B","RealVector3d");root("SCENARIO","Scenario")
    root("SIM_GLOBALS","SimulationGlobals");root("GAME_GLOBALS","GameGlobals")
    root("GAME_ENGINE","GameEngineGlobals");root("PLAYER_GLOBALS","PlayerGlobals")
    root("GAME_TIME","GameTime");root("TICK_CLOCK","TickClock")
    root("CINEMATIC_GLOBALS","CinematicGlobals");root("AI_GLOBALS","AiGlobals")
    root("HAVOK_WORLD","HkWorld");root("SQUAD_SESSION","NetworkSession")
    root("TAG_INDEX","TagIndex");root("GLOBALS_TAG","TagMatg");root("HUD_GLOBALS_TAG","TagHudg")
    for(k in needed)if(!(k in known))fail("unknown target " k)
}
