# Halo 1's shaders, native

Status: Slices 1 (foundation), 2 (layouts and store) and 7 (`spla`) are built. Slice 1: the group switch, `H1Look`, the blend table, the pipeline cache, the placeholder look, its binding to the world pass (a cluster part of a Halo 1 material draws through the placeholder), the object path's look and transparent-list entry, and Studio's `shader.preview`, `view.stats` and `check.run` area `shaders`. Slice 2: one reader per group in `h1_contract::shaders`, the as-is store entry for all nine groups and `NATIVE_GROUPS`, so a shader converts to a `shad` until its family slice lists it. Slice 7: the plasma family (`h1/plasma.wgsl`, `plasma.rs`, `reference/plasma.rs`) and the object part binding it draws through (`h1/object.rs`), with `spla` in `NATIVE_GROUPS`. Every other group draws the placeholder. A world object's part of a Halo 1 material draws in the frame through its look, opaque after layer 3 and transparent in the sorted list with Halo 2's ("Objects in the frame"). Not built: the first person's Halo 1 parts, Studio's `model.render` of one, an object's functions for a plasma, and placements of a Halo 1 material (they stay refused by name). "Slices" is the build order.
Code: `crates/rewrites/native-render/src/h1/` (the family), `crates/formats/h1-contract/src/shaders/` (the tag layouts), `crates/tools/h1convert/src/h1_shaders.rs` (the store entry). Tests: `crates/rewrites/native-render/tests/h1_*.rs`, `crates/formats/h1-contract/src/shaders/tests.rs`.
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
executable's draw code. Everything else keeps Halo 2's translated
programs ([native-world-materials.md](world/native-world-materials.md)).
No Halo 1 code is lifted, recompiled or shipped. The rule that must hold:
a Halo 1 shader tag reaches the renderer as Halo 1 wrote it, and no Halo 2
`shad` stands in for it.

## The nine groups

| Group | Halo 1 name | Xbox type (`+0x24`) | On the Xbox disc | Draws in |
|---|---|---|---|---|
| `senv` | environment | 3 | yes | opaque, lit by lightmap |
| `soso` | model | 4 | yes | opaque (objects), vertex lit |
| `sotr` | transparent generic | 5 | yes | transparents |
| `schi` | transparent chicago | 6 | yes | transparents |
| `scex` | transparent chicago extended | none | no tag, no draw code | transparents |
| `swat` | transparent water | 7 | yes | transparents |
| `sgla` | transparent glass | 8 | yes | transparents |
| `smet` | transparent meter | 9 | yes | transparents |
| `spla` | transparent plasma | 10 | yes | transparents (objects) |

- **V** the type column and the absence of `scex`: the `u16` at `+0x24` of
  every shader tag of the ten campaign maps, the menu map and three
  multiplayer maps of the owner's disc, by a scratch script (inflate the
  map, walk the tag index, read the word). `h1-contract/tests/disc.rs`
  repeats it over every map of the disc and every Custom Edition map.
- **E** `0x66974`: the transparent draw switches on that word, cases 1 to
  10, and case 7 calls the water draw. The executable has no chicago
  extended path.
- `scex` is a PC group. It arrives only from Custom Edition maps, with the
  PC type numbering (7 is `scex`, water and later are one higher). The
  family therefore dispatches on the tag group and never reads `+0x24`.

The layouts, one module of `h1_contract::shaders` per row (**V**
`h1-contract/tests/disc.rs`: every shader tag of the disc, 502 `schi`
among them, and of the Custom Edition maps; the layout is the same in both
past the type word):

| Group | Root | Blocks (offset, bytes per element) | Bitmap, lens and shader references |
|---|---|---|---|
| `senv` | `0x344` | none | lens `+0x30`; base `+0x88`, primary detail `+0xb8`, secondary `+0xcc`, micro `+0xfc`, bump `+0x128`, `+0x254`, cube `+0x324` |
| `soso` | `0x1b8` | none | base `+0xa4`, multipurpose `+0xbc`, detail `+0xdc`, cube `+0x164` |
| `sotr` | `0x6c` | extra layers `+0x48` (16), maps `+0x54` (`0x64`), stages `+0x60` (`0x70`) | lens `+0x38`; a layer names a shader; a map's bitmap `+0x1c` |
| `schi` | `0x6c` | extra layers `+0x48`, maps `+0x54` (`0xdc`) | lens `+0x38`; a map's bitmap `+0x6c` |
| `scex` | `0x78` | as `schi`, and two-stage maps `+0x60` (`0xdc`) | as `schi` |
| `swat` | `0x140` | ripples `+0x124` (`0x4c`) | base `+0x4c`, reflection `+0x9c`, ripple `+0xc8` |
| `sgla` | `0x1e0` | none | `+0x64`, `+0xac`, `+0xc0`, `+0x158`, `+0x16c`, `+0x1a0`, `+0x1b4` |
| `smet` | `0x104` | none | map `+0x4c` |
| `spla` | `0x14c` | none | `+0xd4`, `+0x11c` |

