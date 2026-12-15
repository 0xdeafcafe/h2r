# Bitmap pixels on Halo 2 Vista and MCC

Status: Partly built. Pixels convert both ways and both Vista/MCC containers pack and unpack; the element's layout change (MCC 0xa8) and MCC's pixel storage are not covered.
Code: `crates/formats/tags/src/vista_mcc_bitmap.rs` (`to_vista_mcc`, `to_vista_mcc_with_bump_palette`, `from_vista_mcc`, `lightmap_from_vista_mcc`, `lightmap_to_vista_mcc`, `pack_vista`, `pack_mcc`). Tests: `crates/formats/tags/src/vista_mcc_bitmap_tests.rs`.
Switch: none.

`tags::vista_mcc_bitmap` turns one LOD chain of a bitmap image between the Xbox cache form and the form Halo 2 Vista and MCC store. An `Image` carries the Xbox element's field meanings (`records::BitmapImage`) and the chain's bytes; the element's own layout is not this module's.

```mermaid
flowchart LR
  X["Xbox chain<br/>swizzled or linear (64-byte pitch)<br/>faces and chain padded to 128"] -- to_vista_mcc --> P["Vista/MCC chain<br/>row-major, tight, no padding"]
  P -- from_vista_mcc --> X
  P -- pack_vista --> V["one zlib stream"]
  P -- pack_mcc --> M["u32 n, i32 size[n], chunks"]
```

## How it works

