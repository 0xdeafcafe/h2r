# Halo 3 scenery, devices and sky as Halo 2 objects

Status: Partly built (slice 8 of [import.md](import.md)). Scenery, machines, controls (as machines), crates and the sky convert and are placed, static or visible-only; Guardian plays with them. Man cannons and lifts do not push. Decals, animation, device behaviour and Halo 3 crate physics are left out by name. Disc tier not run in full.
Code: `crates/tools/h3convert/src/objects.rs` (`convert_object`, `crate_physics`, `convert_sky`), `h3convert/src/model.rs` (`read`, `to_halo1`, `convert`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`object_step`). Tests: `h3convert/src/{objects_tests,model_tests,scenario_tests}.rs`, `cmd-h1/src/{h3_store_level_tests,h3_store_import_tests}.rs`.
Switch: none. Evidence: [notes/2026-12-05-objects-evidence.md](notes/2026-12-05-objects-evidence.md).

The level step converts every object a scenery, machine, control or crate placement names, and the scenario's sky, into Halo 2 tags under `halo3\` before the scenario places them. What does not convert, or converts without a part, is a named error.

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
| `scen` | `scen` | type 6, bounding sphere, the `hlmt`, render model as its one predicted resource (kind 2, index -1) |
| `mach` | `mach` | type 7, same header, machine type platform (`mach +0x11c` = 1) |
| `ctrl` | `mach` | as a machine; named: it does not operate |
| `bloc` with collision | `bloc` | type 11; `hlmt` names a `phmo` built from its collision ([Crates](#crates)) |
| `bloc` without | `scen` | render model only |
| `hlmt` | `hlmt` | render and collision model, a crate's physics at `+0x20`, nodes from the render model, regions matched to collision regions by name (physics region and permutation 0), one material per collision material at `+0x58` |
| `mode` | `mode` | nodes, regions, permutations, markers, one section per permutation, materials naming `halo3\<rm path>@none.rmsh` where a native family covers the render method ([materials.md](materials.md), "Object materials"), a placeholder `shad` otherwise |
| `coll` | `coll` | materials, regions, permutations, BSPs (`collision::decode_counted`), pathfinding spheres, nodes; a scenery's BSPs each get a BSP physics slot (`h1convert::bsp_physics::slot`) |
| `skies` block's `scen` | `sky ` at its path | render model as strips at `<mode path>_strips`, scale 1, camera translation scale 0, authored fallback colour |

Each tag goes under `halo3\<Halo 3 path>`. Two objects sharing a tag put it once; a differing second conversion is a named loss and the first stays.

### Render models

`model::read` decodes nodes, regions, markers, materials and meshes (from the model's own `render_geometry` resource through `crate::geometry`); `model::to_halo1` lays them out as the Halo 1 model `h1_assets::models::mode::convert_model` writes.

| Rule | Where |
|---|---|
| Triangles counter-clockwise about the first vertex's normal, by majority | `model::wind` |
| A section holds at most 65,535 vertices and indices; the rest continues in extra regions `<region>_<permutation>_<k>` | `model::sections` |
| A strip section counts `6n - 2` indices for `n` triangles, a list `3n` | `model::part_indices` |
| Every vertex of a rigid mesh bound to its node (a world mesh's node 0); a skinned vertex to its own nodes and weights | `model::h1_vertex`, `model::to_halo1_skinned` |
| `rmhg`, `rmd `, `rmfl`, `rmw ` methods are transparent slots, the rest opaque | `model::transparent` |
| Material `k` names `halo3\<render method path>.shad` | `model::convert` |

Skinned meshes keep up to four nodes a vertex ([animation.md](animation.md), "Skinned vertices"). Errors: more than one compression record a mesh, a part naming a missing material. Named losses: instanced meshes (`instance_placements`), each mesh's vertex colour (the sky's) and PRT stream (the halogram's ambient occlusion); their shapes are checked ([geometry.md](geometry.md), "Render geometry"), values not carried.

### Crates

A crate is placed static and solid. Its physics model is built from the converted `coll` as the Halo 1 import builds a crate's (`h1objects::convert`, `built_physics`); Halo 3's `phmo` is not read.

| Step | Code |
|---|---|
| Each region's first permutation's BSPs cut into solid convex cells | `h1objects::physics::solid_cells` |
| Each cell carried by the default pose of the node named as its BSP's collision node (else its index, else node 0) | `h1_assets::models::mode::world_transforms` |
| Over 64 cells (`MAX_PIECES`) each BSP keeps one enclosing piece, and the body one if still over; named on the `coll` | `h1objects::physics::enclosing` |
| One rigid body (node -1), mass 1000 (`CRATE_MASS`), flags 0, motion 5 (Havok fixed), size class by bounding radius | `h1objects::rebuild::fixed_body`, `physics_model` |
| The `phmo` goes at the `coll`'s path; the crate's `coll` has no BSP physics slots, as no retail tag with a `phmo` has | `objects::crate_physics` |

A crate whose `hlmt` names no collision model has its shape only in its unread physics model: `objects::halo2_group` makes it a `scen` (seen, not touched). Guardian's man cannons, lift, holy light and holograms are these. A crate whose collision is left out or has no solid cell is not placed; its error says why. Retail layout checked by `disc_retail_crates_are_laid_out_as_the_conversion_writes_them`: placement type byte `+0x2e` is 11, palette names the `bloc` at `+0`, `bloc` type 11 with its `hlmt` at `+0x34`, physics at `hlmt +0x20`.

### The sky

Halo 2's sky draw draws every part as a strip, so the sky's model is a second `mode` with `ModelOptions::strips`. Its camera translation scale is 0 (translation is that scale times camera position, E `0x0003ebd0`): Halo 3's sky stands where built. The fallback colour (`sky +0x34`, E `0x000d1a30`) is authored in `content/halo3/levels/<stem>.toml` `[sky] fallback_color`. Fog stays authored ([scenario.md](scenario.md), "Fog and the structure").

### Placements

| Halo 3 block | Halo 2 block | Fields |
|---|---|---|
| `scenery` outside `objects\multi\` | scenery `+0x50` (`0x5c`), palette `+0x58` | palette, no name, flags bit 0, position, rotation, scale (0 is 1), unique ID `0x4833xxxx`, type 6, source editor |
| `machines`, `controls` | machines `+0xa8` (`0x48`), palette `+0xb0` | as above, type 7, no power or position group |
| `crates` outside `objects\multi\` | crates `+0x328` (`0x4c`), palette `+0x330`; one converted as `scen` goes to scenery | as above, type 11 (6 as scenery) |
| `skies` | skies `+0x08` (8) | the `sky ` reference |

## Rules and limits

| Left out | Named error |
|---|---|
| Device power and position groups | `device groups (...): not converted; the device is static`, on the placement |
| Animation graph | `its animation graph is not converted: the object does not animate`, on the `jmad` |
| Scenery or device physics model | `the object is static, and what its physics does (a lift's or man cannon's push) does not happen`, on the `phmo` |
| Crate's Halo 3 physics | `static: its Halo 3 physics (phantoms/push) is not converted` (`objects::CRATE_STATIC`), on the `bloc` |
| Crate with no collision model | `no collision: ...` (`objects::CRATE_NO_COLLISION`), on the `bloc`; placed as scenery |
| A control's use | `placed as a machine: ... it does not operate`, on the `ctrl` |
| Collision that does not read, or whose materials Halo 2's globals lack | `collision left out: ...`, on the `coll`; placed without it |
| Placement flags past bit 0, `game_engine_flags`, `symmetric_placement` | on the placement; placed in every game |
| Decals | `scenario::DECALS_LEFT_OUT` once per decal, on the `decs`: Halo 2 decals name a `deca` with its own bitmap and blend; `rmd ` is slice 11 |
| Sound scenery, giants and bipeds, effect scenery | each with its reason ([scenario.md](scenario.md)) |

`h3_store_level::losses_key` records the losses of a tag the level reaches under `halo3\<scenario path>\objects.scnr` (they would refuse the level on their own key), each naming its tag. An object that fails to convert is not placed; its error is under its Halo 3 key.

## Evidence

[notes/2026-12-05-objects-evidence.md](notes/2026-12-05-objects-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The disc tier: Guardian's object, machine, crate and sky counts; that every object converts.
- That a biped stands on a converted crate's fixed body, or on scenery and machines (`coll` slots, no physics model).
- The sky's look against a Halo 3 capture; whether camera translation 0 suits Guardian.
- Placement rotation order (Halo 3 yaw, pitch, roll written as Halo 2's).

## Related

[scenario.md](scenario.md), [geometry.md](geometry.md), [materials.md](materials.md), [import.md](import.md).
