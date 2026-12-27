# Follow named block element links from proven tag roots. A size or an
# offset alone never identifies an owner. Keep runtime fields authoritative.
function fail(s){bad=1;print "tag fields: " s > "/dev/stderr";exit 1}
function bind(record,t) {
    if(!(t in known))return
    if(record in owner && owner[record]!=t)fail("ambiguous owner " record)
    owner[record]=t
}
function rust(record,    words,n,j,name) {
    n=split(record,words,"_");name=""
    for(j=1;j<=n;j++)name=name toupper(substr(words[j],1,1)) substr(words[j],2)
    return name
}
function add(t,name,pos,w,ty,ptr,src,   j) {
    if(name !~ /^[a-zA-Z_][a-zA-Z_0-9]*$/ || name~/^(pad_|reserved_|unknown_)/)return
    if(name=="type")name="kind"
    if((t,name) in named || w<=0 || pos<0 || pos+w>span[t])return
    for(j=pos;j<pos+w;j++)if((t,j) in used)return
    for(j=pos;j<pos+w;j++)used[t,j]=1
    named[t,name]=1
    print t,name,pos,w,ty,ptr,src,"","" > fields
}
BEGIN {
    FS=OFS="\t"; owners=out "/owners";fields=out "/fields"
    width["u8"]=width["i8"]=1; width["u16"]=width["i16"]=2
    width["u32"]=width["i32"]=width["f32"]=4
}
FILENAME==ARGV[1] {
    if(NF!=8)fail("owner schema")
    if(FNR==1){print >owners;next}
    known[$1]=1;span[$1]=$3;old[++n]=$0
    if($2~/^tag_/)bind($2,$1)
    next
}
FILENAME==ARGV[2] {
    if(NF!=9)fail("field schema")
    if(FNR==1){print >fields;next}
    previous[++m]=$0
    next
}
FILENAME==ARGV[3] {
    if($3~/^tag_/ && $4~/^tag-defs-data\/defs\//)bind($3,$2)
    next
}
$1=="tags" {
    if(NF!=11)fail("knowledge schema")
    if($6==""){
        if($3 in size)fail("duplicate record " $3)
        size[$3]=$4; evidence[$3]=$5 ", h2-knowledge.json:tags[" $2 "]"
    }else{
        facts[++nf]=$0
        if($9=="block" && $8==8 && $11!="")child[$3,$6]=$11
    }
}
END{
    if(bad)exit 1
    bind("tag_shad","ShaderPayload");bind("tag_shad_postprocess","TemplateReference")
    bind("tag_stem","TemplatePayload");bind("tag_stem_postprocess","LodTable")
    bind("tag_stem_postprocess_lods","LodLevel");bind("tag_sbsp_clusters","StructureCluster")
    # Reach a fixed point even when the catalog lists children first.
    do {
        changed=0
        for(k in child){
            split(k,b,SUBSEP);r=child[k]
            if(!(b[1] in owner) || !(r in size) || r in owner)continue
            t=rust(r)
            if(t in known || t !~ /^Tag[A-Za-z0-9]+$/)fail("ambiguous record " r)
            owner[r]=t;known[t]=1;span[t]=size[r];changed++
            print t,r,size[r],"sim-tags","shared",evidence[r],"embedded","" >owners
        }
    }while(changed)
    for(r in owner)if(r in size){
        t=owner[r]
        if(span[t]!="" && span[t]!=size[r])fail("size mismatch " r)
        span[t]=size[r];mapped[t]=1
        if(!(t in typeRecord) || r<typeRecord[t])typeRecord[t]=r
    }
    for(i=1;i<=n;i++){
        split(old[i],a,FS);t=a[1]
        if(a[3]=="" && span[t]!=""){
            a[3]=span[t]
            print t,a[2],a[3],a[4],a[5],a[6] ", tag schema " typeRecord[t],a[7],a[8] >owners
        }else print old[i] >owners
    }
    for(i=1;i<=nf;i++){
        split(facts[i],a,FS)
        if(!(a[3] in owner))continue
        if(a[8]==8 && ((a[9]=="block" && a[11] in owner) || (a[9]=="ref" && a[10]==1)))
            descriptor[owner[a[3]],a[6],a[7]]=1
    }
    for(i=1;i<=m;i++){
        split(previous[i],a,FS);t=a[1]
        if((t,a[2],a[3]) in descriptor && a[4]==8 && a[5]=="[u8; 8]" && a[6]=="" && a[8]=="" && a[9]=="")continue
        print previous[i] >fields;named[t,a[2]]=1
        if(t in mapped)for(j=a[3];j<a[3]+a[4];j++)used[t,j]=1
    }
    for(i=1;i<=nf;i++){
        split(facts[i],a,FS);r=a[3];if(!(r in owner))continue
        t=owner[r];name=a[6];pos=a[7]+0;w=a[8]+0;ty=a[9];src=evidence[r]
        if(pos<0 || w<=0 || pos+w>size[r])fail("invalid extent " r "." name)
        if(ty=="block" && w==8 && (a[11] in owner)){
            add(t,name "_count",pos,4,"i32","",src)
            add(t,name,pos+4,4,"u32",owner[a[11]],src)
        }else if(ty=="ref" && w==8 && a[10]==1){
            # A tag index is a datum, never an address of its payload.
            add(t,name "_group",pos,4,"u32","",src)
            add(t,name "_index",pos+4,4,"u32","",src)
        }else{
            if(ty=="datum")ty="u32"
            if(!(ty in width) || width[ty]*a[10]!=w)continue
            if(a[10]>1)ty="[" ty "; " a[10] "]"
            add(t,name,pos,w,ty,"",src)
        }
    }
}
