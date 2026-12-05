# Halo 1's shaders, native

Status: slices 1 (foundation), 2 (layouts and store) and 7 (`spla`) are built; every other group draws the placeholder. "Slices" is the build order; "What's left" lists the open gaps.
Code: `crates/rewrites/native-render/src/h1/` (the family), `crates/formats/h1-contract/src/shaders/` (tag layouts), `crates/tools/h1convert/src/h1_shaders.rs` (store entry). Tests: `crates/rewrites/native-render/tests/h1_*.rs`, `crates/formats/h1-contract/src/shaders/tests.rs`.
Switch: none.

```text
 halo1.iso / CE map                    tag store                         native renderer
 senv soso schi scex sotr  ─ import ─► halo1\<path>.<h1 group>  ─ build ─► material names an H1 group
 swat sgla smet spla         as-is     (Halo 1's bytes, refs keyed)        │
                                                                           ▼
                             tags::material::drawn_shader ── H1 group ──► h1::look ─► hand-written
                                             │                                        Rust + WGSL
                                             └──── shad / prtm / prt3 ──► translated NV2A (unchanged)
```

Halo 1 content draws with Halo 1's own shader maths: nine tag groups, one
material family, written by hand in Rust and WGSL from the Xbox
executable's draw code. Everything else keeps Halo 2's translated programs
([native-world-materials.md](world/native-world-materials.md)). No Halo 1
code is lifted, recompiled or shipped. A Halo 1 shader tag reaches the
renderer as Halo 1 wrote it; no Halo 2 `shad` stands in for it.

## The nine groups

| Group | Halo 1 name | Xbox type (`+0x24`) | Root | Draws in |
|---|---|---|---|---|
| `senv` | environment | 3 | `0x344` | opaque, lit by lightmap |
| `soso` | model | 4 | `0x1b8` | opaque (objects), vertex lit |
| `sotr` | transparent generic | 5 | `0x6c` | transparents |
| `schi` | transparent chicago | 6 | `0x6c` | transparents |
| `scex` | transparent chicago extended | none (no Xbox tag or draw code) | `0x78` | transparents |
| `swat` | transparent water | 7 | `0x140` | transparents |
| `sgla` | transparent glass | 8 | `0x1e0` | transparents |
| `smet` | transparent meter | 9 | `0x104` | transparents |
| `spla` | transparent plasma | 10 | `0x14c` | transparents (objects) |

- **V** the type column and the absence of `scex`: `h1-contract/tests/disc.rs`
  reads the `u16` at `+0x24` of every shader tag of every disc map and
  Custom Edition map. **E** `0x66974` switches on that word, cases 1 to 10
  (7 is water); there is no chicago extended path.
- `scex` is a PC group, from Custom Edition maps only, with PC type
  numbering (7 is `scex`, water and later one higher). The family
  dispatches on the tag group and never reads `+0x24`.

Layouts, one module of `h1_contract::shaders` per group (**V** `disc.rs`,
502 `schi` among them; the layout is the same on both origins past the type
word):

| Group | Blocks (offset, bytes per element) | Bitmap, lens and shader references |
|---|---|---|
| `senv` | none | lens `+0x30`; base `+0x88`, primary detail `+0xb8`, secondary `+0xcc`, micro `+0xfc`, bump `+0x128`, `+0x254`, cube `+0x324` |
| `soso` | none | base `+0xa4`, multipurpose `+0xbc`, detail `+0xdc`, cube `+0x164` |
| `sotr` | extra layers `+0x48` (16), maps `+0x54` (`0x64`), stages `+0x60` (`0x70`) | lens `+0x38`; a layer names a shader; a map's bitmap `+0x1c` |
| `schi` | extra layers `+0x48`, maps `+0x54` (`0xdc`) | lens `+0x38`; a map's bitmap `+0x6c` |
| `scex` | as `schi`, and two-stage maps `+0x60` (`0xdc`) | as `schi` |
| `swat` | ripples `+0x124` (`0x4c`) | base `+0x4c`, reflection `+0x9c`, ripple `+0xc8` |
| `sgla` | none | `+0x64`, `+0xac`, `+0xc0`, `+0x158`, `+0x16c`, `+0x1a0`, `+0x1b4` |
| `smet` | none | map `+0x4c` |
| `spla` | none | `+0xd4`, `+0x11c` |

A block's elements follow the root in field order: the first map's bitmap
reference is at `0xd8` (`schi`) or `0x88` (`sotr`), 16 bytes later with an
extra layer. Read a map's bitmap through the block, never by a fixed offset.

## Where the family plugs in

```text
 mesh part ─► material ─► shader tag
                             │ tags::material::ShaderLibrary::drawn
              ┌──────────────┴───────────────┐
  Drawn::Translated(DrawnShader)       Drawn::Halo1 { group, tag }
              │                               │ h1_contract::shaders::<Group>::read
        look::implementation_look             │ h1::look::look(group, tag, origin) -> H1Look
        program::compile (NV2A -> WGSL)       │ h1::pipeline::build(H1Look.key), PipelineCache
              └──────────────┬───────────────┘
                 one batch list per slot, one sort, one frame graph
```

