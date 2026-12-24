# The lifted remainder, mapped to Rust

Status: Design. An inventory of the guest code the build still lifts, and the Rust crate each part ends in; nothing here is built by this page.
Code: `crates/recompiler/analyze/src/prune.rs` (what is lifted), `crates/tools/xtask/src/probe/owner_map.rs` (who owns an address), `crates/engine/sim-bridge/seam-ledger.toml` (the seams). Tests: none.
Switch: none.

Measured at: `6ec925a2e`, on the fast-tier module built 2026-11-29 and the clang tier's C shards built 2026-11-28 ("Evidence").

What runs on top of retail today, by group and seam: [overlay.md](../overlay.md).

```text
 lifted: 18,607 functions, 4,041 KB of guest code      left out of the lift: 193 ranges, 50 KB (1.2%)

 port to World systems   ██████████████████░░░░░░░░░░░░░░░░░░░░░░  1,798 KB  44.5%   6,576 fn
 replace by our design   ███████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░  1,117 KB  27.6%   5,521 fn
 delete (libraries)      ██████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░    992 KB  24.5%   5,780 fn
 host services           █░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░    135 KB   3.3%     730 fn
```

Under half of the lifted bytes need a port. The rest is the network stack,
the menus, the render front-end and the retail game engine, which our own
designs replace, and the XDK libraries, which the host already answers. The
one rule: a subsystem's lifted code is deleted when no kept guest function
calls into it and no Rust calls out to it, so the order below follows the
callers.

## How it works

Three states, per guest function (`analyze::prune::keep`,
[lift-pruning.md](../../recompiler/emit/lift-pruning.md)):

| State | Count | What it means |
|---|---:|---|
| Left out | 193 ranges, 50 KB, under 69 replaced roots | Rust owns the entry and nothing kept reaches the body; a call stops by name |
| Lifted, entry answered by Rust | 150 `implement` sites (source census): 129 marked `replaces_guest()`, 21 not; the per-entry count comes from the census test | a hook runs first; the body stays because an arm falls back, a site resumes inside it, or kept code holds its address |
| Lifted and run | the rest of 18,607 | the guest body is the implementation |

The lifted image is 4,041 KB of 4,091 KB of code. Rust replaces far more
than 1.2% of the game's work, but a replaced body stays lifted while one
kept caller, one data table or one fallback arm names it. Each section below
says which callers hold its group.

### The groups

Sizes are address spans of lifted functions (KB of 1,024 bytes). "Points" is
the group's named points in `guest_layout::points`. "Entries" is functions
called from another group's lifted code. "Indirect" is indirect call sites
inside the group (vtables and callback tables).

| Group | Functions | KB | Share | Points | Entries | Indirect | Held lifted mostly by | Fate |
|---|---:|---:|---:|---:|---:|---:|---|---|
| AI | 1,426 | 456 | 11.3% | 37 | 230 | 62 | scripts 95, UI 58, objects 49 | port: `sim-ai` |
| Objects, units, weapons, vehicles | 1,260 | 434 | 10.7% | 162 | 447 | 137 | AI 127, players 113, scripts 106 | port: `sim-objects` |
| CRT, XAPI, XHV and other XDK in `.text` | 3,122 | 389 | 9.6% | 6 | 260 | 604 | XOnline 109, network 57, render 45 | delete |
| Network and session | 1,726 | 357 | 8.8% | 40 | 348 | 342 | UI 221, objects 33 | lifted; `sim-net` replaces it kernel by kernel ([netcode-options.md](../../live/netcode-options.md)) |
| UI, menus, HUD drawing | 2,575 | 345 | 8.5% | 172 | 241 | 671 | game 50, render 43, shell 33 | replace: content packages, overlay |
| Render front-end | 756 | 293 | 7.3% | 148 | 236 | 57 | UI 100, network 45, objects 39 | replace: `native-render` stages |
| Havok library | 1,391 | 289 | 7.2% | 30 | 212 | 1,079 | physics glue 113, objects 40 | port bit for bit: `sim-havok` |
| XOnline | 914 | 178 | 4.4% | 0 | 97 | 66 | network 89 | delete |
| Players, input, camera, first person | 502 | 139 | 3.4% | 33 | 248 | 12 | UI 74, network 50 | port: `sim-players` |
| Physics glue | 462 | 125 | 3.1% | 5 | 168 | 205 | objects 93, AI 19 | port: `sim-havok` |
| Game engine and modes | 464 | 122 | 3.0% | 37 | 178 | 60 | UI 71, network 41 | replace: rules VM, `sim-game` |
| Animation | 233 | 112 | 2.8% | 9 | 101 | 274 | objects 72, players 34 | port: `sim-anim` |
| WMA decoder | 141 | 101 | 2.5% | 0 | 2 | 26 | sound 1 | delete |
| Bink | 255 | 84 | 2.1% | 0 | 10 | 66 | UI 10 | delete |
| XNet | 381 | 77 | 1.9% | 0 | 74 | 282 | XOnline 53, network 31 | delete |
| D3D8 | 232 | 76 | 1.9% | 0 | 91 | 60 | render 89, UI 22 | delete |
| Effects, particles, decals, functions | 222 | 74 | 1.8% | 18 | 79 | 44 | UI 32, objects 19, render 18 | port: `sim-effects` |
| HaloScript | 708 | 72 | 1.8% | 34 | 21 | 11 | players 6, AI 4 | port: `sim-script` |
| Sound | 278 | 70 | 1.7% | 44 | 71 | 63 | scripts 19, shell 16, UI 16 | port: `sim-sound` |
| Maths and strings | 297 | 64 | 1.6% | 9 | 122 | 22 | objects 49, players 28 | host: `sim-core` |
| DirectSound | 475 | 54 | 1.3% | 0 | 63 | 267 | sound 52, Bink 16 | delete |
| Cache, tags, IO, pools | 280 | 50 | 1.2% | 22 | 166 | 44 | UI 56, render 39, shell 38 | host: formats, `assets`, `sim-world` |
| XPP (controllers) | 260 | 34 | 0.8% | 0 | 10 | 212 | players 7 | delete |
| Collision | 94 | 27 | 0.7% | 9 | 66 | 2 | objects 29, AI 19 | port: `sim-collision` |
| Shell: main loop, game state, transitions | 153 | 21 | 0.5% | 16 | 72 | 38 | UI 21, network 13 | host: `boot` |

Left out so far, by group: sound 98 ranges (26 KB), render 21, players 18,
AI 13, shell 11, D3D8 8, game 6. Sound is the only group whose pruning
matches its port. Collision's 66 entries are all answered and marked:
91 of its 103 functions (29.6 KB) leave the lift, with the two MOPP walks
(4.7 KB, under Havok); 12 functions (4.6 KB) stay as conservative roots
(six vtable words, two gap-scan entries inside replaced bodies and their
four edges).

### The target tree

Crate per store, as [sim-world-design.md](../sim-world/sim-world-design.md) "Stores"
sets it. `(new)` marks a crate or module that does not exist.

```text
crates/engine/
  sim-world/        World, Pool, schedule (StoreSet, Access, Tick), save, hash, rng
  sim-core/         exact maths, float rules, transcendentals
  sim-game/         clock, engine (the rules host), rounds, results, timers,
                    clusters, save_policy, spawns (new), events (new)
  sim-players/      store, system (before, after), input (new: TickInput apply),
                    control (new), aim (new), pickup (new),
                    seats/ (new): first_person, hud_state, shake, camera
  sim-objects/      core, walks, damage, lights, markers, functions,
                    kinds/ (new): unit, biped, vehicle, weapon, projectile,
                    equipment, item, scenery, device, creature, crate
  sim-anim/         codecs, sampling, graph, channels, pose
  sim-collision/    bsp, mopp, queries, clusters
  sim-havok/        heap (bytes), step, collide, solve, agents, shapes (new),
                    character (new), vehicle (new), activity
  sim-effects/      table, walk, parts, particles (new), decals, contrails (new)
  sim-sound/        instances, loops, starts, chooser, ambience, classes
  sim-script/       table, runtime, natives/ (new, one module per area), lists
  sim-ai/ (new)     store, update, actors, perception, targeting, behaviour/,
                    action/, squads, orders, clumps, firing_positions, path/,
                    command_scripts, dialogue, swarms
  sim-state/        read-only views for theater, stats, Live, the agent API
  scene-extract/    &World and tags to FrameScene (no guest offsets at the end)
  frame-scene/      the frame's typed snapshot
  native-render/    the stages
  engine/, sim-bridge/, render-bridge/     deleted when their last seam closes
crates/platform/    audio, input, assets, voice; xapi, dsound, bink-hle, wma
                    shrink to host services with no guest entry
crates/extensions/  game/ui_kit (screens from packages), game/rules (rules host),
                    lockstep
crates/live/        session, matchmaking, actor-net: the network stack's successor
```

`engine` holds 174,000 lines of register-level ports over guest memory. It
is the staging area: each port moves to its store's crate as a typed system
and its `engine` file is deleted ([sim-world-design.md](../sim-world/sim-world-design.md)
"What each slice deletes").

## Interfaces

One section per group: the lifted entry points (named research points, base
image), where each lands, the seams it closes and what is deleted without a
port.

### AI

| Part (owner map window) | Functions | KB | Lands in |
|---|---:|---:|---|
| behaviours | 434 | 110 | `sim_ai::behaviour` |
| action: aim, fire, move | 161 | 84 | `sim_ai::action::{aim, fire, movement}` |
| squads, orders, swarms (with `28e770`), flocks (with `292130`, `293b30`), the friendlies in the way (`1c8940`, `1c89b0`, `1c8d20`, `1c9290`) | 215 | 71 | `sim_ai::{squads, orders, swarms, flocks, friendly}` |
| targeting | 84 | 40 | `sim_ai::targeting` |
| path build and search | 79 | 31 | `sim_ai::path` |
| actors (with `1e3b60`) | 95 | 22 | `sim_ai::actors` |
| command scripts | 90 | 20 | `sim_ai::command_scripts` |
| dialogue | 44 | 19 | `sim_ai::dialogue` |
| perception, clumps, firing positions | 146 | 40 | `sim_ai::{perception, clumps, firing_positions}` |
| top and recorded animation | 78 | 20 | `sim_ai::update`, `sim_script::recorded` |

