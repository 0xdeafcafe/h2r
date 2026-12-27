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
    if("CandyMonitorManager" in known){
        owner("NetgameEquipmentState","",8,"sim-game","simulation","embedded",equipmentSrc)
        field("NetgameEquipmentState","object_handle",0,"u32","",equipmentSrc)
        field("NetgameEquipmentState","countdown",4,"i16","",equipmentSrc)
        field("NetgameEquipmentState","abandon_count",6,"i16","",equipmentSrc)
        # Scenario count controls iteration. Other globals follow these slots.
        elements("CandyMonitorManager","equipment",0,"NetgameEquipmentState",100,equipmentSrc)
        width["CandyMonitorManager"]=size["CandyMonitorManager"]
        field("GameEngineGlobals","candy_monitor",2012,"CandyMonitorManager","",equipmentSrc)
    }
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
    asyncSrc="001209c0 work_list_add, 64-byte slot at 004e0368, generation shifted by 8, 00120a30 clears id"
    assignLayout("AsyncQueueElement",64,"xapi","platform",asyncSrc)
    equipmentSrc="crates/engine/engine/src/game_shared/netgame.rs:4-12,49-57, 0015acf4 capacity and 0015c150 receiver"
    assignLayout("CandyMonitorManager",800,"sim-game","simulation",equipmentSrc)
    assignLayout("StaticFlags255","","sim-havok","simulation","001d6630 c_static_flags<255> argument 11")
    assignLayout("StaticFlags4096","","sim-havok","simulation","001d6630 c_static_flags<4096> argument 3")
    assignLayout("ClusterWorkingPortals","","native-render","renderer","001730a0 tests membership before loading the portal chain")
    assignLayout("SoundCacheDebugger","","sim-sound","simulation","002ae940 increments a byte counter then marks its bit")
    assignLayout("WorkingPortalStack","","native-render","renderer","00172840 traversal, 00172bb0 seed")
    assignLayout("D3dvertexattributeformat",256,"native-render","renderer","0001c330 clears 64 words and initializes 16 attribute slots, 16 bytes each")
    assignLayout("PathLink",48,"sim-ai","simulation","crates/engine/sim-ai/src/x/path_build.rs:120-133, path/build2.rs:491-494,520-521")
    assignLayout("StaticFlags32",4,"sim-ai","simulation","c_static_flags<32>, 002039d0 word address +4*(bit >> 5) and bit AND 31")
    assignLayout("XonlineUser",112,"sim-net","simulation","0006c170 _XONLINE_USER pointer indexed by controller * 112, final word at +108")
    addressSrc="crates/engine/sim-net/src/transport_address.rs:12-24, 000784a0 channel +92 and signed length +110, 0007aec0 length +18"
    assignLayout("TransportAddress",20,"sim-net","simulation",addressSrc)
    assignLayout("HkTypedBroadPhaseHandlePair",8,"sim-havok","simulation","crates/engine/sim-havok/src/broadphase.rs:290-301, 00372a80 typed pair sort")
    assignLayout("SimulationEntity",32,"sim-net","simulation","0008ae80 writes the 32-byte entity at +20 + (handle AND 1023) * 32")
    contactSrc="crates/engine/sim-havok/src/manifold.rs:29-39,420-436,460-469, 00302c70 point pointer and separate count"
    assignLayout("HkClosestPointManifoldHkAgentContactPoint",48,"sim-havok","simulation",contactSrc)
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
    if("AsyncQueueElement" in known)
        field("AsyncQueueElement","task_id",4,"u32","",asyncSrc)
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
    if("TransportAddress" in known){
        elements("TransportAddress","address",0,"u8",16,addressSrc)
        field("TransportAddress","port",16,"u16","",addressSrc)
        field("TransportAddress","length",18,"i16","",addressSrc)
        width["TransportAddress"]=size["TransportAddress"]
        field("NetworkObserverChannel","address",92,"TransportAddress","",addressSrc)
        # open copies five words from EAX to the channel in stack argument 1.
        if("NetworkChannel" in known)
            field("NetworkChannel","address",112,"TransportAddress","",channelSrc ", 00088220 open: 00088230..00088247")
    }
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
        if("ReplicationEntityManager" in known)
            field(t,"entity_manager",20,"u32","ReplicationEntityManager","crates/engine/sim-bridge/src/net_diff/fill.rs:109-120, crates/engine/sim-net/src/tags.rs:29-33")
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

