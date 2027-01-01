# Leave replaced guest code out of the lift

Status: Built. Slices 1 to 5 are in; the retail measurement is in the Measured section.
Code: `crates/recompiler/analyze/src/prune.rs` (keep set), `crates/hooking/hooks/src/plan.rs` (`Plan::replaced`), `crates/recompiler/emit/src/lib.rs` (`plan_image`), `crates/recompiler/emit/src/pruned.rs` (the stop). Tests: `crates/recompiler/analyze/src/prune.rs`, `crates/recompiler/emit/tests/prune.rs`, `crates/apps/boot/src/registration/tests.rs`, `crates/apps/boot/src/registration/prune_check.rs` ("Static checks").
Switch: `H2_LIFT_PRUNE` (on; `0` lifts the whole image), listed in [switches.md](../../runtime/switches.md).

```mermaid
flowchart LR
    reg[boot registration<br/>every profile, default switches] --> plan[hooks::Plan]
    plan -->|Plan::replaced| rep[replaced entries]
    xbe[XBE] --> an[analyze::analyze]
    an --> keep[analyze::prune::keep]
    rep --> keep
    keep -->|kept entries| lift[lift, opt, emit::plan]
    keep -->|dropped entries + reason| tab[pruned table]
    lift --> c[C shards / Cranelift objects]
    tab --> c
    c --> boot[boot: check table against live plan,<br/>register the named stop]
```

Both tiers omit Rust-owned functions and their exclusive callees. The runtime reports unexpected transfers into
pruned code. Tests set `H2_GAPS=panic` to stop at the first such transfer.

