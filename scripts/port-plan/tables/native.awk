# Rust edges in discovery point INTO lifted code. Never infer ownership from one.
BEGIN {FS=OFS="\t"}
function fail(msg){bad=1;print FILENAME ":" FNR ": " msg > "/dev/stderr";exit 1}
function address(s){return length(s)==8 && s~/^[a-f0-9]+$/}
FILENAME==ARGV[1] {
    if(NF!=1 || !address($1) || target[$1]++)fail("invalid or duplicate target")
    next
}
FILENAME==ARGV[2] {
    if(FNR==1){if($1!="entry" || $11!="rust")fail("invalid discovery header");graph=1;next}
    if(NF<11 || !address($1) || seen[$1]++)fail("invalid discovery entry")
    if($11!="")endpoint[$1]=FNR
    next
}
FILENAME==ARGV[3] {
    if(FNR==1){if($0!="address\tsymbol\ttyped_owner\tshim\tpatch\tcommit")fail("invalid ledger header");ledger=1;next}
    if(NF!=6 || !address($1) || claimed[$1]++ || length($6)!=40 || $6!~/^[0-9a-f]+$/)fail("invalid or duplicate owner")
    if(!($1 in target))next
    if($3!~/^crates\/[a-z0-9_-]+\/[a-z0-9_-]+\/src\/([A-Za-z0-9_]+\/)*[A-Za-z0-9_]+\.rs:[a-zA-Z_][a-zA-Z_0-9]*(::[a-zA-Z_][a-zA-Z_0-9]*)*$/)fail("invalid typed owner")
    path=$3;sub(/:.*/,"",path)
    item=substr($3,length(path)+2)
    split(path,a,"/");pkg=a[3];prefix=pkg;gsub(/-/,"_",prefix)
    mod=path;sub(/^crates\/[a-z0-9_-]+\/[a-z0-9_-]+\/src\//,"",mod);sub(/\.rs$/,"",mod)
    sub(/(^|\/)mod$/,"",mod);if(mod=="lib")mod=""
    gsub(/\//,"::",mod)
    symbol=item;sub(/^.*::/,"",symbol)
    if(!(path in loaded)){
        while((rc=getline text < path)>0){
            sub(/\/\/.*/,"",text)
            if(match(text,/(^|[[:space:]])(fn|const[[:space:]]+fn|const)[[:space:]]+[[:alnum:]_]+/)){
                decl=substr(text,RSTART,RLENGTH);sub(/^.*[[:space:]]/,"",decl)
                declared[path,decl]=1
            }
        }
        close(path);if(rc<0)fail("missing owner source " path)
        loaded[path]=1
    }
    if(!((path,symbol) in declared))fail("owner item absent " $3)
    crate[$1]=pkg
    rust[$1]=prefix "::" (mod==""?"":mod "::") item
    evidence[$1]="ports.tsv:" FNR " " $3 " commit=" $6
    next
}
FILENAME==ARGV[4] {
    if(FNR==1){if($0!="entry\tcrate\trust_path\trevision\tstatus\tproof")fail("invalid attestation header");next}
    if(NF!=6 || !($1 in rust) || $2!=crate[$1] || $3!=rust[$1] || $4!=rev || $5!="proved" || $6!~/[^[:space:]]/ || ($1 in proof))fail("stale or conflicting proof")
    proof[$1]=$6;next
}
END {
    if(bad)exit 1
    if(!ledger || !graph || !length(target)) fail("incomplete inputs")
    for(e in target){
        if(!(e in seen))fail("target absent from discovery " e)
        if(e in rust){
            status=(e in proof ? "proved " proof[e] " revision=" rev : "unproved")
            print e,crate[e],rust[e],status " " evidence[e] (e in endpoint?" functions.tsv:" endpoint[e]:"")
        }else if(e in endpoint)print e,"incoming Rust call or resume","functions.tsv:" endpoint[e] > unresolved
    }
}
