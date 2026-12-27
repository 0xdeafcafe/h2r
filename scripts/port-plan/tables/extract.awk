# Input order: placement rules, original signatures, converter types, H2
# record declarations, recovered views. Never infer object size from last use.
BEGIN {
    FS=OFS="\t"
    owners=out "/owners"; fields=out "/fields"; modules=out "/modules"; rejects=out "/extraction-rejects"
    print "type","original","size","crate","side","source" > owners
    print "type","field","offset","width","rust_type","pointee","source" > fields
    print "module","crate","side","evidence" > modules
    print "type","field","offset","reason","source" > rejects
    width["bool"]=width["i8"]=width["u8"]=1
    width["i16"]=width["u16"]=2
    width["i32"]=width["u32"]=width["f32"]=4
    width["i64"]=width["u64"]=width["f64"]=8
    for(i=0;i<16;i++) hex[substr("0123456789abcdef",i+1,1)]=i
    OFMT=CONVFMT="%.0f"
}
function fail(msg){ print FILENAME ":" FNR ": " msg > "/dev/stderr"; failed=1; exit 1 }
function number(s,    i,n) {
    if (s ~ /^[0-9]+$/) return s+0
    if (s !~ /^0x[0-9a-fA-F]+$/) return -1
    for(i=3;i<=length(s);i++) n=16*n+hex[tolower(substr(s,i,1))]
    return n+0
}
function placement(t,c,s,src) {
    if (t in layout) return
    if (!(t in placementSeen)) {
        placementSeen[t]=1; crate[t]=c; side[t]=s; evidence[t]=src
    } else if (crate[t]!=c || side[t]!=s) {
        crate[t]=side[t]=""; evidence[t]="mixed or unknown accessors"
    }
}
function accessors(t,list,    ids,i,n,id) {
    n=split(list,ids,",")
    for(i=1;i<=n;i++) {
        id=ids[i]
        if (id=="") continue
        placement(t,where[id],domain[id],"signatures.tsv:" sigline[id])
    }
}
function put(t,name,off,w,rt,ptr,src,   j,key) {
    if(off<0 || !w || off+w>4294967296 || (size[t]!="" && off+w>size[t])) {
        print t,name,off,"invalid width or outside declared layout",src > rejects; return
    }
    key=t SUBSEP name
    if (key in names) {print t,name,off,"duplicate field",src > rejects;return}
    for(j=off;j<off+w;j++) if ((t,j) in used) {
        print t,name,off,"overlaps " used[t,j],src > rejects;return
    }
    for(j=off;j<off+w;j++) used[t,j]=name
    names[key]=1
    print t,name,off,w,rt,ptr,src > fields
}
FILENAME==ARGV[1] {
    if(FNR==1) next
    if(NF!=3 || $3!~/^(simulation|renderer|platform|shared)$/) fail("bad placement")
    pat[FNR]=$1; dest[FNR]=$2; group[FNR]=$3; last=FNR; next
}
FILENAME==ARGV[2] {
    if(FNR==1){if($2!="module"||$4!="signature")fail("need original signatures");next}
    if(NF!=4 || !$2) fail("bad signature")
    mod=$2; sub(/^.*:/,"",mod)
    for(i=2;i<=last;i++) if(mod ~ pat[i]) break
    where[$1]=dest[i]; domain[$1]=group[i]; sigline[$1]=FNR
    if (!($2 in seen)) {
        print $2,dest[i],group[i],"signatures.tsv:" FNR (i<=last?", tables/modules.tsv:" i:", unclassified") > modules
        seen[$2]=1
    }
    next
}
FILENAME==ARGV[3] {
    if(FNR==1){if($1!="type"||$2!="guest")fail("bad type header");next}
    if($3!="handle")next
    if($1 in source && original[$1]!=$2) fail("ambiguous type name")
    original[$1]=$2; source[$1]="types.tsv:" FNR; next
}
/^.*$/ && FILENAME ~ /\.rs$/ {
    if(FNR==1){active=0;t=""; file=FILENAME;sub(/^.*\//,"",file)}
    if($0~/^[ \t]*(guest_layout|crate)::(layout|record)! *\{/){active=1;t="";next}
    if(!active)next
    if($0~/^[ \t]*}/){active=0;t="";next}
    if($0~/^[ \t]*pub struct [a-zA-Z0-9_]+: /) {
        split($0,h,/[ ,:]+/); t=h[4]; bytes=number(h[5])
        if(bytes<=0)fail("unsupported layout declaration " $0)
        if(file=="generated.rs") t="Tag" t
        if(t=="Object") t="ObjectDatum"
        if(t=="DatumArray") t="DataArray"
        if(t=="PropRef") t="PropRefDatum"
        if(t=="GameEngine") t="GameEngineGlobals"
        if(t in source && t!="DataArray" && t!="PropRefDatum" && t!="ObjectDatum" && t!="GameOptions" && t!="GameVariant" && !(t in layout)) t="H2" t
        if(t in layout && size[t]!=bytes)fail("incompatible record sizes " t)
        layout[t]=1;size[t]=bytes
        source[t]=(source[t]!=""?source[t] ", ":"") FILENAME ":" FNR
        side[t]="simulation"
        if(file=="generated.rs"){crate[t]="sim-tags";side[t]="shared"}
        else if(file=="sound.rs")crate[t]="sim-sound"
        else if(file=="game.rs")crate[t]="sim-game"
        else if(file=="player.rs")crate[t]="sim-players"
        else if(file=="actor.rs"||FILENAME~/sim-ai\//)crate[t]="sim-ai"
        else if(file=="tag.rs"||file=="datum_array.rs"){crate[t]="guest-layout";side[t]="shared"}
        else crate[t]="sim-objects"
        next
    }
    if(t=="" || $0!~/^[ \t]*[A-Za-z0-9_ ]+ @ /)next
    line=$0; sub(/^[ \t]+/,"",line); sub(/,.*/,"",line)
    split(line,parts," @ "); sub(/^.* /,"",parts[1]); field=parts[1]
    split(parts[2],parts2,": "); off=number(parts2[1]); rt=parts2[2]
    if(rt=="Datum"||rt=="Option<DatumHandle>"||rt=="DatumHandle")rt="u32"
    if(rt=="[u16; NAME_UNITS]" && file=="player.rs")rt="[u16; 32]"
    w=width[rt]
    if(rt~/^\[[a-z0-9]+; [0-9]+\]$/) {
        split(substr(rt,2,length(rt)-2),arr,"; "); w=width[arr[1]]*arr[2]
    }
    ptr=""
    if((t=="ObjectHeader"&&field=="body") || (t=="ObjectDatum" && field~/^(first_child|next_sibling|parent|next_root)$/))ptr="ObjectDatum"
    if((t=="Actor"||t=="Player") && field=="unit")ptr="Unit"
    if(t=="Actor"&&field=="squad")ptr="Squad"
    put(t,field,off,w,rt,ptr,FILENAME ":" FNR); next
}
{
    if(FNR==1){if($1!="record"||$2!="offset"||$8!="writer_ids")fail("bad view header");next}
    if(NF!=12)fail("bad view fields")
    t=$1; src="view_fields.tsv:" FNR
    if(!(t in source)) {source[t]=src;original[t]=t}
    if(t in layout)next
    if(!(t in layout)){
        accessors(t,$7);accessors(t,$8)
    }
    if($5!="" && $5 !~ /^View/ && !($5 in source)){
        print t,$3,$2,"unknown pointee " $5,src > rejects; next
    }
    put(t,$3,number($2),width[$4],$4,$5,src)
}
END{
    if(failed)exit 1
    for(t in source)print t,original[t],size[t],crate[t],side[t],source[t] (evidence[t]!=""?", " evidence[t]:"") > owners
}
