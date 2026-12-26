# Halo 1's shaders, native

Status: slices 1 (foundation), 2 (layouts and store) and 7 (`spla`) are built; every other group is converted to a Halo 2 `shad` (`h1_shaders.rs`, `NATIVE_GROUPS`). "Slices" is the build order; "What's left" lists the open gaps.
Code: `crates/games/h1-render/src/` (the family), `crates/games/h1-contract/src/shaders/` (tag layouts), `crates/games/h1-convert/src/h1_shaders.rs` (store entry). Tests: `crates/games/h1-render/tests/h1_*.rs`, `crates/games/h1-contract/src/shaders/tests.rs`.
Switch: none.

```text
 halo1.iso / CE map                    tag store                         native renderer
 senv soso schi scex sotr  ─ import ─► halo1\<path>.<h1 group>  ─ build ─► material names an H1 group
 swat sgla smet spla         as-is     (Halo 1's bytes, refs keyed)        │
                                                                           ▼
                             tags_material::drawn_shader ── H1 group ──► h1::look ─► hand-written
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

`scex` is a PC group from Custom Edition maps only; the family dispatches on the tag group and never reads the Xbox type word at `+0x24` (**V** `h1-contract/tests/disc.rs` over every disc and CE shader tag; **E** `0x66974` switches on it, cases 1 to 10). Each group has one module of `h1_contract::shaders`; a block's elements follow the root in field order, so read a map's bitmap through the block, never by a fixed offset. Type-word evidence, the offset table of blocks and references per group: [reference](notes/2026-12-05-h1-shaders-reference.md#the-nine-groups).

## Where the family plugs in

```text
 mesh part ─► material ─► shader tag
                             │ tags_material::ShaderLibrary::drawn
              ┌──────────────┴───────────────┐
  Drawn::Translated(DrawnShader)       Drawn::Halo1 { group, tag }
              │                               │ h1_contract::shaders::<Group>::read
        look::implementation_look             │ h1::look::look(group, tag, origin) -> H1Look
        program::compile (NV2A -> WGSL)       │ h1::pipeline::build(H1Look.key), PipelineCache
              └──────────────┬───────────────┘
                 one batch list per slot, one sort, one frame graph
