# Halo 1 Xbox bitmaps (`bitm`)

Status: Built. Every bitmap of the owner's disc decodes and converts byte-identically.
Code: `crates/games/h1-map/src/bitmap.rs` (`Bitmap::read`), `crates/games/h1-assets/src/bitmaps/` (`decode`, `convert`, `atlas`, `store`). Tests: `crates/games/h1-assets/tests/bitmaps/real_disc.rs`, `crates/games/h1-assets/src/bitmaps/tests.rs`.
Switch: none.

```text
cache file ──h1_map::bitmap::Bitmap::read──► header + sequences + images
                                              │ pixels: file offset in the map (Xbox) or bitmaps.map (CE)
                       decode (Halo 2's texture decoder) ◄─┤
                       convert_bitmap ──► Halo 2 bitm: same format numbers, same chain bytes
```

The cache file is in [map-format.md](map-format.md); Halo 2's bitmaps are in
[bitmaps.md](../../../platform/assets/bitmaps.md). Integers are little-endian,
offsets hexadecimal. Labels: **V** verified on the owner's disc (24 maps, 9,327
`bitm` tags, 14,815 images, by the `#[ignore]`d tests below), **CE-V** the same
on Custom Edition maps, **S** the reader relies on it but the disc can't confirm
the meaning, **Design** our choice. No pixels or tag names are in the repository.

## Where the pixels are

