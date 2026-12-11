# Blank zone rows in the other maps, and the 2D interleaved pairs of two sizes

Evidence for [bitmaps.md](../bitmaps.md), "Empty resource rows" and "Interleaved textures". Nothing here states what the code does; the design page does.

## 2026-12-11

Method: Python mirrors of `h3-map`'s tag index, zone, `play` and Xenos tiling readers (`scripts/h3-water-ripple-dump.py`'s disc and map classes, with the zone and page readers added outside the repo; the lane ran no Rust) over the owner's `halo3.iso`. Base: `e2444c8051`.

### Blank rows across the disc

For each of the 23 maps with a tag index (the 11 multiplayer maps, `mainmenu`, the 11 campaign levels `005_intro` to `130_epilogue`; `shared.map` and `campaign.map` have none), every `bitm` with its hardware and interleaved datums read as filled, blank (zone row type `0xff`) or partly blank, by tag name.

| Claim | Result |
|---|---|
| A blank row has no other trace in its map | the row is all zero but `parent` and `segment` `0xffffffff`/`-1` and type `0xff`; the tag's `processed_pixel_data` (`+0x40`, `+0x6c`) is empty, for every tag in the list below |
| The 76 bitmaps the first import left out for "no pixels in the map" | 57 are filled in at least one other map of the disc, 19 are blank on every map. `masterchief_new_bump` is filled in all 11 campaign maps; the Shade's five bitmaps in `030_outskirts`, `070_waste`, `100_citadel`, `guardian`, `snowbound`; `decal_damage_cracker_2` and its bump in `030_outskirts` and `040_voi`; `alpha_grey50` in 5 maps incl. `zanzibar`; `reference_grids` in `chill` and `120_halo` |
| Blank on every map of the disc | 39 tags (below), among them everything the first report named for Shrine (`sand_mound_decal_dif`, `sand_mound_decal_bump`) and Cyberdyne (`unscdf_flag_white`) |

The 39 tags with no pixels in any map: `fx\particles\models\debris\flood_chips\_bitmaps\fx_flood_chips`; `levels\multi\isolation\bitmaps\cust_fins_side_dif`; `levels\multi\shrine\bitmaps\sand_mound_decal_bump`, `sand_mound_decal_dif`; `levels\shared\bitmaps\flood\flood_sack_destroyed_spec`; `levels\shared\bitmaps\multi\sand_color_overlay`, `sand_detail_bump`; `levels\shared\decals\human\damage\long_thin_cracks_bump`, `long_thin_cracks_dark`; `levels\shared\decals\human\industrial\decal_7th_fist_1`, `decal_7th_logo_1`, `decal_burn_1`, `decal_difficulty_1`, `decal_painted_variety_n_diffuse`, `decal_painted_variety_u_diffuse`; `levels\shared\decals\human\military\unscdf_flag_white`; `levels\shared\decals\nature\mud\mud_splat`, `mud_splat_bump`; `levels\shared\decals\nature\snow\frozen_sleet`, `frozen_sleet_bump`, `snow_crack`, `snow_crack_bump`; `levels\shared\decals\stains\bitmaps\drip_a`, `ustdamage_boot_print`, `ustdamage_drip_paint`, `ustdamage_dry_bloodb`, `ustdamage_p_stain`; `levels\shared\decals\stains\forerunner_stains\bitmaps\water_11`; `levels\shared\decorators\bitmaps\cinderblock`, `decorator_rocks_out`; `levels\shared\decorators\foliage\rocks_river\bitmaps\rocks_river`; `levels\solo\040_voi\bitmaps\natural\decal_natural_rockhack_blend_dark`; `levels\solo\120_halo\sky\bitmaps\waypoint_from_space`; `objects\bitmaps\reflection_maps\black_glass`; `objects\levels\shared\bfg\bitmaps\bfg_dirt_spec`; `rasterizer\invalid`; `shaders\default_bitmaps\bitmaps\color_green`, `gray_50_percent_linear`, `monochrome_alpha_grid`.

They are decal systems and decorator sets the scenario's palettes name with no placement, default maps no shader draws with, and debug bitmaps. A level that draws one in retail has a filled row for it; none of these has one anywhere.

### 2D interleaved pairs of two sizes

`reference_grids` on `chill` (rows 3 and 4, both segments in page 515 of `shared.map`, 16 KiB and 32 KiB allocations): two pairs, 8 x 8 (3 mips) lead with 4 x 4 (2 mips) texture 0, and 32 x 32 (5 mips) lead with 16 x 16 (4 mips) texture 0, `dxn_mono_alpha`, no optional data. The blocks of each allocation the data holds (not `0xcd`, per 16-byte block) against the blocks the rule gives (the lead's chain alone at 0; the other's whole chain at the lead's level 1 plus the smallest clear number of 8192-byte half tiles):

| Pair | Lead's level 1 at | Smallest clear shift | Data blocks missing from the rule | Rule blocks missing from the data |
|---|---|---|---|---|
| 8 with 4 | 0 (all levels in the mip tail) | 8192 | 1 (the lead's 4th tail level, which the reader does not place) | 0 |
| 32 with 16 | 16384 | 8192 | 4 (4th tail levels) | 0 |

`truth_skin_detail_bump` on `020_base` (row 4306, segment 3763; required page 9698 at `0x1a9000`, 65536 bytes to the next segment; optional page 11042, 139264 bytes): 512 x 512 (9 mips, `ctx1`) lead and 128 x 128 (7 mips), `high_res_pixels_size` 131072 and 8192. The lead's levels 1+ and the smaller's levels 1+ beside them in the required data, the two bases in the optional data:

| Allocation | Rule | Result |
|---|---|---|
| required | the lead's levels 1+ at 0; the smaller's levels 1+ the smallest clear half-tile number on (11, 45056 bytes) | 0 rule blocks missing, 4 data blocks outside the rule (4th tail levels) |
| required, the smaller's whole chain (base included) beside the lead's levels 1+, as for a cube | smallest clear shift 61440 | 489 rule blocks absent from the data: not the layout |
| optional | the lead's base, then the smaller's base after the smallest clear shift over the base blocks (131072) | 0 and 0: the page is 131072 + 8192 bytes |

So a smaller texture with high resolution data of its own (optional data in the segment, `high_res_pixels_size` above 0) puts its base in the optional data and its levels 1+ in the required; one with none (`reference_grids`, every cube pair) has its whole chain in the required data. `reference_grids` has no optional data in either segment, though its 32 x 32 texture names 16384 bytes of high resolution pixels: ignored, as `numbers_plate`'s are.

Tests: `a_smaller_interleaved_2d_texture_sits_beside_the_lead_s_level_1`, `a_smaller_interleaved_2d_texture_with_high_resolution_data_has_its_base_after_the_lead_s` (invented images tiled by the plans, read back); the disc tier is `disc_*_donor_*` in `h3-map/src/bitmap_tests.rs`.
