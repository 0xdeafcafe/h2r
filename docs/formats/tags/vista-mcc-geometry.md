# Geometry vertex streams on Halo 2 Vista

Status: Partly built. Both directions convert every stream type the owner's Vista maps and the Xbox disc use, and the water section's quads; four-node positions are refused; the decorator set's Vista type follows the numbering rule, not a Vista file.
Code: `crates/formats/tags/src/vista_mcc_geometry.rs` (`to_vista_mcc`, `from_vista_mcc`, `water_to_vista_mcc`, `water_from_vista_mcc`, `vista_mcc_streams`, `VistaMccVertexKind`, `INLINE_DESCRIPTOR`). Tests: `crates/formats/tags/src/vista_mcc_geometry_tests.rs`.
Switch: none.

```mermaid
flowchart LR
  X["Xbox section<br/>(EncodedSection)"] -->|to_vista_mcc| P["Vista section"]
  P -->|"from_vista_mcc(packing)"| X
  P -->|vista_mcc_streams| S["kinds, strides, counts"]
```

Halo 2 Vista keeps the Xbox geometry block (`blkh`, section struct, `rsrc`
resources, `blkf`) and its resource table, and changes the vertex streams
(every attribute is a float) and the water section's indices ([water
section](#water-section)). `to_vista_mcc` and `from_vista_mcc` rewrite each vertex-buffer
resource and its descriptor's `{type, stride}` and carry every other
resource's bytes unchanged ([structure-bsp.md](structure-bsp.md) has
the block layout). A type whose counterpart is not settled is refused with
`Error::VertexType`, naming the platform, type and stride.

## Where a stream's descriptor is

| Vertex resource `secondary` | Descriptor | Sections |
|---|---|---|
| a descriptor index | element `secondary` of the `0x20`-byte descriptor block at the resource's field; every such stream of a section patches one field and has one vertex count | model, structure, lightmap bucket |
| `0xffff` (`INLINE_DESCRIPTOR`) | the `0x20` bytes of the section struct at the resource's field; each stream counts its own vertices | decorator cache block (`0x88` struct: decals at `+0x18`, sprites at `+0x58`), particle model and decorator set (`0x20` struct, at `+0`) |

The decorator cache block keeps the same vertices in its own tag form beside
the buffers: decal vertices (`+0x8`, `0x20` bytes each) and sprite vertices
(`+0x48`, `0x30` bytes each). Both stay as they are.

## Stream types

