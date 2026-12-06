# Water streams evidence

Evidence for [geometry.md](../geometry.md), "Water streams": what vertex declarations 26 and 27 hold. Nothing here states what the code does; the design page does.

## 2026-12-06, commit 95800240be

Method: reads of `riverworld.map` and `default.xex` on the owner's `halo3.iso`, by scratch Python scripts: a mirror of the `h3-map` tag and resource reader (lighting tag meshes, their resource buffers), a minimal port of `xenos-ucode`'s control-flow and `vfetch` decoding, and a scan of `default.xex`'s `.data` as Ghidra project `h3` (`disc/ghidra/h3`) reads it from `0x82720000`. Only retail data: no community Halo 3 source. Reproduce: `cargo xtask test --disc -p h3-convert disc_riverworld` for the rows that name it; the rest by the reads named in the row.

### Where the streams are

| Claim | Label | Where |
|---|---|---|
| Riverworld BSP 0's lighting geometry has 394 vertex buffers: declarations 1 (23), 2 (75), 4 (207), 6 (59), 9 (8), 26 (11, stride 12), 27 (11, stride 36) | **V** (script) | `riverworld_faux_lightmap`'s `lightmap_bsp_s` resource |
| Declarations 26 and 27 sit in slots 6 and 7 of eleven meshes, each one cluster's mesh (`vertex_type` 0 world, `prt_vertex_type` 0), each with one water part: `riverworld_water_rough` (`rmw `), part type 3, `part_flags` `0x8` (`is_water_surface`), and a `water_indices_start` of one element, 0 | **V** (script) | meshes 78, 79, 81, 82, 90, 92, 94, 95, 97, 98, 100 |
| Declaration 9 (ambient PRT) sits in slot 3 of eight instanced-geometry meshes (military equipment shaders, `prt_vertex_type` 1, `mesh_flags` `0x8`) | **V** (script) | meshes 14 to 16 and 18 to 22 |

### The encoding

| Claim | Label | Where |
|---|---|---|
| Declaration 26 has one element per water-part triangle: its count is the water part's index count / 3 on all eleven meshes (183 for 549 on mesh 78) | **V** (script) | the meshes above |
| Each element is three big-endian words; a word's high `u16` is a vertex index into the mesh's world vertices, its low `u16` an index into the declaration 27 stream. The high halves, in order, equal the water part's index list exactly on all eleven meshes | **V** (script) | the same |
| A vertex maps to one water vertex on every mesh; several vertices share one (171 vertices, 126 water vertices on mesh 78); the low halves name every element of the declaration 27 stream, whose count is the water part's `budget_vertex_count` | **V** (script) | the same |
| Declaration 27 is nine `f32` a water vertex: the first is 3.178 on every one; the third and sixth are 0 or tiny | **V** (values), **S** what they mean | the same |
| The index buffer `index_buffer_tessellation_index` names holds `0xcdcd` in every index, six a water triangle: filled at run time | **V** (script) | the same |
| The water vertex type's declaration (entry 18 of a table of `0x300`-byte `D3DVERTEXELEMENT9` arrays at `0x827316f8`, one a vertex type in `vertex_type` order: entry 0 is the world vertex, 1 rigid, 2 skinned): stream 0 the world vertex; stream 4 `TEXCOORD1` `0x2c2059` (16_16 unsigned normalised); stream 2 `COLOR0..2` at 0, 4, 8, `0x2c2259`; stream 3 `POSITION1..3` at 0, 12, 24, `0x2a23b9` | **V** | `default.xex` `.data` at `0x82734cf8` |
| `0x2c2259` is format 25 (`16_16`) with bit `0x200` set, which also marks `BLENDINDICES`' `0x1a2286` beside the normalised `0x1a2086`: an integer `USHORT2`. `0x2a23b9` is format 57, `32_32_32_float` | **V** for the format numbers, **S** for `0x200` meaning integer | the type words |
| `rmw ` `riverworld_water_rough`'s definition `shaders\\water` names glvs `shaders\\water_shared_vertex_shaders`; for vertex type 18 (water) it has `static_per_pixel`, `static_per_vertex` and `water_tessellation` | **V** (script) | rmdf `+0x44`, glvs `+0x0` |
| `water_tessellation` fetches `COLOR0`, `COLOR1`, `COLOR2` (fetch slots 22 to 24, one component each), then `POSITION0` three times (slots 25 to 27) indexed by those components | **V** | the container's usage table (`0x0010a016`, `0x0001a017`, `0x0032a018`, `0x19` to `0x1b`) and the `vfetch` sources |
| `static_per_pixel` fetches each `COLORn` into two components; from the first (the vertex index) `POSITION0`, `TEXCOORD0`, `TANGENT0`, `BINORMAL0`, `TEXCOORD1`; from the second (the water vertex index) `POSITION1` and `POSITION3` | **V** | usage table entries `0x10a01d` to `0x230034`, `vfetch` sources |
| The `vfetch` instructions' constant, format, stride and offset fields are unset (constant 95, all else 0) in the tag's microcode: they are bound at draw time | **V** | the decoded words |

### Not verified

- What declaration 27's nine floats mean, and what `water_tessellation` exports.
- That the high half is the `x` of the `USHORT2` fetch (the shader's use of `x` as the vertex index agrees, and so does the data).
