# Halo 1 shaders: reference

Reference for [h1-shaders](../h1-shaders.md). Commit 6cfb99a77e.

## The nine groups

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

| Piece | Where | What it is |
|---|---|---|
| Group switch | `crates/formats/tags/src/material.rs`, `ShaderLibrary::drawn` | `Drawn::Halo1 { group: H1Group, tag }` for a tag of the nine groups, else `Drawn::Translated` from `drawn_shader`, which refuses a Halo 1 group. The only place a group is tested |
| Layouts | `crates/games/h1-contract/src/shaders/` | one typed reader per group over Halo 1's bytes; no GPU, no workspace dependency; the converter, renderer and Studio share it |
| Look | `h1/look.rs`, `blend.rs`, `pipeline.rs`, `world.rs` | `H1Look`: `Family` (`Plasma` for `spla`, `Placeholder` for every other group), `PassState` (blend, cull, alpha test, depth write, bias), slot, sort class, bitmaps by role, uniform block. `H1Look::transparent_entry` is its transparent-list entry. `world::H1World` binds a level's looks to the world's batches |
| Reference maths | `h1/reference/<family>.rs` | each family's pixel maths over `[f32; 4]`; tests and WGSL are checked against it |
| WGSL | `h1/<family>.wgsl`, `common.wgsl`, `view.wgsl` | a fragment and vertex pair per family; `common.wgsl` holds fog, the detail functions, the fade and the vertex unpack; `view.wgsl` the view block (group 0) and the game's view epilogue |
| World glue | `crates/extensions/game-render/src/native_world_glue.rs`, `material_programs` | builds an `H1Look` (`Programs.h1_looks`) where it would build a `MaterialProgram`; accepts a material's cluster parts with positions, UVs and a ready lightmap page; hands them to `ProgramSet::install_h1`. A placement of the material and a part that does not fit stay on the guest, refused by name |
| World pass | `native-render/src/program.rs` (`install_h1`, `h1_batch`, `h1_pipelines`), `gpu.rs` (`record_spans`) | an H1 batch takes `H1World::batch`: the look's pipeline, the view block at group 0 (the translated views' constants `c[0..3]`, `c[10]`, `c[11]`, viewport, W-buffer clip, `c[12]`, `c[16]`), the batch group (uniform, base map, lightmap page, sampler) at group 1. The fragment stage stores the W-buffer depth as `xps_w_depth`, so H1 and H2 parts depth-test each other. The packet path (`selection_packets`, a game view's culled stage) draws a family batch's cluster parts with the same pipeline and groups, its state from `ProgramSet::family_described`; a multiview pass makes no H1 pipeline (logged once) |
| Objects | `native-render/src/object_program.rs` (`h1_look`), `h1/object.rs`, `h1/objects.rs`, `h1/plasma.rs`; `game-render` `native_objects_glue.rs`, `native_objects_glue/frame.rs` (`H1Draws`) | the object path asks the same switch per model material; a Halo 1 group gives an `H1Look` with `Origin::Object` and its transparent-list entry (`spla` from `ShaderLibrary::h1_bytes`). `h1::object` binds a part: the section's streams as `ObjectVertex`es (`object_streams::declaration`), its buffers, its sort key (`sort_item`) |
| Studio | `crates/apps/studio/src/api/h1_shaders.rs`, `crates/tools/scenario-edit/src/native_view/h1_look.rs` | `shader.preview` answers a tag of the nine groups with its look and no picture; `view.stats` has `halo1` (tags and look per group); `check.run {what: "shaders"}` (`shaders.check`) warns once per group on the placeholder |

### Objects in the frame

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

### Lightmaps, model lighting, fog, vertices

**Lightmaps.** `L` takes the level's lightmap pages through `Stage::Lightmap`'s
binding (`world::LightmapKey`; relit and sun alternates by the batch's
`lightmap_scope`, as for Halo 2), the incident light direction from
`WorldVertex.lighting` (written from Halo 1's lightmap vertices,
`h1-convert/src/structure.rs`, stream `0x38`) and `WorldVertex.lightmap_uv`.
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
([sky.md](../../../games/h1/assets/sky.md)). Atmospheric: `common.wgsl` reads
the ramps from the fog registers (`frame_graph.rs` `fog_registers`: `c[12]`
near, `c[16]` far) with `h1_ramp` and mixes last with `h1_fog`; non-alpha
blends fade the colour by the factor (black for add, white for multiply,
grey for double multiply). **S** how the ramps combine (the placeholder takes
the larger). Planar fog: Halo 2's layer 16 and fog quads draw over the output
([native-water-fog.md](../world/native-water-fog.md)).

**Vertex formats.** Structure parts use `world::WorldVertex`; objects the
section's streams (`object_streams.rs`); water computes ripple UVs in the
vertex stage. The placeholder reads the structure layout
(`h1::pipeline::vertex_attributes`); the plasma reads
`h1::object::ObjectVertex` (position, normal, UV, two node indices, first
weight) and skins from the part's palette (three rows per node). Packed
words unpack through `h1_unpack_normpacked3` in `common.wgsl`.

## Halo 1 shader tags in the store

Adding a group to `NATIVE_GROUPS` is the only converter-side step of a
family slice; these read it:

| Reader | What it names |
|---|---|
| `h1_convert::store::h2_group_in`, `to_store` | the group of the stored tag, the dispatch, the key of an error |
| `h1_assets::store::shader_key` (`models::store::model_to_store`) | a model's material shaders, `.<h1 group>` or `.shad` |
| `h1_convert::textures::plan`, `Retexture::install` | a structure's and collision material's shader with its bitmaps, lens flare and extra layers; the material takes its group's part kind (`native_part_kind`) |
| `h1-campaign` `reference_group` | the group a script reference to a shader names |

`h1-objects` builds its own shader tags (weapon HUD, effects) as Halo 2
`shad` and keeps that key until a family slice needs them as Halo 1's.

### What the converter stops doing

A group's family slice moves it to the as-is route and deletes its
conversion code in `h1-convert`: in `shad.rs` the stem choice (`LAYOUTS`,
`fit_kinds`, `read_h1`, `read_h1_maps`), `multiply_chain`, `Tint::faded`,
`is_plasma`, `plasma_glow`, `plasma_shader`, `swat_water`, `senv_blend`,
`senv_reflection`, `soso_*`; `sky_shaders.rs`' shader recipes;
`MODEL_REFLECTION_SIGNATURE` and its reader in `game-render/src/h1_cinematics.rs`;
`textures.rs`' `h1_maps_of`, `h1_scales_of`, `model_template` and the
non-native branch of `plan` and `install`. Kept: `textures::drop_no_draw_meshes`
(a `schi`, `scex` or `sotr` with no map and no stage draws nothing in Halo 1),
the bitmap conversion, and `textureless_layout`'s facts as the family's white
and neutral defaults. The old route's losses
([campaign.md](../../../games/h1/campaign/campaign.md),
[multiplayer-sandbox.md](../../../games/h1/multiplayer/multiplayer-sandbox.md))
end with their group's slice.

## Reading the executable

| Anchor | Address (**E**) | Use |
|---|---|---|
| pixel program scratch | `0x2fce60`, `0xf0` bytes | each draw routine stores a `D3DPIXELSHADERDEF` here; the stores before the setter call are the combiner program |
| set pixel program | `0x7e5d0` (scratch in `eax`) | 57 call sites in 39 functions |
| set vertex program | `0x658d0` (index, vertex type, flag) | the index pushed last names the program |
| vertex program table | `0x1f91e4`, 67 entries of 16 bytes (microcode, handle, size, 0) | `shaders::vsh::Program::parse`, `vsh::disasm` |
| draw primitives | `0x66390` | a pass ends here |
| transparent draw | `0x66510` to `0x694b8`, switch at `0x66974` | the per-group code below |
| API stubs | `0x62240` to `0x629b3` | one jump per rasterizer routine |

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

No step scales its output: stage 0 `r1 = t2 · c0` with `c0` `0x00ff0000`
(`M.r`), stage 2 alpha `r1.a = M.r * v1.a` (output word `0xcd`), stage 4
`t3 = cube * v1.rgb`, and the stage that adds it, 6 or 7 by the flag,
writes `r0 = base * light + t3 * r1.a` (output `0xc00`). So the
reflection is `cube * tint * M.r * k` once. The converted object stems
(`tex_bump_env`) double the alpha that carries the mask, so their base
takes half the red (`h1_assets::bitmaps::mask::halo2_reflection_mask`).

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

The slots (`h1_contract::shaders::glass`): background tint map `+0x64`,
reflection map `+0xac` (a cube on the disc's glass), bump `+0xc0`, diffuse
`+0x158` (its scale the `f32` before it) and its detail `+0x16c`, specular
`+0x1a0` and its detail `+0x1b4`. **V** Blood Gulch: the Warthog's
windshield and the powerups' glass name a cube at `+0xac` and their 2D
picture at `+0x158`.

### `senv`, environment

**E** the routines that set a pixel program: `0x75780`, `0x75c10`,
`0x76200`, `0x76780`, `0x769d0`, `0x76d00`, `0x76f50`, `0x77480`, `0x77d80`,
`0x77fe0`, `0x78770` (a bump map with dot-product reflection, three cube
maps, four 2D maps). `0x77480` is the diffuse pass (**E**, below); which of
the others is which pass is **S**.

**E** the diffuse pass `0x77480`: vertex program `0x28`; stages 0 to 3 the
base, primary, secondary and micro detail (`0x80360` binds each by its
reference's id at `+0x94`, `+0xc4`, `+0xd8`, `+0x108`; a null one gets
`rasterizer\default 2d` image 1, white, for the base and image 2, grey with
alpha 1, for a detail). The detail scales (`+0xb4`, `+0xc8`, `+0xf8`) are
multiplied by the bitmaps' size ratios when diffuse flag bit 0 "rescale detail
maps" is set (`0x77647`). Combiners, three stages, stored at `0x777c1` to
`0x778f2`:

| Term | Formula |
|---|---|
| `A`, normal type (`0x7782d`) | `detail = mix(secondary, primary, secondary.a)`; `x = sat(f1(base, detail))`; `A = sat(f2(x, micro))` |
| `A`, blended (`0x77811`) | `detail = (1 - base.a) × secondary + base.a × primary`: the primary where the base alpha is 1, the secondary where it is 0 (**V** Blood Gulch's ground: alpha 0 on the grass, the secondary `detail grass`; 1 on the paths and clearings, the primary `detail sand`), then as normal |
| `A`, blended base specular (`0x777ef`) | as blended; the alpha out is `base.a × micro.a` |
| `f1`, `f2` (`+0xb0` `0x7785d`, `+0xf4` `0x778a6`) | 0 `2 × x × d`, 1 `x × d`, 2 `x + 2d - 1` |
| alpha out | normal `detail.a × base.a × micro.a`; blended `mix(secondary.a, primary.a, base.a) × micro.a`; final combiner `r0` |
| `L` | `lightmap * material_colour * bump`, `bump = mix(1, sat(dot(n_bump, incident)), accuracy)`, plus self-illumination (`primary * map.r + secondary * map.g + plasma(map.b, map.a)`, each colour animated). **E** the lightmap pass's program (`0x77d80`, stored at `0x77f4d` to `0x77fd8`; per shader `0x77920`, vertex program `0x31`, the bump on stage 0, the material colour `+0x10c` as the final combiner's constant): `r1 = dot(expand(t0), expand(t3))`, the bump against a cube-map lookup of the incident direction; `r0 = t1 × t2 × sat(r1)` (the page is one of `t1`, `t2`, bound per lightmap by `0x77a70`; the other is **S**); then `× sat(8 × (2 × t3.b - 1))`, zero where the light is below the surface; then `× c0` (a per-lightmap constant set by `0x77a70`, `0x77d6b`) and `× material_colour`. A flat bump does not cancel: the page is darkened by its incident direction's angle to the surface. How vertex program `0x31` folds the accuracy (the incident vector's length) in is **S** |
| `R`, bumped or flat cube | **E** `0x75c10`: `f = dot(n, -d)^2` (`d` a per-view vector, `0x76004`); `tint = mix(parallel, perpendicular, f)`, each colour (`+0x2a8`, `+0x2b4`) packed with its brightness (`+0x2f4`, `+0x2f8`) as alpha by `0x11610` (`0x76133`, `0x7614b`; the specular brightness `+0x290` is not read); stages 0 to 4 at `0x75fe9` to `0x76187`: `R = mix(cube^8, cube, tint.rgb) * tint.a`, times the bump's colour when flags bit 1 is set (`0x76191`); added as `src × dst.alpha + dst` (`0x75e4b` to `0x75ecf`, depth equal, no depth or alpha write), so masked by the alpha the diffuse pass wrote. Texture modes: bumped (types 0, 2) `0x62e21` (2D bump, dot product, reflect diffuse, reflect specular), flat or no bump `0x18c61` |
| `S` | `sat(dot(reflect, incident))^8 * colour` |

### `smet`, meter

**E** case 9: `0x68e88` to `0x693de`, vertex program `0x16`, one program
set at `0x693ba`, the map on stage 0 with alpha kill on (`0x6929c`). Until
slice 11 a meter converts to a `shad` on a pass, stem and instance of its own
written from this draw (`h1_convert::shad::program::meter`; store keys
`halo1\<path>.spas`, `.stem`, `.shad`; a model's, `h1-objects`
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
