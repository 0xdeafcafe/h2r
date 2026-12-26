# Only the original symbol or a proven base can authorize a join. Offset
# similarity alone is never evidence. Keep unused schemas outside owner input.
BEGIN {
  FS=OFS="\t"
  owners=out "/owners";fields=out "/fields";rank=out "/ranked";stats=out "/summary"
  print "type","target_sites_min","target_sites_max","named_min","named_max","views" >rank
  print "metric","count" >stats
  for(i=0;i<16;i++) hex[substr("0123456789abcdef",i+1,1)]=i
  width["u8"]=1;width["u16"]=2;width["u32"]=4;width["f32"]=4
}
function offset(s,   i,n){
  if(s!~/^0x[0-9a-fA-F]+$/)exit 1
  for(i=3;i<=length(s);i++)n=n*16+hex[tolower(substr(s,i,1))]
  return n+0
}
FILENAME==ARGV[1]{if($1~/^[0-9a-f]+$/)target["@" $1]=1;next}
FILENAME==ARGV[2]{link[$1]=$2;proof[$1]=$3;next}
FILENAME==ARGV[3]{
  if(FNR==1){print >owners;next}
  if($6~/^view_fields.tsv:/){anon[$1]=1;next}
  if($2!=""){symbol[$1]=$2;canonical[$1]=1}
  size[$1]=$3;crate[$1]=$4;side[$1]=$5;source[$1]=$6
  if($1=="GameEngineGlobals")size[$1]=""
  if($1~/^Hk[A-Z]/){crate[$1]="sim-havok";side[$1]="simulation"}
  if($1~/^NetworkSession/){crate[$1]="sim-net";side[$1]="simulation"}
  next
}
function add(t,n,o,w,r,p,s,   i,k){
  if(!w || (size[t]!="" && o+w>size[t]) || (t,n) in seen)return
  for(i=o;i<o+w;i++)if((t,i) in used)return
  for(i=o;i<o+w;i++)used[t,i]=1
  seen[t,n]=1;k=t SUBSEP o
  field[k]=n;bytes[k]=w;kind[k]=r;pointer[k]=p;src[k]=s
}
FILENAME==ARGV[4]{
  if($1=="owner"){
    t=$2;symbol[t]=$3;canonical[t]=1;size[t]=$4;crate[t]=$5;side[t]=$6;source[t]=$7
    if(t=="GameVariant")size[t]=""
  }else if($1=="field")add($2,$3,$4,$5,$6,$7,$8)
  next
}
FILENAME==ARGV[5]{
  if(FNR==1){print >fields;next}
  if($7~/^crates\//)add($1,$2,$3,$4,$5,$6,$7)
  else if($1 in canonical && $2!~/^(field|pointer|word|byte|value)_[0-9a-f]+$/) recovered[$1,$3]=$0
  next
}
FILENAME~/\.rs$/{
  if(FNR==1)kpcr=0
  if($0~/^pub mod kpcr /)kpcr=1
  if($0~/^}/)kpcr=0
  if($0~/const BODY_MASK_(LOW|HIGH): Off<u16>/){
    split($0,b,/[ (:)]/); name=$0;sub(/^.*const /,"",name);sub(/:.*/,"",name)
    off=$0;sub(/^.*new\(/,"",off);sub(/\).*/,"",off)
    add("ObjectDatum",tolower(name),offset(off),2,"u16","",FILENAME ":" FNR)
  }
  if($0!~/^ *pub const [A-Z_]+: u32 = 0x[0-9a-f]+;/)next
  line=$0;sub(/^ *pub const /,"",line);split(line,b,/: u32 = |;/)
  name=b[1];t="";r="u32"
  if(kpcr){t="Kpcr";crate[t]="kernel";side[t]="platform";if(name=="IRQL")r="u8"}
  if(FILENAME~/phantom\/session.rs$/ && name~/^(UPDATE|PEER_COUNT|PLAYER_COUNT|PLAYER_MASK|MAX_PEERS|MAX_PLAYERS|STATE|INCARNATION)$/)t="NetworkSession"
  if(FILENAME~/game_shared\/mod.rs$/ && name=="INDEX")t="GameEngineGlobals"
  if(FILENAME~/sim-havok/){
    if(name=="WORLD_FIXED_ISLAND")t="HkWorld"
    if(name~/^ENTITY_(FRICTION|RESTITUTION)$/){t="HkEntity";r="f32"}
    if(name=="MOTION_INV_MASS"){t="HkMotion";r="f32"}
  }
  if(t!="")add(t,tolower(name),offset(b[2]),width[r],r,"",FILENAME ":" FNR)
  next
}
function tally(ids,count,   n,i,x,hit){
  if(!count)return
  n=split(ids,x,",")
  for(i=1;i<=n;i++)if(("@" x[i]) in target)hit++
  if(hit){hi+=count;if(hit==n)lo+=count}
}
{
  if(FNR==1){
    if($11!="read_sites"||$12!="write_sites")exit 1
    for(k in recovered){split(recovered[k],b,FS);add(b[1],b[2],b[3],b[4],b[5],b[6],b[7])}
    next
  }
  lo=hi=0;tally($7,$11);tally($8,$12)
  totalLo+=lo;totalHi+=hi;allSites+=$11+$12
  v=$1;t=v
  if(v in anon){if(!(v in link))next;t=link[v]}
  if(!(t in source) && t!="Kpcr")next
  lower[t]+=lo;upper[t]+=hi
  if(bytes[t,offset($2)]!=width[$4] || !width[$4])next
  namedLo[t]+=lo;namedHi[t]+=hi
  if(v in anon)matched[v]=t
}
function emit(t,v,s){
  print t,v,size[t],crate[t],side[t],s >owners
  active[t]=1
}
END{
  for(t in canonical)emit(t,symbol[t],source[t])
  for(v in anon){
    anonymous++
    if(!(v in matched))continue
    t=matched[v]
    if(upper[t]<4)continue
    emit(t,v,proof[v] (source[t]!=""?", " source[t]:""))
    merged++;aliases[t]++
  }
  for(k in field){
    split(k,b,SUBSEP);t=b[1]
    if(!(t in active))continue
    p=pointer[k];if(p in matched)p=matched[p]
    print t,field[k],b[2],bytes[k],kind[k],(p in active?p:""),src[k] >fields
  }
  for(t in active){
    types++;if(aliases[t])groups++
    if(upper[t])print t,lower[t]+0,upper[t],namedLo[t]+0,namedHi[t]+0,aliases[t]+0 >rank
    coveredLo+=namedLo[t];coveredHi+=namedHi[t]
  }
  print "types",types >stats
  print "merged_views",merged+0 >stats
  print "receiving_types",groups+0 >stats
  print "unmerged_views",anonymous-merged >stats
  print "all_export_view_sites",allSites >stats
  print "target_view_sites_min",totalLo >stats
  print "target_view_sites_max",totalHi >stats
  print "named_target_sites_min",coveredLo >stats
  print "named_target_sites_max",coveredHi >stats
  if(!totalHi || !types)exit 1
}
