# Geometry vertex streams on Halo 2 Vista

Status: Partly built. Both directions convert every stream type the retail maps use except the lightmap buckets' byte stream (Xbox `0x2f`, Vista `0x2e`) and four-node positions, which are refused.
Code: `crates/formats/tags/src/pc_geometry.rs` (`to_pc`, `from_pc`, `pc_streams`, `PcVertexKind`). Tests: `crates/formats/tags/src/pc_geometry_tests.rs`.
Switch: none.

```mermaid
flowchart LR
  X["Xbox section<br/>(EncodedSection)"] -->|to_pc| P["Vista section"]
  P -->|"from_pc(packing)"| X
  P -->|pc_streams| S["kinds, strides, counts"]
```

Halo 2 Vista keeps the Xbox geometry block (`blkh`, section struct, `rsrc`
resources, `blkf`) and its resource table, and changes only the vertex
streams: every attribute is a float. `to_pc` and `from_pc` rewrite each
vertex-buffer resource and its descriptor's `{type, stride}` and carry every
other resource's bytes unchanged ([structure-bsp.md](structure-bsp.md) has
the block layout). A type whose counterpart is not settled is refused with
`Error::VertexType`, naming the platform, type and stride.

## Stream types

| Xbox type / stride | Vista type / stride | Vista layout | Conversion |
|---|---|---|---|
| `0x01` / 12 | `0x01` / 12 | f32×3 position | copied |
| `0x02` / 6 | `0x01` / 12 | f32×3 position in box units | `s / 32767`, clamped to -1 |
| `0x04` / 8 | `0x02` / 16 | f32×3, u8 node, 3 zero bytes | position as above, node copied |
| `0x06` / 12 | `0x04` / 20 | f32×3, u8×4 nodes, u8×4 weights, two used | nodes and byte weights copied into slots 0 and 1 |
| `0x08` / 12 | `0x06` / 20 | as `0x04`, three used | slots 0 to 2 |
| `0x0a` / 16 | not seen | | refused |
| `0x18` / 8 | `0x17` / 8 | f32×2 texture coordinate | copied |
| `0x19` / 4 | `0x17` / 8 | f32×2 in box units | `s / 32767` |
| `0x1b` / 12 | `0x19` / 36 | f32×3 normal, binormal, tangent | each 11:11:10 vector unpacked |
| `0x1f` / 4 | `0x1d` / 8 | f32×2 lightmap coordinate in `[0, 1]` | `s / 32767` |
| `0x30` / 4 | `0x2f` / 12 | f32×3 vector, length at most 1 | 11:11:10 unpacked |
| `0x2f` / 3 | `0x2e` / 4 | 3 bytes and a zero byte | refused: byte order not settled |
| `0x2e` / 4 (Halo 3 import's colour) | none | | refused |

Descriptor bytes 2 to `0x1f` are zero on both sides and stay so. A zeroed
descriptor with no data (lightmap buckets reserve one) is kept.

## Compression box

A render model keeps its compression on Vista. Where the section's flag is
set (`ModeSection +0x1a`, bit 0 positions, bit 1 texture coordinates), the
float values are in the same `[-1, 1]` box units the Xbox's s16 values
decode to, and the model's bounds expand them as on the Xbox
([map-format-records.md](../map/map-format-records.md#render-model-geometry-mode-sections-parts-vertices)).
So neither direction reads the bounds.

| Direction | Box units | World units (flag clear) |
|---|---|---|
| `to_pc` | s16 to `s / 32767` float | floats copied |
| `from_pc` (`Packing` from the flags) | float to s16 with `quantize` over `[-1, 1]`; a value outside by more than a step is refused | position `0x01` and texcoord `0x18` copied |

Skinned positions are always s16 on the Xbox, so `from_pc` refuses a skinned
Vista stream when the position flag is clear. Structure and lightmap
sections pass `Packing::NONE`.

## Rules and limits

- The block is validated as `LoadedBlock::parse` validates a loaded one
  (markers, resource area, counts) before anything is converted.
- Every vertex resource patches one field, and that field holds the
  descriptor block (element size `0x20`). A vertex resource without a
  descriptor, or a descriptor with data that is not whole vertices, is
  refused.
- `from_pc` refuses a vertex that the Xbox type cannot hold: nonzero pad
  bytes, or a node or weight in a slot past the type's count.
- The section is encoded again with `encode_section`: unchanged sizes keep
  every offset, changed ones lay the resources out again in table order.
- Round trips: Xbox to Vista to Xbox gives the same bytes; Vista to Xbox to
  Vista is within one s16 step (1/32767) and one 11:11:10 step (1/511 for
  the 10-bit field).

## Evidence

| Fact | Label |
|---|---|
| Model types `0x01`/12, `0x02`/16, `0x04`/20, `0x06`/20, `0x17`/8, `0x19`/36 on Vista, and one vertex count per section matching `ModeSection +4` | **V** `vista_render_model_sections_read_with_the_pc_kinds` (`H2_PC_MAPS`); found first by the probe in the [note](notes/2026-12-14-vista-vertex-streams.md) |
| Each Xbox model and structure type's Vista counterpart, by section classification and stream role | **V** the [note](notes/2026-12-14-vista-vertex-streams.md), "Types by role" |
| Vista box-unit floats: flag set gives values in `[-1, 1]` reaching both ends; flag clear gives world values | **V** note, "Compression box" |
| Node and weight slots (`0x02` node at `+12`; `0x04` at most two weights, `0x06` at most three; byte weights sum to 254 to 256) | **V** note, "Skinning" |
| Tangent frame order: normal, binormal (along dP/dv), tangent (along dP/du) on both sides | **V** note, "Tangent frame" |
| Xbox `0x30` is one 11:11:10 vector and Vista `0x2f` three floats, with the same length spread | **V** note, "Lightmap streams" |
| Vista `0x1d` in `[0, 1]`, as the Xbox `0x1f` s16 values | **V** note, "Lightmap streams" |
| Conversion and refusals on every type | **Test** `pc_geometry_tests.rs` |

## Not verified

- Whether Vista draws a section converted by `to_pc`: no converted map has
  been loaded.
- The Vista type for four-node positions (Xbox `0x0a`): no Vista map here
  holds one.
- The byte order between Xbox `0x2f` (3 bytes) and Vista `0x2e` (4 bytes,
  the last zero): the Xbox and Vista maps here share no lightmap.
- What the blocks with no vertex resources hold on Vista (some structure
  blocks, decorators, particle models).

## Related

- [structure-bsp.md](structure-bsp.md): the block, resource table and descriptors.
- [map-format-records.md](../map/map-format-records.md): the Xbox vertex types.
- [pc-container.md](../map/pc-container.md): reading a Vista map.
- [notes/2026-12-14-vista-vertex-streams.md](notes/2026-12-14-vista-vertex-streams.md): the probe and its results.
