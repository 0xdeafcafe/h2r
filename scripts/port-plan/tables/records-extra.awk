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
function layouts(){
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
