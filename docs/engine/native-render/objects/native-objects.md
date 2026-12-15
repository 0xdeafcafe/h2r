# Native renderer stage 2: objects and skinning

Status: Built for mounted sections. Each game view submits its visible objects to the native frame graph: each part in the layers its item names, the sorted list's (layer 15) in slot 9 with the structure's.
Code: `crates/engine/native-render/src/{model,model_load,model_gpu,objects,instances,object_*}.rs`, `crates/engine/render-bridge/src/{native_objects,native_edits}.rs`, `crates/extensions/game-render/src/native_objects_glue.rs`, `crates/extensions/game-render/src/native_layers_glue/frame.rs` (layer 15). Tests: `crates/engine/native-render/tests/models_gpu.rs`, `crates/engine/render-bridge/tests/native_objects.rs`, `crates/engine/native-render/tests/object_lighting_differential.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

| Part of the stage | Page |
|---|---|
| The walk, setup, masks, transforms, LODs, modules (this page) | [native-objects.md](native-objects.md) |
| Fade, the shader flag, structure parameters, the item's argument | [native-objects-fade.md](native-objects-fade.md) |
| The first person's cut, items, effects, drops | [native-objects-first-person.md](native-objects-first-person.md) |
| Shading, lighting inputs, object programs, state, streams | [native-objects-programs.md](native-objects-programs.md) |
| Decorators (the other layer-3 builds) | [native-decorators.md](native-decorators.md) |

```mermaid
flowchart LR
  V[View visibility] --> M[Mounted model and live pose]
  M --> S[FrameScene instances and parts]
  S --> P[ObjectsPass in the opaque slot]
  S --> L[object stages of layers 1, 5, 8, 20, 7, 2, 17]
  S --> T[layer 15 in slot 9, sorted with the structure]