```

One typed reader per group (`crates/games/h1-contract/src/shaders/`) feeds `h1::look` (`H1Look`: family, pass state, slot, sort class, bitmaps by role, uniform block), the reference maths in `h1/reference/<family>.rs` and one WGSL pair per family. The only place a group is tested is `ShaderLibrary::drawn` (`crates/formats/tags-material/src/lib.rs`). `native_world_glue.rs` builds an `H1Look` where it would build a `MaterialProgram`; `ProgramSet::install_h1` installs it; the fragment stage stores the W-buffer depth so H1 and H2 parts depth-test each other. Objects go through `object_program.rs` (`h1_look`) and `h1/object.rs`; Studio answers `shader.preview` with the look. Every piece with its file and role: [reference](notes/2026-12-05-h1-shaders-reference.md#where-the-family-plugs-in).

The world pass's batch and pipeline hooks (`ProgramSet::family_batch`, `family_pipelines`) are shared with Halo 3's family ([materials.md](../../games/h3/materials.md)).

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

A record that carries a shader override in the main walk (a variant overlay:
the shield impact and the overshield, [native-objects.md](objects/native-objects.md))
does not hand its family parts over: the override is a Halo 2 `shad`, so the
part takes an item with the override's shader and Halo 2's layers draw it
(`first_person_items::record_loop`). The family draws the base record.

**No Halo 1 tag reaches a `shad` read.** A native part is marked by tag group (`native_objects_glue::is_family`, `ShaderLibrary::drawn`; Halo 3's stored shaders take the same path, [materials.md](../../games/h3/materials.md), "Object materials") and leaves the item walk before any shader read: load builds an `H1Look` and uploads the part to the map's `H1Objects`; opaque draws are one `ObjectStage` after layer 3 and transparent draws are `SortedH1` entries in layer 15's list, cut where one falls. Test: `a_native_familys_part_is_handed_over_without_reading_its_shader`. The step table (load, walk, opaque, transparent, draw) and the readers avoided: [reference](notes/2026-12-05-h1-shaders-reference.md#objects-in-the-frame).

The opaque model pass reads the level atmosphere once per view
(`native_render::surface_fog::current`). Its frame group binds those seven
rows and the draw walk’s camera position at binding 1.

`h1-render/src/object_fog.wgsl` computes extinction and inscattering at
each skinned world vertex. The fragment decodes screen colour into exposed
linear light, applies the interpolated extinction and inscattering, then
encodes the result with the same curve as the terrain. Alpha and W-buffer
depth pass through unchanged. With no
atmosphere the surface colour passes through.

First-person and sorted draws never ask for the atmosphere. World batches
and transparent parts keep their original view binding and fog rules.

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

`L` takes the level's lightmap pages through `Stage::Lightmap`'s binding (`world::LightmapKey`); a part with no lightmap takes the model lighting instead. Halo 1 lights a model in its vertex program (**E** index `0x0a`); the family's vertex stage does the same sum from Halo 2's object lighting record (`look::object_lighting_input`). The level carries Halo 2 fog converted from Halo 1's ([sky.md](../../games/h1/assets/sky.md)): `common.wgsl` reads the ramps from the fog registers and mixes last with `h1_fog`.

Structure parts use `world::WorldVertex`, objects `h1::object::ObjectVertex`. Bindings, formulas and layouts: [reference](notes/2026-12-05-h1-shaders-reference.md#lightmaps-model-lighting-fog-vertices).

### Radiosity emitters

Every Halo 1 shader starts with its radiosity properties
(`h1_contract::shaders::Radiosity`, the first `0x28` bytes): flags `+0x00`,
detail level `+0x02`, power `+0x04`, emitted colour `+0x08`, tint `+0x14`.
Halo 1's bake took a surface with power above zero as an area emitter: its
lamps. Lighting Dynamic reads no Halo 1 tag, so the converter writes the
emitter into the Halo 2 input it already reads, the `shad +0x0c` parameter
element:

| Halo 1 | `shad` parameter | Value |
|---|---|---|
| emitted colour | `self_illum_color` | as authored, each channel at least 0 |
| power | `lightmap_emission` | power times 0.5 (`RADIOSITY_PAGE_SCALE`: the converted page holds half Halo 1's light, `h1_assets::bitmaps::atlas::to_halo2_light`) |

`h1_convert::shad::radiosity_emission` reads it for every shader that goes
through `shad::bindings` (no list of maps), and `Library::record_on_stem`
writes it (`write_emission`); the postprocess the draw reads is unchanged.

Halo 1's lamps are mostly transparent strips: on the multiplayer maps
every emitter is a `sotr` over `lights small strips` or the like, and
Hang 'Em High has one, `levels\test\hangemhigh\shaders\hangemhigh blue
light` (power 100, colour 0.604 0.800 0.894). The campaign adds `senv`
panels (a10's `flourescent`, 80). `cargo xtask probe h1-emitters [map]`
lists them off the disc.

The probe volume traces the opaque structure and
the transparent parts with an explicit `lightmap_emission`
(`gi_volume::glowing_transparents`), so a lamp strip lights the probes and
its light is occluded by the level's geometry. Halo 1's bake held its
lamps faintly (Hang 'Em High's page is no brighter by its strips than
elsewhere), so the page-mixed stage keeps the traced light where the page
holds less ([dynamic-cluster-light.md](lighting/dynamic-cluster-light.md),
"Emissive past the page"). The volume has grids only in
clusters under openness 0.8, so a lamp in an open cluster lights through
the glow lights alone, which compact patches cast (unshadowed spheres of
at most 6 units; [glow-lights.md](lighting/glow-lights.md)).

A `senv` that draws its own self-illumination map (`+0x254`, through the
illumination program) with an on colour above zero emits too, though its
radiosity power is 0 and Halo 1's bake took no light from it
(`shad::self_illumination_emission`). Hang 'Em High's glowing floor
panels, `levels\b30\shaders\metal panels generator` (map `metal panels
generator glow`, plasma on 0.776 1 0.973), are one.

| Halo 1 | `shad` parameter | Value |
|---|---|---|
| the three ramps' on colours (`+0x19c` primary, `+0x1d8` secondary, `+0x214` plasma; `SELF_ILLUMINATION_ON`) | `self_illum_color` | the brightest of each channel |
| the map's lit texels (a channel at 20%, the glow patches' test) | `lightmap_emission` | their brightest channel's mean (`lit_brightness`) times 0.5, spread over the whole surface |

The map's channels mask the ramps rather than colour the light, so no
`self_illum_map` is named. A base-less `senv` (monitor glow), an
alpha-tested one and one on the detail program draw without the
illumination program and emit nothing. Every other shader with power 0
writes `lightmap_emission` 0, an additive one too (retail's
`one_add_illum` instances hold 1): it glows on screen and lights no probe.
`probe h1-emitters --all` prints each `senv`'s self-illumination map and
the words before it.

Tests: `h1_convert::shad::tests::a_radiosity_emitter_converts_to_the_shads_lightmap_emission`,
`a_self_illuminated_senv_emits_its_drawn_glow_where_it_draws_its_map`;
on the disc `shad_rebuild::hangemhighs_blue_light_carries_its_radiosity_emission`,
`shad_rebuild::hangemhighs_generator_panels_glow_as_they_draw`
and `store::hangemhighs_lamp_shad_is_stored_with_its_emission`;
`native_render::level_world::gi_volume::tests::a_glowing_transparent_strip_is_traced_and_plain_glass_is_not`;
the census of converted Hang 'Em High by day and at night,
`game_render::native_world_glue::census::tests::hangemhighs_blue_lamp_lights_its_probes`.

The 0.5 is **S**: how Halo 1's bake scaled power into its pages is not read.
Glass (`program::glass::clear_instance`) and the as-is groups (`spla`) carry
no emitter.

## Halo 1 shader tags in the store

A shader of a group in `h1_convert::h1_shaders::NATIVE_GROUPS` (now
`[Plasma]`) is stored as Halo 1's tag bytes, field for field, under
`halo1\<path>.<h1 group>`; the old route stored a Halo 2 `shad` on a retail
`stem` under `halo1\<path>.shad`. Block fields keep Halo 1's 12 bytes (count,
address, one word) as a `Value::Block` at the count; references keep its 16
(group, name address, name length, id) as `Ref(halo1\<path>.<group>)` at the
id word, naming a `bitm`, a `lens` or, in an extra layer, another shader.

`h1_convert::h1_shaders::to_store` reads the tag, checks it with the
`h1_contract::shaders` reader (a tag the reader refuses is a named error for
its key), keeps the root and each block's elements, points each reference
at its store key and zeroes name addresses and lengths. The tag tree's own
fields lay out blocks and references, so `tags::repo::closure` follows them
and the build relocates them with no schema entry
(`crates/games/h1-convert/tests/h1_shaders.rs`). It changes two things:

1. **Origin bit.** A `soso` from an Xbox map gets
   `h1_contract::shaders::model::XBOX_CHANNEL_ORDER` set ("Multipurpose
   channel order"); a CE tag keeps its flag.
2. **Type word.** `+0x24` is zeroed (`Group::xbox_type` and `ce_type`
   differ; nothing reads it).

Adding a group to `NATIVE_GROUPS` is the only converter-side step of a family slice; the readers that name it are `h1_convert::store::h2_group_in`, `h1_assets::store::shader_key`, `h1_convert::textures::plan` and `h1-campaign` `reference_group`. `h1-objects` builds its own shader tags (weapon HUD, effects) as Halo 2 `shad` and keeps that key until a family slice needs them as Halo 1's.

### What the converter stops doing

A group's family slice moves it to the as-is route and deletes its conversion code in `h1-convert` (the stem choice and detail recipes in `shad.rs`, `sky_shaders.rs`' recipes, `textures.rs`' model template and the non-native branch of `plan` and `install`). Kept: `textures::drop_no_draw_meshes`, the bitmap conversion and `textureless_layout`'s facts as the family's defaults. The old route's losses ([campaign.md](../../games/h1/campaign/campaign.md), [multiplayer-sandbox.md](../../games/h1/multiplayer/multiplayer-sandbox.md)) end with their group's slice. The reader table and the deleted symbols by name: [reference](notes/2026-12-05-h1-shaders-reference.md#halo-1-shader-tags-in-the-store).

## Reading the executable

Halo 1's `default.xbe` is the specification. Take it off the disc with
`h2 extract-xbe disc/halo1.iso <scratch>/h1.xbe` (never `disc/default.xbe`,
which is Halo 2's), then `h2 analyze <xbe> --functions <file>`,
`h2 symbols <xbe> --list --no-xcheck` (XDK D3D 3911 names) and
`h2 disasm <xbe> <addr> <count>`. `h2 graph` is not usable: its cache holds
Halo 2's graph.

The anchors (pixel program scratch `0x2fce60`, set pixel program `0x7e5d0`, set vertex program `0x658d0`, vertex program table `0x1f91e4`, draw primitives `0x66390`, the transparent draw `0x66510` to `0x694b8` with its switch at `0x66974`, API stubs `0x62240` to `0x629b3`): [reference](notes/2026-12-05-h1-shaders-reference.md#reading-the-executable).

Combiner programs read with `shaders::psh` (`PixelShaderDef`, `psh::disasm`).
D3D state (blend, cull, bias, address modes) is in `SetRenderState_*` and
`SetTextureState_*` calls around each pass.

## Per-family specification

Formulas are ours, in the order the executable evaluates them; `sat` clamps
to 0..1. A row marked **S** is from public tag definitions or research and
is not yet read in the executable.

### Detail functions (shared)

Three functions (double biased multiply `2 * x * d`, multiply, double biased add), each weakened by a mask to its neutral (**E** `0x6f3ae` to `0x6f3dd`): [reference](notes/2026-12-05-h1-shaders-reference.md#detail-functions-shared).

### `soso`, model

**E** combiner builder `0x6f340`, callers `0x6f860` and `0x70110`, vertex program `0x0a`; six steps (self-illumination, change colour, reflection, masked detail, fog). The multipurpose texel is read in Xbox channel order: the converter sets the tag flag "multipurpose map uses Xbox channel order" on every Xbox-origin tag and the family reorders `(b, g, a, r)` when it is clear. Step table, the second path `0x7d490` and the channel order table: [reference](notes/2026-12-05-h1-shaders-reference.md#soso-model), [Multipurpose channel order](notes/2026-12-05-h1-shaders-reference.md#multipurpose-channel-order).

### `schi`, `scex`, `sotr`, `swat`

**E** `schi` is case 6 (`0x679ec` to `0x68265`), `sotr` case 5 (`0x6706e` to `0x679ec`, combiner build `0x64070`), `swat` case 7 (water draw `0x64f90`, ripple build `0x64a20`); `scex` has no Xbox code and draws with `schi`'s maths. The remaining rules are **S**. Per-group rules: [reference](notes/2026-12-05-h1-shaders-reference.md#schi-and-scex-chicago).

**Shoreline foam.** `h1-convert/src/shad/program/waves.rs` recognizes the two
`sotr` combiner stages used on b30 by their operations (E `0x62d14..0x62fbf`).
The level stores a generated `vrtx`, `spas`, `stem` and `shad` with the structure.
This transparent pass draws over the [water](water.md) on layer 15 with source-alpha
blending and read-only depth.

| Texture stage | b30 transform | Contribution |
|---|---|---|
| 0 | static | shoreline mask, luminance and alpha |
| 1 | U period 14 s, V period −200 s | foam |
| 2 | U period 19 s, V period 200 s, V offset 0.5 | same foam image, independent UVs |
| 3 | 18 repeats on both axes, U period 4 s | colour detail |

The first stage computes `saturate(mask × (foam1 + foam2))` in RGBA.
The second multiplies RGB by the detail texture, leaving alpha intact.
`b30_waves_install_four_uvs_and_a_transparent_pass` checks the material and
`waves_mask_and_foam_control_opacity_independently_of_detail` checks the combiner output.

Under Dynamic lighting the masked stream, waterfall and shoreline templates
multiply their final RGB by the live sky’s mean tint. The animated masks
retain their opacity. `h1-render::register` identifies the templates and
`native_render::layers_load` reserves the final combiner’s C0 for the tint.
The authored sun and Retail lighting use a multiplier of one.

### `spla`, plasma

**E** `0x6d4a0` (case 10): vertex program `0x0f`, four combiners stored at `0x6d8e6` to `0x6d996`; reference maths `h1/reference/plasma.rs`, WGSL `h1/plasma.wgsl`, draws on objects. Blend source alpha, one, add (`Blend::AlphaMultiplyAdd`); depth test less-equal, no write; two wrapped volume maps. The noise is `p = sat(4 * p * p)` over the two volumes, the glow `(2 * p - 1)^2` above 0.5. Test: `native-render` `tests/h1_plasma.rs`. Draw constants, vertex stage and combiner formulas: [reference](notes/2026-12-05-h1-shaders-reference.md#spla-plasma).

### `sgla`, glass and `senv`, environment

**E** `sgla` case 8 (`0x68274` to `0x68e88`, vertex programs `0x2e`, `0x2b`, `0x19`); `senv` sets its pixel programs in `0x75780` to `0x78770`. `0x77480` is the diffuse pass: base, primary, secondary and micro detail on stages 0 to 3; a blended type shows the primary where the base alpha is 1 and the secondary where it is 0. `0x75c10` is the cube reflection, added and weighed by the alpha the diffuse pass wrote; `0x77d80` with `0x77920` the lightmap pass, the page times the bump dotted with the incident direction (the other routines are **S**). The conversion's `tex_bump_env` takes an `senv`'s base with half its alpha (the stem doubles it) and its reflection tints unscaled by the specular brightness, which only the specular pass reads. Pass and term formulas: [reference](notes/2026-12-05-h1-shaders-reference.md#sgla-glass), [senv](notes/2026-12-05-h1-shaders-reference.md#senv-environment).

### `swat`, water in the world

A `swat` with a ripple map converts to `water\water_pool` and is drawn by the game-neutral water renderer ([water.md](water.md), "Halo 1"), not by this family. Retail draws a cube through the ripple's four layers and no planar mirror, so the converted water reflects its cube (the live probe where the frame has one) and never a lake mirror; the root ripple's angle, velocity and scale and the ripples block's contribution, angle, velocity, UV offset and repeats (`h1_contract::shaders::water`) ride the shader's vectors after the tile and become the look's slope layers.

A masked `swat` (flag bit 0) also carries its base map, its facing and grazing tints and opacities, and flag bit 1, and adds its reflection to the scene behind rather than drawing over it ([water.md](water.md), "Painted reflection").

The b30 disc test checks the element layout. The four layers share the weight by contribution. The root scrolls their combined slopes as described in [water.md](water.md). The family's own `swat` code (slice 6) stays unbuilt: only a `swat` with no ripple map reaches it, as the placeholder.

### `smet`, meter

**E** case 9: `0x68e88` to `0x693de`, vertex program `0x16`, one program at `0x693ba`. Until slice 11 a meter converts to a `shad` on a pass, stem and instance of its own written from this draw (`h1_convert::shad::program::meter`; store keys `halo1\<path>.spas`, `.stem`, `.shad`); no retail stem draws it. The map's blue is the threshold and its alpha the shape (**V** `heat gauge`, `pp display`, `meter speedometer`). The conversion animates the value and flash extension and refuses a meter brightness, flash brightness or gradient source by name. Rule table: [reference](notes/2026-12-05-h1-shaders-reference.md#smet-meter).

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
| 1 | Foundation | built | `tags_material` (`Drawn::Halo1`, `H1Group`), `h1-render/src/{lib,look,blend,pipeline,world}.rs`, `common.wgsl`, `placeholder.wgsl`, `material_programs`, `h1_render::look::object_look`, Studio `shader.preview`, `view.stats`, `check.run` `shaders` | `cargo xtask test -p tags-material -p h1-render h1_foundation`: every part of an invented map's nine groups gets a look, a Halo 2 material is byte-equal. Also `h1-render/tests/h1_world.rs`, `scenario-edit` `h1_look`, `studio` `the_shaders_area_and_view_stats_answer_for_the_nine_groups` |
| 2 | Layouts and store | built | `h1-contract/src/shaders/*.rs`, `tests/disc.rs`, `h1-convert` `h1_shaders.rs`, `store.rs`, `textures.rs`, `h1-assets` `store.rs` | `cargo xtask test -p h1-contract -E 'test(shaders)'`, `-p h1-convert -E 'test(h1_shaders)'`: a round trip keeps every byte but the two changes; disc tests (`--disc`, `H1_CE_DIR`) read every tag |
| 3 | Spec tool and oracle | not built | `h2 h1 xbe-shaders <xbe> [--vertex N] [--pixel <from> <to>]` | prints all 67 vertex programs and an address range's scratch stores; an ignored oracle passes for `0x6f340` |
| 4 | `schi`, `scex` | not built | `h1/chicago.{wgsl,rs}`, `reference/chicago.rs`, `tests/h1_chicago.rs` | every function, blend, fade and first-map type tested; renders of a teleporter cone, light shaft, sky layer; a CE `scex` draws |
| 5 | `sotr` | not built | `h1/generic.rs`, `tests/h1_generic.rs` | stages tested against `psh::interp`; three refusals named; disc test builds every `sotr` |
| 6 | `swat` | not built | `h1/water*.{wgsl,rs}`, `reference/water.rs`, `tests/h1_water.rs` | ripple, opacity, reflection match; ripple target once per shader per frame |
| 7 | `spla` | built | `h1/plasma.{wgsl,rs}`, `reference/plasma.rs`, `h1/object.rs`, `h1/objects.rs`, `tests/h1_plasma.rs`, `tests/h1_objects.rs` | noise curve and colour match; `model.render` at two times waits on Studio |
| 8 | `soso` | not built | `h1/model.{wgsl,rs}`, `reference/model.rs`, `tests/h1_model.rs` | step table and both channel orders; the slice 3 oracle; renders of a biped, a weapon, cut-out scenery |
| 9 | `sgla` | not built | `h1/glass.{wgsl,rs}`, `reference/glass.rs`, `tests/h1_glass.rs` | each pass and blend; passes in order |
| 10 | `senv` | not built | `h1/environment.{wgsl,rs}`, `reference/environment.rs`, `tests/h1_environment.rs` | three types, detail pairs, bump, self-illumination, both cube reflections, alpha test; renders of ground, wall, lit panel |
| 11 | `smet` | not built | `h1/meter.{wgsl,rs}`, `reference/meter.rs`, `tests/h1_meter.rs` | threshold, gradient, flash, flags; a gauge at three values |
| 12 | Sweep | not built | `h1-convert` `shad.rs`, `sky_shaders.rs`, `textures.rs`, `shad/{program,detail}.rs`, `h1/placeholder.wgsl` | no group reaches `shad::to_store`; `NATIVE_GROUPS` and the placeholder are gone; a fresh import stores no `halo1\...shad` |

## Related

[native-renderer.md](native-renderer.md),
[native-world-materials.md](world/native-world-materials.md),
[native-transparents.md](world/native-transparents.md),
[native-water-fog.md](world/native-water-fog.md),
[native-objects-programs.md](objects/native-objects-programs.md),
[asset-store.md](../../games/h1/asset-store.md),
[shaders.md](../../formats/shaders/shaders.md).

## What's left

| Item | State | Where |
|---|---|---|
| Scorpion and Ghost draw partly, depending on view angle (2026-12-05 Blood Gulch play test) | open, being fixed | object parts: `h1/objects.rs`, `native_objects_glue/frame.rs` |
| Families `schi`, `scex`, `sotr`, `swat`, `soso`, `sgla`, `senv`, `smet` | placeholder; slices 4 to 6, 8 to 11 | `h1/look.rs` `Family::Placeholder` |
| Spec tool and combiner oracle | not built (slice 3) | `h2 h1 xbe-shaders` |
| Every **S** row | unread in the executable | per-family tables above |
| Which environment routine is which pass | read: `0x77480` diffuse, `0x75c10` cube reflection, `0x77d80` with `0x77920` lightmap, `0x76780` lightmap specular (only with flags `+0x27c` bit 2); the others unread | `senv` routines `0x75780` to `0x78770` |
| An `senv`'s lightmap bump term | the converted stems scale the page by `1 + a × (N·L - L.z)`, so a flat bump leaves it whole; Halo 1 multiplies it by the bump dotted with the incident direction (**E** `0x77d80`), darkening a surface by the light's angle to it. Blood Gulch's roof (incident 37 degrees off its normal, length 0.92) draws about 1.2 times Halo 1's light. Needs the `senv` family (slice 10) | `h1/environment.rs` |
| An `senv`'s reflection colour | the stems add `cube × tint × brightness`; Halo 1 adds `mix(cube^8, cube, tint) × brightness` (**E** `0x75c10`), white where the cube is | slice 10 |
| A normal `senv`'s secondary detail (`mix(secondary, primary, secondary.a)`) | the converted stem blends by the base alpha only, so a normal shader draws its primary alone | `h1_convert::shad::senv_blend` |
| A reflective `senv` with a primary and a micro detail | the reflection stem has one detail slot: the primary; the micro detail is not drawn | `h1_convert::shad::read_h1_maps` |
| `senv` "rescale detail maps" (diffuse flag bit 0, `0x77647`) | not applied; one disc `senv` seen with it (Beaver Creek's boulder) | `h1_convert::shad` |
| First person's Halo 1 parts | refused, named as a gap in the walk | `first_person_items.rs` |
| A plasma's object functions and change colours | draws as a model with none, logged once | `h1/objects.rs` |
| Studio `model.render` of a Halo 1 part | no family pass | `crates/apps/studio` |
| Placements of a Halo 1 material | refused by name | `native_world_glue.rs` |
| World transparents in the sorted list | a world part of a transparent group draws in batch order, unsorted | `native_world_glue.rs`, `h1/world.rs` |
| Planar mirror, relit and sun variants of a batch | not built | `h1/world.rs` |
| Multiview pass | no H1 pipeline, logged once | `program.rs` |
| Fog colour | black; the family does not read the fog block | `h1/world.rs` `frame_bytes` |
| Object lighting on a converted level | On a level whose `ltmp` carries `h1lm` at `+0x38`, `light::build` makes the record Halo 1's way (`0x91660`) at half range for Halo 2's `x2` pass: ambient `0.4 b + 0.015`, primary `b` along the incident direction, secondary `A × lum(b)` pointing up (`light::halo1`). The sample reads the page texel at its coordinates: on such a level the lock keeps the swizzle flag, where retail's lock drops it and reads the page row by row (`0x0001d2f0`, `0x00136257`), which on a converted page lands on black or Halo 1's red and yellow checker (`sim_lightmap::sample::texture`). Scenery with a held, downward sample uses the centre and the four offsets `(±radius / √2, ±radius / √2, 0)` (`0x93420`, `h1_render::scenery_footprint`). A miss has zero weight. Moving objects and directional searches keep their centre sample. The secondary points up because the sample lacks a ground normal ([note](notes/2026-12-06-h1-object-lighting.md)). On a Halo 3 level the record takes the level's probe instead ([materials.md](../../games/h3/materials.md), "Halo 2 and Halo 1 objects") | `engine::render::object_lighting::light`, `h3_render::object_light` |
| Mirror types | drawn as flat cube maps | `sgla`, `senv` |
| Sim reads of a material's shader as a `shad` (sound, impact effects, decals) | unknown until a level with H1 groups boots | sim crates |
| Map build laying out a stored as-is tag (12-byte blocks, 16-byte references) | tree and closure hold them; only `spla` reaches a level | `tags::repo` |
| `scex` maths | no Xbox reference | slice 4 |
| Transparent-queue model path `0x7d490` | no tag known to reach it | slice 8 |