| Step | `to_vista_mcc` (Xbox to Vista/MCC) | `from_vista_mcc` (Vista/MCC to Xbox) |
|---|---|---|
| Shape | `Shape::of`: 2D, volume (depth slices) or cube (6 square faces); `mip_count + 1` levels | same |
| Levels | DXT 2D and cube chains keep the levels the Xbox stores (to the first level that fits one 4x4 block); `mip_count` says so | the same cut |
| Order | face-major, then level; Xbox faces padded to 128 bytes (not the last) | the padding added, the chain padded to 128 |
| Storage | swizzled levels unswizzled (`Morton`), linear rows lose the 64-byte pitch | an uncompressed image whose sides are powers of two is swizzled; a single 2D level that is not, of a format the decoders read linear (`assets::bitmap::FORMAT_TABLE`), goes linear ([Layout on the Xbox](#layout-on-the-xbox)) |
| Format | widened (table below) | kept |
| Flags | bit 3 (swizzled) cleared, bit 13 set, bit 2 (palettised) cleared for P8 bump and P8 | bits 13, 4 and 3 cleared, then 4 or 3 set as laid out |

Swizzling hands address bits out from the bottom, round-robin x, y, z, skipping an axis whose bits are used up: the classic interleave for a square, a row of square tiles otherwise ([gfx swizzle](../../platform/gfx/graphics.md), **Code** `crates/platform/gfx/src/swizzle.rs`).

### Layout on the Xbox

| Image | Xbox maps | `from_vista_mcc` |
|---|---|---|
| power of two, cache policy other than HUD or UI | swizzled, every one | swizzled |
| power of two, HUD or UI | mostly swizzled, some one-level images linear | swizzled |
| not a power of two | linear, one level | linear |

The game's object and structure passes refuse a linear stage image
(`crates/engine/native-render/src/stage_images.rs`, `decode` with
`refuse_linear`): a power-of-two material picture made linear draws
nothing. Counts in the [2026-12-15 note](notes/2026-12-15-xbox-bitmap-layouts.md).

## Formats

| Xbox | Vista/MCC | Texel on the way | Evidence |
|---|---|---|---|
| A4R4G4B4 | A8R8G8B8 | each nibble `n` to `n * 17` | **S** same-named bitmaps; **Test** `a4r4g4b4_widens_by_repeating_nibbles` |
| A1R5G5B5 | A8R8G8B8 | alpha 0 or 255; 5 bits `v` to `v << 3 \| v >> 2` | **S**; **Test** `a1r5g5b5_widens_with_alpha_all_or_nothing` |
| R5G6B5 | A8R8G8B8 | alpha 255; 6 bits `v` to `v << 2 \| v >> 4` | **S**; **Test** `r5g6b5_widens_opaque` |
| P8 bump | X8R8G8B8 when every texel takes an opaque entry, else A8R8G8B8 | each index becomes its entry of the game's bump palette, given by the caller (`to_vista_mcc_with_bump_palette`; the scene palette of the disc's `default.xbe`, `tags::lighting::scene_palette`, which the Xbox binds at the scene's stages); `to_vista_mcc` refuses | **V** [P8 bump on Vista](#p8-bump-on-vista); **Test** `p8_bump_widens_through_the_given_table_only`, `p8_bump_is_x8r8g8b8_when_every_texel_is_opaque` |
| AY8 | A8Y8 | the byte as both luminance (low) and alpha (high) | **S**; **Test** `ay8_becomes_a8y8_with_both_bytes` |
| DXT1, DXT3, DXT5 | same | blocks copied | **S**; **Test** `dxt_stays_and_keeps_the_stored_levels` |
| A8, Y8, A8Y8, X8R8G8B8, A8R8G8B8, V8U8, G8B8 | same | copied | **Design** |
| P8 lightmap page | A8R8G8B8, flags `0x201` | each index becomes its entry of the `ltmp` palette the page is paired with (`lightmap_to_vista_mcc`); back, each texel the index of its nearest entry (`lightmap_from_vista_mcc`) | **V** [Lightmap pages](#lightmap-pages); **Test** `a_lightmap_page_of_palette_entries_becomes_p8_exactly_and_back` |
| other P8 | X8R8G8B8 when every texel takes an opaque entry, else A8R8G8B8 | each index becomes its entry of the palette given for P8 bump (`to_vista_mcc_with_bump_palette`); `to_vista_mcc` refuses. An approximation, reported as one | **S** [P8 on Vista](#p8-on-vista); **Test** `p8_widens_through_the_given_table_only` |
| float formats | refused | | **Design** |

The **S** rows rest on bitmaps of the same name changing format between the Xbox and Vista maps (compared on the owner's Xbox and Vista maps), not on a read of the Vista/MCC engine's loader.

### P8 bump on Vista

The Xbox game samples a P8 bump image through the palette bound at its
stage, the scene palette `0x00015b70` binds from `default.xbe`
([native-objects-programs.md](../../engine/native-render/objects/native-objects-programs.md)).
Vista keeps no palette: its own bitmaps of the same names are 32-bit or DXT1.
Counts from the [2026-12-15 note](notes/2026-12-15-xbox-to-vista-bump-and-decorator-sets.md):

| Vista image of an Xbox P8 bump image | Images | Level 0 against the Xbox indices through the scene palette |
|---|---|---|
| X8R8G8B8 | 47 (46 the same size) | every texel's palette entry opaque (46 of 46); the palette entry nearest each Vista texel is the Xbox index's entry for 98.1% of 4,556,800 texels |
| A8R8G8B8 | 4 | each takes a clear entry (4 of 4); alpha equal on 97.3% and nearest entry on 81.2% of 70,656 texels |
| DXT1 | 3 | not compared |

The palette's alphas are 255 or 0. Vista's pictures are the unquantised
normals the Xbox indices were chosen from, so widening through the
palette gives each texel the nearest normal the Xbox had, not Vista's
bytes.

### P8 on Vista

A P8 image that is not a lightmap page (no `ltmp` names its bitmap)
holds no palette either. The device expands it
through the palette bound at the stage that samples it
([native-world-materials.md](../../engine/native-render/world/native-world-materials.md),
"Palettised stage bitmaps"):

| Stage | Palette bound | Evidence |
|---|---|---|
| 0..2 | the scene palette, the one P8 bump widens through | **E** `native_targets_glue::stage_palette`; `mask::through_palette` reads cutouts the same way |
| 3 | a lightmap's palette, in the structure's draw | **E** same |

The tag does not say which stage samples an image, so the export widens
a P8 image through the scene palette, the palette of three stages of
four, and lists the tag in the export's report as approximated
(`raws::Resources::approximated`, `ExportReport::approximated`). No
Vista map here holds a bitmap of a P8 image's name
([2026-12-15 note](notes/2026-12-15-xbox-to-vista-bump-and-decorator-sets.md#p8-pictures)),
so the result is not compared with Vista's. With no palette given
(`h2 cache export` without `--disc` and no default disc) the image is
refused.
### Lightmap pages

The game draws a lightmap page as P8 through the `ltmp` palette its
render info names (`ltmp +0x80` group: palettes `+0x8`, render infos
`+0x28` and `+0x48`, page `i16` and palette `i8`); a 32-bit page is read
only with palette `-1` (`crates/engine/native-render/src/load.rs`,
`decode_lightmap`). Vista keeps the palettes and the pairing but stores
each page 32-bit. Counts from the [2026-12-15
note](notes/2026-12-15-vista-lightmap-pages.md):

| | Xbox | Vista |
|---|---|---|
| Page | P8, flags `0x1209` (bits 0, 3, 9, 12) | A8R8G8B8, flags `0x201` (bits 0, 9) |
| Palettes | in the `ltmp`, paired by render info | the same |
| Texels | indices | unquantised colours: 2 to 5% equal an entry; 97 to 99% of lit texels within 4 per channel of the nearest |
| Outside the charts | indices | alpha 0 or 128, two fixed colours |

| Function | Does |
|---|---|
| `lightmap_from_vista_mcc(pc, palette)` | each texel to the index of the entry nearest its colour (squared distance over red, green, blue; alpha ignored; the lowest index of equals), swizzled as `from_vista_mcc` lays out P8; flags gain bits 3 and 12. `PaletteFit` gives the texels, the exact ones, the translucent ones and the largest channel error |
| `lightmap_to_vista_mcc(xbox, palette)` | each index to its entry, row-major A8R8G8B8; flags lose bits 2, 3 and 12, bit 13 not set |

`lightmap_from_vista_mcc` then `lightmap_to_vista_mcc` gives back a page whose texels
are all entries. A Vista page comes back as its entries: the unquantised
colours, the fill colours and their alpha are not in the Xbox page.
Bit 12 (`FLAG_XBOX_12`) is on every swizzled uncompressed image of the
Xbox maps checked; what it means is not known.

## Vista/MCC containers

| Form | Layout | Evidence |
|---|---|---|
| Vista | one zlib stream per LOD, starting `78 DA` (`pack_vista`, `unpack_vista`); the stream is exactly the image element's LOD size (`+0x34` for LOD 0), which `VistaMccSource` reads it by (`STATED_SIZES`): the inferred schema pairs no size with LOD 0, and read to the next raw start a stream can be cut short | **V**: 1859 of 1859 LODs of the owner's three maps inflate at that length ([note](notes/2026-12-15-vista-inline-streams.md#bitmap-lods)) |
| MCC | `u32 n`, `i32 size[n]`, the chunks; a size above zero is a zlib stream, below zero raw; each chunk holds 0x40000 bytes of the LOD, the last the rest (`pack_mcc`, `unpack_mcc`) | **S** from the community converter's description; **Test** `mcc_pack_round_trips_with_a_raw_chunk` |

`unpack_mcc` refuses a chunk other than the last that is not 0x40000 bytes, a zero size and bytes after the last chunk. Both unpackers stop at 256 MiB (`MAX_LOD_BYTES`).

## Rules and limits

- A Vista LOD unpacks to `vista_mcc_lod_len`: every face, every level from the LOD's first, tightly packed. Linear rows are not padded.
- `to_vista_mcc` refuses an uncompressed image that is both or neither swizzled and linear, a linear image with levels, faces or slices, P8 bump, P8 and float formats; `to_vista_mcc_with_bump_palette` widens P8 bump and P8, `lightmap_to_vista_mcc` a P8 lightmap page. DXT volumes are refused both ways: their Xbox chain layout is unverified.
- `from_vista_mcc` refuses an image marked swizzled and a non-power-of-two image it cannot make linear.

## Evidence

- **V** Vista keeps only LOD 0 on the maps checked, and each one inflates to exactly `vista_mcc_lod_len`, for 2D, cube and volume images, DXT and uncompressed, linear included (read with a one-off probe of three Vista maps; `vista_lods_unpack_to_their_layout_length` repeats it, `H2_VISTA_MAPS` = the maps' folder).
- **V** Vista elements carry bit 9 on every image and bit 13 on most; some have bit 13 clear. Linear images keep bit 4, many of them not a power of two. Nothing has bit 3.
- **V** Vista's `mainmenu` holds its own A4R4G4B4, A1R5G5B5 and R5G6B5 images, so the Vista/MCC engine reads those formats; widening them follows the same-named bitmaps, not a need.

## Not verified

- MCC's pixel storage inside a chunk (swizzle, tile mode, the 0xa8 element's mipmap info), and whether MCC's raw chunks occur in shipped files.
- Whether the Vista/MCC engine needs bit 13 or bit 9, and what bit 9 means.
- The Xbox chain layout of DXT volumes, and of uncompressed volumes beyond the per-level 3D swizzle.
- `from_vista_mcc` output read by this engine on a running game.
- What Vista makes of a P8 image that is not a lightmap page: no Vista map here holds a bitmap of the name of one, and which stage samples each is not read; the scene palette is a guess for an image a stage-3 pass reads.
- Whether the nearest entry is the index the Xbox build would have chosen: no Xbox map holds the Vista maps' levels.
- Whether Vista draws a page `lightmap_to_vista_mcc` made, whose texels outside the charts are opaque entries.

## Related

- [vista-mcc-container.md](../map/vista-mcc-container.md): the Vista and MCC cache files.
- [map-format.md](../map/map-format.md): the Xbox bitmap element.