```

Stage 2 of [native-renderer.md](../native-renderer.md). It covers bipeds, vehicles, weapons, equipment, scenery, machines and crates: every object whose render model the game queues in the scene list. Geometry is resident per render-model tag, loaded once per map. Each frame the CPU hands over only the drawn objects' node matrices, read from the game's own computed transforms in guest memory, and skinning runs in the vertex shader.

## Stage 2: objects and skinning

### Native scene object walk

The Rust frame publishes the view camera and projection before its visibility gather. For each visible third-person handle, `native_scene_lists::frame_models` selects sections, lighting, LOD and palette rows for it and its attachments on a private memory overlay. Suppressed or model-less objects contribute no records. Each emitted model uses its lighting owner’s pose.

The first-person owner goes through the first-person producer. The frame producer in `native_objects_glue/frame.rs` copies the chosen rows, sphere, node matrices and material keys into the open `FrameScene`.

The owner is left out as a child as well as a root: a vehicle the player rides draws without its seated owner (`Walk::visit` skips the child that is the view's first-person owner when the geometry is mounted). The owner's rows name first-person models (arms, hands) that the first-person producer mounts, not the objects' coverage, so preparing them would refuse the whole vehicle (`node maps: model .. is not mounted`) and hide it from its rider.

#### How the walk reads memory

The overlay (`setup::staged::Staged`) sits over the sim's view of the guest (`sim_view::SimOwned`). Its reads cost by call, not by byte, so the walk reads in blocks where one read gives the same bytes:

| Read | How | Code |
|---|---|---|
| a range in no written page | the base's bytes | `Staged::read` |
| a range the walk wrote whole (a record, a palette row, a group row) | the overlay's bytes; the base is not read | `Staged::read`, `Page::all_written` |
| a range written in part | the base's bytes, then the written ones over them, one 64-byte mask word at a time | `Page::overlay` |
| a node matrix (52 bytes), a record's palette or single matrix | one read; a range that does not read whole is read word by word, so a fault names the same word | `native_world::Mem::read_bytes`, `object_nodes::node_rows` |
| the 32 group rows the reset zeroes | one write | `setup::reset_records` |
| a shader's level table in the item build | once a shader for the whole record loop | `first_person_items::record_loop`, `items::Lod::read_in` |

The record loop's tables live only for one walk, which writes no tag. A read the overlay answers whole is not a guest read and is not counted by the read census (`engine::read_census`).

#### Kept tag reads

Every object the walk draws reads the same tag fields every frame. `frame_models` runs its walk inside `setup::tag_consts::keeping`, and the walk's tag-field reads go through `tag_consts`: the first read of an address and length goes to the overlay and its bytes are kept; later reads, of this object or another, this frame or a later one, take the kept bytes. The reads, their order and their refusals are the ones the walk makes without them.

| Kept | Read by |
|---|---|
| the tag index entry (`+4` datum, `+8` address) | `tag_consts::tag`, for every tag the walk names |
| `obje +0x38` (hlmt), `+0x1c` (colour flags), `+0x290` (split weapon), the first byte | `lod_bytes`, `sections::prepare_with_own_body`, `prepare_model`, `Walk::split_weapon`, `palette::object_pose` |
| `hlmt +4` (model), `+0x28` LOD distances, `+0x50`..`+0x70` variants and their region rows, `+0x60`/`+0x64` variant overlays, `+0x9c` flags, `+0xc4` pose sections, `+0xf4`/`+0xf8` function overlay | `lod_bytes`, `sections::effects`, `choose_lod`, `attributes`, `palette::object_pose` |
| `mode +4`, `+0x1c`/`+0x20` regions (permutation counts, section rows), `+0x24`/`+0x28` sections (`+0x24`, `+0x25`), `+0x34`..`+0x3c` blend groups and their entries, `+0x48` nodes, `+0x4c` inverse rest matrices, `+0x74` PRT count | `sections::permutations`, `section_index`, `pick`, `finest_lod`, `palette::size`, `fill`, `blend_group`, `section_addr` |
| a shader's animated properties (`+0x20`, `+0x3c`) | `functions::names` |

Not kept: the object's body, its slot, its lighting record, its node matrices, the image's globals, the view's globals, a geometry block's residency (section `+0x34`, `+0x38`, written by the game), the PRT block's build (`engine::render::prt`) and the item build's shader reads (`first_person_items`). A read that faults is never kept: each later read goes to the overlay and faults the same way. A read longer than 64 bytes is not kept. Outside `keeping` (the guest's setup, the display views, first person) every read goes to the overlay.

The kept bytes are one tag generation's, and `keeping` drops them all when it has moved:

| Moves | When | Code |
|---|---|---|
| `native_map_work::generation` | every game start (`native_map_reset`, a `map.reload` included) and a snapshot load | `native_map_work::reset` |
| `native_map_work::bsp_generation` | a BSP switch or a revert into another BSP, a world reload | `native_map_work::reload_bsp`, `reset` |
| `native_edits::tag_writes` | each live edit the hot-edit glue queues once the bytes are written: every tag an `edit.set`, `edit.batch` or `edit.revert` changed (the tag-write notice), every raw owner's write | `native_edits::push` |

A tag write between two frames is read at the second. `world.poke` writes object parts only and `world.patch.*` no guest memory; `world.placement.edit`'s scenario writes and the collision edits move none of the three, and the walk reads neither tag. Each thread keeps its own reads. Tests: `tag_consts::tests`, `setup_tests::kept_tag_reads_make_the_records_every_read_makes` (the fixtures' frames as text, every read against kept reads at the first frame and the next), `a_tag_write_between_frames_is_read_at_the_next`.

#### The LOD and permutation rows across frames

Retail keeps two rows per object and view (`[0x004ba050]` 0 to 3) in the object's lighting record (`[0x00509434]`), and the setup reads last frame's before it writes this frame's:

| Record | Holds | Read | Written |
|---|---|---|---|
| `+0xbc + view` | the tier drawn, `0xff` unset (`0x0003ddd0` sets all four) | the chooser's hysteresis (`0x0004c5a6..0x0004c62e`); the palette reuse and prior-tier retry (`0x0004b6ea..0x0004b72d`) | `0x0004c640`, from the section pick `0x0004c190`: the tier it drew (`0x0004c288`), or `0xff` when none drew (`0x0004c298`) |
| `+0xc0 + 0x10 * view` | each region's permutation (`0x0003ddd0` copies the body's) | `0x0003d430` gives the row; the pick `0x0004c2b0` draws a region's last permutation while its current one is not resident | `0x0004c2b0` (`0x0004c3b1`), each region it draws |

The hysteresis (`0x0004c450`, `sections::hysteresis`) compares the saved tier with the chooser's. The chooser's tier `i` covers distances above cut `i` and up to cut `i - 1` (`hlmt +0x34`, farthest first), and its fraction runs from 0 at the far cut to 1 at the near cut. A saved tier one finer is kept while the fraction is below `[0x0044ae88]` (0.8); a saved tier one coarser while it is above `[0x0045dc5c]` (0.2). Any other saved tier, or none, gives the chooser's.

`frame_models` never touches the lighting cache. Each walk holds its objects' records itself (`setup::cache_store`, [frame-scene.md](../../frame-scene/frame-scene.md), "6.1 Object planning on the render thread"), made from what the sim published and dropped with the walk.

`setup::lod_carry` carries the two rows across frames on the render side, per view and per object, keyed by the full handle (index and salt). Before the setup reads a record, `Carry::seed` gives the walk's record the rows the object's last frame left. After the walk, `Carry::keep` takes back what the setup wrote. Nothing writes the sim or the guest.

A reused handle has a new salt, so it starts from its published record's bytes, or a new record's, as in retail. A row goes once its handle names no live object, and every row goes with the map (`native_map_work::generation`). One retail case is not carried: a full lighting cache hands its oldest record to another object (`0x0003ddd0`), which starts fresh. The display views and first person carry nothing.

#### The entry and the run

Each record's parts come with the layers their items draw in ("The layers a part draws in" below). The item walk (`setup::record_parts`, `first_person_items::mounted_records_by`) reads each record's section parts from the mounted model (`ModelCoverage::section_parts`, built by `native_scene_lists::section_parts`), not from the guest's geometry cache at `mode` section `+0x34`, which `one_frame` never fills: a model only the native loader read, such as a weapon on the ground or a grenade, has no parts there. A record of a model with no coverage takes no parts, and the producer names the model.

The producer pushes a part's layer 3 as a scene part and hands the render thread a plan of its instances (`native_objects_glue/plan.rs`), which calls `LitObjects::plan_part_of` for each part in view order from the sealed scene and the inputs the producer took by value ([frame-scene.md](../../frame-scene/frame-scene.md), "6.1 Object planning on the render thread"); its other layers are layer items planned on the game thread with `LitObjects::plan_layer_item`. Unsupported model extraction, a layer with no stage and a part or pass that does not plan panic with the object or material gap.

What the producer takes, and what it panics on:

| Input | Read from | Gap |
|---|---|---|
| Node matrices | the body's block (`+0x116`, `+0x114` bytes) each frame (`scene_extract::layout::objects::read_nodes`); the palette rows from the same block (`palette::object_pose`). The overlay is private, so no palette is reused across frames | a dirty pose with a drawn section in the model's pose-section set (`0x000bd7b2` evaluates it at setup) refuses `Palette` |
| Sections | one record per region's selected section (`Walk::emit`), the root's then each attachment's | |
| Parts | each record's parts as the main view's item build makes them (`DisplaySection::parts`, `setup::record_parts`) | a record whose items do not read: `PartItems`; a part with layer 3 and no layer-3 program (the material's pass did not build): `one_frame: model … opaque section … part …: no layer-3 program`; a layer with no stage: `object layer … has no one_frame stage` |
| Topology | `ModelCoverage::triangle_lists`, every drawn part (`load_model`) | a part not drawn in the model |
| Lighting | the record's `+0x44` after `lighting::refresh` (below) | `Refusal::Lighting(LightingRefusal)`, by source |

A root object with neither the default lighting (body `+7` bit 0) nor a BSP light (`+0xd0`) takes its light from its own record's sample. Retail makes that sample in the setup: `0x0003db00` calls `0x0003dfe0` (`0x0003db98`), which paces it by the object's projected size, samples the lightmap at the object's centre (`0x000d1850`), blends or copies it to `+0x1c` and builds the light at `+0x54` from it (`0x000d4080`, `0x000d37f0`).

Nothing in one_frame runs that, and the setup's records are private, so a record is never sampled (`+8` stays -1) and the setup refuses `LightingRefusal::SampleDue` with the object, record, frames and size. Every dynamic object hits it at its first frame (a machine, a weapon on the ground, a vehicle). `0x0003dfe0` and its light build have no Rust port; the object sample it calls, `0x000d1850`, is `engine::sim_lightmap::object::sample`.

Every drawn part an item key can name (index below 256) is lit, with its layer passes (`native_objects_glue::has_part_index`); retail's record walk gives a section any number of parts (Delta Halo's `x05_building_debris` has parts 21 to 24 with layers 1 and 3). A pass that samples engine texture 27 binds the rasterizer data's default texture, as the table's case `0x00019ad5` does with no fog (`object_program::bind_default_engine_textures`, applied by `load_model_tinted`). A pass that samples engine texture 18 (a cinematic's `texture_camera` screen in layer 3) binds target `0x12`, the texture camera's picture ([texture-camera.md](../world/texture-camera.md)). A stage whose bitmap parameter names no bitmap (`TextureSource::Default`; Cortana's layer-15 `cortana_default_transparent_one_sided` stage 1) binds the rasterizer data's default texture: `0x000143c0` with datum -1 loads the rasterizer data's `+0x64` and image 0 (`0x000143ce`, `0x000143d1`).

#### The entry state

The native opaque stage supplies W depth, depth writes and clockwise culling. Each mounted shader supplies its own state overrides. The stage owns its planned draws until the graph records them for the view's targets. The layer items take the same states (`ObjectLayerEntry`), with the setup context's `c[18]` row for layer 1 (`entry_states`).

#### The layers a part draws in

The main view's record walk `0x00044ac0` gives each record's parts to `0x000449e0`, `0x00045ce0`, `0x000460d0` and `0x00041040` (kind 0, group 31, and-mask -1, or-mask 0; `0x00044bb0`..`0x00044c5c`). These are the first person's record-loop calls, so `setup::record_parts` runs that port (`first_person_items::records`) over the overlay's records, 32 at a time, with an empty sorted list. Per part it gives the shader (the record's override, else the material's), the level `0x0001bf50` picks by pixel size, and that level's layer word. A part the loop skips draws nothing: kind 0 or 5, no shader, no visible subpart, or the bit-21 skip.

A record in a camouflage group (cookie 1 at `0x004c152c + 0x24 * group + 0x20`) is made as `0x00044c90` makes it for `0x00041cc0`: no subpart mask (`0x000460d0` is not called), the shader the material's own unless the record has bit 15, the bit-21 skip only for a given shader, the part kept whatever its layers, no sorted entry, and its layers `(layers & and) | or` (`0x8000`, `0x40000` with the lighting byte `+0x76` at `0xff`, else `0x11818e` and `0x40000`, or `0xc0000` once the camouflage strength `[0x4b9f78]`/`[0x4b9f7c]` passes `[0x45dbd8]`; `first_person_items::Walk`). 
A record in a hologram group (cookie 3) is made as `0x00044c90` makes it for `0x000423c0` (`first_person_items::Walk::Hologram`): the handler hands it the entry's filter with every bit but 4 and 5 set (`or esi, 0xffffffcf`, `0x000423dd`; bit 0, which a record needs, is in it, so the mode's filter never rejects one), the masks -1 and 0 (the part's layers as the shader level gives them), no subpart mask, and its last argument 1, so the attachment's shader override is the part's shader whether or not the record has bit 15 (else the material's own, not "given"). As in a camouflage group the part is kept whatever its layers and takes no sorted entry of its own. Its sorted entry is `0x00042760`'s (`first_person_items::hologram_entries`, built after `0x000420a0` at `0x00040f2f`..`0x00040f35`): one per group of cookie 3, no sharing and no rectangle test, class 3, tie 0, depth 0 less the group's `+0`, centre the group's `+4`..`+0xc` unscaled, argument the group index and the builder's filter.

The handler `0x000423c0` draws the entry's parts in one call: the layers of the main view's list in its order (1, 3, 8 gated by `[0x4ba022]`, 20, 7, 2 gated by `[0x4ba023]`, 16), then 15 and 21 (`0x00044370` with EDI `0xf`, `0x15`), each when the list holds it. A part's sorted key is its group's entry as `0x000420a0` builds it (`first_person_items::camouflage_entries`; `0x00042850` is the MGS2 producer, not this one): each group of cookie 1 not yet held starts an entry (class 3, tie 0) and takes, in group order, every unheld group whose screen rectangle (`+0x10`..`+0x1c`) overlaps none of the entry's; its depth is 0 less the least group `+0`, its centre half the sum of the least and greatest group positions (`+4`..`+0xc`, scaled by `[0x45dbbc]`). The entry's `0x400` capacity is not modelled. Each record or part the loop leaves out is named in `render.object` (`DisplaySection::skipped`).

| Layer bit | Where it draws | Stage |
|---|---|---|
| 3 | slot 1, the opaque pass | a scene part, `ObjectsPass` (`plan_part_of`) |
| 1 | slot 1, before layer 3, into the accumulation target | `native_layers_glue::object_layer_ops`, emitted by the layer-3 plan before its stage |
| 5, 8, 20, 7 | slot 1, after layer 3, in that order (5 draws the PRT variant for an item with a PRT stream and the plain one without; a plain variant whose `prt` vertex program reads the PRT registers `v5`, `v6` the item's streams lack is retail's skipped draw, below) | `object_layer_ops`, emitted by the layer-3 plan after its stage |
| 2 | after the lights | `object_layer_ops` (`layer_slot`) |
| 17 | with the transparents | `object_layer_ops` (`layer_slot`) |
| 15, 18, 19, 21 | slot 9, the sorted list, one order with the structure's | `native_layers_glue::queue_transparents`, drawn by the view's layer 15 |
| 10, 11, 14 | the shadow stage's groups | `native_lights_glue/host/shadow.rs` gathers the open view's object parts (`ObjectRow`, `object_membership`) per light; no item here |
| 12, 13 | the light stage's sphere draws | `native_lights_glue/host.rs` `open_objects` takes the open view's scene parts the light's sphere meets; no item here |
| 6, 16 | water and fog | `native_water`/`native_fog` plan the structure's clusters and placements only (`scene_step::record_late`), so an object part's layer 6 and 16 passes are not drawn (a gap, not a stage) |
| 0, 4, 9, 22, 23 | nowhere | no pass on the disc holds them ([vibey-lighting.md](../lighting/vibey-lighting.md), "Pass taxonomy: the layers") |
| 24 and up | nowhere | panic: `object layer … has no one_frame stage` |

`native_objects_glue::frame::placed` is this table (`Opaque`, `Item`, `Elsewhere`), over every layer 0..=21.

A part of a Halo 1 material has no layers: the walk hands it over unread and the Halo 1 family draws it, opaque after layer 3 and transparent in slot 9's sorted list ([h1-shaders.md](../h1-shaders.md), "Objects in the frame").

A section can mix both kinds. Its opaque parts draw in the opaque pass and its transparent parts (alpha-blended, additive, alpha-tested: any shader whose level holds bit 15) in slot 9. Each layer item draws one pass, so a part takes one item per pass (`LitObjects::layer_pass_count`). The items draw at the item's level, but the sorted handler `0x00040f60` draws the template's level 0 passes of layer 15 (`[template+0x5c]+4`, its first row, `0x00040fbe`..`0x00040fd6`).

```mermaid
flowchart LR
  R[record parts: shader, level, layers] --> O{layer bit}
  O -- 3 --> P[ObjectsPass]
  O -- 1, 5, 8, 20, 7, 2, 17 --> L[object layer stage]
  O -- 15, 18, 19, 21 --> Q[queued sorted entries]
  Q --> T[layer 15, slot 9: one order with the structure]
  O -- 10 to 14 --> S[shadow and light stages]
  O -- 6, 16, 0, 4, 9 --> N[no object draw]
  O -- 24 and up --> X[panic by name]