[Device packages](../../apps/cli/building.md#device-packaging) select the complete image through
`recomp::prune::register_full_image`.

## How it works

| Step | Where | What it does |
|---|---|---|
| 1 | `boot::registration::replaced_entries` | builds the registry for every boot profile with `Switches::defaults()`, no game running, and intersects `Plan::replaced()` across them |
| 2 | `analyze::prune::keep` | walks the call graph from the roots, stopping at replaced entries; returns kept entries and, for each dropped one, the replaced point that owns it |
| 3 | `emit::plan_image` | lifts and plans only kept entries; both tiers take the same owners |
| 4 | `emit::write_module`, `clif` | write the pruned table (entry, end, owning point name) beside the entry table |
| 5 | `boot` | refuses to start if a pruned entry is not replaced in the live plan; registers the named stop for every dropped entry |

### The replaced list

A chain replaces its entry when all of these hold. `Plan::replaced()` (`crates/hooking/hooks/src/plan.rs`) is the only
source; no hand-kept list exists.

| Condition | Why |
|---|---|
| `chain.implement` is set and its hook carries `HookRef::replaces_guest()` | `Kind::Implement` runs instead of the body; the mark is the author's statement that the closure never transfers to its own guest body |
| the point is a function entry (`analysis.functions` key), not an instruction entry | a mid-function point leaves the rest of the function live |
| no hook in the chain names `resume_sites` or `generated_sites` | those resume generated code in the body; the plan has no function bounds, so any site keeps the entry |
| the feature has no switch that restores the guest in a shipped profile, or the build accepts that the switch then refuses to boot ("Boot safety") | the plan is built with defaults |
| the entry is replaced in every profile `registration` can build (window, Theater playback, headless host) | one image serves all of them; `hooks::replaced_in_every` intersects by address and point name |

What keeps its guest body:

| Hook shape | Kept because |
|---|---|
| `before` returning `Flow::Continue` on some path (a refusing arm) | the body runs when the model refuses |
| a compare arm (sampled guest setups in `render-bridge`) | the body is the reference it compares against |
| `after`, `observe_before`, `observe_after` alone | they wrap the body |
| `implement` without `replaces_guest()` | unmarked is kept; the default is safe |

`replaces_guest()` is added to a hook in the same commit that deletes its refusing and comparing arms. Marked so far:

| Point | Feature | Why it qualifies |
|---|---|---|
| the render pieces: the post and target cuts, the four view entries, the water end, the frame step and loop present, the display bodies, the UI string draw, rect fill, outline and modal blur, the screen-quad batch, the object shadows | `render-bridge` (`native_post`, `native_targets`, `one_frame`, `water_end`, `render_frame`, `display`, `native_hud`) | each says in its module doc that no guest body runs; a case it cannot make panics by name. The frame step and the display bodies declare the guest functions they call with `calls_guest_at` |
| the front-end entries the GPU stages replace, in a profile that installs none of those stages (the host, a Slim or Desktop film): the UI draws, the pass setups, the target and clear cuts, the flare, fog and screen-effect passes, the transparent and decal entries and the scene-list seams (`render_unreached::ENTRIES`) | `render-entries-unreached` (`render_bridge::render_unreached`, registered where `render_hooks` is below `Gpu`) | every caller is a pass of the frame step, which every profile replaces whole, so nothing runs the body; declared with `replaces_guest_at`, so a call that does arrive stops by name. Without it the entry is replaced in the window and kept in the host, and `replaced_in_every` keeps it. The loading screen's points are not declared: a host runs them in its tick. The boot test `a_host_replaces_every_render_entry_a_window_does` keeps the two plans level |
| the guest scene chain: `RENDER_GAME_VIEW` `0x2b790`, the alternate view `0x2c790`, `0x2ba10`, `0x2b990`, `0x2b720`, `0x13680`, `RENDER_SCENE_PASSES` `0x2bcd0`, the scene exit `0x13630`, the outside view body `0x2c8a0` | `render-front-end` (`render_bridge::front_end::SCENE_CHAIN`) | every direct caller is in the chain, in `render_views` `0x2b5d0` (answered as a gap) or in the outside view `0x2232a0` (Rust), and no word in the image holds an address; declared with `replaces_guest_at`, so the five base target selections, the clear, the scene exit and the alternate view's sites go with them |
| the sound table entries | `sim_sound/entries.rs` | every arm answers in Rust; the guest cache and driver calls and the listener helpers are declared |
| the lifecycle drivers `GAME_NEW_MAP` (`0x137ca0`), `GAME_DISPOSE_MAP` (`0x137d00`), `STRUCTURE_BSP_ACTIVATE` (`0x137d40`) and `STRUCTURE_BSP_DEACTIVATE` (`0x137da0`) | `sim-bridge::lifecycle` (`crates/engine/sim-bridge/src/lifecycle.rs`) | the Rust walk answers each whole entry. `engine::lifecycle::guest_call_slice()` declares the guest slots, `_controlfp` and the options copy. The native object slots declare their nested guest calls. The lifecycle differential checks callbacks and globals in retail order |
| [Lifecycle row 27](../../engine/engine/world-teardown.md#the-table) (`0xb69d0`, `0xb6ab0`, `0xb6bb0`, `0xb6c50`) | `sim-bridge::lifecycle::install` declares each with `replaces_guest_at` | The Rust drivers invoke `Slot::Native` directly. Boot checks the unique pointer words, column readers, guest callouts and exact graph difference including the two private widget helpers. The light initializer `0xc0040` has its own `render_submission_methods` registration. |
| `UNIT_UPDATE`, `UNIT_MOVEMENT` (`0xc6b30`, `0xc60c0`) | `sim-native`, the typed unit entries (`crates/engine/sim-bridge/src/sim_units.rs`) | typed systems over callouts; no arm runs a body. The guest functions they call out to are declared with `calls_guest_slice` |
| `GAME_TICK` and the tick's Rust phases | `tick-driver` (`sim-bridge/src/tick.rs`) | the driver runs the whole tick. The `SYSTEMS` rows owned by Rust (ai, script scheduler, effects, post_game, first_person, hud, countdown_requests, and the `engine::tick_phases` rows) have no hook at their entries, so the driver declares them with `replaces_guest_at`; the guest phases and the functions the Rust bodies call are declared with `calls_guest_at` |
| `CONTROLS_ROW_TEXT` (`0x2c8548`) | `controls-text` (`crates/extensions/game-core/src/controls_text.rs`) | the port reads the body's immediates and jump table as data and calls only `ITEM_TEXT` and `TEXT_SET` (declared with `calls_guest`); no arm runs the body |
| `SIM_UPDATE_APPLY` (`0x683a0`), the record's build `0x682e0` and close `0x684e0` | `tick-driver` (`sim-bridge/src/tick.rs`, `engine::envelope`) | the apply is `sim_players::apply_input`; the entry is implemented as a return so the film and co-op hooks that wrap it keep their point. The build and close are `replaces_guest_at` with no hook |
| `RASTERIZER_INITIALIZE`, `BOOT_DISPLAY_ONCE`, `RASTERIZER_DISPOSE` and the eleven under them (`0x12560`, `0x12420`, `0x141c0`; [d3d-entries.md](../../engine/render-bridge/guest-entries.md#start-up-and-shutdown)) | `rasterizer` (`crates/engine/render-bridge/src/rasterizer.rs`) | no device to make or free: the bodies write what the game reads and call only the game functions they declare with `calls_guest`; no arm runs a body |
| `OBJECT_CARRIER`, `GAME_SECONDS_TO_TICKS`, `BIPED_ANIMATION_KIND`, `BIPED_AIRBORNE_TEST`, `SCENERY_UPDATE`, `DEVICE_UPDATE`, `PROJECTILE_UPDATE`, `PROJECTILE_STEP`, `UNIT_ANIMATION_STATE`, `EFFECT_CULLED`, `EFFECT_DELETE`, `EFFECT_PART_CREATE`, `AIM_ASSIST_PARAMS` | `sim-native` typed entries (`sim_biped_leaves`, `sim_scenery`, `sim_device`, `sim_projectile`, `sim_units/anim`, `sim_effect_bodies`, `sim_effects_parts`, `present`) | typed Rust over callouts; no arm runs a body. Each module's `GUEST_CALLS` declares what it calls out to |
| the weapon leaf queries (`WEAPON_DEF_FLAG_3` to `WEAPON_BARREL_EFFECT`, 16 points from `0x100f00` to `0x1029d0`, and `GAME_STATE_TEST` `0x159d40`) and the damage section queries (`DAMAGE_INFO` to `DAMAGE_ANY_SET`, 8 points from `0xd5260` to `0xd74b0`), and the placement re-create pass `OBJECT_PLACEMENTS_RESPAWN` (`0xd5640`) | `sim-native` typed entries (`sim_weapon_leaves`, `sim_damage_leaves`, `sim_placement_respawn`) | each leaf reads guest memory and answers `eax`; none calls the guest. `sim_damage_update` and `sim_damage_appliers` run `d5b60` as a Rust function, so no list declares it. The re-create pass runs the leaves `d58a0`, `d5990`, `d59f0` as functions and calls `bf380`, `18e470` and `bf0f0`, declared with `calls_guest_slice` |
| the pool initialisers `LIGHTS_INITIALIZE` (`0xbffa0`), `EFFECTS_INITIALIZE` (`0x175b50`) and `PARTICLES_INITIALIZE` (`0x173de0`) | `sim-native` typed entries (`sim_pool_setup`; [effects-parts.md](../../engine/sim-effects/effects-parts.md#pool-setup)) | each array is laid out in Rust; the allocator `0x124700` (reached through its vtable) and `0x163ba0` run in Rust, as does the lights' `0x1cabc0` (`guest_layout::game_state::cluster`); `0x11c9c0` and `0x296270` are declared with `calls_guest_slice` for another allocator or an unmodelled format. `0x175b50` runs `0x173de0`'s body in Rust in place of its tail jump |
| the barrel fire's callees (`WEAPON_HELD_BY` `0x101f20`, `WEAPON_OWNER`, `WEAPON_IN_HANDS`, `WEAPON_ENTRY_SHAPE`, `WEAPON_SEAT_TEST`, `WEAPON_START_EFFECT`, `WEAPON_HOLDER_EFFECT`, `WEAPON_SPREAD_ROTATE`, `WEAPON_SET_STATE`, `WEAPON_SHOT_RECORD`, `BARREL_PROJECTILE`, `OBJECT_SUPPORT_VELOCITY`) | `sim-native` typed entries (`sim_weapon_fire`) | typed Rust over the guest memory; the unported callees they call are declared in the module's `GUEST_CALLS`, and the typed ones are reached through their hooks, so they are not listed |
| the weapon barrel and magazine writers (`WEAPON_BARREL_MARK_4` to `WEAPON_MAGAZINE_BEGIN`, 5 points from `0x100390` to `0x102cc0`) and the damage appliers `DAMAGE_SHIELD_DEPLETED` (`0xd6a70`), `DAMAGE_DESTROYED` (`0xd6bc0`), `DAMAGE_CHILDREN_DETACHED` (`0xd6b60`), `DAMAGE_UNIT_DESTROYED` (`0xe6460`) | `sim-native` typed entries (`sim_weapon_writers`, `sim_damage_appliers`) | typed Rust over the body's typed part; each module's `GUEST_CALLS` declares the callees still lifted (`0x1008f0`, `0x1058b0`, `0x105a80`, `0x1039a0`, `0x100b80`, `0xa7cd0`; `0x176780`, `0xba7f0`, `0xd6800`, `0xb8540`, `0x108fd0`, `0xb9dd0`, `0x1e0fe0`) |
| the guest's scene-pass list builders: `RENDER_SCENE_PASSES`, `RENDER_LIGHT_PASSES`, `SCENE_ITEMS`, `LAYER_DRAW`, `LAYER_ENTRIES`, `LAYER_BUILD`, `WORLD_GEOMETRY_BUILD`, and the present's disc-error picture blit `RENDER_PRESENT_BLIT` `0x13d80` (`render_unreached::LIST_BUILDERS`) | `render-list-builders-gone` (`render_bridge::render_unreached`, registered in every profile) | the Rust frame builds the world, object and transparent lists itself ([native-renderer.md](../../engine/native-render/native-renderer.md#render-front-end-plan)) and never calls the guest's scene passes, so no profile reaches the bodies; declared with `replaces_guest_at`. The blit's only caller is the present `0x13f10`, which Rust makes in every profile and whose picture `render_frame::publish` places natively. `RENDER_GAME_VIEW` and `SCENE_TRANSPARENTS` have exposed interior sites and are not in the list |
| `GAME_ENGINE_INITIALIZE` (`0x157450`), `NETGAME_STATE_CLEAR` (`0x15ace0`), `NETGAME_STATE_RESET` (`0x15ad30`), `NETGAME_STATE_REBIND` (`0x15adb0`), `NETGAME_ITEM_RELEASE` (`0x15b220`) | `netgame-equipment` (`sim_bridge::netgame_equipment`, [netgame-equipment.md](../../engine/engine/netgame-equipment.md)) | `engine::game_shared::netgame` answers each whole; the arena CRC and the object delete are declared in its `GUEST_CALLS`; no arm runs a body |
| `LAYER_END` (`0x445d0`) | `cache-flush` (`render_bridge::cache_flush`) | the Rust body handles its four guest callouts with runner continuations, retaining the callee roots without registering the retail return PCs as image resumes |
| `OBJECT_TRANSFORM_COMPOSE`, `OBJECT_ROOT_TRANSFORM`, `OBJECT_POSE_MATRIX`, `SIM_MARKER_TRANSFORMS` (where no subsystem body owns the point) | `sim-native`, `ENTRIES` (`crates/engine/sim-bridge/src/sim_native.rs`) | the Rust answers every call and the entries have no resume site; `engine/tests/sim_native_differential.rs` checks each against the lifted body, so nothing compares at run time |
| the animation group: the pose bodies `UNIT_AIM_UPDATE`, `FIRST_PERSON_FILTER_UPDATE` and the 113 manager and graph rows (`manager::bodies`, the named graph lookup `1dd560` included) | `sim-native` (`sim_native.rs`, `install_anim_bodies`) | every row answers from Rust, names no resume site and continues after a guest callee in a runner continuation (`port_callout::finish`); the marker lookup `b8d30` is whole in Rust (its parent resolver `b8ca0` and test `10cf50` included), so no row and no marker segment returns into left-out text |
| `SIM_UNIT_POSE` (`0x112070`), `UNIT_AFTER_ROOT` (`0x112dc0`) | `pose slots, scenery after root, crate: typed` (`sim_bridge::sim_poses_crate`) | typed entries marked `replaces_guest` over `sim_objects::unit_slots`; every guest call declared in `unit_slots::GUEST_CALLS` (its animation operations run as Rust), no resume site |
| `UNIT_AIM_UPDATE`, `FIRST_PERSON_POSE_UPDATE`, `FIRST_PERSON_FILTER_UPDATE` | `sim-native` and `native-simulation-physics` (`sim_native.rs`, `sim_physics.rs`) | the Rust calls the declared guest helpers and finishes through runner continuations. The retail PCs select Rust segments and are covered by the physics and animation differentials |
| The nine effect ports, including decal root and lifetime, contrail release, particle birth, system update and the event step | `sim-native` (`crates/engine/sim-bridge/src/sim_effects.rs`) | the ports finish guest callouts through runner continuations. The unlink hands the freed slot to datum delete (`0x16ba40`) by a declared tail jump. `engine/tests/sim_effects_differential.rs` checks the ports against the original |
| `EFFECT_NEXT_EVENT`, `EFFECT_START_EVENT`, `EFFECT_EVENT_BEAMS` (`0x179190`, `0x1782a0`, `0x17add0`) | `effect-events` (`crates/engine/sim-bridge/src/sim_effect_events.rs`) | typed over guest memory by `sim_effects::event`; no guest call, the bodies are replaced |
| `OBJECTS_PRE_PHYSICS`, `OBJECTS_POST_PHYSICS`, `OBJECTS_FINALIZE` | the tick driver (`crates/engine/sim-bridge/src/tick.rs`, `declare_guest`) | the walks are the tick's object rows ([object-update.md](../../engine/sim-objects/object-update.md#the-walks-in-rust)), declared with `replaces_guest_at`; no hook answers the entries. The per-object updates `OBJECT_PRE_UPDATE` and `OBJECT_POST_UPDATE`, which only the walks call, run as Rust under the rows and leave the lift unreached |
| `OBJECT_NODE_MATRICES`, `OBJECT_FUNCTION_VALUE` | `objects` typed entries (`sim_bridge::sim_post_pose`, `sim_bridge::sim_function_values`) | typed Rust over guest memory, marked `replaces_guest`; the callees still lifted are declared guest calls |
| the render-bridge side pieces that answer every call in Rust: `DEPTH_RANGE_PUSH`, `LIGHT_RESTORE_TARGET`, `SCENE_CLEAR_PRELUDE`, `STAGE_TEXTURES_COMMIT`, `STAGE_TEXTURES_REBIND`, `PIXEL_COMBINER_SET`, `VERTEX_PROGRAM_LOAD`, `VISIBILITY_READ`, `LIGHT_VOLUME_SPRITES`, `DECAL_DECORATOR_DRAW`, `PARTICLE_SETUP`, `CONTRAIL_MATERIAL` | `render-bridge` (`scene_begin`, `target_bind`, `flare_setup`, `pass_setup`, `native_flare_query`, `native_billboards`, `native_decal_decorators`, `effect_materials`) | each closure returns without calling its guest body; an unported case panics by name |
| `VISIBILITY_WALK`, `FLARE_GLOW`, the three fog-fan setups (`0x26880`, `0x26e50`, `0x276d0`), and the scene-list seams (`SCENE_CLUSTER_GATHER`, `SCENE_OBJECT_ORDER`, `SCENE_GEOMETRY_GATHER`, `OBJECT_RENDER_SETUP`, `OBJECT_RECORD_APPEND`, `VISIBLE_LIGHT_LIST`, `LIGHT_GEOMETRY_FLAGS`, `LIGHT_EXTRA_CASTER`, `TRANSPARENT_EFFECT_ENTRY`, `TRANSPARENT_POLYGON_ENTRY`, and the two transparent order sites) | `render-bridge` (`native_flare_query`, `native_flare_draw`, `native_fog_fans`, `native_scene_lists`) | a refusal or a foreign caller is `unimplemented!` naming the stage; no arm runs the body |
| `TRANSPARENT_GEOMETRY` (`0x41020`) | `render-bridge` (`native_transparents`) | every entry is answered in Rust, a `shad`, `prt3` or `PRTM` shader alike; a refusal is a gap, logged once, and the entry draws nothing |
| `PARTICLE_WALK` (`0x00175610`) | `render-bridge` (`native_particle_walk`) | every call is answered in Rust; a refusal or a callback other than `0x00224550` is a gap, logged once, and the walk draws no particles |
| the collision entries (`COLLISION_*`, `SIM_COLLISION_QUERY`, `COLLISION_MOPP_RAY`) | `sim-native` (`sim_native.rs`, `install_collision`) | every arm answers in Rust; an environment or any other cause the bodies cannot answer is a gap (logs once, neutral answer; panics under `H2_GAPS=panic`) naming `collision: <entry>: <cause>`. The sphere pretest answers every caller |
| `SIM_ANIMATION_STREAM`, `SIM_MARKER_TRANSFORMS`, `SIM_MARKER_GROUP` (`1d8f00`), `SIM_MARKER_FILL` (`1d90b0`), `ANIM_GRAPH_MATRICES` (`install_anim_points`) | `sim-native` (`sim_native.rs`) | the kernels answer every call and finish by return; a declined plan is `unimplemented!` naming the entry |
| `FUNCTION_EVALUATE` (`0x13b390`), `RENDER_STATE_RECORD` (`0x3ddd0`) | `sim-native` (`sim_objects.rs`, `install_curve_arm`), `sim-lightmap-store` (`sim_lightmap.rs`) | Rust answers every call and neither entry has a resume site |
| the retail engines' own rule bodies: Slayer's four overridden slots (`SLAYER_KILL` and `+0x14`, `+0x18`, `+0x24`), and the per-player, per-tick, kill, kill-value, state and enemy-test slots of CTF and Assault, Oddball, King of the Hill, Juggernaut and Territories (`RETAIL_RULE_BODIES`, 21 entries) | `rules` (`crates/extensions/game-rules/src/rules/engine_object.rs`) | every multiplayer record starts on the script index, whose engine object holds none of them, and one that cannot play is blocked by name there (`rules::record::move_onto_script_index`); declared with `replaces_guest_at`, and row 6 stops by name on any other engine index (`engine::game_seam::rows`). The engine's update `0x15c150` is kept: the row's one callee runs its shared steps, which are not rules. Each engine's `+0x00` code, `+0x9c` entity type and `+0x8c` trait query stay: the replication and `rules::roles` reach them. `-rules` refuses to boot a pruned image |
| `HS_NEW_MAP`, `HS_EVALUATE_CONSOLE`, `HS_EVALUATE_IMMEDIATE`, `HS_COMMAND_THREAD_NEW`, `HS_COMMAND_THREAD_RUN` | `hs-runtime` (`crates/extensions/game/src/hs_runtime.rs`) | The Rust VM owns the five entries. The console re-enters `HS_NEW_MAP` through its hook. |
| `HS_THREAD_EXECUTE` and script evaluators | `hs-runtime` | `Vm::execute` runs every thread. The VM handles script calls and selects `Native::BY_ADDRESS` before an engine call can park. The feature registers these evaluators and the engine's Rust evaluators by address, including overloads that share a name. |
| the 22 engine leaves (`guest_layout::abi::OVERRIDES`: datum arrays, tag lookup, locale lookup) | `engine-leaves` (`crates/hooking/hooks/src/leaves.rs`) | each adapter runs `runtime_glue::invoke` and returns; a per-leaf switch turned off refuses to boot a pruned image |
| the rest of the collision group's 66 cross-group entries, `BSP_SWITCH` and the MOPP walks `0x2ff8b0`, `0x3009e0` | `sim-native` (`sim_native.rs`, `install_collision` and the lane installers `collision_ports.rs`, `collision_locations.rs`, `collision_lists.rs`, `collision_geometry.rs`, `collision_ray_walk.rs`, `collision_light_lists.rs`, `display_layout_ports.rs`, `install_thunks`) | every entry is a register-exact Rust port in `sim_collision::{bsp, mopp, queries, clusters}`; guest callouts (the listener callbacks, the grow, the ray's vtable callbacks) run as call transfers resumed at their retail sites and are declared with `calls_guest` or `calls_guest_at`; no arm runs its own guest body. `engine/tests/sim_collision_differential.rs` checks each against the lifted body |

A feature that refuses to build (`BuildError`) contributes nothing, so its entries stay lifted.

A function replaced with no hook at its entry is declared with `Builder::replaces_guest_at(addr, name)`
(`Plan::replaced_at`); `Plan::replaced` counts it like a marked implement, and a call into it stops by name like any
other left-out entry.

Keep each Rust module's finite guest targets in its `GUEST_CALLS` list beside the address constants.

A hook on a pruned entry never runs, and the plan turns its feature off at install
(`<point> has no generated original`). The cure is a seam in the Rust port that owns the behaviour, not a kept body to
hang the hook on:

| Pruned entry | Where the behaviour is now | Seam |
|---|---|---|
| `RENDER_SCREEN_EFFECTS` (a callee of the pruned scene passes) | `one_frame::late::draw` | `render_bridge::late_seam::before_screen_effects` |
| `ANNOUNCER_QUEUE_UPDATE` | `game_shared::timers::announcer` | `timers::hold_announcer` |
| `SCREEN_CONVOLUTION_BLUR`'s scope arm | `native_post_glue::plan_effect` | `scope_zoom_hud::zoom_blur`, in the plan |
| `UNIT_DIALOGUE_UPDATE`, `UNIT_LIGHT_UPDATE` | the typed unit update (`sim_units`) | `sim_units::keep_guest_body`: a feature that hooks one keeps its guest body, and the update runs it through the chain |
| `HUD_GLYPH_PIXELS` | `game_render::hud_overlay::fill_with_map` | `hud_overlay::map_glyphs::Source` supplies inline HUD pictures to the native layout and atlas. The guest upload hook is optional |

A hook that is not essential to its feature is marked `HookRef::optional()`: install drops it with a note and the
feature stays on.

The list covers more than direct calls: a call a Rust body hands a driver to make later (a HaloScript builtin's
`SoundCall`, `sim_script::natives::GUEST_CALLS`), a callback it pushes for a guest loop, and a code address it stores
in guest memory for the guest to call (the decal pool's callbacks, `render_bridge::front_end::GUEST_CALLS`). When the
replaced entry was their only holder, an undeclared one is dropped and the call lands in pruned code
(`pruned code hit ... interpreting the original`).

Features declare these calls with `Builder::calls_guest_slice` and the Rust tick driver uses `declare_guest`. The
registration test `every_guest_call_list_is_declared_in_a_boot_plan` checks the inventories against the plans without
a disc.

### The census

`registration::tests::census_of_rust_entries` (ignored; needs `$H2_XBE`, writes `$H2_CENSUS_OUT`) lists every function
entry an `implement` hook or a `replaces_guest_at` declaration names in the window, Theater playback and headless host
plans. Each row gives the state in each profile, the class, whether the lift drops it and, for a kept entry, the
`analyze::prune::why` path to its holder.

| Class | Meaning | Fix |
|---|---|---|
| `replaced` | marked, no resume site, replaced in every profile, dropped from the lift | none |
| `kept-replaced` | replaced in every profile, still lifted: a stored word, an interior entry, a kept caller or another hook's resume site holds the body | read `why`; replace the holder, or declare the held body with `replaces_guest_at` once nothing runs it |
| `unmarked` | an `implement` without `replaces_guest()` | mark it when no arm runs the body; otherwise delete the arm (a gap panics by name) and mark it |
| `resume` | marked, but a hook in the chain names `resume_sites` or `generated_sites` | port the continuation so no segment resumes in the body |
| `profile` | replaced in some profiles only | make the other profile's hook marked, or install the same Rust there |
| `interior` | the point is not an analysis function entry | none: a mid-function point cannot replace a body |

A fallback arm in an unmarked hook shows as `unmarked`; the source says which arm. Dispatcher-level
`register_generated_rust` registrations are outside the plan and are not in the census.

### Reachability

Nodes are owners. A replaced function has two nodes: its entry (cut) and its body. An edge to the entry address stops
there. An edge to one of its interior entries (`dispatch::entries`) reaches the body and keeps the whole owner, since
interior entries register against the canonical owner.

| Root | Source | Kept even if only dropped code refers to it |
|---|---|---|
| XBE entry point, TLS and kernel thunks | `Source::Entry` | yes |
| every address-taken function: code immediates and `Analysis::labels` | `Source::CodeRef` | no: kept only when a kept function holds the immediate (`Node::refs`, `Why::Held`); a function found by `CodeRef` that no function holds stays a root |
| every function a data section points to: vtables, callback tables, handler tables | `Source::DataPointer`, `pointer_seeds`, `dispatch::tables`, `dispatch::catalog`; a stored word that equals an entry | yes, always |
| gap-scan candidates | `Source::GapScan` | yes, except for [individually audited discoveries](#cold-ranges) on the matching image |
| every chain point in the plan that is not replaced | `Plan::chains` | yes |
| every declared Rust call into guest code | `Plan::calls_guest`, fed by the calling modules' lists and phase tables | yes |
| `resume_sites` and `generated_sites` owners | `Hook` | yes |

| Edge | From |
|---|---|
| direct call | `CfgBuilder` (`crates/recompiler/analyze/src/cfg.rs`) |
| tail transfer to another entry: jump, branch, fall-through | the same CFG; `ir::Dest::tail` in the lift |
| switch case landing on another entry | `Analysis::jump_tables` |

A stored word is a root only when it equals a function entry (`Graph::stored`). A word that lands inside a function is
not: it is a case label, the handler of a try block, or a number that happens to equal an instruction start (a table
of random numbers in `.rdata` and the Dolby tables hold hundreds of them), and none of those enters the function from
outside. The slots of a switch's jump table (`Analysis::jump_tables`) are not stored words either: the function that
reads them has an edge for each case.

A function's held references (`Node::refs`, `Why::Held`) are the immediates and displacements of its instructions that
land on a function entry or an instruction start (`dispatch::references`, filtered by `Graph::build`):

| Operand | Read as a held address |
|---|---|
| `imm32` (`push`, `mov r, imm`, `add`) | yes |
| `[disp32]`, no base register | yes |
| `[idx*s+disp32]`, `[base+idx*s+disp32]`: an index register | yes |
| `[base+disp32]`, `lea r,[base+disp32]`: a base register, no index (ModRM mod 01 or 10), in the game's own `.text` (`OWN_CODE_SECTION`) | **no**: a structure offset (`analyze::prune::BASE_DISP_RULE`) |
| the same form in any other code section (D3D, DSOUND, XPP and the rest, by the XBE section header) | yes: library code, where the offset may be a real pointer (D3D `0x3ff240` reads `[ecx+0x401a88]` and `[ecx+0x40186c]`, which would be fields of a 4 MB object; `0x401690` stays kept) |

A code address reaches code as an immediate, an absolute word or an indexed table; the table's words are roots of
their own (`Graph::stored`), and the data views (`Node::data_refs`, `data_addrs`) still read every operand. The rule's
counter is `Graph::base_disp_dropped` (function to the values read as numbers). Retail: eleven actor-record
instructions (`0x272020`, `0x2c41b0`, `0x260670`, `0x1f8a70`, `0x1cec30`) held offsets that equal instruction starts
inside the present `0x13f10`, which kept the present and, through it, the blit `0x13d80`. The ignored registration
test `the_base_displacement_rule_drops_only_the_named_functions` cuts the default profile's replaced list with the
rule off and on and fails on any function that leaves other than the present, the blit, `0x1dd20`, `0x2e540` (each
held only by a field store in the game's code) and what only they reach, and when `0x401690`, `0x401230`, `0x4011e0`
or `0x3f9f00` leaves.

On the image matching `AUDITED_RETAIL_IMAGE`, `NOT_CODE_REFS` identifies numeric operands by instruction address
and value. At `0x1f8ef5`, `add eax, 0x140d4` forms a field address after a null test. At `0x1cec3a`, `push 0x1409b`
passes a size to the allocator at `0x11ca20` (slot 0 of vtable `0x453308`).

Three stores write four-word GPU vertex attribute headers. Instruction `0x1609d` writes `0x101a60` for attribute 6,
and `0x4ea7b` and `0x22560a` write `0x101ad0` for attribute 13. Both words coincide with instructions inside
`0x101a10`. Other uses of either value still count as references.

At `0x402086` the guest stores `0x28c3ff` at `[ebx+0x7f4]` for GPU register `+0x400880` at `0x4020d4`.
Only this operand is a number. The same value can name a channel call inside evaluator `0x28c090`.

Insert `0x7fe90` of the player configuration cache spans values that code uses as plain numbers: flag bit 19
(`0x80000`), the `_controlfp` exception mask (`0x8001f`), NV2A push buffer headers (`0x80200` to `0x80320`) and
words of GPU and device state (`0x80004`, `0x80008`). `NOT_CODE_REFS` lists each such instruction with its value, so
the body can leave the image. At `0x3f5bd3` a two-word GPU packet header `0x8038c` coincides with the return
of the same cache’s retrieval helper `0x80330`. The ignored registration test
`numbers_inside_the_configuration_insert_do_not_keep_it` replays the graph with and without those pairs.

The same test covers five operands inside render pass and session callbacks. These are a retry limit, a
buffer size, the physical arena boundary, a rounding threshold and combiner bits. The two uses of
`0x18000` have independent instruction addresses. Either alone would retain `0x17b60`.

The XBE entry is never cut, even if listed as replaced, so its words still root. The pruned table's ranges cover every
byte of a dropped body, so an indirect jump into one stops by name (see "Boot safety").

An unresolved indirect call or jump adds no edge. It can reach only an address something stored, and every stored code
address is a root or held by a function that is. That is why a function is droppable only when it was found by
`Source::Call` or `Source::TailCall` and its address is taken nowhere.

`prune::Graph::build` (`crates/recompiler/analyze/src/prune.rs`) reads each CFG once: the exiting edges and direct
calls of every function, its held references, and the words data stores. Together these cover `Source::CodeRef`,
`labels`, `pointer_seeds` and the `dispatch` tables, and also a `Call` function whose address is taken too, which
discovery records only as a call. `prune::keep_in` walks the graph, so tests hand it an invented one.

The walk runs on the analyzer's CFG, before lifting, so a dropped function costs no lift, optimisation or emission
time. It is deterministic: sorted inputs, no hash-map order.

The walk is breadth-first and records how it first reached each kept function (`prune::Why`): a root (`Found` with the
discovery source, `Stored` with the stored address, `Extra` for a plan root) or an edge (`From` with the caller and
the address the edge lands on). `Keep::path` follows those back to a root, a shortest chain, so "why is X kept" has an
answer before a range such as the D3D code is cut:

```
h2 analyze --prune-report --replaced cut.txt --why 0x3f6000
```

`H2_REPLACED_OUT=<file> cargo xtask test --disc -p boot -E 'test(the_replaced_list_is_written_for_the_prune_report)'`
writes the plan's replaced list in the form `--replaced` reads.

| Row | Fields |
|---|---|
| `interior` | the address, its owner |
| `why` | one step, the function first: entry, kind (`found:<Source>`, `stored`, `extra`, `edge`), the address it lands on, the caller or `-` |
| `dropped` | entry, the replaced entries whose bodies reach it, or `-` |
| `unknown` | an address that is not code |

### Cold ranges

`prune::keep_cold` ignores stored pointers and discovery roots inside cold ranges. Kept edges still reach in. The
default `emit::pruned::COLD` is empty because the CRT initialiser table alone reaches D3D's `0x3f76e0` from
`0x2d1d0b`. Dropped code without an owning point has root 0 in the pruned table.

Boot's `RETAIL_GAPS` covers
[voice transforms and audio kernels](../../platform/voice/live-voice-host.md#31-keep-the-engine-emulate-the-communicator)
and alignment bytes skipped by jumps or between a return and a retained entry. Only exact `GapScan` discoveries
without stored pointers lose root status on the matching image. Calls, branches, held addresses and explicit roots
still count. Both stamps include the fingerprint and entries.

The interface and storage menu pass file error callbacks at `0x236973` and `0x236989`.
Each starts with `push esi` one byte after a `pop esi` on a different path.
`guest_layout::points::image_entries` exposes both exact starts so the emitter can dispatch to them.

### Library cuts

`prune::libraries` groups code sections from the XBE header.

| Library | Sections |
|---|---|
| XOnline | `XONLINE` |
| XNet | `XNET` |
| D3D8 | `D3D` |
| DirectSound | `DSOUND` and the two verified destructor adjustors at `0x3321c5` and `0x3321cd` |
| WMA | `WMADEC` |
| Bink | every `BINK*` code section |
| XPP | `XPP` |

`prune::keep_libraries` walks with every library cut and reads the result:

```mermaid
flowchart TD
    cut[walk with every library cut] --> any{a function kept<br/>inside a cut library?}
    any -->|no| done[every library dropped]
    any -->|yes| hot[that library stays whole]
    hot --> cut
```

- A cut library is a cold range whose own vtables are no roots either. An entry into it is answered when it is a
  replaced entry (a Rust hook stands in) or is named in the `declared` set. Calls to answered entries stop at the cut
  as they do for any replaced function.
- Boot puts individual [DirectSound](../../platform/dsound/dsound.md),
  [WMA](../../platform/wma/wma.md#runtime-boundary) and XHV FFT overrides into `Replaced::entries` from
  `dsound::overrides::ENTRIES`, `dsound::register::XMO_ENTRIES`, `dsound::xwma::ENTRIES` and
  `engine::voice_transform::KERNELS`. The `host:dsound` roots require all three even on clock-only hosts. The Rust
  `DirectSoundDoWork` still runs the guest stream callbacks. Boot refuses `--no-dsound` on an image that omits these
  entries.
- The `declared` set is `Replaced::declared`, which boot fills from the remaining host answers
  (`boot::registration::host_answers`): the Bink API and its DirectSound callback (`bink_hle::addr`, answered in skip
  mode and playback mode alike), the D3D entries (`render_bridge::guest_entries::ENTRIES`), XAPI's input overrides and
  XPP static initialisers (`xapi::register`), the Live entries (`live_hle::entries::ENTRIES`) and the two library
  answers (`live_hle::LIBRARY_ANSWERS`: XOnline's static constructor `0x3c9b3a`, and its fatal-error report
  `0x3b0272`, a named stop), all installed by `live_hle::register_entries` in every boot, with the `.XTLID`, `XON_RD`
  and coincident data words of XOnline and XNet (`crates/apps/boot/src/registration/declared.rs`), and the words of
  data that equal a library address and are no pointer (`LIBRARY_DATA_WORDS`, each with where it lies). An entry
  outside every library is ignored. Each root's feature is `host:` and its layer; the pruned table lists the ones the
  lift cut, and boot refuses a switch that leaves a layer out (`--no-bink`, `--no-d3d`, `--no-xapi`) while one of its
  entries is cut. A declared entry that is reached anyway stops with `Event::Pruned`.
- A data section only one library owns (`Library::data`: `BINKDATA`) holds its own pointers whatever gaps its tables
  have: a stored word in it that lands in the library is no root while no code outside the library names an address in
  the section and no data outside it points in (`Node::data_addrs`, `Graph::data_pointers`).
- A vtable can point across sections of the same library. The walk checks both DirectSound vtable slots, the ECX
  adjustments and both jump targets before including the two thunks. An outside holder keeps the library.
- A stored word found only in a metadata section (`prune::METADATA_SECTIONS`: `DOLBY`, `DSPImage`, `$$XTIMAGE`,
  `$$XSIMAGE`, `.XTLID`) that lands in a cut library is no root (`Graph::blob_only`): those sections hold tables of
  numbers, images and the XDK's library-ID table. If a method also appears in a private vtable, an unreferenced copy
  in metadata (`Graph::blob_words`) leaves the vtable private.
- On the audited retail image, a numeric value stored only in `DOLBY` also loses its stored root outside the library
  cuts. The whole image must match `AUDITED_RETAIL_IMAGE`. Code that holds the value or refers to a word containing it,
  or a pointer to that word from outside `DOLBY`, rules out this exception. The DSP constants at `0x565938` and
  `0x565950` both equal the location of another DSP word at `0x5679c8`. Neither is a host table reference. Other table
  analyses still count both. Direct calls, table dispatch and explicit roots still retain their targets.
- An operand of a kept function (`Node::refs`) that equals an address inside a cut library's function, where no
  function starts, is a number, not an entry: an entry from outside is a function start. (`push 0x3be000`, a buffer
  size, equals an instruction in XOnline; the same holds for an XNet word in D3D and WMADEC.) An operand equal to a
  function start still counts.
- A declared entry is answered only while its own library is cut; in a library that stays it is lifted like any other
  function. A cut of XOnline or XNet is valid only where every boot installs the Live overrides. With Live on,
  `live_hle::register` does. With Live off, or a film played from its start, `boot` calls
  `live_glue::install_offline`, which installs the same overrides over a disabled `Hle`
  (`live_hle::register_entries`): no account, no service and no socket, so `XOnlineGetUsers` lists no user, logon is
  refused, and `XNetGetEthernetLinkStatus` reports a disconnected cable. Its entry at `0x36c47d` sits in
  `.text`, so desktop boot registers it separately as a `host:live` replacement in `registration/profiles.rs`.
- The `XON_RD` section holds XOnline's own message and handler tables. Its words cannot be the section's own
  (`Library::data`) because 51 `.data` words point into it; those lie in `0x4653c0..0x466d50`, which only XOnline
  names. The 21 code pointers in it are declared (`XON_RD_WORDS`) instead.
- A library's own vtable is a table of code pointers in a data section whose every word that lands in the library is
  named, by instruction displacements or immediates (`Node::data_refs`), only by functions of that library, and that
  no data word points at. Such a table is reached when a kept function of the library names it, never as a root. Every
  other stored word that lands in a library is an entry from outside: a root, in the audit as a `stored` entry (the
  CRT initialiser table that calls `0x3f76e0` is one).
- An unreferenced table stays a root because undiscovered code may hold it.
- A library with an unanswered entry counts its own roots again. Individual replacements still cut their bodies and
  newly unreachable callees. Calls from other kept libraries count as entries.
- Both tiers and boot use `Replaced::keep`. A dropped library leaves `range` rows with root 0. `H2_LIFT_PRUNE=0` lifts
  all of it.

`h2 analyze --prune-report --replaced FILE --libraries [--declared FILE]` adds a `library` row per library (name,
`cut` or `kept`, functions, bytes, inbound count) and an `inbound` row per entry that keeps one (library, entry, kind
`stored`, `extra`, `edge` or `held`, address, caller or `-`). The boot test
`the_declared_list_is_written_for_the_prune_report` writes `H2_DECLARED_OUT` for `--declared`. Use `H2_REPLACED_OUT`
for `--replaced`. The boot tests include guest-call roots and the image-specific gap audit.

### Static initializers

Boot checks each omitted callback before installing it. The CRT walks `0x461190..0x461810` at `0x2d1cee`. Full images
run the originals, except the
[object name methods](../../engine/sim-objects/object-update.md#object-names).

| Table callback | Native action | Code under `crates/apps/boot/src/` |
|---|---|---|
| CRT word copies (`host:statics`) | Copy a live word via EAX or XMM0, clearing the upper lanes on scalar loads | `static_initializers.rs` |
| DirectSound CRT stores (`host:statics`) | Store each immediate pointer without changing EAX, XMM0 or flags | `static_initializers.rs` |
| CRT startup and shutdown (`host:lifetime`) | Run any constructor, register the original exit callback and resume on the guest stack. Exit callbacks return, store a word or jump to a destructor. | `static_lifetime.rs` |
| Scalar deleting destructors (`host:deleting`) | Call the destructor and check bit zero of the flag on return. Release through operator delete or the current pool when requested, then return the object. | `deleting.rs` |
| Stored outputs (`host:table_outputs`) | Read fields and globals, return fixed results or write the minimum bit count and variant settings in guest order | `table_outputs.rs` |
| Stored getter without direct callers (`host:constant`) | Return the image constant in EAX | `constant_getters.rs` |
| C++ exception table (`host:exception`) | Set EAX to the frame descriptor or ECX to the cleanup object. Jump to the handler with the original stack and the flags from any pointer addition. | `exception_callbacks.rs` |
| C++ cleanup call (`host:cleanup`) | Push the frame arguments, call the destructor and resume at the original return address to pop ECX or adjust ESP and flags. | `exception_callbacks/cleanups.rs` |

### Native methods and forwarding calls

The boot plan and installer share `CALLBACK_FAMILIES` in `crates/apps/boot/src/lib.rs`. Boot checks the entry bytes
before binding a method. The keep walk retains each destination unless another native family or hook owns it. This
includes callbacks passed by address, such as screen loaders and UI array destructors.

A match in a symbol table alone never removes code. When the boot plan hooks a checked callback, `expose_hooked_callbacks`
hands its body to the hook chain as the original. The runtime keeps the callback's native continuations separate
from the image's resume table, so a return enters the body without running the entry hooks twice.

Unit simulation and impact callbacks share `simulation_abi.rs`. A waiting x87 instruction reports a pending
exception before reading its operand. An unmodelled conversion preserves the destination word.

| Family | Native action | Implementation in `crates/apps/boot/src/` unless specified |
|---|---|---|
| Tail jumps and C++ adjustors | Jump through dispatch with the caller's stack. A subtraction adjusts ECX and sets the arithmetic flags. | `direct_tails.rs`, `adjustor_thunks.rs` |
| Havok callbacks | Set up and release level physics. Keep exception frames around constructors and preserve member arguments and return sites. | `physics_environment_methods.rs`, `cinfo_create.rs`, `cinfo_methods.rs`, `cinfo_thunks.rs` |
| Screens and lists | Construct embedded lists and destroy their items through the original array helper and element callback. | `ui_constructors.rs`, `ui_lists.rs`, `screen-bridge/src/destructors.rs` |
| Player widget, controllers and screens | Read player fields, handle controller state and preserve calls into the screen manager. | `player_widget.rs`, `ui_controller.rs`, `screen_queries.rs` |
| Session and player data | Read membership and player state, update records and copy save data in the direction selected by DF. | `session_members.rs`, `session_interface.rs`, `player_queries.rs`, `result_records.rs`, `save_queries.rs` |
| AI, objects and physics | Read and update guest records, including the original scratch registers at calls and returns. | `behavior_queries.rs`, `clump_queries.rs`, `object_queries.rs`, `unit_queries.rs`, `havok_queries.rs` |
| AI scripts and multiplayer rules | Check squad membership, find players, set vehicle speeds and update flag timers and teleporters. | `ai_script_runtime.rs`, `lib.rs` binds `sim_bridge::multiplayer_math` |
| Game sound | Advance loops, query spatial properties, submit sounds and update channel state. | `lib.rs` binds `sim_bridge::sim_sound::{scalars, methods, game_loops, channel_methods, spatial_methods}` |
| Animation | Copy or interpolate a channel from the sampler's current track and frame, and update the unit's animation state. | `animation_readers.rs`, `unit_animation_methods.rs`, `lib.rs` binds `sim_bridge::animation_codecs` |
| AI and simulation | Walk the squad, actor, behaviour, biped, object and Havok component records. | `squad_queries.rs`, `actor_methods.rs`, `behavior_methods.rs`, `biped_queries.rs`, `object_methods.rs`, `havok_component.rs` |
| Presentation and rules | Look up animation records, update effects and run interface and game engine methods. | `animation_definitions.rs`, `effect_queries.rs`, `interface_methods.rs`, `game_engine_queries.rs`, `gameplay_state.rs` |
| Scalar results and field access | Preserve register widths, flags, memory access order and stack cleanup. | `scalar_returns.rs`, `simple_methods.rs`, `field_setters.rs` |
| Menus, dialogs, lists and messages | Dispatch screen actions and preserve UI handlers, including the save slot completion at `0x2acde0`. | `screen-bridge/src/lib.rs`, `profile_menu_methods.rs`, `save_slot_methods.rs`, `lobby_screen_methods.rs` |
| Simulation actions and views | Read event descriptions, check join progress and deliver floating-point exceptions at the original instruction. | `simulation_abi.rs`, `simulation_unit_methods.rs`, `simulation_weapon_methods.rs`, `simulation_view_methods.rs` |
| Render passes | Retain particle methods reached through both object tables. | `render_pass_methods.rs` |

The shift handler owns the completion buttons' return at `0x238bdb`. The cursor fingerprint includes `0x237f0e`.
`ai_swarm_methods::usb_tree` owns USB callbacks. Voice requests use `voice_dispatch_methods` and completions call `voice_participant_methods`.

Boot owns the lift plan and passes selected addresses and a byte reader to the bridge, which handles SIMD and x87.
Boot reads `screen_bridge::FAMILIES` and `physics_bridge::FAMILIES` for entries and targets. The `guest-callback` installer checks fingerprints and return sites before binding a family.
`Dispatch::resume_claimed` checks image selectors and native continuations before binding a return site.

The image test `only_the_table_callbacks_leave_the_shared_image` restores each family in reverse order. It compares
the exact set of lifted entries and their guest byte counts. The member call through `0x2df3e0` and `0x2decc0`
exercises both a native forwarder and a native tail jump before control reaches `0x2fc4e0`.

### Boot safety

```mermaid
flowchart TD
    call[call, tail jump or return<br/>lands on a dropped address] --> how{registered?}
    how -->|no handler resolves| table{in the pruned table?}
    table -->|yes| gaps{H2_GAPS=panic?}
    gaps -->|no| interp[entry fallback interprets the original<br/>one gap error per address; counter lift_pruned_hits]
    gaps -->|yes| stop[Event::Pruned stop: target, owning point, caller PC]
    boot[boot] --> chk{every pruned root replaced<br/>in the live plan?}
    chk -->|no| refuse[refuse to start: names the switch or feature<br/>and says H2_LIFT_PRUNE=0]
    chk -->|yes| run[run]
```

| Path into dropped code | What happens |
|---|---|
| direct call from kept generated code to a dropped entry | a dropped entry has no entry index, so the call is emitted as a dispatched call; a replaced entry's hook chain answers it; no `h2fn_<entry>` symbol exists |
| any call, jump, return or resume nothing resolves | the entry fallback takes a pruned address (`Runtime::resolve_with_generation`, `crates/runtime/runtime/src/services.rs`) and the interpreter runs the original from the XBE |
| the fallback interpreter (`crates/runtime/recomp/src/fallback.rs`) | on each entry into a pruned range it logs `pruned code hit at <pc> ... (replaced entry <root> <point>)` once per address, target `gap`, and carries on decoding |
| under `H2_GAPS=panic` (set by `cargo xtask test`) | the runner looks the target up in the pruned table (`runner.rs`) and stops with `Event::Pruned`, naming the range's replaced entry; the interpreter stops the same way |
| a hook marked `replaces_guest()` that transfers to its body anyway | the same stop, naming the point |
| a switch or profile that turns the replacing feature off | boot refuses before the first guest instruction (`boot::registration::check_pruned`) |

Ranges are the dropped functions' CFG blocks less every byte a kept owner's instructions cover, so a tail shared with
kept code stays runnable. Each is owned by the lowest replaced entry whose cut body reaches it. **Code**:
`crates/recompiler/emit/src/pruned.rs`, `crates/runtime/runtime/src/pruned.rs`.

A hit is a path Rust does not cover yet, so each gap line is the next port. Interpreting is slow, so a gap on a hot
path shows in the frame time. The stop's message names the dropped address, the replaced point it hangs from, and the
caller: a call's return address, else the EIP the transfer left.

### Static checks

The stop above finds a pruning crash at run time. The checks in `crates/apps/boot/src/registration/prune_check.rs`
find the same crashes before a boot. They run in the normal suite over the plan of every boot profile
(`profile_cases`: window, Theater playback, host) and, for the image checks, the retail keep set (`$H2_XBE`, else
`disc/default.xbe`; skipped without one, as the lifted differentials are).

| Test | Fails when | Fix |
|---|---|---|
| `every_profile_plan_resolves_without_conflicts` | any profile's plan, or a profile with Slim, Desktop or Gpu render hooks, refuses: two names at an address (`TwoNames`), two implementations of a point, an unordered pair. It lists every conflict, where boot panics at the first | remove one of the two hooks, or order them |
| `rust_calls_and_resumes_land_in_kept_code` | a guest address Rust calls or resumes at lies in a dropped function that no replaced body reaches | declare it (`calls_guest_at`, or a `GUEST_CALLS` list passed to `calls_guest_slice`), or port it |
| `callees_of_replaced_bodies_are_not_called_by_rust` | the same address lies in a dropped function that a replaced body reaches. The line names the replaced point and the call path from it | declare the callee, or port it and install the hook (an installed hook entry is no finding) |
| `required_hooks_of_always_on_features_are_on_kept_code` | a hook an always-on feature needs lies in a dropped function, so install refuses the boot. The line names the feature, the hook and the function | mark the hook `optional()` when nothing can reach the function any more; else keep the function |

The addresses come from two places:

- the plans: every `calls_guest` point and each hook's `generated_resumes` site. The hook supplies its own
  `resumes` sites. A separate check verifies their ownership at the implementation entry.
- a scan of the non-test source under `crates/` (comment lines and `#[cfg(test)]` modules skipped). It reads
  `GuestCall::new(X)`, a HaloScript body's `SoundCall::new(X, then)`, `TransferAbi::resume(X)` and `jump(X)`, the
  callee `X` of `g.call(c, X, ret)` (its return site is a Rust segment boundary, finished by `port_callout::finish`,
  so it is no resume) and the elements of `..CALLS: &[u32]` lists. The `light_gather` bodies that run only under the
  differential tests (`DIFFERENTIAL_ONLY`) are not scanned. `X` is a hex literal or an `UPPER_CASE` path: `NAME.base`
  reads the points tables, any other name the `const NAME: u32` of the same file, else the one value every file gives
  it. A variable, a field or a name with two values is not static; the test prints how many sites that leaves, and
  each finding names `file:line`.

A call or jump into dropped code must land on a replaced entry. For `TransferAbi::resume`, the test installs the
omitted callbacks into an empty dispatch and checks the exact continuation address. A native continuation answers
only a resume. Hook declarations still require their generated sites.

The unit ping query returns control to the Ghost skull gate at `0xc9869` with the comparison flags intact. Its
fall-through at `0xc986b` stays available to Firefight. The scanner tests (`registration::prune_check::scanner`)
need no image.

### Differential tests

The differential tests in `crates/engine/engine/tests/` (for example `particle_walk_differential.rs`) open the XBE
named by `H2_XBE`, check its hash, lift the original function with `lift::Lifter` and run it on `ir::interp` in a
`FlatMemory` of their own. They load no image and read no entry table. They call `Lifter::lift(entry)` directly, which
takes no keep set, so a pruned function still lifts on demand. **Code**: `crates/engine/engine/tests/common/`,
`lift::Lifter::lift`.

`plan_image` is the only caller that filters. `h2 lift`, `h2 disasm` and `h2 analyze` show the whole image.

## Interfaces

| Interface | Shape |
|---|---|
| `HookRef::replaces_guest(self) -> Self` | marks an `implement` hook; any other kind carrying it fails the feature's build (`BuildError`) |
| `Builder::calls_guest(&mut self, point: &'static Point)` | declares a guest function the feature's Rust calls; a point missing from the image turns the feature off, as a hook's does |
| `Builder::calls_guest_at(&mut self, addr: u32, name: &'static str)` | declares a target by address, with a diagnostic name for addresses outside the points table |
| `Builder::calls_guest_slice(&mut self, addresses: &[u32])` | declares a module's targets with point names where available and address labels elsewhere |
| `Plan::calls_guest: BTreeMap<u32, &'static Point>` | the on features' declared calls, by address: roots for `prune::keep` |
| `Plan::replaced(&self, entries: &BTreeSet<u32>) -> BTreeMap<u32, &'static Point>` | the conditions above |
| `hooks::replaced_in_every(plans, entries) -> BTreeMap<u32, &'static Point>` | `Plan::replaced` in every plan; none given, none replaced |
| `boot::registration::replaced_entries(entries: &BTreeSet<u32>) -> BTreeMap<u32, &'static Point>` | the window, playback and light-host cases of `registration/profiles.rs`, default switches; panics if a profile's registration or plan fails |
| `analyze::prune::keep(xbe, analysis, replaced: &BTreeSet<u32>, extra_roots: &BTreeSet<u32>) -> Keep` | `Keep { kept: BTreeSet<u32>, why: BTreeMap<u32, Why>, dropped: BTreeMap<u32, Dropped>, digest: u64 }`; `Keep::path(owner) -> Option<Vec<(u32, Why)>>`, the chain back to a root; `Dropped { by, bytes }`, `by` the replaced entries whose cut bodies reach it through dropped code; digest FNV-1a over replaced then dropped |
| `analyze::prune::keep_libraries(graph, replaced, declared, extra_roots, cold, libs: &[Library]) -> Cut` | `Cut { keep: Keep, audit: Vec<LibraryAudit> }`; `LibraryAudit { name, ranges, functions, bytes, cut, inbound: Vec<Inbound> }`; `prune::libraries(xbe)` builds `libs`; `report_libraries(audit)` is the TSV (see "Library cuts") |
| `emit::plan_image(analysis, xbe, passes, keep: Option<&Keep>)` | `None` lifts everything; `emit::lifted_entries` is its entry list, which both tiers' builds lift |
| `emit::pruned::Table` | `root` rows (entry, point, feature) and `range` rows (start, end, root), tab-separated text, exported NUL-terminated as `h2gen_pruned_v1`: `h2gen_pruned.c` on clang (`emit::pruned::write_c`), a data object on the fast tier (`clif::build_dylib_pruned`). No symbol, nothing left out. `recomp::load_module` reads it into `Module::pruned`, the dispatch tables and the interpreter |
| `boot::registration::lift_replaced() -> emit::pruned::Replaced` | replacement candidates common to all profiles, with each entry's feature, plus every profile's `Plan::calls_guest` as roots. `boot::register_image_entries` registers it via `recomp::register_lift_replaced`. The stamps use the declared addresses. When pruning is on, `recomp::prune::plan` filters the candidates against the analysed function entries |
| `boot::registration::check_pruned(roots, plan)` | boot's refusal: a cut root `plan.replaced` no longer holds, named with its feature and `H2_LIFT_PRUNE=0` |
| `Event::Pruned { caller, target, root, point }` | the stop; `runtime::pruned::hits()` is `lift_pruned_hits` |
| `h2 analyze --prune-report [--replaced FILE] [--libraries [--declared FILE]] [--why ADDR]...` | with `--why`, only the rows of `prune::why` for each address (see "Reachability"). Otherwise TSV, three row kinds, each after a `#` header. `point`: entry, name, body (`dropped`, `kept`, `unknown`), functions dropped alone and shared, bytes alone, shards, shards it alone empties. `function`: entry, source, bytes, shard, the points that drop it. `total`: functions, kept, dropped, bytes, shards touched, emptied, digest. `FILE` is one hex entry per line and an optional name; slice 2's list replaces it |

### Build caches

| Cache | Effect of a newly replaced piece | Change needed |
|---|---|---|
| emit receipt (`crates/apps/cmd-dev/src/emit_cache.rs`) | rebuilding `h2` with changed declarations invalidates the receipt | the receipt hashes the executable |
| shard files | names depend on the entry address only, so no function moves; a shard that loses a function changes text (callers' direct-call indices are symbols, so other shards do not), a shard that loses all of them is not written and the stale file is removed | none |
| object cache (`H2_OBJ_CACHE`) | untouched shards hit; changed shards compile smaller; emptied shards compile nothing | none |
| entry table and pruned table | change with every prune set | they stay in their own file so one small object rebuilds |
| clang and fast module stamps (`recomp::build_stamp`, `tier::fast_stamp`) | a changed replacement candidate or guest-call root invalidates a pruned module. Changing the effective `H2_LIFT_PRUNE` value also invalidates the module | `recomp::prune::stamp_digest` hashes the effective switch and, when enabled, the declared addresses before XBE analysis or the keep walk |
| slim module (`emit::write_slim_module`) | dropped wins over cold: no cold route for a dropped entry | filter before the native/cold split |

The fast tier lowers the same filtered owners ([cranelift-tier.md](../clif/cranelift-tier.md), "What the fast tier
is"), so both tiers register the same addresses and the same pruned table.

## Rules and limits

- A dropped function never runs quietly. Every path is a refused boot or an `Event::Pruned` stop.
- The prune set is a function of the XBE and the `h2` executable alone. A user's switch file never changes what is
  lifted.
- Unmarked means kept. Any doubt in a table above resolves to keeping.
- Data-pointer roots are never cut, even for a table only dropped code reads. That needs proof no other code reaches
  the table, which the analyzer does not have.
- `H2_LIFT_PRUNE=0` is the diagnostic arm: a whole image for bisecting a `Event::Pruned` or running with a replacing
  feature switched off.
- A snapshot taken on a whole image can hold a return address inside a function a pruned image drops. Restoring it
  stops by name.

### Slices

| # | Slice | Tests |
|---|---|---|
| 1 | `h2 analyze --prune-report` over a hand-given entry list: `analyze::prune::keep`, report only, nothing dropped. Gives the win before anything is built on it | invented graphs in `prune.rs`: a chain cut at a replaced entry; an address-taken callee, a gap-scan root and a callee reached from two sides stay; an interior entry keeps its owner; the entry point stays; nested cuts; determinism and digest; report rows. One synthetic image checks `Graph::build` |
| 2 | `HookRef::replaces_guest`, `Builder::calls_guest`, `Plan::replaced`, `registration::replaced_entries`. Marks `controls-text` | `crates/hooking/hooks/tests/plan.rs` (`mod replaced`): marked implement is replaced; a refusing `before`, a compare arm, observers and an unmarked implement are not; a resuming port is not; the mark on a `before` refuses the feature; switch off is not; profile intersection; `calls_guest` roots. `controls_text.rs` and `registration/tests.rs`: `CONTROLS_ROW_TEXT` is replaced in every profile |
| 3 | `plan_image` takes the keep set; pruned table; `Event::Pruned`; fallback refuses; boot check; `H2_LIFT_PRUNE` | `emit/tests/prune.rs`: A calls replaced B, only B reaches C; module builds on both tiers; a call of C stops naming B; a return into B's body stops by name; the fast tier's module carries the same table. Boot test (`registration/tests.rs`): a pruned root with the feature off refuses and names it |
| 4 | Cache keys: receipt settings, fast stamp, slim split | receipt misses on a changed digest; an untouched shard's object key is unchanged; an emptied shard's file and object go |
| 5 | Narrow `CodeRef` roots to immediates held by kept functions, to a fixed point | synthetic: a callback referenced only from a dropped function is dropped; referenced from data, kept |
| 6 | Retail measurement and a note | `#[ignore]` disc test: keep set closed, digest stable across two runs; boot check on the fast tier with `lift_pruned_hits` at 0 |

Slices 1 and 2 are independent. Slice 3 needs both.

### Measuring the win

| Number | From |
|---|---|
| functions dropped, per replaced point and total | `h2 analyze --prune-report` |
| shards changed and shards emptied | the same report (`entry >> emit::SHARD_SHIFT`) |
| generated C bytes | `WriteReport` |
| cold clang build time, `H2_OPT=2`, empty object cache | `h2 lab` on the quiet machine, `H2_LIFT_PRUNE=0` against the default |
| fast tier build time | the same pair with `--tier fast` |
| module size | the dylib |

Results go in `notes/lift-pruning.md`, dated, with the commit.

## Evidence

`emit::lifted_entries` counts the emitted bodies. The boot test `only_the_table_callbacks_leave_the_shared_image`
compares the entry sets with each family restored, including DirectSound. Tests compare each callback to the original
XBE in `ir::interp`.

## Measured

[The retail measurement](notes/lift-pruning.md) records the replacement count, retained bodies by reason and guest
bytes left out. It separates the boot plan from the standalone report.

`the_retail_image_leaves_out_most_of_what_rust_replaces` checks the replacement and byte floors on the retail XBE.
Each kept body counts once, by the first reason the walk reached it. An explicit root can be a guest call from Rust or
a continuation site. A control transfer can be a direct call, tail transfer, branch or switch.

The no-disc test `the_replacing_features_are_replaced_in_every_profile` checks the replacements each plan has. A fallback that runs the guest body keeps it in the lift.

## Not verified

- Whether a hooked hot callee is reached through dispatch or a static direct call in each tier.

## Related

- [LIFTER.md](../README.md): the pipeline and transfer contract.
- [dispatch-coverage.md](../analyze/dispatch-coverage.md): the table census and root closure the walk reuses.
- [BUILD-CACHE.md](build-cache.md): receipt and object keys.
- [cranelift-tier.md](../clif/cranelift-tier.md): the fast tier's stamp and shared plan.
- [feature-engine.md](../../hooking/hooks/feature-engine.md): hook kinds and chains.
