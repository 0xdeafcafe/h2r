# Owner layouts used by the network session and platform pointer roots.
function assignLayout(t,bytes,crate,side,src){
    layoutSize[t]=bytes;layoutCrate[t]=crate;layoutSide[t]=side;layoutSrc[t]=src
}
function applyLayout(t){
    if(!(t in layoutSrc))return
    if(($3!="" && layoutSize[t]!="" && $3!=layoutSize[t]) || ($4!="" && $4!=layoutCrate[t]) || ($5!="" && $5!=layoutSide[t]))
        fail("layout conflict " t)
    if(layoutSize[t]!="")$3=layoutSize[t]
    $4=layoutCrate[t];$5=layoutSide[t];$6=$6 ", " layoutSrc[t]
}
function elements(t,n,pos,child,count,src,    stride,ty){
    stride=(child in size?size[child]:width[child])
    if(stride<1 || count<1)fail("unknown array extent " child)
    ty="[" child "; " count "]";width[ty]=stride*count
    field(t,n,pos,ty,"",src)
}
function gameRoots(    src,t,i,labels,types,offsets){
    if("ScriptGlobals" in known)root("SCRIPT_GLOBALS","ScriptGlobals")
    if("HudUser" in known){
        # The pointer covers all four seats and the fade state after them.
        src="crates/engine/engine/src/hs_runtime/host.rs:42-45,758-771, crates/engine/sim-bridge/src/sim_damage_update.rs:172, tests.rs:245"
        t="HudSeatGlobals"
        owner(t,"","","sim-objects","simulation","global",src)
        elements(t,"users",0,"HudUser",4,src)
        if("NewHudTemporaryUserState" in known)
            field(t,"current_record",444,"u32","NewHudTemporaryUserState","crates/engine/render-bridge/src/native_hud/definitions.rs:14-17, 0013954b calls 0013992a then 001393f3, 001394bf stores the cached or temporary record")
        if("NewHudPersistentDashlightState" in known){
            # 002003dc starts at +45 and decrements two signed counters.
            # 002007b3 takes the signed maximum at +46. Byte three is unknown.
            elements("HudUser","dashlights",44,"NewHudPersistentDashlightState",9,dashSrc)
            field("NewHudPersistentDashlightState","pulse_ticks",0,"i8","",dashSrc)
            field("NewHudPersistentDashlightState","fade_ticks",1,"i8","",dashSrc)
            field("NewHudPersistentDashlightState","pulse_level",2,"i8","",dashSrc)
        }
        field(t,"shown",466,"u8","",src)
        field(t,"fade_from",472,"f32","",src)
        field(t,"fade_to",476,"f32","",src)
        field(t,"fade_step",480,"f32","",src)
        root("HUD_USERS",t)
    }
    src="crates/engine/engine/src/game_seam/timers.rs:21-69, crates/engine/sim-game/src/timers.rs:7-46"
    t="TeamRelationTimer"
    owner(t,"",20,"sim-game","simulation","embedded",src)
    split("a b target period ba ab value fired repeats left stamp",labels," ")
    split("i16 i16 i16 u16 u8 u8 u8 u8 u16 u16 u32",types," ")
    split("0 2 4 6 8 9 10 11 12 14 16",offsets," ")
    for(i=1;i<=11;i++)field(t,labels[i],offsets[i],types[i],"",src)
    owner("TeamRelations","","","sim-game","simulation","global",src)
    field("TeamRelations","count",0,"i16","",src)
    elements("TeamRelations","timers",4,t,8,src)
    elements("TeamRelations","pairs_a",164,"u32",8,src)
    elements("TeamRelations","pairs_b",196,"u32",8,src)
    root("TEAM_RELATIONS","TeamRelations")
}
function layouts(){
    assignLayout("ReplicationEntityManagerView","","sim-net","simulation","00097f60 view initialization")
    assignLayout("StaticArrayAimAssistTarget64",6144,"sim-players","simulation","001a5370 static target array")
    dashSrc="new_hud_dashlights: 002003dc nine counters, 00200462 state walk, 002007b3 user * 108 + 44 + index * 4, 00200891 fade"
    assignLayout("NewHudPersistentDashlightState",4,"native-render","renderer",dashSrc)
    # 818f4 stores the connection array. Its constructor writes vtable
    # 450dd8 (81410, 95dc0, 95df0, 95e40, 96360 after the first slot).
    connectionSrc="crates/extensions/game-core/src/lobby_quality.rs:105-111, 000818f4-00081979, c_network_connection::reset 00095cf0"
    assignLayout("NetworkConnection",2428,"sim-net","simulation",connectionSrc)
    deviceDoc="docs/graphics/d3d-device.md:11-40"
    sessionSrc="crates/live/bots/src/phantom/session.rs:26-103"
    channelSrc="crates/extensions/game-core/src/lobby_quality.rs:13-17,76-114"
    assignLayout("D3dCDevice",number("0x928")*4,"d3d","platform",deviceDoc)
    assignLayout("NetworkChannel",248,"sim-net","simulation",channelSrc)
    assignLayout("NetworkObserver","","sim-net","simulation",channelSrc)
    assignLayout("NetworkSessionPeer",268,"sim-net","simulation",sessionSrc)
    link("D3dCDevice","limit_04",4,"D3dPushWord",deviceDoc)
}
function documentedRoot(addr,t,slot,src){
    if(slot in address)fail("duplicate root " slot)
    address[slot]=number(addr);location[slot]=src
    root(slot,t,slot)
}
function platformRecords(    t,s){
    t="D3dCDevice";s=deviceDoc
    owner("D3dPushWord","",4,"d3d","platform","embedded",s)
    field("D3dPushWord","word",0,"u32","",s)
    field(t,"put",0,"u32","D3dPushWord",s)
    field(t,"flags",8,"u32","",s)
    field(t,"base_vertex",28,"u32","",s)
    field(t,"gpu_time",44,"u32","",s)
    field(t,"pixel_shader",1924,"u32","",s)
    field(t,"texture_modes",1936,"u32","",s)
    field(t,"stream_input_count",2820,"u32","",s)
    field(t,"w_near",2364,"f32","",s)
    field(t,"w_far",2368,"f32","",s)
    field(t,"reciprocal_w_far",2372,"f32","",s)
    field(t,"depth_scale",2376,"f32","",s)
    elements(t,"textures",3976,"u32",4,s)
    documentedRoot("0x00407488",t,"D3dDeviceRoot",s)
    documentedRoot("0x005093b0",t,"GameDeviceRoot",s)
    # FreeTD stores the previous head in the released record before publishing it.
    s="OHCD_PoolFreeTD 0040ebf0, free list insertion"
    t="OhcdFreeTransferDescriptor"
    owner(t,"View0040ebf0Base8","","","platform","pool",s)
    field(t,"next",20,"u32",t,s)
    documentedRoot("0x0055f00c",t,"OhcdFreeTransferRoot",s)
    # Describes addresses only. MMIO reads and writes have device effects.
    s="docs/graphics/d3d-nv2a.md:58-65,98-100, CMiniport::MapRegisters 003fe165, MMIO"
    t="Nv2aRegisters"
    owner(t,"","","d3d","platform","device",s)
    field("D3dCMiniport","registers",0,"u32",t,s)
    field("D3dCDevice","registers",number("0x934"),"u32",t,s)
    field(t,"dma_put",number("0x3240"),"u32","",s)
    field(t,"dma_get",number("0x3244"),"u32","",s)
    field(t,"pgraph_status",number("0x400700"),"u32","",s)
}
function screenRecords(    s,t){
    s="crates/engine/engine/src/depth_of_field.rs:5-22,44-49,70-81"
    t="CinematicScreenEffects"
    owner(t,"",1020,"native-render","renderer","heap",s)
    field(t,"depth_of_field_active",60,"u8","",s)
    field(t,"focus",64,"f32","",s)
    field(t,"near_blur",68,"f32","",s)
    field(t,"far_blur",72,"f32","",s)
    field(t,"target_focus",216,"f32","",s)
    field(t,"near_from",220,"f32","",s)
    field(t,"near_to",224,"f32","",s)
    field(t,"near_start",228,"f32","",s)
    field(t,"near_end",232,"f32","",s)
    field(t,"far_from",236,"f32","",s)
    field(t,"far_to",240,"f32","",s)
    field(t,"far_start",244,"f32","",s)
    field(t,"far_end",248,"f32","",s)
    documentedRoot("0x005093e0",t,"ScreenEffectsRoot",s)
    s="crates/engine/engine/src/hs_runtime/host.rs:89-91,918-928"
    field(t,"crossfade_active",368,"u8","",s)
    field(t,"crossfade_window",372,"f32","",s)
    field(t,"crossfade_start",376,"f32","",s)
    field(t,"crossfade_end",380,"f32","",s)
    s="crates/engine/sim-effects/src/particle/emitter.rs:54-58"
    documentedRoot("0x004687a4","RealVector3d","ZeroVectorRoot",s)
    documentedRoot("0x004687bc","RealVector3d","FallbackVectorRoot",s)
}
function networkRecords(    t,s){
    s=channelSrc
    owner("NetworkObserverChannel","",1320,"sim-net","simulation","embedded",s)
    field("NetworkObserverChannel","state",0,"u32","",s)
    field("NetworkObserverChannel","transport_index",12,"u32","",s)
    elements("NetworkObserver","channels",168,"NetworkObserverChannel",15,s)
    field("NetworkSession","observer",8,"u32","NetworkObserver",s)
    t="NetworkSessionChannel"
    owner(t,"",20,"sim-net","simulation","embedded",sessionSrc ", " s)
    field(t,"active",0,"u8","",s)
    field(t,"connected",1,"u8","",s)
    field(t,"observer_index",4,"u32","",s)
    elements("NetworkSession","channels",29404,t,16,sessionSrc)
    field("NetworkChannel","queue_index",16,"u32","",s)
    field("NetworkChannel","flags",72,"u8","",s)
    field("NetworkChannel","state",84,"u32","",s)
    t="NetworkConnection"
    field(t,"vtable",0,"u32","",connectionSrc)
    field(t,"ack_timestamp",2396,"u32","",connectionSrc)
    field(t,"round_trip_ms",2400,"u32","",connectionSrc)
    root("TRANSPORT_CHANNELS","NetworkChannel")
    root("RELIABLE_QUEUES",t)
    s=sessionSrc
    elements("NetworkSession","peers",88,"NetworkSessionPeer",16,s)
    field("NetworkSessionPeer","properties_set",36,"u8","",s)
    elements("NetworkSessionPeer","name",40,"u16",16,s)
    elements("NetworkSessionPeer","second_name",72,"u16",32,s)
    field("NetworkSessionPeer","map_status",136,"u32","",s)
    elements("NetworkSessionPeer","hopper_status",172,"u32",16,s)
    t="NetworkSessionReservation"
    owner(t,"",36,"sim-net","simulation","embedded",s)
    field(t,"held",0,"u8","",s)
    field(t,"taken",1,"u8","",s)
    elements("NetworkSession","reservations",30312,t,16,s)
    t="NetworkSessionPlayer"
    owner(t,"",316,"sim-net","simulation","embedded",s)
    field(t,"peer_index",12,"u32","",s)
    field(t,"user_index",16,"u32","",s)
    field(t,"controller_index",20,"u32","",s)
    elements("NetworkSession","players",4384,t,16,s)
}