| Piece | Where | What it is |
|---|---|---|
| Group switch | `crates/formats/tags/src/material.rs`, `ShaderLibrary::drawn` | `Drawn::Halo1 { group: H1Group, tag }` for a tag of the nine groups, else `Drawn::Translated` from `drawn_shader`, which refuses a Halo 1 group. The only place a group is tested |
| Layouts | `crates/formats/h1-contract/src/shaders/` | one typed reader per group over Halo 1's bytes; no GPU, no workspace dependency; the converter, renderer and Studio share it |
| Look | `h1/look.rs`, `blend.rs`, `pipeline.rs`, `world.rs` | `H1Look`: `Family` (`Plasma` for `spla`, `Placeholder` for every other group), `PassState` (blend, cull, alpha test, depth write, bias), slot, sort class, bitmaps by role, uniform block. `H1Look::transparent_entry` is its transparent-list entry. `world::H1World` binds a level's looks to the world's batches |
| Reference maths | `h1/reference/<family>.rs` | each family's pixel maths over `[f32; 4]`; tests and WGSL are checked against it |
| WGSL | `h1/<family>.wgsl`, `common.wgsl`, `view.wgsl` | a fragment and vertex pair per family; `common.wgsl` holds fog, the detail functions, the fade and the vertex unpack; `view.wgsl` the view block (group 0) and the game's view epilogue |
| World glue | `crates/extensions/game-render/src/native_world_glue.rs`, `material_programs` | builds an `H1Look` (`Programs.h1_looks`) where it would build a `MaterialProgram`; accepts a material's cluster parts with positions, UVs and a ready lightmap page; hands them to `ProgramSet::install_h1`. A placement of the material and a part that does not fit stay on the guest, refused by name |
| World pass | `native-render/src/program.rs` (`install_h1`, `h1_batch`, `h1_pipelines`), `gpu.rs` (`record_spans`) | an H1 batch takes `H1World::batch`: the look's pipeline, the view block at group 0 (the translated views' constants `c[0..3]`, `c[10]`, `c[11]`, viewport, W-buffer clip, `c[12]`, `c[16]`), the batch group (uniform, base map, lightmap page, sampler) at group 1. The fragment stage stores the W-buffer depth as `xps_w_depth`, so H1 and H2 parts depth-test each other. The packet path refuses an H1 batch (`halo 1 parts draw on the direct pass`); a multiview pass makes no H1 pipeline (logged once) |
| Objects | `native-render/src/object_program.rs` (`h1_look`), `h1/object.rs`, `h1/objects.rs`, `h1/plasma.rs`; `game-render` `native_objects_glue.rs`, `native_objects_glue/frame.rs` (`H1Draws`) | the object path asks the same switch per model material; a Halo 1 group gives an `H1Look` with `Origin::Object` and its transparent-list entry (`spla` from `ShaderLibrary::h1_bytes`). `h1::object` binds a part: the section's streams as `ObjectVertex`es (`object_streams::declaration`), its buffers, its sort key (`sort_item`) |
| Studio | `crates/apps/studio/src/api/h1_shaders.rs`, `crates/tools/scenario-edit/src/native_view/h1_look.rs` | `shader.preview` answers a tag of the nine groups with its look and no picture; `view.stats` has `halo1` (tags and look per group); `check.run {what: "shaders"}` (`shaders.check`) warns once per group on the placeholder |

The translated path has no family enum: a Halo 2 material is its template's
layers, each a translated pass. The H1 look is a second kind of material at
the point a batch gets its pipeline. It reuses `PassState`, the batch and
lightmap binding of `ProgramSet`, the frame uniforms and the slot order; it
does not use `PassLook`, `Stage` or the PSDEF translator, except `sotr`.

### Objects in the frame

A world object's part of a Halo 1 material draws through its look in a stage
of its own (`h1::objects::ObjectStage`), beside Halo 2's object passes
([native-objects.md](objects/native-objects.md)). The guest's draw records
(`RecordedDraw`) are not used.

```text
 map load   mode ─► h1_look per material ─► h1_parts: ObjectVertex + triangles ─► H1Objects (per model)
 frame      record walk ─► H1 part? ──no──► items (layers 3, 15, ...)  Halo 2, unchanged
                              │yes (no shader read)
                              ▼
            first_person_items::Native ─► H1Draws ─┬─ opaque ──► ObjectStage, slot Opaque, after layer 3
                                                   └─ transparent ─► SortedH1 in layer 15's list
                                                         ─► the layer cut where it falls ─► ObjectStage
```

