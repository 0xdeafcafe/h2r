# Halo 3 bitmaps: pixels read from a map, converted to Halo 2 `bitm`

Status: Partly built (slice 3 of [import.md](import.md)). Plain 2D images and cube maps convert; interleaved textures, arrays and volumes are refused by name. Tests compile (`cargo check -p h3map --tests`, `-p h3-assets --tests`), not yet run.
Code: `crates/tools/h3map/src/{bitmap,xenos,texel}.rs` (reader), `crates/tools/h3-assets/src/{bitmaps,store}.rs` (converter, store entry). Tests: `h3map/src/{bitmap_tests,xenos}.rs`, `h3-assets/src/tests.rs`; disc tier `cargo xtask test --disc -p h3map -p h3-assets`.
Switch: none. Evidence and the per-format image counts: [notes/2026-12-05-bitmaps-evidence.md](notes/2026-12-05-bitmaps-evidence.md).

```mermaid
flowchart LR
    T["bitm tag"] --> D["hardware_textures datum"] --> Z["zone row"] --> S["play segment"]
    S --> P["pages: required + optional"] --> U["Xenos untile + word swap"]
    U --> L["Level: plain rows, little-endian"] --> C["h3-assets: Halo 2 layout"] --> H["Halo 2 bitm, halo3\\ key"]
```

## Where the pixels are

| Step | Rule | Code |
|---|---|---|
| Datum | image `i` takes `hardware_textures[i]` | `Bitmap::resource_datum` |
| Resource | the `zone` row the datum names; its parent must be this tag | `Bitmap::locate` |
| Segment | the row's segment index into `play`'s segments | `Segment::required`, `Segment::optional` |
| Plain image | whole chain at the required page and offset | `Image::levels` |
| High resolution (`high_size > 0`) | level 0 at the optional page; levels 1+ at the required | `Image::levels` |
| Cube map, array | base level only, one padded surface per face or slice | `Image::levels` |
| Empty row | no segment: `Error::NoData`, no pixels in the file | `Bitmap::locate` |
| Interleaved (`more_flags & 0x40`) | `Error::Unsupported("interleaved texture")` | `Bitmap::resource_datum` |

Each image has its own resource: `low_offset` is not added, `high_offset` is 0 on Guardian, and `low_size` is not trusted (some negative, many 0).

## Untiling

Each level is its own tiled surface (`xenos.rs`).

| Part | Rule |
|---|---|
| Tile | 32 x 32 blocks (one texel, or one 4 x 4 DXT block); `tiled_offset` mixes x and y bits into address bits 6 to 8 and 11 |
| Surface | pitch and height round up to whole tiles; footprint to 4096 bytes |
| Level pitch, height | below the base: power of two, then 32 blocks; the base: 32 only |
| Mip tail | where a side is 16 texels or fewer; first three levels share a tile (`16 >> i` along y for wide, x otherwise); `plan_levels` stops there, level four on is not read |
| Mip count 0 | one plain surface |
| Thin image with mips | base level is in the tail |
| Tiled or plain | `more_flags` bit 3 (`xbox360_tiled_texture`, `Image::is_tiled`); plain is `ceil(w/block) * ceil(h/block) * bytes` rows (all 126 in Guardian are 2D, no mips); a flagged image is tiled at any size down to 16 x 8 blocks |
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
| `a4r4g4b4_font` (17) | A4R4G4B4 | retyped (Halo 2 gives 17 to P8 bump); not in Guardian |
| `r8` | Y8 | decoded; not in Guardian |
| `v8u8` `g8b8` `q8w8v8u8` `a2r10g10b10` `a16b16g16r16` `v16u16` `dxt3a_1111` | none | `Error::Unsupported` naming the format (`target`); not in Guardian |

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
| Refused by name | arrays, volumes, formats `target` lacks | `convert_image` |

## Store

`h3_assets::store::to_store` converts one `bitm` of a `MapSet` and puts it as `halo3\<path>.bitm` (lower case) through a `Sink` (`MemorySink` in tests). `put_converted` builds with `Built::new_in(Game::Halo3, ..)`, so `Built::templates` is empty. The real sink is `h3_store_import::StoreSink` (`Store::put_built` on `Store::open_game(Game::Halo3, ..)`; [import.md](import.md), "Import CLI"); the `Source` is `SourceKind::Disc`, the map's stem, `LevelKind::Multiplayer`.

## Evidence

[notes/2026-12-05-bitmaps-evidence.md](notes/2026-12-05-bitmaps-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- Interleaved textures (52 Guardian images, 2D and cube): offsets through the required segment, with or without `low_offset` and tile alternation by index, decode as noise.
- Cube mips and 2D mip tail from level four: not read.
- Channel order of `abgrfp16`.
- Halo 2 renderers' use of a Halo 3 normal map as A8R8G8B8 and luminance-only maps as Y8.
- Array textures: no Halo 2 format holds them.
- The 10 images with an empty resource row: built-in engine defaults are the likely source.
