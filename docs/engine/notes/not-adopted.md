# Graphics: not adopted

Evidence for [native-renderer.md](../native-render/native-renderer.md) and
[graphics.md](../../platform/gfx/graphics.md). The switches that remain are in
[switches.md](../../runtime/switches.md).

Experiments and switches that were built, measured and removed, one row
each, so that the next lane does not build them again. The native GPU
renderer has one switch, `impl.render.native` (on; `=off` turns every
stage off together). A removed `impl.*` key in `H2_FEATURES` does not parse
(`crates/hooking/hooks/src/switches/table.rs` lists the keys that do).

## Removed

Do not re-add these without new evidence; each commit message has the
numbers.

| Commit | What | Why |
|---|---|---|
| `5b6b9aad7`..`f1e9f43f1` | every per-stage and per-walk native key (`impl.render.native_world`, `_world_programs`, `_world_layers`, `_world_skip_build`, `_objects`, `_object_walk`, `_first_person(_walk)`, `_transparents(_walk)`, `_decals(_walk)`, `_particles(_walk)`, `native_effects_walk`, `_lights`, `native_light_walk`, `_gels`, `_shadows`, `_fog`, `_water`, `_post(_walk)`, `_ui`, `_hud(_walk)`, `_residual`, `_scene_lists`) | all on with the master since 2026-11-20 after the all-native A/B (identical frames, 15.4 against 25.6 fps); `impl.render.native=off` is the one A/B left |
| `7ec468498` | `impl.render.native_lights_split` and the split path | off-by-default diagnostic, not in the all-native A/B |
| `e3dc77f44`, `98a9b9055` | the native world's `=off` stage-1 look (base map times lightmap) and `H2_NATIVE_WORLD_TRACE`, `_TRACE_EVERY`, `_NO_CULL`, `_PROBE`, `_DUMP`, `_OWNERS`, `_INHERIT_CULL` | A/B and investigation aids for a settled stage |
| `63c5e226a`..`86c3480c7`, `729ee00a5`, `ec2f3e06a` | the per-stage compares, probes and censuses: `H2_NATIVE_{DECALS,FIRST_PERSON,TRANSPARENTS,PARTICLES,FOG,GELS,SHADOWS,LIGHTS,HUD,LISTS,OBJECTS,WORLD_LAYERS}_COMPARE`, `H2_NATIVE_*_PROBE`, `H2_NATIVE_OBJECTS_EXCEPT`, `H2_NATIVE_WATER_CENSUS` (it printed by default), `H2_NATIVE_WORLD_LAYERS_OWNERS`, the residual census, `H2_POST_AB`, `_AB_AT`, `_AB_COUNT`, `H2_POST_TRACE`, `H2_POST_SHAPES`, and the `render.shadows` agent method | each stage matched the D3D path in the A/B; the compares were for bringing stages up |
| `414c07c21` | the d3d device trace (`Device::trace`, `Traced`), `uniform_compare` and `Swallow::capture` | only the removed compares and `H2_POST_TRACE` used them |
| `ebaa4a0b2` | the stage 7a ports `impl.render.views`, `layer_draw`, `layer_entries`, `game_view`, `scene_passes`, `states`, `states_skip`, the `render-loop` feature and the agent's `paths` counters | off since built; none saved measurable time and each cost a hooked call ([render-loop.md](../engine/render-loop.md)). `RenderStates` stays: the native world's BSP walk runs it |
| `9df79b8e3` | `H2_PIPELINE_RENDER` | an alias of `impl.render.pipelined_frame` |
| the commit deleting `crates/engine/render-bridge/src/pipeline_{render,scene,snapshot}.rs` (parent `1afa616a6`) | `impl.render.pipelined_frame` and the `H2_PIPELINE_WATCH`, `_PREDICT_FRAMES`, `_SEED_REPLAY`, `_REFUSE`, `_CONFLICTS`, `_DEFER_IO` and `_ROUNDS` knobs: the frame end on a COW worker while the next tick runs | a research switch, no measured speed-up, off by default and not lockstep-compatible; the record is [pipelined-render.md](../render-bridge/notes/pipelined-render.md) |
| `33b6dde1e` | `H2_D3D_DRAW_SHARING`, `_LAZY_DEPTH`, `_LEAVE_READ`, `_ALIAS_MIRROR`, `_MIRROR_DEPTH`, `_VISIBILITY_POLL`, `H2_VERTEX_CACHE=0` | in-game A/Bs of defaults that won (lazy depth 17.07 against 14.78 fps; mirror 10.15 to 5.24 ms; the visibility wait was 8.3% of the game thread). The `Device::set_*` setters stay for capability fallbacks and tests |
| `41044ef42` | `H2_GFX_SWAP_FINISH`, `_SIDE_SUBMIT`, `_STAGED_UPLOADS`, `_VERTEX_SLABS`, `_IDLE_COUNTED_PASS`, `H2_D3D_GPU_DEPTH_ALIAS`, `H2_VERTEX_FETCH`, `H2_GFX_MERGE_PASSES` and its `fast` rule | defaults that won; `fast` was superseded by `loose` (193 render passes to 41 on Old Mombasa). Per-draw and exact merging stay as setters for tests and `H2_GFX_MERGE_CHECK` |
| `ce288e75` | `H2_GFX_SUBMIT=batch\|<us>`, `GfxBackend::set_submit_after`, `set_submit_per_pass`, `SUBMIT_AFTER_PASSES` | slower in game: Old Mombasa 4x 30.2 against 33.5 fps per pass (3e8276b2); off since |
| `2d562b08` | the lazy 1x reference at render scale (`H2_LAZY_REFERENCE`, `ScaledBackend::set_lazy_reference`), `scale_bench` | 1-10% saved on unread frames, 15-25% lost on frames with a back-buffer snapshot, which Halo's frames take (09590f5c); off since |
| `7e4529f0` | `GfxBackend::without_shaders` | no caller |
| `820e97945` | `impl.render.occlusion`: Hi-Z occlusion culling of object setups against the previous frame's depth (`engine::render_loop::occlusion`'s pyramid, projection and tracker, `hooks::occlusion`, `d3d::Device::request_depth_grid`, `Backend::request_depth_grid`, `gfx::depth_grid`) | off since built (2026-11-14) and never run in game; the first probe found the W scale (kept in [occlusion-culling.md](../engine/occlusion-culling.md)) and culled nothing. Deleted under the off-for-a-cycle rule (architecture review 2026-11-20, 2.6). The read of where objects are chosen and the skip point stay in occlusion-culling.md |
| `ff6f7d6b` | `impl.render.layer_sort` and `impl.render.transparent_sort`: `engine::render_loop::sort` and `sort_indexed`, their differential tests, the `render-loop` feature's two placements and path counters | the profile puts both sorts at about 0.01 ms a frame (30 samples over 142 s, Old Mombasa 2026-11-17), and each port cost a hooked call per sort; off since built. The points `LAYER_SORT` and `TRANSPARENT_SORT` stay in `engine::points` as research notes |

