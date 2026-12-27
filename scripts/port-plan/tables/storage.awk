# Describe existing storage. No change to owner identity, crate or field layout.
BEGIN {
    FS=OFS="\t"
    pool["actors"]="ActorDatum";pool["props"]="PropDatum"
    pool["prop_refs"]="PropRefDatum";pool["clumps"]="ClumpDatum"
}
FILENAME==ARGV[1] {
    if(/pub const RETAIL: Self = Self/){retail=1;next}
    if(/};/)retail=0
    if(retail){
        split($0,b,/[ :,]+/)
        if(b[2] in pool && b[3]~/^[0-9]+$/){
            t=pool[b[2]];cap[t]=b[3];proof[t]=FILENAME ":" FNR
        }
    }
    next
}
FNR==1 {print $0,"storage","capacity";next}
{
    t=$1;storage=""
    if(NF!=6){print "expected six input columns" > "/dev/stderr";exit 1}
    if(cap[t]!="") storage="datum_array"
    if(t=="ObjectHeaderDatum"){storage="datum_array";cap[t]=2048;proof[t]="docs/engine/sim-world/sim-world-design.md:89"}
    if(t~/^(ObjectDatum|UnitDatum)$/){storage="pool";proof[t]="docs/engine/sim-world/sim-world-design.md:89"}
    if(t~/^(GameGlobals|GameEngineGlobals|GameTime|PlayerGlobals)$/){storage="global";proof[t]="crates/hooking/guest-layout/src/global.rs"}
    if(t=="GameEngineGlobals"){$3=3228;proof[t]="docs/retail/live-gamestate.md:231"}
    if(t=="GameOptions"){storage="embedded";$3=4376;proof[t]="docs/retail/live-gamestate.md:18"}
    if(t=="GameVariant"){storage="embedded";$3=304;proof[t]="crates/hooking/guest-layout/src/game.rs:81, crates/formats/variants/src/record.rs:21"}
    if(proof[t]!="")$6=$6 ", " proof[t]
    print $0,storage,cap[t]
}
