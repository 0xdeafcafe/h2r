# Halo 3 bitmaps: pixels read from a map, converted to Halo 2 `bitm`

Status: Partly built, slice 3 of [import.md](import.md). Plain 2D images and cube maps are read and converted; interleaved textures, arrays and volumes are refused by name. The tests were written and compiled (`cargo check -p h3map --tests`, `cargo check -p h3-assets --tests`) but not yet run.
Code: `crates/tools/h3map/src/{bitmap,xenos,texel}.rs` (reader), `crates/tools/h3-assets/src/{bitmaps,store}.rs` (converter and store entry). Tests: `crates/tools/h3map/src/{bitmap_tests,xenos}.rs`, `crates/tools/h3-assets/src/tests.rs`.
Switch: none. The disc tier is `cargo xtask test --disc -p h3map -p h3-assets`.

```mermaid
flowchart LR
    T["bitm tag (typed)"] --> D["hardware_textures datum"]
    D --> Z["zone resource row"]
    Z --> S["play segment"]
    S --> P["pages: required + optional"]
    P --> U["Xenos untile + word swap"]
    U --> L["Level: plain rows, little-endian"]
    L --> C["h3-assets: Halo 2 layout"]
    C --> H["Halo 2 bitm + halo3\\ key"]
```

## Where the pixels are

| Step | Rule | Code |
|---|---|---|
| Datum | image `i` takes `hardware_textures[i]`, one datum per image | `Bitmap::resource_datum` |
| Resource | the `zone` row the datum's index names; its parent must be this tag, else the image is refused | `Bitmap::locate` |
| Segment | the row's segment index points into `play`'s segments | `Segment::required`, `Segment::optional` |
| Plain images | the whole chain is at the segment's required page and offset | `Image::levels` |
| High resolution images | `high_size > 0`: level 0 is at the optional page and offset; levels 1 and up are at the required data | `Image::levels` |
| Cube map, array | the base level only: one padded surface per face or slice, back to back | `Image::levels` |
| Empty row | a resource row with no segment is `Error::NoData`: the image has no pixels in the file | `Bitmap::locate` |
| Interleaved (`more_flags & 0x40`) | `Error::Unsupported("interleaved texture")` | `Bitmap::resource_datum` |