| Step | Where | What |
|---|---|---|
| Load | `native_objects_glue.rs` `load_model_tinted`, `h1_parts`, `upload_h1` | a material with a Halo 1 look builds no translated material; its parts upload to the map's `H1Objects` (a plasma's two noise volumes, the placeholder's base map). A part that does not upload is named in the log; a model with nothing else to draw is refused |
| Walk | `engine` `first_person_items::record_loop` | a part with `ModelPart::native` leaves the walk before any shader read and returns as `Native` (record, part, centre, bias, `depth`) |
| Opaque | `native_objects_glue/frame.rs` | the view's opaque H1 draws are one `ObjectStage` after layer 3's `ObjectsPass` in slot `Opaque`; they write the W-buffer depth Halo 2 parts test |
| Transparent | `native_layers_glue/frame.rs` `push_transparents`, `pieces` | each draw is a `SortedH1` keyed as a Halo 2 object entry (class 2, the record's depth, its centre) in the one list; layer 15's stage is cut where an H1 entry falls |
| Draw | `h1::objects::H1Objects::encode` | one render pass on the bound colour and depth: view block at group 0, material at 1, palette (and a plasma's constants) at 2 |

**No Halo 1 tag reaches a `shad` read.** A native part is marked by tag group
(`native_objects_glue::is_halo1`, `ShaderLibrary::drawn`), for world objects
and the first person alike. The readers it avoids: the item walk's
`Lod::read`, sorted-class flags `+0x16` and bit-21 check (the part leaves
the walk first), `setup::functions` (reads `DisplaySection::parts`, which a
native part never enters), and `light_gather::items` (no frame runs it).
Test: `a_native_familys_part_is_handed_over_without_reading_its_shader`.

### Pass table

Halo 1 draws an environment surface in many additive and multiplicative
passes; the family folds them into one `senv` fragment program, because
every blend between them is a fixed multiply or add. A missing term skips
its code by a pipeline key bit.

| Pass | Ours | Slot |
|---|---|---|
| lightmap `L`, diffuse textures `A`, specular `S`, reflection `R` | `colour = A * (L + D) + S + R` | `Opaque` |
| dynamic diffuse `D` | Halo 2's light layers 12, 13; `light_look.rs` takes the look's albedo, normal, specular mask | `AfterOpaque` |
| shadows | Halo 2's layers 10, 11, 14 through `shadow_look.rs`; the look gives depth and alpha test | shadow stages |
| decals, fog | Halo 2's | unchanged |
| model (`soso`, `senv` on a model) | one pass | `Opaque` |
| transparents | one fragment per group; `sgla` keeps its passes as draws of one batch | `Transparents`; `AfterLights` for a shader flagged to draw before water |

**E** the pass order: the per-pass debug switches in the console table
(`0x21f870` on) and the environment routines `0x75640` to `0x78a70` behind
the API stubs `0x627b0` to `0x62980`.

### Sorting and transparency

| Question | Answer |
|---|---|
| Which list | the transparent list: `render_bridge::native_scene_lists::transparents`, GPU sort `transparent_sort.rs`, keys `(class, depth, tie)` ([native-transparents.md](world/native-transparents.md)). An object part sorts in layer 15's list with the structure's and Halo 2's object entries |
| Who is transparent | every look of `schi`, `scex`, `sotr`, `swat`, `sgla`, `smet`, `spla`; `soso` and `senv` are opaque with an alpha test |
| Sort class | Halo 2's, so H1 and H2 transparents interleave by depth. A Halo 1 shader has no sort layer, so `SortClass::guest_class` (`h1/object.rs`) gives the normal layer's class, 2, for world and object parts (**S**). An object part's key is `h1::object::sort_item` of `Native::depth` (centre along the view's forward, negated, less the record's depth bias), tie 0 |
| Blend | Halo 1's eight framebuffer blends (alpha blend, multiply, double multiply, add, subtract, component min, component max, alpha-multiply add) as `wgpu::BlendState` in `h1::blend::state` |
| Fade | Halo 1's framebuffer fade (none, when perpendicular, when parallel) times the fade source, applied to alpha, towards white, towards grey or to colour as each blend needs |
| Depth, culling | read, never written; a decal flag adds the depth bias; cull off |
| Mirrors | `sgla` and `senv` mirror types follow Settings > Video > Reflections (`graphics.reflections`): Planar and Full draw the ocean's planar target ([native-water-fog.md](world/native-water-fog.md)); Retail draws their flat cube-map type |

### Lightmaps, model lighting, fog, vertices

**Lightmaps.** `L` takes the level's lightmap pages through `Stage::Lightmap`'s
binding (`world::LightmapKey`; relit and sun alternates by the batch's
`lightmap_scope`, as for Halo 2), the incident light direction from
`WorldVertex.lighting` (written from Halo 1's lightmap vertices,
`h1convert/src/structure.rs`, stream `0x38`) and `WorldVertex.lightmap_uv`.
A part with no lightmap (a device machine's `senv`, a model drawn with an
environment shader) takes the model lighting in place of `L`.

**Model lighting.** Halo 1 lights a model in its vertex program (**E** index
`0x0a`, set by `0x6f860` and `0x70110`). The family's vertex stage does the
same sum from Halo 2's object lighting record (`look::object_lighting_input`):
ambient from ambient, distant lights 1 and 2 from the primary and secondary
directional, the reflection tint and brightnesses from the tag's fields and
the view angle. Point lights are not in the vertex stage; Halo 2's light
layers draw them.

**Fog.** The level carries Halo 2 fog converted from Halo 1's
([sky.md](../../tools/h1/assets/sky.md)). Atmospheric: `common.wgsl` reads
the ramps from the fog registers (`frame_graph.rs` `fog_registers`: `c[12]`
near, `c[16]` far) with `h1_ramp` and mixes last with `h1_fog`; non-alpha
blends fade the colour by the factor (black for add, white for multiply,
grey for double multiply). **S** how the ramps combine (the placeholder takes
the larger). Planar fog: Halo 2's layer 16 and fog quads draw over the output
([native-water-fog.md](world/native-water-fog.md)).

**Vertex formats.** Structure parts use `world::WorldVertex`; objects the
section's streams (`object_streams.rs`); water computes ripple UVs in the
vertex stage. The placeholder reads the structure layout
(`h1::pipeline::vertex_attributes`); the plasma reads
`h1::object::ObjectVertex` (position, normal, UV, two node indices, first
weight) and skins from the part's palette (three rows per node). Packed
words unpack through `h1_unpack_normpacked3` in `common.wgsl`.

## Halo 1 shader tags in the store

A shader of a group in `h1convert::h1_shaders::NATIVE_GROUPS` (now
`[Plasma]`) is stored as Halo 1's tag bytes, field for field, under
`halo1\<path>.<h1 group>`; the old route stored a Halo 2 `shad` on a retail
`stem` under `halo1\<path>.shad`. Block fields keep Halo 1's 12 bytes (count,
address, one word) as a `Value::Block` at the count; references keep its 16
(group, name address, name length, id) as `Ref(halo1\<path>.<group>)` at the
id word, naming a `bitm`, a `lens` or, in an extra layer, another shader.

`h1convert::h1_shaders::to_store` reads the tag, checks it with the
`h1_contract::shaders` reader (a tag the reader refuses is a named error for
its key), keeps the root and each block's elements, points each reference
at its store key and zeroes name addresses and lengths. The tag tree's own
fields lay out blocks and references, so `tags::repo::closure` follows them
and the build relocates them with no schema entry
(`crates/tools/h1convert/tests/h1_shaders.rs`). It changes two things:

1. **Origin bit.** A `soso` from an Xbox map gets
   `h1_contract::shaders::model::XBOX_CHANNEL_ORDER` set ("Multipurpose
   channel order"); a CE tag keeps its flag.
2. **Type word.** `+0x24` is zeroed (`Group::xbox_type` and `ce_type`
   differ; nothing reads it).

Adding a group to `NATIVE_GROUPS` is the only converter-side step of a
family slice; these read it:

| Reader | What it names |
|---|---|
| `h1convert::store::h2_group_in`, `to_store` | the group of the stored tag, the dispatch, the key of an error |
| `h1_assets::store::shader_key` (`models::store::model_to_store`) | a model's material shaders, `.<h1 group>` or `.shad` |
| `h1convert::textures::plan`, `Retexture::install` | a structure's and collision material's shader with its bitmaps, lens flare and extra layers; the material takes its group's part kind (`native_part_kind`) |
| `h1campaign` `reference_group` | the group a script reference to a shader names |

`h1objects` builds its own shader tags (weapon HUD, effects) as Halo 2
`shad` and keeps that key until a family slice needs them as Halo 1's.

### What the converter stops doing

A group's family slice moves it to the as-is route and deletes its
conversion code in `h1convert`: in `shad.rs` the stem choice (`LAYOUTS`,
`fit_kinds`, `read_h1`, `read_h1_maps`), `multiply_chain`, `Tint::faded`,
`is_plasma`, `plasma_glow`, `plasma_shader`, `swat_water`, `senv_blend`,
`senv_reflection`, `soso_*`; `sky_shaders.rs`' shader recipes;
`MODEL_REFLECTION_SIGNATURE` and its reader in `game-render/src/h1_cinematics.rs`;
`textures.rs`' `h1_maps_of`, `h1_scales_of`, `model_template` and the
non-native branch of `plan` and `install`. Kept: `textures::drop_no_draw_meshes`
(a `schi`, `scex` or `sotr` with no map and no stage draws nothing in Halo 1),
the bitmap conversion, and `textureless_layout`'s facts as the family's white
and neutral defaults. The old route's losses
([campaign.md](../../tools/h1/campaign/campaign.md),
[multiplayer-sandbox.md](../../tools/h1/multiplayer/multiplayer-sandbox.md))
end with their group's slice.

## Reading the executable

Halo 1's `default.xbe` is the specification. Take it off the disc with
`h2 extract-xbe disc/halo1.iso <scratch>/h1.xbe` (never `disc/default.xbe`,
which is Halo 2's), then `h2 analyze <xbe> --functions <file>`,
`h2 symbols <xbe> --list --no-xcheck` (XDK D3D 3911 names) and
`h2 disasm <xbe> <addr> <count>`. `h2 graph` is not usable: its cache holds
Halo 2's graph.

| Anchor | Address (**E**) | Use |
|---|---|---|
| pixel program scratch | `0x2fce60`, `0xf0` bytes | each draw routine stores a `D3DPIXELSHADERDEF` here; the stores before the setter call are the combiner program |
| set pixel program | `0x7e5d0` (scratch in `eax`) | 57 call sites in 39 functions |
| set vertex program | `0x658d0` (index, vertex type, flag) | the index pushed last names the program |
| vertex program table | `0x1f91e4`, 67 entries of 16 bytes (microcode, handle, size, 0) | `shaders::vsh::Program::parse`, `vsh::disasm` |
| draw primitives | `0x66390` | a pass ends here |
| transparent draw | `0x66510` to `0x694b8`, switch at `0x66974` | the per-group code below |
| API stubs | `0x62240` to `0x629b3` | one jump per rasterizer routine |

Combiner programs read with `shaders::psh` (`PixelShaderDef`, `psh::disasm`).
D3D state (blend, cull, bias, address modes) is in `SetRenderState_*` and
`SetTextureState_*` calls around each pass.

## Per-family specification

Formulas are ours, in the order the executable evaluates them; `sat` clamps
to 0..1. A row marked **S** is from public tag definitions or research and
is not yet read in the executable.

### Detail functions (shared)

| Function | Formula (`x` colour, `d` detail) | Neutral |
|---|---|---|
| double biased multiply | `2 * x * d` | 0.5 |
| multiply | `x * d` | 1 |
| double biased add | `x + 2 * d - 1` | 0.5 |

A mask `m` weakens a detail to its neutral: `d' = n * (1 - m) + d * m`
(**E** `0x6f3ae` to `0x6f3dd`).

### `soso`, model

**E** combiner builder `0x6f340` (self-illumination colour, change colour,
detail mask choice, detail function, detail-after-reflection flag, fog
kind); callers `0x6f860` and `0x70110` (stub `0x62960`); vertex program
`0x0a`; stages base, detail, multipurpose, reflection cube. `M` is the
multipurpose texel in Xbox order, `light` the vertex-lit diffuse, `tint` and
`k` the specular colour and alpha. Detail mask choices: none (1), reflection
`M.r`, self-illumination `M.g`, change colour `M.b`, multipurpose alpha
`M.a`, each also inverted.

| Step | Formula |
|---|---|
| 1 | `light += M.g * self_illumination_colour` |
| 2 | `light *= 1 - M.b + M.b * change_colour` |
| 3 | `refl = cube.rgb * tint`, `mask = M.r * k` |
| 4 | `d' =` masked detail by the tag's mask choice |
| 5 | before reflection: `out = sat(detail(base, d')) * light + refl * mask`; flag set: `out = detail(sat(base * light + refl * mask), d')` |
| 6 | plain fog `mix(out, fog_colour, f)`; planar fog `mix(out * c.a, c.rgb, f) + sat(c1 - f * c0)` |
| alpha | `base.a`, alpha test unless the tag says not |

A second path, `0x7d490` (case 4 of the transparent switch, vertex programs
`0x0d`, `0x40`), draws a model queued as a transparent: a plain pass, the
model draw, then a reflection pass over a dot-product chain. **S** which
tags take it.

### Multipurpose channel order

| Channel | Xbox (**E** `0x6f4d5` to `0x6f557`) | PC (**S**) |
|---|---|---|
| R | reflection (specular) mask | auxiliary: detail mask |
| G | self-illumination | self-illumination |
| B | change colour | reflection (specular) mask |
| A | auxiliary: "multipurpose alpha" detail mask | change colour |

The Xbox executable has one order and reads no flag. The tag flag
"multipurpose map uses Xbox channel order" (**S** bit 6 of the `soso` flags)
is a later PC flag; the converter sets it on every Xbox-origin tag, and the
family reads that one bit: set, the texel is used as stored; clear, it is
reordered `(b, g, a, r)` into Xbox order first.

### `schi` and `scex`, chicago

**E** `schi` is case 6: `0x679ec` to `0x68265`, vertex program `0x18`, blend
switch at `0x68188`, pixel program set at `0x6824c`. `scex` has no Xbox
code; it draws with `schi`'s maths over its four-stage map block. **S**
rules: up to four maps, each with UV scale, offset, rotation and animation
(the first can be a reflection or screen-space cube map, or scale with
distance); a colour and an alpha function per map into the next (multiply,
double multiply, add, add signed, add smooth, subtract, dot product, blend
by current or next alpha, and inverses); flags alpha tested, decal,
two-sided, draw before water, numeric (a counter selects digits by UV
offset: weapon ammunition readouts); extra layers are further shaders over
the same triangles.

### `sotr`, transparent generic

**E** case 5: `0x6706e` to `0x679ec`, vertex program `0x18`, switch at
`0x67801`, sharing `schi`'s pixel program set. Stage validation and combiner
build is `0x64070` (called from `0x97a80`, `0x60560`, `0x606b0`). A generic
shader is a register-combiner program in a tag: up to four maps and seven
stages (A, B, C, D inputs with mappings, an output function, destinations,
two animated constants). The port is to be
`h1::generic::combiners(&Generic) -> shaders::psh::PixelShaderDef`, a
hand-written twin of `0x64070` with the fragment from `shaders::psh::wgsl`;
stage encodings are **S** until read. `0x64070` refuses a stage that writes
the fog register or pairs a dot product with a sum or mux; the port keeps
those as named errors.

### `swat`, water

**E** water draw `0x64f90` (case 7; four programs; vertex programs `0x14`,
`0x17`); ripple build `0x64a20` (vertex program `0x26`, four 2D maps, four
combiners). **S**: the four ripple layers unpack to signed, mix in pairs by
weight and repack into a small target built once per frame per water shader
(a `FrameOp` before the transparents); opacity
`mix(parallel.a, perpendicular.a, facing) * base.a`; reflection
`reflect(eye, n)` on the ripple normal, `mix(cube^8, cube, tint)`.

### `spla`, plasma

**E** `0x6d4a0` (case 10): vertex program `0x0f` (table entry 15), four
combiners stored at `0x6d8e6` to `0x6d996`. Fields are the bytes it reads at
`tag + 0x28 + esi` (`h1_contract::shaders::plasma`); reference maths
`h1/reference/plasma.rs`, WGSL `h1/plasma.wgsl`; draws on objects. State
(**E** `0x6d55c` to `0x6d6e5`): blend source alpha, one, add
(`Blend::AlphaMultiplyAdd`), colour write mask without alpha; depth test
less-equal, no write, no alpha test; two volume maps (project3D), wrapped on
every axis, linear with linear mips.

Draw constants (**E** `0x6d726` to `0x6d8cc`; `time` is the float stored once
per frame at `0x80211`, taken as seconds **S**):

| Name | Value |
|---|---|
| intensity | `pow(function[intensity source - 1], intensity exponent)` for a source 1 to 4 and an object, else 1 |
| offset | `pow(function[offset source - 1], offset exponent) * offset scale`; 0 when under 0.0005 or with no source or object |
| tint | the object's change colour `[tint source - 1]` for a source 1 to 4 and an object, else white |
| `c[13]`, `c[14]` | `((a - b).rgb * tint, (a.a - b.a) * intensity)`, `(b.rgb * tint, b.a * intensity)` over the tag's two colours |
| `c[15..17]` | first volume's coordinate rows `(scale, 0, offset, k0.x)`, `(0, scale, 0, k0.y)`, `(0, 0, scale, k0.z)`; `k0 = time / period * velocity`, 0 for a period of 0. The offset in `c[15].z` also scales `u` by the model-space `z`; the family keeps it as stored |
| `c[18..20]` | the same from the second noise, no offset |

Vertex stage (**E** program `0x0f`, 54 instructions): the two-node skin
`m = w * M[n0] + (1 - w) * M[n1]` over the palette's three rows a node;
`world = m * (position, 1)`; `facing = dot(normalize(eye - world), normal)`;
the shell `world + normal * offset` through the view; volume coordinates
`dot(row.xyz, position) + row.w` of the **model-space** position; vertex
colour `sat(c13 + facing * c14)`, so a back face has no alpha. The program's
last 15 instructions fade alpha by constants the shared transparent set-up
writes (`c[8..11]`, a fog ramp pair); the family takes Halo 2's fog factor
per fragment, `fade = 1 - f` (**S**).

| Step (**E** the four combiners) | Formula |
|---|---|
| noise | `p1 = sat(a.b + 0.5 - b.b)`, `p2 = sat(b.a + 0.5 - a.a)`, `p = p1 < 0.5 ? p1 : p2`, `p = sat(4 * p * p)`; `a`, `b` the two volumes' samples |
| glow | `g = p < 0.5 ? 0 : (2 * p - 1)^2` |
| colour, alpha | `sat(p * colour.rgb + 0.5 * g) * p * p`; `fade * colour.a` |

Tests: `native-render` `tests/h1_plasma.rs`.

### `sgla`, glass

**E** case 8: `0x68274` to `0x68e88`; programs set at `0x684f5`, `0x68b02`,
`0x68e68`; vertex programs `0x2e`, `0x2b`, `0x19`; reads the reflection type
at tag `+0x8a` first and leaves when a mirror has no target. **S** passes:
background tint (multiply), reflection (add; the `senv` maths masked by bump
or vertex alpha), diffuse (alpha blend, `sat(2 * diffuse * detail) * (lightmap + light)`),
specular (add, by view angle).

### `senv`, environment

**E** the routines that set a pixel program: `0x75780`, `0x75c10`,
`0x76200`, `0x76780`, `0x769d0`, `0x76d00`, `0x76f50`, `0x77480`, `0x77d80`,
`0x77fe0`, `0x78770` (a bump map with dot-product reflection, three cube
maps, four 2D maps; **S** which routine is which pass). **S** terms:

| Term | Formula |
|---|---|
| `A`, normal type | `detail = mix(secondary, primary, secondary.a)`; `x = sat(f1(base, detail))`; `A = sat(f2(x, micro))` |
| `A`, blended | `detail = mix(primary, secondary, base.a)` (alpha 0 primary, 1 secondary; **V** Blood Gulch's ground, `shad.rs` `SENV_TYPE`), then as normal; "blended base specular" also uses the base alpha as the specular mask |
| `L` | `lightmap * material_colour * bump`, `bump = mix(1, sat(dot(n_bump, incident)), accuracy)`, plus self-illumination (`primary * map.r + secondary * map.g + plasma(map.b, map.a)`, each colour animated) |
| `R`, bumped or flat cube | `f = dot(n, eye)^2`; `tint = mix(parallel, perpendicular, f)`; `R = mix(cube^8, cube, tint.rgb) * tint.a * mask` |
| `S` | `sat(dot(reflect, incident))^8 * colour` |

### `smet`, meter

**E** case 9: `0x68e88` to `0x693de`, vertex program `0x16`, one program
set at `0x693ba`, the map on stage 0 with alpha kill on (`0x6929c`). Until
slice 11 a meter converts to a `shad` on a pass, stem and instance of its own
written from this draw (`h1convert::shad::program::meter`; store keys
`halo1\<path>.spas`, `.stem`, `.shad`; a model's, `h1objects`
`model_effect_shader`). No retail stem draws it.

| Part | Rule (**E**) |
|---|---|
| Map | blue is the threshold, alpha the shape (**V** `heat gauge`, `pp display`, `meter speedometer`) |
| Value | a texel shows the meter where its blue is under the value (`t.b + ½ − value`, muxed at stage 3) |
| Colour | `lerp(min, max, t.b × 8 / max(8 × gradient, 1))` (`0x68f8e`, `[0x1f0ab0]` = 8); the flash colour added (subtracted when negative) where blue is within an eighth under the flash extension; the background colour elsewhere; all times the map's alpha |
| Blend | `src × meter brightness + dst × tint` (`0x6919a`..`0x691f0`); tint mode 2: `src × tint × brightness + dst × src alpha`. RGB writes, no depth writes |
| Sources, flags | brightness, flash brightness, value, gradient, flash extension, each the object's A to D output (none reads 1); two-sided, flash negative, tint mode 2, unfiltered; the decal bit is not read |

The conversion animates the value and flash extension (`a_out` to `d_out`)
and refuses a meter brightness, flash brightness or gradient source by name;
none of the disc's meters sets one.

## PC and Xbox differences

Research only: a PC reconstruction is evidence for a formula's shape, never
the authority. PC has no `sotr` (converted to chicago) and has `scex`; its
type numbering is one higher from `scex` (7) on; its multipurpose order is
R auxiliary, B reflection, A change colour (Xbox: R reflection, B change
colour, A auxiliary); it reverses detail-after-reflection (Xbox **E**
`0x6f3e3`; **S** that the caller passes the tag flag unchanged), water
ripple mips, and applies bump lighting only near dynamic lights (Xbox:
always, from the lightmap's incident direction). Xbox tints a bumped cube
reflection between parallel and perpendicular, masks `senv` specular on a
model, and draws meter flash, plasma, chicago multiply and glass's own cube
map as authored.

## Checks

| Check | How | Shows |
|---|---|---|
| Reference maths | `cargo xtask test -p native-render h1_` | each formula table, row by row |
| WGSL against reference | the GPU pattern of `crates/formats/shaders/tests/gpu.rs` | the shader is the reference |
| Layouts | `cargo xtask test -p h1-contract shaders`; an `#[ignore]` disc test reads every shader tag | offsets and enum ranges (**V**) |
| Combiner oracle | `#[ignore]`, needs the XBE: run a leaf builder (`0x6f340`) in `ir::interp`, run `shaders::psh::interp` on a grid, compare | the reference is the executable's arithmetic |
| One shader or object | Studio `shader.preview {tag, shape, time, out}`; `model.render {tag, view, out}` | a render of each tag touched |
| A level | Studio `view.snapshot {camera, out}`, `view.stats` (per-material family and blend, `parts_refused`), `check.run {what: "shaders"}` (nothing on the placeholder) | `senv`, water, glass in place |
| Running game | `h2 agent`, `pair.preview` from Studio | the owner's view |

A family lane's report attaches the render paths, the `check.run` output and
the `shader.preview` answers
([Studio content skill](../../../.claude/skills/h2-studio-content/SKILL.md),
[agent-api.md](../../apps/studio/agent-api/agent-api.md)).

## Rules and limits

- No Halo 1 code in the game (no lifted routine, microcode or combiner
  word) and no game data in git: addresses and offsets only. The combiner
  oracle runs only in an ignored test on the owner's disc.
- Research is read, never copied. The PC shader reconstruction consulted is
  GPL-3.0: none of it is in this repository, and a formula from it is
  marked **S** until the executable confirms it. No leak-derived source.
- No quiet fallback: a family not yet built draws the placeholder and logs
  once per group; a tag the reader refuses is a named error for its key.
- A material is Halo 1's by its tag group alone, in either sandbox.
- Halo 2's fog, dynamic lights and shadows apply to Halo 1 surfaces. `scex`
  is built on `schi`'s maths so Custom Edition maps keep their look.

## Slices

Each slice is one lane: read the addresses, complete the family's table
(**S** to **E**), write the reference, WGSL and tests, move the group to
`NATIVE_GROUPS`, delete its conversion code and its row of losses in the
Halo 1 docs, attach Studio renders. Slices 4 to 11 need 1 and 2; 5 and 8
also need 3.

| # | Slice | State | Files | Accept |
|---|---|---|---|---|
| 1 | Foundation | built | `tags::material` (`Drawn::Halo1`, `H1Group`), `h1/{mod,look,blend,pipeline,world}.rs`, `common.wgsl`, `placeholder.wgsl`, `material_programs`, `object_program::h1_look`, Studio `shader.preview`, `view.stats`, `check.run` `shaders` | `cargo xtask test -p tags -p native-render h1_foundation`: every part of an invented map's nine groups gets a look, a Halo 2 material is byte-equal. Also `tests/h1_world.rs`, `scenario-edit` `h1_look`, `studio` `the_shaders_area_and_view_stats_answer_for_the_nine_groups` |
| 2 | Layouts and store | built | `h1-contract/src/shaders/*.rs`, `tests/disc.rs`, `h1convert` `h1_shaders.rs`, `store.rs`, `textures.rs`, `h1-assets` `store.rs` | `cargo xtask test -p h1-contract -E 'test(shaders)'`, `-p h1convert -E 'test(h1_shaders)'`: a round trip keeps every byte but the two changes; disc tests (`--disc`, `H1_CE_DIR`) read every tag |
| 3 | Spec tool and oracle | not built | `h2 h1 xbe-shaders <xbe> [--vertex N] [--pixel <from> <to>]` | prints all 67 vertex programs and an address range's scratch stores; an ignored oracle passes for `0x6f340` |
| 4 | `schi`, `scex` | not built | `h1/chicago.{wgsl,rs}`, `reference/chicago.rs`, `tests/h1_chicago.rs` | every function, blend, fade and first-map type tested; renders of a teleporter cone, light shaft, sky layer; a CE `scex` draws |
| 5 | `sotr` | not built | `h1/generic.rs`, `tests/h1_generic.rs` | stages tested against `psh::interp`; three refusals named; disc test builds every `sotr` |
| 6 | `swat` | not built | `h1/water*.{wgsl,rs}`, `reference/water.rs`, `tests/h1_water.rs` | ripple, opacity, reflection match; ripple target once per shader per frame |
| 7 | `spla` | built | `h1/plasma.{wgsl,rs}`, `reference/plasma.rs`, `h1/object.rs`, `h1/objects.rs`, `tests/h1_plasma.rs`, `tests/h1_objects.rs` | noise curve and colour match; `model.render` at two times waits on Studio |
| 8 | `soso` | not built | `h1/model.{wgsl,rs}`, `reference/model.rs`, `tests/h1_model.rs` | step table and both channel orders; the slice 3 oracle; renders of a biped, a weapon, cut-out scenery |
| 9 | `sgla` | not built | `h1/glass.{wgsl,rs}`, `reference/glass.rs`, `tests/h1_glass.rs` | each pass and blend; passes in order |
| 10 | `senv` | not built | `h1/environment.{wgsl,rs}`, `reference/environment.rs`, `tests/h1_environment.rs` | three types, detail pairs, bump, self-illumination, both cube reflections, alpha test; renders of ground, wall, lit panel |
| 11 | `smet` | not built | `h1/meter.{wgsl,rs}`, `reference/meter.rs`, `tests/h1_meter.rs` | threshold, gradient, flash, flags; a gauge at three values |
| 12 | Sweep | not built | `h1convert` `shad.rs`, `sky_shaders.rs`, `textures.rs`, `shad/{program,detail}.rs`, `h1/placeholder.wgsl` | no group reaches `shad::to_store`; `NATIVE_GROUPS` and the placeholder are gone; a fresh import stores no `halo1\...shad` |

## Related

[native-renderer.md](native-renderer.md),
[native-world-materials.md](world/native-world-materials.md),
[native-transparents.md](world/native-transparents.md),
[native-water-fog.md](world/native-water-fog.md),
[native-objects-programs.md](objects/native-objects-programs.md),
[asset-store.md](../../tools/h1/asset-store.md),
[shaders.md](../../formats/shaders/shaders.md).

## What's left

| Item | State | Where |
|---|---|---|
| Scorpion and Ghost draw partly, depending on view angle (2026-12-05 Blood Gulch play test) | open, being fixed | object parts: `h1/objects.rs`, `native_objects_glue/frame.rs` |
| Families `schi`, `scex`, `sotr`, `swat`, `soso`, `sgla`, `senv`, `smet` | placeholder; slices 4 to 6, 8 to 11 | `h1/look.rs` `Family::Placeholder` |
| Spec tool and combiner oracle | not built (slice 3) | `h2 h1 xbe-shaders` |
| Every **S** row | unread in the executable | per-family tables above |
| Which environment routine is which pass | unread | `senv` routines `0x75780` to `0x78770` |
| First person's Halo 1 parts | refused, named as a gap in the walk | `first_person_items.rs` |
| A plasma's object functions and change colours | draws as a model with none, logged once | `h1/objects.rs` |
| Studio `model.render` of a Halo 1 part | no family pass | `crates/apps/studio` |
| Placements of a Halo 1 material | refused by name | `native_world_glue.rs` |
| World transparents in the sorted list | a world part of a transparent group draws in batch order, unsorted | `native_world_glue.rs`, `h1/world.rs` |
| Planar mirror, relit and sun variants of a batch | not built | `h1/world.rs` |
| Multiview pass | no H1 pipeline, logged once | `program.rs` |
| Fog colour | black; the family does not read the fog block | `h1/world.rs` `frame_bytes` |
| Object lighting mapping (Halo 2 record to two distant lights) | unchecked against a Halo 1 capture | `look::object_lighting_input` |
| Mirror types | drawn as flat cube maps | `sgla`, `senv` |
| Sim reads of a material's shader as a `shad` (sound, impact effects, decals) | unknown until a level with H1 groups boots | sim crates |
| Map build laying out a stored as-is tag (12-byte blocks, 16-byte references) | tree and closure hold them; only `spla` reaches a level | `tags::repo` |
| `scex` maths | no Xbox reference | slice 4 |
| Transparent-queue model path `0x7d490` | no tag known to reach it | slice 8 |
