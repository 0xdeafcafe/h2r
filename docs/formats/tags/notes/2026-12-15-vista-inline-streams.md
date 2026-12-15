# Vista inline streams, decorator and particle vertices, lightmap colour

Date: 2026-12-15. Commit: `5158c40cc5`. Files, read only: the three Halo 2
Vista maps of `disc/h2pc/`, the two Xbox maps of `disc/h2x/`, eight more
Xbox maps read out of `disc/halo2.iso` (the main menu, the shared map,
three campaign and three multiplayer maps), and `disc/default.xbe`.

Method: stand-alone Go probes (not kept). One scans each map's tag data for
`0x24`-byte geometry block infos whose raw pointer reaches a `blkh` block of
the stated size ending `blkf`, reads the resource table, the descriptors
(block or inline) and the streams, and names the tag that holds the info.
One reads the stream format table `0x0043f408` from the XBE's sections. One
inflates every Vista bitmap LOD with Go's `compress/zlib`. The pages these
results support are [vista-mcc-geometry.md](../vista-mcc-geometry.md) and
[vista-mcc-bitmaps.md](../vista-mcc-bitmaps.md).

## Blocks without a descriptor block

Every vertex resource that refused with "vertex resources have no
descriptor block" has `secondary` `0xffff`: its descriptor is the `0x20`
bytes of the section struct at its field.

| Owner | Struct | Inline streams | Vista blocks | Xbox blocks (`h2x`) | Xbox blocks (ISO maps) |
|---|---|---|---|---|---|
| `sbsp` decorator cache block (`sbsp +0x234`, then `+0x10`: `0x2c` elements, the info at `+0`) | `0x88` | decals `+0x18`, sprites `+0x58` | 134 with decals, 47 with sprites (25 both) | 84 with decals | 325 with decals, 648 with sprites |
| `PRTM` particle model (info at root `+0xa0`) | `0x20` | `+0` | 1 (main menu) | 0 | 15 |
| `DECR` decorator set (info at root `+0x38`) | `0x20` | `+0` | 0 | 10 | 14 |

Decorator blocks with no vertex data (empty, or placements only) need no
change. No block mixes
inline and block descriptors. Inline descriptor bytes 2 to `0x1f` are zero
everywhere.

## Xbox stream table rows

From `0x0043f408` (`0x15` bytes a type; formats as `object_streams::Attribute`):

| Type | Attributes (semantic: format) | Stride |
|---|---|---|
| `0x2f` | 14: 3 bytes | 3 |
| `0x34` | 0: f32×3, 3: f32×2, 9: f32×2, 14: `D3DCOLOR` | 32 |
| `0x35` | 0: f32×3, 3: s16×2 normalised, 14: `D3DCOLOR` | 20 |
| `0x36` | 0: f32×3, 17: f32×3, 18: f32×3, 3: f32×2, 14: `D3DCOLOR` | 48 |
| `0x37` | 0: f32×3, 17: 11:11:10, 18: 11:11:10, 3: s16×2 normalised, 14: `D3DCOLOR` | 28 |
| `0x3c` | 0: f32×3, 4, 6, 5: f32×3 each, 3: f32×2 | 56 |
| `0x3d` | 0: f32×3, 4, 6, 5: 11:11:10 each, 3: f32×2 | 32 |

Vista's `0x33`, `0x35` and `0x3b` have the strides and the byte layouts of
Xbox `0x34`, `0x36` and `0x3c`.

## Decorator streams

Each row compared with the same vertex in the block's own tag form (decal
vertices `+0x8`, `0x20` bytes: position, coordinate, 8 zero bytes, colour;
sprite vertices `+0x48`, `0x30` bytes).

| Stream | Rows | Result |
|---|---|---|
| Vista `0x33` / 32 | 8132 | position, coordinate and colour bytes equal the tag's; bytes `+20..+28` equal the coordinate on all 8132; coordinates in `[0, 1]` |
| Vista `0x35` / 48 | 3672 | the buffer equals the tag's sprite vertices byte for byte in 47 of 47 blocks; vectors in `[-0.27, 1]`, coordinates in `[0, 0.996]` |
| Xbox `0x35` / 20 | 2916 (`h2x`), 10524 (ISO) | position and colour bytes equal; the s16 coordinate is `floor(x × 32767)` on all |
| Xbox `0x37` / 28 | 188556 (ISO) | position and colour equal; the second vector is `floor` 11:11:10 of the tag's on all, the first on 175364; the coordinate `floor(x × 32767)` on all. Rounding to nearest matches 50244 first vectors and 78396 coordinates |

## Particle model

The main menu's one particle model is in both main menus, 172 vertices.

| Check | Rows |
|---|---|
| Vista `0x3b` position bytes equal Xbox `0x3d`'s | 172 |
| Vista coordinate bytes `+48..+56` equal Xbox `+24..+32` | 172 |
| Vista vectors `+12`, `+24`, `+36` against Xbox words `+12`, `+16`, `+20` unpacked | largest difference 0.0025 |
| Xbox words that `pack(unpack(w))` gives back | 450 of 516; the rest hold a field at -1024 or -512 |
| Xbox words equal to Vista vectors packed to nearest / rounded down | 40 / 190 of 516 |

## Lightmap colour

No lightmap is on both platforms. Bytes of the bucket colour streams:

| Map | Stream | Rows | Mean bytes 0, 1, 2 | Byte 0 > byte 2 / < | Fourth byte 0 |
|---|---|---|---|---|---|
| Xbox multiplayer 1 | Xbox `0x2f` / 3 | 12640 | 42.8, 40.9, 35.8 | 11064 / 90 | |
| Xbox multiplayer 2 | Xbox `0x2f` / 3 | 32965 | 49.5, 57.8, 56.6 | 2281 / 28983 | |
| five ISO maps with buckets | Xbox `0x2f` / 3 | 582664 | byte 0 ≥ byte 2 on every map | more `>` on every map | |
| Vista multiplayer 1 | Vista `0x2e` / 4 | 84 | 78.7, 67.9, 53.7 | 73 / 11 | 84 |
| Vista multiplayer 2 | Vista `0x2e` / 4 | 11539 | 71.8, 71.9, 68.1 | 5701 / 5032 | 11539 |

Each Vista map's own lightmap bitmap (A8R8G8B8,
bytes B, G, R, A) has mean B, G, R of 65.5, 83.9, 104.6 (multiplayer 1) and 63.4,
81.4, 96.4 (multiplayer 2): red over green over blue, as the bucket
colours' bytes 0, 1, 2. So byte 0 is red on Vista, as on the Xbox, where the
engine reads the three bytes as x, y, z of the colour (semantic 14). Bungie's
own colours carry a zero alpha (the decal colours above end in 0), so the
zero fourth byte does not tell a `D3DCOLOR` from a padded copy.

## Bitmap LODs

| Map | LODs | Inflate at the stated length (`+0x34`) |
|---|---|---|
| main menu | 1223 | 1223 |
| multiplayer 1 | 285 | 285 |
| multiplayer 2 | 351 | 351 |

Every LOD is LOD 0, one zlib stream (some LOD 0s are shared by several
images). The inferred schema pairs no length with LOD 0 (`bitm +0x44`:
lengths for `+0x20` and `+0x24` only), so `VistaMccSource` read LOD 0 up to the
next raw start of the map. Some tags hold words that point inside LOD 0
streams (for example `0x02000000` in shader tags, inside a main menu
image), which would cut a stream short. Which three images the earlier run
refused is not repeated here.
