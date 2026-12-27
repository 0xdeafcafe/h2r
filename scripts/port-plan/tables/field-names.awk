# The converter reserves read_* and set_* for generated accessors.
BEGIN { FS=OFS="\t" }
FNR==1 { print; next }
{
    if ($2=="set_index" && $1~/^TagSbspDecorators(Decals|Groups)$/)
        $2="decorator_set_index"
    else if ($2~/^(read_|set_)/)
        $2="field_" $2
    if (seen[$1,$2]++) {
        print "duplicate field after normalization: " $1 "." $2 > "/dev/stderr"
        exit 1
    }
    print
}
