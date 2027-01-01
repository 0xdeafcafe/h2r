# Halo 3 scenery, devices and sky as Halo 2 objects

Status: Partly built (slice 8 of [import.md](import.md)). Scenery, machines, controls (on their `ctrl`), device groups, crates and the sky convert and are placed, static or visible-only; Guardian plays with them. An object whose shape is only in its physics model collides through a `coll` built from that model's solid shapes. Graphs convert. Man cannons and lifts push through their physics model's phantoms ([Man cannons and lifts](#man-cannons-and-lifts)). Control presses use Halo 2 device groups. Disc tier not run in full.
Code: `crates/games/h3-convert/src/objects.rs` (`convert_object`, `crate_physics`, `convert_sky`), `h3-convert/src/physics_shapes.rs` (`read_shapes`, `convex_faces`, `to_collision`, `collision_from_physics`), `h3-convert/src/model.rs` (`read`, `to_halo1`, `convert`), `h3-convert/src/atmosphere.rs`, `h3-convert/src/ambient.rs` (`losses`), `crates/games/h3-import/src/h3_store_level.rs` (`object_step`), `crates/extensions/game-render/src/native_objects_glue/sky.rs`, `crates/games/h3-render/src/objects.rs` (`SkyStage`). Tests: `h3-convert/src/{objects_tests,physics_shapes_tests,model_tests,scenario_tests}.rs`, `cmd-h1/src/{h3_store_level_tests,h3_store_import_tests}.rs`.
Switch: none. Evidence: [notes/2026-12-05-objects-evidence.md](notes/2026-12-05-objects-evidence.md), [notes/2026-12-06-sky-evidence.md](notes/2026-12-06-sky-evidence.md).

The export visits all named scenery, machine, control, crate, creature, sound scenery and effect scenery tags. It processes placed objects and skies first. The scenario controls which placements to write. Shaders for unplaced objects enter the tag store without adding those objects to the level's texture pack.

The exporter visits named weapons, vehicles and equipment after the sandbox rows. An alias uses its row's equipment type. An unassigned body with zero charges exports as equipment with no powerup, separately from its activator.

A charged pickup without a role remains a named library loss. An integrated item already exported with its vehicle needs no second conversion as a pickup.

Each supported render method and decal system has a key without a lightmap chart (`@none`), even when no model names it.

The loose library also includes standalone effects, material effects, projectiles, damage effects, lights, lens flares, particles, decals and contrails (`arsenal::effect_library`). A conversion reached from an object or material takes precedence.

Effects with no playable parts and material tables with no playable entries remain named losses. Failed conversions, panics and failed writes stay in the error report. The scenario closure decides which exported tags enter the map.

```mermaid
flowchart LR
  scnr[Halo 3 scnr: scenery, machines, controls, crates, skies] --> step[h3_store_level::object_step]
  step --> obj[objects::convert_object]
  step --> sky[objects::convert_sky]
  obj --> chain[scen, mach, ctrl or bloc, hlmt, coll, mode, jmad; a crate's phmo]
  sky --> skytag[sky and its strips mode]
  chain --> store[store: halo3 keys]
  skytag --> store
  step --> placed[per object: Halo 2 key or why not]
  placed --> convert[scenario::convert: palettes, placements, skies block]
```

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `scen` | `scen` | type 6, bounding sphere, the `hlmt`, render model as its one predicted resource (kind 2, index -1) |
| `mach` | `mach` | type 7, same header, the device layer and machine fields at Halo 2's bytes, Halo 3's device flags and flag bits 3 to 5 kept, in Halo 3's format with the extension ([devices.md](../../engine/sim-objects/devices.md), `h3_convert::devices`); sounds and effects use the corresponding device slots |
| `ctrl` | `ctrl` | type 8, the device layer, control fields and the extension. The control palette names this tag directly |
| `bloc` with a collision or physics model | `bloc` | type 11; `hlmt` names a `phmo` built from its collision ([Crates](#crates)) |
| `bloc` with neither | `scen` | render model only |
| `hlmt` | `hlmt` | render and collision model, a crate's physics at `+0x20`, nodes from the render model, regions matched to collision regions by name (physics region and permutation 0), one material per collision material at `+0x58` |
| `mode` | `mode` | nodes, regions, permutations, markers, one section per permutation, materials naming `halo3\<rm path>@none.rmsh` where a native family covers the render method ([materials.md](materials.md), "Object materials"), a placeholder `shad` otherwise |
| `coll` | `coll` | materials, regions, permutations, BSPs (`collision::decode_counted`), pathfinding spheres, nodes; a scenery's BSPs each get a BSP physics slot (`h1_convert::bsp_physics::slot`) |
| `phmo`, when the `hlmt` names no `coll` | `coll` at the `phmo`'s path | its solid shapes, one convex BSP each ([Collision from the physics model](#collision-from-the-physics-model)) |
| `crea` (a flock's creature, [scenario.md](scenario.md), "Creatures and flocks") | `crea` | object type 12; the `hlmt`, `mode`, `coll` and `jmad` as a scenery's, the body numbers and sphere shapes by `flocks::apply_creature` |
| `jmad` | `jmad` | the graph as a vehicle's (`characters::graph_out`, [animation.md](animation.md)); the `hlmt` names it at `+0x10` |
| `skies` block's `scen` | `sky ` at its path | render model as strips at `<mode path>_strips`, scale 1, camera translation scale 0, authored fallback colour |

Each tag goes under `halo3\<Halo 3 path>`. The first object keeps the source key. `objects::ModelLayouts` splits shared models when the destination objects require different physics.

The KOTH hill and CTF respawn zone share the `mp_area_emitter` render model. The hill needs a crate body. The respawn zone needs a physics slot per collision BSP.

A second collision layout gets `@bsp` with slots or `@solid` without them. A second model layout gets `@bsp`, `@body`, `@bsp_body` or `@static` according to its slots and physics reference. The object and model name these keys directly.

Identical exports share a tag. Different bytes at the same key and layout remain a reported loss.

On Last Resort, `house_gate_control.ctrl`, `house_gate.mach` and `zan_barricade.mach` use position group 0, `gate`. Its initial value is zero and it can change only once.

The turbine (`big_wheel.mach`, machine slot 0) has no power or position
group. Its cycling gear uses the shared machine update at 0.04 turns per
second under full power. The `device:position` overlay rotates the
`wheel` node through four quarter turns. The [Last Resort check](sandbox-audit.md)
verifies travel and the node’s orientation.

### Render models

Props with `lightmap_shadow_mode = always` and the `does_not_cast_shadow` flag clear carry Halo 2's `baked_shadow_mode = 2` at `obje +0x18`. The default mode admits only bipeds and vehicles in `nearby_casters`. The shared model carries the same detail distance for all its users.

Vehicle, biped and prop models carry Halo 3's `reduce_to_l1` detail distance (`hlmt +0x4c`) into the last Halo 2 detail slot (`objects::shadow_lod`). The converted model has one mesh detail level, so `4 - lod_count` selects `lod_distances[4]`. Halo 2's `nearby_casters::detail_byte` starts the shadow fade at that distance. A source value of zero keeps the immediate fade.

`model::read` decodes the current model's nodes, regions, markers, materials, compression and mesh layout. `crate::geometry` reads its vertex and index buffers. `model::to_halo1` lays them out as the Halo 1 model `h1_assets::models::mode::convert_model` writes.

`model::attach_sky_child` composes static scenery into additional regions of the sky model. It maps the child's bind-space connection marker (the model origin when blank) to the parent marker, including each marker's node ancestry. The placement scale acts about the connection point.

When the scenario names a child connection absent from the model's marker groups, the connection is node zero's bind frame. The retail marker lookup writes this matrix even when its count is zero (`default.xex` at `0x820fd06c`). Attachment uses the written frame for a named connection (`0x8231aff8`).

The tangent frame rotates without scaling. The child keeps its vertex colours, UVs and shaders. The operation rejects missing parent markers, ambiguous or filtered markers, non-unit marker scales, variants, multiple permutations per region, skinned meshes and invalid references before changing the sky.

A vacant `zone_asset_datum` slot can use buffer bytes from the same disc's `ResourceIndex`. The owner and geometry type must match at each indexed source. The lookup requires the exact `mode` path, import and node checksums, node hierarchy and transforms, geometry flags, compression, meshes, parts and node maps.

Some campaign models keep a local geometry definition with an explicitly empty page segment. `ResourceEntry::stripped_geometry` checks the geometry type, flags 2, bits 1 and all sixteen segment bytes set to `ff`. A damaged or partial segment stays on the local read path.

The local owner and datum salt must match. For stripped geometry, `model::indexed_buffers` compares the local definition bytes, root and fixups against the supplying definition. Matching zero import checksums require both definitions. A vacant slot requires a nonzero checksum.

The index reads source spans on demand and bounds each span by the next segment on its page. All matching resource definitions and fixups must agree. `geometry::buffer_hash` hashes the ordered vertex and index streams, including their types, formats, lengths and data. It excludes padding and neighbouring resources.

The converter decodes one copy when all SHA-256 digests agree. The model's loss record names the slot, supplying resources and digest. A missing or conflicting match is an export error.

| Rule | Where |
|---|---|
| Triangles counter-clockwise about the first vertex's normal, by majority | `model::wind` |
| A section holds at most 65,535 vertices and indices, and follows at most 40 bones (`SECTION_BONES`); the rest continues in extra regions `<region>~<k>` with the same permutations, which a look picks with their region | `model::sections` |
| A part with no material (index -1) is left out: Halo 3 draws nothing for it (the invisible blockers, such as `060_floodship\inviso_block`, whose model has no materials) | `model::sections` |
| A strip section counts `6n - 2` indices for `n` triangles, a list `3n` | `model::part_indices` |
| Every vertex of a rigid mesh bound to its node (a world mesh's node 0); a skinned vertex to its own nodes and weights | `model::h1_vertex`, `model::to_halo1_skinned` |
| `rmhg`, `rmd `, `rmw ` methods are transparent slots, the rest (`rmfl` foliage too: alpha tested, [materials.md](materials.md), "Foliage") opaque | `model::transparent` |
| Material `k` names `halo3\<render method path>@none.rmsh` where a native family draws the method, else `halo3\<render method path>.shad` | `model::convert` |
| A mesh's vertex colour (declaration 14) goes to its sections' colour stream: type `0x2e`, one `D3DCOLOR` a vertex, alpha 255; a part of a coloured section whose mesh has none writes alpha 0 | `model::stream_colour`, `h1_assets::models::mode::convert_model_coloured` |

Skinned meshes keep up to four nodes a vertex ([animation.md](animation.md), "Skinned vertices"). Errors: more than one compression record a mesh, a part naming a missing material (any index past the model's materials or below -1). [Actor attachments](animation.md) use model variants. Named losses include other instanced meshes (`instance_placements`) and each mesh's PRT stream (the halogram's ambient occlusion); its shape is checked ([geometry.md](geometry.md), "Render geometry"), its values not carried. The vertex colour (the skies') is carried.

### Damage states

`objects::HlmtState` identifies the region, the permutation slot in that region and the render permutation for the damaged state. The converted `hlmt` stores each state in the variant permutation's block at `+0xc`. Its effect and marker identify the looping effect to play while that state is active.

### Campaign actor variants

`characters::actor_variants::convert` writes each actor’s `hlmt.variants` in source order. The `char` records use these indices to select appearances. On Sierra 117 the Marine model has `johnson_combat` at 4, `ma2` at 10, `sg1` at 11 and `ma1` at 14.

The converter checks both directions of the region map against the render model. It keeps zero probabilities, empty choices and damage states whose permutation index is −1. The opt-in `disc_sierra_actor_variant_indices` test checks the four actor models through the Halo 2 tag writer.

The Marine pilot’s two child objects are omitted and reported. The AI Arbiter’s two unused variants retain their unresolved permutation names and source index −1. The importer reports those references separately from the opening’s `default_arb` appearance.

### Crates

A Halo 3 `scen` stays scenery and stands where it is placed, whatever its rigid body's motion type says. The same box motion sits on sandbag walls, monitors hung on walls, frigates, sky blockers and the floor plates of Halo's last run. Scenery also keeps its scripted animations that way. Scenery with push volumes becomes a fixed crate so the engine updates those volumes, and an effect's debris becomes a moving one.

A bush has no collision (`BodyMotion::is_bush`). Halo 3 hangs its leaves on springs, so a player pushes through it, and Halo 2 has no body that bends. A bush is a physics model with the plant flag and no trunk: a palm or a pine has two or more trunk pieces and stays solid.

The Halo 1 crate writer builds a crate's Halo 2 physics model from the converted `coll` or the original rigid body's solid shapes.

A Halo 3 `bloc` moves as its bodies do: a `phmo` with a rigid body whose `motion_type` is sphere, stabilized sphere, box or stabilized box (0 to 3, the order of Halo 2's body motion at `+0x1a`) gives the one body that motion and the dynamic bodies' summed mass (`objects::crate_physics_moving`, `physics_shapes::bodies_of`); one with only keyframed or fixed bodies, or none, gives the fixed body of mass 1000, and loses nothing. Its phantoms are carried ([Man cannons and lifts](#man-cannons-and-lifts)).

| Step | Code |
|---|---|
| Each region's first permutation's BSPs cut into solid convex cells | `h1_objects::physics::solid_cells` |
| Each cell carried by the default pose of the node named as its BSP's collision node (else its index, else node 0) | `h1_assets::models::mode::world_transforms` |
| A static crate keeps up to 4096 cells (`STATIC_CELL_LIMIT`), split at the median along the longest axis into fixed bodies of at most 64 nearby cells each | `objects::split_cells` |
| A moving crate keeps one body. Above 64 collision cells, the converter uses the original single body's solid shapes when all fit within 64 pieces and convert without loss. It transforms each piece from the physics node's default pose into object space. | `objects::crate_physics_with_shapes`, `physics_shapes::Shapes::solid_compound` |
| When the original compound cannot replace an oversized body, the converter reports the enclosing hulls it uses for each BSP or for the whole body. The 64-piece budget keeps a moving body's contacts within the [constraint solver's limit](../h1/objects/rebuild.md). | `h1_objects::physics::enclosing` |
| One rigid body (node -1; several for a static crate over 64 cells), flags 0, size class by bounding radius; motion 5 (Havok fixed) and mass 1000 (`CRATE_MASS`), or the Halo 3 dynamic bodies' motion and mass | `h1_objects::rebuild::fixed_body`, `physics_model` |
| The `phmo` goes at the `coll`'s path, or at the Halo 3 physics model's path when that has phantoms or moves and is not at the `coll`'s (a man cannon and its short variant share a collision and push differently, `objects::crate_phmo_key`); the crate's `coll` has no BSP physics slots, as no retail tag with a `phmo` has | `objects::crate_physics` |

Shielded machines, scenery and crates use the same `new_damage_info` conversion as characters. Halo’s control room reads the monitor carrier’s shield directly. Cortana’s prison is scenery with 200 shield points and the `energy_shield_solid_melee` material. The reactor pylon crates have 60 shield points by default.

Halo 2 clamps `object_set_shield` to a fraction of the maximum. Cortana’s Heroic and Legendary scripts supply absolute capacities of 120 and 180. The converter builds a crate and model for each of those capacities from the same source and shares the render model, physics and collision. Only the difficulty selected at runtime creates its three targets.

`disc_cortana_targets_keep_collision_and_authored_shields` checks the converted collision tags, shield materials and vitality on the prison and a pylon crate.

Tsavo Highway's damaged elevator uses one moving body with 18 boxes for its floor, sides and frame. A single hull around the cabin blocks all four campaign starts. `disc_tsavo_elevator_keeps_its_floor_and_walls_and_all_four_starts_clear` checks the exported boxes against Halo 2's standing capsule at each start, including the 0.0701-unit lift in the spawn test at `0x23bb70`.

A crate whose `hlmt` names no collision model has its shape only in its physics model; its `coll` is built from that ([Collision from the physics model](#collision-from-the-physics-model)) and it is a crate on it. Guardian's man cannons, lift, holy light and holograms are these. A crate whose `hlmt` names neither is a `scen` (seen, not touched; `objects::halo2_group`, `objects::CRATE_NO_COLLISION`).

A crate without a usable solid body or push volume becomes scenery. It keeps any collision surfaces, including open pine trunks and energy fields (`disc_a_pine_with_no_solid_cell_is_scenery_with_its_collision`). Failed collision conversions report `objects::CRATE_COLLISION_LEFT_OUT`.

Retail layout checked by `disc_retail_crates_are_laid_out_as_the_conversion_writes_them`: placement type byte `+0x2e` is 11, palette names the `bloc` at `+0`, `bloc` type 11 with its `hlmt` at `+0x34`, physics at `hlmt +0x20`.

### Buoyancy

A biped, crate, scenery, machine, weapon or equipment floats on Halo 3's waves as a vehicle does ([vehicles.md](vehicles.md), "Buoyancy"; [water.md](../../engine/native-render/water.md), "Waves as simulation state"). The converter reads the object header's `water_density` class (`+0x1b`, the same byte on every object group) and writes the same eight values into an engine extension of the converted tag (`h3_convert::object_water`, tested by `object_water_tests`): 

| Group | Extension | Flags at |
|---|---|---|
| `bloc` | `0xc0..0x100` | `0xc4` |
| `bipd` | `0x314..0x39c` ([bipeds.md](bipeds.md), "The extension bytes") | `0x360` |
| `scen` | `0xc4..0x104` | `0xc8` |
| `mach` | `0x134..0x178` (past its device flags, [devices.md](../../engine/sim-objects/devices.md)) | `0x13c` |
| `weap` | `0x31c..0x3a0` (past the weapon extension, [weapon-sim.md](weapon-sim.md)) | `0x364` |
| `eqip` | `0x13c..0x1c8` (the water values to `0x17c`, then the equipment fields, [equipment.md](equipment.md)) | `0x140` |

`h3_sim::water::floater` reads them for the biped, crate, scenery, machine and item kinds, beside the vehicle's, in the one `Halo3Floats` source, which lists item, scenery and machine in `FloaterSource::kinds`. An item's area depends on its group, so the reader takes it from the object type at `+0x0` (`weap` 2, `eqip` 3; garbage 4 has none). A machine is header type 7 (`ObjectKind::Machine`, opt-in as item and scenery are); like any other candidate it floats only with a physics body and no parent, so a door or lift moved by its device position alone is not stepped.

| Class | Name | Density against water's, from the water's drag (`materials::water_drag`) |
|---|---|---|
| 0 | `default` | `floater`; `super sinker` for a vehicle, a creature and a living biped (`0x820ef198`, by way of `0x821ba488`) |
| 1 | `super_floater` | `super floater` |
| 2 | `floater` | `floater` |
| 3 | `neutral` | `neutral` |
| 4 | `sinker` | `sinker` |
| 5 | `super_sinker` | `super sinker` |
| 6 | `none` | no values, no bit: the engine gives no lift (`Source::Unlifted`) |

Only the waters among the global materials have a drag element (`liquid_thin_water` and its four kinds, all with the same numbers: super floater 0.3, floater 0.7, neutral 1, sinker 1.3, super sinker 1.7), so the values never come from what a body is made of. `cargo run -p h3-convert --example h3_floats -- disc/halo3.iso zanzibar` prints them, each object's class and each body's box.

The box, centre of mass and mass are the heaviest rigid body's of the object's `phmo` (`vehicles::physics_water`). The box is the body's shape's, each side moved by the body's `water_physics_x0..z1` (most hold zeros), as Halo 3 adds them (`0x820ef198`). An object whose `hlmt` names no physics model, or one with no body with a mass (a kinematic lift or pad), takes the cube inscribed in its bounding sphere about the sphere's offset and a mass of 1 (a mass cancels out of the step; `object_water::cube`); the cube is not a loss. A biped of class `default` is written with no drag and a density of 1000 (`object_water::no_drag`): alive it sinks in Halo 3 and dead it floats, one definition holds one density, and a player wades as in Halo 2.

A class `none` (6) gives no values and the engine gives it no lift, as Halo 3 does: it is written as a by-design line (`water density class none: no lift (by design: ...)`), not an error; any other class that gives no density is a loss on the tag. Which objects carry it: a converted `bipd` (the Spartan and Elite player bipeds), `bloc`, `scen`, `mach`, `weap` and `eqip` (a weapon or equipment with no model has none). A `crea` has no extension area, so a floating class on one is a named loss (`water density class n is not carried`) and it does not float. The engine's water phase steps the kinds a claiming source lists (`sim_objects::object_floats::ObjectKind`): biped, vehicle and crate always, item, scenery and machine when `FloaterSource::kinds` names them (Halo 1's lists item and scenery, Halo 3's all three).

A crate whose Halo 3 bodies are fixed or keyframed is a fixed rigid body ([Crates](#crates)), so the values reach the step but a fixed body is not moved by it; a crate with dynamic bodies floats.

### Collision from the physics model

An object (`scen`, `mach`, `bloc`) or an item (`weap`, `eqip`, [weapons.md](weapons.md)) whose `hlmt` names a `phmo` and no `coll` gets a `coll` at the `phmo`'s path, built by `physics_shapes::collision_from_physics`: one convex BSP (`collision_build::build`) per solid shape, in its rigid body's node space. A projectile takes none: Halo 2 flies it as a point.

| Halo 3 shape (`h3-map/src/defs/phmo.txt`) | Becomes |
|---|---|
| polyhedron: its run of `polyhedron_four_vectors` (each four vertices' x, y, z), `number_of_vertices` of them | the hull of its vertices (`physics_shapes::convex_faces`) |
| box: half extents, rotation columns `rotation_i/j/k`, `translation` | the hull of its eight corners (`box_points`) |
| sphere, pill, multi-sphere | a 62-point polyhedron inside each sphere end (`sphere_points`, faces within 7% of the radius), named by design |
| triangle | one two-sided triangle; an extruded one, the prism's hull |
| list (its run of `list_shapes`), mopp (its child) | their children, at most 8 deep |
| phantom | not solid: its child shape is a push volume ([Man cannons and lifts](#man-cannons-and-lifts)) |

| `coll` part | From |
|---|---|
| regions, permutations | the `phmo`'s `regions`, each permutation's rigid bodies' BSPs; a `phmo` with none: one `default` region and permutation of every body |
| nodes | the `phmo`'s `nodes`, else the render model's |
| materials | the `phmo`'s `materials`, each with its `global_material_name` (a shape naming none takes `default_material`) |

Hull faces wind counter-clockwise seen from outside. A polyhedron's convex radius (Havok's shell round its vertices) is laid on its hull, each face's corners moved out along the face's normal (`physics_shapes::inflate`); a box's half extents already include its radius, so a box is taken as it is. A polyhedron whose hull cannot be built keeps its core, named with the radius.

| Refused | Scope |
|---|---|
| A flat hull, under four distinct points or over 256, faces that do not close, or the compiler's refusal | that shape, named; the others stay |
| No solid shape left | the `coll`, named |
| List or polyhedron runs that do not add up to their blocks | the `phmo`, named |

### Props of vehicles

Halo 3's scenery Warthog and the Warthog that is driven name one `hlmt`. Here the two convert differently: a prop's model names no physics model, and its collision carries the solid shapes. `h3_store_props` therefore stores the prop's `hlmt`, `coll` and `phmo` as `<path>_as_prop` wherever the map has a vehicle, weapon, piece of equipment, biped or projectile of the same model. The render model and animations are shared.

### The sky

A static scenery placement attached to a sky follows its parent marker in the sky’s camera-relative model. The importer resolves the child connection frame and joins its materials and sections before writing the strip model. It removes the matching standalone placement only after storing that sky successfully.

The level still exports each child as an ordinary object tag for other uses. A failed attachment retains the placement and records the source row and reason in the level’s conversion report.

Halo 2's sky draw draws every part as a strip, so the sky's model is a second `mode` with `ModelOptions::strips`. Its camera translation scale is 0 (translation is that scale times camera position, E `0x0003ebd0`): Halo 3's sky stands where built.

Its one light is the sun the sky's render model names (`sky_lights`' last element, [dynamic-lighting.md](dynamic-lighting.md#the-sun); `sky_root_with_sun`), which Halo 2's no-bake lighting, the live sun, the Sun Glare and the clouds read. The fallback colour (`sky +0x34`, E `0x000d1a30`) is authored in `content/halo3/levels/<stem>.toml` `[sky] fallback_color`. The level's fog stays authored ([scenario.md](scenario.md), "Fog and the structure").

Every sky material on Guardian and Valhalla is an `rmsh` of `shaders\shader` that the standard family draws, so each part names its stored shader and draws through the family's sky stage, not Halo 2's layer 15:

```mermaid
flowchart LR
  load[sky::load] --> h2[layer-15 parts: Halo 2's sky draw]
  load --> h3[stored Halo 3 parts: upload_h3 under the sky model]
  draw[sky::draw, late slot] --> h2
  draw --> stage[h3::objects::SkyStage: section rows as palette]
  stage --> pass[one pass: opaque parts, then blended, each by its blend mode]
```

| Rule | Where |
|---|---|
| A stored Halo 3 part is left out of the layer-15 walk and drawn by the family | `sky::load`, `sky::draw_h3` |
| In a 3D sky the sun disc, halves, ring and lines follow the true sun together. The indexed disc vertices locate the painted centre, which can differ from the light direction. All four layers rotate about the view’s eye, including a reflected eye. Night hides these layers when the dome fades out. Terrain, the installation and any planetoid keep their model transforms. | `h3_render::sky_sun`, `H3Objects::encode`, `content/sky/tags/h3_ark.skyp.yaml` |
| Depth clamped to the far plane (`w_clip` clamp on), as Halo 2's sky (`0x0004c690`) | `h3::objects::sky_view` |
| Blend by the material's mode (`world::blend_state`); an opaque part writes depth, a blended one does not; opaque parts first | `h3::objects::sky_states`, `H3Objects::encode` |
| Opaque sky surfaces below the fullscreen sky depth use the live low-sky colour after exposure, keeping their depth for occlusion | `h3::objects::object_frame`, `standard.wgsl` |
| Lake mirrors and live probes draw the sky with the reflected eye and clip rows. The two-sided sky pipeline tests against the depth of the reflected world. | `h3::objects::SkyStage::record_mirrored`, [Water](../../engine/native-render/water.md) |
| Sky parts whose indexed vertices all carry colour can skip the probe, normal and local light calculations. Unsupported material options and mixed colours use the full fragment shader. | `h3_render::objects::colour_sky`, `sky_colour.wgsl` |
| A vertex with colour is lit by it: `albedo * colour + self-illumination`, no 1/pi, no diffuse coefficient (`vertex_color_lighting`, entry point 14) | `standard.wgsl`, `h3::reference::vertex_colour_lit` |
| A vertex without (Valhalla's mesh 6, the far mountains) is lit by the level's probe at the sky's origin | `sky::draw_h3` (**S**) |
| A Halo 3 sky draws after Halo 2's fog screen pass, unfogged: Halo 3 fogs it by its own atmosphere alone | `sky::halo1_sky` ([retire-d3d-r5.md](../../graphics/retire-d3d-r5.md#the-sky-and-the-fog)) |
| The ocean's reflection leaves the stored parts out (logged once) | `sky::draw` |

The pixel stage of `vertex_color_lighting` (Valhalla's skydome and clouds):

```text
colour = (vertex colour + simple lights) * albedo + self_illum_map * self_illum_color * intensity * g_alt_exposure.x
colour = colour * extinction + inscatter          (o6, o7 of the vertex stage)
out    = colour * g_exposure.x
alpha  = albedo.a
```

Simple lights are not drawn. The clouds' albedo options (`detail_blend`, `two_detail_overlay`, `two_detail_black_point`) and the mountains' `three_detail_blend` are the standard family's ([materials.md](materials.md), "Albedo options and alpha test").

### The sky's atmosphere

Halo 3 fogs a surface in its vertex shader from seven constants, `v_atmosphere_constant_0..5` (`c233`..`c238`) and `v_atmosphere_constant_extra` (`c15`), built from one or more `skya` settings. The stored shader carries them (`h3_tags::shader::Halo3Shader::atmosphere`, `h3_convert::atmosphere::of`), every level and object material's as well as the sky's. The sky stage always draws them; the level's surfaces and object parts draw them only on a level whose content authors no Halo 2 fog ([materials.md](materials.md), "The atmosphere").

| `shader_flags` (`0x82171968`) | Setting |
|---|---|
| bit 0 `don_t_fog_me` | none |
| bit 1 `use_custom_setting` | `custom_fog_setting_index` alone, weight 1; out of range: none |
| neither | the camera's cluster's (`0x82165860`: cluster `+0x19` into the structure's atmosphere palette; a cluster at -1 takes the first setting) |

Guardian's and Valhalla's clusters all name -1 and their palettes are empty, so a material with neither bit draws under setting 0 wherever the camera stands: Guardian's whole sky under `forest_base` (a thick green-lit haze, `beta_p` 0.197, g 0.75), which fogs its far trees and dome into the forest's mist. Valhalla's skydome, clouds and mountains pick setting 1 (`haze_skydome`), its waypoint matte 3, its sun halves and lines 0; its sun ring is `don_t_fog_me`.

A map whose structure BSPs' palettes name a setting other than 0 (Chill, Construct, Isolation, Shrine and Snowbound have a one-entry palette; which setting it names is not recorded here) draws a camera selection under the camera cluster's setting. The converter makes a table of slots (`h3_convert::atmosphere::camera_table`): slot 0 is setting 0, then each setting the palettes name, to `h3_tags::shader::CAMERA_SLOTS` (4; more is a named loss and the rest of the clusters take slot 0). The stored shader carries each slot's seven constants (`Halo3Shader::camera_atmospheres`, `atmosphere` is slot 0's) and each cluster stores its slot in `+0x6f` (`cluster_slot`: its `atmosphere_index` through its BSP's palette; -1 and an entry naming no setting take slot 0).

A camera selection stores a one-entry table even when the only setting is 0. This distinguishes it from a fixed material setting.

Camera-following characters imported from a shared cast take the active map’s atmosphere. Fixed material settings and sky parts keep their authored selection.

Opaque objects with Halo 1 and Halo 2 materials take the structure's camera table through `h3_render::camera_atmosphere::install_level`. Their view uses the current cluster, sun direction and sky tint. Explicit custom settings and unfogged materials do not supply the table. An authored screen fog or a change to a level without the table clears the provider.

At draw time the game names the main view's camera cluster (`ClusterGather::start`, `h3_render::camera_atmosphere::set_camera_cluster`) and each camera-following material draws slot `slot()`'s constants: the world's batches get the slot's seven constants in their uniform blocks each frame (`H3World::frame_write`), the object and sky parts through `atmosphere_at` (`h3::objects`). Whether retail blends between two settings as the camera crosses a cluster is not traced (**S**): the slot changes whole with the cluster. Water takes slot 0. A setting draws only with `enable_atmosphere` (bit 0) and `override_real_sun_values` (bit 1); Halo 3's real sun (the structure's) is not read, and a setting without bit 1 is a named loss.

The constants (`0x8216ca48`), g = `sun_phase_function`:

| Constant | xyz | w |
|---|---|---|
| `c233` | sun direction: (cos h sin p, sin h sin p, cos p), `pitch` p off the zenith, `heading` h, degrees | `distance_bias` |
| `c234` | sun colour / (`beta_m` + `beta_p`) per channel; the colour is `color` scaled so its luminance (0.212656, 0.715158, 0.0721856) is `intensity` | max(`max_fog_thickness`, 0.1) |
| `c235` | `beta_m` x log2(e) | 1 + g |
| `c236` | `beta_p` x log2(e) | `sea_level` |
| `c237` | `beta_m_theta_prefix` | `mie_height_scale` |
| `c238` | `beta_p_theta_prefix` x (1 - g^2) | `rayleign_height_scale` |
| `c15` | 2g | 2g |

The vertex stage (glvs rigid `vertex_color_lighting`, slots 45 to 85, and world `static_per_pixel`, slots 15 to 60; `h3::reference::atmosphere`, `standard.wgsl` `h3_scatter`):

```text
skip when c234.w < 0: extinction 1, inscatter 0
d     = min(max(|eye - p| + c233.w, 0), c234.w)
ho,hc = max(p.z - c236.w, 0), max(eye.z - c236.w, 0)
D(H)  = H (e^(-ho/H) - e^(-hc/H)) d / (hc - ho);  d e^(-hc/H) when (hc - ho)^2 <= 0.001
tau   = D(c237.w) c236.rgb + D(c238.w) c235.rgb
extinction = 2^-tau
cos   = dot(normalize(eye - p), c233.xyz)
inscatter  = c234.rgb ((1 + cos^2) c237.rgb + |c15.x cos + c235.w|^-1.5 c238.rgb) (1 - extinction)
```

The Mie phase is the ucode's and the CPU's as traced, `(1 - g^2) |1 + g + 2g cos|^-1.5`, not Henyey-Greenstein's `(1 + g^2 - 2g cos)^-1.5`. `rayleigh_multiplier`, `mie_multiplier` and `de_saturation` are not read on this path.

The authored `[fog]` is not seeded from `skya`. Retail draws the level's surfaces under setting 0 as well (`forest_base`, `haze_level`; [notes/2026-12-06-sky-evidence.md](notes/2026-12-06-sky-evidence.md), "The camera's setting"): a level without `[fog]` draws them so, one with it keeps the authored Halo 2 fog ([scenario.md](scenario.md), "Fog and the structure"). Valhalla's sky haze at the horizon tends to `c234.rgb (c237.rgb + phase c238.rgb)`, about (0.69, 0.71, 1.08) before the exposure ([notes/2026-12-06-sky-evidence.md](notes/2026-12-06-sky-evidence.md)).

### Placements

| Halo 3 block | Halo 2 block | Fields |
|---|---|---|
| `scenery` outside `objects\multi\` | scenery `+0x50` (`0x5c`), palette `+0x58` | palette, no name, flags bit 0, position, rotation, scale (0 is 1), unique ID `0x4833xxxx`, type 6, source editor |
| `machines` | machines `+0xa8` (`0x48`), palette `+0xb0` | as above, type 7, power and position groups, device flags (`+0x38`), machine flags (`+0x3c`) |
| `controls` | controls `+0xb8` (`0x44`), palette `+0xc0` (`0x28`), on the `ctrl` | as above, type 8, the same device fields; control flags at `+0x3c` |
| a structure BSP's `environment_objects` | one no scenario placement carries the `unique_id` of: the block of the palette definition's group (`scen`, `bloc`, `mach`, `ctrl`), as the rows above | translation, rotation (quaternion to yaw, pitch, roll), scale; no groups, flags or multiplayer fields; another group is dropped, named ([scenario.md](scenario.md)) |
| `device_groups` | device groups `+0xa0` (`0x28`) | name, initial value, flags bit 0 (change only once) |
| `crates` outside `objects\multi\` | crates `+0x328` (`0x4c`), palette `+0x330`; one converted as `scen` goes to scenery | as above, type 11 (6 as scenery) |
| `skies` | skies `+0x08` (8) | the `sky ` reference |

### Leaf systems and muffins

A map's leaf systems (`lswd`: Deadlock has one) and muffins (`mffn`: Zanzibar has one) are read by the level step (`h3_store_level`, after the materials; `h3_convert::ambient::losses`) and each is one named loss under its own key. Neither is written as a Halo 2 tag. Layouts: `h3-map` `defs/lswd.txt` and `defs/mffn.txt`, from Assembly's retail Halo 3 plugins; round trip on retail data not yet run (`disc_every_leaf_system_and_muffin_reads_and_writes_back_to_its_bytes`).

| Halo 3 | What it is | Nearest Halo 2 | Why it is not written |
|---|---|---|---|
| `lswd` leaf system | sprites (one plate bitmap, N leaf types) emitted in a sphere round a marker, blown by wind, with flutter, tumble, mass, air friction, collision (structure, objects, water) and fade | `weat` weather system | a `weat` is a view-sized sheet of plates the structure sets per cluster through its weather palette (`sbsp+0x84`, left empty by the structure step, [structure-bsp.md](../../formats/tags/structure-bsp.md)); it has none of the per-leaf motion, so the leaves would be a different effect, and the tag that names the leaf system is not read |
| `mffn` muffin | extra meshes of a render model, put on its markers by chance, that grow on a function, spring, jiggle and die on a timer (optionally with a death effect) | none | Halo 2 has no model attachment that grows from a marker, springs or dies; an effect or sound attachment is a point, not a mesh |

The loss text carries the tag's counts (leaf types, markers, jiggling types, death effects), its sprite plate or render model and, for a leaf system, the marker, rates, wind, radii and collision flags. The console folds every leaf system into one kind and every muffin tag into another ([import.md](import.md), "Losses"). Tests: `h3-convert/src/ambient_tests.rs`; disc tier `disc_the_leaf_systems_and_muffins_are_each_one_named_loss` (`$H3_ISO`).

### Man cannons and lifts

A man cannon, lift or grav pad pushes through its physics model's phantoms. Both games store the force in a 0x68-byte `phantom_types` element.

Halo 3's child shape names a material at `+4`. Its `materials` row at `+8` chooses the force. The child byte at `+0x1e` identifies the phantom itself. [Guardian's lift and man cannons](notes/2026-12-05-objects-evidence.md#2026-12-12) show why those indices can differ.

`phantoms::to_phantoms` groups a compound volume's pieces by force. Each group becomes one Halo 2 body. [Halo 2's material lookup](../../formats/tags/collision.md#phantom-types) reads `materials[key].phantom_type` (`havok_agent::phantom_release`).

| Halo 3 | Halo 2 | Code |
|---|---|---|
| `phantom_types`: flags, sizes, marker names, Hooke term, dead radius, centre, axis and direction acceleration and greatest velocity, alignment terms | the same terms at the same offsets (the orbit terms have no place) | `phantoms::to_phantoms`, `h1_objects::rebuild::PhantomType` |
| Flag bits | Halo 2's: sound scenery, crates and creatures sit one bit up; terminals, giants, effect scenery and the reciprocal and mirrored bits have none | `phantoms::h2_flags` |
| A rigid body of shape type 6, its `phantoms` element's child shape; the child's material names the type | a fixed rigid body (mass 0) of shape type 6, its `type6_shapes` element's child (a polyhedron, or a list of them), whose header `+0x1e` names the wrapper. Wrapper `+0x1c` and each child’s `+4` name the same material | `h1_objects::rebuild::physics_model_phantoms` |
| The child's shapes | their convex hulls, in the object's space (`physics_shapes::convex_faces`, `h1_objects::physics::hull`); a flat piece (a triangle, a polygon, points on one plane: the isolation launch tubes' and the salvation jump pad's triggers) is a thin closed prism, its points moved a hundredth of its extent (at least 0.05) out along its normal each way, so it still pushes; named by design as nothing lost | `phantoms::hull_or_slab`, `phantoms::slab_points` |

A crate with solid cells writes the solid body first, then each phantom in the same permutation (`objects::crate_physics_with`). A push-only crate or machine uses a fixed physics model at the source `phmo` path with `_push` appended. This keeps it distinct from a solid crate sharing that model. The solid material has phantom type `-1`.

The importer selects the final placement group after building physics. Both scenery and crates with push volumes use `bloc`, including lifts with no solid cells. The crate update dispatches phantom work when the physics component sets object flag 12 at `+0xc0`. Machines retain their device update.

The loader initializes the type 6 wrapper's `+0x10..+0x1b` at runtime. The writer supplies the callback material key at `+0x1c`. Material zero belongs to the solid body, so each push volume uses a positive key that fits the signed contact byte.

The `phmo` losses name shapes without a force, out-of-range forces, lines or points, unsupported flag bits and orbit terms. The converter preserves Halo 3's force terms. Their units and the effect of `use_acceleration_as_force` still need comparison against a retail Halo 2 lift.

### Effect scenery

An effect scenery (`.efsc`: Guardian's `mancannon` and `holy_light_lift`, Construct's `gravlift`, the shrine's `jump_pad`, and the campaign levels' smoke, steam, bug swarms and waterfalls) is an object header over a null object model with one `effe` attachment at the marker `marker` (`h3_map` `defs/efsc.txt`, read by `effect_scenery::read`; [the note](notes/2026-12-11-beam-effect-scenery-evidence.md)). Halo 2 has no object that plays an effect from a placement, but any object attaches effects, so the placement is a Halo 2 scenery with no model that attaches the converted effect (`effect_scenery::convert`, run by `h3_store_level::effect_scenery_step` after the object step):

| Halo 2 `scen` | From |
|---|---|
| object type | 6, scenery; the placement is an ordinary scenery placement (`scenario::becomes`, `Becomes::Object`) |
| bounding radius and offset | the same |
| model | null: Halo 3's null object draws nothing |
| attachments | one `effe` per Halo 3 `effe` attachment: the effect converted as an item's are (`arsenal::convert_refs`: its sounds stored, its particles planned, its beams carried by projectiles, [weapons.md](weapons.md#effects-and-sounds)), marker none (the object's origin), no scale functions |

The effect loops as its own `loop_start_event` says, converted as it stands (Guardian's two start their `looping` event at index 0): the attachment is made with the object and lives as long as it does.
An effect with no part Halo 2 plays (Guardian's two are light volumes alone) leaves nothing to attach, and the placement is dropped, naming the effect's parts under its own key. Named, on the `efsc`: another kind of attachment (a light, a sound), functions, widgets and change colours, and a marker the null model held (the effect plays at the origin, by design: Halo 3's null model has none either). Whether Halo 2 plays an attached effect again when its events end, as Halo 3 does, is not checked in the game.

## Rules and limits

| Left out | Named error |
|---|---|
| A device group index the scenario does not hold, a device or machine flag bit Halo 2 lacks | named on the placement; the index is none |
| Animation graph | `its animation graph is not converted: the object does not animate`, on the `jmad` |
| An animation graph that does not convert ([animation.md](animation.md), "Rules and limits") | `its animation graph is not converted, the object does not animate: ...`, on the `jmad` |
| Machine physics model with a dynamic rigid body | `its physics model's dynamic rigid bodies are not converted: a machine's parts move by its device and its animation, as in Halo 2 (by design: the same motion)`, on the `phmo`; a model with only keyframed or fixed bodies is static and names nothing |
| Creature physics model | `its physics model is not converted: a Halo 2 creature's body is its crea spheres (by design: the same body)` |
| Spring or position motors, powered chains | `its physics model's n spring or position motors and powered chains are not converted`, on the `phmo` |
| A weapon's or equipment's physics model | none: the collision model is the item's shape; a projectile's is a by-design loss (it flies as a point) |
| A water density class on an object with no extension area (`scen`, `mach`, `crea`) | `water density class n is not carried: a Halo 2 scen has no water area, so it does not float`, on the object |
| A phantom's flag bits, orbit terms or volumes Halo 2 cannot hold | `phantom type n: ...`, `n phantom shapes name no phantom type ...`, `n flat phantom pieces ... are given a thin closed solid`, `n phantom pieces are a line, a point or a shape that does not close ...`, on the `phmo`; all of these are by design |
| Effect scenery placement (`.efsc`) whose effect has no part Halo 2 plays | `<efsc key>: no effect Halo 2 plays; it would play nothing`, on the placement; the effect's own parts are named under the effect ("Effect scenery") |
| Crate with neither a collision nor a physics model | `no collision: ...` (`objects::CRATE_NO_COLLISION`), on the `bloc`; placed as scenery |
| Collision built from the physics model | `physics_shapes::FROM_PHYSICS`, on the `phmo`; by design (the solid shapes collide and carry the body); with each shape left out, rounded sphere ends (62-point polyhedra within 7% of the radius, by design: Halo 2's collision holds planes) and the convex radius of a polyhedron whose hull does not build |
| A physics model whose solid shapes do not convert, or that holds no shape at all | `no collision: its physics model's shapes do not convert: ...` (each shape left out named) or `holds no shape, solid or push volume`, on the `phmo`; a crate is placed as scenery. A model of phantoms alone names nothing |
| Collision that does not read, or whose materials have no global material (Halo 3's own, ported, else a `TABLE` alias; [geometry.md](geometry.md#global-materials)) | `collision left out: ...`, on the `coll`; placed without it |
| Placement flags past bit 0, `game_engine_flags`, `symmetric_placement` | on the placement; placed in every game |
| Decals | not objects: projected onto the structure and drawn by the decal family ([decals.md](decals.md)) |
| Sound scenery, giants and bipeds | each with its reason ([scenario.md](scenario.md)) |
| Leaf systems (`lswd`), muffins (`mffn`) | `leaf system not converted: ...`, `muffins not converted: ...`, each on its own tag ("Leaf systems and muffins") |

`losses.txt` lists omissions from converted objects under the original tag keys. An unresolved placement of an otherwise exported tag uses `h3_store_level::losses_key` under `halo3\<scenario path>\objects.scnr` so the error does not invalidate the exported tag. An object that fails to convert is not placed and its error names its Halo 3 key.

## Evidence

[notes/2026-12-05-objects-evidence.md](notes/2026-12-05-objects-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The disc tier: Guardian's object, machine, crate and sky counts; that every object converts.
- That a biped or crate floats in a running game: the values are tested on plain numbers and in the written tags; no level with waves has been run with them, and a crate's fixed body is not moved by the step.
- That a converted crate with a dynamic body (a barrel, a box) rests where it is placed and moves under the engine's physics: written and tested in the tag, not run on a disc map.
- That a biped stands on a converted crate's fixed body, or on scenery and machines (`coll` slots, no physics model).
- That a `phmo`'s shapes are in world units, the `coll`'s: `disc_guardian_physics_only_objects_build_collision_inside_their_bounds` checks each piece lies within the object's bounding reach; written, not yet run. No converted graph of an object has been seen to play.
- The sky's look against a Halo 3 capture: the stored parts' colour, blend order and atmosphere in game; whether camera translation 0 suits Guardian.
- The probe at the sky's origin for a sky part with no vertex colour (**S**).
- Valhalla's horizon: its inscatter tends to (0.69, 0.71, 1.08) before the exposure, `0.66943 * 2^stops` of 1.6 to 3.8 at Guardian's stops, so the dome's brightest band clamps to white at the LDR target (`h3_to_screen`); the retail highlight roll-off (bloom, the HDR target's range) is not drawn ([materials.md](materials.md), "To the screen"). Whether retail's frame is as white there needs a Halo 3 capture.
- A Halo 3 sky keeps its own cloud meshes, whole, and no level has a layer of clouds with depth: the meshes are not painted clouds of a kind a layer can stand in for, and a sky has one kind of clouds ([clouds.md](../../engine/native-render/post/clouds.md#halo-3)).
- `two_detail_overlay`'s alpha: the ucode's `oC0.w` multiplies a previous scalar the disassembly does not show; taken as `oC1.w`'s, the mixed detail alpha times the overlay's.
- Placement rotation order (Halo 3 yaw, pitch, roll written as Halo 2's).

## Related

[scenario.md](scenario.md), [geometry.md](geometry.md), [materials.md](materials.md), [import.md](import.md).
