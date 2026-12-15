# Vista vertex streams against the Xbox's

Date: 2026-12-14. Commit: `6b215e7d6b`. Maps: the three Halo 2 Vista maps of
`disc/h2pc/` and the two Xbox maps of `disc/h2x/`, read only.

Method: a stand-alone probe (not kept) scanned each map's tag data for
0x24-byte geometry block infos whose raw pointer reaches a `blkh` block with
a matching `blkf`, size and resource area, followed each resource table, and
read the vertex descriptors and streams. The model part is repeated by the
ignored test `vista_render_model_sections_read_with_the_vista_mcc_kinds`
(`H2_VISTA_MAPS=disc/h2pc`). The page these results support is
[vista-mcc-geometry.md](../vista-mcc-geometry.md).

## Block layout

Every block found on Vista (703) passes `LoadedBlock::parse`'s rules:
unloaded runtime state, `unknown_2` equal to the field, an `rsrc` marker
before each resource, four-aligned markers, block counts equal to size over
element size. Descriptor bytes 2 to `0x1f` are zero on both sides.

## Types by role

| Owner | Xbox streams | Vista streams |
|---|---|---|
| Model, classification 1 | `02/6 19/4 1b/12` (flags 3), `01/12 18/8 1b/12` (flags 0) | `01/12 17/8 19/36` (flags 1, 2 and 3) |
| Model, classification 2 | `04/8 19/4 1b/12` | `02/16 17/8 19/36` |
| Model, classification 3 | `06/12`, `08/12`, then `19/4 1b/12` | `04/20`, `06/20`, then `17/8 19/36` |
| Structure cluster | `01/12 18/8 1b/12 1f/4`, some with `30/4` | `01/12 17/8 19/36 1d/8`, some with `2f/12` |
| Lightmap bucket | `30/4` with `2f/3` or an empty slot | `2f/12` with `2e/4` or an empty slot |

All streams of a section agree on the vertex count on both sides. On Vista
`ModeSection +4` equals that count on all 89 local model sections.

## Compression box

Over every Vista model section with the flag set, positions and texture
coordinates lie in `[-1, 1]` and reach both ends per model (a whole model's
sections span its box). With bit 0 clear the positions are small world
values; with bit 1 clear the texture coordinates lie in `[0, 1]`. Vista
floats are not exactly `s / 32767` for any s16, so they come from the
source data, not from the Xbox values.

## Skinning

| Vista type | Rows | Nonzero weights per row | Weight byte sums |
|---|---|---|---|
| `0x02` / 16 | 16715 | (node byte at `+12`, bytes `+13..+16` zero) | |
| `0x04` / 20 | 3586 | 1 or 2 | 254, 255, 256 |
| `0x06` / 20 | 4901 | 1, 2 or 3 | 254, 255, 256 |

No row has a nonzero node byte in a slot whose weight is zero. On the Xbox,
`0x06` rows have at most two weights and `0x08` rows at most three, with the
same sums.

## Tangent frame

Mean dot product of each vector with the face normal, dP/du and dP/dv over
the structure triangles (lists) of each map, from positions and texture
coordinates:

| Side | Triangles | vector 0 · face | vector 1 · dP/dv | vector 2 · dP/du | others |
|---|---|---|---|---|---|
| Vista | 104450 | 0.976 to 0.996 | 0.979 to 0.997 | 0.978 to 0.998 | below 0.01 |
| Xbox | 64607 | 0.978 to 0.987 | 0.984 | 0.972 to 0.987 | below 0.01 |

Every Vista vector is unit length or, for vectors 1 and 2 together, zero, as
on the Xbox.

## Lightmap streams

| Stream | Length of the vector |
|---|---|
| Xbox `0x30` as one 11:11:10 vector | 0 to 1, most between 0.7 and 1 |
| Vista `0x2f` as f32×3 | 0 to 1, most between 0.7 and 1 |

Xbox `0x1f` s16 values over 32767 and Vista `0x1d` floats both lie in
`[0, 0.999]`. Xbox `0x2f` is 3 bytes of 0 to 245; Vista `0x2e` is 3 bytes of
0 to 201 and a fourth always zero. The maps share no lightmap; the byte
order is settled from each map's own lightmap in
[2026-12-15-vista-inline-streams.md](2026-12-15-vista-inline-streams.md#lightmap-colour).
