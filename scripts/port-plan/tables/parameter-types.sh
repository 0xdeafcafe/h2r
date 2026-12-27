#!/bin/bash
# Private output only. Arguments are one-based, excluding implicit this.
set -euo pipefail
export LC_ALL=C
umask 077
if [[ $# != 4 ]]; then
    echo "usage: $0 untyped-parameters.tsv signatures.tsv table-directory private-output-directory" >&2
    exit 2
fi
root=$(cd "$(dirname "$0")/../../.." && pwd -P)
out=$(cd "$4" && pwd -P)
case "$out/" in "$root/"*) echo "output must be outside the checkout" >&2; exit 2;; esac
stage=$(mktemp -d "$out/.parameter-types.XXXXXXXX")
trap 'rm -f "$stage"/{rows,parameter-types.tsv,parameter-types-evidence.tsv}; rmdir "$stage"' EXIT

# The message codec is a class, the payload a distinct struct. Accept only the
# paired static codec ABI and the same message's explicitly typed receiver.
# A codec name by itself (or a similarly named simulation state) proves neither.
awk -F '\t' '
function fail(reason) {
    print FILENAME ":" FNR ": " reason > "/dev/stderr"
    exit 1
}
BEGIN { OFS = FS }
FILENAME == ARGV[1] {
    if (FNR == 1) {
        if ($1 != "type" || $2 != "original") fail("unexpected owner columns")
        owners = 1
    } else if ($2 ~ /^s_network_message_[a-z0-9_]+$/) {
        if ($2 in owner && owner[$2] != $1) fail("conflicting payload owners")
        owner[$2] = $1
        source[$2] = "owners.tsv:" FNR
    }
    next
}
FILENAME == ARGV[2] {
    if (FNR == 1) {
        if ($0 != "entry\tmodule\tmangled\tsignature") fail("unexpected signature columns")
        signatures = 1
        next
    }
    if (NF != 4) fail("invalid symbol row")
    signature[$1] = $4
    symbolCount[$1]++
    if ($2 ~ /(^|:)network_messages_[a-z0-9_]+$/ && $4 ~ / c_network_message_[a-z0-9_]+::(encode|decode)\(/) {
        name = $4
        sub(/^.* c_network_message_/, "", name)
        sub(/::.*/, "", name)
        class = "c_network_message_" name
        if ($4 == "public: static void __stdcall " class "::encode(class c_bitstream *, long, void const *)" &&
            $3 == "?encode@" class "@@SGXPAVc_bitstream@@JPBX@Z") method = "encode"
        else if ($4 == "public: static bool __stdcall " class "::decode(class c_bitstream *, long, void *)" &&
                 $3 == "?decode@" class "@@SG_NPAVc_bitstream@@JPAX@Z") method = "decode"
        else next
        codec[$1] = name
        pair[$2,name,method] = "signatures.tsv:" FNR
        module[$1] = $2
    }
    if ($4 ~ / c_network_(message_handler|observer)::handle_[a-z0-9_]+\(/) {
        name = $4
        sub(/^.*::handle_/, "", name)
        sub(/\(.*/, "", name)
        record = "s_network_message_" name
        if (index($4, ", struct " record " const *)") && index($3, "PBU" record "@@") &&
            index($3, "?handle_" name "@c_network_" ) == 1)
            handler[record] = "signatures.tsv:" FNR " (" $1 ")"
    }
    next
}
FNR == 1 {
    if ($0 != "instructions\tentry\targument\tsignature") fail("unexpected request columns")
    next
}
{
    if (NF != 4 || $1 !~ /^[0-9]+$/ || length($2) != 8 || $2 !~ /^[0-9a-f]+$/ || $3 !~ /^[1-9][0-9]*$/)
        fail("invalid parameter request")
    if (seen[$2,$3]++) fail("duplicate parameter request")
    if (symbolCount[$2] != 1 || signature[$2] != $4) fail("signature missing, ambiguous or stale")
    if ($3 != 3 || !($2 in codec)) next
    name = codec[$2]
    record = "s_network_message_" name
    m = module[$2]
    if (!(record in owner) || !(record in handler) || !((m,name,"encode") in pair) || !((m,name,"decode") in pair)) next
    print $2, $3, owner[record], $1, record, pair[m,name,"encode"], pair[m,name,"decode"], handler[record], source[record]
}
END { if (!owners || !signatures || FILENAME != ARGV[3] || FNR == 0) exit 1 }
' "$3/owners.tsv" "$2" "$1" | sort -t $'\t' -k1,1 -k2,2n > "$stage/rows"
{
    printf 'entry\targument\ttype\tinstructions\tpayload\tencode\tdecode\thandler\towner\n'
    cat "$stage/rows"
} > "$stage/parameter-types-evidence.tsv"
cut -f1-3 "$stage/parameter-types-evidence.tsv" > "$stage/parameter-types.tsv"
mv "$stage/parameter-types-evidence.tsv" "$stage/parameter-types.tsv" "$out/"