| | |
|---|---|
| Entry points | `AI_UPDATE` `0x1c83c0`; its six systems `0x1c81c0`, `0x201c80`, `0x268510`, `0x1e2f50`, `0x20fb30`, `0x293830`; teardown `0x1e3240`; the actor update `0x1e3b60`; `AI_SUBMIT_UNIT_CONTROL` `0x1e4390`; `AI_TARGET_SCORE` `0x265d30`; `AI_LINE_OF_SIGHT` `0x29dd50`; `AI_COMMAND_UPDATE` `0x259430`; `AI_SQUAD_PLACE` `0x201520`; `AI_DIALOGUE_ENQUEUE` `0x20d0c0`; the notices `0x1c95d0`, `0x1c9c80` |
| State owned | kind 8, `Ai`: one `Pool` per retail AI array (actors, squads, props, clumps, firing positions, the dialogue queues, the timers' pair tables) |
| Folds | the six systems are `engine/src/ai_update/`; they become row 3, `sim_ai::update`, and each callee subtree becomes a function of the module above ([AI function list](../sim-ai/notes/2026-11-28-ai-function-list.md): 326 functions reached only from the update) |
| Seams closed | the 28 helpers of `ai_update::GUEST_CALLS`; the AI's 3 callout lines; the 127 entries of the object code that AI calls become `sim_objects` calls |
| Ported (lane 2) | `targeting::actor_compute_prop_target_weight` (`AI_TARGET_SCORE`, an entry marked `replaces_guest`) with its callees; in `perception`: `26c180` (with its helper `26be90`), `25d020`, `25c230`, `25c3a0`, `25bcb0`, `25bcf0`, `25ae40`, `25d420`, `25b120`, `25b440`, `25a380`, `25b6b0`, `25b9f0`, `25c9d0`, `25cb60`; `actors::actor_force_combat_status`; `clumps::clumps_update`. Their callees `268700`, `268840`, `269870`, `26a210`, `26b290`, `263810`, `26c2d0`, `26d0e0` and `210850` run ports through `x::ai` on the `ai` World row (`engine::ai_update::maintenance`, the guest-memory body the row does not reach, still calls `26a210` and `26b290`); `26bfa0` runs its port, which calls `dfdb0`, `f1070`, `26d100` and `210420` as guest callouts; `1f4460`, and the object iterator (`baeb0`), type check (`badc0`) and perception block (`1e51a0`) calls inside `269870`, are `x::ai` guest callouts |
| Not ported | behaviour descriptors read as tag data instead of the table walk; debug and console AI commands; the editor-only path checks |

The update reaches a quarter of the group. The rest is reached from script
builtins (95 entries), placement and the object code, so the AI ports after
the scripts, as the design orders it.

### HaloScript

| | |
|---|---|
| Parts | core 62 functions, 11 KB (`0x208000` to `0x20aee0`); builtins 646 functions, 60 KB (`0x29ed00` to `0x2ae000`), 93 bytes each on average |
| Entry points | `SCRIPT_UPDATE` `0x209310`; `HS_THREAD_EXECUTE` `0x209850`; `HS_EVALUATE` `0x2099f0`; `HS_EVALUATE_ARGUMENTS` `0x209d50`; `HS_NEW_MAP` `0x2090a0`; `HS_GLOBAL_READ` `0x209bc0`; the checkpoint queue `0x2ada70`, `0x2adec0`; `CINEMATIC_START` `0x2a9740` |
| State owned | kind 9, `ScriptTable`: threads, frames, globals, host strings, object lists |
| Folds | the interpreter becomes `sim_script::runtime` (the Rust VM of [hs_vm.md](../../formats/hs/hs_vm.md), over `crates/formats/hs`); row 8 is `sim_script::run`; each builtin is one function in `sim_script::natives::{object, unit, ai, camera, cinematic, sound, game}` that calls a store's system |
| Seams closed | `HS_THREAD_EXECUTE`, which pins every store; the 106 object entries, 117 AI calls and 25 sound calls the builtins make become typed calls |
| Not ported | the console evaluators `0x2093d0`, `0x209490`; the unused, discarded and false evaluators; builtins that only print or draw debug text |
| Built | the scheduler and map initialisation are the Rust VM (thread slots, global cells, syntax nodes, frame stack and step bound are `hs::vm::VmLimits`, sized by the map at load and `RETAIL` for a retail map) and `sim_script::ScriptRuntime` is the game's interpreter (`engine::hs_runtime` keeps the guest hooks as adapters); the ported evaluators are `sim_script::natives` bodies over area host traits (`object`, `unit`, `ai`, `game`, `camera`, `cinematic`, `sound`, `player`, `volume`, `world`, `cs`; the list is in [hs_vm.md](../../formats/hs/hs_vm.md), "Builtins in Rust"), each marked `replaces_guest_at`. The guest-pool walks no store has a typed API for stay beside `GuestHost`. A retail builtin with no body is a named panic; only an evaluator a feature hooks or the Halo 1 campaign rebinds runs in the guest. The runtime still mirrors its state to the world's `hs` extension record |

A builtin is an argument unpack and one engine call. The native table is
written against the typed store APIs, so it is the first consumer that
fixes those APIs' shape.

### Physics glue and Havok

| | |
|---|---|
| Parts | glue 462 functions, 125 KB (world set-up `0x1c25a0`, object bodies `0x1ce000`, biped and character `0x1e5500`, `0x1f0000`, Halo shapes `0x1edd00`); the library 1,391 functions, 289 KB (`0x2d8000` to `0x320560`) |
| Entry points | `WORLD_PHYSICS` `0x1c3d30`; `HAVOK_CHECKPOINT_BRACKET` `0x1c2b10` (the step `0x311100` and collide phase `0x30fcb0` are Rust in it and in row 11); `HAVOK_SOLVER` `0x31c940`; `HAVOK_CONVEX_PROCESS` `0x2eeb40`; `HAVOK_BROADPHASE_BATCH` `0x2e0350`; the allocators `0x2d7020`, `0x22c300`; the activity pool `0x2268e0`. `VEHICLE_CONTACT_SOLVE` `0x2056e0` is Rust (`sim_objects::vehicle_physics::solve`, see "Objects, units, weapons, vehicles"); its contact forces `0x206090` is Rust too (`sim_objects::vehicle_physics::forces`, its typed entry `sim_bridge::sim_vehicle_forces`); the rigid body's transform virtual stays guest |
| State owned | kind 3: `Heap` (bytes at retail addresses, for good), `Pool<Component>`, `Pool<Activity>` |
| Folds | rows 11 and 14 are `sim_havok::step` and `sim_havok::activity`; the 17 `PHYSICS_PORTS` of `engine/src/sim_physics` move into `sim-havok`; the glue's shape and character callbacks become `sim_havok::{shapes, character, vehicle}` |
| Seams closed | the row's 3 port and 3 guest lines; the 93 glue entries the object code calls |
| Not ported | Havok's serialisation, statistics, debug display and the constraint and shape classes no map instantiates (**S**: a census of constructed vtables would name them) |

The library's 1,079 indirect sites are its cost: every agent, shape and
motion is a vtable. A port names each vtable's live classes and turns the
dispatch into an enum, as `sim-havok` does for the convex agents.

### Animation

| | |
|---|---|
| Parts | 233 functions, 112 KB: the manager and channels `0x1c6000`, object animation state `0x1cb000`, the graph `0x1da000`, sampling and codecs `0x279000` to `0x28d000` |
| Entry points | `ANIM_GRAPH_MATRICES` `0x1dd1c0`; `SIM_GRAPH_RESOLVE` `0x1dd9d0`; `SIM_ANIMATION_STREAM` `0x2798a0`; the codecs `0x28c470`, `0x28c530`, `0x28c790`, `0x28c960`, `0x28cb70`; `ANIM_ADDITIVE_NODES` `0x280ac0`; `ANIMATION_RESOURCE_GET` `0x1237e0` |
| State owned | typed manager and channel views over object and first-person memory. The World holds decoded graph name blocks, cache bindings, resident entry metadata and event payloads. Node matrices are derived |
| Runtime paths | units and first person use typed pose selection (`0x1cd510`, `0x1cd590`), event dispatch (`0x1c7450`), event consumers (`0xbf600`, `0x166cd1`, `0x166d50`, `0x166d62`), cache request/get (`0x1236f0`, `0x1237e0`) action/overlay search (`0x1db170`, `0x1dbc80`, `0x2963f0`, `0x1dd560`) and the transition install (`0x1cd070`, with `0x1c6470`, `0x1cb410`, `0x1c7300`, `0x1ccba0`; its guest callees `0x1cc3f0`, `0x1ccda0`, `0x1cccd0`, `0x1ce010`, `0x1ce180` stay declared). See [animation manager](../sim-anim/animation-manager.md) |
| Cache size | `0x123230` (the mode store's carve, `Limits::RETAIL`) is a manager body marked `replaces_guest`, beside the get `0x1237e0` and the blocking load `0x1234a0`; after `0x1233a0` (`ANIMATION_CACHE_MAP_START`) `fit_to_map` gives a map whose largest animation resource exceeds the mode store a store of that size at the map's arena depth. The page allocator `0x13d170`, `0x13d370`, `0x13d8b0` is Rust (`sim_bridge::sim_page_pool`, shared with the texture, geometry and decal caches; [page pool](../sim-effects/page-pool.md)). See [animation cache](../sim-anim/animation-cache.md) |
| Folds | `engine/src/sim_anim` (12,500 lines) and `sim-anim` merge as `sim_anim::{codecs, sampling, graph, channels, pose}` |
| Seams closed | the 72 entries the object code calls and the 34 the first person calls; the anim store's 2 port lines |
| Remaining calls | cache datum services, allocator, clock, I/O and wait services. Event consumers call object and seat queries, marker lookup, sound, effect and biped handlers |

### Objects, units, weapons, vehicles

| Part | Functions | KB | Lands in `sim_objects::` |
|---|---:|---:|---|
| units | 365 | 126 | `kinds::unit` (control, seats, state, aim, dialogue) |
| weapons, projectiles, equipment | 183 | 66 | `kinds::{weapon, projectile, equipment}` |
| scenery, items, devices, creatures, crates | 163 | 46 | `kinds::{scenery, item, device, creature, crate}` |
| vehicles | 65 | 46 | `kinds::vehicle` |
| object core | 220 | 45 | `core`, `walks` |
| bipeds | 102 | 43 | `kinds::biped` |
| damage | 82 | 28 | `damage` |
| models, nodes, markers | 41 | 21 | `markers` |
| lights | 39 | 14 | `lights` |

| | |
|---|---|
| Entry points | the walks `0xb6f10`, `0xb7060`, `0xb7150`; `OBJECT_TYPE_UPDATE` `0x108c60`; `UNIT_UPDATE` `0xc6b30`; `BIPED_UPDATE` `0xdd360`; `VEHICLE_UPDATE` `0xefde0`; `WEAPON_UPDATE` `0xfdfb0`; `WEAPON_FIRE` `0x104150`; `PROJECTILE_UPDATE` `0xf8de0`; `DEVICE_UPDATE` `0x106790`; `ITEM_UPDATE` `0x10b4d0`; `CREATURE_UPDATE` `0x118700`; `OBJECT_DAMAGE_UPDATE` `0xd5de0`; `LIGHTS_UPDATE` `0xc1400` |
| State owned | kind 2, `Objects` (`Pool<Object>`, `KindState` per type); kind 11, `Lights` |
| Folds | every object update function is a typed entry or a kernel one runs, over each kind's record; rows 10, 12, 13 and 16 are `sim_objects::object_walks::{pre_physics, post_physics, finalize}` and `lights::walk` |
| Seams closed | the objects store's 59 callout lines, 6 port lines and 5 guest lines, the largest of any store |
| Built (weapons, damage) | the weapon update `0xfdfb0`, the projectile update and step `0xf8de0`, `0xf8eb0` and the damage update `0xd5de0` are typed entries over guest callouts. Sixteen weapon leaves (`0x100f00`, `0x100fd0`, `0x101240`, `0x101280`, `0x1012c0`, `0x101300`, `0x101340`, `0x101380`, `0x1013e0`, `0x101440`, `0x101640`, `0x101b10`, `0x101e80`, `0x101ec0`, `0x101f50`, `0x1029d0`; `sim_objects::weapon::leaves`, `sim_bridge::sim_weapon_leaves`) and eight damage leaves (`0xd5260`, `0xd58a0`, `0xd5910`, `0xd5990`, `0xd59f0`, `0xd5a70`, `0xd5b60`, `0xd74b0`; `sim_objects::damage::leaves`, `sim_bridge::sim_damage_leaves`) are typed entries marked `replaces_guest`; the damage tree `0xd5910` to `0xd5a70` is one tree of Rust. The placement re-create pass `0xd5640` is a typed entry over guest callouts (`sim_objects::placement_respawn`, `sim_bridge::sim_placement_respawn`), its placed-object mask sized from the scenario's block counts ([scenario-editor.md](../../tools/scenario-edit/scenario-editor.md), "Object placement limits"). The game-state test `0x159d40` is a Rust leaf (`sim_weapon_leaves`), the barrel marks `0x100390`, `0x1003e0` and the magazine writers `0x102a80`, `0x102b90`, `0x102cc0` are typed entries over `sim_objects::weapon::writers` and `WeaponPart` (`sim_weapon_writers`), `0xd6800`, `0xd6c80`, `0xd7b80`, `0xd9640`, `0xd6a70`, `0xd6bc0`, `0xd6b60` and `0xe6460` are typed entries over `sim_objects::damage::{area, deplete, instance, report, shield, destroyed, cleanup}` (`sim_damage_appliers`), `0xd9b60`, `0xdc230`, `0xd9490`, `0xd82e0` and `0xdb210`, the callees of `0xd7b80`, over `damage::{scale, weight, report_build, apply, notice}` (`sim_damage_appliers::callees`, "Damage instance callees"), `0xd9f70`, `0xda110`, `0xdaaa0`, `0xdae60` and `0xd74e0` over `damage::{section, area_object}` (`sim_damage_appliers::sections`, "Section states"), `0xd72e0`, `0xd73c0`, `0xd6f90`, `0xd9e70`, `0xd9ff0`, `0xda860` and `0xd7ae0` over `damage::{area_test, state_tail, owner_chain}` (`sim_damage_appliers::section_callees`, "Area object tests" and "State change callees"), six of the projectile step's leaves (`0xfd410`, `0xfd460`, `0xfaa30`, `0x11d000`, `0xb9d20`, `0x17bbd0`; "Projectile leaves"), and the damage update runs `d5b60` as a function. The barrel fire's callees are typed too ("Weapon fire": `0x101f20`, `0x101fb0`, `0x101690`, `0x106400`, `0x106320`, `0x1039a0`, `0x103a60`, `0x1058b0`, `0x1055b0`, `0x15cca0`, `0xfa100`, `0x109e00`, `0xd1490`, `0xcafc0`, `0xc8290`; `sim_objects::weapon_fire`, `sim_bridge::sim_weapon_fire`). The weapon fire `0x104150` is a typed entry too ("The barrel fire `0x104150`"). Left: the rest of the projectile tree under `0xf8eb0` (`0xfaa60` ("Projectile hit"); `0xfc330` with `0xfcbc0` and `0xfcea0` ("Projectile detonation and hit"); `0xfc030`, `0xb9b90`, `0x1c4b00`, `0x17c0e0` and `0xf87f0` are typed entries, "Projectile tree"), the weapon update's own callouts (the magazine total `0x1008f0` and take `0x100b80` are typed entries, `sim_objects::weapon_fire::ammo`; `0x103a90`, `0x103b10`, `0x103b70`, `0x103bd0`, `0x105740`, `0x105800` and `0x105840` (`weapon_fire::states`), `0x102d60`, `0x102e10`, `0x102f10`, `0x103dd0`, `0x104030`, `0x103c40` and `0x1023d0` (`weapon_fire::triggers`), `0x102f70`, `0x106280`, `0x1061c0`, `0x105fa0` (`weapon_fire::owner`), `0x103ce0`, `0x103e60` and `0x103f60` (`weapon_fire::fire`), `0x105e80` (`ready`), `0x10d4e0` (`detach`), `0x102540` (`start`), `0x1027b0` (`inputs`), `0x102100` (`gate`), `0xfdd50` (`magazine`), `0x102fb0` (`step`) and `0xba7f0` (`overheat`) are typed entries, as are the effect end `0x177610` and restart `0x177260` (`sim_effect_bodies`), "Weapon update callees"; `0x102fb0` (the trigger step, `weapon_fire::step`) and `0xba7f0` (the overheat effect, `weapon_fire::overheat`) are typed entries too, and the heat's `0x322b0c` is `fp::ftol`; the update's guest callouts left are `0x1daea0`, `0x1cb710` and `0x1685a6` (other groups); the biped update's look gate `0x10f820` and timer block `0x1faf30` and the vehicle update's attach timer `0xf42f0` and early mover `0x205510` are typed kernels over the body (`sim_objects::biped::{look, state}`, `sim_objects::vehicle_leaves`), and leave the biped and vehicle guest-call lists; the unit's idle test `0xc85c0`, direction clamp `0xcba50`, seat iterator `0xd0620` and `0xd0690` and import fraction `0xd1210` are typed entries marked `replaces_guest` over `unit_update::{idle, clamp, SeatWalk}` and `ObjectRecord::unit_import_fraction` (`sim_bridge::sim_units::leaves`; the aim update `0xc7840` is the animation subsystem's hook, `engine::sim_anim::segments::unit_aim`; the unit's import `0xc6b90` and its helper `0xd1410` are typed entries, "Function imports"); the after-root `0x112dc0` and the pose `0x112070` are typed entries marked `replaces_guest` over `sim_objects::unit_slots` ("Unit pose and after-root slots"); `kinds::{weapon, projectile, equipment}` re-export the kernels that exist (`sim_objects::kinds`; equipment's only update is the item update `0x10b4d0`). Biped leaves with no guest call left: `0xe5930` (with `0xe5980`, `0xe5750`, `0xe5790`; `biped::state::timer_begin`), `0xe6900` with `0x1e77c0` and `0x1e6980` (`biped::request::request`), `0xde080` (`biped::look::basis`), `0xe4450` (`biped::walk::walk_move`); vehicle leaves `0xb9ef0` (`object_position::root_position`), `0x2053c0` (`vehicle_leaves::slide`), the steering follow `0xef070` (`vehicle_steer::steer`, over the x87 model's `fpatan`: `Fpu::patan`) and the attach follow `0xeec90` (`vehicle_follow::follow`, its CRT `pow` `0x372d48` the one callout, over `FollowHost::pow_st0`); the biped pose unwake `0xbfa40` (`biped::local_pose::local_pose`) with `0xb8bd0`, `0x141f60` and `0x142360` (`node_matrix_addr`, `matrix_to_quat`, `frame_to_element`; the root transform `0xbdc40`, the inverse `0x141590` and the composition `0x142a60` are `FrameHost` callouts answered by their Rust ports). the vehicle contact effects `0xf6060` and `0xf62f0` (`vehicle_effects::type3`, `type4`), the contact sound `0xf6670` (`vehicle_contact_sound::contact_sound`), the contact gather `0x205be0` (`vehicle_gather::gather`), the vehicle physics type `0xf2360` (`vehicle_physics::human_plane::human_plane`, as nine blocks over named values), the biped state 3 step `0xe0ef0` (`biped::state3_step::state3_step`) and the biped fall impact `0xe4d90` with its effect spawner `0x188180` (`biped::impact::fall_impact`, `impact_effects`), each a callout-style kernel over the retail frame run by its host. The object delete group, the delete `0xb8540`, the delete tree `0xb83b0` and the free tree `0xb8460`, are typed kernels over a `Callout` host (`sim_objects::object_delete::{delete, delete_tree, free_tree}`) and typed entries marked `replaces_guest` (`sim_bridge::sim_object_delete`). The trees run the delete and themselves as Rust at the `ESP` retail's call gives the callee; their guest calls, each at retail's `ESP`: the delete's eleven (`0xb9ce0`, `0xb9d20`, `0xbef30`, `0xb8b70`, `0x10a250`, `0xbf090`, `0x15b220`, `0x109400`, `0xbb950`, `0xa7a60`, `0x10ace0`), the delete tree's eight callbacks of the table at `0x468664` and its network keeps `0xcc590` and `0xb9a90`, and the free tree's `0xb9890`, `0xb7300`, `0xb87b0`, `0xd4a60`, `0xbee60`, `0x146bf0`, `0x1c37f0`, `0x278f00`, `0x108bf0` and `0xbc300`; differential `sim_object_delete::tests`. The vehicle physics type `0xf3010` is a typed kernel (`sim_objects::vehicle_physics::alien_scout`, transcribed from the disassembly over `xmm::Xmm` and `Fpu` in structured control flow, its frame and fields named; its callees `0x2b400` and `0xa75d0` are Rust leaves, `vehicle_physics::leaves`; differential `sim_vehicle::type_tests`). The vehicle physics type `0xf4800` is a typed kernel the same way (`sim_objects::vehicle_physics::alien_fighter`; its eleven other callees stay guest calls). The tread update `0xf1cd0`, the wheel update `0xf1f80` and the contact solver `0x2056e0` are typed kernels (`sim_objects::vehicle_physics::{human_tank, human_jeep, solve}`, over `Sse` and `Fpu` in retail's operand order, each frame retail's) and typed entries marked `replaces_guest` (`sim_bridge::sim_vehicle`: `tread_entry`, `wheel_entry`, `solve_entry`); every vehicle physics type calls the solver kernel directly at the `ESP` retail's call gives it, and the update calls `0xf1cd0` and `0xf1f80` directly, so no guest call to the three is left. Their guest callees: the engine `0xf1740` and `0xf1950`, the gear power `0xf14f0`, the fraction `0xf5e00`, `0xf1c80`, `0xf5ee0` and the CRT `fmod` `0x373b6a` (both types), the pre-step `0xf5bf0`, the steering matrix `0x141e10` and composition `0x142a60` (the wheels), the root velocity `0xba1d0`, the rigid body's transform virtual (`[vtable + 34h]`), the matrix product `0x142eb0`, the transpose `0x142b80` and the impulse `0xb77d0` (the solver), and in the contact forces `0x206090` (a typed entry too, its contact setup `0x207ab0` a Rust leaf; the solver calls its kernel directly) the root velocity `0xba1d0`, the noise `0x17c900`, the probe `0x182800`, the contact records `0x1821d0`, the motion type virtual (`[vtable + 18h]`), the push `0x1d1010`, the hold feed `0x2078f0`, release `0x2079f0`, lookup `0x227990`, run `0x2294a0` and end `0x22a4b0`; differential `sim_vehicle::solve_tests` and `sim_vehicle::forces_tests`, with the types' `physics_tests` and `type_tests` running the solver and forces kernels against the lifted body. Its first sixteen blocks (`0xf4800` to `0xf51ad`) are named values on `sse::Sse` and `Fpu`, as `f2360`; the rest, from `0xf51ad`, is still the register transcription. The biped facing update `0xe01d0` is a typed kernel (`sim_objects::biped::facing_update`, differential `sim_biped::facing_update_tests`; its callees stay guest calls). The biped movement input `0xdc5c0` is a typed kernel the same way (`sim_objects::biped::movement_input`: the gather, the `1e5bb0` prepare, then the jump table over the movement state, state 6's seat aim with its two sweeps in Rust; `post::crouch_at` and `post::landing_at` evaluate the forced crouch and airborne tests in Rust. A state outside 1 to 6 is a named gap. Differential in `sim_biped::movement_input_tests`). The biped movement step `0xe24f0` is a typed kernel too (`sim_objects::biped::movement_step`: the gate, the physics block, the step word, the part's aim, the state's finish and timer, the pose by the body's `+c0` bit 6 and the `+3a4` ramp in Rust; the held test `0xddfb0`, animation kind `0xdd300`, forced crouch `0xe0dc0` and airborne test `0xe4050` run directly in Rust. Differential in `sim_biped::movement_step_tests`). The biped seat update `0xe3380`, fall test `0xe3700`, state 3 turn `0xe3910`, post state `0x113e40` and root scale `0xe1670` are typed entries marked `replaces_guest` over `sim_objects::biped::{seat, turn, queries}` (`sim_bridge::sim_biped::callees`; differential `sim_biped::callees_tests`): the biped host runs the first four kernels in place of its callouts, and the unit (`0xe3700`), vehicle (`0x113e40`) and pose (`0xe1670`) ports' guest calls reach the entries. `0xe3380` runs the surface test `0xddf60` inline; their guest callees stay guest calls (`0xb9dd0`, `0x1697c0`, `0x30bf0`, `0x24590`, `0x1fb7e0`; `0xba1d0`, `0xdd8e0`, `0x109e00`, `0x155b60`, `0xd6660`, `0xd66d0`, `0xd7b80`, `0xa7670`, `0xb8540`; `0x10ee20`; `0x1ec640`). The biped animation start `0xe16b0`, its sub-state 1 periodic `0xe1a80` and tick `0xe0e00` (`sim_objects::biped::state1`), the crouch gate `0xdfa60`, movement vectors `0xe59e0`, crouch walk `0xe0c70` and state record `0xe2e90` (`sim_objects::biped::movement_callees`) are typed entries marked `replaces_guest` in the same module (differentials `sim_biped::state1_tests` and `sim_biped::movement_callees_tests`): the state 3 step runs the first three kernels and the movement input and step the other four at retail's `ESP` for each call, and each kernel takes and leaves the caller's SSE registers; their guest callees stay guest calls (`0xb9dd0`, `0xb8840`, `0x1c3770`, `0xe1b60`, `0x1d1540`, `0x1d1230`, `0x1ec5f0`, `0x1d35d0`, `0x17ca10`, `0xba160`, `0x1cdcd0`, `0x1d5120`, `0x1cb920`). The light link `0xc2d00` is a typed kernel over a `Callout` host (`sim_objects::light_link`, its ten callees one guest call each, in retail's order; unit tests over a scripted guest), run by the script builtin `object_hide`'s unhide (`hs_runtime::light_link`); the sim tick still calls the lifted `0xc2d00`. The post-update shell `0xbc5e0`, `0xbef30`, `0xbe1d0` and the node matrices `0xbd090` are typed entries marked `replaces_guest` over `sim_objects::post_pose` ("Post-update shell and node matrices"). Left in the objects track: the light link's callees `0xc0840`, `0xb8c40`, `0xba300`, `0xc28b0`, `0x16640f`, `0x142570`. |
| Built (devices, machines, creatures) | the device group set `0x1071e0` (`sim_objects::device_use::group_set`, `sim_bridge::sim_device_use`), the overlay selects `0x1086e0` and `0x1087c0` (`device_slots::overlay_select`, `sim_device_slots`) and the creature leaves `0x119380`, `0x1197b0`, `0x119bc0`, `0x119500`, `0x1195c0` with `0x119650`, and `0x11a140` (`sim_objects::creature::{leaves, unparented}`, `sim_creature`) are typed entries marked `replaces_guest`; the machine and creature updates, the control use, the network apply and the device placement call the kernels directly. A host built with `sim_device_use::Leaves::Guest` makes them guest calls again, for the differentials whose lifted update still calls them (`sim_machine::tests`, `unit_differential` `creature`). Left: `0x107430` (held by the lifted `0x107370`, called by `0xcfc90`), the frame init `0x118f90` (held by the lifted `0x118510`, `0x28f600`, `0x294380`) and the orient `0x11d180` (held by the lifted `0x1fa810`, `0x1f3e40`, `0x1f8510`); the kernels' callees (`0xbaeb0`, `0xb58c0`, `0xb7360`, `0x1cb4c0`, `0x1dbc80`, `0x1c6470`, `0x1cb710`, `0x2116c0`, `0x1cd070`, `0xba350`, `0x1ccba0`, `0x1faf80`, `0x118e80`, `0x11f0d0`, `0x11ce20`, `0x109290`, `0xbba20`, `0xd66d0`, `0xd7b80`) stay guest calls |
| Built (transforms, bounds) | the transform setters and getters `0xb7430`, `0xb7740`, `0xb9dd0`, `0xb9fc0`, `0xba1d0` and the bounds update `0xbdef0` are typed entries marked `replaces_guest` (`sim_bridge::sim_transforms`) over `sim_objects::transforms` and `sim_objects::bounds::update`, which read and write the guest bodies in place; one differential per entry against the lifted one (`sim_transforms/tests.rs`). The getters `0xb9dd0` and `0xb9fc0` call nothing; `0xba1d0` calls the rigid body velocities `0x1d09d0`, `0x1d0ad0`; `0xb7740` the replication mark `0xb58c0`; `0xb7430` the partition `0xb87b0`, `0xb8600`, `0xb58c0`, the physics shape notify `0x1c4a80` and the pose refresh `0xbd020`; `0xbdef0` the crate sphere `0x1d44f0` and the partition. The creature host and the sound follow and listener updates call the kernels directly |
| Built (items) | the item update `0x10b4d0`, its follow `0x10b850` (`ITEM_FOLLOW`), spin `0x10d5f0` (`ITEM_SPIN`), attached move `0x10d710` (`ITEM_ATTACHED_MOVE`) and contact `0x10c880` (`ITEM_CONTACT`) are typed entries (`sim_objects::item::{update, follow, spin, attached, contact}`, `sim_bridge::sim_item`); the update calls the follow, the spin and the attached move directly at retail's `ESP`, the follow calls the contact, the attached move and the spin the same way, and the impulse `0x10cf80` is Rust (`sim_hit_readers::impulse`). The item window's callees Rust still reaches as guest calls: `0x10b360` (follow; held by `0xce6b0`), `0x10c850` (impulse; held by `0x10b010`), `0x10d4e0` (impulse, weapon; held by `0xda110`, `0xfdd50`), `0x10b010` (scripts, agent; held by `0x277680`), `0x10cf50` (weapon functions; held by `0xb8ca0`, `0xc3e90`, `0xff5f0`); the follow's other callees are outside the window ([object-update.md](../sim-objects/object-update.md#the-item-follow)) |
| Not ported | the per-type descriptor table (a `match` on `KindState`); the type callbacks for render and debug; the object's network hooks (`SIM_ENROLL_OBJECT` `0xa7870` and its kin go with the network stack) |

This group is the hub: 447 of its functions are called from other groups'
lifted code. Its typed API is what the players, script, AI and physics ports
call, so no other sim group finishes before it.

### Collision

| | |
|---|---|
| Parts | 94 functions, 27 KB |
| Entry points | `SIM_COLLISION_QUERY` `0x1697c0`; `COLLISION_BSP_SEGMENT` `0x1de6d0`; `COLLISION_VECTOR_TEST` `0x1de630`; `COLLISION_GEOMETRY_TEST` `0x11e5e0`; `COLLISION_POINT_TO_LEAF` `0x14a280`; `BSP_SWITCH` `0x11c1b0`; the MOPP walks `0x2ff8b0`, `0x3009e0` |
| State owned | none: BSPs and MOPPs are static; cluster marks are derived |
| Folds | `engine/src/sim_collision` into `sim_collision::{bsp, mopp, queries, clusters}` |
| Seams closed | the 66 entries held by objects, AI, players and effects |
| Not ported | nothing; it is small and every sim group calls it |
| Readers of a hit's surface | the item impulse `0x10cf80` and the pathfinding sector of a hit `0x1fa3a0`, `replaces_guest` bodies in `sim_bridge::sim_hit_readers` with differentials against their lifted ones; the sector callers `0x26d100`, `0xdfdb0`, `0xf1070` stay lifted, with a hook at the site that takes a wide hit; the rest record copy is in the Rust item follow `0x10b850`, which makes the `ITEM_REST_WRITE` hook's call itself (the hook stays installed) ([wide-geometry.md](../wide-geometry.md#the-readers-of-a-hits-surface)) |
| Face records `0x245850` | on a wide BSP they are written in Rust by the volume search's and the volume query's wide arms (`queries/volume_query/records.rs`, [wide-geometry.md](../wide-geometry.md#ids-at-the-guest-boundary)); on a guest BSP they stay lifted |

### Effects, particles, decals, functions

| | |
|---|---|
| Parts | 222 functions, 74 KB: effects `0x173000`, decals `0x17d220`, particles `0x246000`, the function evaluator `0x13b390` |
| Entry points | `EFFECT_UPDATE` `0x1792b0`; `EFFECT_PART_CREATE` `0x17a8a0`; `EFFECT_STEP_EMITTERS` `0x179020`; `DECAL_CREATE` `0x17e670`; `PARTICLE_SYSTEM_UPDATE` `0x247140`; `PARTICLE_EMIT` `0x23ed30`; `PARTICLE_EVALUATE` `0x224550`; `FUNCTION_EVALUATE` `0x13b390` |
| State owned | kind 7, `Effects`; kind 18, `Particles` (the particle, emitter, system and location pools, `sim_effects::particle::table`); decals are render-private (drawn on the GPU from effect events). The arrays are made by typed entries at `sim_bridge::sim_pool_setup::LIMITS` (`0x175b50`, `0x173de0`, and the lights' `0xbffa0`; [Pool setup](../sim-effects/effects-parts.md#pool-setup)) |
| Folds | row 15 is `sim_effects::walk`; the 3 callouts left of `engine::effects_seam` (the restart `177260` is `sim_effects::bodies::restart`, the stop `177310` and release `1771a0` are `sim_effects::lifecycle` and the clear `177460` with its particle system teardown is `sim_effects::systems`; the alive test's object leaves and colour, the end, the unlink and the event clock leaves are typed; left are `bab40`, `3ddd0` and the update `1792b0` with its `179020`, `179fb0`, `17a380` tree) become `sim_effects::{parts, damage, sound}`; the evaluator is `sim_objects::functions`; the particle update `247140` is `sim_effects::particle::update`, the data half of birth `247950` is `sim_effects::particle::birth`, the shape stage `249170` with the property sampler `246cd0` is `sim_effects::particle::shape`, the property evaluator `173ba0` with its input function `248df0` is `sim_effects::particle::inputs`, the emitter step `247470` with the birth tail of `247950` and its placement leaves are `sim_effects::particle::{emitter, place}` and the 30 Hz stepper Theater plays with is `sim_effects::particle::stepper` |
| Seams closed | the effects store's 11 callout lines; the 34 RNG lines it shares |
| Not ported | the place record `178bc0` and the system colour `175a80` of the location walk (the walk `178c80` with the filter `17ae50`, the node copy `175180` and the owner pairs `178af0`, `178b30`, `178b80` are `sim_effects::particle::{walk, owner}`; the system clock `175270`, the location `248620` and `248d90`, the emission fade `248970`, the emitter step `247470`, the tail of `247950` and inputs 12 and 13 are `sim_effects::particle::{clock, emitter, place, inputs}`); decal vertex building ([native-particles.md](../native-render/objects/native-particles.md)); contrail and lightning queueing |

### Players, input, camera, first person

| Part | Functions | KB | Lands in |
|---|---:|---:|---|
| players | 207 | 66 | `sim_players::{store, system, control, pickup}` |
| camera, director, observer | 97 | 36 | `sim_players::seats::camera` |
| input, controls, rumble | 159 | 25 | `crates/platform/input`, `TickInput` |
| first person | 39 | 12 | `sim_players::seats::first_person` |

| | |
|---|---|
| Entry points | the row entries `0x14d3a0`, `0x14d8b0`; `PLAYER_SPAWN` `0x14f2e0`; `PLAYER_CONTROL_UPDATE` `0x185be0`; `PLAYER_ACTION_BUILD` `0x186ab0`; `PLAYER_PICKUP_SCAN` `0x1508e0`; `AIM_TARGET_UPDATE` `0x1a4900`; `CAMERA_DIRECTOR` `0x1554b0`; `CAMERA_OBSERVER` `0x16f280`; the first-person tick `0x165dc1`; `FIRST_PERSON_POSE_UPDATE` `0x16760c` |
| State owned | kind 5, `Players`; `Seats` outside the World (first person, HUD state, shake, camera) |
| Folds | rows 1, 2, 18 and 26 to 29; player-row callouts become functions of `sim_players`; the record apply `0x683a0` is `sim_players::apply_input` |
| Built | the record's apply is `sim_players::apply_input` over `TickInput` (`sim_players::apply`: the slot controls `0xbadc0` with `0xc6de0` as `unit_control`, then the player-set change, the events and the save table; its guest callees `84f30` to `854c0` and the save table `0x46e320`, `0x46e330` are `engine::envelope` callouts); the record's build `0x682e0` with the gather `0x69260` and the close `0x684e0` are `engine::envelope`; the gather's run gate `0x68250` (`envelope::run_gate`), its player-set change `0x68350` with `0x84270` and `0x84c90` (`engine::record_callees::gather_change`) and the pre-save entries `0x68090` and `0x16eff0` with `0x11bed0` and `0x14a280` (`record_callees::{pre_save_net, pre_save_leaves}`) are Rust, and the gather's other three callees are guest calls. The close's peer walk `0x69470` (`engine::record_close::PeerWalk`), the entries' forwarding `0x69a00` and the controls' forwarding `0x69b50`, with the packers `0x823d0` and `0x824d0`, their tail `0x82d20` (with `0x82b70`, `0x82c10`, `0x82ac0`, `0xc7100`, `0xa5930`, `0xa5980`) and the moving test `0x1a1d55`, are Rust (`engine::record_close`); the close's one guest call is the update's send `0x860b0`, once for each peer of kind 2. The film and co-op hooks read and write the update as a `TickInput` (`theater/actions.rs`, `coop_look.rs`, `coop_jip.rs`; the film body is `ApplyInput::encode`). The user leaves `0x14de70` and `0x14ddc0` are `sim_players::seats::users`. Rows 1, 2 and 18 run over the World. Their typed leaves include timers and camouflage, input history, damage replies, trigger volumes, fade, release of uncontrolled units and respawn restrictions. Rows 26 to 29 are World rows too. Row 26 reads local-player inputs from the typed player store and updates its blend track, blend capture, blend flags and event mask in Rust. Its block store is typed and live (`sim_players::seats::first_person::block`: the `0x20cc`-byte record of `[0x4e9bc8]`, two `0x1010`-byte slots, the bind and slot-reset data steps): the row's phase reads and writes the players store's block (`PlayersState::block`, `set_block`) through an overlay (`players_phases::store`) and flushes it to guest memory around each declared callout. The crossfade timer restart `0x1d9240` and read `0x1d9430` are `PoseBlend::restart` and `PoseBlend::time`, and the CRT `fmod` is `sim_players::seats::crt::fmod` (an x87 `fprem` loop); the finish calls no guest `fmod`. The animation graph's clip resolution is `engine::graph_clips` (`0x1daea0`, `0x1dafc0`, `0x1dd5d0`, `0x1dd630`, `0x1cb3b0`; the preload `0x1dd9d0` is a guest call), and the event dispatcher `0x1c7450` is `animation_manager::dispatch_events`, with the first-person slot callback `0x166cd1` as `slot::event_callback`. The slot events are Rust (`engine::players_phases::events`): the channel event `0x166992`, the tag event-list interpreter `0x16e5e0` (mode 0; the observer's mode-2 preload stays in `sim_seats::resources`) and the state event `0x1776e0`. Their guest callees are declared on the row (`row::CALLEES`): the sound stop `0x126360`, the state entry start `0x178360`, the link delete `0x16ba40` and nine tag predictions. The pose `0x16760c` is `players_phases::pose::run` (its control flow, palette fill and overlays, axis products, reload frame, node count `0x1cbd30`, manager test `0xb6780`, matrix `0x1416c0` and timer restart). None of these is `replaces_guest`: register-level `sim_physics`, `sim_anim` and `sim_seats` ports still call them as guest functions. The camera command validator `0x172520` is `sim_players::seats::command::validate`. The action builder `0x186ab0` is a live seat (`BUILDER`, `INTERACTION`) with the zoom tests `0xc85c0` and `0xc8960` and the dialog test `0x148fff` in Rust (`sim_players::seats::{zoom,dialog}`). The frame director `0x1554b0` and observer `0x16f280` run through `sim_players::seats::camera`.; the player-set change `0x14c630` with `0x14c880`, `0x14f190` and `0x14f270` is `sim_players::membership` over the players store (its callees `1872d0` and `1682bf` are `membership::Seams` guest calls, `engine::envelope::Seams::set_change` running it over the players store moved out of the world and back in around each; the player removal `152df0` with the unit detach `14cad0` and the engine's notice `157de0` is `sim_players::leaving`, whose callees below it are Rust where they can be: the delete mark `b7360` and detach fields over the objects store, the rescan `152340` over the players, the entity update `b58c0` (`game_seam::leaves::entity_queue`), the user view release `13ac42` and the peer update `69580` (`game_seam::leaves`), Juggernaut's slot `+0x1c` `0x1921f0` with `0x192b20` (`leaving::juggernaut_leave`; every other engine's slot is `ret 4` at `0x72c70`, a no-op), the target walk `baeb0` (`leaving::clear_targets` over the objects), the engine hook `158140` with `196780` and `161e60` (`game_seam::leaves::engine_hook`) and the quit event's show `19eb30` with `19de80` and `19df10` (`game_seam::event_walk`: the announcements the event makes, over the Rust-owned players; the CPU-state seat `sim_seats::event::show` takes its announcements from the same walk over the guest's datum array); the unit release `cbf60` with the weapon release `10ccc0` (and the record write `15e300`) and the seat walk `cc810` is `leaving::release_unit` over the objects store, the tag definitions and the engine's globals (`player_leave_differential::unit_release_matches_lifted`); still named gaps in `engine::envelope`'s `leaving::Seams`: the release's seat-claim notice `1bbdf0`, the quit announcement's HUD text and announcer `19e890` (the walk decides which players it draws for), the flush `196470` and any engine slot other than those two |
| Open | the player rows declare 18 guest callouts, including two storeless transport calls. Row 1's spawn gate `0x15dd40` is typed Rust (`engine::players_seam::spawn`, with its `158a50`, `15db30`, `15b2f0` and the entity mark); only its death event post reaches the guest, through the event show `19eb30`, which row 1 declares too. The display test `163b60` and the local mark `162d00` reach the network session's peer table (`5f6f0`, `5ade0`, `5fd10`); the holds `cc460` reach the collision test `168f40` and the object virtuals. Row 26 declares 27: the sound start `0x189060`, the sound stop, the state entry start, the link delete, nine tag predictions (these and the resource request `0x1236f0` write the resource cache's lists and a resource's flag byte, memory no store holds, so they name the players only and not the seats: `row::cache_callee`, `row::keeps_live_block` for their scatter), the transition install `0x1cd070`, the graph clip lookup, the clip preload, the slot event `0x16674e` and the pose's nine evaluators and matrix builders and reload frame. The camera frame services declare seven director and six observer targets. Control `0x185be0`, the builder (four callouts, including `0xcdeb0` and `0x187510`) and aim `0x1a4900`, `0x1a4c00`, `0x1a5370` use typed kernels behind register-level adapters. The shot aim computes the object position `0xb9dd0` itself (`sim_seats::aim::object_position`, over `sim_players::seats::aim::attach_point`) and declares 17 callouts across its seats. |
| Not ported | the gather's three remaining callees (`6ac30`, `83610`, `69110`) and the close's send `860b0` (the update's send to a peer of kind 2, with the network send stack `75e80`, `7b140` and `95580` below it), the apply's five callees (`84f30` to `854c0`) and the save table's remaining three (`1c3540`, `1e6af0`, the callback `1c3590`); rows 26 to 29's guest callees (the observer and cameras, player control, aim assist and the HUD's four: `1a22b4`, `1391ed`, `24d8d3`, `24cdd8`); the retail update record on the lockstep and actor-net paths (`TickInput` replaces it there; distributed multiplayer keeps it in guest code); profile and controller sign-in; XPP |

### Game engine and modes

| | |
|---|---|
| Parts | the engine and results 289 functions, 80 KB (`0x157450`, `0x195000`); the modes 175 functions, 42 KB (windows around the anchors below) |
| Entry points | `ENGINE_UPDATE` `0x15c150`; `ROUND_END` `0x15b980`; `SCORE_ADD` `0x15b7c0`; `PLAYER_KILLED` `0x15ce70`; `NETGAME_ITEM_SPAWN` `0x15aad0`; `GAME_MEDAL` `0x1970a0`; `GAME_EVENT_POST` `0x19eb90`; the mode ticks `0x240d70`, `0x2bcbb0`, `0x2bd680`, `0x2c0230`, `0x192530`; the trait queries `0x24dda0` and one per mode |
| State owned | kind 12, `Game`: clock, engine globals, rounds, results, timers; kind 10, `ext`: the rules VM's records |
| In Rust | the globals' allocation and the netgame equipment state routines (`0x157450`, `0x15ace0`, `0x15ad30`, `0x15adb0`, `0x15b220`; [netgame-equipment.md](../engine/netgame-equipment.md)) |
| Folds | the game's rules are the rules host's (`crates/extensions/game-rules/src/rules` over `crates/formats/rules`; the seven retail modes are its `content/core/rules` scripts, each with a scoring trace in `crates/formats/rules/tests/oracle`), and row 6 stops by name on any retail engine index. Row 6 still calls the engine's shared steps `0x15c150` (items `0x15ae70`, announcer `0x23f000`, trait step `0x15b270`, speeds `0x15c000`, fade): none is a rule, and each is the port of a later slice; item spawns, events and medals are `sim_game::{spawns, events}`; rows 7, 17 and 19 to 23 are built `World` rows |
| Seams closed | the game store's 21 callout lines: the engine's update and virtuals, the round's seven leaves |
| Not ported | every retail mode and the engine's rule slots: the modes are `.rules` scripts ([rules-engine-ports.md](../../formats/rules/rules-engine-ports.md)); the shared steps above and the engine's replicated-entity slots (`+0x00`, `+0x9c`, the trait queries) |

### Network and session

| | |
|---|---|
| Parts | 1,726 functions, 357 KB (`0x52000` to `0xb5270`): session and transport, matchmaking, the simulation's replication |
| Entry points | the update record `0x682e0`, `SIM_UPDATE_APPLY` `0x683a0`, `0x684e0`; `SIM_CATCH_UP` `0x698e0`; `NETWORK_PRE_UPDATE` `0x8df50`; `NETWORK_POST_UPDATE` `0x8dfc0`; `SESSION_GAME_START` `0x6ec80`; `MATCHMAKING_UPDATE` `0x706f0`; `SIM_ENTITY_CREATION_REQUEST` `0x8a460`; `SIM_OBJECT_CREATE_REPLICATED` `0xa5a60`; `GAME_EVENT_SEND` `0xa7c50`; the variant codec `0x7cc50`, `0x7d520` |
| State owned | none in the World: `TickInput` is one tick's input; a session is Live's. Distributed multiplayer replication moves to `sim-net`, which reads the stores and owns its views |
| Folds | nothing folds function for function. Campaign co-op replaces the synchronous transport with lockstep (`crates/extensions/lockstep`); actor-net adds a stream beside retail's (`crates/live/actor-net`); sessions, parties and matchmaking are `crates/live`; the variant codec is `crates/formats/variants` |
| Seams closed | the envelope's three callees; the four `SIM_UPDATE_APPLY` hooks; the entries the object and player code call to mark entities dirty |
| Ported | as pure kernels in `sim-net`, proved in `sim_bridge::net_diff`: the network defaults `0x678d0` (and `0x66db0`, `0x67090`, `0x67200`), relevance `0xaa4d0`, priority `0xabac0`, packet rate `0x78090` and `0x78150`, the entities fill `0x98150`, the control client (gather `0x8b890`, write `0x8b9e0`, read `0x8bbd0`, the records `0xaaef0`, `0xab2f0`, `0xab7f0`, `0xab960`) and the unit parent-id gate `0x99640`; and as the layer over the stores (`sim-net::replicate`, `sim_bridge::net_world`), whose captures read the unit, item, weapon and projectile own fields from the objects store as `0x9d450`, `0xa02e0`, `0xa1f70` and `0xa0be0` do, and whose groups are created by tag 3 and deleted by tag 4. No entry is replaced yet |
| Not ported | the rest, with XOnline and XNet under it (255 KB more). The lifted distributed server serves multiplayer over the tunnel; the gaps are named in [netcode-options.md](../../live/netcode-options.md#not-built-by-name) |

The menus hold it: 221 network entries are called from UI code, the lobby
and browser screens. The session entries go when those screens read Live's
session; the replication entries go when `sim-net` carries every mode.

### UI, menus, HUD drawing

| | |
|---|---|
| Parts | 2,575 functions, 345 KB; 671 indirect sites (screen and widget classes). 524 of the functions are code at unaligned addresses inside other windows, counted here (**S**) |
| Entry points | `UI_UPDATE` `0x1479c3`; `UI_RENDER_LAYERS` `0x147af1`; `SCREEN_PUSH` `0x147f6d`; `OPEN_SCREEN` `0x149f1e`; `HUD_WALK` `0x13a532`; the HUD tick `0x1917b2` and draw `0x1917eb`; `PREGAME_LOBBY_INPUT` `0x250b1e`; `SETTING_SET` `0x2373be`; `TEXT_SET` `0x253b1a`; `PROFILE_SIGN_IN` `0x18fb34` |
| State owned | none in the World; HUD state is `Seats`; screens are the UI runtime's |
| Folds | screens, lists and rows are data in content packages (`content/ui`, [adding-ui.md](../../extensions/game/adding-ui.md)); `ui_kit` runs them; widgets draw as overlay ops ([ui-primitives.md](../ui-prim/ui-primitives.md)); the HUD is `hud-kit-core` |
| Seams closed | 172 named points, the most of any group, most of them mid-function row and text sites |
| Not ported | every screen class. A screen's behaviour is a hook on a data point, not a port of its class |

### Render front-end

| | |
|---|---|
| Parts | 756 functions, 293 KB (`0x12000` to `0x52000`, visibility `0x12e900`, the frame `0x223240`) |
| Entry points | `RENDER_FRAME_LOOP` `0x12b6f0`; `RENDER_FRAME` `0x223240`; `RENDER_GAME_VIEWS` `0x2234e0`; `RENDER_GAME_VIEW` `0x2b790`; `RENDER_SCENE_PASSES` `0x2bcd0`; `VISIBILITY_WALK` `0x20bb0`; `RENDER_LIGHT_PASSES` `0x31170`; `LAYER_DRAW` `0x44550`; `WORLD_GEOMETRY_BUILD` `0x4cbf0`; `STRING_DRAW` `0x1f070`; `SCREEN_QUAD` `0x363a0` |
| State owned | none in the World: a frame is a `FrameScene` built from `&World` and tags |
| Folds | nothing ports. `scene-extract` builds the scene, `native-render`'s stages draw it ([native-renderer.md](../native-render/native-renderer.md)); visibility is the scene's own walk |
| Seams closed | 148 named points and the frame step's declared guest calls |
| Not ported | all of it, with D3D8 (76 KB) and the texture and geometry caches |

The frame's own entries are replaced in every profile. The GPU stages'
draws were replaced only in the window: a host installs none of those hooks,
and one image serves every profile, so about 40 of them stayed lifted until
`render_bridge::render_unreached` declared them for the profiles with no
native stage. What still holds the range is mostly not render: the range
also holds shared helpers that the sim, AI and the network call (the group's
"Held lifted mostly by" counts are those callers). The holders that are
render are listed, with the measurement and how to repeat it, in
[the holders note](../notes/2026-11-29-render-front-end-holders.md); the
retirement order is in [retire-d3d.md](../../graphics/retire-d3d.md).

### Sound

| | |
|---|---|
| Parts | 278 functions, 70 KB still lifted; 98 ranges, 26 KB left out |
| Entry points | `SOUND_UPDATE` `0x125b40`; `SOUND_CHANNEL_UPDATE` `0x128ca0`; `SOUND_LISTENERS_UPDATE` `0x127400`; `SOUND_START_ON_OBJECT` `0x189060`; `SOUND_LOOP_UPDATE` `0x21a250`; `SOUND_SUBMIX_UPDATE` `0x220e00`; `SOUND_LOAD_PUMP` `0x125d60`; streaming `0x2ae000` |
| State owned | kind 6, `Sounds` |
| Folds | rows 5 and 30 are `sim_sound`; the remainder is the sound cache, streaming and the channel driver, which become `crates/platform/audio` calls |
| Seams closed | the sound table's declared cache and driver calls |
| Not ported | the sound cache, DirectSound (54 KB) and the WMA decoder (101 KB): `crates/platform/wma` decodes |

### Cache, tags, IO, pools and the shell

| | |
|---|---|
| Parts | cache and pools 280 functions, 50 KB; shell 153 functions, 21 KB |
| Entry points | `CACHE_TAGS_LOAD` `0x1228f0`; `TAG_LOOKUP` `0x122c10`; `CACHE_BSP_FIXUP` `0x122b40`; `GAME_STATE_SAVE` `0x123e20`; `TEXTURE_CACHE_CREATE` `0x12c0d0`; `PREDICT_RESOURCES` `0x16e5e0`; `CACHE_COPY_STEP` `0x2141f0`; `LOCALE_FIND` `0x1a02d0`; the datum primitives `0x16b570`; `GAME_UPDATE_FRAME` `0x137ed0`; `OPTIONS_NEW` `0x138110`; `GAME_END` `0x1389c0` |
| State owned | tags are static, outside the World; pools are `sim_world::Pool`; a save is `World::save` |
| Folds | map and tag loading is `crates/formats/map` with the asset store ([asset-store.md](../../tools/workspace/asset-store.md)); the frame loop, map transitions and each system's start and stop are `crates/apps/boot` with a lifecycle column in `SYSTEMS` (**Design**) |
| Seams closed | the tag lookups every port makes through guest memory; the game state arena |
| Not ported | the texture and geometry caches, resource prediction, the copy to the utility drive, async IO, the game state arena and its checkpoints |

### Maths, CRT and the XDK

| Part | Functions | KB | Fate |
|---|---:|---:|---|
| maths and strings (`0x141350`, `0x11e900`, `0xa0000`) | 297 | 64 | `sim-core`'s exact lanes where a port needs retail's operation order; the validity predicates are deleted |
| XAPI, XHV voice and unidentified XDK (`0x330000` to `0x372000`) | 1,028 | 264 | deleted; voice is `crates/platform/voice` |
| CRT (`0x320560` to `0x330000`, `0x372000` on) | 728 | 71 | Rust `std`; the transcendentals are `sim-core`'s ([x87-transcendentals.md](../../recompiler/x87/x87-transcendentals.md)) |
| XAPI and CRT start-up (`0x2d0000` to `0x2d8000`) | 242 | 31 | `boot` |
| thunks (`0x374000` on), 21 bytes each | 1,124 | 23 | fall with their callers |
| library sections: XOnline, WMA, Bink, XNet, D3D8, DirectSound, XPP | 2,658 | 603 | deleted; the host answers their public entries today |

## The order

```mermaid
flowchart TD
  L0[L0 library section cuts] --> END
  C[C callee ports under the World rows] --> K[K object kinds]
  K --> W[W1 walks]
  W --> H[H physics glue and Havok]
  K --> SC[SC scripts: VM and natives]
  G[G rules VM owns row 6] --> SC
  SC --> AI[A AI]
  C --> P3[P3 TickInput]
  P3 --> S1[S1 seats]
  P3 --> NET[N network stack deleted]
  UI[U screens from packages] --> NET
  UI --> R[R render front-end deleted]
  K --> R
  SC --> R
  NET --> XO[XOnline, XNet cut]
  R --> D3D[D3D8 cut]
  SND[SND sound cache to platform audio] --> DS[DirectSound, WMA cut]
  UI --> BK[Bink cut]
  H --> Z[Z arena holds no sim state]
  AI --> Z
  S1 --> Z
  Z --> END[shell, cache, CRT to the host: no lifter]
```

Sizes are the lifted KB a slice retires. Lanes are a guess at 25 KB of guest
code per lane of up to 2,000 lines (**S**), less where ports exist.

| Slice | Does | Retires | Lanes | Needs | Frees for deletion |
|---|---|---:|---:|---|---|
| **L0** library cuts | a whole XBE section is a replaced owner once each of its entries called from kept code is answered or declared; its own vtables stop being roots | up to 603 KB | 2 | built: `prune::keep_libraries` ([lift-pruning.md](../../recompiler/emit/lift-pruning.md), "Library cuts"); the 347 inbound entries are audited by the library prune report | no subsystem; 15% of the build |
| **C** callees under `World` rows | the players' 31, the game's leaves, the effects' 17 and the lights' 13 callees ported leaf first | about 60 KB (**S**) | 6 | built rows | the players, effects and lights stores at zero seams |
| **K** object kinds (K2 to K7) | typed kinds replace the register-level bodies | 434 KB | 12 | O2 | the object API every other port calls |
| **W1**, **H** | the walks; the glue; Havok's remaining classes | 414 KB | 14 | K | physics and objects lifted code |
| **G** | the rules VM is row 6; modes are scripts | 122 KB | 3 | G3 | the retail engine and modes |
| **P3**, **S1** | `TickInput`, seats | 139 KB | 6 | C | players; the update record |
| **SC** | the VM and 646 natives | 72 KB | 5 | K, G | the script core; AI's largest caller |
| **A** | AI, a subtree per lane | 456 KB | 18 | SC | the last sim group |
| **U** | lobby, browser, settings and pause screens from packages; HUD from the kit | 345 KB | 10 | none | the network stack, Bink, the render front-end's largest caller |
| **N** | delete the network stack | 357 KB + 255 KB | 2 | P3, U | XOnline, XNet |
| **R** | delete the render front-end | 293 KB + 76 KB | 3 | U, K, SC | D3D8 |
| **SND** | sound cache and streaming to the host | 70 KB + 155 KB | 3 | none | DirectSound, WMA |
| **Z** | hash and save cutover; shell and cache to the host | 135 KB + CRT 389 KB | 4 | all | the lifter |

A slice's lifted code leaves the build in the commit that deletes its last
fallback arm and marks its entries `replaces_guest()`; the prune report is
the slice's proof.

### Why seams come first

A callout from Rust into lifted code builds the callee's frame by hand: each
argument goes in the register or stack slot its `Sig` records, and the build
links retail code compiled with per-function register conventions. A wrong
register is not a type error. It is a corrupt record some ticks later, and
it is the recurring crash class. The [seam ledger](../../../crates/engine/sim-bridge/seam-ledger.toml) counts callout lines per store.

A `World` system that calls a Rust function has no convention to get wrong.
Each callee ported removes one hand-built frame, and a store at zero lines
loses its import, scatter and memory view. Slice C is first for that reason:
its rows are already `World` rows, so every port there deletes a callout and
adds none.

### The first three slices

| # | Slice | Why first | Done when |
|---|---|---|---|
| 1 | **C**: port the callees of the built `World` rows (players 31, effects 17, lights 13, the game's leaves) | removes about 90 hand-built guest calls, the crash class, with no new seam; small leaf-first lanes that run in parallel | `[callout_rows]` reads 0 for players, effects and lights |
| 2 | **L0**: library section cuts in `analyze::prune` | no port, one lifter change, up to 603 KB and 2,658 functions out of both tiers' builds | `h2 analyze --prune-report` shows the seven sections dropped; boot's pruned-table check passes |
| 3 | **K**: object kinds K2 to K7, then W1 | objects are the hub (447 entries held by other groups, 59 callout lines); scripts, AI, physics and the render front-end all wait on its typed API | no register-level object body is left; the objects store's ledger lines fall to the physics rows' |

U (screens from packages) is the best fourth: it needs no sim work, runs
beside K, and frees the network stack, XOnline, XNet, Bink and the render
front-end's UI draws, 1,040 KB in all.

## Rules and limits

- A group's ownership is a window between named anchors. A window can hold a
  neighbour's functions; a port names its functions from the call graph, as
  the AI function list does, not from this table.
- Sizes are address spans to the next entry, so they include alignment and
  in-line jump tables.
- "Delete" for a library means its public entries are answered by the host.
  A library function the game calls that the host does not answer is a named
  gap, never a kept section.
- The Havok heap stays bytes; its port is bit for bit while a lifted body
  exists to compare with ([sim-rewrite-havok.md](../sim-havok/sim-rewrite-havok.md)).
- No slice here changes a result at 30 Hz.

## Evidence

| Fact | Label | Source |
|---|---|---|
| 18,607 lifted functions and their entries | **Run** | the `h2fn_` symbols of the fast-tier module (`nm`), built 2026-11-29 |
| 193 left-out ranges under 69 roots, 50 KB | **Run** | the module's `h2gen_pruned_v1` table |
| Sizes | **E** | entry to next entry, capped at the XBE section's end; sections from the XBE header |
| Library sections and their bounds | **E** | the XBE section table: `DSOUND`, `WMADEC`, `XONLINE`, `XNET`, `BINK*`, `D3D`, `XPP` |
| Group of an address | **Code** | `crates/tools/xtask/src/probe/owner_map.rs` (confidence H, M or L per window), with three changes below |
| Entries and indirect sites | **Code** | direct calls and indirect call sites in the clang tier's shards (18,774 bodies), the method of the [AI function list](../sim-ai/notes/2026-11-28-ai-function-list.md) |
| Points | **Code** | `crates/hooking/guest-layout/src/points.rs` and `points/` |
| Seam lines | **Code** | `crates/engine/sim-bridge/seam-ledger.toml` |

Changes to the owner map for this page, all **S**: `0xa4000` to `0xb5270` is
network replication (its named points are); aligned functions in three
windows around the mode anchors are game modes; a function at an address not
a multiple of 16 below `0x2d0000` is UI unless its window is first person
(every named point at such an address is a UI, HUD, lobby or profile point).

## Not verified

- How many lifted functions have their entry answered by Rust, and how many
  never run in a session. `registration::tests::census_of_rust_entries`
  counts the first per entry, class and holder (lift-pruning.md, "The
  census"); it has not been executed against the retail XBE for this page.
  The source census of the 150 `implement` sites finds 21 unmarked: 9 fallback
  arms (the Havok model's declined captures, the lightmap sample's gap, the
  window's frame step), 7 hooks whose segments resume inside the body (cache
  flush, seats, respawn, the sound tables, the physics ports and contact
  commit), 2 tables marked in part (animation manager rows, object bodies) and
  3 test fixtures. Of the 82 entries in the last replaced list, 76 were
  dropped and 6 stayed lifted.
- That the host answers every library entry kept code calls (the 347 inbound
  entries of L0, by library: XOnline 97, D3D8 91, XNet 74, DirectSound 63,
  Bink 10, XPP 10, WMA 2). The cut is built; the library prune report
  (`--libraries`, see lift-pruning.md) names, per library, `cut` or `kept`
  and each entry that keeps it. Until that run is read, which libraries drop and
  the KB they retire are unmeasured, and the 603 KB is the ceiling.
- The window ownership marked L in the owner map, the unaligned-address
  rule, and the `0x330000` to `0x372000` library mix.
- The lane counts. They scale guest KB; AI's indirect behaviour tables and
  Havok's vtables may cost more per KB.
- Which Havok classes no map constructs.

## Related

- [sim-world-design.md](../sim-world/sim-world-design.md): the stores, the schedule, the seams and the slice order this page follows.
- [sim-rewrite.md](../sim-rewrite.md): the float rules and the AI port plan.
- [ai-port-plan.md](../sim-ai/ai-port-plan.md): slice A as six lanes, with the AI's census, store and seams.
- [sim-render-split.md](sim-render-split.md): what the renderer may read from the sim.
- [lift-pruning.md](../../recompiler/emit/lift-pruning.md): how a replaced function leaves the build.
- [engine-map.md](../../retail/engine-map/README.md): the retail engine's subsystems.
- [retire-d3d.md](../../graphics/retire-d3d.md): the render front-end's remaining guest draws.
- [xdk-libraries.md](../../recompiler/symbols/xdk-libraries.md): the linked libraries.

## Damage instance callees

The five callees of `0xd7b80` that are not leaves are typed entries over `damage::{scale, weight, report_build, apply, notice}` (`sim-bridge/src/sim_damage_appliers/callees.rs`, one live host `Rt`; `damage::guest::GuestMem` is the memory, tables and `d5b60` they share). `d7b80` runs them directly, in frames below its own; their other callees stay guest calls. `d9b60` and `dc230` answer in `xmm0` (`Ret::with_xmm0`), which the differential compares. The x87 sequences (the random range in `d9b60`, the dot product in `d82e0`) run at 53 bits and store `f32`; the arc cosine `0x322bd8` is a guest call on `st(0)`.

| Typed entry | Kernel | Guest callouts |
|---|---|---|
| `0xd9b60` damage scale (record `eax`, block `ecx`, victim `ebx`, a byte on the stack) | `damage::scale::scale` | `0xbadc0`, `0x1c8440`, `0x15dec0`, `0x1e9700`; the amount's local is at `ESP - 4`, where `1c8440` saw it; the owner chain `0xd7ae0` is the Rust `damage::owner_chain::owner_chain`, entered below the lowest frame (it writes nothing on its stack) |
| `0xdc230` chain weight (object `eax`, next `ecx`, record `edx`) | `damage::weight::chain_weight` | none |
| `0xd9490` report built (report `eax`, frame `edi`, record `esi`, victim) | `damage::report_build::build_report` | `0xc9e70`, `0x119280` (both carry the report in `ebx`) |
| `0xd82e0` section pass (record, scale word, victim, frame) | `damage::apply::apply` (the links live in a Vec, not retail's 32-entry arrays; a child is the same pass a frame `0x170` below) | `0xb8d30`, `0x30bf0`, `0x322bd8`, `0xd5bc0`, `0xd5d20`, `0xd9640`, `0xb8540`; `0xdaaa0` is the Rust `damage::section::amount`, entered at the frame less `0x1c` |
| `0xdb210` passenger notice (record, victim) | `damage::notice::notice` (a frame `0xc8` below for each vehicle child) | `0xd05c0`, `0x1df560`, `0xd7b80` |

The differential (`callees/tests.rs`) stubs the leaves on both sides. `0x322bd8` returns on the x87, which a stub cannot, so the `d82e0` cases keep it from being reached; the cone test is the kernel tests'.

## Section states

A damaged object's section states and the area pass's per-object hit are typed entries over `damage::section` and `damage::area_object` (`sim-bridge/src/sim_damage_appliers/sections.rs`, on the callees' host `Rt`). The Rust callers run the kernels directly, entered at the `ESP` retail's call gives them, so every pointer into a frame that a callee gets is retail's:

| Typed entry | Kernel | Rust callers (entered at) |
|---|---|---|
| `0xd9f70` state check (section `eax`, state `ecx`, information `edx`, object) `-> al` | `section::state_check` | `d5de0` (frame `- 8`), `daaa0` (`e - 38`) |
| `0xda110` state change (state `eax`; information, object, owner, section, frame) | `section::state` | `d5de0` (frame `- 18`), `daaa0` (`e - 48`), `dae60` (`e - 3c`) |
| `0xdaaa0` amount (information, object, owner, section, amount, frame) | `section::amount` | `d82e0` (frame `- 1c`) |
| `0xdae60` effect (information, object, owner, section, frame) | `section::effect` | `d6800` (frame `- 18`), `d6bc0` (frame and its `push ebx`, `- 1c`) |
| `0xd74e0` area object (record, object, walk) | `area_object::area_object` | `d6c80` (frame `- 10`), itself for a child (`e - 74`) |

`daa50` (the region mask) and `d0590` (the child iterator's start) are inline. The guest callouts left:

| Kernel | Guest callouts |
|---|---|
| `state_check` | `0xba690` |
| `state` | `0xa8360`, `0xb58c0`, `0xb9b90`, `0xba6f0`, `0xd05c0`, `0xb9c60`, `0xd9d60`, `0x100390`, `0x1003e0`, `0x10d4e0`, `0xfc330`, `0xdb110`, `0xd6800`, `0xb9d20`, `0xbef30`, `0xb8b70`, `0xb7360`, the seat callback `[[0x467840]]` (`0xeaea0`), `0x1e6980`, and the state change callees' ([State change callees](#state-change-callees)) |
| `amount` | `0xdb110`, `0xd9d60`, `0xa8360`, and `state_check`'s and `state`'s |
| `effect` | `0xd9d60`, `0xa8360`, and `state`'s |
| `area_object` | `0xbaff0`, `0x30bf0`, `0x322bd8` (on `st(0)`), `0xbadc0`, `0x14de90`, `0x153d10`, `0xd7b80`, and the area tests' ([Area object tests](#area-object-tests)) |

The draws are the shared stream's (`[[0x4e7408]]`) on the x87 at 53 bits, exact in `f64`; the delays round by `fistp` to nearest even and the level byte by `cvttss2si`, each to the integer indefinite out of range. `da110`'s region case is a jump table of five words (`0xda848`); a case past 4 is a gap that logs once and takes no case.

The differential (`sections/tests.rs`) runs seeded worlds through each entry with every callee a stub, but the area tests and the state change callees, which run lifted on one side and as Rust on the other with their own callees stubbed; the update, depletion, destruction and area-pass differentials run the lifted bodies on one side and these kernels on the other. Not reached: a region case past 4, and a second iterator walk in one run (the `d05c0` stub's script repeats its last answer).

The damage callouts in `0xd7000..0xdc000` still guest calls:

| Callee | Called from Rust | Called from lifted code |
|---|---|---|
| `0xd8b50` recent damage | `d5de0` | none |
| `0xd9d60` state effect | `state`, `amount`, `effect` | `0xdb760` |
| `0xdb110` object test | `state`, `amount`, `body_damage` | none |

The pending damage, the section effects and the body and shield steps are typed entries ([Damage effect callouts](#damage-effect-callouts)).

## Damage effect callouts

Four callouts of the damage kernels are typed entries marked `replaces_guest` (`sim-bridge/src/sim_damage_appliers/effect_callouts.rs`, on `Rt`, in the appliers' `TYPED` row), each over a kernel at the entry's `ESP`. The Rust callers still make guest calls, which the entries answer: `d8cb0` and `d9110` are the points `BODY_DAMAGE` and `SHIELD_DAMAGE`, whose game-option hooks (`game_core::variant_ext::Vitality`) run before and after the entry in one chain only on a guest call; `dbc80`'s kernel writes the entry `ecx` where retail's stack probe leaves it.

| Typed entry | Kernel | Rust callers | Lifted callers | Guest callouts |
|---|---|---|---|---|
| `0xdbfb0` pending damage (object `edi`, vector `esi`, three flag bytes) `-> eax` | `damage::effects::pending` | `d5de0`, `d6800` | `0x158090` (the call at `0x158104`; it keeps `ebx`, which the entry leaves) | `0xd6660`, `0xd7b80` |
| `0xdbc80` section effects (object, levels, regions) `-> eax` | `damage::effects::section_effects` | `d5de0`, `d6800`, `d7b80` | `0xd8a40`, `0xa6430` (the call at `0xa663b`) | `0xdbb40`, `0xdb810`, `0x1d1a20`, `0x1d1b60`, `0xb7930`, `0xb9dd0`, `0xba1d0`, `0xb7b40`, `0x1c3770` |
| `0xd8cb0` body damage (frame `edi`; object, definition, record) | `damage::body::body_damage`, with `0xd9020` and `0xdb090` inline | `d7b80` | none | `0xd5d20`, `0xd5bc0`, `0xb58c0`, `0x1e9720`, `0xdb110`, `0xd6800`, `0x1e4a10`, `0x176780`; `0xdaaa0` is the Rust `section::amount` |
| `0xd9110` shield damage (object, definition, record, frame) | `damage::shield_damage::shield_damage` | `d7b80` | none | `0xd5d80`, `0x188690`, `0xd5bc0`, `0xd6a70`, `0x176780`, `0x1e4a10`, `0xb58c0` |

`dbc80` allocates `0x13e0` bytes through the probe `0x320560`; the kernel writes the two words the probe leaves (its return address at `E-4`, the entry `ecx` at `E-8`) and keeps the placement (`0xc4` bytes at `E-13cc`) and the record buffer (`E-1308`) retail hands its callees. `d8cb0` and `d9110` hand `0xd5d20` and `0xd5d80` the dword at `E-8` with its low byte set, the high bytes what the stack held, and leave the stun time's product (and `d9110` its ticks) in their argument slots as retail does. Their arithmetic runs on `sim_objects::sse::Sse` in retail's operand order; the stun ticks round by `fistp` to nearest even. `d9020` and `db090` have no other caller and leave the lift with `d8cb0`. `d8cb0`'s callees after `daaa0` are made below `daaa0`'s frame, and `d5bc0` below `d8cb0`'s (retail's `d9020` frame is `0xc` deeper), as for the other kernels that nest.

The differential (`effect_callouts/tests.rs`) runs seeded worlds through each entry, every callee a stub but the probe, `d5b60`, `d9020`, `db090` and `daaa0`, which run lifted on one side and as Rust on the other; it compares the frames, the body words, the probe's words and the argument slots, `eax` whole for `dbfb0` and `dbc80`. Not reached: `dbc80` with more than 32 region bytes (their bits wrap), a region mask that leaves the found bit pending (retail loops until one clears it), `d8cb0`'s `daaa0` at level 255 with states, and an `inf` stun time.

## Area object tests

`d74e0`'s three tests are typed entries over `damage::area_test` (`sim-bridge/src/sim_damage_appliers/section_callees.rs`, on `Rt`). No lifted function calls them; `area_object` runs the kernels directly, entered below its frame (`e - 64`) and the call's arguments:

| Typed entry | Kernel | Guest callouts |
|---|---|---|
| `0xd72e0` area test (object `eax`, record) `-> al` | `area_test::test` | `0xbadc0`, `0x1df560` (`cx` and `si` over the high halves retail left) |
| `0xd73c0` mark (slot byte `esi`, object, record) `-> al` | `area_test::mark` | `0x1e9700` (its `xmm0` written over the object's argument slot); the draw `0x259a0` is inline |
| `0xd6f90` blocked (object `ebx`, nearest `esi`, record) `-> eax` | `area_test::blocked` | `0x30bf0`, `0x1697c0`, `0xbaf80`; the perpendicular `0x11d000` is the Rust `projectile_leaves::perpendicular` |

`d73c0` compares the draw with the difficulty's answer times `[0x45dbbc]` on the x87 at 53 bits, exact in `f64`. `d6f90`'s frame (`0xa8` bytes) holds the vectors the casts get: for a unit with a radius over `1e-4`, four rays out along the perpendicular and the cross product and back to the nearest point, blocked only when all four are; otherwise one cast to the nearest point that ignores the object's root.

The differential (`section_callees/tests.rs`) runs seeded worlds through each entry, with `11d000` and `259a0` lifted on one side and Rust on the other, and the lifted x87 stack balanced; `sections/tests.rs` runs them under `d74e0`, and `area/tests.rs` under `d6c80`.

## State change callees

Three callees of `da110` are typed entries over `damage::state_tail` (`section_callees.rs`). No lifted function calls them; `section::state` runs the kernels directly, entered below its frame (`e - 48`) and the call's arguments:

| Typed entry | Kernel | Guest callouts |
|---|---|---|
| `0xd9e70` spawn (owner `esi`, object `edi`, `ecx`; what, marker, byte) | `state_tail::spawn` | `0xb8d30` (`cl` 0), `0xd6660`, `0xba300`, `0xd6c80` |
| `0xd9ff0` end (object `eax`, word) | `state_tail::end` | `0xd6bc0` |
| `0xda860` regions (information, entry, word, mask) | `state_tail::regions` | none; the draw is inline |

`d9e70` builds the `0x88`-byte area record at `e - f8` that the area pass `d6c80` takes. `d6c80` and `d6bc0` are typed entries over hosts of their own, so the kernels call them as guest calls. `da860` sums the open regions' weights four at a time while four remain, scales the sum by the draw on the x87 at 53 bits, stores it as an `f32` over the information's argument slot, and sets the bit of the first region whose running weight reaches it.

The differential is `section_callees/tests.rs`; `sections/tests.rs` runs the three under `da110`, `daaa0` and `dae60` and compares `d9e70`'s record.

## Projectile leaves

The projectile step `0xf8eb0` calls six leaves that are typed entries over `sim_objects::projectile_leaves` (`sim_bridge::sim_projectile_leaves`; only `0x17bbd0` calls guest code, and they read through the same `GuestMem` as the damage callees):

| Entry | In | Out |
|---|---|---|
| `0xfd410` attachment | `eax` object | `eax` the attachment handle, all ones for none |
| `0xfd460` attachment set | `eax` object; stack: handle | `eax` the body, or the slot's index when set |
| `0xfaa30` raise state | `eax` object, `cx` state | `eax` the body (the state word is the signed larger) |
| `0x11d000` perpendicular | `eax` out vector, `ecx` vector | the out vector |
| `0xb9d20` root flag | `eax` object | `eax` bit 6 of the root's header byte `+2` |
| `0x17bbd0` attachment update | `esi` effect; stack: reset byte, elapsed | none: a reset clears the effect's flag bit 0 and word `+8`; with bit 0 set it runs the effect (`0x17c040` counts, `0x17c0e0` runs, at least one count); the time `+2c` grows by the elapsed |

The attachment slot (`+14c`) indexes eight-byte entries at the body plus the signed word `+11e`; the table's size in bytes is the signed word `+11c`, shifted right by 3 as a logical 32-bit shift. The differential (`sim_projectile_leaves/tests.rs`) covers the slot, size and offset edges, NaN components in the perpendicular, and every root in the parent chain.

## Unit callouts

Thirteen functions in the unit windows that Rust called as guest functions are typed entries marked `replaces_guest`, in the `TYPED` row of `sim_units`: four unit callouts (`sim_bridge::sim_units::kernels`) and nine callees of the unit animation state `0x111650` (`sim_bridge::sim_units::anim_leaves`). The unit update runs `d0080` and `110ab0` as Rust through `UnitHost`'s defaults; the damage report and the damage instance still reach `cc010` and `ca0b0` as guest calls, which the entries answer. `111650` runs the nine animation callees' kernels directly, over `kernels::Rt`, each at the `ESP` retail's call gives it, the table published before and resumed after as for a callout.

| Entry | Kernel | Guest callouts left |
|---|---|---|
| `0xd0080` seat facing (`eax` unit, `esi` its `desired_facing`) | `unit_update::seat_facing::seat_facing`: the actor's or the image's facing, the wander's yaw (`+2d8`) and rate (`+2dc`) stepped by one draw of the game's random stream at 53 bits, then the facing turned about `[[4687b0]]` in retail's SSE order | `0x1e3370` (the actor's facing; `UnitHost::actor_facing`) |
| `0x110ab0` weapon hold (stack: unit; `al`), with `0xc70b0` inline | `unit_update::weapon_hold::weapon_hold`: the overlay and channel names against the two switches' case labels, the weapons' rounds and the animation block's bit | none |
| `0xcc010` contact test (stack: object, vector; `al`), with `0x10f630` inline | `unit_update::contact::contact_test`, over a `Callout` host; it writes its argument slot and kept word as retail does | `0xbadc0` |
| `0xca0b0` damage response (stack: object, report) | `unit_update::damage_response::damage_response`, over a `Callout` host, every local at retail's offset in its `0xc8`-byte frame (the flag byte and the team word are read back as dwords) | `0xb9dd0`, `0xd6660`, `0xba300`, `0xd6c80`, `0x176780`, `0xbadc0`, `0x153d10`, `0xd0e60`, `0xc98a0`, `0x15cbf0`, `0xca700`, `0x1147e0`, `0xc86e0`, `0x1c95d0`, `0x1c9c80`, `0x1c9e10`, `0xcaa60` |
| `0x10dc70` scales step (`eax` unit; `al`) | `unit_update::anim_leaves::scales_step`, over guest memory: the channels block's fade `+40` toward its target, or decayed with the twelve scale bytes `+50` (byte times three factors in retail's SSE order, truncated, clamped to a signed byte); the blink byte `+2` reset, counted down or drawn from `[[4e7408]+4]` | none |
| `0x10eaf0` weights blend (`eax` unit; `al`) | `anim_leaves::weights_blend`: the thirteen weight bytes `+6e` by `t = +60 * (+64 + 1)` clamped to `[0, 1]`; the closing test `|t - 1| < 1e-4` on the x87 model (a step it refuses is a gap, answered from `f64`) | none |
| `0x10ee70` vector tail (`edx` vector; `eax`) and `0x10eea0` vector bit (`ecx` bit, `edx` vector; `al`) | `anim_leaves::{vector_tail, vector_bit}`: the seat vector's word offset (count, descriptor `+0`, `+6`, `+c`) past its base | none |
| `0x110fc0` channel name test (`eax` unit; `al`) | `anim_leaves::channel_name_test`: the channels block's name `+a4` is one of four | none |
| `0x111010` overlay allows (`ecx` unit, decision in `al`, full `eax` retained for `111bf4`) | `anim_leaves::overlay_allows` checks `c7070`, then the overlay name `+7c` against 58 case labels | `0xc7070` (`eax` slot times 3, `ecx` unit) |
| `0x113910` timers tick (`eax` unit; `al`) | `anim_leaves::timers_tick`: the five timers `+80`..`+90` of the channels block in order, `al` the `or` | `0x1d9320` (`ecx` the timer), five times, below `E-8` |
| `0x10ee20` block done (`ecx` block; `al`), with `0xe6800` inline | `anim_leaves::block_done`: the block's flag `+6c`, else the named channel at `+40` or `+0` not playing | none |
| `0x10eef0` default name (`eax` unit, `dl` byte, stack: arg; `eax`; `ret 4`), with `0x10f630` inline | `anim_leaves::default_name`: the name for the body's state `+14c`; with arg 0, a live block whose state is another name steps the countdown `+3` of the channels block and requests the name; it writes its argument slot and kept word as retail does | `0x1ce180` (`ecx`, `edx` `0x7000101`, `ebx` the body, `esi` the block's state, `edi` the block; name, 1, 0), below `E-14` |
| `0x1103a0` name allowed (stack: unit, name, byte; `al`, `eax` the channel name with `al` replaced; `ret 0xc`) | `unit_update::anim_state::name_allowed`, over a `Callout` host: the seat flag from the objects the seat bytes `+212` and `+213` pick (their word `+17c`), the held flag `A+14` bit 4, then `c7070` or the overlay name `A+7c` (its switch and the byte table at `0x110a70`: eight rules, one the byte argument passed whole), then the channel name `C+a4` (two sets that answer for eleven names, else the held flag `C+b0` or the seat flag); it writes its argument slot, kept word and locals as retail does | `0xc7070` (`eax` as retail leaves it, `ecx` unit), below `E-1c` |

`c70b0` leaves the lift (`110ab0` was its one caller); `10f630` keeps its other lifted callers. Of the animation callees, only `10ee20` (the biped's post state `0x113e40`, a typed kernel that calls it in Rust, `block_done`) and `10eef0` (the vehicle's `0xea8e0`, with arg 1) and `1103a0` (`0x10ff40`, which runs it as Rust) have callers outside `111650`; `e6800` keeps its other callers. The unit animation functions outside `111650` (`0x10ff40`, `0x114330`, `0x10f430`, `0xcd0c0`, `0xc5740`, `0xc5890`) are typed entries too, listed under "Unit animation requests". The differential (`sim_units/tests/kernels_diff.rs`) runs each lifted body alone against its entry, every callee a seeded stub on both sides, and compares the callee log (registers, stack words and `xmm0` each reads), the objects, the answer, the frame bytes retail keeps and the x87 stack; `sim_units/tests/anim_leaves_diff.rs` does the same for the ten animation callees (the random stream, the argument slot and kept word of `10eef0` and `1103a0`, `al` or `eax` as callers read it); `tests/unit_differential.rs` runs `111650` with them as lifted bodies on one side and Rust on the other; the control and state differentials (`sim_units/tests.rs`) run `d0080` and `110ab0` inline in `c49b0` and `c58f0`.

## Pose slots, scenery after-root and crate

Four descriptor slots are typed entries marked `replaces_guest` (`sim_bridge::sim_poses_crate`, its `TYPED` row), each over a kernel in `sim_objects::poses_crate`; the same row holds the unit's two ("Unit pose and after-root slots"). The dispatchers reach them only through the descriptors (`vehi` and `devi` slot `+6c`, `scen` slot `+70`, `bloc` slot `+40`); no lifted code calls them. Each guest call goes below the bytes retail pushed before it, so the callee starts at retail's `ESP` (`E` the entry's).

| Entry | Kernel | Guest callouts left | Callee `ESP` |
|---|---|---|---|
| `0xf0f50` vehicle pose (stack: object, s0, s1, s2; `ret 10`) | `vehicle_pose`: `{s1, s2, s0}` written at `E-c` | `0xf0760(object, 0xf06e0, E-c)` | `E-1c` |
| `0x107000` device pose (stack: object, s0, s1, s2; `ret 10`) | `device_pose`: the definition's model (`+38`) and its graph (`+4`); the graph's definition written over `object` (`E+4`); with an animation block (`+12a`), each channel at body `+18c` and `+1ac` whose handle and word `+6` are not none | `0x1c6f60(1.0, s0, s1, s2)`: `ebx` the channel, and `ecx`, `esi`, `edi` as retail holds them (the graph's definition or the first call's `ecx`, the body, `s2`), which the callee saves | `E-24` |
| `0x10a390` scenery after-root (stack: object, matrix; `ret 8`) | `scenery_after_root`: the parent (body `+138`), when `badc0` answers it, composes the matrix after its root node matrix (the parent's body `+ [body+116]`), `0x142a60` run as `sim_anim::skeleton::compose` | `0xbadc0(eax parent; -1)` | `E-10` |
| `0x11bce0` crate update (stack: object; `al`; `ret 4`) | `crate_update`: with body `+c0` bit 12 and a physics component (`+b4`), the component's update and `al` 1; with `+c1` bit 0 clear, the tick count (game time `+8`) at `+bc` and `al` 1 | `0x1d24a0(record, 1.0)`, `ecx` the components' data and `edx` the record (`[[51e9b8]+44] + index * a0`) | `E-10` |

The differential (`sim_poses_crate/tests.rs`) runs each lifted body against its entry over seeded worlds, every callee a stub (`142a60` runs in the interpreter), and compares the callee log, `eax` where a caller reads it (`al` of the crate), the bytes popped, the watched memory (the argument slots, `f0f50`'s frame, the crate's `+bc`, the composed matrix) and the lifted x87 stack; `each_guest_call_starts_at_retails_esp` holds every call to the `ESP` above.

## Type function imports

Five type levels' function imports (slot `+4c` of their descriptors, `(object: stack 0, name: stack 1, value out: stack 2, active out: stack 3) -> al`, `ret 10`) are typed entries marked `replaces_guest` (`sim_bridge::sim_type_imports_b` and `sim_bridge::sim_vehicle_import`, each in its `TYPED` row). The import dispatcher `0x108d90` reaches each through the descriptors' slot; the unit import `0xc6b90` also calls `0xff5f0` for the held weapon. Each kernel compares the name signed against the string IDs in the instruction bytes, read from the loaded image, stores the value and "value above zero" for a name it knows and answers `eax` 1, or answers `al` 0 over what retail's `eax` held and stores nothing. The float arithmetic is scalar SSE in retail's operand order (`sim_objects::sse::Sse`).

| Entry | Kernel | Frame retail keeps | Guest callouts left |
|---|---|---|---|
| `0xff5f0` weapon | `weapon::import::weapon_import`, over a `Callout` host: a body float, a barrel's float, a trigger's value, the maximum over barrels, triggers and the heat, a magazine's fraction or a digit of its rounds, a body flag, or the multiplayer value; most clamped to `[0, 1]` | the five pushes (`E-4` the definition over the saved `ecx`); the maximum writes the trigger count over the name's slot `E+8` and reads it back | `0x102070` (a trigger's value, `xmm0`), `0x10cf50`, `0x162b10`, `0x162b70` (`xmm0`), each made below `E-14` with retail's `xmm2`, `xmm3` and `xmm4` |
| `0xfbe70` projectile | `projectile::import::projectile_import`: five names from the body (`+12c` flags, `+158`, `+168`) and definition (`+e0`, `+17c`..`+194`) | `ebx` at `E-4` | none |
| `0x106d70` device | `device::import::device_import`: seven names from the body, the power group (`[0x4e0328]`) and definition; the three `\|a\| / b` quotients on the `x87` model under the game's control word, each stored over the object's slot `E+4` and read back | `ebx` at `E-4` | none |
| `0x11bd60` machine and crate | `machine::import::machine_import`: through the body's physics component (`+b4`, `0xa0`-byte records at `[0x51e9b8]`); `ffffff00` with none | `ebx`, `esi` at `E-4`, `E-8` | `0x1d3550` (the component's import), made below `E-8` |
| `0xf6d10` vehicle | `vehicle::import::vehicle_import` (`sim_bridge::sim_vehicle_import`), over a `Callout` host: a tree of 30 string IDs and five `sub edi` pairs; body floats, three flag answers, and ratios `0xf78b0 (x, y)` of a length (`0x24590`'s `st(0)`), a body magnitude or an x87 dot or cross product over a definition magnitude or `0xf78e0`'s limit; the mean of two ratios (`f6f93`), the larger of two (`f7655`), the blend of two by body `+34c` with the gate that sets `bl` (`f709b`); the x87 steps on the `x87` model, a refused step a logged gap and `al` 0 | `ebx`, `ebp`, `esi`, `edi` at `E-1c`..`E-28`, the cross product at `E-18`..`E-10`, the scratch floats over `E+4` and `E+8` | `0xd1210`, `0xf5d70`, `0xe6fe0`, `0xf78e0`, `0xf78b0`, `0x24590`, `0xf8070`, `0x11d580`, each made at retail's `ESP` (below `E-28` and the words pushed for a later call) with retail's `xmm1`, `xmm2` and, after `f7133`, `xmm3` |

The differentials (`sim_type_imports_b/tests.rs`, `sim_vehicle_import/tests.rs`) run each lifted body alone against its entry over seeded worlds, every callee a stub on both sides (`0xf78b0`'s answering the tag table in `eax`, which `f76ae` reads after the call), and compare the callee log, `eax` and the bytes popped, the outs, the pushed words and the argument slots written, and the x87 stack; `each_guest_call_starts_at_retails_esp` holds `0xf6d10`'s calls to retail's `ESP`. The vehicle stubs answer one `xmm0` per callee, so `f7655`'s "first above the second" arm takes no seed.

## Function imports

The `obje`, `unit` and `bipd` levels' function imports (slot `+4c`, called through the type descriptor by the import dispatcher `0x108d90`) and the unit's helper `0xd1410` are typed entries marked `replaces_guest` (`sim_bridge::sim_type_imports_a`, its `TYPED` row). Each kernel is transcribed from the disassembly over a `Callout` host (`Rt`, the unit callouts' host): every float step in retail's order on `sse::Sse` and the x87 model, each guest call at the `ESP` retail's call gives, the frame bytes retail writes written.

| Entry | Kernel | Answers | Guest calls left |
|---|---|---|---|
| `0xbcc20` (stack: object, name, value, active; `al`) | `sim_objects::base_import::base_import` | constants, body `+ec`..`+f8`, the `+10a` bit, the model variant fraction, the per-object random value (x87), the facing angle (`fpatan`), the world's `+70`..`+7c`, the shield test; `E-4`, `E+4` and `E+8` as retail leaves them | `0xb8bd0`, `0xbff60`, `0xbca70`, `0xbcbb0`, `0xbcad0`, `0xbcb10`, `0xbcb60`, `0xc18e0`, `0x1588b0`, `0xbc970` |
| `0xc6b90` (stack: object, name, value, active; `eax`) | `sim_objects::unit_import::unit_import`, `0xd1410` run inline at its `ESP` | unit fields, `aiming_change`, `horizontal_aiming_change`, `can_blink`, driver and gunner occupancy, `boost`, `unit_open`, `unit_closed` and the held weapon's two names | `0xd1210`, `0xff5f0`, `0x1c6e30` |
| `0xd1410` (`eax` unit; `xmm0`) | `sim_objects::unit_import::unit_animation` | the animation record's ratio, its complement, or 0 or 1 | `0x1c6e30` |
| `0xde3b0` (stack: object, name, value, active; `eax`) | `sim_objects::biped_import::biped_import` | the state byte, the flag byte, the `+88` length over the definition's `+2dc` (x87), stored in `E+4` | none |

The four have no direct lifted caller left: `0xc6b90` was `0xd1410`'s only caller, and the three slot imports are reached only through the descriptor. `xmm2`, which `0xbcc20` reads after `0xbca70`, `0x1588b0` and `0xbc970`, is zero there: none of the three writes it. The differential (`sim_type_imports_a/tests.rs`, `crate::lifted_diff`) runs each lifted body (with the lifted `0xd1410` inside `0xc6b90`) against its entry over seeded bodies for every name and unknown names beside each range, every callee a stub on both sides, and compares the callee log, `eax` (`al` for `0xbcc20`, `xmm0` for `0xd1410`), the bytes popped, the balanced x87 stack, the outs, the body and the frame bytes.

## Wake leaves and getters

The four wake leaves, the early-mover wake and the nine getters are typed entries marked `replaces_guest` (`sim_bridge::sim_wake_getters`, its `TYPED` row), each over a `sim_objects` kernel. Each makes retail's stores, the pushes below its entry `esp` included, and answers retail's `eax`, its upper bytes too where retail sets only `al`; `ecx`, `edx` and the flags are not answered (no read of them after these calls is in the [liveness scan](../sim-objects/object-update-liveness.md)).

| Entry | Kernel | In | Out | Guest callouts left |
|---|---|---|---|---|
| `0xb7360` wake | `wake::wake` | `eax` object | `eax` | none |
| `0xbaf80` root | `wake::root` | `ecx` object | `eax` the root ancestor | none |
| `0xbba20` wake for post | `wake::wake_for_post` (the root, `wake` and `wake_children` as Rust) | `eax` object | `eax` | none |
| `0xbc7b0` wake children | `wake::wake_children` (an explicit stack of retail's recursive frames) | stack: object; `ret 4` | `eax` | none |
| `0x109580` early-mover wake | `wake::early_mover::early_mover_wake`, over a `Host` (guest memory and the visit); the stack probe `0x320560` inline as its three stores, the wakes as Rust, every slot of the `0x1004`-byte frame at retail's address | stack: mover; `ret 4` | `eax` the count | `0xbb050` |
| `0xb8bd0` node matrix | `object_getters::node_matrix` | `eax` object; stack: node (i16); `ret 4` | `eax` | none |
| `0xbf5a0` has animation | `object_getters::has_animation` | `eax` object | `al` | none |
| `0xbfc90` attached | `object_getters::attached` | `ecx` object | `al` | none |
| `0xbadc0` typed lookup | `object_getters::get_typed` | `eax` object; stack: type bits; `ret 4` | `eax` body or 0 | none |
| `0xbff10` mask empty | `object_getters::mask_empty` | `ecx` mask | `al` | none |
| `0xbfe80` mask invert | `object_getters::mask_invert` | `eax` mask | | none |
| `0xbfed0` mask trim | `object_getters::mask_trim` (the direction flag clear, as the ABI has it) | `eax` bit count, `esi` mask | `eax` the partial word's mask | none |
| `0xbfe20` mask set | `object_getters::mask_set` | `eax` word, `cl` bit, `dl` set | | none |
| `0xb6780` animation valid | `object_getters::animation_valid` | `eax` record | `eax` | none |

The differential (`sim_wake_getters/tests.rs`) runs each lifted body against its entry over 64 seeded worlds (an objects pool of eight slots with random salts, flags, types and a random forest of parents and children) and compares `eax`, the bytes popped, the callee log, the headers, the bodies and the stack below the entry; for `0x109580` only `0xbb050` is a stub, its results written into the frame's buffer up front, and the lifted side runs the probe and the wakes itself.

## Projectile tree

Five more callees of the projectile step `0xf8eb0` are typed entries over their own kernels (`sim_bridge::sim_projectile_tree`, one differential per body in `sim_projectile_tree/tests.rs`). Each runs its guest callees through `Rt` (the damage callees' host), in a frame that is retail's where a callee reads it:

| Entry | Kernel | In | Out | Guest callees |
|---|---|---|---|---|
| `0xb9b90` replica settle | `projectile_sync::replica_physics` | `dl` keep byte; stack: object | none | `0x1d1c60`, `0xb7360`, `0xb58c0` |
| `0x1c4b00` component sync | `projectile_sync::component_sync` | `eax` object, `ebx` vector; stack: position vector, release byte | none | `0x1d1c10`, `0x1d0c00`, a part's virtual `+18`, `0x1d0dd0`, `0x1d0e50`, `0x1d1c60` |
| `0xfc030` collision | `projectile_collide::collide` (frame `0x34`) | `ecx` object, `edi` the position it moves to; stack: record | `al` hit | `0x1697c0` (up to three sweeps), `0x30bf0` |
| `0x17c0e0` contrail point spawn | `trail_spawn::spawn_points` (frame `0x214`) | `eax` effect; stack: count, force byte | none | `0xb8d30`, `0x17bef0` (an `st(0)` answer), `0x16b840`, `0x146320`, `0x14a280`, `0x11bed0`, `0xba1d0` |
| `0xf87f0` target point | `projectile_target::target_point` (frame `0x30`) | `ebx` out vector; stack: object | the point, in the out vector | `0xf86f0`, `0xba1d0`, `0x30bf0`, `0x17c900` (twice) |

`0xb9b90` is the creature probe's `CREATURE_PROBE_REPLICA_PHYSICS`; the type masks are the lifted `test ebx, 1883h` and `test bl, 1ch` / `20h`. The sync's element is at `[[0x51e9b8] + 0x44] + index * 0xa0`. The collision's centre sweep is followed, when it misses and the definition's radius (`+c8`) is not below `[0x45dbdc]`, by the two edge sweeps through the points one radius either side along the unit cross of the displacement with the up vector (`[0x4687b0]`; `[0x4687ac]` when the cross has no length). `0x17c0e0` adds `count` points to each marker's chain (one when the chain is empty); points are blended toward the chain's last point except the final one. `0x17c040` (the effect's counter) is the engine's `sim_effects` contrail clock, a port at its own address; the differential of `0x17bbd0` stubs it.

The differentials stub each guest callee on both sides; what a callee would leave behind (the markers, the object's vector, the cone direction) is written into the frame first. `lifted_diff::Stub` answers `st(0)` for `0x17bef0`.

`0xf87f0` leads the target's point by its velocity when the definition's `+198` is positive, then turns it about the up vector's cross (flags bit 9), copies it (bit 7) or wanders it by two noise draws; the x87 sequences run on the `x87` model under the game's control word.

The hit `0xfaa60` is typed too ("Projectile hit").

## Projectile detonation and hit

The detonation `0xfc330` and the two functions it runs are typed entries over `sim_objects::projectile_detonate` (`sim_bridge::sim_projectile_tree`; `tests/ends.rs`). The kernels transcribe each function by basic-block region and keep every callee a guest call (`sim_objects::callout::Callout`, which `Rt` implements) with the registers and stack arguments retail sets. The frames are retail's: `fc330` at `ESP - 0x194`, `fcbc0` at `ESP - 0xd8`, `fcea0` below its eight-byte-aligned base. A callee handed a pointer into one reads what retail wrote there, and the nested functions run in Rust at the stack addresses a call would give them.

| Entry | Kernel | In | Out | Guest callees |
|---|---|---|---|---|
| `0xfc330` detonation | `projectile_detonate::detonate` (frame `0x194`) | stack: object, flag byte, time left | none | `0x259a0` (an `st(0)` answer), `0xb9dd0`, `0xb9fc0`, `0xb9a90`, `0xb75a0`, `0xbc1d0`, `0xbc190`, `0x188dd0`, `0x1895f0`, `0xfd410`, `0x17bbd0`, `0xd6660`, `0xd7b80`, `0x1697c0`, `0xa84e0`, `0xd6c80`, `0xba300`, `0xd4900`, `0x1ca690` |
| `0xfcbc0` effect spawn | `projectile_detonate::spawn_effect` (frame `0xd8`) | `eax` position, `ecx` forward, `edx` tag, `esi` vector or 0; stack: attached flag, flat flag | none | `0x175fa0` |
| `0xfcea0` sound spawn | `projectile_detonate::material_effects` (frame `0x160`) | `eax` tag; stack: position, forward, vector or 0, marker, extra | none | `0x11bed0`, `0xfd740`, `0x1763a0`, `0x175fa0`, `0x188dd0`, `0x189fe0` |

In `fc330` a parent that holds more of this definition than the definition's `+e6` keeps has the surplus scaled by two random draws and the rest detached with their positions summed (`gather`); the object then takes its transform, plays its start sound, updates its attachment, applies the attachment effect's damage packet, sweeps a short line down to find the surface, spawns its effects and sounds, applies area damage and ends. The sweep's table `0x453274` is read in twelve-byte rows. The differential covers the object's flags, the mode, the sweep (zero, negative zero, NaN, hit and miss), the keep count against the siblings (count, tag and flag edges), the parent's guards and the three kernels' frames.

Headroom: the keep count, the sibling walk and the surplus scaling carry no retail pool size; the sweep table is read in rows, not three fixed vectors.


## Weapon fire

The callees of the barrel fire `0x104150` (called from the deferred fire `0xfd910` through `0xfd980`) are typed entries over `sim_objects::weapon_fire` (`sim_bridge::sim_weapon_fire`; one differential per body in `sim_weapon_fire/tests/`, `lifted_diff` with the guest callees stubbed). Typed callees (`0x101ec0`, `0x101f20`, `0xf8eb0`, `0xb9dd0`) are reached through their hooks and are not in the module's `GUEST_CALLS`.

| Entry | Kernel | In | Out | Guest callees |
|---|---|---|---|---|
| `0x101f20` holder | `leaves::held_by` | `eax` weapon | `eax` the holder or none | none |
| `0x101fb0` owner | `leaves::owner` | `eax` weapon | `eax` | `0xbadc0` |
| `0x101690` in hands | `leaves::in_hands` | stack: weapon | `al` | `0xcd660`, `0xcbd50` |
| `0x106400` entry shape | `leaves::entry_shape` | `eax` weapon; stack: strict | `eax` | none |
| `0x106320` seat test | `leaves::seat_test` | `edi` record | `al` | `0xbadc0` |
| `0x1039a0` effect start | `effects::start_effect` | `eax` effect, `ecx` weapon; stack: instance, scale, extra | `eax` | `0x101ec0`, `0x17b160`, `0x176780`, `0x189060` |
| `0x103a60` holder effect | `effects::holder_effect` | `eax` weapon, `esi` effect | `eax` | `0x101ec0`, `0x1766b0` |
| `0x1058b0` state setter | `state::set_state` (jump table `0x105a50`, eleven selectors) | stack: weapon, state, force | `al` | `0xb7360`, `0x101f20`, `0xcd660`, `0x1cd070`, `0xc9d00` |
| `0x1055b0` spread rotation | `spread::rotate` (`fsin`/`fcos` on the `x87` model) | `eax` vector, `ecx` axis, `edx` index; stack: mode, scale, flags | the vector | none |
| `0x15cca0` shot record | `shots::shot_record` | stack: object, byte | `eax` | `0x196ef0`, `0x196e60` |
| `0xfa100` barrel projectile | `shots::barrel_projectile` | `ecx` projectile | none | `0xf8eb0` |
| `0xd1490` charge fraction | `leaves::charge` | `eax` unit, `esi` weapon | `xmm0` | none |
| `0x109e00` support velocity | `support::support_velocity` | stack: object, out, flag | `al` | `0xb9dd0` |
| `0xcafc0` eye point | `eye::eye` (frame `0xb4`, the locals handed to the callees at retail's addresses) | `eax` out vector, `ecx` object | the vector | `0xb9dd0`, `0xe0dc0`, `0x11d090`, `0xdf380`, `0x30bf0`, `0x1697c0`, `0xb9ef0`, `0xb8d30` (the marker lookup reached through its Rust hook) |
| `0xc8290` shot origin | `origin::shot_origin` (frame `0x34`; the eye runs as the Rust kernel `eye::eye`, not a guest call) | `eax` direction, `ecx` position; stack: object, velocity, spread, project, aim, clip | the vectors | `0x30bf0`, `0xbaf40`, `0x16a7c0`, `0xba1d0` (and the eye's) |
| `0x1fddd0` aim source | `aim_source::aim_source` (frame `0x2c`) | `eax` player, `edi` out, `edx` reference; stack: aim, angle, id | `al` | `0x30bf0`, `0x1fe120` |
| `0x105a80` trigger slot | `slot::install_slot` (jump table `0x105b80`, six selectors; `105ba0` inline) | `eax` selector; stack: object, slot | none | `0x1665c2`, `0x1685a6`, `0x105fa0` |
| `0x1cd070` animation install | `engine::animation_manager::Manager::install_transition` (differential: `engine`'s `first_person_leaves_differential`) | `eax` word 3, `ecx` manager; stack: words 0 to 2, flags, setup | `al` | `0x1cc3f0`, `0x1ccda0`, `0x1cccd0`, `0x1ce010`, `0x1ce180` |

`0x101690`, `0x106320`, `0x1058b0` and `0x109e00` answer `al`; the rest of `eax` is a callee's or a shifted word's, which no caller reads, so their differentials mask it. `0x1055b0` takes the angle's sine and cosine from the `x87` model's `fsin` and `fcos` under the game's 53-bit control word (`projectile_hit::fpu::Fpu`), so the last bit is the x87's.

### Weapon update callees

The callees of the weapon update `0xfdfb0` that are typed entries (`sim_bridge::sim_weapon_fire`, `states_entries` and `trigger_entries`; one differential per body in `tests/fire_states.rs` and `tests/fire_triggers.rs`). Each is `replaces_guest`, so the update's callouts reach them through their hooks and they are off its guest list. A trigger's definition record is `0x40` bytes at `[def + 2cc]`, its body record `0xc` bytes at `+20c`; a barrel's block is `0x34` bytes at `+1a4` and its definition record `0xec` bytes at `[def + 2d4]`; `[510c54]`'s word `+2` is the tick rate the delays scale by (`fistp` to nearest even, `weapon_fire::slot::fistp`).

| Entry | Kernel | In | Out | Guest callees |
|---|---|---|---|---|
| `0x103a90` can fire | `states::can_fire` | `eax` weapon; stack: trigger | `al` | none |
| `0x103b10`, `0x103b70`, `0x103bd0` mark trigger (states 3, 7, 6; the last stores the rate record's word) | `states::mark_trigger` | `eax` weapon; stack: trigger | `eax` the notice's, else none | `0xc86e0` (a tail call retail makes with 1) |
| `0x103c40` charge trigger (state 5, the rate times `[45dbbc]`) | `triggers::charge` | `eax` weapon; stack: trigger | `eax` as the marks | `0xc86e0` |
| `0x105740` flash | `states::flash` | `eax` weapon | `eax` the body | none |
| `0x105800` reset state | `states::reset` | `ecx` weapon | `eax` the setter's, else the state | `0x1058b0` |
| `0x105840` idle effect | `states::idle_effect` | `ecx` weapon | `eax` the effect start's, else the last word read | `0x1039a0` |
| `0x102d60` arm trigger | `triggers::arm` | `eax` weapon, `ecx` trigger | `eax` the overheat state's | `0x1058b0`, `0x105fa0` |
| `0x102e10` release trigger | `triggers::release` | `eax` weapon, `edx` trigger | none | none |
| `0x102f10` trigger dispatch (record word `+24`: 1 destroys, 2 releases) | `triggers::dispatch` | `eax` weapon, `edx` trigger | none | `0x104030` |
| `0x103dd0` barrel clear | `triggers::barrel_clear` | `eax` weapon; stack: barrel | none | none |
| `0x104030` destroy | `triggers::destroy` | `esi` weapon | `eax` the deletion's | `0x1039a0`, `0xb8540` |
| `0x1023d0` barrel magazine | `triggers::magazine_start` (the notice `0xfdc70` as the Rust kernel) | `eax` barrel; stack: object | `al` | `0x1008f0`, `0xe68c0` (the notice's) |
| `0x102f70` stop | `owner::stop` | `eax` weapon, `ecx` barrel | none | none |
| `0x106280` owner test | `owner::owner_test` | `eax` weapon; stack: word out, byte out | `al` | `0xbae20` |
| `0x1061c0` owner link | `owner::owner_link` | `eax` weapon; stack: handle out, byte out | `al` | `0xbae20` |
| `0x105fa0` feedback | `owner::notify` | `ebx` weapon; stack: code | `eax` the feedback's | `0x166244`, `0xee680` |
| `0x103ce0` trigger fire | `fire::fire` | `ecx` weapon; stack: trigger | `eax` the notice's, else none | `0x1039a0`, `0xc86e0` |
| `0x103e60` barrel recover | `fire::recover` | `eax` weapon; stack: barrel | none | none |
| `0x103f60` barrel drain | `fire::drain` | stack: weapon, barrel | none | none |
| `0x105e80` ready | `ready::ready` (the reset `0x105be0` as the Rust kernel) | stack: object | `al` | `0x1caed0`, `0x1cb0d0`, `0x1c62f0`, `0x1c6470`, `0x1c6560`, `0x1cb5b0` (runs the entry `0x105dd0`), `0x1cb0a0` |
| `0x105be0` graph reset | `ready::reset` | `eax` object | `eax` the body | none |
| `0x105dd0` event sound (the callback `0x105e80` hands `0x1cb5b0`; the animation manager's event dispatch calls it through its hook) | `ready::sound` (frame `0x7c`, the marker record at `esp - 0x70`) | `ecx`; stack: object, frame, event | `eax` the start's, else the entry's | `0xb8d30`, `0x189060` |
| `0x10d4e0` detached | `detach::detached` | `edx` object | none | `0x176780` |
| `0x102540` barrel start | `start::start` | stack: object, barrel, deferred | `al` | `0x106030`, `0xd1210`, `0xb9dd0`, `0x11c120`, `0x105fa0`, `0x105a80` |
| `0x1027b0` inputs | `inputs::inputs` | `eax` trigger, `ecx` object; stack: three byte pointers | none | none (`_ftol2` is `fp::ftol`) |
| `0x102100` barrel gate | `gate::gate` | `eax` barrel; stack: object, two byte pointers | `al` | none |
| `0x102fb0` trigger step | `step::step` | stack: object, barrel word | none | `0xb7360`, `0x106030`, `0xd1210`, `0x105a80`, `0xa7cd0`, `0x105fa0`, `0x101fb0`, `0x1628f0`, `0xd0e60`, `0x101db0`, `0x1058b0`, `0xbfc30`, `0xc7100`, `0xd03e0`, `0xbadc0`, `0x17ca10`, `0x187510`, `0xc86e0`, `0x104030`, `0x101b10`, `0x101ec0`, `0xb8d30`, `0x176970`, `0x1039a0` (`floor` and `_ftol2` are `fp::floor` and `fp::ftol`) |
| `0xba7f0` overheat effect | `overheat::overheat` | stack: owner, three words | `eax` the sender's, all ones without an effect | `0x16d660`, `0x17b1d0`, `0x1c54b0` |
| `0xfdd50` magazine tick | `magazine::tick` (the notice `0xfdc70` and the finish `0x102c60` as the Rust kernels) | stack: object, magazine | `al` | `0xa7cd0`, `0x102b90`, `0x1008f0`, `0x105a80`, `0x102540`, `0x102cc0`, and the kernels' |
| `0xfdc70` magazine notice | `magazine::notice` | stack: object, magazine | `al` the action's, else 0 (the body's address above it) | `0xe68c0` (code 0 or 1 for the first hand, 10 or 11 for the second) |
| `0x102c60` magazine finish | `magazine::finish` | `eax` object, `esi` magazine; stack: flag byte | `eax` the installer's | `0x105fa0` (code 0, or 12 for slot state 3, none for state 4), `0x105a80` (selector 5) |
| `0x177260` effect restart | `sim_effects::bodies::restart` (`sim_effect_bodies::restart_entry`) | `edi` handle; stack: ending byte | none | the end's (`sim_effect_bodies`) |

Where no caller reads `eax` (the clears, the release, the dispatch, the stop, the recover and the drain) the differentials mask it. `0x103e60` and `0x103f60` take `floor` (`0x321099`) and `_ftol2` (`0x322b0c`) as `weapon_fire::fp` models them: a finite binary64 floors exactly, and the NaN and infinity path `0x324995` is a named panic. The `x87` sequences are `f64` arithmetic in retail's order under the game's 53-bit control word. The drain calls the barrel clear `0x103dd0` as the Rust kernel.

`0x102fb0` keeps its `0x1c60`-byte frame in guest memory (`S = entry esp - 0x1c70`): the callees get pointers into it (the marker record's two vectors copied to `S + 0x54` and `S + 0x60`, the marker buffer at `S + 0x70`), and retail's `eax` and `ecx` leftovers that the callees see (`ecx` the mode record's pointer with `cl` 1 at `0x1628f0`, `eax` the player array's high half with the curve's word at `0x17ca10`) are set as retail has them. Its pattern scan names the two loops retail would spin in (a mask with every cursor taken, counters that stay at zero) as panics.

`0xba7f0` copies a tenth of the body's record-list length (`+0x118`) into a `0x10`-byte buffer at `esp - 0x10`, the `1c54b0` call's `eax`; a longer copy runs over the return address and is a named panic. The heat's `_ftol2` (`0x322b0c`) in the weapon update is `fp::ftol` of the `f64` sum (`sim_weapon::heat_byte`), no longer a guest call.

`tests/fire_callees.rs`, `fire_start.rs`, `fire_more.rs`, `fire_step.rs` and `fire_magazine.rs` hold the differentials (the last four over seeded random worlds); the counters' `floor` and `_ftol2` are the lifted runtime's on the interpreter side. Where a Rust caller runs a kernel inline (the tick's notice and finish, `0x1023d0`'s notice, `0x105e80`'s reset), its differential leaves the callee unstubbed, so the lifted side runs the callee's body.

Of the weapon window's functions (`0xfd000` to `0x106450`), the four that only the Rust weapon modules called (`0xfdc70`, `0x102c60`, `0x105be0`, `0x105dd0`) are the entries above, their bodies left out of the lift. Two stay lifted for a lifted caller and are the kernels' only guest calls into the window: the heat cue `0x101db0` (`step::HEAT_CUE`; the lifted `0x101c80`, a callout of `sim_damage_appliers`, calls it) and the mode gate `0x106030` (`start::callee::MODE_GATE`, `ammo::callee::SOURCE_TEST`; the unit's lifted `0xcd7b0` calls it).

### The barrel fire `0x104150`

`WEAPON_FIRE` is a typed entry over `sim_objects::weapon_fire::barrel` (`sim_bridge::sim_weapon_fire::barrel_fire`; `tests/fire_barrel.rs`), `replaces_guest`. It is `1,198` instructions over a `0x1e98`-byte frame (four pushes more, `FRAME = 0x1ea8` below the entry `esp`); every local lies in guest memory at retail's address, since the callees are handed pointers into it, the marker buffer (up to `0x40` records of `0x70` bytes at `+2a8`) is read by index, and three flag bytes (`+11`, `+13`, `+25`) are written with `push esi` in flight before `101690`. The `xmm` registers that live across regions are `barrel::R`; the x87 runs on the `x87` model (`projectile_hit::fpu`).

| Region | Module | Does | Guest callees (the rest are `weapon_fire` kernels) |
|---|---|---|---|
| `104150..1042bf`, `1042bf..104457` | `barrel` | the barrel block and record, owner, in-hands, charge, mode flags; the markers, their mean position, the seed (`* 0x19660d + 0x3c6ef35f`), the shot record | `101b10`, `101ec0`, `b8d30` (its Rust port, `engine::sim_native::marker`, reached through the hook) |
| `104457..10494d` | `barrel::aim` | one projectile's point and direction, the unit's origin (`c8290`, `109e00`), the eye and clip (`cafc0`, `baf40`, `16a7c0`), the seat's aim (`106400`, `106320`, `1a4c00`) or the player's (`1fddd0`) | `baf40`, `16a7c0`, `1a4c00` |
| `10496c..104c12` | `barrel::error` | the aiming error of the one projectile the seed picks (two draws, `fsin`/`fcos` rotations) | none |
| `104c12..1053e2` | `barrel::spawn` | the projectile count, the placement, the counter, the aim lerp, the cone, the perpendicular axis, `1055b0`, the velocity, the object, `fa100`, the seat link's node point | `b7930`, `146320`, `b7b40`, `a7870`, `b8c00`, `141590`, `142570`, `b9dd0` |
| `1053e2..10554e` | `barrel::hit` | the damage record, outside mode 4 | `ba300`, `d66d0`, `d6c80` |
| `10556a..1055a9` | `barrel` | the shot's notice | `a7d50` |

The differentials stub the guest callees of one projectile with no unit (the marker's own point; `tests/fire_barrel.rs`), and of one projectile of a unit with a player and no seat link (`tests/fire_barrel_unit.rs`: the unit's shot origin and eye, the support velocity, the aim source), each with and without the aiming error and the cone; the seat's aim (`1a4c00`) and the seat link's node point are transcribed and not yet under a differential. `b7930` is `CREATURE_PROBE_PLACEMENT_NEW`, `b7b40` `CREATURE_PROBE_OBJECT_NEW`, `a7870` `SIM_ENROLL_OBJECT`, `d6c80` `DAMAGE_AREA_APPLY`.

Headroom: the marker buffer's capacity is one constant (`barrel::MARKERS`), the per-shot count is a word read from the record, and nothing sizes a pool.

## Projectile hit

The hit `0xfaa60` (`PROJECTILE_IMPACT`) is a typed entry over `sim_objects::projectile_hit` (`sim_bridge::sim_projectile_tree`; `tests/hit.rs`), the projectile step's callee on a collision. It is `1200` instructions in six regions, each a module of the kernel; every callee is a guest call with retail's registers and stack arguments (`Callout`), the frame is retail's (`ESP - 0x228`) and the x87 sequences run on the `x87` model in retail's order (`projectile_hit::fpu`).

| Entry | Kernel | In | Out | Guest callees |
|---|---|---|---|---|
| `0xfaa60` hit | `projectile_hit::hit` (frame `0x228`) | `eax` velocity; stack: object, record, position out, velocity argument, count; `ret 14` | the velocity, the point and the velocity argument | `0xfd4c0`, `0x188690`, `0x11ce20`, `0xfd7d0`, `0xfbfd0`, `0xfd560`, `0x184060`, `0x1201a0`, `0xa85c0`, `0x30bf0`, `0x146320`, `0xb9b90`, `0xfaa30`, `0xd6660`, `0xd7b80`, `0xbc190`, `0x188dd0`, `0x175fa0`, `0x189fe0`, `0x1763a0` |

| Region | Module | Does |
|---|---|---|
| `faa60`..`fac29` | `aim` | the velocity made a unit direction (the up vector for a zero velocity), and the strength, faded by the distance when the definition's `+bc` bit 4 is set |
| `fac29`..`fae83`, `fb192`..`fb2c1` | `damage` | the stun mark (modes 4 and 5, count 1); the damage packet (`d6660`, `bc190`, `d7b80`, `188690`), or in mode 4 the surface and the lift of the object hit; the second packet of a surface hit (`184060`) |
| `fae83`..`fb192` | `impact` | the surface row (`fd4c0`), the dot and the angle with their random spreads, whether the row accepts the hit, the row's response word and the first jump table `0xfbd04` that turns it into an effect id for `fd7d0` |
| `fb2c1`..`fb756` | `response` | the response by the word and the record's kind (a device is flipped, an object slows the velocity, words 4 and 5 reflect it, the rest set it to the sound vector), the cone and speed spread, the speed clamps and the body's flags, the intensity |
| `fb756`..`fbd00` | `effects` | the descriptor, the effect spawns, the sounds, the notice (`a85c0`) and the second jump table `0xfbd20` |

The two jump tables are the image's table bytes, kept as `TABLE_A` and `TABLE_B` (words `0..=6`; a word outside, taken as a signed 16-bit value compared as unsigned, does nothing); an address with no arm panics by name. `0xfd4c0` answers a row of `0xb4` bytes. The image's xmm registers hold constants across the callees (`faa30` and the others keep `xmm1` to `xmm5`), so the kernel uses the constants. The differential stubs every callee and runs each word of both tables for each record kind, plus the effect arrays, the acceptance ranges, the damage modes and the response's spreads and rest; `tests/hit.rs`.

Headroom: the response words, the effect arrays and the row are read through the table and the row's fields, so a longer table or a richer row is a field, not an offset; no pool size is in the kernel.


## Function values

The function value `0xbab40`, its import dispatcher, its export evaluator and change colours are typed entries marked `replaces_guest` (`sim_bridge::sim_function_values`, its `TYPED` row) over `sim_objects::functions::values`, one `Callout` host. Each keeps its callees as guest calls at the `esp` retail's own call has, and keeps in guest memory only the frame slots a callee writes through a pointer (and `ba8c0`'s active byte, the object's argument slot); the rest is Rust's.

| Entry | Kernel | Guest callouts left | Callers (call sites) |
|---|---|---|---|
| `0xbab40` value (stack: object, name, value out; `al`; `ret c`) | `values::value`: zero the out word and the result byte (the saved `ecx`'s top byte), the override, the built-in names (0 and "one" store 1.0, "zero" 0, the image's `cmp edi` words), the none handle, the import, each export of the name (`ba8c0`, or the library for a native export, flag bit 31), the parent's value (body `+4` bit 26, `+14`), else 0 | `0x10aac0`, `0x108d90`, `0xba8c0`, `0xbab40` (the parent) | `0xba8c0` and `0xbe8e0` (guest calls), and the guest's other callers through its hook |
| `0x108d90` import (stack: object, name; `ebx` value, `edi` active; `al`) | `values::import`: zero both outputs, then slot `+4c` of each level in the type's ancestry list (descriptor `+84`) until one answers; `xmm0` 0 when none does | the level imports through the type table (`0xbcc20`, `0xc6b90`, `0xde3b0`, `0xf6d10`, `0xff5f0`, `0xfbe70`, `0x106d70`, `0x11bd60`), each with retail's `eax`, `ecx`, `edx`, `ebx`, `esi`, `edi` and `xmm0` | `0xbab40`'s body (`0xbabdd`); `0xba8c0` calls it as a guest call, so `h1_script_builtins::flashlight`'s `before` on it runs |
| `0xba8c0` evaluate (`eax` record; stack: object, value out; `al`) | `values::evaluate`: the override, the input import, the function on the input or the game time (the handle hash on the x87 at 53 bits), the scale value, the threshold, the forced flag, the gate import, the clamp; `xmm0` the value stored | `0x10aac0`, `0x108d90` (input and gate), `0x13bb90`, `0xbab40` | `0xbab40`'s body (`0xbac37`) |
| `0xbe8e0` change colours (stack: object; `al`) | `values::change_colors`: per colour the base RGB, each permutation value with `0x131c20`'s interpolation at that weight, each scale value's multiply, the clamp | `0xbab40`, `0x131c20` (weight in `xmm5`) | `0xbc470`'s body (`0xbc52f`), `0xb7b40`'s (`0xb823a`) |

A type byte outside the table and a negative change colour size are gaps that log once; the size's gap answers no colours. `0xbab40` keeps `0x108d90` a guest call, so the Halo 1 hook on it runs. A native export (`NativeExports`) is answered by the Rust evaluator in `engine::sim_objects::functions::library` (`native_export`); one the evaluator declines is a gap that logs once, and `0xba8c0` answers it from its Halo 2 header. The same library answers the native render (`function_answer`, `function_value`) and the tick's every-tick exports (`library::tick`); nothing compares it with the guest. The entry answers `ecx` as retail's exit pops it: the entry's `ecx` with the result byte on top (`Ret::ecx`, which `hooks::entry` writes back).

The differential (`sim_function_values/tests.rs`) runs each lifted body alone against its entry over seeded worlds, every callee a stub (`bab40`'s parent call to its own entry too) whose answer and writes through its pointers are a function of the seed and what it reads, and compares the callee log (target, `esp`, the registers each reads, its stack words, `xmm5` for `131c20`), the answer, the bytes popped, `xmm0` where the entry leaves it, the out slots and the x87 stack. The differential compares `bab40`'s `ecx` too. A native export has no lifted oracle: `a_native_export_is_the_librarys_and_a_decline_calls_ba8c0` registers a test game and runs the entry alone, once with a library that does not load (the decline: a gap and the call of `0xba8c0`) and once over the image (the game's value stored, `al`, `xmm0` and `ecx`, no call). Not reached: a type byte outside the table, a negative change colour size, and a negative hash (the hash has sixteen bits, so retail's `fadd [45dbb8]` is never taken).

## Post-update shell and node matrices

The physics component's transform `0xbc5e0`, the node matrices `0xbd090`, its animate `0xbdb60`, the node-matrix notify `0xbe1d0`, the attachment refresh `0xbef30`, the component nodes `0x1d3920`, their node tree `0x1d3d20`, the animation layers `0xbd970` and the motion position `0xa98b0` and basis `0xa9940` are typed entries marked `replaces_guest` over `sim_objects::post_pose`, and so is the motion query `0xa9820`, unmarked (its lifted callers `0xa969e`, `0xa970c` and `0xa97ac` keep its body) (`sim_bridge::sim_post_pose`, in the `TYPED` row of that module; differential `sim_post_pose/tests.rs`). Each kernel transcribes its retail function over a `Callout` host (`sim_post_pose::Calls`): every callee is a guest call with the registers retail sets that the live-in table lists, made at the `ESP` retail's call has, and every pointer a callee is handed lies where retail's frame had it. The post update `0xbc820`, the object new `0xb7b40`, the pose request `0xbd610` and the tick-end pose builds reach them through their hooks.

| Entry | Kernel | In | Frame | Guest callees |
|---|---|---|---|---|
| `0xbc5e0` component transform | `component_transform::component_transform` | stack: object; `ret 4` | `0x68` (`0x60` at the settle) | `0x1d1c10`, `0x1d1ca0`, `0x1d4360`, `0xb91d0`, `0xb7430`, `0x1d09d0`, `0x1d0ad0`, `0xb7740`, `0x1d96d0` |
| `0xbd090` node matrices | `node_matrices::node_matrices` | stack: object; `ret 4` | `0xf8` | `0xe1670`, `0x1d3920`, `0xb8bd0`, `0x16d940`, `0xbf5a0`, `0xbfc90`, `0xbff10`, `0xbfe80`, `0xbfed0`, `0xbdb60`, `0xbfe20`, `0xb6780`, `0x1c6440`, `0xa98b0`, `0xa9940`, `0xbdc40`, `0x1421f0`, `0x142a60`, `0x1090d0` |
| `0xbdb60` animate | `animate::animate` | `eax` count, `ecx` mask, `edx` object; stack: skeleton, block, out; `ret c` | `0x10` (the saved registers) | `0x1daea0`, `0x1cd590`, `0xbd970`, `0x109050`, `0x1d9470`; `0x13e530` (the count trim) in the kernel |
| `0xbd970` layers | `layers::layers` | stack: object, skeleton, block, mask, count, out; `ret 18` (live-in: own none, deep and all `ecx`; the kernel reads none) | `0x38`, then `ebx ebp esi edi`; the channel at `S+28` | `0x1dd9d0`, `0x1cb410`, `0x1daea0`, `0x1c6560`, `0x1c6f60` (animation graph and channel), `0xbab40` (object functions), `0x373b6a` (`_CIfmod`, the CRT); the mode 0 frame's `mulss` under the entry's MXCSR and the mode 1 frame's `fild`, `fadd`, `fmul`, `fstp` on the `x87` model under the entry's control word (`Cx::x87_control`), their status word effects on the call that follows |
| `0x1d3920` component nodes | `component_nodes::component_nodes` | stack: record, mask, scale; `ret c` (live-in: own none, deep `ebx esi edi`) | `0x184` below the 16-aligned `ebp`, then `ebx esi edi` | the shapes' `+18` and the rigid bodies' `+34` (virtual, Havok), `0x1d08e0`, `0x142a60` (a Rust leaf in the installed hosts), `0x1d3d20` (its kernel in the installed hosts) |
| `0x1d3d20` node tree | `node_tree::node_tree` | `ecx` record; stack: node, mask, local, orientations, count; `ret 14` (no live-in row: only `1d3920` and itself call it; it reads `ecx`) | `0x80`, then `ebx ebp esi edi`; a child's call at `S-18`, the walk an explicit stack of retail's frames | `0x141590`, `0x141e10`, `0x142360` (math leaves, guest calls), `0x142a60` (a Rust leaf in the installed hosts) |
| `0xa9820` motion query | `motion::query` | `ecx` object; stack: record; `ret 4` (live-in: own and deep `ecx`, all `ecx ebx esi`) | `ebx`, then `esi` around the call | the record class's `+88` (virtual; `[[0x4cf784] + 4 + 4 * class]`, the simulation's entity types) |
| `0xa98b0` motion position | `motion::position` | `ecx` object, `esi` out; `ret` (live-in: own, deep and all `ecx esi`) | `0x28`, then `ebx`; the query runs in the kernel at `E-34` | as `0xa9820` |
| `0xa9940` motion basis | `motion::basis` | `ecx` object, `esi` up, `edi` forward; `ret` (live-in: own, deep and all `ecx esi edi`) | as `0xa98b0` | as `0xa9820` |
| `0xbe1d0` nodes notify | `nodes_notify::nodes_notify` | `eax` object; `ret` | `8` (the count local) | `0xb8c00`, `0x109140` |
| `0xbef30` attachments | `attachments::attachments` | stack: object, lights, lists, recurse, keep; `ret 14` | `0x10` | `0xb9ce0`, `0xc3220`, `0xc2d00`, `0xc1720`, `0xbef30` (the child) |

In the installed `0xbd090` the host (`Calls::pose`) answers some callees in Rust at the call, on guest memory, with the call's registers, its `esp` (the return address and arguments written there) and the guest's MXCSR at the entry (`Cx::mxcsr`, which `hooks::entry` sets; one that unmasks an exception keeps every callee a guest call, a gap): the root transform `0xbdc40`, the pose matrix `0x1421f0` and the composition `0x142a60` always (`sim_native::{root, pose_matrix, compose}`), and, while `impl.sim.pose-callees` is on, the six leaf ports of [pose-callees.md](../engine/pose-callees.md) (`0x16d940`, `0xe1670`, `0xa98b0`, `0xa9940`, `0x1c6440`, `0x1d3920`), a declining port making the guest call (but `0x1c6440` with the preload on, which runs `Calls::graph_element`: the element and preload in Rust, each cache request `0x1236f0` a guest call; and `0xa98b0` and `0xa9940` with a live motion record, which run `Calls::motion`: the motion kernel with the query `0xa9820` in Rust, the record class's `+88` a guest call).

At the loop entry the kernel asks the host's `Walk`: `engine::sim_anim::skeleton::walk` poses every node from node 1 in one pass ([skeleton-walk.md](../engine/skeleton-walk.md)), and only a declined walk runs the kernel's per-node loop, whose pose and composition calls are the same Rust leaves. No guest call is made per node.

The eight getters `0xb8bd0`, `0xbf5a0`, `0xbfc90`, `0xbff10`, `0xbfe80`, `0xbfed0`, `0xbfe20` and `0xb6780` run their kernels (`sim_objects::object_getters`, the ones their typed entries run) and the after-root dispatcher `0x1090d0` runs `object_update::type_after_root` over the dispatchers' host (`sim_object_update::Host::new`), its type slots guest calls. The component nodes `0x1d3920` run their kernel in place over `NestedCalls` where the leaf port declines (the node loop) or with the ports off: per node the shape's type call, `0x1d08e0`, the scale's `addss` under the host's MXCSR (`sim_core::det::Fp::modeled`; an unmasked exception is a gap) and, but for a rigid body's first node, the rigid body's transform call and the composition. The animate `0xbdb60` runs its kernel in place over `NestedCalls`, the type pose `0x109050` as `object_update::type_pose` and the count trim `0x13e530` (`animate::highest_bit`) in Rust; its saved registers are written where retail pushes them.

Per object the guest calls left are the animate's element `0x1daea0`, base pose `0x1cd590`, layers `0xbd970` and blend `0x1d9470` (`0x1daea0` and `0x1cd590` Rust bodies behind their hooks, `engine::sim_anim::manager::arm`; `0xbd970` the typed entry, `layers_entry`; `0x1d9470` lifted), the `+6c` and `+70` type slots that are not Rust, and a port's declined call. The typed `0xbdb60` alone (`animate_entry`, for the guest's other callers) runs the same kernel and host.

The kernel's dword copies are one memory access each (`Walk::copy`). A fault in a Rust callee or the walk is a gap that logs once, and the call goes to the callee's entry (the walk: the node-by-node loop).

`0xbef30` walks a sibling chain by rewriting its own object argument, as retail does, and calls itself through its hook for the child. A negative attachment count (`0xbef30`) and a node count whose mask clear would pass the frame (`0xbd090`) are named gaps.

The differential runs each lifted body alone on the IR interpreter against its entry over seeded worlds, every callee a stub on both sides, and compares the callouts (target, set registers, stack words), the bytes popped and the watched memory: the body's flags, the component record's flags, the static mask, the orientations, the sibling's argument slot and retail's frame above its saved registers. `bef30`'s check (`check_recursive`) stubs the call back to its own entry. `0xbd090` runs three ways: every callee stubbed on both sides (`the_typed_node_matrices_match_bd090`); as installed with the ports off, its Rust callees (the three leaves, the eight getters, `0x1090d0` with its slot a stub) and the walk against their lifted functions over the image's constants (`the_installed_node_matrices_with_rust_leaves_match_bd090`); and with the ports on, in a world where `0x16d940`, `0xe1670`, `0x1d3920`, `0xa98b0` and `0xa9940` take their calls (`the_installed_node_matrices_with_the_ports_on_match_bd090`). `0x1c6440`'s port is not reached there (`0xb6780` answers false); its own differential holds it. In both installed modes `0xbdb60` runs lifted on the lifted side and as its kernel on the typed side, its four guest callees and the `+6c` slot stubs. `0x1d3920` runs against its lifted body with its virtual calls, `0x1d08e0` and `0x1d3d20` stubs, the composition stubbed (`the_typed_component_nodes_match_1d3920`) and as its Rust leaf (`the_typed_component_nodes_with_the_rust_composition_and_node_tree_match_1d3920`, `0x1d3d20` as its kernel against its lifted body there), and `0x1d3d20` alone from node 0 (`the_typed_node_tree_matches_1d3d20`; its math leaves stubs, the composition its Rust leaf, the tree a parent-ordered one with matching child and sibling links), with `eax`, the masks, the node matrices, the frame's local matrix and saved registers compared. `0xa9820`, `0xa98b0` and `0xa9940` run against their lifted bodies (`the_typed_motion_query_matches_a9820`, `the_typed_motion_position_matches_a98b0`, `the_typed_motion_basis_matches_a9940`; the lifted `0xa98b0` and `0xa9940` run the lifted query) with the record class's `+88` a stub that writes the out record's flags and one word, and `eax`, the out records and the frame above the virtual call compared. `0xbd970` runs against its lifted body with every callee a stub, `_CIfmod` popping its two operands and answering a seeded `st(0)` (`the_typed_layers_match_bd970`, `lifted_diff::check_x87`: the x87 status word's flags and condition codes at each callout and the return compared besides the balanced stack and control word). `0xbdb60` alone runs twice, `0x109050` a stub on both sides (`the_typed_animate_matches_bdb60`) and as its kernel against its lifted body (`the_typed_animate_with_the_type_pose_in_rust_matches_bdb60`), with `eax`, the saved registers and the x87 and SSE state compared (`check_balanced`). The leaves run under the lifted CPU's MXCSR (`Calls::pose_under`); `the_installed_host_runs_under_the_entrys_mxcsr` holds `Calls::pose` to the entry's. Without the image, `a_rust_leaf_that_faults_is_a_gap`, `a_getter_that_faults_is_a_gap`, `a_walk_that_faults_declines` and `a_frame_that_faults_is_a_gap` hold each fault to a gap and the guest call, and `an_unmasked_mxcsr_makes_a_running_bd090s_leaves_guest_calls` runs `0xbd090` under an MXCSR that unmasks an exception: its root transform is a guest call. `hooks/tests/install.rs` (`an_async_body_sees_the_guests_mxcsr_and_answers_ecx`) holds `hooks::entry` to filling `Cx::mxcsr` and writing `Ret::ecx` back.

## Object creation

`b7b40` (`CREATURE_PROBE_OBJECT_NEW`) is a typed entry over `sim_objects::object_new` (`sim_bridge::sim_object_new`; `sim_object_new/tests.rs`), `replaces_guest`. The kernel is retail's body over a `Callout` host: 35 guest callees, each called with the registers retail holds there that its live-in row names, and at retail's `ESP`. The `0xb8`-byte frame is retail's and lies in guest memory (`F = E - b8`, `E` the entry `ESP`), since callees get pointers into it (`F+b` to `108a90`, `F+1c` and `F+18` to `bf9a0`, the animation record `F+28` to `1caed0`, `1cb0d0`, `1cb0a0`); the saved `ebx`, `ebp`, `esi`, `edi` sit at `F-4..F-10` from the instruction retail pushes them, and every call goes below the lowest.

| Entry | In | Out | Kernel | Guest calls |
|---|---|---|---|---|
| `0xb7b40` object new | stack: placement; `ret 4` | `eax` the handle, or none | `object_new::object_new` | `object_new::GUEST_CALLS` (below) |

| Region | Module | Does | Guest calls |
|---|---|---|---|
| `b7b40..b7be0` | `object_new` | the placement's fixup (unless `+18` bit 4), the definition, its type and descriptor, the model at `F+c`; the preparation for types 0, 1, 7, 11, 12; the allocation | `108a40`, `146bf0`, `bc280` |
| `b7be0..b7ed0` | `object_new::fill` | the header's new bit and type; the body's tag, identity (a fresh one from the creation counter for placement byte `+b` `ff`), vectors, `+4` flags and none fields; the attachments of a body with `+4` bit 0; the physics fields and `+b3` | `bf9a0`, `b9d20`, `bef30`, `b8b70` |
| `b7ed0..b8166` | `object_new::blocks` | the model's counts at `F+18..F+20`, its graph (`F+3`, the node blocks' switch), the eight block sizings, the tag check, the graph's record, the node block filled with none | `1caed0`, `1cb0d0` (twice), `1cb0a0`, `bc380` (eight), `1c3930`, `1cafc0`, `bc300` |
| `b8166..b8397` | `object_new::setup` | the type new (refused: `108bf0`, `bc300`, none), bit 17 saved, the placement's words, the radii into `+e4..+f0`, colours, animation, refresh, location, notices, wake, the definition's effect, bit 17 restored, the second delete | `108a90`, `108bf0`, `bc300`, `ba540`, `ba590`, `be240`, `d5b60`, `be8e0`, `ba3d0`, `bd020`, `bf510`, `b8600`, `be1d0`, `b7360`, `b8890`, `be690`, `108b80`, `176780`, `2e1e0`, `109390`, `b8820`, `b8540` |

Each body read after a callee goes through the header again (`[[objects] + 44] + [F+14] + 8`), as retail's does, so a callee that moves the body is followed. Two cases retail does not survive are named gaps that fail the creation with the result none: a definition type past the 13 descriptors at `0x468630` (before the allocation), and a negative node block size, whose `rep stosd` would run off the body (`F+b` set, `bc300`, as a failed block sizing). The radii compare is `comiss` against zero on `sim_objects::sse::Sse`; the MXCSR's sticky flags it would raise on a NaN radius are not carried to the next call.

The differential runs the lifted `b7b40` against the entry over 4000 seeded worlds with every callee a stub: the 13 types, the model and graph present or not, each block sizing failing in turn, the tag check and the type new refusing, the globals none, inactive or active, the location cached or not, the delete gate's paths, and a callee (`bf9a0` or `108a90`) moving the body to a second slot. It compares `eax`, the bytes popped, every callee's target, set registers and stack words, and the frame, argument slot, placement, header, both bodies and the creation counter; the same worlds run the typed side alone to hold each call to retail's `ESP` and to check that every one of the 35 callees is reached.

Every caller reaches the entry through the hook: the lifted guest callers and the Rust kernels that make it a guest call (`weapon_fire::barrel::spawn`, `sim_ai::spawn`, the creature probe in `game-rules`). `sim_object_new/tests.rs` runs the entry against the lifted `0xb7b40` through `lifted_diff`.

## Per-object updates and type dispatchers

The per-object updates and three type dispatchers are typed entries marked `replaces_guest` (`sim_bridge::sim_object_update`, its `TYPED` row), each over a kernel in `sim_objects::object_update` (`UpdateHost`). Each kernel transcribes its retail body: the same reads and writes in the same order, every callee a guest call with retail's registers, made below the bytes retail pushed so the callee starts at retail's `ESP` (`E` the entry's). `eax` is passed as retail holds it; `ecx` and `edx` are passed until a guest callee leaves its own there, then left as the CPU holds them, as retail does. Each entry returns retail's whole `eax`.

The tick's object rows run `pre` and `post` as Rust without these entries: rows 10, 12 and 13 are `World` rows whose host (`engine::tick_phases::object_walks::rows`) makes each kernel's callees as the row's callouts and runs the biped's and creature's post updates through the hosts this module registers (`register_unit_posts`; [object-update.md](../sim-objects/object-update.md), "The tick's object rows"). The entries serve the walks' ABI entries and the guest's other callers.

| Entry | Kernel | Guest callouts left | Frame below `E` (then the arguments and the return address) |
|---|---|---|---|
| `0xbc470` pre-update (stack: object; `al`; `ret 4`) | `pre`: the header's address over its argument slot; inactive (header bit 1 clear) answers 0, attached (bit 5) 1; header bit 2 cleared; the wake (body `+c0` bit 2), the replicated transform (mode `[[4e6948]+c]` 4 or 5 and `+d8` bit 0), the animation block's timers (`+12a` and the block's `+68` not none), the three updates, the children (first child `+10`, next sibling `+c`) as Rust, the component's step (`+b4`, `+c0` bit 6); the stun timer (`+b3`) counts down and answers 1, or with every callee's `al` 0 header bit 1 is cleared unless bit 2 is set | `0xbba20`, `0xa9570` (`eax` the object), `0x1cd4e0` (`esi` the block), `0x108c60`, `0xd5de0`, `0xbe8e0` (object), `0x1ced00` (`edi` the record `[[51e9b8]+44] + index * a0`) | `10`; a child entered at `E-18` |
| `0xbc820` post-update (stack: object; `ret 4`) | `post`: the component's transform (`+b4` not none); the node matrices, or for a machine header (kind 7) with a component, `+c0` bit 6 and the record's `+4` bit 15, the node mask at `E-20` cleared for `+114 / 52` bits and the component's nodes; `108cd0` as Rust; `+c0` bit 1 takes bit 2, bit 2 cleared; the bounds; the attachments (header bit 6 and the bounds' `al` 0); the children as Rust; the notify. `eax` is `be1d0`'s | `0xbc5e0`, `0xbd090`, `0xbdef0` (object), `0x1d3920(record, mask, 0)`, `0xbef30(object, 1, 1, 0, 0)`, `0xbe1d0` (`eax` the object) | `2c` (`30` at `1d3920`); `108cd0` entered at `E-30`, a child at `E-34` |
| `0x108cd0` type post update (`edi` object; `ret`) | `type_post_update`: slot `+44` of each ancestry level; `eax` the terminating entry's address | the slot `(object)`, `ecx` the level, `esi` its entry's address; `118b80` (creature) and `dd990` (biped) as Rust, entered at `E-c` | `4` |
| `0x109050` type pose (`ebx` object; stack: s0, s1, s2; `ret c`) | `type_pose`: slot `+6c` of each level, `s0` and `s1` read from the argument slots before each call | the slot `(object, s0, s1, s2)`, `ecx` `s0`, `edx` `s1`, `esi` the descriptor, `edi` the level's number; `112070` (biped, vehicle), `f0f50` (vehicle) and `107000` (machine, control, light fixture) as Rust, entered at `E-20` | `c` |
| `0x1090d0` type after-root (`ebx` object; stack: matrix; `ret 4`) | `type_after_root`: slot `+70` of each level | the slot `(object, matrix)`, `ecx` the level, `edx` the objects' data then the level's number, `esi` the number, `edi` the descriptor; `112dc0` (biped, vehicle) and `10a390` (scenery) as Rust, entered at `E-18` | `c` |

A dispatcher reads the type from body `+aa` (signed), the descriptor from `[468630 + 4 * type]` and the ancestry list at descriptor `+84` (null-terminated), and walks the list from memory, so `eax` and a mod's descriptors stay retail's. Per level with a slot it matches on the type as a `sim_objects::kind_state::Kind` and that level of the kind's retail ancestry (`object_update::rust_slot`): where the level's slot has a typed kernel in `sim-objects` and the descriptor holds that kernel's retail address, the kernel runs as Rust at the `ESP` retail's call gives the slot (the arguments written above it as retail pushes them, the return address word not written), its guest calls below its own frame from there; any other slot, a mod's function in a retail slot, and a type byte past the table stay the indirect guest call.

| Kind | `+44` (`108cd0`) | `+6c` (`109050`) | `+70` (`1090d0`) |
|---|---|---|---|
| biped | `bipd` `dd990`: Rust (`biped::post::update`, through `UpdateHost::biped_post_update` and `sim_biped::BipedCalls::nested`) | `unit` `112070`: Rust (`unit_slots::unit_pose`) | `unit` `112dc0`: Rust (`unit_slots::unit_after_root`) |
| vehicle | | `unit` `112070`: Rust (`unit_slots::unit_pose`); `vehi` `f0f50`: Rust (`poses_crate::vehicle_pose`) | `unit` `112dc0`: Rust (`unit_slots::unit_after_root`) |
| machine, control, light fixture | | `devi` `107000`: Rust (`poses_crate::device_pose`) | |
| scenery | | | `scen` `10a390`: Rust (`poses_crate::scenery_after_root`, `142a60` through `UpdateHost::compose`) |
| creature | `crea` `118b80`: Rust (`creature::post_update`, through `UpdateHost::creature_post_update` and `sim_creature::CreatureCalls::nested`) | | |
| weapon, equipment, garbage, projectile, sound scenery, crate | | | |

`dd990`'s kernel (`sim_objects::biped::post::update`) runs over `sim_biped::BipedCalls::nested`, its frames counted from the slot's entry, as the creature's do; `112070` and `112dc0` run over the dispatcher's `SlotCalls`, as the pose kernels do ("Unit pose and after-root slots"). `ebp` is the one register a call cannot set; retail's (the body, the header, `s2`, the matrix) reaches no callee, which saves it. A machine whose node bytes need more than the mask's eight dwords logs a gap and clears eight; retail's `rep stosd` would run into its own frame.

`bc470` and `bc820` have no installed entry: the tick's object rows run them as Rust and the lift prunes them; their ABI entries (`sim_object_update::{pre_entry, post_entry}`) are the differential's drivers. The walks' ABI entries (`sim_walks`' tests) call the two updates as guest calls, `bd090` calls `1090d0`, the guest's pose path calls `109050`; `108cd0`'s only live caller is `bc820`. The differential (`sim_object_update/tests.rs`) runs each lifted body against its entry over seeded worlds (an object tree under slot 1, so both sides recurse, the lifted side in the interpreter; header and body fields from the values the branches test; four descriptors of zero to three levels), every callee and slot a stub, and compares the callee log, all of `eax`, the bytes popped, the watched memory (headers, bodies, `bc470`'s argument slot, `bc820`'s node mask) and the lifted x87 stack; `the_dispatchers_match_over_each_kinds_retail_slots` runs each dispatcher over each kind's retail ancestry and slot functions (one in five swapped for a mod's), the Rust slots' lifted bodies in the interpreter against their kernels with their callees (`f0760`, `1c6f60`, `badc0`) and the guest slots stubbed, the unit kernels swapped for a mod's (their own differentials cover them); `sim_objects::object_update::tests` runs a biped through the three dispatchers and sees `112070`, `112dc0` and `dd990` reached as Rust in retail's order; `each_guest_call_starts_at_retails_esp` and `each_rust_slots_guest_call_starts_at_retails_esp` hold every call to the frames above, the children's and the Rust slots' included.

## Walk callouts

Seven of the walks' callouts are typed entries marked `replaces_guest` (`sim_bridge::sim_object_callouts`, its `TYPED` row), each over a kernel in `sim_objects::object_callouts`, read at its address in the retail image. Each guest call reserves the frame retail keeps below the entry's `ESP` (`E`), so the callee starts at retail's `ESP`; the frame words a callee reads through a pointer are written where retail keeps them, and each call sets the registers retail wrote since the last call that the callee may read.

| Entry | Kernel | Guest callouts left | Callee `ESP` |
|---|---|---|---|
| `0xa9570` replicated transform (`eax` object; `ret`) | `replicated_transform`: nothing unless body `+d8` bit 0 (`eax` the header index times 3); attached (`+14`) goes to `a9640`; else the record at `E-28` zeroed, filled, bit 0 and bit 1 run, either reports, and a zero first word (or neither bit) clears `+d8` bit 0 | `0xa9640` (`edi` object); `0xa9820(record)` (`ecx` object, `ebx` with `bl` 0, `esi` body); `0xa9a70` (`eax` object, `edx` record); `0xa9b40(record)` (`eax`, `edx`); `0xa99f0(record)` (`eax` object, `bl` whether bit 0 ran, `esi` body) | `E-34`; `E-3c`; `E-38`; `E-3c`; `E-3c` |
| `0x108a90` type new (`ebx` object, stack: a, b; `al`; `ret 8`) | `type_new`: the descriptor (`movsx` of body `+aa`) and its ancestry at `+84`; `al` starts 1 over the body's address | each type's slot `+2c` while `al` is 1: `(object, a, b)`, `eax` the result so far, `ecx` the slot, `edx` a, `ebx` object, `esi` the descriptor, `edi` the index | `E-1c` |
| `0xfd910` deferred fire (`ret`) | `deferred_fire`: the iterator at `E-10` (types 4, byte 2, word 0, handle none, `86868686` at `E-4`), each body it answers at `E-14` | `0xbaeb0(iterator)` (`eax`, then `edx`, the iterator); `0xfd980(handle)` (`eax` body, `ecx` handle) for body `+16c` bit 0 | `E-1c` |
| `0xbf380` collector (`ret`) | `collect`: `S = E - limits.collect_frame()` (`E-2a14` at retail's limits); the probe's two words at `E-4` (its return address) and `E-8` (the entry `ecx`) written, the probe `0x320560` itself no call; the mode (asked: 1 or 0; else 3 for a heap with at most `cccc` free or at most `66` free object slots, none for a phase-state word `+4` below `32`, else 2; the thresholds from `sim_objects::limits::LIMITS`, [object-update.md](../sim-objects/object-update.md), "Object limits"); the passes of `440578`, each asked of the gate `collect_gate` (`bf1c0`) as Rust, which leaves its return address `bf449` at `S-4` and, in mode 3, the pass (`edi`) at `S-8` | each pass's `pre(mode, S+214, size)` once and `main(mode, S+214, size, S+12, S+14, 200)`, `size` the limits' `collect_scratch` (`2800` at retail) while it sets `S+12`, with retail's `eax`, `ecx`, `edx`, `ebx`, `esi`, `edi` | `S-10`; `S-1c` |
| `0xbf1c0` collector gate (`eax` mode, `esi` done; `al`; `ret`) | `collect_gate`: mode 1 or below yes; mode 2 yes while the phase-state word `+4` is above `1e`; mode 3 yes while the heap's free space is below `19999` or the slots above the high water (`[objects+20] - [objects+38]`) below `cc`, the done byte set below `6666` or `33` (the limits' shares); `edi` pushed at `E-4` in mode 3 | none | |
| `0xbf240` collector root gather (stack: mode, scratch, size; `ret c`) | `collect_gather`: `[scratch]` zeroed; the phase state's root list (`[[0x4de2f4]+8]`, next at body `+1c`) walked, each body with no parent (`+14` none) appended at `scratch+4+4i`, on a client (`[[0x4e6948]+c]` 4) only with `+d4` none; stops once the count reaches `limits.slots` (retail's `cmp edi, 0x800` at `0xbf272`); `mode`, `size` unread; `eax` the last body read, or `[0x4de2f4]` for an empty list | none | |
| `0xbb050` spatial visit (stack: lists, types, location, centre, radius, out, capacity; `ax`; `ret 1c`) | `spatial_visit`: `S = E-430`; zero `lists` or `types` become none in their slots; the location's cluster, flooded when the radius is above `0.0` (at most `200` clusters at `S+30`); per cluster the lists walked, each reference of an asked type, unmarked this generation, whose bounds sphere reaches the query's (SSE in retail's order, which differs between the two lists) appended while fewer than `capacity` | `0x14a5b0(cluster, centre, radius, 200, S+30)` (`ebx` 0, `edi` centre); `0xb8940(cluster, S+18)` (`ebx` `S+20`); `0xb8a10(cluster, S+18)` (`ebx` `S+1c`) | `S-18`; `S-c`; `S-c` |

`0x108a90`'s slot calls and `0xbf380`'s passes go to addresses read from the descriptors and from `440578`, so the module's call list holds the ten fixed callees alone. A guest call cannot set `ebp`, which retail holds as `b` at the slot calls and as the mode at the collector's; the callees read their stack arguments. The SSE of `0xbb050` runs on `sim_objects::sse` under the game's MXCSR, which leaves the CPU's sticky flags as they were.

Their callers in the image: `0xa9570` the pre-update `0xbc470`; `0x108a90` `object_new` `0xb7b40`; `0xfd910` the post-physics walk `0xb7060` and finalize `0xb7150`; `0xbf380` finalize (a tail jump), `0xd5560`, the placement respawn `0xd5640`, `0x2036c0` and `0x2a0580`; `0xbb050` the area damage `0xd6c80`, the early-mover wake `0x109580`, the machine update `0x1152e0`, `0x119c10`, `0x11c5f0`, `0x150820`, the interaction search `0x151110`, `0x1ac610` and `0x2c0d60`.

The differential (`sim_object_callouts/tests.rs`) runs each lifted body against its entry over seeded worlds, every callee a stub (the slots and passes at the world's table addresses; the probe runs in the interpreter), and compares the callee log, `eax`, the bytes popped, the watched memory (the record, the iterator, the done bytes, the probe's words, the visit's frame words, marks, globals, `out` and argument slots, the phase state, body `+d8`) and the lifted x87 stack and MXCSR controls. Without the image each case still runs the typed entry over the memory it writes and holds every guest call to the `ESP` above.

## Physics component pool

`0x1cec30`, the physics component array's setup, is a typed entry marked `replaces_guest` (`sim_bridge::sim_physics_components`, its `TYPED` row; point `PHYSICS_COMPONENTS_INITIALIZE`) over `sim_objects::physics_components::initialize`, at `sim_objects::limits::PHYSICS_LIMITS` (`RETAIL`: 512 components). Its one guest call is the system allocator `0x11ca20` (`ecx` `[0x468758]`, the bytes on the stack, `ret 4`); `0x16b5f0` is `DatumArray::initialize_contiguous`. [havok-runtime.md](../sim-havok/havok-runtime.md), "The component pool", has the sequence, the limit and the differential (`sim_physics_components/tests.rs`).

## Marks readers

Five lifted readers of the object visit marks are typed entries marked `replaces_guest` in the walk callouts' row (`sim_bridge::sim_object_callouts`), over kernels in `sim_objects::mark_walks`. Each takes every mark from `sim_objects::marks::current()`, so a pool past 2,048 slots marks its own array ([object-update.md](../sim-objects/object-update.md), "Visit marks"); a slot past the marks is a gap and counts as marked.

| Entry | Kernel | Guest callouts left | Callee `ESP` |
|---|---|---|---|
| `0xbb430` cluster objects (stack: lists, count, clusters, capacity, out; `ax`; `ret 14`) | `cluster_objects`: a zero `lists` becomes none in its slot; the generation bumped, the in-use byte held; per cluster of the `i16` array, the collideable list (bit 0) then the other (bit 1), each unmarked object marked and appended while fewer than `capacity`, a full `out` ending the walk after the mark; no type or distance test; the frame words at `E-c..E-4` (index, `lists & 1`, cluster) written | none | |
| `0xbec70` mark object (`eax` object; `al`; `ret`) | `mark_object`: marks with the current generation (no bump); `al` 1 when it was not marked, the slot's high byte above | none | |
| `0x13c5a0` marker children (`esi` object, `eax` name, stack: a, b; `eax`; `ret 8`) | `marker_children`: one marker record at `E-70`; when it answers one, the generation bumped and the object's children (`+10`, then `+c`) visited, each unmarked one marked, and one whose `+18` node (sign-extended) is the record's first word detached and attached again | `0xb8d30(object, name, 1)` (`eax` name, `ecx` with `cl` 0, `ebx` `E-70`, `esi` object); `0xb9a90` (`ebx` the child, `eax` its slot, `ecx` its body, `edx` the generation's high half over the node, `esi`, `edi` the next child); `0xb8ee0(object, a, child)` (`eax` b, `ebx`, `esi`, `edi` as before) | `E-88`; `E-80`; `E-8c` |
| `0x1a54a0` aim candidates (stack: params, cluster, point, direction, a, candidates, b; `eax`; `ret 1c`) | `aim_candidates`: the range (largest of the params' floats 1, 3, 7) and the angle (0, 2, 6) at `S+4` and `S`, either not above zero answering 0; the angle's x87 `fsin` and `fcos` at `S+c` and `S+8`; the cone flood's clusters at `S+10`; `cluster_objects` (Rust) into `S+410`, capacity `aim_object_capacity` (retail's `0x800`, or the marks' slots of a larger pool); with the in-use byte held each player's unit's root parent, unmarked, marked and appended (a full list is a gap, the root left out; unreachable while the capacity covers the pool); then `0x1a56c0` per listed object until it answers `0x40` or more: `mark_walks::aim` runs it as Rust with an explicit work stack (a descent to an object's first child, then its siblings, as retail's recursion does; no allocation while no object has a child to descend into), every test between the guest calls (kind `1 << kind & 0x83`, header delete flag, body flag 0, a unit's camouflage `+2b0` below `1.0` (retail's `[45dbc0]`; the width factor `2.0` is `[45dc0c]`), the bound sphere against the cone in `mulss`/`addss` order) in Rust. `S` is `E - aim_frame(marks)` (`0x410 + 4 * capacity`, `E-2410` at retail's); the probe's stores (`E-4`, `E-8`) and `bb430`'s arguments are written; `0x16bc00` runs inline | `0x14a6d0(point, direction, range, sin, 0x200, S+10, 0)` (`edx` cluster, `xmm5` cos); `SHOULD_AIM_AT` `0x1a5910(object, a, candidates, out)` (`eax` `a`, `ecx` the out pointer, `esi` the direction) and `COMPUTE_TARGETS` `0x1a5c00(params, object, flags, point, direction, count, b)` (no register); `out` is the low byte of the level's `count` word at its `E+28` and `flags` the whole word, written (byte clear, high bytes the count the level was entered with) only before `1a5910`; no other word of `1a56c0`'s frame is written | `1a5910` at `E_d-28`, `1a5c00` at `E_d-34`, `E_0` the outermost level's entry (`E-2420-30`), `E_d` `0x44` lower per nested level |
| `0x14b6a0` players' BSP pass (`eax` `0x152340`'s; `ret`) | `players_bsp_switch`: with the player globals' pending switch (`+a4`) not none, its scenario record (`[[0x4e0350]+134] + 14 * switch`) gives the shift (point `+8` minus point `+6`, or other point `+0`); the generation bumped, the in-use byte held, each player's unit's root parent, unmarked, marked and moved by the shift; with more than one player, the record's `+a` and `+c` points nudged by `0x168f40` until it answers 0 and every other player placed; the pending switch none; every player's `+2a` word none, the slot walk `0x16bc00` inline. The locals at `T+13..T+48` (`T` is `E-4c`) are written | `0xb9dd0` (`eax` root, `esi` `T+20`); `0xb75a0(root, 0, 0)` (`eax` `T+20`, `ecx`, `edx` 0); `0x168f40(0x800005, T+2c, -1, -1)`; `0xdf5f0(T+1c, T+18)` (`eax` unit, `ecx` `T+2c`); `0x6b380` (`esi` `T+2c`); `0x1c7e70` (`eax` player, `edi` `[0x4686c4]`); `0x14e0f0(player, unit, T+20, T+3c or 0)`; `0x152340` | `T-4`; `T-10`; `T-14`; `T-c`; `T-4`; `T-4`; `T-14`; `T-4` |

No lifted code reads or writes the marks array. The differential (`sim_object_callouts/tests.rs`, `the_typed_cluster_objects_matches_bb430`, `the_typed_mark_object_matches_bec70`, `the_typed_marker_children_matches_13c5a0`, `the_typed_aim_candidates_matches_1a54a0`, `the_typed_players_bsp_switch_matches_14b6a0`) runs each lifted body against its entry at `Marks::RETAIL`; the unit tests in `sim_objects::mark_walks` run each kernel over a relocated array for 4,096 slots and hold `0x4e0300..0x4e0340` unchanged.

## Unit pose and after-root slots

The unit's slots `+6c` and `+70`, which bipeds and vehicles inherit, are typed kernels in `sim_objects::unit_slots`, transcribed from the disassembly, and typed entries marked `replaces_guest` in `sim_bridge::sim_poses_crate` (the same `TYPED` row as the other pose slots). The type dispatchers run them as Rust for a biped or vehicle whose unit level holds the retail address (`object_update::rust_slot`), and run the biped's post update `dd990` as Rust too, through `UpdateHost::biped_post_update` and `sim_biped::BipedCalls::nested`, whose frames count from the slot's entry. `E` is the entry's `ESP`, `A` is `E` less the frame; every local a callee reads through a pointer is written at retail's `A + x`.

| Entry | Kernel | Guest callouts left | Callee `ESP` |
|---|---|---|---|
| `0x112070` unit pose (stack: unit, s0, s1, s2; `ret 10`) | `unit_pose`: the scratch channel at `A+48`; the base, second and action channels (`U+9c`, `U+bc`, `U+dc`; `U` the part at body `+ [body+33e]`) and the overlays `U+104`, `U+108`; `U &= 9f`; the scale and three aim channels; the basis, side axis, two aim tracks with their x87 yaw and pitch, the blend and its step; the look track and its step; the seat overlays (`U+10c`, `U+110`). Run as Rust: `get_ratio` `0x1d9370` and `set_status` `0x1d9240` on the four interpolation states `U+80`, `U+88`, `U+8c`, `U+90` (`unit_slots::interpolation`), the channel reset `0x1c62f0`, `euler_angles2d_from_vector3d` `0x11df30` (`unit_slots::angles`, x87), `0x10ee20` (`unit_update::anim_leaves::block_done`), and the track lookups `0x1daf30`, `0x111590`, `0x1daea0` (`unit_slots::tracks`) | `0x1c6f60`, `0xc8fc0`, `0x10f890`, `0x1c6470`, `0x1cc150`, `0x1cb490`, `0x1c7200`, `0xb9fc0`, `0x1dd9d0` (the preload, only while `[510c20]` and `[510c21]` are set), `0x1c7100`, `0x1cb410` | `E-e4` less the arguments |
| `0x112dc0` unit after-root (stack: unit, matrix; `ret 8`) | `unit_after_root`: the parent at `U+28`, when `badc0` answers it, composes the matrix after its root node matrix (the parent's body `+ [body+116]`), `0x142a60` run as `sim_anim::skeleton::compose`; the parent's body read from the objects' data | `0xbadc0(eax parent; -1)` | `E-10` |

The register-level unit pose `sim_native::unit::run` is not installed. The differentials (`sim_poses_crate/tests.rs`) run each lifted body against its entry over seeded worlds, every guest callee a stub (the five `112070` runs as Rust run in the interpreter on the lifted side, over seeded interpolation states, curve coefficients and block channels), and compare the callee log, the bytes popped, the watched memory (the unit part, the body, `112070`'s frame above its saved registers, the composed matrix) and the lifted x87 stack; `each_unit_slot_call_starts_at_retails_esp` holds every call to the `ESP` above, and `sim_objects::object_update::tests` runs a biped through the three dispatchers and sees the three kernels reached as Rust in retail's order.

`0x146b30`, the Havok heap's reservation, is the module's second typed entry (point `HAVOK_HEAP_RESERVE`), at `PHYSICS_LIMITS.heap_pages` (`RETAIL`: `0x76` pages, `0x106470` bytes). Its guest calls are `VirtualAlloc` `0x3312cc` and, when no block comes back, `GetLastError` `0x2d1d3e`; [havok-step.md](../sim-havok/havok-step.md), "Page limit", has the sizes and the differential.

## Weld pass

The welding agents' process call `0x2fa2f0` (`HAVOK_WELD_CONTACTS`) is a typed entry marked `replaces_guest` (`sim_bridge::sim_physics`, `weld_step`) over the structural port `engine::sim_physics::weld::Weld`, which writes retail's frame and makes its guest calls at retail's `ESP`: `0x2e96a0`, `0x2f9c10`, `0x2f9e80`, `0x2f9ca0`, `0x302c70`, `0x302eb0`, the dispatcher slot `[0x461f0c]` and the shapes', agents' and memory system's virtuals. `0x301a40`, `0x2da730` and `0x2fa0d0` run inline in Rust. Its seven leaves are typed entries marked `replaces_guest` (`sim_bridge::sim_physics`, `leaf_step`) over `engine::sim_physics::weld_leaves`: `0x2da730` (`HAVOK_ROTATE`), `0x2f97e0` (`HAVOK_WELD_TEST`), `0x2f9b40` (`HAVOK_WELD_ASSIGN`), `0x2f9c10` (`HAVOK_WELD_ARRAY_NEW`), `0x2f9ca0` (`HAVOK_WELD_ARRAY_FREE`), `0x2f9e80` (`HAVOK_WELD_PUSH`) and `0x2fa0d0` (`HAVOK_WELD`). Their guest calls are the memory system's virtuals `[vt+0x14]`, `[vt+0x24]`, `[vt+0x28]` and the array growth `0x2d91d0`, each at retail's `ESP`. [havok-collide.md](../sim-havok/havok-collide.md), "The weld pass", has the record, the stale-bytes rule and the differential (`weld_leaves_differential.rs`).

## Unit animation requests

Unit animation functions outside `111650`'s own callees are typed kernels transcribed from the disassembly, entries marked `replaces_guest`; each answers every caller, lifted or Rust, through its hook. A callee with a kernel over the same host runs as Rust; the rest are guest calls at retail's `ESP` and registers.

| Entry | Kernel | Guest callouts left | Entry row |
|---|---|---|---|
| `0x10ff40` slot request (`ecx` slot; stack: unit, a, b, out, c, d; `al`; `ret 18`) | `unit_update::anim_request::slot_request`: the slot's name, channel name and request name from `[440918+4k]`, `[440938+4k]`, `[46fc30+4·[4408f8+4k]]`; the hold test (`1103a0` as its kernel, `c8fc0`, `e70b0`'s word at `S+12`, `e4050` for a biped), the request started on the block's copied channel (`S+28`), the names `600008c`/`600008e` stepped when that start is refused or the request held, the channels block's live channel `C+dc` against `D+108`, the notice `10f430` (its kernel), then the start on `C+dc` (bit 7 of `C+0`) or on the block | `0xc8fc0`, `0xe70b0`, `0xe4050`, `0x1c6390`, `0x1cbb50`, `0x1cbcb0`, at `E-48`; the kernels run under retail's call frames (`sim_objects::callout::inline_frame`: arguments, return address, pushes), so `1103a0`'s `c7070` is at `E-74` and `10f430`'s five at `E-7c`, as retail's | `sim_units::anim_leaves` |
| `0x114330` channel restart (`eax` unit; `ret`) | `anim_request::channel_restart`: the kept word `E-4` starts as the entry's `ecx`; with the graph `A+68`, `1dbc80` looks up `10000551` into it, and a found entry starts on `C+dc` (`1cb410`, `ebx` `803f`), a start clearing bit 7 of `C+0` | `0x1dbc80` (the entry's `ebx` passed on), `0x1cb410`, at `E-c` | `sim_units::anim_leaves` |
| `0xcd0c0` add weapon (stack: unit, weapon, mode; `al`; `ret c`) | `unit_update::weapon_add::add_weapon`: refused for a flagged weapon (`W+4` bit 7, `W+12c` bit 0) or by `cd6a0`; the mode's preparation (2 drops the held weapon; 5 to 7 test the weapon in slot `U+212` and both with `101640`, run as its kernel, 6 requesting action `13`; 3 and 4 swap against slot `U+213`, 4 then requesting action 9, swapping or acting); `cd7b0` fits it (its out pair in the unit's argument slot `E+4`, which then holds `cd620`'s slot), the weapon detached and attached, the slot stored in `U+216` or `U+217` with action 8 or `12`; the actor and the pickup told | `0xcd6a0`, `0xccff0`, `0xcbd50`, `0xe6900` (requests built at `E-40`, `E-20`), `0xcd7b0`, `0xcd4e0`, `0xe68c0`, `0xcbe60`, `0xcd620`, `0xb9a90`, `0xcea70`, `0xcdeb0`, `0x1520f0`, `0xa8a30`, at `E-60` | `sim_units::requests` |
| `0x10f430` notice (`eax` flags; stack: object, a1..a6; `al`; `ret 1c`) | `unit_update::anim_notice::notice`: flags `20` (the block name `A+7c` is `a4` or `a4` the probe `7000101`), `40` (the table `[468684+8k]` maps `a4` to it), `200` (a link at body `+13c`, not split screen); the start `1cd070` unless `a1` and `a4` are both the probe; the change (`A+70` against `a1`, else the byte `a6`) resets the channels and sets bit 1 of `C+0` to `1cc0a0`; the speed `1137b0` (Rust, `biped::notice::speed_of`; the change byte its flag, `a5` its floor) above `[45dbd8]` sets the rate unless bit 4 of `A+6c`; then `113410`. Writes `E-4`, `E+8` and `E+1c` as retail | `0x1cd070`, `0x113740`, `0x1cc0a0`, `0xba350`, `0x113410`, at `E-14`; `0x1137b0` as Rust under its call's arguments and return address | `sim_units::anim_leaves` |
| `0xc5740` camouflage switch (`eax` unit; stack: on; `ret 4`) | `unit_update::camo_switch::camo_set`: only a unit with a player (`+13c`) whose flag (`+88` of its `21c`-byte record) is 1, or in the campaign with the Envy skull; on: with no parent and mode `+2bc` 0, mode 1, the ticks `+2be` of `c5340` (Rust: the tick rate times `[45dc18]` times the difficulty's scale, `fistp`), flag bit 3 of `+134`, the rate `+2b8`, state 0, else state 2; off: from mode 1, mode 2, the ticks `[45dc00]` per tick (over `on` at `E+4`, `fistp` into `E-4`), bit 3 cleared, the rate, state 1. The state goes to `c5890` as Rust at retail's `E-14` | `0x189210`, at `E-28` | `sim_units::requests` |
| `0xc5890` state sound (`ax` state; `ret`) | `unit_update::camo_switch::state_sound`: the globals' sound `[[[4e034c]+134]+8·state+e8]`; not none, `189210` plays it (`eax` `4000095`, `edi` the words `-1`, sound, `[45dbc0]`, 0 at `E-10`, the caller's `ebx` and `esi`) | `0x189210`, at `E-14` | `sim_units::requests` |

The differentials run each lifted body against its entry over seeded worlds (`sim_units/tests/requests_diff.rs`, `crate::lifted_diff`), every guest callee a stub, and compare the callee log, `al`, the bytes popped, the x87 and MXCSR state and the watched memory.

## Biped leaves

Biped and item functions outside the biped update's own kernels are typed kernels over a callout host (`Callout`), transcribed from the disassembly, entries marked `replaces_guest` in `sim_units::biped_leaves`; each answers every caller, lifted or Rust, through its hook. The differentials are `sim_units/tests/requests_diff.rs` (`mod biped`, `mod item`).

| Entry | Kernel | Guest callouts left |
|---|---|---|
| `0xdf5f0` clearance (`eax` object, `ecx` out; stack: height, radius; `ret 8`) | `biped::clearance::clearance`: `out` the world position raised by the radius `D+270` unless bit 0 of `D+264`; `height` `D+268` to `D+26c` by the crouch `+2c4`, less half the radius (`[45dc0c]`), or 0 with bit 1 of `D+264`; `radius` `D+270` | `0xb9dd0` (`eax` object, `esi` out), at `E-10` |
| `0xe18d0` state fallback (`eax` object; stack: push; `ret 4`) | `biped::fallback::fallback`: with bit 29 of `+4`, the pose unwake (a parent at `+112`), the rate `3e88b439` and the notice `d000042` (`10f430` as Rust); the state byte `+34b` and the low bits of `+349` cleared; with `push` and the byte set again, the clearance (Rust) and `c5460` with half the radius, the velocity and, past `[45e230]`, `b75a0` when its level part normalises (`30bf0` as Rust) to exactly `[45dbd8]`; a byte that was 1 counts down `[[4e6948]+1130]` | `0xbfa40`, `0xba350`, `0xb9b90`, `0x1c3770`, `0xc5460`, `0xba1d0`, `0xb75a0`, at `E-28`; the notice, the clearance and `30bf0` run under retail's call frames, so the notice's calls are at `E-5c` and the clearance's at `E-44`, as retail's |
| `0xe6f90` state 4 finish (`eax` object; `ret`) | `biped::state_steps::state4_finish`: `ec0d0` asks `6000086` with `400000c`, then the movement block (body plus `+346`) clears `+4`, `+8` and the half word `+36`; `eax` the block | `0xec0d0` (`esi` object, the caller's `ebx` and `edi`), at `E-4` |
| `0xe5930` state timer (`eax` object; `ret`) | `biped::state_steps::state_timer`: the kind from `e5980`; 1 the state machine `1e54d0` on body `+3dc` with 1, 2 `e5750` by retail's tail jump (`Ret::tail`: the registers restored, `ESP` the entry's), any other `e5790` with `eax` the kind less 2 | `0xe5980`, `0xe5790` at `E-4`; `0x1e54d0` at `E-8`; `0xe5750` jumped to at `E` |
| `0xdf380` seat aim pull (`eax` object; stack: point, from, arg; `ret c`) | `biped::seat_aim::seat_aim`: with `D+228` above `D+224`, a weight from `from`'s height (`[4123ec]` at or below `[45dbcc]`; below 0, `[4123ec]` less the arc cosine of minus it, on the x87 model; else 0), less `D+224`, over the span, clamped to 0..1 and curved by `17ca10` in Rust (`seat_aim::curve`: table 5, its `eax` the last byte read); positive, on a unit with `+3c8` set, `point` moves toward the targets `+3cc`..`+3d4` (the first at least `D+238`) across `de080`'s basis by `D+22c`, `D+230`, `D+234`; frame words `E-28`..`E-4` as retail; answers the closing axis test `a74c0` in Rust (`seat_aim::axes`, with `a0190` and `a0200`; the entry call is pure and its answer dead, so it is left out) | `0x322bd8` (`st0`), `0xde080`, at `E-38` |
| `0x10b360` item upright (stack: item; `ret 4`) | `item::upright::upright`: an item with no parent, bit 7 of `+4` clear, bit 0 of `D+bc` and its scale `+84` off 1 by at least `[45dbdc]` (the x87 compare at 53 bits): the up `+7c` from `[4687b0]`, the forward `+70` crossed twice with it and normalised (`30bf0` as Rust; `[4687a8]` at a length of exactly `[45dbd8]`), then `b75a0` | `0xb75a0` (`eax` `+64`, `ecx` `+70`, `edx` `+7c`; item, `+28`, 0), at `E-10` |
| `0x10c850` drop reset (`ecx` item; `ret`) | `item::flags::drop_reset`: `b9b90` (`dl` 0), then `+13a` and bit 5 of `+12c` clear | `0xb9b90`, at `E-4` |
| `0x10cf50` held (`ecx` item; `al`; `ret`) | `item::flags::held`: bit 0 of `+12c` set and bit 1 clear; `eax` past `al` the entry's | none |
| `0x10ca00` first counted (stack: out; `al`; `ret 4`) | `item::flags::first_counted`: the iterator at `E-10` (mask `1c`, `E-4` `86868686`), `baeb0` until a body whose `+12e` is above 0, its handle (`E-8`) into `out` | `0xbaeb0`, at `E-18` |
| `0x10ccc0` flag refresh (`eax` item; `ret`) | `item::flags::refresh`: bit 3 of `+12c` is bit 0 with the object at `+154` holding a player (`+13c`); a type 2 item with bit 6 of `+16c` goes to `15e300` | `0x15e300`, at `E-c` |
| `0x10b010` item push (`esi` item, `xmm6` scale; stack: a, b; `ret 8`) | `item::push::push`: the velocity at `E-c` is the forward `+70` by `xmm6`, plus the forward crossed with the up `+7c` by `a`, plus the up by `b`; `b7740` sets it, `1c4b00` reads it back, and past `[45dbdc]` squared the item wakes (`b9b90`, `b7360`, `bba20`) | `0xb7740`, `0x1c4b00` at `E-14`, under the pushed `ebx` and `edi`; `0xb9b90`, `0xb7360`, `0xbba20` at `E-c` |
| `0xd8b50` recent damage decay (`edx` rates, `esi` count, `ebx` pending, `edi` sum; stack: flag; `al`; `ret 4`) | `damage::recent::recent`: a count of `ff` answers 0; else the count steps (at most `7f`), and the sum and the pending, when positive and the count has reached their delay (`rates+30`, `+38`, or `[45dc0c]` without rates, in ticks, `fistp` to nearest into `E-8`/`E-4`), lose one over their rate in ticks (`+34`, `+3c`), kept at least 0 (0 at once under `[45dbdc]`); the flag zeroes the sum, and both at 0 retire the count (`ff`); `al` 1 | none |
| `0x10ca80` item set unit (`eax` item; stack: unit; `ret 4`) | `item::set_unit::set_unit`: taken, the pose unwoken, `+12c` bits 0 and 2 and the holder `+154`, a moving item stopped (`b9d20`, `bef30`, `b8b70`), the timer cleared (`bb950`), the place none and `+2e` from `[4686c4]`, `10dad0`, `a7a60`, and a type 2 item's notice (`15e250`) and unit (`1060a0`); dropped, in the campaign the timer restarts for `[45dcfc]` seconds (its keep byte over `unit` at `E+4`), `+150` the tick, the holder none, `10dad0`, `a7870`, and a type 2 item's notice `15e460` (the old holder kept at `E-4`); both end in `10ccc0` (Rust, its `15e300` at retail's `E-2c`). The bots' pickup observer wraps the entry | `0xbfa40`, `0xb9d20`, `0xbef30`, `0xb8b70`, `0xbb950`, `0x10dad0`, `0xa7a60`, `0x15e250`, `0x1060a0`, `0x100f00`, `0xa7870`, `0x15e460`, at `E-1c` |