## Lost before they reached the renderer

Prototypes and designs that were measured or reviewed and not built.

| Commit | What | Why |
|---|---|---|
| `25c47e967` (the prototype; `shadowlab` was removed with the viewer crate) | stencil shadow volumes for Vibey lighting, including "volumes for closed object casters" as a fallback | at or above a one-tap shadow map at every scale measured, 37% of caster triangles in closed pieces, 0.03% to 0.28% of lit pixels different ([notes/vibey-lighting.md](../native-render/notes/vibey-lighting.md), 2026-11-16); on the native renderer also a silhouette per display frame, a second depth-stencil, and no gain over the baked sun ([vibey-lighting.md](../native-render/lighting/vibey-lighting.md), "What this means for the technique") |
| `00dd7430f` (the design's last revision; never built) | per-pixel dynamic lights from a host-side position and normal buffer, with a table of each material's normal map, substituted for the guest's light draws by pass tag; and observers that attach a scene description to the draw stream | retail materials carry their own per-pixel, bump-mapped light passes, which the native lights stage draws; `FrameScene` is the scene description ([2026-11-20-vibey-lighting.md](../../reviews/2026-11-20-vibey-lighting.md)) |
| (not committed; measured on `8d98c71b24`) | the live bounce's gather pass with 32 lanes a gather summed in workgroup memory, and as one dispatch a page | 2.0 ms to 2.7 ms and to 4.1 ms on Coagulation: the cost is the random radiance reads, and a compute pass's dispatches run one after another ([notes/2026-12-08-live-bounce-speed.md](../native-render/notes/2026-12-08-live-bounce-speed.md), "Tried and dropped") |
| (not committed; measured on `f01ac83651` with environment overrides) | page groups a quarter and an eighth the size (2, 4 and 9 groups of Coagulation's 105 pages) | 7.7, 7.7 and 7.9 s a rebake, the files the same: each group's head (the sun and the paths) is the bake's critical path and the finishing already hides behind it ([notes/2026-12-09-bake-critical-path.md](../native-render/notes/2026-12-09-bake-critical-path.md), 2026-12-09) |
| (not committed; measured on `f01ac83651` with environment overrides) | more pages shading side by side (`bsp::SHADE_PAGES` 4 and 8, the work budget shared between them) | 8.0 to 8.9 s at 4 and 12 to 20 s at 8 against 7.7 s at 2: a page's strip shrinks with its share of the budget, so requests go from 809 to 900 and 5,749 and submits from 711 to 535 and 4,385; with each page keeping the whole 112 MiB, 8 pages merge 794 requests into 239 submits and 16 into 173, but the shade step would hold up to 896 MiB against a group's 768 MiB (`memory.rs`) (same note) |
| `9322481e53` on `rush/lm-shade-batch` (not merged) | the shade step's pages in lockstep waves, a round of a wave one submission (`bsp::shade_waves`, the coalescer's round gate) | submits 2.4 to 2.5 times fewer (662 to 278 on Coagulation), the files identical, and the whole rebake the same within the load's noise: 5.6 s against 6.0 s on an idle Mac, 28.8 s against 21.6 s and 19.3 s against 20.0 s under its natural load, 0.9 s the shorter under a pure CPU load, since loaded the bake is short of CPU and of the device, not of submissions ([notes/2026-12-09-shade-lockstep.md](../native-render/notes/2026-12-09-shade-lockstep.md), 2026-12-09) |
| (not committed; measured on `792e5429e8` beside the waves) | a gather's shares in a 32 KiB table a thread in place of two arrays a surfel wide | the same 7.6 s of CPU and the same wall, idle and loaded: a receiver has 47 links to 38 surfels and a gather's time is its two sorts and its dropped shares ([notes/2026-12-09-bake-critical-path.md](../native-render/notes/2026-12-09-bake-critical-path.md), "2026-12-09, afternoon", 2026-12-09) |
| (not committed; measured on `792e5429e8` beside the waves) | the bake's threads at `QOS_CLASS_USER_INITIATED`, then `USER_INTERACTIVE` (`pthread_set_qos_class_self_np`) | no change beside 40 busy processes: 12.9 s and 13.1 s against 12.8 s (same note) |
