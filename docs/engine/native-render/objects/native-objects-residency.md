# Native objects: residency, live edits and shared program resources

Status: Built. Part of stage 2 ([native-objects.md](native-objects.md)).
Code: `crates/extensions/game-render/src/native_objects_glue.rs` (`load_objects`, `LoadAhead`), `crates/engine/native-render/src/shader_cache.rs`, `crates/engine/native-render/src/object_program_gpu.rs` (`LitObjects`). Tests: `crates/engine/native-render/src/shader_cache.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

| Section | Covers |
|---|---|
| Load and residency | which models load, when, and what a definition reports |
| Live edits | how an edited model or image reaches the GPU |
| Shared program resources | what programs share and how the load prepares it |

## Load and residency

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
path.

Only the activation worker publishes the full set, including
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

## Live edits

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

## Shared program resources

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
- Each reader's stage palettes join the loader's in `Models::palettes` (`merge_used_palettes`), and its decoded images go when it ends. The readers and the loader decode each bitmap once between them: their decoders share one `stage_images::SharedDecodes`, whose tables (`once_table::OnceTable`, which also holds the counters) are keyed by (bitmap, image) for a cube or volume and by (bitmap, image) plus, for a palettized image, the first stage holding its palette, for a 2D stage image. The first asker of a key claims its slot and decodes with no table lock held; any other asker of that key takes the same `Arc` (blocking on that slot alone while it is made) instead of decoding again. A decoder still keeps its own image map and records. `render.scene` lists `native_stage_image_decoded`, `native_stage_image_shared` (decodes avoided) and `native_stage_image_waited` (of those, asks that blocked on a decode in progress). `load_objects` empties the tables once its last model is uploaded. The reader prepares caster alpha tests from the same decoded images as the materials. A model read at upload uses the uploader's decoder for both. Each decoder remembers confirmed 2D shapes by bitmap and image while keeping palette expansions separate.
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
