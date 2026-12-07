# Interleaved textures, foliage and the assault rifle's counter

Evidence for [bitmaps.md](../bitmaps.md), "Interleaved textures", and [materials.md](../materials.md), "Foliage" and "Map frames". Nothing here states what the code does; the design pages do.

## 2026-12-06

Method: `riverworld.map` and `guardian.map` on the owner's `halo3.iso`, read by a Python mirror of `h3-map`'s tag, zone, play and page readers and of `xenos-ucode`'s disassembler (the lane ran no Rust tests). Base: master at `8f28cd45d5`; commit: the one that adds this note. The disc tests named below check each claim in Rust.

### Interleaved textures

| Claim | How | Test |
|---|---|---|
| An interleaved image's datum is `interleaved_hardware_textures[interleaved_interop_index]`; the row is a 76-byte bitmap resource with two texture descriptors (`+0x28`, `+0x34`: width, height, depth, levels) | the zone rows of `numbers_plate`, the HUD compass, a glowbug, the scorpion icon | `disc_numbers_plate_digits_decode_from_their_pairs` |
| Texture 0 is at the allocation's start, tiled as a lone image; the bytes no image uses are `0xcd` | every non-`0xcd` block of each allocation is one of texture 0's blocks or one of texture 1's at one shift | as above |
| Texture 1's shift is the first half tile clear of texture 0: 4096 (`numbers_plate`, the compass's mips), 8192 (the compass's base, a glowbug, the scorpion icon) | a search of every 4 KiB shift for which texture 1's footprint lies on non-padding bytes and off texture 0's: one answer each, the rule's | `interleave_shift_is_the_first_half_tile_clear_of_texture_0` |
| `numbers_plate` image `k` is the digit `k` | the ten decoded images on a contact sheet | `disc_numbers_plate_digits_decode_from_their_pairs` (distinct, no padding) |
| High resolution comes from the segment's optional data | `numbers_plate`'s tag names 8192 high resolution bytes; its segment has no optional page and its resource's secondary size is 0 | `locate_places_interleaved_texture_1_half_tiles_past_texture_0` |
| `reference_grids`' interleaved rows are empty | zone row type 255, no segment | `disc_every_guardian_bitmap_decodes` (no data) |
| Valhalla's `riverworld_cubemaps` pairs are cube maps | 28 pairs of 128 x 128 cube maps | refused by name |

### Foliage

| Claim | How |
|---|---|
| Every `rmfl` of Valhalla picks `albedo=default`, `alpha_test=simple`, `material_model=default`, template `shaders\foliage_templates\_0_1_0`, blend mode 0 | the five foliage materials' options and postprocess |
| The pines' leaves (`cit_tree_leafa`, `_leafb`) and the BSP's `riverworld_tree_leafa` to `c` are `rmfl` | the pine's render model materials; the structure's materials |
| The `rmfl` root is `rmsh`'s 0x44-byte layout | the five roots read and written back through `rmsh.txt`'s fields |
| The albedo pixel shader is byte for byte the standard `albedo=default` with the alpha test | the two compiled shaders' microcode compared |
| Every lighting entry point (static_sh, static_per_pixel, static_per_vertex, static_prt_*) is one 252-byte shader: `albedo * v1 * v2 + v3`, times `g_exposure`; the alpha test reads `alpha_test_map`; no dynamic_light entry | its disassembly |
| The vertex shader (`shaders\foliage_shared_vertex_shaders`, skinned static_sh, shader 18) makes L2 SH irradiance from `c240`..`c249` with 0.886227, -1.023328, 0.429043, -0.858086 and 1/π; sways the tree by `c250`, `c251` and `sin`; flips no normal | its disassembly |
| The template has no `diffuse_coefficient` float | its `float_constants` names: `base_map`, `detail_map`, `albedo_color`, `alpha_test_map`, `animation_amplitude_horizontal` |

Tests: `disc_riverworld_foliage_reads_and_writes_back_to_its_bytes` (h3-map), `disc_the_pines_leaves_have_a_native_family` (h3-convert), `foliage_draws_as_the_standard_family_alpha_tested_unbumped` (h3-convert).

### The counter

| Claim | How |
|---|---|
| `assault_rifle\shaders\ones` and `tens` are `rmsh` `constant_color` black, `self_illumination=simple`, `blend_mode=additive`, `self_illum_map` `numbers_plate` | their options and postprocess |
| Their `self_illum_map` texture's `block_index_data` is `0x400`; the postprocess has one overlay, type 7 `frame_index`, input `primary_ammunition_ones` (`tens`: `primary_ammunition_tens`), function `08 34 00 00`, 0.0, 10.0 | the postprocess blocks |
| `block_index_data` packs a count in bits 10 up and a first index below | the `entry_points` and `passes` blocks of the same postprocess: `0x400`, `0x401`, `0x403` against their target blocks |
| Halo 2's `primary_ammunition_ones` and `_tens` are the digit of magazine 0's rounds times 0.1 | `0x000ffb4d`, `0x000ffbbd` (`crates/engine/engine/src/sim_objects/functions/weapon.rs`) |

Tests: `a_self_illumination_frame_reads_back_and_picks_the_digit` (tags), `a_framed_map_reads_the_digit_of_the_rounds` (native-render).

## The assault rifle display and compass (12-07)

| Fact | Evidence |
|---|---|
| `assault_rifle\shaders\display` and `compass` are `rmsh` `self_illumination=simple_with_alpha_mask`, template `_2_0_0_0_0_0_8_1_0_1`; `display` is one 256 x 256 image with a `frame_index` overlay on `primary_ammunition_ones`, `compass` eight 128 x 128 images with input `compass` | `scripts/h3-render-method-dump.py disc/halo3.iso guardian assault_rifle`, bitmap blocks (`0x60`, 0x30 each) of the two tags |
| Only the assault and battle rifles have `frame_index` ammunition overlays; the carbine (`ammo`) and plasma pistol and rifle (`heat`) use scroll and colour overlays | the same dump over every multiplayer map, `weapons` |
| The option differs from `simple` by the alpha: `tfetch2D r1`, `mul r1, r1, c235`, `mulsc r0.w, c99.x, r1.w`, `mul r1.xyz, r1.xyz, r0.www` against `simple`s `r0.xyz` and `c99.xxxx` | `--ucode` static_per_pixel of `ones` against `display`, a two-line diff |
