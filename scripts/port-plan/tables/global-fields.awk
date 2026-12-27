# Direct image storage. The owner offset and the image offset must agree.
# Unlike root(), these are values in place, not pointers to an allocation.
function direct(t,base,n,pos,ty,count,s,    a,w,stride,kind){
    if(n~/^(read_|set_)/)fail("reserved global field " t "." n)
    a=number(base)+pos
    if(count!=""){
        stride=(ty in size?size[ty]:width[ty])
        elements(t,n,pos,ty,count,s)
        w=stride*count
        kind="array"
    }else{
        field(t,n,pos,ty,"",s)
        w=width[ty]
        kind="scalar"
    }
    extent(a,w)
    printf "%08x\t%d\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n",a,w,t,n,kind,stride,count,ty,s > globals
}
function globalFields(    t,s){
    s="crates/extensions/game-rules/src/actor_net/creature.rs:269-275, " location["SIM_NETWORK_TIME_OVERRIDE"]
    t="NetworkTimeOverride"
    owner(t,"",8,"sim-net","simulation","global",s)
    direct(t,address["SIM_NETWORK_TIME_OVERRIDE"],"enabled",0,"u8","",s)
    direct(t,address["SIM_NETWORK_TIME_OVERRIDE"],"milliseconds",4,"u32","",s)

    s="crates/engine/engine/src/envelope.rs:255-274"
    t="SimulationRunGate"
    owner(t,"","","sim-game","simulation","global",s)
    direct(t,"0x004cf770","enabled",0,"u8","",s)
    direct(t,"0x004cf770","held",2,"u8","",s)

    s="crates/engine/sim-effects/src/random.rs:6-19, crates/live/theater-state/src/capture.rs:242-251"
    t="RandomStream"
    owner(t,"",8,"sim-effects","simulation","",s)
    field(t,"object_seed",0,"u32","",s)
    field(t,"decal_seed",4,"u32","",s)
    root("RANDOM_SEEDS",t)

    s="crates/engine/engine/src/light_passes.rs:62-66,119-135"
    t="LightPassState"
    owner(t,"","","native-render","renderer","global",s)
    direct(t,"0x004ba014","flags",0,"u32","",s)
    direct(t,"0x004ba014","active",4,"u8","",s)

    s="crates/engine/engine/src/hs_runtime/host.rs:65,278, crates/engine/engine/src/lifecycle.rs:68,512"
    owner("LoadedBsp","",2,"sim-game","simulation","global",s)
    direct("LoadedBsp","0x004686c4","index",0,"u16","",s)

    s="crates/extensions/game-core/src/sim_glue/hosted.rs:67, " location["NETWORK_READY"]
    owner("NetworkStatus","",1,"sim-net","simulation","global",s)
    direct("NetworkStatus",address["NETWORK_READY"],"ready",0,"u8","",s)

    s="docs/retail/live-boundary.md:191, 0006c7c0 and 0006c7e0 read a word"
    owner("OnlineLogon","",4,"sim-net","simulation","global",s)
    direct("OnlineLogon","0x00467214","task_handle",0,"u32","",s)
    s="docs/live/live-hle/live-motd.md:326, 00193f50 reads a halfword"
    owner("HopperReadiness","",2,"sim-net","simulation","global",s)
    direct("HopperReadiness","0x0047d8fc","status",0,"u16","",s)

    s="crates/extensions/game-core/src/level_boot/loading_widget.rs:16,152, crates/extensions/game-core/src/lobby_tabs/switch.rs:70-72"
    t="CampaignDifficulty"
    owner(t,"",8,"sim-game","simulation","global",s)
    direct(t,"0x00510994","session",0,"u32","",s)
    direct(t,"0x00510994","profile",4,"u32","",s)

    s="crates/extensions/game-core/src/appearance.rs:56-68,417-422"
    t="LocalPlayerSlot"
    owner(t,"",3184,"sim-players","simulation","embedded",s)
    field(t,"flags",0,"u32","",s)
    field(t,"local_user",4,"i32","",s)
    elements(t,"name",3100,"u16",32,s)
    owner("LocalPlayerSlots","",4*3184,"sim-players","simulation","global",s)
    direct("LocalPlayerSlots",address["PLAYER_SLOTS"],"slots",0,t,4,s)

    s="crates/engine/sim-net/src/storage_requests.rs:3, crates/engine/sim-bridge/src/boundary/sessions.rs:30-32,861-928"
    t="StorageRequest"
    owner(t,"",20,"sim-net","simulation","embedded",s)
    field(t,"state",0,"u32","",s)
    field(t,"handle",4,"u32","",s)
    elements(t,"data",8,"u32",2,s)
    owner("StorageQueue","",32*(4+20),"sim-net","simulation","global",s)
    direct("StorageQueue","0x004d8ba8","order",0,"u32",32,s)
    direct("StorageQueue","0x004d8ba8","requests",128,t,32,s)

    s="crates/engine/sim-ai/src/top_tail.rs:304-334, crates/engine/sim-ai/src/store.rs:118, 001caae0 and 001cab80"
    t="ScratchBuffer"
    owner(t,"",12,"sim-ai","simulation","embedded",s)
    field(t,"used",0,"u8","",s)
    field(t,"base",4,"u32","",s)
    field(t,"size",8,"u32","",s)
    owner("ScratchPool","",24,"sim-ai","simulation","global",s)
    direct("ScratchPool","0x004f55b4","buffers",0,t,2,s)
}

