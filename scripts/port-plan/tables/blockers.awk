# Lexical inventory. Each result carries a source location for review.
BEGIN { OFS="\t" }
function emit(kind,detail) {print kind,FILENAME,FNR,detail}
FNR==1 {
    depth=skip=pending=0; sig=receiver=""
    outside=FILENAME!~/^crates\/(runtime|recompiler)\//
    src=FILENAME~/\/src\// && FILENAME!~/(^|\/)(tests?|bench(es)?|fixtures?|differential)([_.\/]|$)|_(tests?|differential)\.rs$/
    family=""
    if(FILENAME~/\/(save[_.]|saved_games|checkpoint|game_state_save|cloud-saves\/)/) family="saves"
    if(FILENAME~/\/(snapshot[._\/]|snapshot$)/) family="snapshots"
    if(FILENAME~/\/(film|game-theater)\/|\/(film_|replay[_.\/])/) family="films"
    if(FILENAME~/\/(replicat|entity_replication|object_replication|net_world[.\/]|simulation[_.\/])|sim-bridge\/src\/boundary\/leaf1[13]\.rs/) family="replication"
    if(FILENAME~/^crates\/extensions\/agent\/src\//) family="agent"
}
 /GuestMemory/ {emit("all","line");if(outside)emit("outside","line")}
!src {next}
{
    sub(/\/\/.*/,"")
    gsub(/"([^"\\]|\\.)*"/,"\"\"")
    if(/^[ \t]*#\[(cfg\(test\)|test|cfg\(any\(test,)/) pending=1
    old=depth
    depth+=gsub(/{/,"{")-gsub(/}/,"}")
    if(pending && /[;{]/){pending=0;skip=old+1}
    if(skip){if(depth<skip)skip=0;next}
    if(pending) next
    if(family!="" && /GuestMemory|guest_layout::(memory|datum|Mem|.*::Mem[ ,;}]|.*DatumArray)|runtime::(guest::|Guest)|[& ,{]Guest([, >)]|$)|\.memory\(|\.guest\(|GuestLayout|RAM_SIZE|snapshot::guest|\.physical_ram\(/)
        emit("layout",family)
    if(!outside)next
    if(/GuestMemory/)emit("production","line")
    if(/(^|[ \t])fn [a-zA-Z_]/){sig=" ";receiver="";base=old}
    if(sig!=""){
        sig=sig " " $0
        if(!/[{;]/)next
        if(/{/ && match(sig,/[a-zA-Z_][a-zA-Z_0-9]*: *& *(mut +)?(dyn +|impl +)?([a-zA-Z_0-9]+::)*GuestMemory[ ,)]/)){
            receiver=substr(sig,RSTART,RLENGTH);sub(/:.*/,"",receiver)
            emit("signature",receiver)
        }
        sig=""
    }
    if(receiver!=""){
        rest=$0
        while(match(rest,"(^|[^a-zA-Z_0-9.])" receiver "\\.(read|write|read_plain|write_plain|bytes|vec3|cstr|utf16|(set_)?(u8|u16|u32|i32|f32))\\(")){
            method=substr(rest,RSTART,RLENGTH);sub(/^.*\./,"",method)
            rest=substr(rest,RSTART+RLENGTH)
            emit(method~/^(set_|write)/?"write":"read",method)
            if(method~/^(set_)?(u8|u16|u32|i32|f32)\(/ && rest~/^[ \t]*(0x[0-9a-fA-F_]+|[A-Z][A-Z_0-9]*|[a-z_][a-z_0-9]* *\+ *(0x[0-9a-fA-F_]+|[0-9]+|[A-Z][A-Z_0-9]*))[ \t]*[,)]/)
                emit("candidate",method)
        }
        if(depth<=base)receiver=""
    }
}
