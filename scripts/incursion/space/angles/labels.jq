# Audit one horizontal sweep as a region. Never use ceiling-derived labels as features.
def cap: if . == null or . > 16 then 16 else . end;
group_by([.map,.bsp,.id])[] | sort_by(.angle) |
if map(.angle) != [0,1,2,3,4,5,6,7] or (map(.ceiling)|unique|length)!=1
then error("missing, repeated or inconsistent angle")
else . end |
. as $rows |
map([(.left|cap),(.right|cap)] | min) as $axes |
[range(0;8) | . as $i |
  select($axes[$i]>=6 and $axes[($i+4)%8]<=3) | $i] as $through |
([.[]|.left,.right|cap|select(.>=6)]|length) as $long |
(if ($through|length)>0 then "long_axis"
 elif $long>=12 then "broad"
 elif $long==0 then "enclosed_sides"
 else "mixed" end) as $type |
$rows[0] | {map,bsp,id,open_rays:$long,through_axes:$through,
  overhead:(.ceiling!=null and .ceiling<=16),lateral:$type}