```

**The sorted order.** Slot 9's layer 15 (`native_layers_glue/frame.rs`) puts the structure's transparent parts and the objects' entries in one list, structure first (its records come first in the walk), and orders it as `TRANSPARENT_SORT` (`0x0013df80`) with the comparator `0x0001e700` does (`layer_sort::transparent_order`, the key `layer_sort::SortKey`). The order is cut into runs of structure parts and object draws, one `LayerViewPass`.

| Entry | Class | Depth | Plane |
|---|---|---|---|
| Object part | `0x00040e10` on the shader's flags `+0x16` | the part's node centre along the view's forward, negated, less the record's depth bias (`0x00041390`, `first_person_items::SortedKey`) | none |
| Structure part | the same, on its shader | its bounds' centre, no radius | not read |

The structure's queue keys a part by its authored centre (a placement by its sphere's centre) and the plane its table holds (`native_scene_lists::transparent_bsp`). The one frame's key reads neither yet, so a structure part with a plane can sort differently from the game.

Tests: `transparents_sort_by_class_then_far_to_near`, `the_view_depth_is_negated_distance_along_the_view_less_the_radius` (`layer_sort.rs`), `object_entries_interleave_with_the_structure_by_depth` (`native_layers_glue/frame.rs`), `each_layer_of_a_part_has_one_place_or_none`, `a_mixed_sections_parts_split_between_the_opaque_pass_and_the_sorted_list`, `the_sorted_handler_draws_level_0` (`native_objects_glue/frame.rs`).

#### Load and residency

For a held Studio launch, `native_objects_glue::prepare_editor_objects`
starts decoding and uploading the requested map's object definitions
when boot mounts the preview VFS. Up to four readers feed the bounded
queue during guest startup. The worker keeps its GPU set private.
The game has not yet made its default palette (`[0x484DBC]`), so
stages 0..2 take the table its start-up copies into it (`0x468848`,
`native_world_glue::default_scene_palette`): their `P8Bump` bump maps
and cutouts decode as the D3D path samples them.

At activation the object loader identifies the requested level by the
active slot's filename when it qualifies the cache name. This uses the
same rule as telemetry and keeps two sources with the same bare name
distinct. The loader checks the level, checksum, metadata,
definition order, stream formats, live cube mode, the palettes bound at stages 0..2 and those used
for decoding. A mismatch or a failed preparation takes the normal load
path. Only the activation worker publishes the full set, including
skies, developer models and shadow casters. It publishes in the two phases below;
the reader skips the definitions the preparation built.

Objects enter the graph once their map load publishes resident models and the material pipelines are ready on a following frame. A completed load without models, a missing requested variant or a failed pipeline compilation raises a named error.

The activation hook starts a utility-priority worker for the mounted map. It reads every object palette in the mounted scenario, including entries with no placement, and walks those definitions first, then the map's skies, followed by the remaining object tags. It decodes each distinct render model once, creates its GPU resources and submits its texture uploads.

It publishes the models in two phases over one set of draw-set, coverage, Halo 1 and Halo 3 handles (`native_objects_glue::publish`, `phase_models`), so the loader keeps uploading into the sets the first phase offered:

```
palette defs ─ skies ─ [phase 1] ─ rest of the tag index ─ far models ─ [phase 2]
                          │                                              │
                 index: the palette                              index: every definition
                 covered: the palette's definitions              covered: none (all)
```

- Phase 1 comes after the scenario's palettes and the skies. The state records the definitions it resolved (`MapState::covered`) and the models carry the index, Dev models and marker variants so far.
- Phase 2 comes after the rest of the tag index, the far models of the 3D sky preset and the release of the decoded images. Its tables hold phase 1's, it keeps phase 1's frame so nothing leaves residency, and it clears `covered`.
- A load that was replaced publishes neither phase. Each render model's assets are finished for the palette once, by the first phase that holds it.

The map load's poll (`Glue::poll`) answers resident once a phase is published and every live object's definition is covered (`covers`): the first game frame waits for the models of the objects it has, not for every object tag in the map. The live definitions are read from the sim's object pool (`scene_extract::layout::objects::live_definitions`). An object whose definition is in the rest of the tag index is not resident until phase 2; its walk gives the guest's draw (`ObjectWalk::Unresident`) until then.

The first swap after publication makes the models eligible for native draws, and later spawns share those models. The indexed emitter handles resident-plan misses while the models, bindings and target pipelines warm.

Map activation and snapshot reload invalidate the previous load's work. A pass that already committed holds its models until recording ends. The last reference sends their GPU resources to the shared map retirement worker for destruction. First-person models use the same worker.

#### Live edits

A paired editor's live edit changes the map file as the raw overlay serves it ([realtime-edits.md](../../../apps/studio/realtime-edits.md), "The native refresh"). The hot-edit glue pushes each edited render model and bitmap image onto `render_bridge::native_edits`. When models are resident, the objects' glue drains its share at the next walk or preload, one refresh at a time, onto a worker (`native_objects_glue::refresh_models`).

| Edit | Result |
|---|---|
| Render model the load made native | loaded again from the file as the load does (`load_model`), uploaded into a staging set and moved into the draw set under its lock (`LitObjects::move_model_into`), with its new coverage and the load's residency |
| Render model that no longer loads natively, or whose node count changed | leaves the native path (`LitObjects::remove_model`); its parts keep their D3D draws from guest memory, and the log says why |
| Bitmap image | decoded again at each stage that samples it, every program texture made from it rewritten in place (`LitObjects::rewrite_image`); another size, level count or format keeps the loaded pixels until the map reloads |
| Shader, template, pass or vertex shader (`Edit::Shader`) | each resident model with a part whose shader is built from it is loaded again the same way (`LitObjects::model_shaders`) |
| First person | the same rules on its own set (`native_first_person_glue::refresh_edits`): an edited model is asked of its loader again under its first key, from a map opened again; an edited image is decoded again and rewritten (`native_first_person_load::refresh_images`) |
| Editor and Theater | their `GpuModels` replace a model under its index with `GpuModels::replace_model` |

The sun's caster models (`native_render::sun_casters`) keep the geometry they loaded.

#### Shared program resources

Because the load walks every object tag, a multiplayer map uploads a few thousand material programs. They repeat a small set of generated shaders, stage layouts and samplers, and a material's passes bind the same bitmaps. One `LitObjects` set makes each of these once (`object_program_gpu::Shared`):

- the module's shader cache slot with its pipeline layout and pipeline table per WGSL and stage layout;
- a bind group layout per entry list;
- a sampler per descriptor;
- a stage texture per stage index, bitmap image (or the objects' lightmap stage) and signed channels.
- a copy of each module's WGSL (`intern_wgsl`); a program empties its pass's own string once its module exists and reads the shared copy for the stipple variant.

Camouflage and shield passes share one index list per section and one vertex gather per declaration in `object_program_gpu::lit_overrides`. The base keeps separate lists because its materials can omit parts. Each override retains its shader identity and any layer refusals.

Below the sets, `native_render::shader_cache::module` keeps one `wgpu::ShaderModule` per process, device and 128-bit source key, so a source naga has parsed is not parsed again by another set, layout, world program or decal program; threads asking for the same source at once share one parse. `render.scene` lists `native_shader_module_parsed`, `_reused` (parses avoided), `_refused` and `_released`. The module is cached, not the naga IR: wgpu has no on-disk shader cache on Metal, and the pipeline archive (`pipelines.rs`) already persists the compiled variants.

A `wgpu::ShaderModule` keeps the naga IR it was parsed from for as long as it lives (wgpu's Metal backend writes each pipeline's MSL from it), which came to about 125 MiB over the few hundred modules a map leaves behind. The cache therefore keeps each source and owns the modules: a program (`pipelines::Pipelines`) parks its module there and each pipeline build asks for it (`shader_cache::ask`), and when the last pipeline job of a burst ends with nothing queued and no load reading models (`shader_cache::settle_when_idle`), every made module of the device is taken back (`shader_cache::settle`) and its IR frees. A variant asked for after that is still built as before, its module parsed once more from the kept source on the build's worker; at steady state nothing is asked for and nothing is reparsed. The kept sources' bytes are gauged as `native.shader_module_source_bytes`.

The object load reads, parses and uploads side by side. `native_objects_glue::LoadAhead` starts model readers: half the cores, at most four (`reader_count`), for a load larger than the queue, and one for a smaller load; none when `H2_SHADER_THREADS=0`. Each has a map handle (`opened_with`, metadata shared by `Arc`) and its own decoder.

Under a short lock each reader reserves the next upload slot in a shared queue of at least four and two per reader (`queue_depth`), resolves the definition and claims its render model if it is the first use. It releases the lock before reading geometry, materials, images and caster cutouts.

The readers share one `shader_cache::Prewarm` for the load. It deduplicates before copying and sends cache slots to workers, so a worker can start parsing without hashing the source again. The loader thread uploads meanwhile, in the reader's order (the scenario's palettes, the skies, then the rest of the tag index: `LoadAhead::items`), and finds each module made or being made:

```
slots:    d0        d1        sky       d2  …  (ordered even when d1 finishes before d0)
             │ model   │         │
loader:      upload d0 ─ upload d1 ─ upload sky ─ upload d2 ─ …
             │ sources
workers:  [parse][parse][parse]…  (H2_SHADER_THREADS, default cores − 2, at most 8)
```

- A reader sends each definition's resolved variant, absence or refusal. Only the first definition of a render model carries its geometry and programs. The uploader consumes the same resolution even for a shared model. The loader takes message `n` before it uploads definition `n` (`LoadAhead::wait_for`), so it never waits for a model the reader will not send. A model the reader did not read (a Forge twin, a reader that stopped) is read at its upload.
- Each reader's stage palettes join the loader's in `Models::palettes` (`merge_used_palettes`), and its decoded images go when it ends. The readers and the loader decode each bitmap once between them: their decoders share one `stage_images::SharedDecodes`, whose tables (`OnceTable`) are keyed by (bitmap, image) for a cube or volume and by (bitmap, image) plus, for a palettized image, the first stage holding its palette, for a 2D stage image. The first asker of a key claims its slot and decodes with no table lock held; any other asker of that key takes the same `Arc` (blocking on that slot alone while it is made) instead of decoding again. A decoder still keeps its own image map and records. `render.scene` lists `native_stage_image_decoded`, `native_stage_image_shared` (decodes avoided) and `native_stage_image_waited` (of those, asks that blocked on a decode in progress). `load_objects` empties the tables once its last model is uploaded. The reader prepares caster alpha tests from the same decoded images as the materials. A model read at upload uses the uploader's decoder for both. Each decoder remembers confirmed 2D shapes by bitmap and image while keeping palette expansions separate.
- The prewarm lives until the loader has uploaded its last model (`LoadAhead::finish`); a load that ends early closes the channel, and a reader waiting to send ends.
- Each source is still parsed once: a worker skips a slot that is made, and an upload that reaches a source first parses it itself.
- The first ask of a source a worker made counts as neither parsed nor reused, so the counters read as they do with no workers.
- Each worker allocates under a heap tag of its own (`render.shader_module.<n>`), so the workers do not share one tag's counters on naga's many small allocations.
- `H2_SHADER_THREADS=0` (and the browser) turns the read-ahead off: no reader starts, each model is read and uploaded in turn and its asker parses each source.

The measurement is in [notes/2026-12-05-parallel-shader-modules.md](../notes/2026-12-05-parallel-shader-modules.md).

The compile before the upload is shared the same way: `object_program::object_pass_with` keeps each result (a refusal too) by its inputs (pass tag, resolved implementation, animated properties, vertex program words, supplied registers, fetch modes, lightmap and blend flags) in a `PassMemo` for the length of the object load (`load_objects` empties it at its start and end). The models of a map repeat the same implementations over the same vertex programs, and each camouflage and hologram shader compiles over every model, so without it each was translated again per model. `render.scene` lists `native_object_pass_compiled` and `native_object_pass_reused`. A taken material's refused implementation logs once per implementation and reason, not once per model.

Each program keeps only its own bind group. A stage whose image is missing gets a black texel that is never shared.

A load keeps no decoded CPU image: `native_objects_glue::load_objects` calls `stage_images::release_decoded` once every definition and sky model is uploaded, and the reader's decodes go when it ends (the first-person and Halo 1 loads release once their model is), so the GPU texture is the only copy (`native.decoded_image_bytes` falls back) and a bitmap several models share is decoded once across the readers (`SharedDecodes`). A reader makes the stage textures of its model too (`LitModelInput::upload_textures`, after it offers the model's sources to the prewarm): the first reader to reach a stage image (the `StageImage` key above) biases its signed channels, creates the texture and writes its mips, other readers take the same view (`StageTextures`), and the program input carries the view in `LitProgramInput::uploaded` in place of the image. The loader's `Shared::adopt` keeps the first view per key, so its upload of a model does buffers, bind groups and module lookups but no per-image work; animated-frame images and models read at the upload (a Forge twin, `H2_SHADER_THREADS=0`, the staging sets of a live edit) still upload on the calling thread. `render.scene` lists `native_object_stage_texture_prepared` and `native_object_stage_texture_shared`, and `h2 agent loads` splits `setup_object_upload_ns` into `setup_object_upload_textures_ns`, `setup_object_upload_buffers_ns` and `setup_object_upload_modules_ns` (the last includes a wait for a prewarm parse in flight).

A staging set (`LitObjects::empty_with_layout`) starts with nothing shared, so a refreshed model uploads its edited images again. An image rewrite (`LitObjects::rewrite_image`) writes the shared texture, so every program that binds it sees the edit. `LitObjects::created` counts what a set made. The size of the saving is in [notes/native-objects-resources.md](../../../graphics/notes/native-objects-resources.md).

The palette status (`scene_palette_*` in `render.scene`) distinguishes pending definitions, explicit null model references, failures, partial native coverage and resident definitions. A resident definition has a published model and a layer-3 material program for every drawn part and declared implementation across the model's sections.

Material LODs with different base passes and parts outside the native object renderer's coverage keep the definition partial. Extraction checks the model's published upload as well as the selected part's native coverage. A failed GPU lookup for a covered part keeps the run's guest draws (`native_objects_walk_unresident`).

#### Object setup

```mermaid
flowchart TD
  C[OBJECT_RENDER_SETUP 0x00133790] --> S{setup_call can build the whole output from the registers?}
  S -- yes --> N[publish records, palettes, node rows, lighting, stamps, residency requests in one turn: object_setup_native]
  S -- no --> F[unimplemented!: scene lists: ObjectSetup at 0x133790: cause]
