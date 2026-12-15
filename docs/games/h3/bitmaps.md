# Halo 3 bitmaps: pixels read from a map, converted to Halo 2 `bitm`

Status: Partly built (slice 3 of [import.md](import.md)). Plain 2D images, cube maps and interleaved pairs of either convert; arrays are left out by name (the lightmap bundle and the water pack read theirs from the map), as are bitmaps with no pixels in any map of the disc; volumes are refused. Tests compile (`cargo check -p h3-map --tests`, `-p h3-assets --tests`), not yet run.
Code: `crates/games/h3-map/src/{bitmap,xenos,texel}.rs` (reader), `crates/games/h3-assets/src/{bitmaps,store}.rs` (converter, store entry). Tests: `h3-map/src/{bitmap_tests,xenos}.rs`, `h3-assets/src/tests.rs`; disc tier `cargo xtask test --disc -p h3-map -p h3-assets`.
Switch: none. Evidence and the per-format image counts: [notes/2026-12-05-bitmaps-evidence.md](notes/2026-12-05-bitmaps-evidence.md); interleaved textures: [notes/2026-12-06-interleaved-foliage-counter-evidence.md](notes/2026-12-06-interleaved-foliage-counter-evidence.md); The Pit and Sandtrap (empty rows, `v8u8`, interleaved cube maps, arrays): [notes/2026-12-06-pit-sandtrap-bitmaps-evidence.md](notes/2026-12-06-pit-sandtrap-bitmaps-evidence.md).

```mermaid
flowchart LR
    T["bitm tag"] --> D["hardware_textures datum"] --> Z["zone row"] --> S["play segment"]
    S --> P["pages: required + optional"] --> U["Xenos untile + word swap"]
    U --> L["Level: plain rows, little-endian"] --> C["h3-assets: Halo 2 layout"] --> H["Halo 2 bitm, halo3\\ key"]
```

## Where the pixels are

