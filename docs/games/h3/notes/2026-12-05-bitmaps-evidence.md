# Bitmap evidence

Evidence and measurements for [bitmaps.md](../bitmaps.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3-map -p h3-assets` (the rows that name a `disc_*` test), or the script named in the row.

### Evidence

| Claim | Label | Where |
|---|---|---|
| Tile offsets for 1 to 16 byte blocks | Test | `xenos::tests::known_offsets`, `offsets_do_not_collide` |
| Tile then untile is the identity; short surfaces are refused | Test | `tile_then_untile_round_trips`, `untile_refuses_a_short_surface` |
| Level pitch, height and tail rules | Test | `xenos::tests` (`mip_pitches_are_powers_of_two`, tall, wide and thin chains, `packed_from_thresholds`) |
| Datum, segment, hires and refusal rules | Test | `bitmap_tests::locate_*` |
| Every format's decode, endian swap, cube, array, volume | Test | `bitmap_tests.rs` |
| Halo 2 layout, swizzle, linear fallback, normals, refusals, store | Test | `h3-assets/src/tests.rs` |
| Every Guardian bitmap locates, untiles and decodes, except the empty and interleaved ones | S: seen on a contact sheet of 44 decoded images from a Python mirror of this reader; verify with `disc_every_guardian_bitmap_decodes` | `h3-map` disc tier |
| Every Guardian bitmap converts, except the named refusals | S | `h3-assets` `disc_every_guardian_bitmap_converts` |

The maths is written from the layout and checked against Guardian's data. Blamite was read for names only; no code is copied.

### Image counts by format

Counts are images, from a decode of every bitmap of Guardian (script mirror of the reader). Type 0 is 2D, 2 a cube map, 3 an array. 52 more images are interleaved (counted apart below) and 10 have an empty resource row.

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
