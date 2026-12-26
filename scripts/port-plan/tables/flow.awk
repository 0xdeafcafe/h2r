# Track immutable local bindings inside a single emitted function. A pointer
# origin must be explicit. Never infer identity from register number or shape.
BEGIN { FS=OFS="\t"
  roots["OBJECTS"]=roots["PLAYERS"]=roots["ACTORS"]=roots["PHYSICS_COMPONENTS"]="DataArray"
  roots["GAME_TIME"]="GameTime";roots["GAME_GLOBALS"]="GameGlobals"
  roots["PLAYER_GLOBALS"]="PlayerGlobals"
  roots["GAME_ENGINE"]="GameEngineGlobals";roots["SQUAD_SESSION"]="NetworkSession"
  roots["HAVOK_WORLD"]="HkWorld";roots["TAG_INDEX"]="TagIndex"
}
FILENAME==ARGV[1] {
  if($0~/^    [A-Z_]+ @ 0x/){
    split($0,w,/ +/); addr=w[4];gsub(/[_;]/,"",addr);sub(/0x0*/,"0x",addr)
    if(w[2] in roots){root[addr]=roots[w[2]];pool[addr]=w[2]}
    if(w[2]=="OBJECTS")objectRoot=addr
  }
  next
}
FILENAME==ARGV[2]{ if($3=="handle") class[$2]=$1;next }
FILENAME==ARGV[3]{if($2=="applied")applied[$1]=1;next}
FILENAME==ARGV[4]{
  if($1 in applied && $4~/__thiscall /) {
    key=$4; sub(/^.*__thiscall /,"",key);sub(/::[^:]*\(.*/,"",key)
    if(key in class)receiver[$1]=class[key]
  }
  next
}
FILENAME==ARGV[5]{
  if(FNR==1)next
  if($4!~/^crates\/[A-Za-z0-9_\/.+-]+\.rs$/ || $4~/\.\./)exit 1
  if(!file[$4]++) paths[++count]=$4
  owner[$4,$5]=receiver[$1]
  next
}
function note(v,t,src){
  if(v==t || !t)return
  if(v in candidate && candidate[v]!=t)bad[v]=1
  if(!(v in candidate)){candidate[v]=t;proof[v]=src}
}
function scan(file,    row,line,countLine,name,rhs,a,v,arg,key,current,loc,k,idx,base) {
  countLine=0
  while((getline row < file)>0){
    ++countLine
    if((file,countLine) in owner || row~/^pub fn /){
      delete origin;delete from;delete stride;delete slot;delete data;delete body
      if((file,countLine) in owner)current=owner[file,countLine];continue
    }
    if(row!~/^ +let [a-zA-Z0-9_]+ = /)continue
    line=row;sub(/^ +let /,"",line);idx=index(line," = ")
    name=substr(line,1,idx-1);rhs=substr(line,idx+3)
    delete origin[name];delete from[name];delete stride[name];delete data[name];delete slot[name];delete body[name]
    if(rhs~/^\([a-z0-9_]+ & 0xffff\) \* (12|540|2184);$/){
      split(rhs,a,/ \* /);stride[name]=a[2]+0
    }
    if(rhs~/^\([a-z0-9_]+ & 0xffff_u32\)\.wrapping_mul\(0x(21c|888)_u32\);$/)
      stride[name]=(rhs~/0x21c_/?540:2184)
    if(rhs~/\.wrapping_add\([a-z0-9_]+\);$/)origin[name]=poolRow(substr(rhs,1,length(rhs)-1))
    if(records && rhs~/^RECORDS\.lookup\((memory|host), [a-z0-9_]+\)\?;$/)body[name]=1
    if(rhs~/^(memory|host)\.read\(0x[0-9a-f]+_u32, 4\)\?;/) {
      key=rhs;sub(/^.*\(/,"",key);sub(/_.*/,"",key)
      if(key in root){origin[name]=root[key];from[name]=pool[key]}
    }
    if(rhs~/^[a-zA-Z0-9_]+\.wrapping_add\(68\);$/) {
      split(rhs,a,".");slot[name]=from[a[1]]
    }
    if(rhs~/^(memory|host)\.read\([a-z0-9_]+\.wrapping_add\(68\), 4\)\?;/) {
      split(rhs,a,/[.(]/);data[name]=from[a[3]]
    }
    if(objectRead(rhs))body[name]=1
    if(rhs!~/^[A-Z][A-Za-z0-9_]+\(/)continue
    v=rhs;sub(/\(.*/,"",v)
    arg=rhs;sub(/^[^(]*\(/,"",arg);sub(/\);$/,"",arg)
    loc=file ":" countLine
    if(arg=="fs_base")note(v,"Kpcr",loc)
    else if(arg=="this"&&current!="")note(v,current,loc)
    else if(origin[arg]!="")note(v,origin[arg],loc)
    else if(body[arg])note(v,"ObjectDatum",loc)
    else if(objectRead(arg))note(v,"ObjectDatum",loc)
    else if(arg~/^(memory|host)[.]read\(0x[0-9a-f]+_u32, 4\)\?$/){
      split(arg,a,/[(_]/);if(a[2] in root)note(v,root[a[2]],loc)
    }
    else if(records && arg~/^RECORDS[.]lookup\((memory|host), [a-z0-9_]+\)\?$/)note(v,"ObjectDatum",loc)
    else if(arg~/[.]wrapping_add\(/)note(v,poolRow(arg),loc)
    else if(records && arg~/^RECORDS[.]lookup_from_slot\((memory|host), [a-z0-9_]+, /) {
      split(arg,a,", ");if(slot[a[2]]=="OBJECTS") note(v,"ObjectDatum",loc)
    }
  }
  if(close(file)!=0)exit 1
}
END {
  records=table()
  for(i=1;i<=count;i++)scan(paths[i])
  for(v in candidate)if(!bad[v])print v,candidate[v],proof[v]
}
# Only accept the generated accessor when its entire addressing rule matches
# the object header table. A similarly named helper can point at another pool.
function table(    f,s,def) {
  f="crates/runtime/src/lib.rs"
  while((getline s < f)>0){
    if(s~/^pub const RECORDS: GuestTable = GuestTable \{$/){def=s;continue}
    if(def=="")continue
    def=def s
    if(s~/^};/){gsub(/[ \t]/,"",def);break}
  }
  close(f)
  return def=="pubconstRECORDS:GuestTable=GuestTable{root:" objectRoot ",indirect:::core::option::Option::Some(68),mask:0xffff,stride:12,offset:8,};"
}
function element(base,step){
  if(data[base]=="ACTORS" && step==2184)return "Actor"
  if(data[base]=="PLAYERS" && step==540)return "Player"
  if(data[base]=="OBJECTS" && step==12)return "ObjectHeader"
  return ""
}
function poolRow(expr,    b,l,r,step){
  if(expr~/^[a-z0-9_]+\.wrapping_add\([a-z0-9_]+\)$/){
    split(expr,b,/[.()]/);l=b[1];r=b[3]
    if(stride[l])return element(r,stride[l])
    if(stride[r])return element(l,stride[r])
  }
  if(expr~/^\([a-z0-9_]+ & 0xffff_u32\)\.wrapping_mul\(0x(21c|888)_u32\)\.wrapping_add\([a-z0-9_]+\)$/){
    split(expr,b,/wrapping_add\(|\)$/)
    return element(b[2],expr~/0x21c_/?540:2184)
  }
  return ""
}
function objectRead(expr,    a){
  if(expr!~/^(memory|host)\.read\([a-z0-9_]+\.wrapping_add\([a-z0-9_]+\)\.wrapping_add\(8\), 4\)\?;?$/)return 0
  split(expr,a,/[.()]/)
  return (stride[a[3]]==12 && data[a[5]]=="OBJECTS") || (stride[a[5]]==12 && data[a[3]]=="OBJECTS")
}