function stepRecords(    t,s){
    # The pointer in addPoint is to a single element. The replacement
    # candidate is a separate stack object when all four slots are full.
    t="HkClosestPointManifoldHkAgentContactPoint"
    if(t in known){
        elements(t,"point_a",0,"f32",3,contactSrc)
        field(t,"weight",12,"f32","",contactSrc)
        elements(t,"point_b",16,"f32",3,contactSrc)
        # ID occupies the low half. Keep the high bits of the packed word.
        field(t,"contact_id_word",28,"u32","",contactSrc)
        elements(t,"normal",32,"f32",3,contactSrc)
        field(t,"distance",44,"f32","",contactSrc)
    }
    # The loop writes a final endpoint after the definition vertices.
    # (700 - 28) / 32 is the physical capacity, including that endpoint.
    s="00115d10 initializes 12 x 700, 00115da0 index * 32 + 28 through +56 and terminal point, 00116750 translates xyz"
    owner("AntennaDatum","",700,"sim-effects","simulation","datum_array",s,12)
    owner("AntennaVertex","",32,"sim-effects","simulation","embedded",s)
    elements("AntennaDatum","vertices",28,"AntennaVertex",21,s)
    elements("AntennaVertex","position",0,"f32",3,s)

    t="ReplicationEntityManager"
    if(t in known){
        s="000893c0 and 00089430 clear 2048 words at +68 before +0x2044, 00089470 masks index by 1023, writes flags and next handle"
        owner("ReplicationEntitySlot","",8,"sim-net","simulation","embedded",s)
        elements(t,"entities",68,"ReplicationEntitySlot",1024,s)
        field("ReplicationEntitySlot","flags",0,"u8","",s)
        field("ReplicationEntitySlot","next_entity_index",4,"u32","",s)
    }
    t="PlatformSoundMixbins"
    if(t in known){
        s="002af450 writes bin and signed volume at 8*i and 8*i+4, increments count at +64, crates/platform/dsound/src/state.rs:340-342"
        owner("PlatformSoundMixbin","",8,"sim-sound","simulation","embedded",s)
        elements(t,"bins",0,"PlatformSoundMixbin",8,s)
        field(t,"count",64,"u32","",s)
        field("PlatformSoundMixbin","bin",0,"u32","",s)
        field("PlatformSoundMixbin","volume",4,"i32","",s)
    }
}

function moreStepRecords(    t,s){
    if("StaticFlags32" in known)field("StaticFlags32","bits",0,"u32","",layoutSrc["StaticFlags32"])
    t="PathLink"
    if(t in known){
        s=layoutSrc[t]
        field(t,"sector",0,"u32","",s)
        field(t,"flags",4,"u16","",s)
        field(t,"kind",8,"u16","",s)
        elements(t,"position",16,"f32",3,s)
        field(t,"point_sector",28,"u32","",s)
        elements(t,"direction",32,"f32",3,s)
        elements(t,"edge_flags",44,"u8",3,s)
    }
    t="HkTypedBroadPhaseHandlePair"
    if(t in known){
        s=layoutSrc[t]
        field(t,"handle_a",0,"u32","",s)
        field(t,"handle_b",4,"u32","",s)
    }
    t="SpawnInfluencerProxyCollection"
    if(t in known){
        s="0023b170: signed count < 128, stores eight words from 4 + 32*i through 32 + 32*i"
        owner("SpawnInfluencerProxy","",32,"sim-game","simulation","embedded",s)
        field(t,"count",0,"i32","",s)
        elements(t,"proxies",4,"SpawnInfluencerProxy",128,s)
    }
    t="SimulationEntityDatabase"
    if(t in known && "SimulationEntity" in known){
        s="0008a030 resets 1024 entities at +20 stride 32, 0008ae80 writes index and type"
        elements(t,"entities",20,"SimulationEntity",1024,s)
        field("SimulationEntity","entity_index",0,"u32","",s)
        field("SimulationEntity","entity_type",4,"i16","",s)
    }
}

# A stride can be smaller than the owning record even if all of the
# observed indexed accesses happen to fit in the first element.
function indexedBuffers(    t,s){
    t="WorkingPortalStack"
    if(t in known){
        s="00172840 and 00172876: cap 256 and next count +0x6c04, 00172bb0 first write +4 + 108*i, 00172ee0 reads +4 and +44"
        owner("WorkingPortal","",108,"native-render","renderer","embedded",s)
        field(t,"portal_count",0,"u32","",s)
        elements(t,"portals",4,"WorkingPortal",256,s)
        field(t,"point_count",27652,"u32","",s)
    }
    t="D3dvertexattributeformat"
    if(t in known){
        s=layoutSrc[t]
        owner("VertexAttributeSlot","",16,"native-render","renderer","embedded",s)
        elements(t,"attributes",0,"VertexAttributeSlot",16,s)
        field("VertexAttributeSlot","format",8,"u32","",s)
    }
    t="GameStatborg"
    if(t in known){
        s="001e9e80 swaps 7 words at +4 + 28*player, 001e9f40 clears them, 001e97b0 iterates 16 players before team rows at +0x1c4"
        owner("StatborgPlayer","",28,"sim-game","simulation","embedded",s)
        elements(t,"players",4,"StatborgPlayer",16,s)
        s="001e97b0 eight teams from +0x1c4 stride 18, 001e9df0 signed halfwords at +0x1c4 + 2*(9*team + stat)"
        owner("StatborgTeam","",18,"sim-game","simulation","embedded",s)
        elements(t,"teams",452,"StatborgTeam",8,s)
        elements("StatborgTeam","stats",0,"i16",9,s)
    }
    # Two arrays terminated by a zero first word. Their counts vary.
    t="RockallFrontEndCacheDetails"
    s="0032a850 ROCKALL_FRONT_END constructor scans CACHE_DETAILS in 16-byte steps and reads four words per entry"
    if(!(t in known))owner(t,"ROCKALL_FRONT_END::CACHE_DETAILS",16,"xapi","platform","",s)
}

