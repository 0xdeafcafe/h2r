# Render submission facts. Source offsets describe the original record only.
# Keep pointer slots four bytes even when their owned targets are collections.
function fail(s){bad=1; print "render: " s > "/dev/stderr";exit 1}
function owner(t,original,size,storage,capacity,source,crate,side) {
    if(original=="") original=t
    if(t in sizes || (original in known && known[original]!=t)) fail("ambiguous owner " original)
    sizes[t]=size; stores[t]=storage
    if(!crate) crate="frame-scene"
    if(!side) side="renderer"
    definition[t]=t OFS original OFS size OFS crate OFS side OFS source OFS storage OFS capacity
}
function field(name,offset,width,ty,ptr,source,    i) {
    if(!source) source=proof
    if(!(o in sizes)||!source||width<=0||(sizes[o]!="" && offset+width>sizes[o]))fail(o "." name)
    for(i=offset;i<offset+width;i++)if(used[o,i]++)fail("overlap " o "." name)
    generated[o,name]=offset OFS width OFS ty OFS ptr
    if(ptr!="") pointers[ptr]=1
    print o,name,offset,width,ty,ptr,source,"","" > fields
}
# Overlay a tag block without discarding other layout or extension fields.
function block(t,name,offset,target) {
    if(!(t in oldkey)) return
    o=t; sizes[t]=oldsize[t]
    blocks[t,name]=offset
    field(name "_count",offset,4,"i32")
    field(name,offset+4,4,"u32",target)
}
function global(name,offset,width,ty,kind,stride,count,    addr,i) {
    addr=base+offset
    if(stores[o]!="global"||((kind=="array"||kind=="header_array") && (stride*count!=width || stride<=0)))fail(name)
    for(i=addr;i<addr+width;i++)if(taken[i]++)fail("global overlap " name)
    if(kind=="pointer") field(name,offset,4,"u32",ty=="u16"?"":ty)
    else field(name,offset,width,count!=""?"[" ty "; " count "]":ty)
    printf "%08x\t%d\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n",addr,width,o,name,kind,stride,count,ty,proof > globals
}
function hex(s,   n,i,pos) {
    n=0
    for(i=1;i<=length(s);i++){pos=index("0123456789abcdef",substr(s,i,1)); if(!pos)fail(s); n=16*n+pos-1}
    return n
}
BEGIN{
    FS=OFS="\t"
    owners=out "/owners";fields=out "/fields";globals=out "/globals"
    print "address","bytes","owner","field","kind","stride","count","rust_type","source" > globals
}
FILENAME==ARGV[1] {
    if(NF!=8)fail("owner schema")
    if(FNR==1){print > owners;next}
    known[$2]=$1; rows[++n]=$0; types[n]=$1;oldsize[$1]=$3; oldkey[$1]=$2
    next
}
FILENAME==ARGV[2] {
    if(NF!=9)fail("field schema")
    if(FNR==1)print > fields
    else{data[++m]=$0;fieldtype[m]=$1}
    next
}
END {
    if(bad)exit 1
    light="crates/engine/engine/src/render/light_gather/"
    part=light "first_person_items.rs:"
    list=light "items.rs:"
    bridge="crates/engine/render-bridge/src/"
    node=bridge "native_scene_lists/transparents.rs:"
    geo=bridge "native_world/scene_build.rs:"
    particle="crates/engine/engine/src/particle_walk.rs:193-200"
    proof=part "114-124, first_person.rs:768"
    o="RenderPartInfo"; owner(o,"render_part_info",44,"embedded","",proof)
    field("shader",0,4,"u32")
    field("centre",4,12,"[f32; 3]")
    field("bias",16,4,"f32")
    field("has_plane",20,1,"u8","","00041040 render_part_info +20")
    field("plane",24,16,"[f32; 4]","","00041040 render_part_info +24..39")
    field("size",40,4,"f32")
    proof=geo "10-13,87-114"
    o="RenderedGeometry"; owner(o,"s_rendered_geometry",24,"embedded","",proof)
    field("implementation_index",4,1,"u8")
    field("geometry_kind",5,1,"u8")
    field("vertex_class",8,2,"u16")
    field("sort_id",12,4,"u32")
    # Implementation and lighting pointers require concrete target owners.
    proof="crates/engine/scene-extract/src/transparent.rs:7-18, " part "909-920"
    o="RasterizerTransparentNode";owner(o,"s_rasterizer_transparent_node",112,"pool",1024,proof)
    field("sort_class",0,4,"i32")
    field("depth",4,4,"f32")
    field("reserved_08",8,4,"u32")
    field("has_plane",12,1,"u8")
    field("plane",16,16,"[f32; 4]")
    field("draw_callback",32,4,"u32")
    field("shader",36,4,"u32")
    field("argument",40,4,"u32")
    field("position",100,12,"[f32; 3]")
    proof=list "89-92,262-281"
    o="RenderPrimitive";owner(o,"",24,"heap","",proof)
    field("build_callback",0,4,"u32")
    field("draw_callback",4,4,"u32")
    field("flags",20,1,"u8","","0003b9d0 primitive byte +20, " list "278")
    field("shader",8,4,"u32")
    field("argument",12,4,"u32")
    field("layers",16,4,"u32")
    field("lod",21,1,"u8")
    proof=list "89-92,233-258, 0003b8a0 header capacities 2560/1024/512 via items"
    o="RenderPrimitiveList";owner(o,"c_render_primitive_list",24,"embedded","",proof)
    field("capacity",0,4,"i32")
    field("count",4,4,"i32")
    field("layers",8,4,"u32")
    field("first",12,4,"u32")
    field("items",20,4,"u32","RenderPrimitive")
    o="RenderPrimitiveLists";owner(o,"",72,"global","",proof)
    base=hex("004c1a48");global("headers",0,72,"RenderPrimitiveList","header_array",24,3)
    proof=node "5-14,115-116, " part "54-60"
    o="TransparentGeometry";owner(o,"","","global","",proof)
    base=hex("004b6280")
    global("count",0,4,"i32","scalar")
    global("mark",4,4,"u32","scalar")
    global("nodes",8,4,"RasterizerTransparentNode","pointer")
    global("indices",12,4,"u16","pointer")
    global("overflow",17,1,"u8","scalar")
    proof=node "14-15, crates/engine/sim-effects/src/particle/inputs.rs:50-51"
    o="RenderCamera";owner(o,"","","global","",proof)
    base=hex("00485618")
    global("position",0,12,"f32","array",4,3)
    global("forward",12,12,"f32","array",4,3)
    global("up",24,12,"f32","array",4,3)
    proof="crates/engine/scene-extract/src/layout/objects.rs:17-25, " list "473-510, " part "356-358, " bridge "native_scene_lists/records.rs:27"
    o="RenderRecord";owner(o,"",32,"embedded","",proof)
    field("flags",0,4,"u32")
    field("render_model",4,4,"u32","",geo "32-43 tag index, low 16 bits select entry")
    field("node_offset",8,4,"i32")
    field("packed_section",12,4,"u32")
    field("subpart_mask",20,4,"u32")
    field("alpha",26,1,"u8")
    o="RenderRecords";owner(o,"",32*850,"global","",proof)
    base=hex("004ba138");global("records",0,32*850,"RenderRecord","array",32,850)
    proof=light "visible.rs:32, " list "100, 0001bf50"
    o="RenderScaleConstants";owner(o,"",8,"global","",proof)
    base=hex("0045dc0c")
    global("size_factor",0,4,"f32","scalar")
    global("alpha_scale",4,4,"f32","scalar")
    proof=list "99,538-567"
    o="RenderScreenScale";owner(o,"",4,"global","",proof)
    base=hex("004670e4");global("screen_scale",0,4,"f32","scalar")
    proof=list "101-122,338-360"
    o="RenderLodBias";owner(o,"",32,"global","",proof)
    base=hex("00485b28");global("scales",0,32,"f32","array",4,8)
    o="RenderLodMode";owner(o,"",1,"global","",proof)
    base=hex("004ba019");global("double_lod",0,1,"u8","scalar")
    proof=list "93,510-533"
    if("StructureBsp" in oldkey){
        o="RenderStructure";owner(o,"",4,"global","",proof)
        base=hex("004e0348");global("active_bsp",0,4,"StructureBsp","pointer")
    }
    proof=particle
    o="ParticleDefinitionInterface";owner(o,"c_particle_definition_interface",12,"embedded","",proof,"sim-effects","simulation")
    field("tag",4,4,"u32")
    o="RenderParticleInterfaces";owner(o,"",24,"global","",proof,"sim-effects","simulation")
    base=hex("00479868")
    global("sprite",0,12,"ParticleDefinitionInterface","scalar")
    global("model",12,12,"ParticleDefinitionInterface","scalar")
    proof="crates/hooking/guest-layout/src/tag.rs:22-29"
    o="TagEntry";owner(o,"",16,"heap","",proof,"sim-tags","simulation")
    field("group",0,4,"u32")
    field("datum",4,4,"u32")
    field("payload",8,4,"u32","TagPayload")
    field("data_size",12,4,"u32")
    # The group selects a concrete payload. A tag index is never a pointer.
    owner("TagPayload","","","heap","",proof,"sim-tags","simulation")
    # Submission reads these bits even for particles. Keep the actual byte
    # slices, not shader semantics or a second overlapping descriptor.
    defs="crates/formats/tag-defs-data/defs/"
    proof=defs "PRTM.txt:3,6,9, effe.txt property, 00041040 and 00041490"
    o="ParticleModelPayload";owner(o,"tag_PRTM",220,"heap","",proof,"sim-tags","renderer")
    field("padding_16",22,1,"u8")
    field("scale_y_function_address_low",60,2,"u16")
    proof=defs "prt3.txt:5,13,23, effe.txt property, 00041040 and 00041490"
    o="ParticlePayload";owner(o,"tag_prt3",188,"heap","",proof,"sim-tags","renderer")
    field("parameters_count_low",20,2,"u16")
    field("parameters_count_byte_2",22,1,"u8")
    field("parameters_count_byte_3",23,1,"u8")
    field("size_input_bits",60,2,"u16")
    variants=out "/variants.tsv"
    print "union","variant" > variants
    print "TagPayload","ShaderPayload" > variants
    print "TagPayload","TemplatePayload" > variants
    if("RenderModelDefinition" in oldkey)print "TagPayload","RenderModelDefinition" > variants
    print "TagPayload","ParticleModelPayload" > variants
    print "TagPayload","ParticlePayload" > variants
    proof=list "309-331, 0001bf50"
    o="ShaderPayload";owner(o,"","","heap","",proof)
    field("flags",22,1,"u8","","crates/engine/frame-scene/src/layer_sort.rs:102")
    field("template_reference",36,4,"u32","TemplateReference")
    field("classification",60,2,"u16")
    o="TemplateReference";owner(o,"","","embedded","",proof)
    field("template_index",0,4,"u32")
    o="TemplatePayload";owner(o,"","","heap","",proof)
    field("lod_table",92,4,"u32","LodTable")
    o="LodTable";owner(o,"","","embedded","",proof)
    field("level_count",0,4,"i32")
    field("levels",4,4,"u32","LodLevel")
    proof=list "332-380, 0001bf50"
    o="LodLevel";owner(o,"",10,"embedded","",proof)
    field("layer_mask",2,4,"u32")
    field("threshold",6,4,"f32")
    proof=geo "30-64, 00041040"
    o="RenderModelSection";owner(o,"tag_mode_sections",92,"embedded","",proof)
    field("geometry",52,4,"u32","GeometrySection")
    o="StructureCluster";owner(o,"structure_cluster",176,"embedded","",proof,"sim-collision","simulation")
    field("geometry",80,4,"u32","GeometrySection")
    o="InstancedGeometryDefinition";owner(o,"tag_sbsp_instanced_geometry_definitions",200,"embedded","",proof)
    field("geometry",80,4,"u32","GeometrySection")
    o="GeometrySection"
    if(o in oldkey)sizes[o]=oldsize[o]
    else owner(o,"geometry_section","","embedded","",proof)
    field("parts",4,4,"u32","GeometryPart")
    o="GeometryPart"
    if(o in oldkey)sizes[o]=oldsize[o]
    else owner(o,"geometry_part",72,"embedded","",proof,"level-geo")
    field("kind",0,2,"u16")
    block("RenderModelDefinition","sections",36,"RenderModelSection")
    block("StructureBsp","clusters",156,"StructureCluster")
    block("StructureBsp","instanced_geometry_definitions",312,"InstancedGeometryDefinition")
    block("StructureBsp","instanced_geometry_instances",320,"WidePlacement")
    proof="00041490 real_point3d, " part "114-124"
    o="RealPoint3d";owner(o,"real_point3d",12,"embedded","",proof,"frame-scene","shared")
    field("x",0,4,"f32")
    field("y",4,4,"f32")
    field("z",8,4,"f32")
    proof="crates/hooking/guest-layout/src/global.rs:117, 00137bd0 signed low 16-bit index"
    o="RenderTagTable";owner(o,"",4,"global","",proof,"sim-tags","simulation")
    base=hex("004e3b44");global("entries",0,4,"TagEntry","pointer")
    for(t in pointers)if(!(t in definition) && !(t in oldkey))fail("unknown pointee " t)
    for(i=1;i<=n;i++){
        t=types[i]
        if(!(t in definition)){print rows[i] > owners;continue}
        split(definition[t],r,FS)
        if(oldkey[t]!=r[2]||(oldsize[t]!="" && oldsize[t]!=sizes[t]))fail("owner conflict " t)
    }
    for(i=1;i<=m;i++){
        split(data[i],r,FS)
        t=r[1]; name=r[2]
        if(t=="RenderRecord" && name=="render_model" && r[3]==4 && r[4]==4 && r[5]=="u32" && r[6]=="RenderModelDefinition")r[6]=""
        if((t,name) in blocks && r[3]==blocks[t,name] && r[4]==8 && r[5]=="[u8; 8]" && !r[6] && !r[8] && !r[9])continue
        if(!(t in definition) && !((t,name) in generated)){
            if(t in sizes)for(j=r[3];j<r[3]+r[4];j++)if((t,j) in used)fail("overlap " t "." name)
            print data[i] > fields
            continue
        }
        if(generated[r[1],r[2]]!=(r[3] OFS r[4] OFS r[5] OFS r[6])||r[8]!=""||r[9]!="") fail("field conflict " r[1] "." r[2])
    }
    for(t in definition)print definition[t] > owners
}