Each image has a resource of its own, so `low_offset` (the running sum of the earlier images' sizes, from before the bitmap was split into one resource per image) is not added; `high_offset` is 0 on every Guardian image. An image's own `low_size` is not trusted: some are negative and many images with pixels record 0. Interleaved textures share resources, so their offsets may still apply (unverified).

## Untiling

Level `n` of an image is its own tiled surface. The maths is in `xenos.rs`.

| Part | Rule |
|---|---|
| Tile | 32 x 32 blocks; a block is one texel (uncompressed) or one 4 x 4 block (DXT family). `tiled_offset` mixes x and y bits into address bits 6 to 8 and 11 |
| Surface | pitch and height round up to whole tiles; the footprint rounds up to 4096 bytes |
| Level pitch and height | below the base, rounded up to a power of two and then to 32 blocks; the base only to 32 |
| Mip tail | starts where either side is 16 texels or fewer; its first three levels share one tile, `16 >> i` texels along y for a wide image and along x otherwise. `plan_levels` stops there: tail levels from the fourth on are not read |
| Mip count 0 | one plain surface |
| Thin images with mips | the base level is in the tail |

### Tiled and plain images

`more_flags` bit 3 (`xbox360_tiled_texture`, `Image::is_tiled`) says whether the pixels are a tiled surface. An image without it is plain rows, `ceil(width / block) * ceil(height / block) * bytes` long, in a resource of exactly that size: a tiled 256 x 1 surface would need 28 KB. In Guardian all 126 such images are 2D with no mips and no high resolution pixels. An image with the flag is tiled whatever its size, down to 16 x 8 blocks: tiled small DXT images render correctly and the same bytes read as rows do not.

Byte order is fixed after untiling (`native_order`): DXT, BC4, BC5 and CTX1 blocks swap each 16-bit word; 2- and 4-byte texels reverse; half floats swap per component. A `Level` holds the bytes a PC file holds.

## Formats seen in Guardian

Counts are images, from a decode of every bitmap of Guardian. Type 0 is 2D, 2 a cube map, 3 an array. 52 more images are interleaved (counted apart below) and 10 have an empty resource row.

| Halo 3 format | 2D | Cube | Array | Halo 2 format | Conversion |
|---|---|---|---|---|---|
| `dxt5` | 362 | 2 | 2 | DXT5 | same bytes |
| `a4r4g4b4` | 160 | | | A4R4G4B4 | same bytes |
| `ctx1` | 111 | | | A8R8G8B8 | decoded: x, y kept, z rebuilt into blue, alpha opaque; 8 times the bits |
| `dxt1` | 101 | 6 | | DXT1 | same bytes |
| `dxn_mono_alpha` | 92 | | | A8Y8 | decoded: luminance and alpha at 8 bits each; twice the bits |
| `dxn` | 81 | | | A8R8G8B8 | decoded: x, y kept, z rebuilt into blue, alpha opaque; 4 times the bits |
| `ay8` | 73 | | | AY8 | same bytes |
| `a8r8g8b8` | 69 | 1 | 1 | A8R8G8B8 | same bytes |
| `dxt5a_mono` | 64 | | | Y8 | decoded: the channel as luminance; twice the bits |
| `y8` | 21 | 1 | | Y8 | same bytes |
| `dxt3a_mono` | 18 | | | Y8 | decoded: 4-bit channel widened to 8 bits as luminance; twice the bits |
| `dxt5a_alpha` | 15 | | | A8 | decoded: the channel as alpha; twice the bits |
| `abgrfp16` | 8 | | | A8R8G8B8 | decoded: floats clamped to 0..1 and rounded to 8 bits |
| `a8y8` | 7 | | | A8Y8 | same bytes |
| `dxt5a` | 5 | | | A8 | decoded: as `dxt5a_alpha` |
| `dxt3` | 4 | | | DXT3 | same bytes |
| `dxt3a_alpha` | 4 | | | A8 | decoded: 4-bit alpha widened to 8 bits |
| `a8` | 1 | | | A8 | same bytes |
| `r5g6b5` | 1 | | | R5G6B5 | same bytes |

Every other Halo 3 format is `Error::Unsupported` naming the format (`target`): `v8u8`, `g8b8`, `q8w8v8u8`, `a2r10g10b10`, `a16b16g16r16`, `v16u16`, `dxt3a_1111`. None is in Guardian. `a4r4g4b4_font` (number 17, which Halo 2 gives to P8 bump) is retyped to A4R4G4B4; `r8` is decoded to Y8. Neither is in Guardian.

Halo 2 has no DXN or CTX1, so a normal map becomes A8R8G8B8 with x in red, y in green and the unit-length z in blue (`normal_texel`). The A8R8G8B8 channel convention of Halo 2's bump maps is not checked against a Halo 2 shader.

## The Halo 2 image

| Property | Rule | Code |
|---|---|---|
| Layout | Halo 2's own: `assets::texture_desc` for the size and level offsets; the DXT chain stops at one block (`stored_dxt_levels`); a cube's faces sit on the 128-byte face stride | `convert_image` |
| DXT | blocks as read, flags `0x203` (`0x1` when both sides are powers of two) | `convert_image` |
| Uncompressed, power-of-two size | each level swizzled with `gfx::swizzle`, flags `0x209` | `convert_image` |
| Uncompressed, other size | linear (`0x210`), rows padded to 64 bytes, **no mip chain**: the dropped levels are `ConvertedImage::dropped_mips` | `convert_image` |
| Mips | `mip_count` is the contiguous levels the reader gave, less one; the tail's smallest levels are never read, so a DXT chain can end earlier than Halo 2's | `convert_image` |
| LOD 0 | the layout rounded up to 128 bytes, one raw resource; LODs 1 and 2 absent | `convert_with` |
| Record | `IMAGE_CACHED` flag, "none" in the texture cache words, runtime ID the tag's own datum (as in `h1_assets::bitmaps::convert`, which says why) | `convert_with` |
| Header | type 2 for a cube bitmap, else 0; sequences and sprites copied; `usage` and `encoding` left 0 (Halo 3's usage values are a different enum) | `convert_with` |
| Refused by name | arrays (Halo 2 has no texture array), volumes, any format `target` lacks | `convert_image` |

## Store

`h3_assets::store::to_store` reads one `bitm` of a `MapSet`, converts it and puts it as `halo3\<path>.bitm` (path lower case) through a `Sink`. `MemorySink` is the sink the tests use. `put_converted` lays the tree out as an `h1store::Built`.

`h1store::Store` is not a `Sink` yet: it is Halo 1 only. The new code names no prefix but its own (`store::PREFIX`). To put Halo 3 tags in the real store, parameterise:

| Where | Hard-wired to |
|---|---|
| `crates/tools/h1store/src/key.rs` | `PREFIX`, `key`, `part`, `is_halo1`, `source_path` |
| `crates/tools/h1store/src/store.rs` | the `is_halo1` refusal in `put_built`; the `<store>/halo1/` and `tags/halo1/` folders (index, levels, `sources.txt`, `errors.txt`, `revision`, `converter`) |
| `crates/tools/h1store/src/bridge.rs` | the `is_halo1` check on references: a `halo3\` key, the tag's own included, is recorded as a Halo 2 template in `Built::templates` |
| `crates/tools/h1store/src/sources.rs` | `Source`, `SourceKind`, `LevelKind`: Halo 1 discs and Custom Edition maps |
| `crates/tools/h1-assets/src/store.rs` | `Ctx` holds an `H1Map` and a `Tag` |

## Evidence

| Claim | Label | Where |
|---|---|---|
| Tile offsets for 1 to 16 byte blocks | Test | `xenos::tests::known_offsets`, `offsets_do_not_collide` |
| Tile then untile is the identity; short surfaces are refused | Test | `tile_then_untile_round_trips`, `untile_refuses_a_short_surface` |
| Level pitch, height and tail rules | Test | `xenos::tests` (`mip_pitches_are_powers_of_two`, tall, wide and thin chains, `packed_from_thresholds`) |
| Datum, segment, hires and refusal rules | Test | `bitmap_tests::locate_*` |
| Every format's decode, endian swap, cube, array, volume | Test | `bitmap_tests.rs` |
| Halo 2 layout, swizzle, linear fallback, normals, refusals, store | Test | `h3-assets/src/tests.rs` |
| Every Guardian bitmap locates, untiles and decodes, except the empty and interleaved ones | S: seen on a contact sheet of 44 decoded images from a Python mirror of this reader; verify with `disc_every_guardian_bitmap_decodes` | `h3map` disc tier |
| Every Guardian bitmap converts, except the named refusals | S | `h3-assets` `disc_every_guardian_bitmap_converts` |

The maths is written from the layout and checked against Guardian's data. Blamite was read for names only; no code is copied.

## Not verified

- The layout of interleaved textures (52 Guardian images, 2D and cube): offsets through the interleaved resource's required segment, with or without the image's `low_offset` and tile alternation by texture index, all decoded as noise.
- Cube maps' smaller mip levels, and 2D mip tail levels from the fourth on: neither is read.
- The channel order of `abgrfp16`.
- Halo 2 renderers' use of a Halo 3 normal map as A8R8G8B8, and of luminance-only maps as Y8 where Halo 3 sampled a channel.
- Array textures: no Halo 2 format holds them.
- The 10 images with an empty resource row have no pixels in the file; the engine's built-in default bitmaps are the likely source.
