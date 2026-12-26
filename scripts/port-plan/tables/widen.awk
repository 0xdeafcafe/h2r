# Keep offsets and byte spans in the image coordinate system. The Rust
# destination can grow without moving the next image field.
BEGIN {
    FS=OFS="\t"
    root="crates/engine/level-geo/src/"
    render=root "render.rs:"
    bsp=root "wide_bsp.rs:"
    lit=root "lit.rs:"
    split("tag_sbsp_clusters tag_sbsp_instanced_geometry_definitions tag_ltmp_groups_cluster_geometry tag_ltmp_groups_instance_geometry",base," ")
    alias("GeometryPart","geometry_part",72,"renderer",render 30)
    for (i in base) {
        b=base[i] "_embedded_section_"
        alias("GeometryPart",b "parts",72,"renderer",render 30)
        alias("WideSubpart",b "subparts",8,"renderer",render 57)
        alias("WideSectionIndex",b "indices",2,"renderer",render 72)
    }
    alias("GeometrySectionInfo","geometry_section_info","","renderer",render 67)
    field("GeometrySectionInfo","vertex_count",0,2,render 69)
    field("GeometrySectionInfo","opaque_vertices",12,2,render 82)
    field("WideSectionIndex","index",0,2,render 72)
    field("GeometryPart","first_index",6,2,render 35)
    field("GeometryPart","index_count",8,2,render 36)
    field("GeometryPart","first_subpart",10,2,render 37)
    field("GeometryPart","subpart_count",12,2,render 38)
    field("WideSubpart","first_index",0,2,render 58)
    field("WideSubpart","index_count",2,2,render 59)
    field("WideSubpart","part",6,2,render 62)
    for (i=1;i<=2;i++) {
        b=(i==1?"tag_sbsp_collision_bsp_":"tag_sbsp_instanced_geometry_definitions_collision_")
        alias("WideNode",b "nodes_3d",8,"simulation",bsp 231)
        alias("WideLeaf",b "leaves",4,"simulation",bsp 239)
        alias("WideRef",b "references_2d",4,"simulation",bsp 249)
        alias("WideNode2d",b "nodes_2d",16,"simulation",bsp 255)
        alias("WideSurface",b "surfaces",8,"simulation",bsp 263)
        alias("WideEdge",b "edges",12,"simulation",bsp 277)
    }
    field("WideNode","plane",0,2,bsp 232)
    field("WideNode","child",2,6,bsp 233,"[u32; 2]")
    # first_ref additionally consumes seven bits of byte zero.
    field("WideLeaf","first_ref",2,2,bsp 242 " packed-high-bits-at-byte-0")
    field("WideRef","plane",0,2,bsp 248 " flagged15")
    field("WideRef","node",2,2,bsp 249 " child2d")
    field("WideNode2d","child",12,4,bsp 256 " child2d","[u32; 2]")
    field("WideSurface","plane",0,2,bsp 262 " flagged15")
    field("WideSurface","first_edge",2,2,bsp 266)
    field("WideEdge","vertex",0,4,bsp 277,"[u32; 2]")
    field("WideEdge","edge",4,4,bsp 277,"[u32; 2]")
    field("WideEdge","surface",8,4,bsp 277,"[u32; 2]")
    alias("WidePlacement","tag_sbsp_instanced_geometry_instances",88,"simulation",bsp 321)
    field("WidePlacement","definition",52,2,bsp 321 " signed load 000410c5 negative-is-none","i16")
    alias("LeafRun","tag_sbsp_structure_leaves",8,"renderer",lit 66)
    alias("LeafRun","tag_sbsp_instanced_geometry_definitions_surface_references",8,"renderer",lit 66)
    field("LeafRun","cluster",0,2,lit 70 " ClusterId")
    field("LeafRun","count",2,2,lit 71 " negative-is-zero")
    alias("LightmapEntry","tag_sbsp_leaf_triangles",8,"renderer",lit 78)
    alias("LightmapEntry","tag_sbsp_instanced_geometry_definitions_surface_triangles",8,"renderer",lit 78)
    field("LightmapEntry","first_index",0,2,lit 80)
    field("LightmapEntry","triangle",2,2,lit 82)
}
function alias(t,key,size,side,src){
    keys[key]=t
    owners[key]=t OFS key OFS size OFS "level-geo" OFS side OFS src OFS "embedded" OFS ""
}
function field(t,f,o,w,src,ty,    k,i){
    k=t SUBSEP o
    fields[k]=t OFS f OFS o OFS w OFS (ty?ty:"u32") OFS "" OFS "override:widen " src OFS "level-geo" OFS "GeometryLimits::Index"
    for(i=o;i<o+w;i++) occupied[t,i]=1
}
# Upgrade old table copies without changing the retail symbol join key.
function canonical(t){return t=="WidePart"?"GeometryPart":t=="WideSection"?"GeometrySectionInfo":t}
FNR>1 { $1=canonical($1) }
FILENAME==ARGV[1] {
    if(FNR==1){print > (out "/owner");next}
    if($2 in keys) {
        if(keys[$2]!=$1) {print "conflicting width owner: " $2 > "/dev/stderr";bad=1}
        next
    }
    print > (out "/owner")
    next
}
FNR==1 {
    if(NF==7) { $8="extension";$9="param" }
    if(NF!=9 || $8!="extension" || $9!="param"){bad=1;exit 1}
}
FNR>1 {
    if(NF==7){$8="";$9=""}
    $6=canonical($6)
    for(i=$3;i<$3+$4;i++) if(($1,i) in occupied) next
}
{print > (out "/field")}
END {
    if(bad) exit 1
    for(k in owners)print owners[k] > (out "/owner")
    for(k in fields)print fields[k] > (out "/field")
}
