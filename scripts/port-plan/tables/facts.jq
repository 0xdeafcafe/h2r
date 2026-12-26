# Stable indices retain provenance when a colliding struct is renamed.
if .version != 1 then error("unsupported knowledge version") else . end |
(("structs","tags") as $group |
 .[$group] | to_entries[] | .key as $i | .value |
 [$group, $i, .name, .size, .source] as $base |
 ($base + ["", "", "", "", "", ""]),
 (.fields[] | $base + [.name, .offset, .size, .ty, .count, (.of // "")])) | @tsv