function displayAndScriptFields(    t,s,b){
    s="crates/engine/sim-bridge/src/boundary/port24.rs:12,30-39, crates/engine/sim-havok/src/layout.rs:165-181"
    stateRoot("0x00480174","HkSingletonInitializer","","sim-havok","simulation",s)
    field("HkSingletonInitializer","next",4,"u32","HkSingletonInitializer",s)

    s="crates/engine/engine/src/hs_runtime/builtins/evaluator_methods.rs:6-11,121-140"
    stateRoot("0x004e6740","ScenarioInterpolators","","sim-script","simulation",s)
    field("ScenarioInterpolators","last_name",0,"u32","",s)

    s="crates/engine/sim-net/src/rate.rs:18-20, crates/engine/sim-bridge/src/net_diff.rs:142"
    owner("VideoTiming","",2,"gfx","platform","global",s)
    direct("VideoTiming","0x00485ac0","refresh_hz",0,"i16","",s)

    # The bitmap covers 512 tests. This does not prove that the entry
    # table holds 512 records (the last would overlap the count).
    s="crates/engine/scene-extract/src/flares.rs:26-40,103,163-189"
    t="FlareState";b=number("0x0051f408")
    owner(t,"",number("0x005234c8")-b,"native-render","renderer","global",s)
    direct(t,b,"enabled",0,"u8","",s)
    direct(t,b,"count",number("0x005233ec")-b,"i32","",s)
    direct(t,b,"ended",number("0x005233f0")-b,"u32",48,s)
    direct(t,b,"array_frame",number("0x005234b0")-b,"u32","",s)
    direct(t,b,"last_view_read",number("0x005234b4")-b,"u32",4,s)
    direct(t,b,"current_view",number("0x005234c4")-b,"u32","",s)
}

function mapFields(    t,s){
    t="KillVolumeState"
    s="crates/engine/engine/src/lifecycle.rs:215,261-279, crates/engine/sim-game/src/kill_volumes.rs:1-16"
    stateRoot("0x0051e9c8",t,"","sim-game","simulation",s)
    elements(t,"disabled",0,"u32",8,s)
    field(t,"live",32,"u8","",s)

    t="PhysicsConstants"
    s="crates/engine/engine/src/lifecycle.rs:212-256, crates/engine/sim-game/src/physics_constants.rs:1-14, crates/engine/sim-script/src/natives/world.rs:82-89"
    stateRoot("0x0051e9c4",t,"","sim-game","simulation",s)
    field(t,"gravity",0,"f32","",s)
    elements(t,"other_scalars",4,"f32",2,s)
    elements(t,"velocity_frame",12,"f32",3,s)
    field(t,"adhesion_until",24,"i32","",s)
}
