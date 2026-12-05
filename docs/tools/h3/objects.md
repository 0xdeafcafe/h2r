# Halo 3 scenery, devices and sky as Halo 2 objects

Status: Partly built (slice 8 of [import.md](import.md)). Scenery, machines, controls (as machines), crates and the sky convert and are placed, static or visible-only; Guardian plays with them. Man cannons and lifts do not push. Decals, animation, device behaviour and Halo 3 crate physics are left out by name. The disc tier has not been run in full.
Code: `crates/tools/h3convert/src/objects.rs` (`convert_object`, `crate_physics`, `convert_sky`), `crates/tools/h3convert/src/model.rs` (`read`, `to_halo1`, `convert`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`object_step`). Tests: `crates/tools/h3convert/src/objects_tests.rs`, `crates/tools/h3convert/src/model_tests.rs`, `crates/tools/h3convert/src/scenario_tests.rs`, `crates/apps/cmd-h1/src/h3_store_level_tests.rs`, `crates/apps/cmd-h1/src/h3_store_import_tests.rs`.
Switch: none.

The import's level step converts every object a scenery, machine, control or crate placement names, and the scenario's sky, into Halo 2 tags under `halo3\`, before it writes the scenario. The scenario then places them: scenery, machine and crate palettes and placements, and the skies block. What does not convert, or converts without a part, is a named error; nothing is dropped quietly.

## How it works

```mermaid
flowchart LR
  scnr[Halo 3 scnr: scenery, machines, controls, crates, skies] --> step[h3_store_level::object_step]
  step --> obj[objects::convert_object]
  step --> sky[objects::convert_sky]
  obj --> chain[scen, mach or bloc, hlmt, coll, mode; a crate's phmo]
  sky --> skytag[sky and its strips mode]
  chain --> store[store: halo3 keys]
  skytag --> store
  step --> placed[per object: Halo 2 key or why not]
  placed --> convert[scenario::convert: palettes, placements, skies block]
```

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `scen` | `scen` | object type 6, bounding sphere, the `hlmt`, the render model as its one predicted resource (kind 2, index -1) |
| `mach` | `mach` | object type 7, the same header, machine type platform (`mach +0x11c` = 1: no behaviour of its own) |
| `ctrl` | `mach` | as a machine; named: it does not operate |
| `bloc` with a collision model | `bloc` | object type 11, the same header; its `hlmt` names a `phmo` built from its collision ([Crates](#crates)) |
| `bloc` with none | `scen` | as scenery: render model only, no collision, no `phmo` ([Crates](#crates)) |
| `hlmt` | `hlmt` | render and collision model, a crate's physics model at `+0x20`, nodes from the render model, regions matched to the collision regions by name (each on physics region and permutation 0), one material per collision material at `+0x58` |
| `mode` | `mode` | nodes, regions and permutations, markers, one section per permutation, materials naming the placeholder shader keys ([Render models](#render-models)) |
| `coll` | `coll` | materials, regions, permutations, BSPs (`collision::decode_counted`), pathfinding spheres, nodes; a scenery's BSPs each get a BSP physics slot (`h1convert::bsp_physics::slot`) |
| the `skies` block's `scen` | `sky ` at the `scen`'s path | its render model as strips at `<mode path>_strips`, model scale 1, camera translation scale 0, the authored fallback colour |

Each tag goes under `halo3\<Halo 3 path>` in its Halo 2 group. Two objects sharing a tag put it once; a second conversion that differs is a named loss and the first stays.

### Render models

`model::read` decodes the `mode`'s nodes, regions, markers and materials, and its meshes from its own `render_geometry` resource through `crate::geometry`. `model::to_halo1` lays them out as the Halo 1 model that `h1_assets::models::mode::convert_model` writes, the writer of the Halo 1 import.

| Rule | Where |
|---|---|
| Triangles counter-clockwise about their first vertex's normal, by majority over the model | `model::wind` |
| A section holds at most 65,535 vertices and 65,535 indices; a permutation past it continues in extra regions `<region>_<permutation>_<k>` | `model::sections` |
| A strip section counts `6n - 2` indices for `n` triangles, a list section `3n` | `model::part_indices` |
| Every vertex bound to its mesh's rigid node (a world mesh's node 0) | `model::h1_vertex` |
| A `rmhg`, `rmd `, `rmfl` or `rmw ` method is a transparent shader slot, the rest opaque | `model::transparent` |
| Material `k` names `halo3\<render method path>.shad`, the placeholder copy of `shaders\invalid` the level step puts | `model::convert` |

A skinned mesh (Guardian's vine), more than one compression record per mesh, and a part naming a material the model lacks are errors. Instanced meshes (`instance_placements`) are a named loss, and so is each mesh's vertex colour (the sky's) and PRT stream (the halogram's ambient occlusion): their shapes are checked ([geometry.md](geometry.md), "Render geometry"), their values not carried.

### Crates

A crate (`bloc`) is placed static and solid: it stands where it is placed and does not move. Its physics model is built from the `coll` the conversion already writes, the way the Halo 1 import builds a crate's (`h1objects::convert`, `built_physics`); Halo 3's own `phmo` is not read.

| Step | Code |
|---|---|
| Each collision region's first permutation's BSPs are cut into their solid convex cells | `h1objects::physics::solid_cells` |
| Each cell is carried by the default pose of the render model node named as its BSP's collision node (else the node of its index, else node 0) | `h1_assets::models::mode::world_transforms` |
| Over 64 cells (`h1objects::physics::MAX_PIECES`), each BSP keeps one enclosing piece, and the body one if that is still over; named on the `coll` | `h1objects::physics::enclosing` |
| One rigid body on the object (node -1), mass 1000 (`CRATE_MASS`, the block-out pieces' figure), flags 0, motion 5 (Havok's fixed), size class by its bounding radius | `h1objects::rebuild::fixed_body`, `physics_model` |
| The `phmo` goes at the `coll`'s path; the crate's `coll` has no BSP physics slots, as no retail tag with a `phmo` has | `objects::crate_physics` |

A crate whose `hlmt` names no collision model has its shape only in its Halo 3 physics model, which is not read: `objects::halo2_group` makes it a `scen` (its render model, no `coll`, no `phmo`), placed in the scenery block, seen and not touched. Guardian's man cannons, lift, holy light and holograms are these. A crate whose collision is left out (it does not read, or its materials have no Halo 2 global material) or has no solid cell is not placed: its error names why. Retail crates follow the same layouts (`disc_retail_crates_are_laid_out_as_the_conversion_writes_them`): the placement's object type byte `+0x2e` is 11, the palette names the `bloc` at `+0`, the `bloc`'s type is 11 and its `hlmt` at `+0x34`, a physics model hangs at `hlmt +0x20`, and the `coll` of a crate with one has no BSP physics slots.

### The sky

The Halo 2 sky draw draws every part as a strip, so the sky's model is a second `mode` laid out with `ModelOptions::strips`. Its camera translation scale is 0: the sky's translation is that scale times the camera position (E `0x0003ebd0`), and Halo 3's sky object stands where it was built. The fallback colour (`sky +0x34`, E `0x000d1a30`) is authored in `content/halo3/levels/<stem>.toml` `[sky] fallback_color`; Halo 3's sky object has no such field. The fog stays the authored Halo 2 fog ([scenario.md](scenario.md), "Fog and the structure").

### Placements

| Halo 3 block | Halo 2 block | Fields |
|---|---|---|
| `scenery` outside `objects\multi\` | scenery `+0x50` (`0x5c` each), palette `+0x58` | palette, name none, flags bit 0, position, rotation, scale (0 is 1), unique ID `0x4833xxxx`, type 6, source editor |
| `machines`, `controls` | machines `+0xa8` (`0x48` each), palette `+0xb0` | as above, type 7, power and position group none |
| `crates` outside `objects\multi\` | crates `+0x328` (`0x4c` each), palette `+0x330`; one converted as a `scen`, the scenery block | as above, type 11 (6 as scenery) |
| `skies` | skies `+0x08` (8 each) | the `sky ` reference |

## Rules and limits

| Left out | Named error |
|---|---|
| A device's power and position groups | `device groups (...): not converted; the device is static`, on the object's placement |
| An animation graph | `its animation graph is not converted: the object does not animate`, on the `jmad` |
| A scenery or device's physics model | `the object is static, and what its physics does (a lift's or man cannon's push) does not happen`, on the `phmo` |
| A crate's Halo 3 physics | `static: its Halo 3 physics (phantoms/push) is not converted` (`objects::CRATE_STATIC`), on the `bloc`: a man cannon or lift crate does not launch or lift |
| A crate with no collision model | `no collision: its shape is only in its Halo 3 physics model, which is not converted` (`objects::CRATE_NO_COLLISION`), on the `bloc`; placed as scenery |
| A control's use | `placed as a machine: ... it does not operate`, on the `ctrl` |
| A collision model that does not read, or whose materials Halo 2's globals lack | `collision left out: ...`, on the `coll`; the object is placed without it |
| Placement flags past bit 0, `game_engine_flags`, `symmetric_placement` | on the placement; it is placed in every game |
| Decals | `scenario::DECALS_LEFT_OUT`, once per placed decal, on the `decs`: Halo 2's scenario decals name a `deca` with its own bitmap and blend, and the `rmd ` family is slice 11 |
| Sound scenery, giants and bipeds, effect scenery | each with its own reason ([scenario.md](scenario.md)) |

The losses of a tag the level reaches (a placed object, its model) would refuse the level, so `h3_store_level::losses_key` records them under `halo3\<scenario path>\objects.scnr`, each naming its tag. An object that fails to convert is not placed, and its error is under its Halo 3 key.

## Evidence

| Fact | Label |
|---|---|
| Halo 3 object header: `+0x00` type, `+0x04` bounding radius, `+0x08` offset, `+0x34` the `hlmt` reference | Code, `h3map` `defs/scen.txt`; every read checks the reference's group (`objects::reference`) |
| Halo 3 `hlmt`: render model `+0x00`, collision `+0x10`, animation `+0x20`, physics `+0x30` | Assembly's retail Halo 3 plugin; checked by group on every read |
| The `hlmt` materials are read by index with no bound check | E `0x000d8ae0` |
| Render model side streams: slot 2 vertex colour (declaration 14, 12 bytes, channels in `[0, 1]`), slot 3 PRT (9: `ceil(n / 4)` 4-byte elements; 10: 4 bytes; 11: 12 bytes, one per vertex) | V, every Guardian render model ([notes/2026-12-05-model-vertex-streams.md](notes/2026-12-05-model-vertex-streams.md)); `disc_guardian_s_render_models_read_with_their_side_streams` |
| Machine type platform has no behaviour of its own | E `0x001153ee`, `0x0011557e` (`tags::defs` `devi.txt`) |
| Crates get rigid bodies from their `phmo`; motion 5 is Havok's fixed motion | E `0x001c35f0`, the table at `0x001d5bd4` ([collision.md](../../formats/tags/collision.md), "Which objects get bodies") |
| Retail crate placements, palettes, `bloc`, `hlmt +0x20` and BSP physics slots | V, `objects_tests::disc_retail_crates_are_laid_out_as_the_conversion_writes_them` (`$H2_DISC`) |

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The disc tier: Guardian's object, machine, crate and sky counts, and that every object converts.
- That a biped stands on a converted crate's fixed body.
- Whether a biped stands on converted scenery and machines (their `coll` with BSP physics slots, no physics model).
- The sky's look against a Halo 3 capture; whether camera translation 0 is right for Guardian's sky.
- Placement rotation order (Halo 3 yaw, pitch, roll written as Halo 2's).

## Related

[scenario.md](scenario.md), [geometry.md](geometry.md), [materials.md](materials.md), [import.md](import.md).