A block's elements follow the root, in field order, so a shader with no
extra layer has its first map's element at `0x6c`, and the bitmap reference
inside it at `0xd8` (`schi`) or `0x88` (`sotr`); an extra layer pushes both
16 bytes later. That settles the two offset tables the old code kept for
those maps (`+0xd8` and `+0x88` in `textures`, the block read in Studio's
`halo1_art`): they name the same field, and only the block read is right
with an extra layer.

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
| Group switch | `crates/formats/tags/src/material.rs`, `ShaderLibrary::drawn` | `Drawn::Halo1 { group: H1Group, tag }` for a tag of one of the nine groups, else `Drawn::Translated(DrawnShader)` from `drawn_shader`, which refuses a Halo 1 group; the only place a group is tested |
| Layouts | `crates/formats/h1-contract/src/shaders/` | one typed reader per group over Halo 1's bytes: fields, enums, blocks. No GPU, no workspace dependency. The converter, the renderer and Studio share it |
| Look | `crates/rewrites/native-render/src/h1/look.rs`, `blend.rs`, `pipeline.rs`, `world.rs` | `H1Look`: the family variant (`Family::Plasma` for `spla`, `Family::Placeholder` for every other group), its `PassState` (blend, cull, alpha test, depth write, depth bias), the slot, the sort class, the bitmaps by role, the uniform block. `H1Look::transparent_entry` is the transparent-list entry (slot and sort class) of a transparent look. `world::H1World` binds a level's looks to the world's batches (below) |
| Reference maths | `crates/rewrites/native-render/src/h1/reference/<family>.rs` | each family's pixel maths as plain Rust over `[f32; 4]`, the thing tests and the WGSL are checked against |
| WGSL | `crates/rewrites/native-render/src/h1/<family>.wgsl`, `h1/common.wgsl`, `h1/view.wgsl` | one fragment and vertex pair per family; `common.wgsl` holds fog, the detail functions, the fade and the vertex unpack, `view.wgsl` the view block (bind group 0) and the game's view epilogue every program draws through |
| World glue | `crates/extensions/game-render/src/native_world_glue.rs`, `material_programs` | builds an `H1Look` (`Programs.h1_looks`) where it would build a `MaterialProgram`, accepts the material's cluster parts that have positions, texture coordinates and a ready lightmap page, and hands the looks to `ProgramSet::install_h1`; a placement of the material and a part that does not fit stay on the guest, refused by name |
| World pass | `crates/rewrites/native-render/src/program.rs` (`ProgramSet::install_h1`, `family_batch`, `family_pipelines`, shared with Halo 3's family: [materials.md](../../tools/h3/materials.md)), `gpu.rs` (`record_spans`) | a batch of an H1 material takes `H1World::batch`: the look's pipeline, the view block at group 0, the batch's group (uniform, base map, lightmap page, sampler) at group 1; its draws are the world's slot ranges and its selection keeps only spans (no program state to write). The view block is the translated views' constants (`c[0..3]`, `c[10]`, `c[11]`, viewport, W-buffer clip, `c[12]`, `c[16]`), written with the selection's writes; the vertex stage is the game's view epilogue and `xvs_fixup`, the fragment stage stores the W-buffer depth as `xps_w_depth`, so H1 and H2 parts depth-test each other. The packet path refuses an H1 batch (`halo 1 and halo 3 parts draw on the direct pass`), a multiview pass makes no H1 pipeline (logged once) |
| Objects | `crates/rewrites/native-render/src/object_program.rs` (`h1_look`), `h1/object.rs`, `h1/objects.rs`, `h1/plasma.rs`, `crates/extensions/game-render/src/native_objects_glue.rs` (`h1_parts`, `upload_h1`), `native_objects_glue/frame.rs` (`H1Draws`) | the object path asks the same switch for each model material: a Halo 1 group gives an `H1Look` with `Origin::Object` and its transparent-list entry (`spla` from the tag's own bytes, `ShaderLibrary::h1_bytes`). `h1::object` is the part binding: a section's streams read through the stream formats (`object_streams::declaration` over five semantics: position, normal, texture coordinate, node indices, node weights) as `ObjectVertex`es with the section's decompression applied, the part's buffers (`Part`), and the part's sort key (`sort_item`). `h1::objects` holds a model's parts and draws a view's ("Objects in the frame") |
| Studio | `crates/apps/studio/src/api/h1_shaders.rs`, `crates/tools/scenario-edit/src/native_view/h1_look.rs` | `shader.preview` answers a tag of the nine groups with its look (`h1`) and no picture; `view.stats` has `halo1` (tags and look per group); `check.run {what: "shaders"}` warns once per group on the placeholder |

The translated path has no family enum: a Halo 2 material is its template's
layers, each a translated pass (**Code** `look.rs`, `program.rs`). The H1
look sits beside it as a second kind of material at the point a batch gets
its pipeline. It reuses `pass_state::PassState`, the batch and lightmap
binding of `ProgramSet`, the frame uniforms and the slot order. It does not
go through `PassLook`, `Stage` or the PSDEF translator, except `sotr`
(below).

### Objects in the frame

A world object's part of a Halo 1 material draws through its look beside
Halo 2's object passes, in a stage of its own
(`h1::objects::ObjectStage`), the way the Forge bodies draw beside them
([native-objects.md](objects/native-objects.md)). The guest's draw
records (`RecordedDraw`) are not used.

```text
 map load   mode ─► h1_look per material ─► h1_parts: ObjectVertex + triangles ─► H1Objects (per model)
                                        └─► section_parts: ModelPart.native
 frame      record walk ─► H1 part? ──no──► items (layers 3, 15, ...)  Halo 2, unchanged
                              │yes (no shader read)
                              ▼
            first_person_items::Native ─► H1Draws ─┬─ opaque ──► ObjectStage, slot Opaque, after layer 3
                                                   └─ transparent ─► SortedH1 in layer 15's list
                                                         ─► the layer cut where it falls ─► ObjectStage
```

| Step | Where | What |
|---|---|---|
| Load | `native_objects_glue.rs` `load_model_tinted`, `h1_parts`, `upload_h1` | a material with a Halo 1 look builds no translated material; its parts become `PartInput`s and upload to the map's `H1Objects` (a plasma's two noise volumes through the stage source, the placeholder's base map). A part that does not upload is named in the log; a model with nothing else to draw is refused |
| Walk | `engine` `first_person_items::record_loop` | a mounted part with `ModelPart::native` leaves the walk before any shader read and comes back as `Native` (record, part, centre, bias, the entry depth `0x00041390` would give) |
| Opaque | `native_objects_glue/frame.rs` | the view's opaque Halo 1 draws are one `ObjectStage` pushed after layer 3's `ObjectsPass` in slot `Opaque`; they write the W-buffer depth the Halo 2 parts test |
| Transparent | `native_layers_glue/frame.rs` `push_transparents`, `pieces` | each draw is a `SortedH1` keyed as a Halo 2 object entry (class 2, the record's depth, its centre) and sorts in the one list; layer 15's stage is cut where a Halo 1 entry falls and an `ObjectStage` draws there. A list without one is one stage, as before |
| Draw | `h1::objects::H1Objects::encode` | one render pass on the bound colour and depth: the view block at group 0, the material at 1, the palette (and a plasma's constants) at 2, in the order given |

The draw takes the record's palette rows (three per node) and the
view's eye and render clock. Not read yet: a plasma's object functions
and change colours (it draws as a model with no object, logged once), a
first person's Halo 1 part (the first person's walk names it as a gap),
and a multiview pass (logged once).

**No Halo 1 tag reaches a `shad` read.** The frame's reads of a model
material's shader as a `shad`, and why a Halo 1 one never gets there:

| Reader | Guard |
|---|---|
| the item walk `first_person_items::record_loop`: `Lod::read` (levels, layers), the sorted class's flags `+0x16`, the bit-21 check of the material's own shader | a native part leaves the walk before the first of them, with or without an override |
| the object function names `setup::functions` reads | it reads `DisplaySection::parts`, which a native part never enters |
| the light lists' `light_gather::items`, which hands an object record to the guest's `0x00041040` | no frame runs it, only its tests |

The loader marks a native part by the tag's group (`is_halo1`,
`ShaderLibrary::drawn`), for world objects and the first person alike.
Test: `a_native_familys_part_is_handed_over_without_reading_its_shader`,
whose shader and override lie on unmapped pages.

### Pass table

Halo 1 draws an environment surface in many additive and multiplicative
passes. The family folds each surface's passes into one fragment program
with the same arithmetic, because every blend between them is a fixed
multiply or add of terms the program can hold at once.

| Halo 1 pass, in the executable's order | Ours | Slot (`frame_types::Slot`) |
|---|---|---|
| lightmap (with bump attenuation, self-illumination) | `senv` fragment, term `L` | `Opaque` |
| shadows | Halo 2's shadow layers 10, 11, 14 through `shadow_look.rs`; the H1 look gives depth and alpha test | shadow stages |
| diffuse lights | Halo 2's light layers 12 and 13; the H1 look gives albedo, normal and specular mask to `light_look.rs` | `AfterOpaque` |
| diffuse textures (base, details, micro) | `senv` fragment, term `A`, multiplied into `L` | `Opaque` |
| decals | Halo 2's decal path, unchanged | as today |
| specular lights, specular lightmaps | `senv` fragment, term `S`, added | `Opaque` |
| reflection lightmap mask, mirrors, reflections | `senv` fragment, term `R`, added under the mask | `Opaque` |
| model draw (`soso`, `senv` on a model) | `soso` fragment, one pass | `Opaque` (objects) |
| transparents (`schi`, `scex`, `sotr`, `sgla`, `smet`, `swat`, `spla`) | one fragment per group; `sgla` keeps its passes as draws of one batch | `Transparents`; `AfterLights` for a shader flagged to draw before water |
| fog, fog screen | Halo 2's fog for the level (below) | as today |

**E** the pass order: the order of the per-pass debug switches in the
executable's console table (`0x21f870` on), and the environment draw
routines `0x75640` to `0x78a70` behind the API stubs `0x627b0` to `0x62980`.

Opaque result for `senv`: `colour = A * (L + D) + S + R`, where `D` is the
dynamic diffuse light Halo 2's light layers add. A surface that has no
term skips its code by a pipeline key bit, not by a zero uniform.

### Sorting and transparency

| Question | Answer |
|---|---|
| Which list | the existing transparent list: `render_bridge::native_scene_lists::transparents`, GPU sort `transparent_sort.rs`, keys `(class, depth, tie)` ([native-transparents.md](world/native-transparents.md)). An object part sorts in layer 15's list with the structure's and Halo 2's object entries (`layer_sort::transparent_order`, "Objects in the frame") |
| Who is transparent | every look of `schi`, `scex`, `sotr`, `swat`, `sgla`, `smet`, `spla`; `soso` and `senv` are opaque with an alpha test |
| Sort class | Halo 2's class for a world transparent or an object transparent, so H1 and H2 transparents interleave by depth. The guest takes the class from the shader's sort layer (`geometry_class`: layers 0 to 3 give 3, 1, 2, 0); a Halo 1 shader has no layer, so `SortClass::guest_class` gives the normal layer's, 2, for world and object parts alike (**S**). An object part's key is `h1::object::sort_item` of the depth its record's entry takes (`first_person_items::Native::depth`: the part's centre along the view's forward, negated, less the record's depth bias, the same sum as a Halo 2 object entry), tie 0 |
| Blend | Halo 1's eight framebuffer blend functions (alpha blend, multiply, double multiply, add, subtract, component min, component max, alpha-multiply add) as `wgpu::BlendState` in one table, `h1::blend::state` |
| Fade | Halo 1's framebuffer fade (none, when perpendicular, when parallel) times the fade source, applied the way each blend needs: to alpha, towards white, towards grey or to colour |
| Depth | read, never written; a decal flag adds the depth bias |
| Two-sided | cull off |
| Mirrors | `sgla` and `senv` mirror reflection types follow Settings > Video > Reflections (`graphics.reflections`): at Planar and Full they draw the planar reflection target the ocean uses ([native-water-fog.md](world/native-water-fog.md)); at Retail they draw as their flat cube-map type |

### Lightmaps

| Input | Source | Used by |
|---|---|---|
| lightmap colour | the level's pages through `Stage::Lightmap`'s binding (`world::LightmapKey`, palette -1 colour pages, **Code** `load.rs`) | `senv` term `L`, `sgla` lit diffuse |
| incident light direction | `WorldVertex.lighting`, written from Halo 1's lightmap vertices (**Code** `h1convert/src/structure.rs`, stream `0x38`) | `senv` bump attenuation and specular |
| lightmap UV | `WorldVertex.lightmap_uv` | the same |
| relit and sun alternates | `lightmap_scope` of the batch, as for Halo 2 | the same |

A part with no lightmap (a device machine's `senv`, a model drawn with an
environment shader) takes the object lighting below in place of `L`.

### Model lighting

Halo 1 lights a model in its vertex program: ambient, two distant lights,
then point lights, into the diffuse colour; the reflection tint and
brightness into the specular colour (**E** vertex program index `0x0a`
set by `0x6f860` and `0x70110`). The family's model vertex stage does the
same sum from Halo 2's object lighting record
(`scene_extract::layout::object_lighting`, `look::object_lighting_input`),
so a Halo 1 model stands in the same light as a Halo 2 one beside it.
Halo 2's per-light layers still add their dynamic lights on top.

| Halo 1 input | From Halo 2's record |
|---|---|
| ambient | ambient |
| distant light 1 and 2 (direction, colour) | primary and secondary directional |
| point lights | none in the vertex stage; the light layers draw them |
| reflection tint, perpendicular and parallel brightness | the tag's own fields and the view angle |

### Fog

Halo 1 fogs an opaque surface in a later screen pass and a transparent one
in its own program. The level that reaches the renderer carries Halo 2 fog
converted from Halo 1's ([sky.md](../../tools/h1/assets/sky.md)), so the
family applies that:

- Atmospheric fog: `common.wgsl` reads the view's ramps from the fog
  registers (`frame_graph.rs`, `fog_registers`: `c[12]` near, `c[16]` far)
  with `h1_ramp` and mixes the factor last with `h1_fog`. Blend functions
  that are not alpha blends fade the colour by the factor as Halo 1 does
  (towards black for add, white for multiply, grey for double multiply).
  **S** how the near and far ramps combine: the placeholder takes the
  larger; the first family slice that draws fog confirms it.
- Planar fog: Halo 2's layer 16 and fog quads draw over the family's
  output unchanged ([native-water-fog.md](world/native-water-fog.md)).

### Vertex formats

| Geometry | Layout | Has |
|---|---|---|
| structure (`sbsp` clusters) | `world::WorldVertex` | position, UV, lightmap UV, normal, binormal, tangent, incident direction, baked colour |
| objects | the section's own streams through `object_streams.rs` | position, UV, normal, binormal, tangent, up to four node indices and weights (Halo 1 uses two) |
| water | the structure's vertices | the ripple UVs are computed in the vertex stage from position UV, angle, scale and velocity |

The H1 vertex stages are WGSL written for these two layouts. They read the
packed words `program::INPUTS` names, through one unpack in `common.wgsl`
(`h1_unpack_normpacked3`). The placeholder's vertex stage reads the
structure layout only (`h1::pipeline::vertex_attributes`: position, UV,
lightmap UV, the packed normal word). The plasma's reads
`h1::object::ObjectVertex` (`h1::object::vertex_attributes`: position,
normal, UV, two node indices, the first weight), built from the section's
streams by `h1::object::vertices`; it skins in the vertex stage from the
part's palette (three rows per node).

## Halo 1 shader tags in the store

| | Converted `shad` (what this replaces) | As-is |
|---|---|---|
| Key | `halo1\<path>.shad` | `halo1\<path>.<h1 group>` |
| Body | a Halo 2 `shad` on a retail `stem` | Halo 1's tag bytes, field for field |
| Blocks | Halo 2 blocks | Halo 1's 12-byte block fields, each a `Value::Block` at its count |
| References | `stem`, default `bitm`, glass `vrtx` templates | only `Ref(halo1\<path>.<group>)` (a `bitm`, a `lens`, or an extra layer's shader) in Halo 1's 16-byte reference fields, at the id word |
| Derived bitmaps | brightness masks, `opaque.bitm` | none |
| Names from Halo 2 | templates | none |

`h1convert::h1_shaders::to_store` reads the tag, checks it with the
`h1_contract::shaders` reader (`check`: a tag the reader refuses is a named
error for the key), keeps the root and the elements of each block of the
group's shape, points each reference at its store key and puts the bytes.
A reference names a `bitm`, a `lens` or, in an extra layer, another shader
of the nine groups, which is put as it is too. Name addresses and lengths
of the references are zeroed (a stored tag names its targets by key) and a
block field keeps its count. It changes two things and nothing else:

1. **Origin bit.** A `soso` from an Xbox map gets the "multipurpose map
   uses Xbox channel order" flag
   (`h1_contract::shaders::model::XBOX_CHANNEL_ORDER`) set, so the stored
   tag says which order its map uses ("Multipurpose channel order"). A CE
   tag keeps its flag.
2. **Type word.** `+0x24` is zeroed. It differs between Xbox and PC
   (`Group::xbox_type`, `Group::ce_type`) and nothing reads it.

The block fields (12 bytes: count, address, one more word) and the
references (16 bytes: group, name address, name length, id) are laid out
by the tag tree's own fields (`Value::Block` at the count, `Value::Ref` at
the id word), so `tags::repo::closure` follows the references and the
build relocates the blocks with no schema entry and no new field kind
(`crates/tools/h1convert/tests/h1_shaders.rs`).

**Where a group's key is chosen.** `h1convert::h1_shaders::NATIVE_GROUPS`
lists the groups stored as they are; each of these reads it, so adding a
group to the list is the only converter-side step a family slice takes:

| Reader | What it names |
|---|---|
| `h1convert::store::h2_group_in`, `to_store` | the group of the stored tag, the dispatch and the key of an error |
| `h1_assets::store::shader_key` (`models::store::model_to_store`) | a model's material shaders, `halo1\<path>.<h1 group>` or `.shad` |
| `h1convert::textures::plan` and `Retexture::install` | a structure's and a collision material's shader: the tag as it is is added to the set under its group, its bitmaps, lens flare and extra layers with it, and the material takes the part kind of its group (`native_part_kind`) |
| `h1campaign` `reference_group` | the group a script reference to a shader names |

The object stage's own shader tags (`h1objects`: weapon HUD, effects) are
built in its tree as Halo 2 `shad` and keep that key until a family slice
needs them as Halo 1's.

### What the converter stops doing

A group moves from the old route to the as-is route when its family slice
lands (`h1convert::h1_shaders::NATIVE_GROUPS`), and that slice deletes the
group's conversion code:

| Deleted | Where |
|---|---|
| stem choice per shader type and flag, `LAYOUTS`, `fit_kinds`, `read_h1`, `read_h1_maps` | `crates/tools/h1convert/src/shad.rs` |
| the chicago multiply chain, the tint fold, the view-angle fade on a tint | `shad.rs` (`multiply_chain`, `Tint::faded`) |
| plasma recognition and brightness masks | `shad.rs` (`is_plasma`, `plasma_glow`, `plasma_shader`) |
| `swat` on `water_pool`, `senv` on `tex_bump_detail_blend_detail` and `tex_bump_env`, `soso` on the change-colour and reflection stems | `shad.rs` (`swat_water`, `senv_blend`, `senv_reflection`, `soso_*`) |
| the sky route's shader recipes | `crates/tools/h1convert/src/sky_shaders.rs` |
| the model reflection marker and its reader | `h1_contract::shader::MODEL_REFLECTION_SIGNATURE`, `crates/extensions/game-render/src/h1_cinematics.rs` |
| template shader lists a model or structure plan carries | `textures.rs` (`h1_maps_of`, `h1_scales_of`, `model_template`, and the non-native branch of `plan` and `install`) |

Kept: `textures::drop_no_draw_meshes` (a `schi`, `scex` or `sotr` with no
map and no stage draws nothing in Halo 1 and its parts are dropped), the
bitmap conversion, and `textureless_layout`'s facts, which become the
family's white and neutral defaults.

The losses the old route lists
([campaign.md](../../tools/h1/campaign/campaign.md), section 2;
[multiplayer-sandbox.md](../../tools/h1/multiplayer/multiplayer-sandbox.md))
end with their group's slice: a `soso`'s self-illumination, detail mask and
cut-out reflection, water's extra ripple layers, base map and tints, a
plasma's animated glow and per-texel hue, every `sotr` stage, and a
blended `senv`'s reflection.

## Reading the executable

Halo 1's `default.xbe` is the specification. The recompiler's read-only
tools take any XBE (**V**, run on the owner's disc):

| Step | Command |
|---|---|
| Take the XBE off the disc into a scratch folder | `h2 extract-xbe disc/halo1.iso <scratch>/h1.xbe` (never `disc/default.xbe`, which is Halo 2's) |
| Function starts | `h2 analyze <scratch>/h1.xbe --functions <scratch>/functions.txt` |
| XDK library names (D3D 3911) | `h2 symbols <scratch>/h1.xbe --list --no-xcheck` |
| Disassemble | `h2 disasm <scratch>/h1.xbe <addr> <count>` |
| Not usable | `h2 graph`: its cache holds one graph, Halo 2's. Do not rebuild it over Halo 1 |

How a lane finds a family's draw code:

| Anchor | Address (**E**) | Use |
|---|---|---|
| pixel program scratch | `0x2fce60`, `0xf0` bytes | every draw routine stores a `D3DPIXELSHADERDEF` here field by field, as immediates and a few computed words. The stores before a call to the setter are the combiner program |
| set pixel program | `0x7e5d0` (takes the scratch in `eax`) | 57 call sites in 39 functions: the complete list of places a combiner program is chosen |
| set vertex program | `0x658d0` (index, vertex type, flag) | the index pushed last names the vertex program |
| vertex program table | `0x1f91e4`, 67 entries of 16 bytes (microcode, handle, size, 0) | the microcode is in `.rdata`; `shaders::vsh::Program::parse` and `vsh::disasm` read it |
| draw primitives | `0x66390` | the call after a program is set: one pass ends here |
| transparent draw | `0x66510` to `0x694b8`, type switch at `0x66974` | the per-group code below |
| API stubs | `0x62240` to `0x629b3` | one jump per public rasterizer routine (**S** in header order), reached through a pointer table; helps name the environment passes |
| D3D state | `D3DDevice_SetRenderState_*`, `SetTextureState_*` by library name | blend, cull, depth bias, address modes and filters around each pass |

The executable keeps its error strings, each naming the routine that
raises it, grouped by source file in `.data`. Nothing references them, so
they order the files but do not name an address.

A combiner program is read with `shaders::psh` (`PixelShaderDef`,
`psh::disasm`): input registers and mappings, the dot and mux flags, the
output shift and bias, the final combiner. The spec tool (slice 3) prints
both kinds for an address range.

## Per-family specification

Formulas are ours, in the order the executable evaluates them. `sat` is a
clamp to 0..1. Each lane completes its family's table from the addresses
before writing code; a row marked **S** is from the public tag definitions
or from research and is not yet read in the executable.

### Detail functions (shared)

| Function | Formula (`x` the colour, `d` the detail) | Neutral `n` |
|---|---|---|
| double biased multiply | `2 * x * d` | 0.5 |
| multiply | `x * d` | 1 |
| double biased add | `x + 2 * d - 1` | 0.5 |

A mask `m` weakens a detail to its neutral first: `d' = n * (1 - m) + d * m`
(**E** `0x6f3ae` to `0x6f3dd`, the model program's fourth combiner).

### `soso`, model

**E** combiner builder `0x6f340` (arguments: self-illumination colour,
change colour, detail mask choice, detail function, the detail-after-reflection
flag, the fog kind); callers `0x6f860` and `0x70110` (the model draw, API
stub `0x62960`); vertex program `0x0a`. Texture stages: base, detail,
multipurpose, reflection cube. `M` is the multipurpose texel in Xbox order,
`light` the vertex-lit diffuse, `tint` and `k` the specular colour and
alpha from the vertex stage.

| Step | Formula |
|---|---|
| 1 | `light = light + M.g * self_illumination_colour` |
| 2 | `light = light * (1 - M.b + M.b * change_colour)` |
| 3 | `refl = cube.rgb * tint`, `mask = M.r * k` |
| 4 | `d' =` masked detail by the tag's detail mask choice |
| 5, detail before reflection | `out = sat(detail(base, d')) * light + refl * mask` |
| 5, detail after reflection (flag set) | `out = detail(sat(base * light + refl * mask), d')` |
| 6, plain fog | `out = mix(out, fog_colour, f)` |
| 6, planar fog | `out = mix(out * c.a, c.rgb, f) + sat(c1 - f * c0)` |
| alpha | `base.a`, alpha test unless the tag says not |

| Detail mask choice | Mask |
|---|---|
| none | 1 |
| reflection mask, and its inverse | `M.r`, `1 - M.r` |
| self-illumination mask, and its inverse | `M.g`, `1 - M.g` |
| change-colour mask, and its inverse | `M.b`, `1 - M.b` |
| multipurpose alpha, and its inverse | `M.a`, `1 - M.a` |

A second model path, `0x7d490` (case 4 of the transparent switch, vertex
programs `0x0d` and `0x40`), draws a model shader queued as a transparent:
a plain pass, the model draw, then a reflection pass over a dot-product
texture chain. **S** which tags take it; the lane reads `0x7d490`.

### Multipurpose channel order

| Channel | Xbox (**E** `0x6f4d5` to `0x6f557`) | PC (**S**, public tag definition and research) |
|---|---|---|
| R | reflection (specular) mask | auxiliary: detail mask |
| G | self-illumination | self-illumination |
| B | change colour | reflection (specular) mask |
| A | auxiliary: the "multipurpose alpha" detail mask | change colour |

The Xbox executable has one order and reads no flag: the first combiner
splits the texel with two constant dot products and the later stages use
the parts as the table says. The flag "multipurpose map uses Xbox channel
order" is a later PC tag flag (**S** bit 6 of the `soso` flags). The
converter sets it on every Xbox-origin tag, and the family picks the order
from that one bit: set, the texel is used as stored; clear, it is
reordered `(b, g, a, r)` into Xbox order first.

### `schi` and `scex`, chicago

**E** `schi` is case 6 of the transparent switch: `0x679ec` to `0x68265`,
vertex program `0x18`, an eight-way switch at `0x68188` (**S** the
framebuffer blend function), the pixel program set at `0x6824c`. `scex`
has no Xbox code or tag; it draws with `schi`'s maths over its four-stage
map block (**S**, the PC tag definition).

| Part | Rule (**S** until read at the addresses above) |
|---|---|
| Maps | up to four, each with its own UV scale, offset, rotation and U, V, rotation animation; the first can be a cube map (reflection, object centred, viewer centred) or screen space, or scale with distance |
| Colour function, per map into the next | current, next map, multiply, double multiply, add, add signed, add signed doubled, add smooth, subtract, dot product, blend by current alpha, blend by next alpha and their inverses |
| Alpha function | the same list, on alpha |
| Flags | alpha tested, decal, two-sided, first map in screen space, draw before water, ignore effect, scale first map with distance, numeric |
| Extra layers | each a further shader drawn over the same triangles |
| Numeric | a counter selects digits by a UV offset (the weapon ammunition readouts) |

### `sotr`, transparent generic

**E** case 5: `0x6706e` to `0x679ec`, vertex program `0x18`, switch at
`0x67801`, sharing `schi`'s pixel program set. The stage validation and
combiner build is `0x64070` (called from `0x97a80`, **S** the tag's
post-load, and from `0x60560` and `0x606b0`), which is where a stage's inputs,
mappings and outputs become combiner words.

A generic shader is a register-combiner program written in a tag: up to
four maps and seven stages, each stage choosing A, B, C, D inputs with
mappings for colour and for alpha, an output function (multiply or dot
product), AB, CD and sum or mux destinations, an output mapping, and two
constants with animation sources.

The port is `h1::generic::combiners(&Generic) -> shaders::psh::PixelShaderDef`,
a hand-written Rust twin of `0x64070`, and the fragment comes from
`shaders::psh::wgsl`, the combiner translator Halo 2's shaders use. The
tag's stages are data and the translator is ours. The stage enum values
and their combiner encodings are read at `0x64070` (**S** until then).
`0x64070` also refuses a stage that writes the fog register, or pairs a
dot product with a sum or a mux; the port keeps those as named errors.

### `swat`, water

**E** water draw `0x64f90` (case 7; four programs set; vertex programs
`0x14` and `0x17`); ripple build `0x64a20` (called from the draw; vertex
program `0x26`, four 2D maps, four combiners).

| Pass | Formula (**S**, research, until read at the addresses) |
|---|---|
| Ripple build, to a target | the four ripple layers unpacked to signed, mixed in pairs by the per-layer weights, repacked |
| Opacity | `alpha = mix(parallel.a, perpendicular.a, facing) * base.a`, or the base colour multiplied into the scene, by the flag |
| Reflection | the built ripple as a normal, rotated to world, `r = reflect(eye, n)`; `colour = mix(cube^8, cube, tint)` with `tint` and brightness between parallel and perpendicular by `facing` |

The ripple target is a small offscreen texture built once per frame per
water shader; it is a `FrameOp` of its own before the transparents.

### `spla`, plasma

**E** `0x6d4a0` (case 10), read whole: the draw routine, vertex program
`0x0f` (table entry 15), the four combiners it stores at `0x6d8e6` to
`0x6d996`. The tag's fields are the bytes it reads at `tag + 0x28 + esi`
(`h1_contract::shaders::plasma`); the reference maths is
`h1/reference/plasma.rs`, the WGSL `h1/plasma.wgsl`. Draws on objects.

| State (**E** `0x6d55c` to `0x6d6e5`) | Value |
|---|---|
| Blend | source alpha, one, add: colour times alpha added (`Blend::AlphaMultiplyAdd`); colour write mask without alpha |
| Depth | test less-equal, no write; no alpha test |
| Stages | two volume maps (texture mode project3D), wrapped on every axis, linear with linear mips |

Draw constants (**E** `0x6d726` to `0x6d8cc`; `time` is the float stored
once per frame at `0x80211`, taken as seconds **S**):

| Name | Value |
|---|---|
| intensity | `pow(function[intensity source - 1], intensity exponent)` for a source 1 to 4 and an object, else 1 |
| offset | `pow(function[offset source - 1], offset exponent) * offset scale`, 0 when under 0.0005 or with no source or object |
| tint | the object's change colour `[tint source - 1]` for a source 1 to 4 and an object, else white |
| `c[13]` | `((a - b).rgb * tint, (a.a - b.a) * intensity)` over the tag's two colours (alpha, red, green, blue each) |
| `c[14]` | `(b.rgb * tint, b.a * intensity)` |
| `c[15..17]` | rows of the first volume's coordinates: `(scale, 0, offset, k0.x)`, `(0, scale, 0, k0.y)`, `(0, 0, scale, k0.z)`, `k0 = time / period * velocity` of the first noise, 0 for a period of 0 |
| `c[18..20]` | the same from the second noise, with no offset |

The offset sits in `c[15].z`, so it also scales the first volume's `u` by
the model-space `z`; the family keeps it as the routine stores it.

Vertex stage (**E** program `0x0f`, 54 instructions), per vertex: the
two-node skin, `m = w * M[n0] + (1 - w) * M[n1]` over the palette's three
rows a node; `world = m * (position, 1)`, `normal = m.xyz * normal`
normalised; `facing = dot(normalize(eye - world), normal)`; the shell
`world + normal * offset` through the view; the volume coordinates
`dot(row.xyz, position) + row.w` of the **model-space** position; the
vertex colour `sat(c13 + facing * c14)`, so a back face has no alpha. The
program's last 15 instructions fade the alpha by constants the shared
transparent set-up writes (`c[8..11]`, a fog ramp pair); the family takes
Halo 2's fog factor `f` instead, per fragment, `fade = 1 - f` (**S**).

| Step (**E** the four combiners) | Formula |
|---|---|
| noise | `p1 = sat(a.b + 0.5 - b.b)`, `p2 = sat(b.a + 0.5 - a.a)`, `p = p1 < 0.5 ? p1 : p2`, `p = sat(4 * p * p)`; `a` the first volume's sample, `b` the second's |
| glow | `g = p < 0.5 ? 0 : (2 * p - 1)^2` |
| colour | `sat(p * colour.rgb + 0.5 * g) * p * p`, the final combiner's product `E * F = p * p` |
| alpha | `fade * colour.a` (stage 3: the vertex alpha times the fade) |

Tests: `native-render` `tests/h1_plasma.rs`. **S** that the time is
seconds and that `c[8..11]` are the fog pair; the colour `a` stands at
facing 1 and `a - b` at facing 0, as the arithmetic reads.

### `sgla`, glass

**E** case 8: `0x68274` to `0x68e88`; three programs set (`0x684f5`,
`0x68b02`, `0x68e68`); vertex programs `0x2e`, `0x2b`, `0x19`; reads the
reflection type at tag `+0x8a` first and leaves when a mirror has no
target.

| Pass | Blend | Formula (**S**, research) |
|---|---|---|
| Background tint | multiply | `a * (tint_map * tint) + (1 - a)` |
| Reflection (bumped cube, flat cube, mirror) | add | the `senv` reflection maths, masked by the bump map or the vertex alpha |
| Diffuse | alpha blend | `sat(2 * diffuse * detail) * (lightmap + light)` |
| Specular | add | `specular_map * detail`, by the view angle |

### `senv`, environment

**E** the environment routines `0x75640` to `0x78770`, those that set a
pixel program: `0x75780`, `0x75c10`, `0x76200`, `0x76780`, `0x769d0`,
`0x76d00`, `0x76f50`, `0x77480`, `0x77d80`, `0x77fe0`, `0x78770`. Texture
mode shapes seen: a bump map with dot-product reflection (bumped cube
reflection), three cube maps (flat reflection with normalisers), four 2D
maps (the diffuse textures). **S** which routine is which pass: the lane
names them from the API stub order and the pass table.

| Term | Formula (**S**, public tag definition and research) |
|---|---|
| `A`, normal type | `detail = mix(secondary, primary, secondary.a)`; `x = sat(f1(base, detail))`; `A = sat(f2(x, micro))` |
| `A`, blended | `detail = mix(primary, secondary, base.a)` (base alpha 0 is primary, 1 is secondary; **V** on Blood Gulch's ground, `shad.rs` `SENV_TYPE`), then as normal |
| `A`, blended base specular | as blended, the base alpha also the specular mask |
| `L` | `lightmap * material_colour * bump`, `bump = mix(1, sat(dot(n_bump, incident)), accuracy)`, plus self-illumination |
| self-illumination | `primary * map.r + secondary * map.g + plasma(map.b, map.a)`, each colour animated by its function |
| `R`, bumped or flat cube | `f = dot(n, eye)^2`; `tint = mix(parallel, perpendicular, f)`; `R = mix(cube^8, cube, tint.rgb) * tint.a * mask` |
| `S` | the same shape from the incident direction: `sat(dot(reflect, incident))^8 * colour` |
| alpha test | base alpha, by the flag |

### `smet`, meter

**E** case 9: `0x68e88` to `0x693de`, vertex program `0x16`, one program
set at `0x693ba`, the map on stage 0 with alpha kill on (`0x6929c`).
Until slice 11 a meter converts to a `shad` on a pass, stem and instance
of its own, written from this draw (`h1convert::shad::program::meter`;
the store's `halo1\<path>.spas`, `.stem` and `.shad`, `shad::to_store`;
a model's, `h1objects` `model_effect_shader`). No retail stem draws it.

| Part | Rule (**E**) |
|---|---|
| Map | blue is the threshold, alpha the shape (**V** the disc's `heat gauge`, `pp display`, `meter speedometer`: grey ramps in RGB, alpha 0 or 1) |
| Value | a texel shows the meter where its blue is under the value (`t.b + ½ − value`, muxed at stage 3) |
| Colour | `lerp(min, max, t.b × 8 / max(8 × gradient, 1))` (`0x68f8e`, `[0x1f0ab0]` = 8); the flash colour added (subtracted when negative) where blue is within an eighth under the flash extension (stage 0 `4 (extension − t)`, stage 1 `1 − 2 r0.b`); the background colour elsewhere; all times the map's alpha |
| Blend | `src × meter brightness + dst × tint` (`CONSTANTALPHA`, `CONSTANTCOLOR`, `0x6919a`..`0x691f0`); tint mode 2: `src × tint × brightness + dst × src alpha`, alpha the meter's or the background's transparency. RGB writes, no depth writes |
| Sources | meter brightness, flash brightness, value, gradient, flash extension, each the object's A to D output; none reads 1 |
| Flags | two-sided (cull), flash negative, tint mode 2, unfiltered (point sampling); the decal bit is not read by the draw |

The conversion animates the value and the flash extension (`a_out` to
`d_out`, the converted object's outputs) and refuses a meter brightness,
flash brightness or gradient source by name: none of the disc's meters
sets one.

## PC and Xbox differences

Research only. The PC port's shaders differ from the Xbox's; a PC
reconstruction is evidence for a formula's shape and never the authority.

| Subject | PC | Xbox (what we build) |
|---|---|---|
| `sotr` | absent, its tags converted to chicago | present, a combiner program per tag |
| `scex` | present | absent |
| Type numbering | `scex` is 7, water 8, glass 9, meter 10, plasma 11 | water 7, glass 8, meter 9, plasma 10 |
| Multipurpose order | R auxiliary, G self-illumination, B reflection, A change colour | R reflection, G self-illumination, B change colour, A auxiliary |
| Detail after reflection | reversed | the builder's argument set means after (**E** `0x6f3e3`); **S** that the caller passes the tag flag unchanged |
| Bumped cube reflection | no tint, brightness ignores the angle | tinted between parallel and perpendicular |
| Bump lighting | only near dynamic lights | always, from the lightmap's incident direction |
| Glass bumped reflection | wrong cube map | the shader's own |
| Water ripple mips | reversed | as authored |
| Chicago multiply and double multiply | broken on some decals | work |
| Meter | no flash when drained, wrong blend | flash and blend as authored |
| Plasma | wrong on some hardware | as authored |
| `senv` on a model | specular not masked | masked |

## Checks

| Check | How | Shows |
|---|---|---|
| Reference maths | `cargo xtask test -p native-render h1_` on invented texels and invented tags | each formula table above, row by row (**Test**) |
| WGSL against reference | the GPU test pattern of `crates/formats/shaders/tests/gpu.rs`: render a grid of inputs, compare with the Rust reference | the shader is the reference |
| Layouts | `cargo xtask test -p h1-contract shaders` on invented bytes; an `#[ignore]` disc test reads every shader tag of every map and expects no refusal | field offsets and enum ranges (**V**) |
| Combiner oracle | `#[ignore]`, needs the owner's XBE: run a leaf combiner builder (`0x6f340`) in `ir::interp` up to its call to the setter, read the scratch program, run `shaders::psh::interp` on a grid and compare with the reference | the reference is the executable's arithmetic (**V**) |
| One shader | Studio `shader.preview {tag, shape, time, out}` accepts the nine groups; answers `passes_drawn`, `refusals`, `covered` | a lane's render of each tag it touched |
| One object | Studio `model.render {tag, view, out}` | `soso`, `spla`, `smet` on the objects that carry them |
| A level view | Studio `view.snapshot {camera, out}`, `view.stats` (per-material family and blend, `parts_refused`) | `senv`, water, glass in place, with lightmaps and fog |
| Health | `check.run {what: "models"}` and a new area `shaders`: every H1 material of the open map has a look, no gap logged | nothing draws on the placeholder |
| Running game | `h2 agent`, `pair.preview` from Studio | the owner's view, in the bay and on a level |

A family lane's report attaches the render paths, the `check.run` output
and the `shader.preview` answers
([Studio content skill](../../../.claude/skills/h2-studio-content/SKILL.md),
[agent-api.md](../../apps/studio/agent-api/agent-api.md)).

## Rules and limits

- No Halo 1 code in the game: no lifted routine, no microcode, no combiner
  word. The combiner oracle runs only in an ignored test on the owner's
  disc.
- No game data in git: no bytes, strings or tables of the executable or
  the tags. Addresses and offsets only.
- Research sources are read, never copied. The PC shader reconstruction
  consulted is GPL-3.0; no line of it is in this repository, and a formula
  taken from it is marked **S** until the executable confirms it. No
  leak-derived source is used.
- No quiet fallback: a family not yet built draws the placeholder (base
  map times lightmap or vertex light) and logs once per group; a tag the
  reader refuses is a named error for its key.
- A material is Halo 1's by its tag group alone. A Halo 2 tag never takes
  the H1 path and an H1 tag never takes the translated one, in either
  sandbox.

## Not verified

- Which environment routine is which pass, and every **S** row above.
- What sim code reads a material's shader as a `shad` (sound material
  lookups, effects on impact, decal placement). The render's reads are
  guarded ("Objects in the frame"); a level whose materials name H1 groups
  is booted to find the sim's.
- That the map build lays a stored as-is tag out in a Halo 2 map (its
  12-byte block fields and 16-byte references): the tree holds them and
  the closure follows them, but no level names a native group yet.
- What the root's bytes of each group are, past the fields the layout
  reads: each family slice names the ones it needs.
- The `scex` maths: no Xbox reference exists for it.
- The object lighting mapping (Halo 2's record to Halo 1's two distant
  lights) against a Halo 1 capture.
- Mirror reflection types, drawn as flat cube maps.
- Whether the transparent-queue model path (`0x7d490`) is reached by any
  disc tag.

## Owner's decisions

| Topic | Decision |
|---|---|
| `scex` | built on `schi`'s maths, so Custom Edition maps keep their look |
| Oracle | an ignored, disc-only test may run a Halo 1 combiner builder in `ir::interp`; nothing ships from it |
| `sotr` | a hand-written Rust twin of the builder emitting a `PixelShaderDef` through `shaders::psh::wgsl` is a hand port |
| Fog | Halo 2's fog, dynamic lights and shadows on Halo 1 surfaces: Halo 2 has the same atmospheric and planar fog at higher fidelity |
| Mirrors | follow the Reflections setting ("Sorting and transparency") |

## Related

[native-renderer.md](native-renderer.md),
[native-world-materials.md](world/native-world-materials.md),
[native-transparents.md](world/native-transparents.md),
[native-water-fog.md](world/native-water-fog.md),
[native-objects-programs.md](objects/native-objects-programs.md),
[asset-store.md](../../tools/h1/asset-store.md),
[shaders.md](../../formats/shaders/shaders.md).

## Slices

Each slice is one lane. A family slice reads its addresses, completes its
table above (**S** to **E**), writes the reference, the WGSL and the
tests, moves its group to `NATIVE_GROUPS`, deletes that group's conversion
code and its row of losses in the Halo 1 docs, and attaches Studio renders.

| # | Slice | Needs | Runs with |
|---|---|---|---|
| 1 | Foundation | - | 2, 3 |
| 2 | Layouts and store | - | 1, 3 |
| 3 | Spec tool and oracle | - | 1, 2 |
| 4 | `schi` and `scex` | 1, 2 | 5 |
| 5 | `sotr` | 1, 2, 3 | 4 |
| 6 | `swat` | 1, 2 | 7 |
| 7 | `spla` | 1, 2 | 6 |
| 8 | `soso` | 1, 2, 3 | 9 |
| 9 | `sgla` | 1, 2 | 8 |
| 10 | `senv` | 1, 2 | 11 |
| 11 | `smet` | 1, 2 | 10 |
| 12 | Sweep | 4 to 11 | - |

### 1. Foundation

- **Files:** `crates/formats/tags/src/material.rs` (`Drawn::Halo1`, `H1Group`),
  `crates/rewrites/native-render/src/h1/{mod,look,blend,pipeline}.rs`,
  `h1/common.wgsl`, `h1/placeholder.wgsl`,
  `crates/extensions/game-render/src/native_world_glue.rs`
  (`material_programs`), `crates/rewrites/native-render/src/object_program.rs`,
  Studio's `shader.preview` and `view.stats` for the nine groups, `check.run`
  area `shaders`.
- **Does:** the group switch, `H1Look` and its pipeline cache, the eight
  blend states and the fade, fog and vertex unpack in `common.wgsl`, the
  transparent list entry, the placeholder look with its once-per-group log.
- **Built:** `Drawn` and `H1Group` in `tags::material` (`drawn_shader` is
  unchanged and refuses a Halo 1 group); `h1/{mod,look,blend,pipeline,world}.rs`
  with `common.wgsl` (unpack, fog ramp and mix, fade) and
  `placeholder.wgsl` (the view epilogue, W-buffer depth, base map times
  lightmap page, fog on a transparent); `material_programs` records an
  `H1Look` per H1 material and accepts its cluster parts, which draw in the
  world pass through `ProgramSet::install_h1`; the placeholder logs once
  per group. The base map is white until slice 2's reader names it
  (`H1Look.bitmaps` is empty), the fog colour is black (**S**), and a
  part without a lightmap page draws unlit. `object_program::h1_look` and
  `H1Look::transparent_entry` give an object material its look and
  transparent-list entry; the frame draws the part ("Objects in the frame").
  Studio: `shader.preview`, `view.stats` and `check.run` area `shaders`.
  Tests: `tags` `h1_foundation_*` (group switch), `native-render`
  `tests/h1_foundation.rs` (looks, slot, sort class, blend table, fade,
  WGSL validation, pipeline cache) and `tests/h1_world.rs` (a part drawn
  through the world binding on a headless device, the view block, the
  transparent entries, the object look), `scenario-edit` `h1_look`,
  `studio` `the_shaders_area_and_view_stats_answer_for_the_nine_groups`.
- **Not built:** a placement of an H1 material in the world
  pass, a sorted transparent in the world (a world part of a transparent
  group draws in its batch order, unsorted, until a family slice puts the
  world's transparents in the list), the planar mirror and relit or sun
  variants of a batch, and a `shader.preview` picture.
- **Accept:** `cargo xtask test -p tags -p native-render h1_foundation` on
  an invented map whose materials name each of the nine groups: every part
  gets a look, the slot and blend match the table, a Halo 2 material is
  untouched (byte-equal `MaterialProgram`). `shader.preview` answers for an
  H1 group. Boot check, run by the coordinator on the lab Mac (not run by
  the lane): `h2 run` an invented or converted map whose materials name H1
  groups, `view.stats` and `check.run {what: "shaders"}` through Studio,
  and `h2 agent` `native.stats`: a cluster part of each group draws
  (`halo 1 <group>` in the once-log, not in `parts_refused`), a placement
  and an object are refused by name, and the log has no guest fault.

### 2. Layouts and store

- **Files:** `crates/formats/h1-contract/src/shaders/{mod,environment,model,chicago,generic,water,glass,meter,plasma,tests}.rs`,
  `crates/formats/h1-contract/tests/disc.rs`,
  `crates/tools/h1convert/src/h1_shaders.rs` (`to_store`, `as_is`,
  `NATIVE_GROUPS`, `spla` once slice 7 lands), `crates/tools/h1convert/src/store.rs`,
  `crates/tools/h1convert/src/textures.rs`,
  `crates/tools/h1-assets/src/store.rs` (`shader_key`),
  `crates/tools/h1convert/tests/h1_shaders.rs`, `docs/tools/h1/asset-store.md`
  ("Assets into the store"). No schema entry in `tags::repo`: the tree
  carries the blocks and references ("Halo 1 shader tags in the store").
- **Does:** one reader per group replacing the offset constants in
  `shad.rs`, `sky_shaders.rs` (and its `draws_nothing`), `textures.rs`
  (`h1_maps_of`, `scales_from`) and `halo1_art.rs`, which read through it;
  the as-is store entry with the origin bit and the zeroed type word;
  model and structure materials name the as-is key for a group in
  `NATIVE_GROUPS`.
- **Built:** all of it. `NATIVE_GROUPS` lists only `spla` (slice 7); the as-is path is tested by passing the list.
  Other groups keep converting to a `shad`. Elsewhere unchanged:
  `h1_maps_of` reads `schi` and `sotr` through the maps block (the same
  field as before unless the shader has an extra layer) and refuses a tag
  the reader refuses.
- **Accept:** `cargo xtask test -p h1-contract -E 'test(shaders)'` and
  `cargo xtask test -p h1convert -E 'test(h1_shaders)'` on invented tags: a
  round trip keeps every byte but the two named changes, the closure
  reaches each bitmap and extra layer, a refused tag is a named error, a
  listed group moves its model, structure and script keys. The ignored disc
  tests (`cargo xtask test -p h1-contract --disc -E 'test(shader)'`, with
  `H1_CE_DIR` for the Custom Edition maps) read every shader tag with no
  refusal and find no reference or block the layouts do not name.

### 3. Spec tool and oracle

- **Files:** `h2 h1 xbe-shaders <xbe> [--vertex N] [--pixel <from> <to>]`,
  `crates/rewrites/sim-h1/tests/h1_oracle.rs`,
  `docs/tools/h1/assets/` (one reference page for the command).
- **Does:** prints a vertex program of the table through `shaders::vsh::disasm`,
  and the scratch-program stores of an address range decoded through
  `shaders::psh`; the ignored oracle test for a leaf builder.
- **Accept:** on the owner's disc the command prints all 67 vertex programs
  and the model builder's program; the oracle test passes for `0x6f340`
  against a hand-typed copy of the `soso` table. Without the disc both
  pass with a notice.

### 4. `schi` and `scex`

- **Files:** `h1/chicago.wgsl`, `h1/chicago.rs`, `h1/reference/chicago.rs`,
  `tests/h1_chicago.rs`; deletes the chicago chain in `shad.rs` and the
  `schi` half of `sky_shaders.rs`.
- **Accept:** every colour and alpha function, blend, fade mode and
  first-map type has a reference test; the WGSL matches the reference;
  `shader.preview` of a teleporter cone, a light shaft and a sky layer
  shader at two times shows the animation; a CE map's `scex` draws.

### 5. `sotr`

- **Files:** `h1/generic.rs` (`combiners`), `tests/h1_generic.rs`; deletes
  the `sotr` stage reads, the plasma recognition and the brightness masks
  in `shad.rs`, the `sotr` half of `sky_shaders.rs`.
- **Accept:** each stage input, mapping, output function and destination
  has a test against `shaders::psh::interp`; the three refusals are named
  errors; the ignored disc test builds a program for every `sotr` of the
  disc; `shader.preview` of a shield and a hologram shader.

### 6. `swat`

- **Files:** `h1/water.wgsl`, `h1/water_ripple.wgsl`, `h1/water.rs`,
  `h1/reference/water.rs`, `tests/h1_water.rs`; deletes `swat_water`.
- **Accept:** ripple build, opacity and reflection match the reference;
  the ripple target is built once per shader per frame (`view.stats`);
  `view.snapshot` of a level with water at two times.

### 7. `spla`

- **Files:** `h1/plasma.wgsl`, `h1/plasma.rs`, `h1/reference/plasma.rs`,
  `tests/h1_plasma.rs`, `h1/object.rs`; deletes the `spla` arm of
  `read_h1_maps`; `spla` is in `NATIVE_GROUPS`.
- **Built:** reference, WGSL, look, the object vertex and part binding, and
  GPU-vs-reference draws on a headless device; the frame draws a world
  object's plasma part (`h1::objects`, `tests/h1_objects.rs`). Not built:
  the object's functions and change colours (it draws with none), and
  Studio's `model.render`, which has no family pass, so the render of a
  model with a `shield plasma` shader at two times waits for it.
- **Accept:** the noise curve and colour match the reference;
  `model.render` of an object carrying a plasma shader at two times.

### 8. `soso`

- **Files:** `h1/model.wgsl`, `h1/model.rs`, `h1/reference/model.rs`,
  `tests/h1_model.rs`; deletes `soso_*`, the reflection marker and its
  reader in `h1_cinematics.rs`.
- **Accept:** the step table and both channel orders have reference tests;
  the oracle test of slice 3 passes against `reference::model`;
  `model.render` of a biped (change colour, self-illumination), a weapon
  (reflection, detail mask) and a cut-out scenery model; the transparent
  model path is read and either built or shown unreachable.

### 9. `sgla`

- **Files:** `h1/glass.wgsl`, `h1/glass.rs`, `h1/reference/glass.rs`,
  `tests/h1_glass.rs`; deletes the `sgla` arm and the glass vertex template.
- **Accept:** each pass and its blend has a reference test; a batch draws
  its passes in order; `shader.preview` and a `view.snapshot` through a
  window.

### 10. `senv`

- **Files:** `h1/environment.wgsl`, `h1/environment.rs`,
  `h1/reference/environment.rs`, `tests/h1_environment.rs`; deletes
  `senv_blend`, `senv_reflection`, the terrain detail program and
  `textureless_layout`'s `senv` arm (its defaults move to the look).
- **Accept:** the three types, nine detail function pairs, bump
  attenuation, self-illumination, both cube reflection types and the alpha
  test have reference tests; the light and shadow layers take the look's
  albedo and normal; `view.snapshot` of an outdoor ground (blended), an
  indoor wall (bumped, reflective) and a lit panel (self-illumination).

### 11. `smet`

- **Files:** `h1/meter.wgsl`, `h1/meter.rs`, `h1/reference/meter.rs`,
  `tests/h1_meter.rs`; deletes `h1convert::shad::program::meter`.
- **Accept:** threshold, gradient, flash and each flag have reference
  tests; `model.render` of a first-person weapon with a gauge at three
  values.

### 12. Sweep

- **Files:** `crates/tools/h1convert/src/{shad.rs,sky_shaders.rs,textures.rs}`,
  `shad/{program,detail}.rs`, `h1/placeholder.wgsl`, the Halo 1 docs.
- **Accept:** no Halo 1 group reaches `shad::to_store`; `NATIVE_GROUPS` and
  the placeholder are gone; a fresh import of the disc stores no
  `halo1\...shad`; `python3 scripts/docs-check.py` is clean on the pages
  touched.
