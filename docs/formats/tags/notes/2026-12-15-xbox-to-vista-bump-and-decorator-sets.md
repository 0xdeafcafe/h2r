# Xbox to Vista: P8 bump pictures and decorator set vertices

Date: 2026-12-15. Commit: `8e99eab009`. Files, read only: the three Halo 2
Vista maps of `disc/h2pc/`, the two Xbox maps of `disc/h2x/`, 18 more Xbox
maps read out of `disc/halo2.iso` (the main menu, both shared maps, three
campaign and twelve multiplayer maps) with the shared maps for raw
pointers, and `disc/default.xbe`.

Method: stand-alone Go probes (not kept). One reads the XBE's sections for
the stream format table `0x0043f408` and the scene palette `0x00468848`
(`tags::lighting::scene_palette`).

One reads each map's tag index and
names, follows each `DECR`'s geometry block info (`+0x38`) to its `blkh`
block, and compares the inline stream with the tag's vertices (`+0x20`,
`0x38` bytes). One pairs every Xbox `bitm` holding a P8 bump image with a
Vista map's own `bitm` of the same name, inflates the Vista LOD 0, and
compares level 0 with the Xbox indices unswizzled and looked up in the
scene palette. These results support
[vista-mcc-bitmaps.md](../vista-mcc-bitmaps.md#p8-bump-on-vista) and
[vista-mcc-geometry.md](../vista-mcc-geometry.md#decorator-set).

## Scene palette

| Check | Result |
|---|---|
| Entries | 256 `A8R8G8B8` words |
| Alpha values | two: 255 and 0 |

## P8 bump pictures

Read on the two `h2x` maps, the ISO main menu and the twelve ISO
multiplayer maps.

| Count | Value |
|---|---|
| Xbox `bitm` names holding a P8 or P8 bump image | 332 |
| Of those, with a Vista map's own `bitm` of the name | 54, one P8 bump image each |
| Vista format of those 54 | X8R8G8B8 47, A8R8G8B8 4, DXT1 3 |
| Same size | 53 of 54; the same mip count 50 (the DXT1 ones keep fewer levels, the other-size one one more) |

Level 0, Xbox indices through the scene palette against Vista's texels
(the 50 same-size 32-bit images):

| Vista format | Images | Texels | Every palette alpha 255 | Vista alpha equals the palette's | Nearest palette entry to the Vista texel is the Xbox index's | Mean byte difference |
|---|---|---|---|---|---|---|
| X8R8G8B8 | 46 | 4,556,800 | 46 of 46 images | 100% (all 255) | 98.1% | 0.12 to 9.3 per image |
| A8R8G8B8 | 4 | 70,656 | 0 of 4 images | 97.3% | 81.2% | 1.5 to 7.8 per image |

Byte-equal RGB is rare (the Vista bytes are not palette entries), and the
nearest-entry share is high: Vista holds the unquantised normals and the
Xbox indices are their nearest palette entries. The format follows the
palette alpha: X8R8G8B8 exactly when no texel takes a clear entry.

## P8 pictures

Each Xbox multiplayer map read holds one `bitm` of P8 images (usage
alpha blend, 28 to 113 images). No Vista map here holds a `bitm` of one
of those names, so what Vista makes of them is not shown.

## Decorator sets

| Count | Value |
|---|---|
| Xbox `DECR` blocks with a vertex stream | 30 streams in 12 of the 20 Xbox maps (10 in `h2x`, 20 in the ISO maps) |
| Their type / stride | `0x33` / 32 on all 30; one inline stream per block, at field 0 |
| Rows | 8,467 (2,757 `h2x`, 5,710 ISO) |
| Streams whose row count equals the tag's vertex count | 30 of 30 |
| Position bytes `+0..+12` equal the tag vertex's | 8,467 |
| Coordinate bytes `+24..+32` equal the tag vertex's `+0x30` | 8,467 |
| Words `+12`, `+16`, `+20` nearest the tag's normal, tangent, bitangent, in that order | 8,467 |
| Largest difference, word unpacked against the tag's float | 0.0029 |
| Words equal to the tag's vector packed to nearest | 3,367 of 25,401 |
| Words equal to it packed rounding down | 10,562 of 25,401 |
| Vista `DECR` tags | 9 named by the two Vista multiplayer maps, every one a shared-map slot (address 0); the main menu names none |

Stream format table rows (`0x15` bytes a type):

| Type | Attributes (semantic: format) | Stride |
|---|---|---|
| `0x32` | 0: f32×3, 4, 6, 5: f32×3 each, 3: f32×2 | 56 |
| `0x33` | 0: f32×3, 4, 6, 5: 11:11:10 each, 3: f32×2 | 32 |

Neither rounding rule gives Bungie's packed words; the converted Vista
floats come from the Xbox words, within one 11:11:10 step of the tag's.
