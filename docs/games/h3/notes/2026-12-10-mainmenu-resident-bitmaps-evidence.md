# Blank zone rows and `mainmenu.map`

Evidence for [bitmaps.md](../bitmaps.md), "Empty resource rows". Nothing here states what the code does; the design page does.

## 2026-12-10

Method: a Python mirror of `h3-map`'s tag index, zone and play readers (the lane ran no Rust) over the owner's `halo3.iso`: for each of the 11 multiplayer maps (`construct`, `isolation`, `snowbound`, `zanzibar`, `shrine`, `riverworld`, `salvation`, `guardian`, `cyberdyne`, `deadlock`, `chill`), every `bitm` whose every hardware and interleaved datum names a blank zone row (type `0xff`), looked up by name in `mainmenu.map` and checked for non-blank rows there. Base: master at `b0962ec368`.

| Claim | How | Test |
|---|---|---|
| `shared.map` (type 3) and `campaign.map` (type 4) have no tag index (`index` address 0): no zone row of theirs can be found by tag | header read | none (Python) |
| `mainmenu.map` (type 2) has 3531 tags and a zone of 2105 rows; its `play` names itself, `shared.map` and `campaign.map` | header, `play` externals | none (Python) |
| Riverworld's `mortar_blast_large` and `_bump` datums name zone rows 1797 and 1798, blank (parent `0xffffffff`, type `0xff`, segment -1); `mainmenu.map` has both tags with filled rows (rows 1687, 1688; segments 439, 440; page 25 of its own) | row dump | `disc_a_bitmap_the_level_blanks_reads_from_the_main_menu_map` |
| Of the blank bitmaps per map (Riverworld 13, Shrine 14, Zanzibar 26, Cyberdyne 15, Construct 17, Isolation 13, Snowbound 7, Salvation 10, Guardian 11, Deadlock 8, Chill 19), only those two have pixels in `mainmenu.map`; the others are absent from it by name (decals such as `ustdamage_old_oil`, `sand_mound_decal_dif`, `decal_damage_cracker_2`) or blank there too (the `default_bitmaps`) | the census above | as above (`ustdamage_old_oil` stays `NoData`) |
| No level map names another level's pixels: a level's `play` externals are `mainmenu.map` and `shared.map` (and `campaign.map` on campaign levels) | `play` externals of every map | none (Python) |

Not checked: `masterchief_new_bump` (resource 105) and `water_12`, named in the request, were not found blank in a multiplayer map by this census (a bitmap with only some blank images is not counted); the Rust disc test above covers the whole-blank case only.
