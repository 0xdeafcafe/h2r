# The Pit and Sandtrap bitmaps: empty rows, `v8u8`, interleaved cube maps, arrays

Evidence for [bitmaps.md](../bitmaps.md), "Empty resource rows", "Arrays", "Interleaved textures" and "Formats". Nothing here states what the code does; the design page does.

## 2026-12-06

Method: `cyberdyne.map` (The Pit), `shrine.map` (Sandtrap), `riverworld.map` and every other map of the owner's `halo3.iso`, read by a Python mirror of `h3-map`'s tag index, zone, play and page readers and of `xenos::tiled_offset` (the lane ran no Rust). Base: master merged with the coordinator's branch at `e51d9d9328`; commit: the one that adds this note. The disc tests named below check each claim in Rust.

### Empty resource rows

| Claim | How | Test |
|---|---|---|
| The Pit has 15 bitmaps with a blank zone row, Sandtrap 14 (the names in bitmaps.md); every image of each is blank | each `bitm`'s hardware and interleaved datums against the zone table: type `0xff`, owner none, segment -1 | `disc_cyberdyne_and_shrine_empty_rows_are_the_unloaded_bitmaps` (h3-map) |
| No other place holds their pixels | `shared.map` and `campaign.map` have no tag index and no zone (page stores); `processed_pixel_data` is empty on every one; `more_flags` bit 0 (`delete_from_cache_file`) is clear | as above |
| The same tags have pixels where a map uses them | the row of each name on all 24 maps: `decal_base_arrow_c` filled on `020_base`, `030_outskirts`; `alpha_grey50` on `020_base`, `040_voi`, `050_floodvoi`, `snowbound`, `zanzibar`; `reference_grids` on `120_halo`, `chill` | none (Python) |
| The shader defaults are named only by `rmop` options | tag references (group then datum) to each in the tag data | none (Python) |
| The Pit's unplaced decal systems: `decal_unsc_white`, `decal_base_arrow_c`, `decal_painted_variety_0`, `_0_small`, `_1`, `_3`, `_chevron` (one of two entries), `_corner`, `old_oil`, `paint_stain`; Sandtrap's `sand_mound` | the scenario's `decals` (`+0x350`) counted per `decal_palette` (`+0x35c`) entry | none (Python) |
| Sandtrap's four `levels\shared\bitmaps` sand maps are named by `z_null_stone_broken` only | tag references to each | none (Python) |

### `v8u8`

| Claim | How | Test |
|---|---|---|
| `hev1_bump` (1024, 10 mips) and `hev2_bump` (512, 9) are `v8u8`, usage 2 (bump from height), tiled, base in the optional data | their image records and segments | `disc_shrine_hev_bumps_are_signed_v8u8` |
| The bytes are signed: 52 to 84 % of each byte position within 32 of zero (`0x00` and `0xff` most common), 3 to 12 % within 32 of `0x80` | byte histograms of the required and optional data | as above, and `disc_array_readers_and_the_v8u8_bump_pack` (h3-convert) |

### Interleaved cube maps

| Claim | How | Test |
|---|---|---|
| Sandtrap's `shrine_shrine_cubemaps` (32 x 32 `dxt5`, no mips): texture 0's six faces at 16 KiB each, texture 1 at +8192, nothing else in the 96 KiB | every non-`0xcd` 16-byte block of a pair's allocation is one of the two textures' (768 of 768), none left | `interleaved_cube_maps_shift_by_the_same_rule`, `disc_interleaved_cube_maps_read_their_faces` |
| The Pit's and Valhalla's (128 x 128, 2 mips): the required data is level 1's six faces then level 2's, each its own 16 KiB surface; texture 1 at +8192 | the same coverage test, level by level against face by face: level by level covers 1920 of 1920 blocks with no leftover, face by face 1344 | `a_cube_allocation_is_level_by_level_six_faces_each` |
| The Pit's optional data (the base, six whole tiles a texture): texture 1 after texture 0's six faces (+98304), not face by face | each face of each texture's base, block means downsampled 2 x, against level 1 of the same face: mean error 3 to 7 for "after", 27 to 45 for face by face (face 0 of texture 0 and face 5 of texture 1 agree under both) | `interleaved_cube_maps_shift_by_the_same_rule` |

### Arrays

| Claim | How | Test |
|---|---|---|
| The Pit's and Sandtrap's arrays are their two lightmap arrays (1024 square, 8 and 2 `dxt5` slices, tiled, no mips) and `water_ripples` (256 square, 3 `a8r8g8b8` slices, 8 mips, usage 19, the slices' base levels in the optional data: 786432 bytes) | image records and segments | `disc_cyberdyne_arrays_read_slice_by_slice` |
| The lightmap arrays are named by the scenario's lighting tag, as `lightprobe_texture_reference` and `dominant_light_intensity_texture_reference` | tag references | `disc_array_readers_and_the_v8u8_bump_pack` |
| `water_ripples` is named by no shader and no water method; one reference sits in the material effect `tough_organic_wood_tree_dynamic` | tag references | as above (no reader) |

### Cube pairs of two sizes

Guardian's `guardian_guardian_cubemaps` failed both Guardian disc tests (`image 1 (Cube dxt5 32x32 mips 0): bitmap level range 0x0+0x400 exceeds 0x0`): its pair 0 is a 128 x 128 lead (2 mips) and a 32 x 32 texture 1 (no mips), and the reader placed texture 1's base in the optional data, after the lead's six whole-tile faces, where the 96 KiB optional data ends. Same method as above, over every map of the disc; probes `gcube.py`, `gfit.py`, `occ.py`, `cubefit.py`, `rule.py` (Python, the lane ran no Rust). Base: master merged with `rush/cf441f71` at `f8c875e760`; commit: the one that adds this section.

| Claim | How | Test |
|---|---|---|
| Guardian pair 0: the optional data (96 KiB) is the lead's 128 x 128 base alone, 6144 of 6144 blocks; the required data (192 KiB) is the lead's levels 1 and 2 (1920 blocks) and texture 1's six faces at +8192 (384), nothing left over | every non-`0xcd` 16-byte block of each allocation against the planned blocks | `disc_interleaved_cube_maps_read_their_faces`, `disc_every_guardian_bitmap_decodes` (h3-map), `disc_every_guardian_bitmap_converts` (h3-assets) |
| A texture's `high_res_pixels_size` does not say where its base is: Guardian's 32 x 32 names 0 and has none in the optional data, every 64 x 64 cube names 98304 and has none | the same coverage over each pair | as above |
| The lead is the larger texture, whichever index: `040_voi`'s pairs of a 32 x 32 texture 0 and a 128 x 128 texture 1 have the 128 at the start | a search over both textures' offsets for an exact cover | `a_smaller_interleaved_cube_sits_beside_the_lead_s_level_1` |
| A smaller texture sits half a tile past the start of the lead's level 1, not at the first clear half tile of the lead's whole chain: Construct's 64 x 64 + 32 x 32 pairs (no optional data) have the 32 x 32 at 0x1a000, where 0x2000 is also clear | as above | as above |
| The rules cover all 683 cube pairs of the disc exactly (both allocations, nothing left over): 236 of 64 + 64, 180 of 128 + 128, 72 of 32 + 32, 114 of 128 + 64, 55 of 64 + 32, 26 of 128 + 32; 2 more on `010_jungle` have a 16 x 16 texture whose chain reaches the mip tail | `rule.py` | none (Python) |
| 2D pairs of two sizes exist only on campaign maps and Narrows: `reference_grids` (4 with 8, 16 with 32 square) and `truth_skin_detail_bump` (128 with 512); none was fitted | the pair census | none |
