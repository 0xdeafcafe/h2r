def validray($key; $min): has($key) and (.[$key] == null or ((.[$key]|type)=="number" and .[$key]>=$min));
if (map(.id)|unique|length)!=length then error("duplicate IDs") else . end |
if all(.[]; validray("ceiling";1) and validray("left";0.25) and validray("right";0.25) and (.id|type)=="string" and (.map|type)=="string" and (.faction|type)=="string") then . else error("invalid measurement") end |
{samples:length,maps:group_by(.map)|map({map:.[0].map,faction:.[0].faction,samples:length,overhead_at_most_16:map(select(.ceiling!=null and .ceiling<=16))|length,ceiling_miss:map(select(.ceiling==null))|length,ceiling_over_16:map(select(.ceiling!=null and .ceiling>16))|length})}
