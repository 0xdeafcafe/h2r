# Map a catalog declaration only when its module, record and exported owner
# agree. Some layout! records are prefixes, so do not narrow the owner size.
function catalogRecord(r,path,bytes){
    catalogPath[r]="crates/engine/sim-objects/src/" path ".rs"
    catalogBytes[r]=bytes
}
function catalogSetup(){
    assignLayout("RealOrientation",32,"sim-objects","simulation","crates/engine/sim-objects/src/biped/facing_update.rs:137-139,745-753")
    locationSrc="docs/engine/sim-collision/collision-queries.md:42, crates/engine/sim-collision-bridge/src/queries/query.rs:54-58"
    assignLayout("Location",8,"sim-collision","simulation",locationSrc)
    # Each lookup passes the start of the element to the symbol receiver.
    # Capacity is the pool limit, independent of the element size.
    assignLayout("HavokComponent",160,"sim-havok","simulation","crates/engine/sim-objects/src/machine_slots.rs:93-102, arrays.tsv 0051e9b8")
    poolLimit["HavokComponent"]=512
    assignLayout("OnlineTask",20,"sim-net","simulation","crates/engine/sim-net/src/online_tasks.rs:21-25, crates/engine/sim-bridge/src/boundary/leaf05.rs:95-132, arrays.tsv 004cf78c")
    poolLimit["OnlineTask"]=24
    assignLayout("Impact",160,"sim-ai","simulation","crates/engine/engine/src/tick_phases/physics_activity.rs:107-111,306-319, 00228770 receives entry in EDI, arrays.tsv 0051ebfc")
    poolLimit["Impact"]=32
    particleRecords="crates/engine/sim-effects/src/particle/records.rs:"
    assignLayout("ParticleSystem",84,"sim-effects","simulation",particleRecords "236-241, 00174a01 passes slot to 00174a30, arrays.tsv 00510c74")
    poolLimit["ParticleSystem"]=128
    assignLayout("ParticleEmitter",76,"sim-effects","simulation",particleRecords "149-157, 00248970 passes slot to 00247470, arrays.tsv 0051ec88")
    poolLimit["ParticleEmitter"]=256
    assignLayout("ParticleLocation",52,"sim-effects","simulation",particleRecords "323-331, 001753a0 passes slot to 00248d50, arrays.tsv 0051ec8c")
    poolLimit["ParticleLocation"]=256
    assignLayout("SimulationView","","sim-net","simulation","c_simulation_view::attach_observer_channel 00085650")
    assignLayout("DamageOwner",12,"sim-objects","simulation","crates/engine/sim-objects/src/projectile_detonate.rs:211")
    catalogRecord("PlayerGlobals","mark_walks",172)
    catalogRecord("ObjectIterator","item/flags",16)
    catalogRecord("DamageOwner","projectile_detonate",12)
    catalogRecord("AnimationChannel","unit_update/anim_leaves",32)
}
function catalogField(    r,path){
    r=$3;path=$5;sub(/:[0-9]+$/,"",path)
    if(!(r in known) || !(r in catalogPath) || path!=catalogPath[r])return
    if(NF!=11 || $4!=catalogBytes[r])fail("catalog extent " r)
    if($6==""){
        if(r in declaration)fail("ambiguous layout " r)
        declaration[r]=$2
        return
    }
    if(!(r in declaration) || $2!=declaration[r] || $10!=1 || !($9 in width) || $8!=width[$9] || $7+$8>$4)
        fail("catalog member " r "." $6)
    field(r,$6,$7,$9,"",$5 ", h2-knowledge.json:structs[" $2 "]")
}
function usageRecords(    s,t){
    if("OnlineTask" in known){
        s="crates/engine/sim-bridge/src/boundary/leaf05.rs:239-275"
        field("OnlineTask","salt",0,"u16","",s)
        field("OnlineTask","kind",4,"u32","",s)
        field("OnlineTask","controller",8,"u32","",s)
    }
    if("ObjectDatum" in known){
        s="crates/engine/sim-objects/src/biped/facing_update.rs:137-139,745-753"
        field("ObjectDatum","orientation_offset",270,"i16","",s)
        field("ObjectDatum","other_orientation_offset",274,"i16","",s)
        s="crates/hooking/guest-layout/src/object.rs:197-199, crates/engine/engine/src/tick_poses.rs:295-301"
        owner("ObjectAnimationManager","","","sim-anim","simulation","embedded",s)
        field("ObjectAnimationManager","graph",104,"u32","",s)
    }
    if("UnitDatum" in known){
        s="crates/engine/engine/src/tick_poses.rs:295-301, crates/engine/engine/src/game_seam/queries.rs:106-121"
        field("UnitDatum","animation_state_offset",830,"i16","",s)
        owner("UnitAnimationState","","","sim-objects","simulation","embedded",s)
        field("UnitAnimationState","flags",0,"u8","",s)
        field("UnitDatum","state_offset",838,"i16","",s)
        owner("UnitState","","","sim-objects","simulation","embedded",s)
        field("UnitState","flags",4,"u32","",s)
        s="crates/engine/engine/src/ai_update/dialogue_queues.rs:22-35"
        field("UnitDatum","dialogue_offset",834,"i16","",s)
        owner("UnitDialogueState","","","sim-objects","simulation","embedded",s)
        field("UnitDialogueState","priority",12,"i16","",s)
    }
    if("Location" in known){
        field("Location","leaf",0,"u32","",locationSrc)
        field("Location","cluster",4,"i16","",locationSrc)
        field("Location","bsp",6,"i16","",locationSrc)
    }
    # The layer installer copies 16 words and stamps the common header.
    # Callbacks read the same tail as different types depending on behaviour.
    if("BehaviorState" in known){
        s="union:per-state, crates/engine/sim-ai/src/behaviour/table.rs:460-491, callbacks.rs:225-260, joint.rs:15-26"
        elements("BehaviorState","payload",12,"u8",52,s)
    }
    # Only the slot read by both indirect dispatches is known.
    s="RtlFreeHeap 002d4e0b and XWriteTitleInfoAndRebootA 002d0979, PRCB+592 dispatch"
    owner("ProcessorCallbacks","","","kernel","platform","",s)
    field("ProcessorControlBlock","callbacks",592,"u32","ProcessorCallbacks",s)
    field("ProcessorCallbacks","callback_14",20,"u32","",s)

    s="docs/formats/hs/hs_vm.md:92-102, crates/engine/sim-bridge/src/sim_native/hs_differential.rs:341-362"
    t="HsThreadDatum"
    owner(t,"",1048,"sim-script","simulation","datum_array",s,320)
    field(t,"salt",0,"u16","",s)
    field(t,"category",2,"u8","",s)
    field(t,"flags",3,"u8","",s)
    field(t,"script_index",4,"u16","",s)
    field(t,"wake_tick",8,"i32","",s)
    field(t,"saved_wake",12,"i32","",s)
    field(t,"current_frame",16,"u32","HsStackFrame",s)
    owner("HsStackFrame","","","sim-script","simulation","embedded",s)
    field("HsStackFrame","parent",0,"u32","HsStackFrame",s)
    field("HsStackFrame","expression",4,"u32","",s)
    field("HsStackFrame","destination",8,"u32","",s)
    field("HsStackFrame","cursor",12,"u16","",s)

    # NetworkObserver is identified by its 15 channels at +0xa8, not the
    # fixture's SESSION variable name. NetworkSession is a different object.
    s="crates/engine/sim-bridge/src/net_diff.rs:393-448, crates/extensions/game-core/src/lobby_quality.rs:85-93"
    t="NetworkObserverConfiguration"
    owner(t,"","","sim-net","simulation","",s)
    field("NetworkObserver","configuration",16,"u32",t,s)
    field("NetworkObserver","large_link",19969,"u8","",s)
    field("NetworkObserver","upstream",19972,"i32","",s)
    field("NetworkObserver","reset_time",20268,"u32","",s)
    field("NetworkObserverChannel","measured_rate",1172,"i32","",s)
    field("NetworkObserverChannel","second_rate",1176,"i32","",s)
    field(t,"second_floor",224,"i32","",s)
    field(t,"floor",332,"i32","",s)
    field(t,"grace_ms",340,"i32","",s)
    field(t,"base",344,"i32","",s)
    field(t,"cap",348,"i32","",s)
    field(t,"cap_large",352,"i32","",s)
    field(t,"per_machine",356,"i32","",s)
    field("NetworkSession","session_class",18816,"u32","",sessionSrc)
    if("SimulationView" in known){
        s="c_simulation_view::attach_observer_channel 00085650, observer index times 0x528"
        field("SimulationView","observer",32,"u32","NetworkObserver",s)
        field("SimulationView","observer_index",36,"u32","",s)
        field("SimulationView","transport_index",60,"u32","",s)
    }
    s="crates/live/live-telemetry/src/havok.rs:182-195, " hk ":19-22"
    owner("HkProperty","",8,"sim-havok","simulation","embedded",s)
    field("HkProperty","key",0,"u32","",s)
    field("HkProperty","value",4,"u32","",s)
    field("HkEntity","properties",48,"u32","HkProperty",s)
    if("HkShape" in known)field("HkEntity","shape",12,"u32","HkShape",hk ":54-57")
    if(("HkRigidBody" in known) && ("HkMotion" in known))
        field("HkRigidBody","motion",60,"u32","HkMotion","crates/engine/sim-havok/src/halo/callback.rs:524-530, crates/engine/sim-havok/src/deactivation.rs:38")
    if("HavokComponent" in known){
        s="crates/engine/sim-objects/src/machine_slots.rs:93-102,299-325, " hk ":26-27,50-53"
        t="HavokComponent"
        if("HavokComponentDatum" in alias || "HavokComponentDatum" in known)fail("ambiguous component alias")
        print t,"HavokComponentDatum",size[t],dest[t],domain[t],layoutSrc[t],"datum_array",512 > owners
        field(t,"object_handle",8,"u32","",s)
        field(t,"bodies",112,"u32","HavokRigidBodyRecord",s)
        field(t,"body_count",116,"i32","",s)
        owner("HavokRigidBodyRecord","",96,"sim-havok","simulation","embedded",s)
        field("HavokRigidBodyRecord","body",64,"u32","HkRigidBody",s)
        field("HavokRigidBodyRecord","node_count",76,"i32","",s)
        s="crates/engine/sim-havok/src/halo/object_contacts.rs:38-72,380-411"
        field(t,"contacts",136,"u32","HavokContact",s)
        field(t,"contact_count",140,"i32","",s)
        field(t,"contact_capacity_flags",144,"u32","",s)
        t="HavokContact"
        owner(t,"",72,"sim-havok","simulation","embedded",s)
        field(t,"handle",4,"u32","",s)
        field(t,"activity_handle",8,"u32","",s)
        field(t,"property_2001",20,"u32","",s)
        field(t,"body",24,"u32","",s)
        field(t,"flags",68,"u8","",s)
        field(t,"index",69,"i8","",s)
    }
}

