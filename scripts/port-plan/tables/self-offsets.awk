# Signed byte displacements from the same body, never absolute pointers.
BEGIN { FS=OFS="\t" }
FILENAME==ARGV[1] { size[$1]=$3; next }
$4==2 && $5=="i16" { offset[$1,$2]=$3 }
function bind(t,n,pos,child,stride){
    if(!((t,n) in offset) || !(child in size))return
    if(offset[t,n]!=pos || pos+2>size[t] || (stride!="" && size[child]!=stride)){
        print "inconsistent self offset " t "." n > "/dev/stderr"
        exit 1
    }
    print t,pos,child,stride
}
END {
    print "type","field_offset","target","stride"
    bind("ObjectDatum","orientation_offset",270,"RealOrientation",32)
    bind("ObjectDatum","other_orientation_offset",274,"RealOrientation",32)
    bind("ObjectDatum","nodes_offset",278,"RealMatrix4x3",52)
    bind("ObjectDatum","animation_manager",298,"ObjectAnimationManager","")
    bind("UnitDatum","animation_state_offset",830,"UnitAnimationState","")
    bind("UnitDatum","dialogue_offset",834,"UnitDialogueState","")
    bind("UnitDatum","state_offset",838,"UnitState","")
}