# Use the offset of element zero after the indexed addition. A scaled
# pointer alone cannot distinguish the containing record from its array.
function indexedRecords(    t,s){
    t="CollisionFeatureList"
    if(t in known){
        s="00244ca0: count at +0 capped at 256, sphere address +8 + (i << 5)"
        owner("CollisionSphere","",32,"sim-collision","simulation","embedded",s)
        elements(t,"spheres",8,"CollisionSphere",256,s)
        s="00244de0: count at +2 capped at 256, cylinder address +0x2008 + 44*i, 00245bd0 cylinder test"
        owner("CollisionCylinder","collision_cylinder",44,"sim-collision","simulation","embedded",s)
        elements(t,"cylinders",8200,"CollisionCylinder",256,s)
        s="00244de0 and 00245270: count at +4 capped at 256, prism address +0x4c08 + 108*i, 00245d80 prism test"
        owner("CollisionPrism","collision_prism",108,"sim-collision","simulation","embedded",s)
        field(t,"prism_count",4,"i16","",s)
        elements(t,"prisms",19464,"CollisionPrism",256,s)
    }
    t="ReplicationEntityManagerView"
    if(t in known){
        s="00097f60: 1024 records from +40-4 through +0x5024 exclusive, 00098bf0: low ten bits select a record"
        owner("ReplicationViewEntity","",20,"sim-net","simulation","embedded",s)
        elements(t,"entities",36,"ReplicationViewEntity",1024,s)
        field("ReplicationViewEntity","update_mask",4,"u32","",s)
        field("ReplicationViewEntity","update_time",12,"u32","",s)
    }
    t="StaticArrayAimAssistTarget64"
    if(t in known){
        s="001a5370: 0x1800 bytes sorted in units of 96, 001a5c00: base + (i + 2*i)*32, 001a5e40: displacement and normalization"
        owner("AimAssistTarget","s_aim_assist_target",96,"sim-players","simulation","embedded",s)
        elements(t,"targets",0,"AimAssistTarget",64,s)
        elements("AimAssistTarget","displacement",44,"f32",3,s)
        elements("AimAssistTarget","direction",56,"f32",3,s)
        field("AimAssistTarget","distance",68,"f32","",s)
    }
    # Physical capacity ends at the bitset. Live vertex count varies.
    s="arrays.tsv: 004e0338 cloth, 00117790: +32 + 36*i before bitset +0x1220, 00118140: Verlet position copy"
    owner("ClothDatum","",4696,"sim-effects","simulation","datum_array",s,8)
    owner("ClothVertex","",36,"sim-effects","simulation","embedded",s)
    elements("ClothDatum","vertices",32,"ClothVertex",128,s)
    elements("ClothVertex","position",0,"f32",3,s)
    elements("ClothVertex","previous_position",12,"f32",3,s)
}