The Xbox layouts are the engine's stream format table (`0x0043f408`,
[native-objects-programs.md](../../engine/native-render/objects/native-objects-programs.md)).
From `0x17` on, a Vista type is one below the Xbox type of the same role,
the float layout where the table has one (Vista `0x33`, `0x35` and `0x3b`
are the layouts of Xbox `0x34`, `0x36` and `0x3c`).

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
| `0x2f` / 3 | `0x2e` / 4 | lightmap bucket colour: the three bytes in the Xbox order, then 0 | bytes copied, zero added; `from_vista_mcc` refuses a nonzero fourth byte |
| `0x35` / 20 | `0x33` / 32 | decal: f32×3 position, f32×2 texture coordinate, the same coordinate again, 4 colour bytes | position and colour copied, coordinate `s / 32767` written twice; `from_vista_mcc` refuses a second coordinate that is not the first |
| `0x37` / 28 | `0x35` / 48 | sprite: f32×3 position, two f32×3 vectors, f32×2 texture coordinate, 4 colour bytes | vectors 11:11:10 unpacked, coordinate `s / 32767` |
| `0x3d` / 32 | `0x3b` / 56 | particle model: f32×3 position, f32×3 normal, tangent and binormal, f32×2 texture coordinate | vectors 11:11:10 unpacked, the rest copied |
| `0x33` / 32 (decorator set) | `0x31` / 56 (inferred: [decorator set](#decorator-set)) | f32×3 position, f32×3 normal, tangent and bitangent, f32×2 texture coordinate: the tag's own vertex (`DECR +0x20`, `0x38` bytes) | vectors 11:11:10 unpacked, the rest copied; `from_vista_mcc` refuses a vector outside `[-1, 1]` by more than 1/511 |
| `0x2e` / 4 (Halo 3 import's colour) | none | | refused |

Descriptor bytes 2 to `0x1f` are zero on both sides and stay so. A zeroed
descriptor with no data (lightmap buckets reserve one) is kept.

## Decorator set

The Xbox `DECR` block (`DECR +0x38`) holds one inline stream, type `0x33`
/ 32, whose rows are the tag's own vertices (`DECR +0x20`) with the three
vectors packed: position and coordinate bytes equal on every row, and
each word nearest the tag's normal, tangent and bitangent in that order
(the [note](notes/2026-12-15-xbox-to-vista-bump-and-decorator-sets.md)).
The Xbox table's float twin of `0x33` is `0x32` (`0x3c` and `0x3d` are
the particle model's pair, with the same attributes), so by the
numbering above Vista's type is `0x31`, with the layout of Vista `0x3b`
and of the tag's vertex.

| Fact | Source |
|---|---|
| Xbox `0x33`: 0 f32×3, 4, 6, 5 11:11:10, 3 f32×2, stride 32; `0x32` the same with f32×3 vectors, stride 56 | **E** `0x0043f408` |
| Xbox rows against the tag's vertices | **V**, 30 streams, 8,467 rows, in 12 of 20 Xbox maps read |
| Vista `DECR` blocks | none to read: the 9 `DECR` the three Vista maps name are shared-map slots |
| Vista `0x31` | inferred from Vista = Xbox float twin − 1, which holds for every pair the Vista maps show |

## Water section

A structure BSP's water definition (`sbsp +0x214`, `0xac` bytes, its
geometry block info at `+0x10`) holds a section of the structure layout
(`0x44` bytes) with no parts: u16 indices at `+0x20` and one stream at
`+0x38`. The Xbox draws the indices as a **quad list**
(`0x0001c8a0(8, ...)` at `0x0003c598`; `native_render::load::OceanGeometry`
reads them so); Vista has no quads and stores each as two triangles.

```
Xbox quad          Vista triangles
a ---- d           [a, b, d]  [d, b, c]
|      |           (the quad's winding, diagonal b-d)
b ---- c
```

| | Xbox | Vista |
|---|---|---|
| Indices a quad | 4: `a b c d` | 6: `a b d d b c` |
| Count at `+0x20` | 4 × quads | 6 × quads |
| Stream | `0x01` / 12 | `0x01` / 12 (copied) |

`water_to_vista_mcc` and `water_from_vista_mcc` convert the stream as `to_vista_mcc` and
`from_vista_mcc` (with `Packing::NONE`) and rewrite the index block; the encoder
writes the new count. `water_from_vista_mcc` refuses a count that is not whole
pairs and a pair that does not share the diagonal (`t[3] == t[2]`,
`t[4] == t[1]`). Both directions are exact inverses. `vista_mcc_tags::raws`
picks them for a geometry block info at `+0x10` of an `sbsp +0x214`
element. Measurements: the
[note](notes/2026-12-15-vista-water-quads.md).

## Compression box

A render model keeps its compression on Vista. Where the section's flag is
set (`ModeSection +0x1a`, bit 0 positions, bit 1 texture coordinates), the
float values are in the same `[-1, 1]` box units the Xbox's s16 values
decode to, and the model's bounds expand them as on the Xbox
([map-format-records.md](../map/map-format-records.md#render-model-geometry-mode-sections-parts-vertices)).
So neither direction reads the bounds.

| Direction | Box units | World units (flag clear) |
|---|---|---|
| `to_vista_mcc` | s16 to `s / 32767` float | floats copied |
| `from_vista_mcc` (`Packing` from the flags) | float to s16 with `quantize` over `[-1, 1]`; a value outside by more than a step is refused | position `0x01` and texcoord `0x18` copied |

Skinned positions are always s16 on the Xbox, so `from_vista_mcc` refuses a skinned
Vista stream when the position flag is clear. Structure, lightmap,
decorator and particle model sections pass `Packing::NONE`; their decal and
sprite coordinates are always s16 on the Xbox.

## Rules and limits

- The block is validated as `LoadedBlock::parse` validates a loaded one
  (markers, resource area, counts) before anything is converted.
- Every vertex resource with a descriptor index patches one field, and
  that field holds the descriptor block (element size `0x20`). A vertex
  resource without a descriptor, an inline descriptor that runs past the
  section struct, or data that is not whole vertices is refused.
- `from_vista_mcc` refuses a vertex that the Xbox type cannot hold: nonzero pad
  bytes, a node or weight in a slot past the type's count, a colour's
  fourth byte, a decal's second coordinate unlike its first, or a sprite
  or particle model vector component outside `[-1, 1]` by more than 1/511.
- The section is encoded again with `encode_section`: unchanged sizes keep
  every offset, changed ones lay the resources out again in table order.
- Round trips: Xbox to Vista to Xbox gives the same bytes, except an
  11:11:10 field at its lowest value (-1024 or -512), which comes back one
  higher: both read as -1. Vista to Xbox to Vista is within one s16 step
  (1/32767) and one 11:11:10 step (1/511 for the 10-bit field).
- A tree read from a cache file names one resource table node, and one
  raw, from every block info whose table (or block) has the same bytes:
  two sections of one stream shape share a table. `vista_mcc_tags::raws` reads
  every table and block before it writes any, gives an info whose new
  table or block differs from what the shared node or raw took a node or
  raw of its own, and then parses every info against its block as
  `LoadedBlock::parse` does; one that does not read back is refused,
  naming the tag, the node and the info's offset.
- `from_vista_mcc` rounds to the nearest step. Bungie's Xbox tool rounds down (see
  the [2026-12-15 note](notes/2026-12-15-vista-inline-streams.md)), so a
  converted buffer can differ from the retail one by a step.

## Evidence

| Fact | Label |
|---|---|
| Model types `0x01`/12, `0x02`/16, `0x04`/20, `0x06`/20, `0x17`/8, `0x19`/36 on Vista, and one vertex count per section matching `ModeSection +4` | **V** `vista_render_model_sections_read_with_the_vista_mcc_kinds` (`H2_VISTA_MAPS`); found first by the probe in the [note](notes/2026-12-14-vista-vertex-streams.md) |
| Each Xbox model and structure type's Vista counterpart, by section classification and stream role | **V** the [note](notes/2026-12-14-vista-vertex-streams.md), "Types by role" |
| Vista box-unit floats: flag set gives values in `[-1, 1]` reaching both ends; flag clear gives world values | **V** note, "Compression box" |
| Node and weight slots (`0x02` node at `+12`; `0x04` at most two weights, `0x06` at most three; byte weights sum to 254 to 256) | **V** note, "Skinning" |
| Tangent frame order: normal, binormal (along dP/dv), tangent (along dP/du) on both sides | **V** note, "Tangent frame" |
| Xbox `0x30` is one 11:11:10 vector and Vista `0x2f` three floats, with the same length spread | **V** note, "Lightmap streams" |
| Vista `0x1d` in `[0, 1]`, as the Xbox `0x1f` s16 values | **V** note, "Lightmap streams" |
| Inline descriptors: `secondary` `0xffff` on every decorator cache block and particle model stream, on both sides | **V** the [2026-12-15 note](notes/2026-12-15-vista-inline-streams.md), "Blocks without a descriptor block" |
| Xbox `0x33` rows against the `DECR` tag's own vertices | **V** the [Xbox to Vista note](notes/2026-12-15-xbox-to-vista-bump-and-decorator-sets.md), "Decorator sets" |
| Xbox `0x32` and `0x33` layouts | **E** the stream format table `0x0043f408` in `default.xbe` |
| Xbox `0x35`, `0x37`, `0x3d` layouts | **E** the stream format table `0x0043f408` in `default.xbe` |
| Vista `0x33` decal and `0x35` sprite rows against the tag's own vertices; Xbox `0x35` and `0x37` rows against theirs | **V** 2026-12-15 note, "Decorator streams" |
| Vista `0x3b` against Xbox `0x3d` on the main menu's particle model, row for row | **V** 2026-12-15 note, "Particle model" |
| Vista `0x2e` byte 0 is red, as Xbox `0x2f`'s | **V** (statistical) 2026-12-15 note, "Lightmap colour" |
| Xbox water indices are quads, Vista's the same quads as triangle pairs `a b d d b c` | **V** the [water note](notes/2026-12-15-vista-water-quads.md) |
| Xbox water drawn as a quad list | **E** `0x0003c598`, primitive 8 |
| Conversion and refusals on every type | **Test** `vista_mcc_geometry_tests.rs` |

## Not verified

- Whether Vista draws a section converted by `to_vista_mcc`, or the Xbox game one
  converted by `from_vista_mcc`: no converted map has been loaded.
- The water quads in a running game: the rule rests on one Vista and one
  Xbox water section of the same grid shape.
- The Vista type for four-node positions (Xbox `0x0a`): no Vista map here
  holds one.
- The decorator set's Vista type `0x31`: the three Vista maps here keep
  every `DECR` in the shared map, which is not here ([decorator
  set](#decorator-set)).
- The lightmap colour's channel order rests on the mean colour of each
  Vista map's lightmap against its bucket colours, not on a lightmap both
  platforms share; a wrong order swaps red and blue in instance lighting.

## Related

- [structure-bsp.md](structure-bsp.md): the block, resource table and descriptors.
- [map-format-records.md](../map/map-format-records.md): the Xbox vertex types.
- [vista-mcc-container.md](../map/vista-mcc-container.md): reading a Vista map.
- [notes/2026-12-14-vista-vertex-streams.md](notes/2026-12-14-vista-vertex-streams.md): the probe and its results.
- [notes/2026-12-15-vista-inline-streams.md](notes/2026-12-15-vista-inline-streams.md): inline descriptors, decorator, particle and lightmap colour streams.
- [notes/2026-12-15-xbox-to-vista-bump-and-decorator-sets.md](notes/2026-12-15-xbox-to-vista-bump-and-decorator-sets.md): the decorator set's Xbox stream against its tag.
- [notes/2026-12-15-vista-water-quads.md](notes/2026-12-15-vista-water-quads.md): structure parts and water indices on both sides.