| Step | Rule | Code |
|---|---|---|
| Datum | image `i` takes `hardware_textures[i]`; an interleaved one `interleaved_hardware_textures[interleaved_interop_index]` | `Bitmap::resource_datum` |
| Resource | the `zone` row the datum names; its parent must be this tag | `Bitmap::locate` |
| Segment | the row's segment index into `play`'s segments | `Segment::required`, `Segment::optional` |
| Plain image | whole chain at the required page and offset | `Image::levels` |
| High resolution (`high_size > 0`) | level 0 at the optional page; levels 1+ at the required | `Image::levels` |
| Interleaved cube | all authored levels, six faces per level | `Image::levels`, `allocation_plans` |
| Other cube map, array | base level only, one padded surface per face or slice | `Image::levels` |
| Empty row or segment | `Bitmap::locate` returns `Error::NoData`. The exporter checks the [source bitmap index](#empty-resource-rows) for a matching image. | `Bitmap::locate`, `read_levels` |
| Interleaved (`more_flags & 0x40`) | two images share one resource; see [Interleaved textures](#interleaved-textures) | `Bitmap::locate_interleaved` |

Each image has its own resource: `low_offset` is not added, `high_offset` is 0 on Guardian, and `low_size` is not trusted (some negative, many 0).

## Interleaved textures

Two images with the same `interleaved_interop_index` share one resource: `interleaved_texture_index` 0 and 1. The lead is the larger of the two, texture 0 when they are the same size. Each allocation (the required data, and the optional data when the segment has it) holds both images' tiled levels, laid out as if each were alone, the other shifted by a byte offset. Bytes neither image uses are `0xcd`.

```
allocation:  [ the lead's tiles .... ]
                     [ the other's tiles .... ]   <- shifted by k x half a tile
             0      k x 32 x 32 x bpb / 2
```

| Rule | Value | Code |
|---|---|---|
| Each texture's levels | as if it were alone: a 2D chain, or a cube map level by level, six faces per level. Packed levels reuse each face’s tile | `allocation_plans` |
| The lead | at the allocation's start | `Bitmap::locate_interleaved` |
| The other, the same size | the smallest `k >= 1` whole half tiles (`32 x 32 x bytes per block / 2`) at which none of its blocks lands on one of the lead's, over that allocation's levels | `interleave_shift` |
| The other, smaller (a cube or 2D pair) | in the required data, at the start of the lead's level 1 plus the smallest `k` half tiles clear of the lead's levels 1+: its whole chain, or levels 1+ when it has high resolution data of its own (below) | `Bitmap::locate_interleaved` |
| High resolution | the segment's optional data, not `high_res_pixels_size` (`numbers_plate` names 8 KiB and its segment has none; every 64 x 64 cube names 96 KiB and has none): the base level of each texture the lead's size | `Bitmap::locate_interleaved` |
| High resolution of a smaller 2D texture | when the segment has optional data and the texture's own `high_res_pixels_size` is above 0: its base level in the optional data, the smallest `k` half tiles clear of the lead's base (a smaller cube's base is in the required data, whole chain) | `Bitmap::locate_interleaved` |
| Levels in the optional data | the base level; levels 1+ in the required, as a plain image | `Image::levels` |
| Packed cube | A 16 x 16 `dxt5` cube with four mips uses one tile per face. The five levels start at block coordinates (4,0), (2,0), (1,0), (0,2) and (0,1). | `allocation_plans` |
| Other cube tails, arrays, volumes, untiled pairs and indices past 1 | refused by name (`Error::Unsupported`) | `allocation_plans`, `Bitmap::locate_interleaved` |
| Blank slot (`reference_grids` on most maps) | the blank zone row: `Error::NoData`, then the other maps' pixels as for any blank row | `Bitmap::locate`, `read_levels` |

A smaller texture does not take the first clear half tile over the lead's whole chain: Construct's 64 x 64 and 32 x 32 pair would put the 32 x 32 beside the lead's base, and it is beside the lead's level 1. Counted from the lead's level 1, the rule is the same with or without the optional data:

```
Guardian  (128 + 32, optional = 128 base)   required: [ 64 x6 | 32 x6 ]      small at 0x2000
Construct (64 + 32, no optional)            required: [ 64 x6 | 32 x6 ]      small at 0x18000 + 0x2000
                                                        ^ lead level 1 starts at 0 / 0x18000
```

The shifts the disc's pairs decode at, each the rule's:

| Bitmap | Image | Allocation | Shift |
|---|---|---|---|
| `battle_rifle\bitmaps\numbers_plate` | 32 x 32 `dxt1`, 5 mips | required | 4096 |
| the HUD compass | 128 x 128 `dxt1` | required (levels 1+) | 4096 |
| the HUD compass | 128 x 128 `dxt1` | optional (base, a whole tile) | 8192 |
| a glowbug | 32 x 32 `dxt5` | required | 8192 |
| `scorpion\bitmaps\icon` | 64 x 64 `dxn_mono_alpha` | required | 8192 |
| `010_jungle_010_bsp_050_cubemaps` pair 2 | 32 x 32 lead without mips, packed 16 x 16 cube | required, after the lead’s six faces | 98304 + 8192 |
| `010_jungle_010_bsp_050_cubemaps` pair 4 | two packed 16 x 16 cubes | required | 8192 |
| `shrine_shrine_cubemaps` | 32 x 32 `dxt5` cube, no mips | required (each face half a tile) | 8192 |
| `cyberdyne_cyberdyne_cubemaps`, `riverworld_riverworld_cubemaps` | 128 x 128 `dxt5` cube | required (levels 1, 2) | 8192 |
| `cyberdyne_cyberdyne_cubemaps` | 128 x 128 `dxt5` cube | optional (base: six whole tiles) | 98304 |
| `guardian_guardian_cubemaps` pair 0 | 128 x 128 (2 mips) lead, 32 x 32 texture 1 (none) | required (the lead's levels 1, 2; texture 1 whole) | 8192 |
| a campaign or Construct cube pair | 64 x 64 (1 mip) lead, 32 x 32 (none) | required (no optional data) | 98304 + 8192 |
| `reference_grids` (`chill`, `120_halo`) | 8 x 8 (3 mips) lead, 4 x 4 (2 mips) texture 0, `dxn_mono_alpha`, every level in the mip tail | required (no optional data) | 0 + 8192 |
| `reference_grids` | 32 x 32 (5 mips) lead, 16 x 16 (4 mips) texture 0 | required (no optional data) | 16384 + 8192 |
| `truth_skin_detail_bump` (`020_base`, `100_citadel`) | 512 x 512 (9 mips) `ctx1` lead, 128 x 128 (7 mips) | required (levels 1+ of each) | 45056 |
| `truth_skin_detail_bump` | the same | optional (the two bases: 131072 bytes, then 8192) | 131072 |

`numbers_plate` is the assault rifle's counter: ten images, image `k` the digit `k` ([materials.md](materials.md), "Map frames"). The interleaved cube maps are `<map>_<map>_cubemaps`, by name the level's reflection cube maps.

A smaller cube starts beside the lead’s first mip. A 32 x 32 lead without mips uses the same rule, leaving the first half of each following tile empty. `disc_packed_cubes_and_dam_probes` checks the source block hashes for Sierra’s two packed pairs and Valhalla’s two dam probes.

The 2D pairs of two sizes follow them: the blocks the rules place cover every block the disc's allocations hold, except the levels of the mip tail past the third, which the reader does not place ([notes/2026-12-11-h3-donor-bitmaps-and-2d-pairs-evidence.md](notes/2026-12-11-h3-donor-bitmaps-and-2d-pairs-evidence.md)).

## Empty resource rows

A bitmap whose zone row is blank (type `0xff`, no owner, no segment) has no pixels in the level: not in its pages, not in the tag (`processed_pixel_data` empty), and `shared.map` and `campaign.map` are page stores with no tag index and no zone. The cache builder blanks the row of a bitmap no content of the level loads (a decal system with no placement, a default map no shader draws with), and the tag stays because another tag names it. The same tag is filled in the maps that do load it, and it is one tag: the same picture in every map.

Some campaign bitmaps retain an owned zone row whose `play` segment sets both page indices and both offsets to `-1`. This sentinel also gives `Error::NoData`, even when the image header lists high-resolution pixels. A missing optional span on an ordinary split image with a populated required span remains an error.

The exporter builds one bitmap index for the entire disc (`disc::resource_index`). Each populated row records the tag path, image number, image layout and the resource file, page and offset for each resolution. The index retains just those records and the bounded resource streams. Reading a blank row requires a matching path, image number, size, type, format, mip count and interleave layout.

`h3_store_import::indexed_set` shares this index between the level conversions and the workers writing lightmaps and texture packs. They read pixel data on demand. A standalone map reader without the export index has only the level and its declared shared resources.

On the disc this gives pixels to 57 of the 76 bitmaps the eleven multiplayer maps blank (`masterchief_new_bump` and the Shade's maps from every campaign map, `decal_damage_cracker_2` from `030_outskirts` and `040_voi`, `alpha_grey50` from `zanzibar`, `reference_grids` from `chill`); `mortar_blast_large` and its bump come from `mainmenu.map` ([evidence](notes/2026-12-10-mainmenu-resident-bitmaps-evidence.md), [bitmap coverage](notes/2026-12-11-h3-donor-bitmaps-and-2d-pairs-evidence.md)).

The disc test `disc_campaign_empty_segments_match_the_source_pixels` compares
each recovered level or cube face with a direct read from a populated map.

| Empty segment in | Matching picture | Direct source used by the test |
|---|---|---|
| `020_base` | `rain_alpha` and the four `dam_plasma_jail` bitmaps | `010_jungle` |
| `020_base` | Four Pelican and Phantom LOD bitmaps | `100_citadel` |
| `010_jungle` | Jungle Walk night river and stream cube maps | `005_intro` |

The index selects by tag path and image layout. These example sources impose
no map order. The steam particle `spout` and the wind tunnel's `dust` in
`020_base` have empty segments without a populated match, so they stay
`Error::NoData`.

The 39 bitmaps with blank zone rows on every map that names them (listed in the bitmap coverage note) have no pixels anywhere: the import leaves each out by name (`left out`, [import.md](import.md), "Import CLI"), and a texture pack that wants one names it as a by-design loss (`h3_map::bitmap::NOWHERE_BY_DESIGN`: in `losses.txt`, not an error) and draws the family default, as retail has nothing to draw either. All omissions appear in `import.log` and with `--verbose`. The table excludes unused debug and default bitmaps.

| Bitmap | Maps blank | What names it, and why nothing loads it |
|---|---|---|
| `shaders\default_bitmaps\bitmaps\gray_50_percent_linear`, `monochrome_alpha_grid`, `color_green` | 23, 23, 1 | render method options' default maps; a blank row says no shader of the map draws with the default |
| `rasterizer\invalid` | 21 | no tag of the map |
| `fx\particles\models\debris\flood_chips\_bitmaps\fx_flood_chips` | 23 | the Flood shell impact effect (`brittle_flood_shell`) |
| `levels\shared\decals\human\military\unscdf_flag_white`, `...\nature\mud\mud_splat` and `_bump`, `...\nature\snow\snow_crack`, `frozen_sleet` and their bumps, `...\stains\forerunner_stains\bitmaps\water_11`, and the other decal systems of the list | 1 to 4 each | decal maps; the scenario's decal palette holds systems no decal is placed with (The Pit: `decal_unsc_white`, `old_oil`, `paint_stain`, 0 placements each) |
| `levels\multi\shrine\bitmaps\sand_mound_decal_dif`, `sand_mound_decal_bump`, `levels\shared\bitmaps\multi\sand_color_overlay`, `sand_detail_bump` | Sandtrap | the `sand_mound` decal system (in the palette, 0 placements); the shader `levels\multi\shrine\shaders\z_null_stone_broken` only |
| `levels\shared\decorators\bitmaps\cinderblock`, `rocks_river`, `decorator_rocks_out`, `levels\multi\isolation\bitmaps\cust_fins_side_dif`, `levels\shared\bitmaps\flood\flood_sack_destroyed_spec`, `objects\levels\shared\bfg\bitmaps\bfg_dirt_spec`, `objects\bitmaps\reflection_maps\black_glass`, `levels\solo\120_halo\sky\bitmaps\waypoint_from_space` | 1 to 5 each | decorator sets and objects not placed or not loaded |

## Arrays

Halo 2 has no texture array, so an array is no Halo 2 `bitm` (`h3_assets::Error::Array`). The import names each with what reads it (`h3_convert::textures::array_readers`):

| Array | Slices | Read by |
|---|---|---|
| `<map>_lightmap_<map>_16f_lp_array_dxt5` | 8 `dxt5`, 1024 square | the lightmap bundle: the SH coefficients ([lighting.md](lighting.md)) |
| `<map>_lightmap_<map>_16f_lp_array_intensity_dxt5` | 2 `dxt5`, 1024 square | the lightmap bundle: the dominant light |
| a water method's `wave_displacement_array`, `wave_slope_array`, its cube | per look | the water pack, slices stacked ([water.md](../../engine/native-render/water.md), "The water pack") |
| `levels\shared\bitmaps\nature\water\water_ripples` | 3 `a8r8g8b8`, 256 square, slices in the optional data | nothing: no shader or water look of The Pit or Sandtrap names it (one tag reference to it is in a material effect, `tough_organic_wood_tree_dynamic`); by its name and usage the interaction ripples' texture, the ripple pass (`k_is_water_interaction`) the native water does not draw ([water.md](../../engine/native-render/water.md)). It reads (`disc_cyberdyne_arrays_read_slice_by_slice`); converting it waits for that pass |

The lightmap arrays matter only through the bundle: our lightmap path decodes them there, and no Halo 2 tag needs them.

## Untiling

Each level is its own tiled surface (`xenos.rs`).

| Part | Rule |
|---|---|
| Tile | 32 x 32 blocks (one texel, or one 4 x 4 DXT block); `tiled_offset` mixes x and y bits into address bits 6 to 8 and 11 |
| Surface | pitch and height round up to whole tiles; footprint to 4096 bytes |
| Level pitch, height | below the base: power of two, then 32 blocks; the base: 32 only |
| Mip tail | The first three levels with a side of 16 texels or fewer share a tile. `plan_levels` stops there. |
| Mip tail axis | Round both base dimensions up to powers of two. Offset level `i` of the tail by `16 >> i` texels along y if the rounded width exceeds the rounded height, along x otherwise. |
| Mip count 0 | one plain surface |
| Thin image with mips | base level is in the tail |
| Tiled or linear | `more_flags` bit 3 (`xbox360_tiled_texture`, `Image::is_tiled`) selects tiled storage even at 16 x 8 blocks. Images without it have linear rows. |
| Linear row pitch | With `more_flags` bit 1 (`xbox360_pitch_memory_spacing`), each row starts on a 32-block boundary. `Image::levels` copies only `ceil(width / block)` blocks per row. The last row needs no trailing padding. Without bit 1 the rows are tightly packed. |
| Byte order | after untiling (`native_order`): DXT, BC4, BC5, CTX1 swap each 16-bit word; 2- and 4-byte texels reverse; half floats swap per component |

## Formats

| Halo 3 | Halo 2 | Conversion |
|---|---|---|
| `dxt5`, `dxt1`, `dxt3`, `a4r4g4b4`, `ay8`, `a8r8g8b8`, `y8`, `a8y8`, `a8`, `r5g6b5` | same | same bytes |
| `ctx1` | A8R8G8B8 | x, y kept, z rebuilt into blue, alpha opaque; 8x bits |
| `dxn` | A8R8G8B8 | the same; 4x bits |
| `dxn_mono_alpha` | A8Y8 | luminance and alpha at 8 bits; 2x bits |
| `dxt5a_mono` | Y8 | channel as luminance; 2x |
| `dxt3a_mono` | Y8 | 4-bit channel widened to 8; 2x |
| `dxt5a_alpha`, `dxt5a` | A8 | channel as alpha; 2x |
| `dxt3a_alpha` | A8 | 4-bit alpha widened |
| `abgrfp16` | A8R8G8B8 | floats clamped to 0..1, 8 bits |
| `v8u8` | A8R8G8B8 | signed u, v (`-127..127` for `-1..1`, -128 as -1) as x, y; z rebuilt into blue, as `dxn`; 2x bits (`signed_normal_texel`) |
| `a4r4g4b4_font` (17) | A4R4G4B4 | retyped (Halo 2 gives 17 to P8 bump); not in Guardian |
| `r8` | Y8 | decoded; not in Guardian |
| `g8b8` `q8w8v8u8` `a2r10g10b10` `a16b16g16r16` `v16u16` `dxt3a_1111` | none | `Error::Unsupported` naming the format (`target`); not in Guardian |

`v8u8` is signed: Sandtrap's `hev1_bump` and `hev2_bump` (bump maps, 1024 and 512 square, every level) have most texels within 32 of zero, none clustered at 128. The reader's RGBA8 (`Level::to_rgba8`) biases each byte by 128, so a bump decode's `t * 2 - 1` reads the vector back, as the water pack's `v8u8` slope array does (`h3_convert::water::rgba8`); the texture pack keeps it linear. A Halo 2 bump map is an unsigned normal, so the Halo 2 image is the rebuilt normal, the form `dxn` and `ctx1` take.

Halo 2 has no DXN or CTX1, so a normal map is A8R8G8B8 with x red, y green, unit z blue (`normal_texel`).

## The Halo 2 image

| Property | Rule | Code |
|---|---|---|
| Layout | `assets::texture_desc` sizes and offsets; DXT chain stops at one block (`stored_dxt_levels`); cube faces on the 128-byte stride | `convert_image` |
| DXT | blocks as read, flags `0x203` (`0x1` when both sides are powers of two) | `convert_image` |
| Uncompressed, power of two | levels swizzled with `gfx::swizzle`, flags `0x209` | `convert_image` |
| Uncompressed, other size | linear `0x210`, rows padded to 64 bytes, no mip chain (`ConvertedImage::dropped_mips`) | `convert_image` |
| Mips | `mip_count` = contiguous levels read, less one | `convert_image` |
| LOD 0 | layout rounded to 128 bytes, one raw resource; LODs 1, 2 absent | `convert_with` |
| Record | `IMAGE_CACHED`, "none" cache words, runtime ID the tag's datum (as `h1_assets::bitmaps::convert`) | `convert_with` |
| Header | type 2 for a cube, else 0; sequences and sprites copied; `usage`, `encoding` 0 | `convert_with` |
| Refused by name | arrays (`Error::Array`, left out by the import), volumes, formats `target` lacks | `convert_image` |

## HUD digits

`h3_assets::ramp::digits` reads the ten Conduit-18 glyphs from `maps/fonts/font_package.bin` through `h3_map::font::Package`. The [HUD](hud.md) draws them as sprites 0 through 9 in sequence 0 of a single `bitm`. Each cell keeps the glyph's left bearing and full line height. Its bounds exclude the transparent gutter.

`DigitSheet` reports the pen advance and cell dimensions in source pixels. The ink range spans all ten digits from the first covered row to the edge below the last. The A8R8G8B8 texels use the default `chgd` highlight (`#5da9ff`) and the glyph's four-bit coverage expanded to eight-bit alpha.

## Store

`h3_assets::store::to_store` converts one `bitm` of a `MapSet` and puts it. Its halves are `read_bitmap`, which reads the tag and inflates each image's pages on the map's thread (`h3_map::bitmap::fetch_levels`), and `ReadBitmap::convert`, which untiles and converts with no map, so the import converts a map's bitmaps on one worker per core and puts them in tag order. It puts the tag as `halo3\<path>.bitm` (lower case) through a `Sink` (`MemorySink` in tests). `ReadBitmap::convert` and `put_converted` build with `Built::new_in(Game::Halo3, ..)`, so `Built::templates` is empty. The real sink is `h3_store_import::StoreSink` (`Store::put_built` on `Store::open_game(Game::Halo3, ..)`; [import.md](import.md), "Import CLI"); the `Source` is `SourceKind::Disc`, the map's stem, `LevelKind::Multiplayer`. A bitmap an earlier import of the same disc converted is put from the bitmap memo instead ([import.md](import.md), "Sound and bitmap memos").

## Evidence

[notes/2026-12-05-bitmaps-evidence.md](notes/2026-12-05-bitmaps-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The half-tile rule for interleaved pairs of other sizes and formats than the five above: the rule fits them, no pair outside them was decoded by eye.
- The reader omits non-interleaved cube mips and the 2D mip tail from level four.
- Channel order of `abgrfp16`.
- Halo 2 renderers' use of a Halo 3 normal map as A8R8G8B8 and luminance-only maps as Y8.
- `water_ripples`: what in retail binds it (no shader or water look of The Pit or Sandtrap names it).
- Whether every other map's empty rows are, like The Pit's and Sandtrap's, bitmaps nothing of the map loads.
- In the packed cubes, the final two levels have identical bytes on every face. The source cannot distinguish their order.
- Halo 3's bump shader on `v8u8` against a capture: the sign is read from the data, the rebuilt z from the `dxn` path.