# The count at +6 is a word even when a caller reads the containing dword.
# Do not mark the adjacent bytes as a union or widen the count.
function islandRecords(    s,t,header){
    s="crates/engine/sim-havok/src/island_ops.rs:18-41,170-194,235-245"
    header="crates/engine/engine/src/havok_agent.rs:479-480,569-575, havok_world_build.rs:474-479, havok_split.rs:804-809"
    if("HkReferencedObject" in known){
        t="HkReferencedObject"
        field(t,"size_and_flags",4,"u16","",header)
        field(t,"reference_count",6,"u16","",s)
        s="crates/engine/engine/src/havok_level_body.rs:125-128,307-318"
        owner("HkReferenceMethods","","","sim-havok","simulation","",s)
        field(t,"methods",0,"u32","HkReferenceMethods",s)
        field("HkReferenceMethods","destructor",0,"u32","",s)
    }
    field("HkWorld","size_and_flags",4,"u16","",header)
    field("HkSimulationIsland","size_and_flags",4,"u16","",header)
    s="crates/engine/engine/src/havok_passes.rs:88-110,344-350,563-566, havok_shell.rs:2822-2835"
    field("HkSimulationIsland","world",32,"u32","HkWorld",s)
    # World+0xcc is the source of the four-word copy. The separate
    # world+0x254 record must not inherit these offsets.
    owner("HkWorldInputSource","","","sim-havok","simulation","",s)
    field("HkWorld","input_source",204,"u32","HkWorldInputSource",s)
    field("HkSimulationIsland","input",152,"u32","HkWorldInputSource",s)
    field("HkWorldInputSource","tolerance",8,"f32","",s)
}
function islandConstant(key,pos,s,    t,n,ptr){
    if(key=="ISLAND_INDEX" || key=="ISLAND_ACTIVE"){
        field("HkSimulationIsland",key=="ISLAND_INDEX"?"island_index":"active",pos,key=="ISLAND_INDEX"?"u32":"u8","",s)
        return
    }
    if(key!~/^(WORLD_(DEACTIVATION_LISTENERS|ISLAND_LISTENERS_DATA|STEP_LISTENERS_DATA|DEACTIVATE_LIST|RELEASE_LIST)|ENTITY_LISTENERS)$/)return
    t=key~/^WORLD_/?"HkWorld":"HkEntity"
    n=tolower(key);sub(/^(world|entity)_/,"",n);sub(/_data$/,"",n)
    ptr=key~/_(DEACTIVATE|RELEASE)_LIST$/?"HkEntitySlot":""
    field(t,n,pos,"u32",ptr,s)
    field(t,n "_count",pos+4,"i32","",s)
}
FILENAME==ARGV[11] && /^pub const [A-Z_]+: u32 = /{
    split($0,parts,/[ :;]+/)
    islandConstant(parts[3],number(parts[6]),FILENAME ":" FNR)
}