```

`OBJECT_RENDER_SETUP` (`0x00133790`) is answered by `native_scene_lists`' seam (`setup_call`), an `implement` marked `replaces_guest`. The setup builds the whole call's output from the call's registers: the render records, the palettes and node rows, the lighting bytes, the animation and geometry cache stamps and the residency requests, all staged and published in one turn in the guest's visit order, with AL and the "not drawn" registers. Such a call is counted `native_scene_lists_object_setup_native`.

A call the setup cannot build (a refusal of `Refusal`: memory, layout, x87 or MXCSR state, object model, lighting, palette, residency) is a gap: the frame step logs the refusal's text once for the object and skips it (`native_objects_glue/frame.rs`); the guest body never runs. The causes include:

- a root object's due light sample when no light sample pass ran before the call (`lighting::refresh`, `light_sample` gives `Sample::Due`);
- a pose retail changes at setup time, a locked pose, or a palette out of bounds (the sources are below).

`Refusal::Palette` carries a `PaletteRefusal` that names its source and values (`native_scene_lists.rs`), and the one_frame panic prints it (`object ... model or pose extraction: Palette(...)`):

| Source | `PaletteRefusal` | What retail does there |
|---|---|---|
| a dirty pose with a pose-dependent section drawn (`palette::object_pose`) | `DirtyPose { section }` (one_frame: `FrameModelsError::DirtyPose`, a gap: the object is not drawn and `native-objects: object ... not drawn until a tick builds its pose` logs once, until a tick's end build clears it) | evaluates the pose at `0x000bd7b2`; a biped with body `+0x34b` set is skipped (`0x000bd71d`). The tick-end build leaves none ([sim-render-split.md](../../sim-bridge/sim-render-split.md), "2. Node matrices") |
| a speaking unit's record block (body `+0x110`) with no records, over 256, or fewer than the model's nodes | `OverlayRecords { size, nodes }` | draws scratch rows it never copied |
| an overlay clip whose graph or element does not exist | `OverlayClip { clip }` | reads through a missing graph |
| the animation kernel declining an overlay's `0x002798a0` call; flag arrays past the 32-byte node mask; a rebuild parent outside the records | `OverlaySample { element, decline }`, `OverlayMask { bytes }`, `OverlayRebuild` | |
| the unit pose tail's adjustments (`setup::adjust`): an unmasked SSE exception, or a marker group over the lookup's bounds | `UnitNodeAdjustments` | turns two nodes at `0x000bd934` |
| the frame path: the drawn pose the sim published for the unit did not build (its reason logged once) | `PublishedPose { object }` | draws the speaking copy or the turned nodes |
| a negative state offset at body `+0x33e` or `+0x12a` | `StateOffset { field, offset }` | reads before the body |
| the body's node matrix block too small for the model | `PoseBlock { position, size, nodes }` | |
| a locked pose under the pose or sky override; a first-person model over 64 nodes | `LockedPose`, `FirstPersonNodes { nodes }` | |
| `palette::size` and `palette::fill`: over 127 nodes or 255 weights, a total of 0 or over 65535 rows, a blend table missing | `Size`, `Total`, `Nodes`, `Blends` | |
| a non-finite pose or rest matrix, blend weight or composed row; a blend or remap row past the rows built; a mounted node map missing; rows past the reserve | `Matrix { node, rest }`, `BlendWeight`, `Row`, `BlendRow`, `RemapRow`, `NodeMap`, `Reserved` | |
| a render record with no readable node rows (`frame_models`, the first-person producer) | `NodeRows { record }` | |

`Refusal::Unsupported` carries an `UnsupportedRefusal` and `Refusal::ObjectModel` an `ObjectModelRefusal` (`native_scene_lists/refusal.rs`), each naming its check and values, and the one_frame panic prints them (`object ... model or pose extraction: ObjectModel(...)`). The checks `frame_models` can reach:

| Check | Refusal | Retail |
|---|---|---|
| MXCSR or the x87 control and tag words are not the setup's | `FloatState`, `X87Control`, `X87State` | runs under any state |
| a gather's view that is neither the main view (kind 0) nor the light view (1, 2) | `View`, `ViewAddress` | |
| the model chooser's inputs or a fade byte out of range; a projection that is not finite | `LodInputs`, `LodByte`, `Projection` | |
| a render record with the auxiliary-state or stencil bit | `RecordWord` | |
| a root with camouflage under `private` | `Overlay` | draws the overlay passes (`Walk::visit`) |
| (not a refusal) a function or camouflage overlay's group under `private` | none | takes the next group from the counter its caller passes (`[counter]++`); a private walk has no caller, so `Walk::private_groups` counts, and the private consumers (`model_records`, `frame_models`) ignore the group number |
| the record writer's model or section flags | `RecordModel`, `Quantize`, `Rect`, `RectLimits` | |
| a frame path record with flag `0x40` (a subpart mask from the view's pool, which the walk never asks for) | `SubpartMask` | takes words at `MAIN_VIS` `+0x25c` (`0x001332b0`) |
| a model that has a parent (root only), is hidden by the view's flags (body `+4` bit 31, which a biped's and any object with collision and physics models carries, hides nothing: retail's setup `0x00133790` and walk `0x00133ab0` never test it); in the display views also one that is not opaque (`frame_models` draws a fading one: each record's fade byte, `DisplaySection::fade`, masks its layer 1 and 3 draws with the stipple, [native-objects-fade.md](native-objects-fade.md)) | `Presentation` | |
| a first-person root, or a root with a first-person or camouflage overlay, in `frame_models` (function and variant overlays draw through `Walk::visit`) | `RootOverlay` | |
| more model slots than the table, an unmounted model's node maps | `ModelSlots`, `NodeMaps` | |
| a saved LOD byte over 5; a chooser limit or fraction out of range; no tier that draws every active region (`Highest`) | `SavedLod`, `LodInputs`, `LodFraction`, `NoTier` | picks by distance and draws what the tier has |
| region, permutation, section, variant or blend-group indices past their tables | `RegionCount`, `PermutationBytes`, `Permutation`, `Section`, `VariantIndex`, `VariantRegion`, `SectionIndex`, `BlendLod`, `BlendGroup` | reads the table as is |
| an attachment whose object function the evaluator declines (`functions::value` returns `Err`: the map's constants do not load, or a name or object state `sim_objects::functions::evaluator` does not answer) | `FunctionOverlay` | `0x0004c043` calls `bab40(object, function, &value)`: the scripted override (body `+0xc0` bit 9, `0x0010aac0`), then the built-in names (0 and `one` 0x030005a6 answer 1.0, `zero` 0x040005a7 false, `0x000bac8e`), then the export evaluator `0x000ba8c0`. `setup::sections::overlay_value` asks the Rust evaluator (`engine::sim_objects::functions::library::function_answer`, the one the shader function values use) for the last two, so an export function or a scripted override draws its overlay with the value as alpha (above the distance epsilon; false is 0). A decline is `FrameModelsError::FunctionOverlay`, which the frame step logs once and draws nothing for |
| a render record's owner that does not read as a frame object | `OwnerRead` | |

A record's lighting class (`0x0002d000`, `records::light_class`) is 2 for the structure's lightmap instance or an object with the default lighting, and 3 otherwise. An object with a lightmap placement (body `+0x134` for slot type 6, below `0x7ff`) in a map whose lightmap group matches the active structure is class 1 when the group's row for the placement names the model (`+8` of the tag data) and the block the placement maps to (`group +0x44`, `+0x64`, `+0x5c`) is resident (`0x0012de70(block + 0xc, 3)`, `setup::touch_resource`; its cache stamp joins the record's writes). A model the row does not name, or a block that is not resident, is class 3.

With mounted geometry (`frame_models`) nothing services the guest's resource queue, so a lookup that would need a queue entry, a priority raise or a stall (`Refusal::Residency`) leaves the block not resident: class 3, and the same for the model's extra resource (a resident extra resource sets effect bit 6 and caps the model tier at 4: `0x0004bda5`..`0x0004bdb4`, `0x0004be5f`). A mounted section is resident by its node map (`sections::pick`); the guest's cache is not consulted for it.

The frame path takes the group's test and each placement's row and residency from the view's published lightmap (`ObjectRecords::lightmap`, [frame-scene.md](../../frame-scene/frame-scene.md), "6.1 Object planning on the render thread"), answered by the same mounted lookup when the sim publishes; a placement it did not publish is a named refusal (`LightingRefusal::Placement`).

#### Cinematic lighting

A script lights a cutscene object from the scene block (`[0x004de2f4]`), not from the object's lightmap sample.

| Builtin | Retail | Stores |
|---|---|---|
| `cinematic_lighting_set_primary_light` (`0x002a2280`) | leaf `0x000bbfc0` (`hs_runtime::host::leaves`) | direction `-(cos b cos a, sin b cos a, sin a)` (`a`, `b` the two reals in degrees, the first scaling `sin a`) at `+0x48`, copied to `+0x28`; colour at `+0x3c` as given; falloff `[0x0044ae88]` at `+0x34`, `+0x38`; `+0x6c` word `0xffff` |
| `cinematic_lighting_set_secondary_light` (`0x002a22d0`) | leaf `0x000bc070` | the same direction at `+0x60`, colour at `+0x54` |
| `cinematic_lighting_set_ambient_light` (`0x002a2320`) | `world::ambient_light` | the three reals at `+0x1c` |
| `object_uses_cinematic_lighting` (`0x002a2230`) | `0x000bbf80`, `object::flag_1000000` | body `+4` bit 24, which is byte `+7` bit 0 |

An object with that bit reads the block as its light. The setup copies `0x54` bytes from `scene + 0x1c` to its record's `+0x54` (`lighting::refresh`, retail `0x0004ba21` over `0x0003db22`), so the lighting's `+0x10` is the ambient, `+0x30` the primary colour, `+0x3c` its direction, `+0x48` the secondary colour and `+0x54` its direction. Vector inputs 15, 14, 17 and 16 read those (`layout::object_lighting::vector_input`), as does the shadow caster's direction (`scene + 0x28`, `nearby_casters`).

The record's own sample is never made for it (`sample_targets` skips it), and its light class is 2 (`records::light_class`), which picks the layer-3 pass's implementation 2. The copy runs when the palette is not reused, as retail's does. The tests: `leaves::cinematic_light_tests`, `lighting::a_cinematic_lit_object_takes_the_scene_blocks_lights`.

#### Speaking units

A biped or vehicle whose dialogue state `S` (body `+i16 [+0x33e]`) passes `0x0010db60` (sequence `+0x36` on, and phase `+2` in 1..6 or fade `+0x40` at least `[0x45dbdc]`) or `0x0010edd0` (a clip at `+0x5c` and one of the 13 channels at `+0x6e` non-zero) is drawn from a copy of its pose (`0x000bd7ca..0x000bd907`). The setup builds that copy on its staged overlay (`native_scene_lists::setup::overlay`) and the palette composes from it; the sim's records and matrices are never written, so determinism is untouched.

The frame path's walk builds no copy. The sim builds it at publish, the overlay and the node adjustments below together (`setup::publish_answers::pose`, `palette::drawn_pose`), and publishes the model's node matrices (`frame_scene::DrawnPose`). The walk stages them where retail draws the copy (`0x4d8f20`) and composes from them (`palette::object_pose`); a unit with nothing published draws the sim's pose, and a copy that did not build is `PaletteRefusal::PublishedPose`, its reason logged once.

#### Object function inputs

A shader property whose input is not game time (`input` non-zero) or whose range input is named reads the object's function value: `0x0001b230` calls the current lighting's callback (record `+0x48`, `0x000be8b0`) with its context (`+0x44`, the object) and the name. The callback is `0x000bab40`'s value of the name, or 0 when `bab40` answers false. The cutscene bipeds' skin and hair constants (layers 1, 7, 15, 17) are driven this way.

The draw has no guest memory, so the setup evaluates the names (`native_scene_lists::setup::functions`): the distinct non-zero inputs and range inputs of the properties of the shaders the object's parts draw with (`shad +0x20` postprocess, its `+0x3c` properties), through the object-function evaluator (`engine::sim_objects::functions::library::function_value`), plus the zero name.

The frame path's walk (`frame_models`) runs no evaluator. The sim evaluates the names of each object the walk draws at publish (`setup::publish_answers::functions`, into `frame_scene::ObjectFunctions`; `view::walked`: the visible roots but the first person's owner, and their attachments, not a root published only for its attachment's light): name 0, the inputs of every `shad` the object's records can draw with (its render model's materials, `mode +0x64`; the camouflage shader `[0x00485a80] + 0xd0`; the hlmt's variant overlay row `+0x64` at `+0x80`, `+0x88`, `+0xec`, `+0xf4`; the function overlay's shader `+0xf4`) and the function overlay's name (`+0xf8`). The walk gives each lighting the names its parts' shaders read from those answers (`functions::fill` with the records); a name the sim did not publish is logged once (`object function unpublished`) and left out. The function overlay's alpha takes the published answer too (`functions::published_value`).

The first person's arms and weapon are not the frame path's: their walk (`viewmodels::extract`) evaluates their names itself (`functions::give`) and poses them from the first-person rows.

The evaluator runs at the setup's MXCSR with the precision flag sticky (`0x1fa0`): its exact path needs it, and the setup keeps no MXCSR, so the values are the ones retail computes at `0x1f80`.

The values go in the lighting copy (`frame_scene::Lighting::functions`, 24 names at most). The pass compiles from a baseline where every value is 0; each draw samples with the object's values (`object_program::animated_blocks`, `PassAnimation::sample_with_inputs`).

The evaluator answers the base level's imports and the type levels': the weapon's (`ff5f0`), the machine and crate levels' (`11bd60`, through the physics component's `1d3550`), the unit's (`c6b90`, with `d1210`), the biped's (`de3b0`), the vehicle's (`f6d10`: ratios `f78b0 (x, y)` of a speed over a limit from `f78e0` or a definition field, and the flag tests `f5d70`, `e6fe0`, `f8070`, with x87 products in precision-control order and f32 stores where retail stores), the projectile's (`fbe70`) and the device's (`106d70`; `sim_objects::functions::evaluator::{levels, types}`, the vehicle's in `types/vehicle.rs`).

The base level's emblem names (`bc970`, through `bcfa2`: the emblem toggle and active names, the foreground and background indices and the two flag names; the colour flags and indices are body `+26`, `+24`, `+25`) and the unit's animation ratio (`1c6e30`: the record's position `+1c` over its clip's frame count, the clip resolved as `1daea0` does without its preload) are answered too. A level asks the next one for a name it does not know, as `108d90` does. The base level's facing angle (`bcc77`: `b8bd0`'s first node, `fpatan` of its `+4` and `+8` at the caller's x87 control word stored as binary32, `bff60`'s wrap into a half turn either side, scaled and offset, clamped; a node whose `|+c|` is not under `[45dbe8]` answers 1.0) is answered in `Eval::facing`. The first person's arms and weapon take their values the same way (`setup::viewmodels` through `setup::functions::give`, over the shaders of the parts that object's records draw).

| Declined (the guest's) | Why |
|---|---|
| a base callout (`bca70`, `bcbb0`, `bcad0`, `bcb10`, `bcb60`, `c18e0`) | calls the evaluator does not carry (the clock names `bcad0`, `bcb10` and `bcb60` read the wall clock through `139030`) |
| the weapon's game type 9 value | `162b70` |

A scripted override (body `+c0` bit 9) is answered here from the script variable table (`Library::value_scripted`, as `bab40` asks `0x0010aac0` first, and `ba8c0` asks it for each export's input name). The table at `[0x005107f4]` has 32 rows of `0x14` bytes (name, start, end, start tick, length in ticks) and, at `+0x280`, each row's object handle. The first row of the object and name gives `end` once `tick - start tick` reaches the length (signed compare) or the length is 0, else `start + (elapsed / length) * (end - start)` with the tick at `[[0x00510c54] + 8]`.

No row goes on to the built-in names and the exports as for any object. A cutscene's projection (Cortana's hologram) is such an object: the script's `object_set_function_variable` writes its rows. In the sim the typed `bab40` (`sim_objects::functions::values::value`) makes the guest call of `0x0010aac0` for an override.

A declined name leaves the draw its refusal `animated constants: object_animation`, and the setup says the name and the reason (`Decline::name`) once a run (`object_functions`, `object function declined`). The plasma shields' names are `shield_hit` (the Master Chief's, property 1) and `shield_glow_source` (the Elite's, properties 1 and 20), exports of the biped definition driven by the base level's `current_shield_damage` (body `+f4`); the emblem parts' are `emblem_toggle_foreground`, `emblem_foreground_index` and `emblem_background_index`; the skin's, `shield_vitality`, `elite_burnt` and `scripted_object_function_a` (world `+70`). A lighting whose callback is not `0x000be8b0`, or no lighting, gives no values: only game-time properties read.

#### Unit node adjustments

A biped or vehicle whose pose tail holds (`0x00113260`, `palette::adjusts_unit_nodes`: the unit's animation manager has a graph, body `+0x148` bit 15 or `+0x137` bit 0 is set, and `[0x4686a4]` is on) has up to two nodes turned towards a point after the overlay (`0x000bd934`, `0x001132f0`; `native_scene_lists::setup::adjust`). The target is the scripted look point (body `+0x1a4`, `+0x148` bit 15, as cutscenes set) or the first local player's record (`0x0014dde0`, `0x0016f3a0`).

```mermaid
flowchart LR
  N[nodes at body +0x1f6, +0x1f7: below the node count, set in hlmt +0xa4] --> T[target point]
  T --> M[marker 0x4000095 of the unit or its marker owner: 0x000b8d30]
  M --> A[0x00112e20: frame from the marker's axes at the node, yaw and pitch to the target, clamped, composed]
  A --> D[node matrix in the drawn copy at 0x4d8f20]
```

The limits are `[0x45dcd4]` (yaw) and `[0x45dcdc]` (pitch). SSE arithmetic is the guest's (`sim_core::det::Fp`); the x87 steps run in binary64 and round once to the stored binary32. The sim's matrices are never written.

```mermaid
flowchart LR
  P[records body+0x112, matrices] -->|copy| C[0x4dc2f0, 0x4d8f20]
  C --> K[channels 0x0010ec00]
  K --> F[facial 0x0010e530]
  F --> R[rebuild masked nodes 0x000bd897]
  R --> D[palette::fill draws 0x4d8f20]
```

| Step | What is sampled | Frame | Weight |
|---|---|---|---|
| channels (`0x0010ec00`) | clip `S+0x5c`, once per channel `i` with a level, interpolated | `2i + S+0x40`, when 0 to the clip's frames | level `× [0x54764c]` |
| facial, fade above `[0x45dbdc]` (`0x0010e530`) | clip `S+0x30` | 0 | the fade |
| | clip `S+0x34`, per track `t` of 12 whose frame is in the clip and weight at least the floor | `i8 S+0x44+t` | `i8 S+0x50+t × [0x547648] ×` fade |
| facial, fade exactly 0, phase 1..6 | clip `S+0x34`, when it has over 17 frames | 17 | phase `× [0x45dc64]`, or `(7 − phase) × [0x45dc20]` from phase 3 |

Each sample is `0x001c6f60` into `0x00279d80` into `0x002798a0`: the frame clamped as `0x001c6560` does, the clip's element and data resolved as `0x001daea0` and `0x001dd7c0` do (the animation cache's resident branch of `0x001237e0`, with its use stamp), then `engine::sim_anim::evaluate` and the kernel `sim_anim::sample` over the record copy. Every clip that sampled ORs its flag arrays into the 256-bit node mask, which starts as the hlmt's `+0xa4` (`0x0020adf0`). The masked nodes from node 1 are then rebuilt with `sim_anim::build_matrices_guest` (`0x001421f0`, `0x00142a60`), in index order, and the first pose initialises the cutoff `[0x55ebb0]`.

The graph preloads (`0x001dd9d0`) are cache requests, not pose changes. The setup does not repeat them: the tick end requests the clips at state `+0x30`, `+0x34` and `+0x5c` of every biped and vehicle with a graph (`engine::tick_poses::preload_overlays`), so they are resident when the unit speaks. A clip whose resource is still not resident or being read (`OverlayUnresident`) is left out of the blend and the unit draws without it for those frames; retail's get (`0x001237e0`) would load it and wait, which the render never does.

The tests (`setup::overlay`) work the facial, channel and transition overlays and the rebuild by hand; `both_arm_sections_use_their_own_pose_or_return_the_whole_setup_to_the_guest` draws the copy from the whole setup.

`Refusal::Lighting` carries a `LightingRefusal`, the source and its values, which the one_frame panic prints (tests in `setup/lighting.rs`):

| Source | Where | Values |
|---|---|---|
| `CacheFull` | `lighting::cache`: `0x0003ddd0` gives -1 | the object |
| `BspLight` | `lighting::refresh`: body `+0xd0` past the structure's `+0x22c` | object, index, count |
| `SampleDue` | `lighting::refresh`: the light sample pass did not refresh a root whose record is due a `0x0003dfe0` sample, or a sampled record (`+2`) that is not both lit (`+3`) and held (body `+0xc1` bit 0), so retail rebuilds its `+0x54`. The frame path (records held) keeps a record sampled before: it draws with its last valid lighting while the sample retries, and only a record never sampled is refused | object, record, last sample frame `+8`, frame, `+2`, `+3`, period, pixels, and the cause: the pass did not run (`NotRun`), no lightmap store (`Store`), or the port stopped (`Port`, its `light_constants::Error`) |
| `ChildOwner` | `lighting::refresh`: a child's record is not its own when it copies its root's | object, owner |
| `RecordOwner` | `sections::prepare_model`: the record's `+4` after the copies | object, owner |
| `History` | `sections::pick`: a third-person model in a view outside 0 to 3 | body |
| `RenderRecordPointer`, `RenderRecordOwner`, `LightingRead` | `frame_models`: the render record's lighting pointer, its owner, `frame_scene::Lighting::read` | record, lighting, owner |
| `FirstPersonOwner` | `viewmodels::extract`: a first-person record the private walk did not write (`Walk::records`: each record `emit` wrote, with its slot's lighting owner and the cache record's `+0x44`, `sections::Model`); the owner is the walk's, not read back from the render-state cache, whose high-water mark or alignment a reused record can fail; the record's lighting is the setup's copy, `frame_scene::Lighting::read` at that pointer | record |

The sample's period is the frames a sample lasts by the object's projected size: 3, 6, 9, 15 or 45 frames above the thresholds at `0x0045e17c`, `0x0045e314`, `0x00445420`, `0x0045dc94` and `0x0045dc00`, else 60 (`0x0003e07c..0x0003e0c5`).

##### The light sample pass

Retail's setup `0x0003db00` refreshes a root's lighting record with `0x0003dfe0` at `0x0003db98`. The setup's build is staged and has no collision world, so one_frame runs that call first, per game view, between the visibility gather and `frame_models` (`one_frame::game::sample_lighting`, `native_scene_lists::sample_roots`).

The pass takes each visible handle that is drawn (not suppressed, opacity above 0 at the distance `frame_models` fades it at: the camera distance over LOD Distance's reach, `draw_reach::objects`) and is a root lit by its own record (body `+7` bit 0 clear, `+0xd0` -1). It gets the record (`0x0003ddd0`) and runs `0x0003dfe0` on the runtime's guest, with the pixels the setup uses. The call's frame is `SAMPLE_FRAME_DEPTH` below the entry's ESP. The setup's root arm then takes a record the pass refreshed this frame as done. A root the pass stopped on is still `SampleDue`, with the pass's cause.

A root whose saved palette the setup reuses this frame is not refreshed, as retail's setup does not call `0x0003db00` for it (`0x0004b7ae`): its record names the object, has a palette (`+0x4c`), its view's LOD byte (`+0xbc`) is set and its token (`+0x50`) is this frame's and view's (`palette_reused`). The pass records it as done.

The pass and `frame_models` take an object's fade at the same distance, so a root the frame path draws past retail's disappear distance is sampled there too. A drawn root the pass skipped keeps its old sample, which its refresh finds due (`SampleDue`): the frame path draws it with that sample while it retries, and refuses only a root never sampled.

A still object keeps its sample (a new one needs a move), so a sample taken under one light would stay when the light the samples read changes: a custom map's bundle installed or removed at a BSP load, or the Lightmaps row moved between Retail and Rebaked (`engine::sim_lightmap::bundle::state`). The pass watches that state (`bundle::Epoch`, `light_pass::EPOCH`) and, once it changes, forgets each record sampled before the change as it reaches it (`refresh::forget_before`: `+2` clear, `+8` -1), so `0x0003dfe0` samples it again as retail's first sample and copies it whole. Under the Retail row with no bundle the state never changes and the pass is retail's. Test: `refresh::tests::a_sample_from_before_the_epoch_is_taken_again`.

The pass ends as retail's setup does for each object it draws, with `0x0004bac2`: the record that names the object gets the frame as its last-used frame (`+0xc`, `stamp_used`). The staged setup's own writes are not kept, so the pass makes the stamp. The next frame's `0x0003dfe0` then finds the record used the frame before (`+0xc` at most 1 behind), and a lit record blends rather than copies.

```text
+8 == frame ──────────────────────────────────────────────▶ done
lit, sampled, body holds its sample (+0xc1 bit 0) ────────▶ done
due (never, or older than the period) and moved ≥ √[0x45e178]
    ─▶ +8 = frame; 0x000d1850 into +0x30; +2, +0x10 = centre
+2 clear ─────────────────────────────────────────────────▶ done
lit, [0x467464] set, used last frame (+0xc) ─▶ blend +0x30 into +0x1c
otherwise ─────────────────────────────────────────▶ copy +0x30 to +0x1c
0x000d4080 builds +0x54 from +0x1c; +3 = 1
```

The blend's share is the root's speed, `(|v| - [0x4407b8]) · [0x45e4d8]`, capped at 1. A share at or below `[0x45dbd8]` still blends, by that share, when the object is of type 7 (`0x000badc0` mask `0x80`). The direction then turns towards the fresh one by at most `share · [0x45dc7c]` of the angle between them, and each colour channel moves by at most `share · [0x45dbbc]`.

| Guest | Port (`engine::render::object_lighting`) | Does |
|---|---|---|
| `0x0003dfe0` | `refresh::refresh` | the pacing, the sample, the blend or copy, the light build |
| `0x000d1850` | `engine::sim_lightmap::object::sample` | the centre sample into `+0x30` |
| `0x000ba1d0`, `0x001d09d0` | `blend::velocity` | the root's rigid body velocity, else body `+0x88` |
| `0x00024590`, `0x0003ea30` | `blend::length`, `blend::distance` | x87 lengths, left unrounded |
| `0x000badc0` | `blend::typed_body` | the body when the object's type is in a mask |
| `0x0003e5a0`, `0x00322bd8` | `blend::direction`, `acos` | the direction's turn about `a × b` and its length step |
| `0x0003e4e0`, `0x00131bb0` | `blend::colour`, `blend::unpack` | a packed colour's step |
| `0x000d4080` | `light::build` | the light `+0x54`: the light tag's entry for the owner's kind, else the default arm; clamped to 0..1 |
| `0x000d37f0`, `0x00117c80`, `0x0013b390` | `light` (`Run::entry`, `Run::cone`), `function_eval::evaluate` | the tag entry, its cone and functions |
| `0x00030bf0` | `blend::normalise`, `light` (`Run::normalise`) | a vector to unit length |

Every operation runs instruction for instruction under the caller's MXCSR and x87 control word (`light_constants::Sse`, `X87`), `fsin`, `fcos` and `fpatan` included, so the record's bytes are retail's. The `fcos` and `fsin` in the light build's cone and axis turn are the x87's, and the cone tests take their expected cosine from it (`light/tests.rs` `x87_cos`), not Rust's `cos`. The tests are in `object_lighting/{blend,light,refresh}/tests.rs`.

The setup is therefore not a cut (`render_bridge::cut::CUTS`), and the census row `object_setup` is partial (test `a_setup_the_build_refuses_runs_the_guest_body_and_is_not_dropped`).

A residency request that needs a new queue entry, a priority raise or a wait (`residency_request` returns `NeedsGuestService`) is the guest cache's own service, so that call runs the body too; once the request is queued the next frame's setup is native. A resident block, or a request already queued, is made by the setup: the cache stamp and the structure-miss count (`render_bridge::native_scene_lists::residency_request`; test `object_setup_makes_the_guests_residency_requests`).

#### Frame stats

| Counter | Counts |
|---|---|
| `native_objects_walk_native` | objects drawn per view |
| `walk_unsupported`, `walk_order` | objects of a span the walk did not admit |
| `walk_reservation`, `walk_model`, `walk_inputs`, `walk_state`, `walk_unresident` | objects of a run the host did not take |
| `walk_unreadable` | views whose sorted list or ownership could not be established (unknown object count) |
| `walk_part_*` | parts (not objects) behind `walk_unsupported`, by cause (below) |
| `walk_fallback` | every object above but `walk_native` and `walk_unreadable`: its guest handler draws |
| `scene_kept_<site>3_object_<cause>` (`render.scene`) | the same objects by view (`""` the scene, `alt` the alternate view) and cause (`unsupported`, `order`, `state`, `reservation`, `unresident`, ...), and `scene` for the objects of a walk whose extraction the scene step refused |
| `scene_kept_<site>3_unreadable_list` | walks whose sorted entries do not read |
| `scene_kept_<site>3_object_walk_{host,list}` | object items of a layer 3 with no walk (no host; the list does not read), counted per item at the layer's return (`native_layers::leave`) |

The walk takes only the first slot of its next admitted run (`native_objects::handler_at`). Every other handler call draws as the guest's: an object of a span the walk did not admit, the slots of a run the host refused, a call outside the list (`native_objects::keep`). A Grunt, a Phantom or a door whose part the walk cannot read is drawn by its handler, not dropped (tests `a_handler_the_walk_does_not_take_draws_as_the_guests`, `objects_the_walk_keeps_are_counted_by_cause`).

Once a guest handler has drawn, the layer's state is the guest's, so later runs refuse with `walk_state` and keep their guest draws too. The run draws in `native_objects::SLOT` (`ViewSlot::OpaqueBase`, slot 1), and the pass carries the slot. `walk_unresident` counts the objects in a run whose requested model agrees with the loader's part coverage but has no uploaded geometry and materials. `walk_model` includes unresolved definitions, mismatched models and loader lock contention.

The `walk_part_*` causes are `scene_extract::layout::object_walk::Refusal` ([framescene.md](../../frame-scene/frame-scene.md), "Slice 3"). Every refused part is in exactly one, so their sum is what the walk leaves to the guest.

| Counter | Cause |
|---|---|
| `aux_state` | a bit-11 part whose toggle's inputs (`scene_extract::layout::aux_depth`) do not read |
| `subparts` | a bit-6 part whose visible-subpart mask does not read or names a negative first subpart |
| `shader_flag` | a flagged shader on a record with a structure lightmap index |
| `argument` | an item's `+0x14` or `+0x15` set, or an argument's low byte other than the key's part |
| `program` | a program with flag bit 20 |
| `layout` | every other refusal (the item's layout, a check against the guest's choice, memory that does not read) |

The method for comparing the walk with `impl.render.native=off` is in [notes/native-ab.md](../../../graphics/notes/native-ab.md).

### Research points (Code unless marked; `h2 disasm`)

| Point | What |
|---|---|
| `0x004e0300` (`points::OBJECTS`) | The object datum array header `H`. Header of handle `h`: `[H+0x44] + 0xc·(h & 0xffff)`; salt `u16 +0` must equal `h >> 16`; body `[header+8]` ([live-gamestate.md](../../../retail/live-gamestate.md)). The pool compacts, so a body address is read every frame, never kept. |
| body `+0x00` | The object definition tag datum (`bipd`, `vehi`, `weap`, `scen`, ...). |
| body `+0x30`, `+0x3c` | World bounding sphere: centre (3 floats), radius ([occlusion-culling.md](../../engine/occlusion-culling.md)). |
| body `+0x114` (u16), `+0x116` (i16) | **The node-matrix block**: its size in bytes and its offset from the body. `object_new` `0x000b7b40` reserves it at `0x000b800b..0x000b801e` with `0x000bc380(field 0x114, 0x34 · nodes, align 0)`, the node count from hlmt `+0x78` (at least one). `0x000bc380` writes a block reference as `+0` size and `+2` offset (`0x000bc427`, `0x000bc430`). The other blocks it places: `+0x10c` and `+0x110` (32 bytes per node, when animated), `+0x118` (10 bytes per region), `+0x11c` (8 per attachment), `+0x120`, `+0x124` (`0x18` per change colour), `+0x128`. |
| node matrix (`0x34` bytes) | The game's `real_matrix4x3`: `+0` scale, `+4` forward, `+0x10` left, `+0x1c` up, `+0x28` position. A local point `p` goes to `scale · (p.x·forward + p.y·left + p.z·up) + position`: the bounding-sphere update `0x000bdf90..0x000be068` applies the root node exactly so, reading the block through `[body+0x116]`. The matrices are world space (the sphere it produces is the world sphere at `+0x30`). |
| mode node `+0x28` (`0x34` bytes) | The node's inverse rest frame in the same layout (scale, then the inverse's three columns, then its position; `crates/games/h1-assets/src/models/tests.rs`, `node_inverse_frames_are_stored_as_columns`, and the retail check `retail_h2_mode_layouts`). A retail hlmt node is its mode node's first `0x5c` bytes (V, `crates/formats/tag-defs-data/defs/hlmt.txt`), so object node `i` is mode node `i`. |
| skinning | Vertex world position `Σ wₖ · N[nₖ] · I[nₖ] · p`, with `N` the object's node matrix, `I` the mode node's inverse rest frame, `nₖ` the section's node map applied to the vertex's node index (S: that the game composes the same `N·I` for its node constants; "rest frame times inverse is the identity" is Test in h1models, the draw side is checked by the A/B). For a positive finite weight sum, `Model::build_skinned` divides the packed weights by their sum once, before CPU skinning or palette upload. Sections without vertex nodes (classification 1) are bound to the first node of their node map, else node 0 (S). |
| `0x0002cbf0` | Fills render record `0x004ba138 + 0x20·i` (at most `0x352` per frame, counter `0x004c0b78`): `+4` its second stack argument, the render model (mode) tag datum (`-1` for the BSP), `+8` a word from the caller's per-section state, `+0x10` its fifth, the object's lighting (below), `+0`, `+0xc` and `+0x1a..+0x1b` bit-packed. Its caller for objects is `0x00133f70`, which walks a per-object render state built under `0x00133ab0` (`+0` the object handle, count `+0x166`, per-section words from `+0x48` with stride 4: the lighting pointer at `+0x48 + 4i`, the mode datum at `+0x5c + 4i`, both filled by `0x0003d4f0` and `0x0004b5d0`). **The record does not hold the object handle**. |
| record `+0x10` → cache record → owner | How an object's render record names its object (`objects::record_owner`): `+0x10` points at `+0x44` of the object's record in the render-state cache (`0x0004b5d0`: `lea ebx, [record+0x44]`), or is 0; the cache record's `+4` is the owner's handle; the owner's body `+0xcc` holds the cache record's handle, which `0x0003ddd0` checks (`[data + 0x100·(body[+0xcc] & 0xffff) + 4] == handle`). The resolve requires all of it (pointer at a record's `+0x44`, index below the cache's high water `+0x38`, owner live by `0x000badc0`'s rules, `+0xcc` naming the record back); a record that fails uses the geometry handler. Code; Test on synthetic memory. |
| `0x000badc0` | The object lookup: slot `handle & 0xffff` below `[H+0x38]`, element `[H+0x24]·slot + [H+0x44]` (12 bytes; `0x0003ddd0` uses a fixed 12), live when its `u16` salt is non-zero and equals `handle >> 16`, body at `+8`. `objects::body` follows it. |
| `0x0002bed5` | The return address of the base layers' layer-3 call (`call 0x00044550` at `0x0002bed0` in `render_scene_passes`, view kinds 1 and 2). The object skip acts only there, so first-person or other-kind layer draws are never touched. |
| `0x00040136` | The return address of the other layer-3 caller: `call 0x00044550` at `0x00040131` in the first-person draw `0x0003fdf0`, which runs after the transparents for its own record list (`0x004c8740`, `[0x0050943c]` records) under the first-person camera and projection, then `0x000445d0`. The call is cut ("First person" below): its body never runs, so this return address is never reached. |
| `0x0004baf0`, `0x0004b5d0` | LOD choice by pixel size inside `0x00133790` ([occlusion-culling.md](../../engine/occlusion-culling.md)). |
| `0x0016d764` | Region permutation choice (Likely): the variant's region map, its regions at `+0x18`, then `0x0016dad0` ([objects.md](../../../formats/tags/objects.md)). |
| `0x00165f16` (`points::FIRST_PERSON_RENDER`) | One local player's first-person weapon and arms, after the transparents, with their own projection (camera `0x0023c110`, FOV `0x00187130`). |
| `0x0003ddd0`, `[0x00509434]`, body `+0xcc` | The per-object render-state (lighting) cache: records of `0x100` bytes, lit per frame by `0x0003dfe0`, lighting at `+0x44..` and `+0xc0..` (layout not read; [notes/pipelined-render.md](../../render-bridge/notes/pipelined-render.md)). |

For opaque layer-3 objects and their scene colour layers (5, 8, 20, 7 and 2), `native_render::surface_fog::install` supplies the level's camera atmosphere once per run. The vertex program reconstructs the skinned position from the view's clip rows before pixel snapping (`object_surface.wgsl`). The fragment applies extinction and inscattered light in exposed linear colour, preserving alpha and depth.

A replacement writes both terms. Additive RGB (`One` or `SrcAlpha` into `One`, operation `Add`) keeps the extinction and zeroes the atmospheric radiance so the base contributes inscatter once. `surface_fog::for_blend` uses the final inherited blend state. Other blends, auxiliary projections, the sky, first person, accumulation targets, separate light volumes, sorted transparents and mirror replays keep their own fog. A level with screen fog leaves the provider off.

### Layer-3 masks

Items the walk does not take are planned by the layer observer before the layer draw and paired with their indexed D3D submissions, under the same plan rules as the world (`LAYER_DRAW`, an opaque point).

**Before** the layer draw, when the current layer is 3 and the caller is the base layers' call (`[esp] == 0x0002bed5`), the observer walks the current list:

1. An item is an object item when its build is `0x0004cbf0` and its render record names a live object (see "Research points", record `+0x10`).
2. It is skipped when the host draws that object's definition and the item's shader (`+8`) is one of the host's native materials: layer 3's bit cleared, the item remembered, the object added to the view's drawn set (once).
3. The bits go back **before the next layer draw** (5 and up follow 3 in the same view), on items that still hold the mask the skip left, as the world's do.
4. The host gets one external pass per view carrying, per drawn object, the definition and the node matrices copied out of the body (`0x34 · count` bytes) and the bounding sphere.

The base walk owns layer 3. The scene layer planner handles object layers 1, 2, 5, 7, 8, 17 and 20.

The sorted camouflage and hologram handlers select layers 18, 19 and 21. Each layer retains its own pass order, depth test and blending. Dynamic lighting has a separate planner ([native-lights.md](../lighting/native-lights.md)).

What the native pass draws is exactly the set of objects whose layer-3 items it skipped. The game's own visibility, object list, attachment recursion and "not drawn" decisions (`0x00133790`, occlusion) have already run, so a held weapon, a vehicle's driver or a culled crate need no logic of ours. A conservative sphere-frustum test runs anyway (cheap, and a guard against a stale sphere).

### Fade, the shader flag and the item's argument

An object item's draw reads three things beyond its material: the fade byte, the shader's flag bit 0 (with the structure's parameter block) and the item's argument. The native draw takes the item only where skipping the guest's draw leaves the device's state as drawing it would. The cases and the names of what declines (`object_fade`, `object_stipple`, `object_shader_flag`, `object_shader_flag_target`) are in [native-objects-fade.md](native-objects-fade.md).

### Depth mode at the layer call

A layer's object items are planned at the layer call, before its first shader begin (`0x0001bbf0`) sets `ZENABLE` to `D3DZB_USEW` (`push 2` at `0x0001bc11`). The shadow at the call holds what the work before left: before layer 1 that is the last view's screen passes, drawn unbuffered.

| Step | Where |
|---|---|
| Before the layer draw, plan with the begin's `ZENABLE` | `plan_walk` with `before`, `LAYER_BEGIN_ZENABLE` |
| The W check reads the shadow's `ZENABLE` | `entry_states`, `device_state::w_buffered`; refused: `object_w_buffer` |

### Texture accumulation order

Layer 1 draws each object's albedo into the texture accumulation target; layer 3 samples it. Both run in stream order: a native pass is issued at the drain after the D3D work pushed before it, and binds the target's level in place (`rtt_direct.rs`, `an_external_pass_samples_a_level_after_the_work_drawn_into_it_before_the_drain`). A layer-3 pass never reads the level ahead of its layer-1 items, native or kept.

### Transform source

Node matrices are read once per view at the hook, from the body (`[body+0x116]`, `[body+0x114] / 0x34` nodes), after the game has finished the frame's animation and attachment updates (the records exist, so `0x00133ab0`'s node pass ran). They are uploaded raw (13 floats a node) into one storage buffer per pass.

Each object has one small instance record: node base, node count, and an RGBA8 highlight the lit colour mixes towards by its alpha (zero for the game, the selection in the editor). The inverse rest frames are resident per model. No matrix product is done on the CPU. An object whose node count disagrees with its model's stays on the D3D path.

### LODs

The game picks a LOD per object by pixel size, and each render record names the section it draws (the key's bits 9..17). An object's parts come from the sections its records name, nothing else. So the load takes every detail level's section of the permutations picked (`model_load::pick_lod_sections`, highest first per region), and a distant object draws the lower level the game picked.

An item whose record names a (section, part) none of the native parts is (another permutation than the one loaded, or a part that did not load) is not offered at all (`NativeSet::parts`, [native-objects-programs.md](native-objects-programs.md)): it keeps its D3D draw. The base-map stand-in for transparent parts still draws the highest level's.

### Permutations and regions

The variant is the object definition's default (`0x0016d180`'s rule, `tags::object::Context::resolve_model`). Its regions map to the render model's regions by name, and each region's permutation to the render model's by name.

The static model used for sun casters and host rest poses requires exactly one pick per listed region (`model_load::default_model`). A null permutation string ID paired with runtime index `-1` hides that region at every detail level, while an unlisted region draws its first permutation. A missing name or a runtime choice among several permutations still prevents a static pick. The live game draws the sections in each object's render records.

### First person versus third person

The first-person weapon and arms are drawn by `0x0003fdf0`, not by the base layers' layer-3 call, which the caller check pins. They draw with the render camera record (`0x004b9da0`) and the projection the game view drew with. The local player's third-person body draws natively like any biped when the game queues it. The camera, the cut and everything else are in [native-objects-first-person.md](native-objects-first-person.md).

#### First person

`0x0003fdf0` is a cut producer (`render_bridge::cut::CUTS`, row `first_person`; producer `feature::native_first_person`), held until a frame proves the native path and released for the rest of the run. Released, its items and effects are made in Rust into the first person's view, which draws in slot 10 after the world's transparents. A part that does not draw is a named drop; there is no D3D fallback. The cut, the items, the effects, the drops and the tests are in [native-objects-first-person.md](native-objects-first-person.md).

### Shading

Opaque parts are drawn with the game's own vertex program and pixel shader; the theater viewer alone uses a fixed ambient plus directional term. The decoder, palettes and the sorted handler's transparent parts are in [native-objects-programs.md](native-objects-programs.md).

### Object lighting

See [the object program inputs](native-objects-programs.md#object-lighting).

### Live instances

See [the object program inputs](native-objects-programs.md#live-instances).

### Terrain patches

See [the object program inputs](native-objects-programs.md#terrain-patches).

### Object programs

The map worker compiles each material's base and scene-layer passes. A planned item reserves on every copy before the skip is kept. The program, the state field by field, the streams, the node rows, the decompression, the lightmap stage and the draw are in [native-objects-programs.md](native-objects-programs.md).

### The sky's vertex colours

See [the object program inputs](native-objects-programs.md#the-skys-vertex-colours).

### The sky with no guest

A host with no game draws the sky model with the walk's own loader and planner: [native-objects-sky-host.md](native-objects-sky-host.md).

### Memory and host state

The observer reads the object array and bodies during the render. The node matrices are copied out of guest memory at the hook into the pass (`ObjectFrame`), and nothing reads guest memory after it.

The observer is one hook (context-only, nothing after the body, the restore at the next layer draw). The host's writes are its map state (a mutex only the observer takes, with the model loader on host threads) and a reservation on the device for the current view, which commits in render order at the hook.

### Per frame on the CPU

Per view: one walk of layer 3's list, one object lookup per drawn object, a copy of its nodes (a biped has about 50: 2.6 KB) and one sphere test. The render thread writes two storage buffers and issues one indexed draw per (object, opaque part), grouped by model and material. Nothing per vertex and no matrix work on the CPU.

## Modules

- **`native-render`.**
  - `model`: the game's node matrix, `Model::build` (one vertex and index buffer per model in rest space, vertex node indices through the section's node map, one draw per opaque part sorted by material, the inverse rest frames), `Model::skin` (the shader's arithmetic on the CPU).
  - `model_load`: definition -> `hlmt` -> `mode`, the section pick of "Permutations and regions", the inverse frames from node `+0x28`.
  - `objects`: the handle lookup, the node block at body `+0x114`/`+0x116`, the sphere; `clear_objects`, `keep_only`, `restore` on the base layers' layer 3.
  - `instances`: per view the node array, one instance record per object, a draw per (object, part) sorted by model and material, the sphere-frustum cull, the node-count guard.
  - `model_gpu`: `GpuModels`, models added one at a time, per view one uniform and two storage writes, one pass with an indexed draw per (object, part), `instance_index` the object.
  - `models.wgsl`: skinning `Σ w · N · I · p`, base map times ambient plus one directional term, mixed towards the instance's highlight, the W depth.
  - Tests: the unit tests in each module on invented models and synthetic guest memory. `tests/models_gpu.rs` draws an invented two-node model whose square hangs on a turned node, checks colour (lit by the skinned normal), W depth, one object culled and one with the wrong node count left out.
- **The feature `native-objects`** (`crates/engine/render-bridge/src/native_objects.rs`). One observer before `LAYER_DRAW`, inside `render-timing`'s and the world's (`after_feature` on both), context-only. Layer 3 at the main or alternate scene call opens the sorted object walk with that view's kind. The geometry handler consumes contiguous admitted runs after reservation. The packets carry the current view's constants and a scissor scaled to each copy.
  Tests: `crates/engine/render-bridge/tests/native_objects.rs` (the plan with `render-timing`, deep, the layer-draw port and the world; with the world alone the chain runs on the render thread; the switch off; the observer on `FlatMemory`, with the restore at the next layer draw and a rebuilt list left alone). Boot plans it (`registration.rs`, in `ALL_ON` of the registration tests); `render_thread`'s test checks the layer draw is render-thread safe with the world and objects on ([notes/render-thread.md](../../render-bridge/notes/render-thread.md)).
- **Boot glue** (`crates/extensions/game-render/src/native_objects_glue.rs`). The map worker owns the definition scan and GPU upload, palette definitions first. A validated model contributes its supported parts to draw admission. The worker names each definition that fails to preload and why (one warning each, per load), then how many it indexed and how many failed. Actual native submissions are counted at the scene walk or the indexed emitter.
- **Diagnostics.** Every layer-3 call of the observer ends in one counted `Stop`:

  | Stop | Meaning |
  |---|---|
  | first person | `[esp]` is `0x00040136`, left to D3D |
  | wrong caller | `[esp]` is neither that nor `0x0002bed5` |
  | no host, no camera, no map, no list | missing input |
  | no object items | no item's record names a live object |
  | none accepted | models not loaded, refused, or shaders not native |
  | none read | node count |
  | draw refused, drawn | the outcome |

  The first of each prints `native-objects: first layer-3 call ending in "<stop>": <detail>`; each distinct wrong caller prints its `[esp]` (up to four). Every 1,800 layer-3 calls one line counts them all, with the definitions wanted and the summed walk (items, in layer, geometry builds, object records, live, accepted, failed writes, and up to four other build functions met in layer 3). A run that draws nothing says which return it took.

### Other builds in layer 3

The walk's `other builds [0x0004de20 x15580]` are decorators (Likely): `0x0004de20` is the build the layer draw's handler table (`0x00041640`) gives the BSP's decorator placements (`[[0x004e0348] + 0x238]`, entries of `0x18` bytes whose first byte indexes the scenario's decorator palette at `+0x37c`, 8 bytes each with the set's datum at `+4`). They have no render record, are not objects, and neither skip touches them (both take only build `0x0004cbf0`): they stay on D3D. Their own stage is [native-decorators.md](native-decorators.md).

## Not verified

- Whether the game composes the same `N · I` for its own node constants (the draw side is checked by a frame A/B).
- Which regions the game hides that the viewer-style first permutation draws.
- Which split of layer 3's D3D calls belongs to the world and which to objects (`render-census` can give it).
- A frame comparison of the first-person path, its lights' layers 12 and 13 included.

## Related

[native-renderer.md](../native-renderer.md), [native-world.md](../world/native-world.md), [objects.md](../../../formats/tags/objects.md), [lighting.md](../../../formats/tags/lighting.md), [native-objects-fade.md](native-objects-fade.md), [native-objects-first-person.md](native-objects-first-person.md), [native-objects-programs.md](native-objects-programs.md), [notes/native-ab.md](../../../graphics/notes/native-ab.md).

## An item whose streams lack the program's registers

The stream setup (`0x0001c8c0`) returns whether every register the vertex program wants was supplied; the geometry draw jumps to its epilogue on 0 (`0x0004d59e`..`0x0004d5a5`), so retail draws nothing for the item. A layer-5 `prt` program (`v5`, `v6`, `c[68..]`) over a model with no PRT block is one: `scene_extract::layout::prt::read` gives no stream, and the plain variant refuses with `registers we do not supply`. `LitLayerPass::refused` and `prt_refused` keep each implementation's compile refusal, and `plan_layer_part_at_entry` names it: `LayerPlanRefusal::InputsUnsupplied` for unsupplied registers (not the structure-lit pair), which `one_frame` skips without logging, and `LayerPlanRefusal::Implementation(why)` for any other, logged as a render gap with the reason.

A layer-5 item of a model *with* a PRT block is not that case. Its draw adds the PRT stream and constants from the object's PRT entry (`scene_extract::layout::prt::adds_stream`: the model's `+0x74` count positive, the shader without flag bit 0), and the object setup makes that entry: `0x0004b5d0` calls `0x00023690` at `0x0004b9f6` for a record whose effect bit 6 (the resident PRT block, `0x0004bdb4`) is set, and `0x00023690` adds the entry to the table at `0x004b89b0` (`inc [0x005093e8]`, `0x00023c71`) that `0x00022850` clears at each view's begin. `one_frame`'s setup runs the port (`engine::render::prt::build`), and `native_objects_glue::frame::layer5` gives the item its stream from the model's mounted PRT stream ([native-objects-prt.md](native-objects-prt.md)). An object with no entry draws nothing in layer 5, as retail's; an entry or stream that does not read is `LayerObjectRefusal::Layer5Stream`, which the plan logs as a render gap. Delta Halo's gondola (`opaque\prt_simple`, drawn only in layers 1 and 5) takes its colour and fog from layer 5.
