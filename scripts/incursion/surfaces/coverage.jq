($rows|group_by([.game,.map])|map({key:(.[0].game+"/"+.[0].map),value:{scope:.[0].scope,retained_rows:length,retained_area:(map(.area)|add)}})|from_entries) as $by |
[.[]|. as $m| $by[(.game+"/"+.map)] as $r |
  {game,map,scope:$r.scope,failed,truncated,reported_area:.area,survey_rows:(.materials|length),retained_rows:$r.retained_rows,
   omitted_rows:((.materials|length)-$r.retained_rows), retained_share:($r.retained_area/.area)}] as $summary |
{records:($rows|length), maps:($summary|length),
 counts:($rows|group_by(.faction)|map({faction:.[0].faction,rows:length})),
 identifiers:($rows|unique_by(.material)|length),
 basis:($rows|group_by(.basis)|map({basis:.[0].basis,rows:length})),
 omitted_rows:($summary|map(.omitted_rows)|add),
 unavailable_halo2:(([$maps[0].map_entries[]|select(.group=="campaign" or .group=="multiplayer") | .map])-[$summary[]|select(.game=="halo2")|.map]),
 shared_or_menu:[$maps[0].map_entries[] | select(.group=="shared_and_menu")|.map],
 coverage:$summary}