# A word step through a bitset describes its storage, not the size of
# the whole owner. Keep trailing state unknown when only the prefix is used.
function indexedBitsets(    t,n,s,i,bits){
    split("255 4096",bits," ")
    for(i=1;i<=2;i++){
        n=bits[i]
        t="StaticFlags" n
        if(t in known)elements(t,"words",0,"u32",int((n+31)/32),layoutSrc[t] ", word 4*(i >> 5), mask 1 << (i AND 31)")
    }
    t="ClusterWorkingPortals"
    if(t in known){
        s="001730a0 tests bit i then reads +64 + 2*i, 00172ee0 next 16-bit list begins at +0x440"
        elements(t,"membership",0,"u32",16,s)
        elements(t,"first_portal",64,"i16",512,s)
    }
    t="SoundCacheDebugger"
    if(t in known){
        s="002ae940 sets word at 4*(i >> 5) and increments byte at +0x240 + i, 144 words before counters"
        elements(t,"referenced",0,"u32",144,s)
    }
}

# A pointer slot has width four even when the extent of its allocation is unknown.
function stateRoot(addr,t,bytes,crate,side,s){
    owner(t,"",bytes,crate,side,"",s)
    documentedRoot(addr,t,t "Root",s)
}
function stateRecords(    s,t){
    s="crates/apps/boot/src/player_control_methods.rs:32-41,1799-1820,1839-1842,1873-1878,1909-1935"
    stateRoot("0x004ed284","PlayerControlGlobals",612,"sim-players","simulation",s)
    owner("UserControl","",148,"sim-players","simulation","embedded",s)
    elements("PlayerControlGlobals","users",20,"UserControl",4,s)
    field("UserControl","unit",0,"u32","",s)
    field("UserControl","yaw",16,"f32","",s)
    field("UserControl","pitch",20,"f32","",s)
    field("UserControl","speed_a",96,"f32","",s)
    field("UserControl","speed_b",100,"f32","",s)

    s="crates/engine/sim-bridge/src/sim_vehicle.rs:110-111, crates/apps/boot/src/object_types.rs:1041-1048"
    documentedRoot("0x004687a8","RealVector3d","VectorARoot",s)
    documentedRoot("0x004687ac","RealVector3d","VectorBRoot",s)

    s="crates/engine/scene-extract/src/layout/structure_lit.rs:12-19,39-54,121"
    stateRoot("0x004e0344","ActiveLightmap","","native-render","renderer",s)
    owner("LightmapGroup","", "","native-render","renderer","heap",s)
    field("ActiveLightmap","group_count",128,"i32","","crates/formats/tag-defs-data/defs/ltmp.txt:22")
    field("ActiveLightmap","group",132,"u32","LightmapGroup",s)
    owner("LightmapPlacement","",12,"native-render","renderer","embedded",s)
    owner("LightmapBlock","",56,"native-render","renderer","embedded",s)
    field("LightmapGroup","placements",100,"u32","LightmapPlacement",s)
    field("LightmapGroup","blocks",68,"u32","LightmapBlock",s)
    field("LightmapPlacement","block_index",2,"u16","",s)
    field("LightmapBlock","flags",0,"u8","",s)

    s="crates/apps/boot/src/gameplay_state.rs:31-35,359-375,792-796, crates/engine/sim-script/src/natives/world.rs:41, unit.rs:55"
    stateRoot("0x0051e9c0","TrainingGlobals",1736,"sim-players","simulation",s)
    owner("UserTraining","",432,"sim-players","simulation","embedded",s)
    field("UserTraining","flags",404,"u8","",s)
    elements("TrainingGlobals","users",0,"UserTraining",4,s)
    field("TrainingGlobals","text_id",1728,"u32","",s)
    field("TrainingGlobals","shown",1732,"u8","",s)

    s="crates/engine/sim-players/src/scripted_hud_messages.rs:3-7, crates/engine/sim-bridge/src/boundary/mixed30.rs:10-27, sim-script/src/natives/world.rs:107-111"
    stateRoot("0x005023f4","ScriptedHudGlobals","","sim-players","simulation",s)
    owner("UserMessageList","",1248,"sim-players","simulation","embedded",s)
    owner("ScriptedHudMessage","",136,"sim-players","simulation","embedded",s)
    elements("ScriptedHudGlobals","users",0,"UserMessageList",4,s)
    elements("UserMessageList","messages",0,"ScriptedHudMessage",4,s)
    field("ScriptedHudMessage","used",130,"u8","",s)
    field("ScriptedHudGlobals","help_flash_tick",4992,"u32","",s)

    s="crates/apps/boot/src/object_types.rs:37,609-622, crates/hooking/guest-layout/src/global.rs:128"
    stateRoot("0x004cf784","ReplicationTypeRegistry","","sim-net","simulation",s)

    s="crates/engine/sim-players/src/seats/first_person/block.rs:1-25"
    stateRoot("0x004e9bc8","FirstPersonBlock",8396,"sim-players","simulation",s)
    field("FirstPersonBlock","unit",4,"u32","",s)
    owner("FirstPersonWeaponSlot","",4112,"sim-players","simulation","embedded",s)
    elements("FirstPersonBlock","weapons",12,"FirstPersonWeaponSlot",2,s)
    field("FirstPersonWeaponSlot","weapon",4,"u32","",s)

    s="crates/engine/sim-objects/src/object_walks.rs:40-46,188-204"
    stateRoot("0x005107f0","ObjectWalkGlobals","","sim-objects","simulation",s)
    field("ObjectWalkGlobals","early_mover_count",7552,"i32","",s)
    s="crates/engine/sim-objects/src/functions/evaluator.rs:64-65,914-926"
    stateRoot("0x005107f4","ObjectFunctionVariables","","sim-objects","simulation",s)
    t="ObjectFunctionVariable"
    owner(t,"",20,"sim-objects","simulation","embedded",s)
    elements("ObjectFunctionVariables","variables",0,t,32,s)
    elements("ObjectFunctionVariables","owners",640,"u32",32,s)
    field(t,"name",0,"u32","",s)
    field(t,"start",4,"f32","",s)
    field(t,"end",8,"f32","",s)
    field(t,"start_tick",12,"u32","",s)
    field(t,"duration",16,"i32","",s)

    s="crates/apps/boot/src/effect_queries.rs:32,1217, crates/engine/sim-script/src/natives/world.rs:37-40,48-61"
    t="PlayerEffectGlobals"
    stateRoot("0x00510c5c",t,688,"sim-effects","simulation",s)
    field(t,"fade_start",0,"i32","",s)
    field(t,"fade_ticks",4,"u16","",s)
    field(t,"intensity",32,"f32","",s)
    stateRoot("0x0051ebe4","SoundDriver","","sim-sound","simulation","crates/hooking/guest-layout/src/global.rs:171, crates/engine/sim-bridge/src/sim_sound/lifecycle.rs:23")
    stateRoot("0x0051ebd4","SoundGestalt","","sim-sound","simulation","crates/apps/boot/src/sound_update_methods/impulse.rs:16,495,697")
    stateRoot("0x0051ebf4","SoundEffectGlobals",40,"sim-sound","simulation","crates/apps/boot/src/effect_queries.rs:37,1181-1186,1270")
    stateRoot("0x004e649c","ResourceCache","","sim-objects","simulation","crates/engine/sim-bridge/src/sim_sound/mouth.rs:19,48")

    s="crates/extensions/game-core/src/hud_kit.rs:163-172"
    stateRoot("0x005023f8","UserNavpoints",48,"sim-players","simulation",s)
    owner("HudNavpoint","",12,"sim-players","simulation","embedded",s)
    elements("UserNavpoints","slots",0,"HudNavpoint",4,s)
    field("HudNavpoint","height",4,"f32","",s)

    s="crates/engine/sim-objects/src/pool_setup.rs:7-8, physics_components.rs:5, sim-bridge/src/sim_pool_setup.rs:10"
    owner("AllocatorMethods","","","sim-world","simulation","",s)
    field("AllocatorMethods","allocate",0,"u32","",s)
    stateRoot("0x00510c2c","GameStateAllocator","","sim-world","simulation",s)
    stateRoot("0x00468758","SystemAllocator","","sim-world","simulation",s)
    field("GameStateAllocator","methods",0,"u32","AllocatorMethods",s)
    field("SystemAllocator","methods",0,"u32","AllocatorMethods",s)
}