| Build | Where | Evidence |
|---|---|---|
| Xbox | `+0x18` is a file offset in the decompressed map, `+0x1c` the size. One run per map after the BSP regions and before the tag data, no overlaps. No `bitmaps.map`: shared bitmaps are stored once per map | V |
| Custom Edition, flag `0x100` ([`FLAG_EXTERNAL`](map-format.md#custom-edition)) | `+0x18` is a file offset in `bitmaps.map`; every `bitm` tag is itself a resource of it | CE-V |

`Bitmap::read`, `Bitmap::pixels` and `H1Map::image_pixels` read both builds the same way.

**Custom Edition chain.** A CE image with flag `0x100`, or uncompressed with
neither the swizzled nor the linear flag, stores every mip down to 1x1, tight:
each level at its own width (a DXT level below 4x4 is one block), each cube face's
whole chain after the previous one, no 64-byte row pad, no 128-byte face
alignment, no stop at the first one-block level. All 1467 images of `bitmaps.map`
have `pixel_size` equal to this chain. `h1_assets::bitmaps::decode::packed` tells
the layout; `ce_models_read_and_ce_bitmaps_are_tight_chains` checks it per map.
An image the converter derives from a packed one (reflection-mask, brightness,
change-colour and cut-out-bump DXT5 copies of `mask`, the HUD's linear A8R8G8B8)
is laid out the Halo 2 way and drops `FLAG_EXTERNAL`.

**Converting a CE chain.** Halo 2's texture decoder (`assets::texture_desc`)
refuses an uncompressed image that is neither swizzled nor linear, so a packed
image can't keep its bytes. Every converted bitmap goes through
`convert::halo2_layout` (in `convert_with`), which restates it:

| CE image | Halo 2 image |
|---|---|
| uncompressed, power-of-two sides | each level and face swizzled, flag `0x8` |
| uncompressed 2D, other sides | level 0 only, rows padded to 64 bytes, flag `0x10` |
| DXT | its blocks at Halo 2's offsets: chain to the first one-block level, cube faces 128-byte aligned |
| uncompressed cube or volume, other sides | refused by name |

`FLAG_EXTERNAL` goes in every case. This covers world shader and object
textures from `bitmaps.map` and the lightmap pages the atlas builds
(`atlas::compose` keeps the CE pages' tight rows, then `convert_with` swizzles
them): before it, Gephyrophobia's BSP drew none of its 17 materials, every one
refused as "a part's lightmap page does not decode". The lightmap bitmap is
the level's own tag, put by the import's level step, which puts it again on
every import ([asset-store-levels.md](../asset-store-levels.md), "The closure
test", `level_held`). Tests: `a_halo_pc_image_converts_to_a_layout_halo_2_decodes`,
`a_halo_pc_lightmap_page_composes_to_a_swizzled_halo_2_page` (`atlas::compose_with`).

## `bitm` header (`0x6c`)

| Offset | Type | Field | Evidence |
|---|---|---|---|
| `00` | u16 | Type: 2D, 3D, cube, sprites, interface | S |
| `02` | u16 | Format (the import's compression choice) | S |
| `04` | u16 | Usage: alpha blend, default, height, detail, light map, vector map | S |
| `06` | u16 | Flags | S |
| `08`, `0c`, `10` | f32 | Detail fade, sharpen, bump height | S |
| `14`, `16` | u16 | Sprite budget size, count | S |
| `18`, `1a` | u16 | Colour plate width, height | S |
| `1c`, `30` | data refs | Colour plate, processed pixels (empty in cache files) | S |
| `44`, `48` | f32 | Blur filter size, alpha bias | S |
| `4c` | u16 | Mipmap count requested | S |
| `4e`, `50` | u16 | Sprite usage, spacing | S |
| `54` | block | Sequences, `0x40` each | V |
| `60` | block | Images, `0x30` each | V |

Sequence (`0x40`): name (32 bytes) `00`, `i16` first image `20`, `i16` image
count `22`, sprites block `34` (`0x20` each). Sprite: `i16` image `00`, left,
right, top, bottom (f32) `08`, registration point (2 x f32) `18`. Strides V,
meanings S. These are Halo 2's layouts with 12-byte blocks.

## Image element (`0x30`)

| Offset | Type | Field | Evidence |
|---|---|---|---|
| `00` | FourCC | `bitm` | V |
| `04`, `06` | u16 | Width, height | V |
| `08` | u16 | Depth (volume slices; 1 otherwise) | V |
| `0a` | u16 | Type: 0 2D, 1 3D, 2 cube, 3 white | V for 0..2; 3 never seen |
| `0c` | u16 | Format, Halo 2's numbers: 0 A8, 1 Y8, 2 AY8, 3 A8Y8, 6 R5G6B5, 8 A1R5G5B5, 9 A4R4G4B4, 10 X8R8G8B8, 11 A8R8G8B8, 14 DXT1, 15 DXT3, 16 DXT5, 17 P8 bump | V by size |
| `0e` | u16 | Flags: 1 power of two, 2 compressed, 4 palettized, 8 swizzled, `0x10` linear. Seen: DXT `0x3`, P8 bump `0xd`, other swizzled `0x9`, linear `0x11`; `0x80` (unknown) on lightmaps and some others | V |
| `10`, `12` | i16 | Registration point | S |
| `14` | u16 | Mip levels below the base | V |
| `18`, `1c` | u32 | Pixel file offset, size | V |
| `20`..`2f` | | Tag ID, runtime pointer, padding | unused |

Halo 2 adds flag `0x200` on every image: the texture cache loads it and nothing
binds without it (E `0x0012ce81`). The converter sets it (`IMAGE_CACHED`,
`crates/games/h1-assets/src/bitmaps/convert.rs`).

## Layout of the pixels

**V, every image:** an image's pixel size is Halo 2's layout for the same
descriptor rounded up to 128 bytes (`assets::texture_desc` plus `gfx`). Together
with the byte-identical decodes below this pins:

- the base level then each mip, smallest last, in one chain;
- DXT chains stop at the first level that fits one 4x4 block, as Halo 2;
- cube maps: six faces (+X, -X, +Y, -Y, +Z, -Z), each a whole chain, 128-byte aligned;
- volumes: each level holds its slices in turn;
- linear images: one level, rows padded to 64 bytes;
- swizzled images: the Xbox swizzle (interleaved x and y bits, x lowest), as Halo 2.

Halo 1's chain bytes are what a Halo 2 LOD 0 holds for the same format, size and
flags, so conversion copies them. No image uses P8 (18), a float format, type 3
or a DXT volume.

**Census** (`every_bitmap_on_the_disc_decodes`, 14,815 images, no size mismatch):

| Format | Images | Storage |
|---|---:|---|
| DXT1 (2D 5363, cube 305) | 5,668 | block |
| DXT3, DXT5 (2D) | 2,816, 157 | block |
| R5G6B5 (2D 2263, cube 65) | 2,328 | swizzled |
| AY8 (2D 1269, 3D 24) | 1,293 | swizzled |
| X8R8G8B8 (2D 628, cube 155, 3D 96) | 879 | swizzled |
| A8Y8 (2D 616, 3D 23), A8R8G8B8 (2D 422, cube 24) | 1,085 | swizzled |
| P8 bump (2D) | 305 | swizzled, palettized |
| A1R5G5B5, Y8 (2D 55, cube 23), A8, A4R4G4B4 | 173, 78, 7, 26 | swizzled; A4R4G4B4 mostly linear |

476 images decode to one colour; the 264 of them with varying bytes are 4x4
rasteriser defaults.

**P8 bump** carries no palette: the Xbox engine binds its own, 256
`A8R8G8B8` normals in `default.xbe` at `0x233e80` (E `0x7fbc9`: `mov ecx,
100h; mov esi, 233E80h; rep movsd` into the D3D palette, set on stages 0 to 3;
the CPU texel fetch `0x124b08` reads the same table). It is a lattice of
normals, unlike Halo 2's spiral at its XBE's `0x468848`, so an index means a
different normal in each game. `h1_map::bump::BumpPalette::read` takes it off
the disc (`Disc::bump_palette`, after checking those instructions) and
`H1Map::with_bump_palette` gives it to a map. With it, a decode shows the
normals; without, the raw index as luminance.

### P8 bump on Halo PC

Halo PC's `bitmaps.map` holds one P8 bump image,
`levels\test\infinity\bitmaps\infinity_sign_bump` (256x256, linear, flags
`0x185`); its other bump maps are `X8R8G8B8` or `A8R8G8B8`. Its indices were
quantised against Halo 1's Xbox table, so a Halo PC map (`pc`) is opened with
the Halo 1 disc's palette (`h1_store_import::pc_bump_palette`). Without the
disc, or when the palette does not read, the map opens with the reason
(`H1Map::without_bump_palette`) and the image's conversion fails with it. A
community map (`ce`) gets no palette. `haloce.exe` is not at hand, so its own
table is not checked.

| Check on the sign's level 0 | Value |
|---|---|
| Commonest index | 255 (46,606 of 65,536): the table's flat entry with alpha 0, the sign's cut-out |
| Second | 124 (6,636): the table's flat normal `ff8080ff` |
| Texels whose normal faces out through the table | all |
| Mean squared difference of row neighbours' normals: Halo 1's table, rotated by one entry, reversed, Halo 2's | 0.019, 0.051, 0.132, 0.066 |

`halo_pcs_p8_bump_image_indexes_halo1s_xbox_palette` (`tests/bitmaps/real_disc.rs`,
`H1_ISO` and `H1_CE_DIR`) checks the first four rows.

**Lightmaps** (`every_bsp_lightmap_page_resolves`): 82 structure BSPs, each with its
own lightmap bitmap; 2,288 lightmaps, 89 with no page (`-1`). One BSP has two
lightmaps on one page and one page no lightmap names, so nothing may assume one
lightmap per page. Every page is R5G6B5 2D, swizzled, no mips, flags `0x89`.

## Decoding

```rust
use h1_assets::bitmaps::BitmapExt;
let bm = h1_map::bitmap::Bitmap::read(&map, tag)?;
let img = bm.decode(&map, index, mip)?;       // Rgba8Image
let levels = bm.decode_levels(&map, index)?;  // every face and level
let bytes = bm.pixels(&map, index)?;          // the stored chain
```

`decode` stacks a cube's six faces or a volume's slices top to bottom.
`decode::h2_image` restates an image as a `tags::Image`, and Halo 2's
`assets::texture_desc` and `assets::bitmap::decode_bytes` do the rest, with
Halo 2's descriptor checks. `h2 h1 bitmap <iso|map> [map] <tag> --out DIR [--mips] [--force]`
writes each image, cube face and volume slice as PNG.

## Conversion to Halo 2

`convert_bitmap(&map, tag)` returns `Converted { group: bitm, root, raw }` and per
image what was cut (`ConvertedImage`); `Converted::install(&mut set, name)` adds it to a
`TagSet`. `store::to_store` puts it in the tag store ([asset-store.md](../asset-store.md)).
Other entry points: `convert_bitmap_opaque` (alpha forced opaque), `bitmaps::mask`
(a model shader's reflection mask baked into the base map's alpha as DXT5,
at half, as Halo 2's lighting pass doubles that alpha),
`bitmaps::atlas::compose` (per-cluster lightmap pages).

| Halo 2 | From Halo 1 |
|---|---|
| Header `00`..`1a`, `2c`..`38` | Type, format, usage, flags, detail fade, sharpen, bump height, sprite budget, plate size, blur, alpha bias, mip count, sprite usage and spacing: the same fields |
| `1c`, `24` data refs, `3a` forced format | Empty, 0 |
| Sequences (`0x3c`), sprites (`0x20`) | Field for field |
| Image `04`..`14` | Width, height, depth (a byte in Halo 2; larger is refused), type, format, flags, registration, mip count |
| Image LOD 0 | A raw resource: the Halo 1 chain at the Halo 2 layout's size rounded to 128 (on the disc exactly the Halo 1 size) |
| LODs 1 and 2 | Absent |
| Image `4c` runtime ID | The tag's own datum, as retail Halo 2 |
| Image `09`, `16`, `17`, `18`, `60`..`6e` | 0 |
| A P8 bump image | `A8R8G8B8`, same size, mips and swizzle, palette flag cleared: each index becomes its entry of Halo 1's bump palette (`convert::expand_bump`) |

Nothing else is re-encoded. A P8 bump image can't keep its indices: Halo 2
samples P8 bump through its own palette, whose entry for an index is another
normal, so Blood Gulch's roofs and cliffs lit as grain. Each level of the
chain is four bytes a texel where it was one, and the swizzle orders texels
the same at any size, so the expansion is byte for byte through the chain. A
map opened without its disc's palette refuses a P8 bump image by name.

**Proof** (`beavercreek_bitmaps_convert_and_decode_identically`,
`a30_lightmaps_convert_and_decode_identically` in `tests/bitmaps/real_disc.rs`): 357
beavercreek tags (501 images) and a30's 59 lightmap pages, installed in one built
map and read back through `tags::DecodedTag`, are byte-identical to the Halo 1 decode
(a P8 bump image's through the palette).
`a_conversion_reads_back_through_halo_2s_decoders` does the same on invented data,
`a_p8_bump_image_becomes_its_normals_through_halo1s_palette` the expansion.

## Lightmaps for the structure writer

`h1_assets::bitmaps::lightmap_pages(&map, &structure_bsp)` returns the `sbsp`'s
lightmap bitmap (`sbsp+0x00`) and, per lightmap (the `sbsp+0x104` block), the page
it samples, `None` for `-1`. The editor's Halo 1 view reads pages this way
(`crates/tools/editor-core/src/halo1.rs`).

The structure writer does not copy those pages. A Halo 2 cluster samples one page
and a Halo 1 cluster's surfaces sample several, so `h1_convert::clusters` builds a
page per lit cluster from pieces of the Halo 1 pages (`bitmaps::atlas`), fills
every texel its lit triangles don't cover from the nearest covered one
(`atlas::covered`, `atlas::fill_uncovered`), and writes render info `{page, -1}`; unlit clusters keep `{-1, -1}`
([multiplayer.md](../multiplayer/multiplayer.md), "Lightmap";
[lighting.md](../../../formats/tags/lighting.md);
[structure-bsp.md](../../../formats/tags/structure-bsp.md)). Pages are R5G6B5, never
P8: the renderer binds a page only when named (E `0x0004d40a`) and the CPU light
query looks a palette up only for P8 (E `0x000d309a`).

## Tests

```sh
cargo xtask test -p h1-map -p h1-assets
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso cargo xtask test --disc -p h1-map -p h1-assets
```

The second runs the disc tests (`every_bitmap_on_the_disc_decodes`,
`every_bsp_lightmap_page_resolves`, `halo2_image_fields_survey`,
`real_disc_every_bitmap_reads`). Synthetic tests cover every format's texel,
swizzle addresses, DXT blocks, the chain rule, cube and volume order, refusals and a
read-back through Halo 2's decoders.

## What's left

| Item | State | Where |
|---|---|---|
| Header fields `00`..`50` and registration points | meaning S, copied unchanged | `h1_map::bitmap` |
| Flag `0x80` (set on lightmaps and others) | meaning unknown; Halo 2 ignores it, the conversion keeps it | `decode.rs` |
| P8 bump on a map without its disc | refused by name (a `.map` file opened alone has no palette; a Halo PC map without the Halo 1 disc says so); disc tests that open maps with `H1Map::from_reader` and convert bump maps need `Disc::read_map` | `convert.rs`, `h1_map::bump` |
| P8 bump in a community map | refused by name: only Halo PC's own maps are shown to index the Xbox table | `h1_store_import::NO_BUMP_PALETTE_CE` |
| Another Xbox build's palette | refused when the load at `0x7fbc9` differs; not seen | `h1_map::bump` |
| Type 3 "white" bitmaps | never seen on the disc; untested | `h1_map::bitmap` |
