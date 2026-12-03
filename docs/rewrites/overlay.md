# The overlay: what we run on top of the retail executable

Status: Built. The measurements are from one graph build; the state of each group is the code at the commit below.
Code: `scripts/sim-attribution/overlay_table.py` (the table), `crates/rewrites/sim-bridge/seam-ledger.toml` (seams), `crates/recompiler/analyze/src/prune.rs` (what is lifted), `crates/apps/boot/src/registration/profiles.rs` (`host_answers`), `crates/rewrites/engine/src/sim_tick.rs` (`SYSTEMS`). Tests: none for the page; the ledger is pinned by `seam_ratchet_does_not_grow`.
Switch: none.

Measured at: `47a6f42a8a` (2026-11-30). The function and byte counts come from the call graph built at 07:19 that day (`h2 graph`, [graph.md](../apps/cli/graph.md)); 324 commits landed after it, 90 of them in `sim-ai`. Gap, seam and line counts are read from the tree at the commit.

Every retail function is in one of five states. A function is **Rust** when a boot plan replaces its entry (the guest body is not the implementation), **hooked** when it is lifted and a Rust hook runs before, after or instead of its entry, **lifted** when the guest body is the implementation, **pruned** when nothing kept reaches it, and **host** when the host answers its entry (XDK, D3D, Bink, Live).

```text
Group                           by KB: █ Rust ▓ hooked ░ lifted · pruned ▒ host
AI                              █▓▓░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░    459 KB  Rust+hook  6.0%  pruned  1.1%
HaloScript                      █████████▓░░░░░░░░░░░░░░░░░░░░░░░░░░░░·░     66 KB  Rust+hook 26.6%  pruned  3.1%
Physics/Havok                   █▓░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░·    408 KB  Rust+hook  4.7%  pruned  2.0%
Animation                       █████████░░░░░··························    111 KB  Rust+hook 21.6%  pruned 65.3%
Objects/units/weapons/vehicles  ████████▓▓░░░░░░░░░░░░░░░░░░░░░░░░░░···░    436 KB  Rust+hook 26.6%  pruned  8.4%
Collision                       ████████████████████████████░░░░░░░░░░··     33 KB  Rust+hook 71.1%  pruned  4.0%
Effects                         █████▓░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░··░     95 KB  Rust+hook 16.8%  pruned  4.6%
Players/input/camera/FP         ██▓▓▓░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░··░    175 KB  Rust+hook 14.6%  pruned  4.2%
Game engine                     █▓▓▓░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░···     92 KB  Rust+hook  9.5%  pruned  7.0%
Network                         ▓░░░░░░░░░░░░░░░░░░░░·················▒▒    534 KB  Rust+hook  2.2%  pruned 42.3%
UI/HUD                          ▓▓░░░░░░░░░░░░░░░░░░░░░░░░░░░··········▒    370 KB  Rust+hook  4.7%  pruned 25.3%
Render front-end                ████▓░░░░░░░░░░░░░░░░░░░░░░░░░·········▒    454 KB  Rust+hook 10.4%  pruned 22.3%
Sound                           ██░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░······    193 KB  Rust+hook  5.8%  pruned 15.5%
Cache/tags/IO/pools/shell       ███▓▓▓░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░·     72 KB  Rust+hook 15.2%  pruned  2.2%
Maths/CRT/XDK                   ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░··    466 KB  Rust+hook  0.4%  pruned  5.5%
All                             ███▓░░░░░░░░░░░░░░░░░░░░░░░░░░░░░······▒  3,963 KB  Rust+hook  9.5%  pruned 15.7%
```

"Rust" counts retail functions retired, not the size of the Rust that replaces them: `crates/rewrites` holds about 705,000 lines (222,000 of them the register-level `engine`), and most typed Rust runs under a hook or a World row without retiring a guest entry (the AI port is 174 written functions, 16 hooked: [ai-boundary.md](sim-ai/ai-boundary.md)). Read the bars as "how much retail code no longer decides", and the per-group sections for what Rust does instead.

## The table

Functions / KB, from `scripts/sim-attribution/overlay_table.py`. The same rows, in the same group names, key the retail map, [engine-map](../retail/engine-map/README.md).

| Group | Rust | Hooked | Lifted | Pruned | Host | Total |
|---|---:|---:|---:|---:|---:|---:|
| AI | 21 / 9.0 | 33 / 19 | 1,375 / 426 | 22 / 4.9 | 0 | 1,451 / 459 |
| HaloScript | 208 / 16 | 16 / 2.0 | 484 / 47 | 9 / 2.0 | 0 | 717 / 66 |
| Physics/Havok | 16 / 8.6 | 11 / 11 | 1,809 / 381 | 27 / 8.0 | 0 | 1,863 / 408 |
| Animation | 98 / 24 | 0 | 67 / 15 | 69 / 72 | 0 | 234 / 111 |
| Objects/units/weapons/vehicles | 166 / 89 | 69 / 27 | 968 / 283 | 69 / 36 | 0 | 1,272 / 436 |
| Collision | 71 / 24 | 0 | 28 / 8.2 | 4 / 1.3 | 0 | 103 / 33 |
| Effects | 28 / 13 | 5 / 3.3 | 248 / 75 | 17 / 4.4 | 0 | 298 / 95 |
| Players/input/camera/FP | 18 / 10 | 29 / 15 | 615 / 142 | 33 / 7.3 | 0 | 695 / 175 |
| Game engine | 6 / 2.9 | 19 / 5.8 | 360 / 77 | 27 / 6.4 | 0 | 412 / 92 |
| Network | 3 / 0.5 | 26 / 11 | 1,396 / 266 | 1,114 / 226 | 188 / 30 | 2,727 / 534 |
| UI/HUD | 14 / 2.3 | 67 / 15 | 1,989 / 252 | 287 / 94 | 13 / 6.9 | 2,370 / 370 |
| Render front-end | 109 / 41 | 20 / 6.0 | 1,054 / 284 | 214 / 101 | 108 / 21 | 1,505 / 454 |
| Sound | 27 / 11 | 1 / 0.2 | 838 / 152 | 129 / 30 | 0 | 995 / 193 |
| Cache/tags/IO/pools/shell | 43 / 5.8 | 23 / 5.2 | 420 / 60 | 11 / 1.6 | 0 | 497 / 72 |
| Maths/CRT/XDK | 3 / 0.7 | 9 / 1.0 | 3,397 / 437 | 92 / 26 | 7 / 1.3 | 3,508 / 466 |
| **All** | **831 / 257** | **328 / 121** | **15,048 / 2,904** | **2,124 / 621** | **316 / 59** | **18,647 / 3,963** |

Sizes are function bytes (the sum of each function's own length), so they are smaller than the address spans in [lifted-to-rust-map.md](sim-bridge/lifted-to-rust-map.md). The group of an address is the owner map's window (`scripts/sim-attribution/owner_map.py`) with `ai.hs` (the script builtins) counted as HaloScript; objects, units, weapons, vehicles, devices, damage, lights and models are one group, and XOnline, XNet, Bink, DirectSound, WMA, D3D8 and XPP sit in the group of their window (Network, UI/HUD, Sound, Render front-end).

## The picture

Rust crates on the left, lifted groups on the right. A solid arrow is Rust calling lifted code (a declared guest callee). A dashed arrow is lifted code reaching Rust (a replaced entry or a hook). Group colour is the larger of its Rust-plus-hook share and its pruned share.

```mermaid
flowchart LR
  subgraph Rust["Rust (crates/rewrites)"]
    world["sim-world: stores, schedule, save, rng"]
    ai["sim-ai"]
    script["sim-script + engine::hs_runtime"]
    obj["sim-objects + engine::sim_objects"]
    hav["sim-havok + engine::havok_*"]
    anim["sim-anim + engine::sim_anim"]
    coll["sim-collision"]
    fx["sim-effects"]
    pl["sim-players + sim_seats"]
    game["sim-game + game_seam"]
    net["sim-net + net_world"]
    snd["sim-sound"]
    rnd["native-render, render-bridge, scene-extract"]
    ui["ui-prim, hud-kit-core, ui_kit"]
  end
  subgraph Lifted["Retail code (lifted unless marked)"]
    gAI["AI"]
    gHS["HaloScript"]
    gOBJ["Objects, units, weapons, vehicles"]
    gHAV["Physics/Havok"]
    gANI["Animation"]
    gCOL["Collision"]
    gFX["Effects"]
    gPL["Players, input, camera, FP"]
    gGE["Game engine"]
    gNET["Network"]
    gUI["UI/HUD"]
    gRND["Render front-end"]
    gSND["Sound"]
    gCACHE["Cache, tags, IO, pools, shell"]
    gXDK["Maths, CRT, XDK"]
  end
  world --> gCACHE
  ai --> gAI
  ai -.-> gAI
  script -.-> gHS
  script --> gOBJ
  obj --> gOBJ
  obj -.-> gOBJ
  hav --> gHAV
  hav -.-> gHAV
  anim -.-> gANI
  coll -.-> gCOL
  fx --> gFX
  pl --> gPL
  game --> gGE
  net -.-> gNET
  snd -.-> gSND
  rnd -.-> gRND
  ui -.-> gUI
  gOBJ -.-> coll
  gAI -.-> obj
  gUI -.-> ui
  gXDK -.-> host["host: xapi, bink-hle, live-hle, d3d answers"]
  gNET -.-> host
  gRND -.-> host
  classDef rust fill:#2e7d32,color:#fff
  classDef mixed fill:#f9a825,color:#000
  classDef lifted fill:#9e9e9e,color:#000
  classDef pruned fill:#1565c0,color:#fff
  class world,ai,script,obj,hav,anim,coll,fx,pl,game,net,snd,rnd,ui rust
  class gCOL,gHS,gOBJ mixed
  class gANI,gNET,gUI,gRND pruned
  class gAI,gHAV,gFX,gPL,gGE,gSND,gCACHE,gXDK lifted
  class host pruned
```

Yellow groups retire at least a quarter of their bytes to Rust. Blue groups lose the larger share to the prune (the library sections of the network, Bink, and the animation and render ranges Rust now owns end to end).

## The seams

Six mechanisms join Rust and lifted code. Counts are the graph's `owners` rows (every boot plan, every default switch) and the ledger.

| Mechanism | Direction | What happens | Count | Registered in |
|---|---|---|---:|---|
| Replaced entry (`implement`, `replaces_guest_at`) | lifted to Rust | a call to the entry runs Rust; the guest body is dropped when nothing else reaches it | 878 owners (557 + 321) | `sim-bridge` (258 sites), `render-bridge` (99), `sim-ai` (50) |
| Hook (`before`, `after`, `observe_*`) | lifted to Rust | Rust runs around the lifted body, which still runs | 594 owners | the same crates; named points in `guest_layout::points` |
| `World` row | schedule to Rust | the tick calls a typed body over the stores; no guest frame | 18 of 27 rows of `SYSTEMS` | `engine::sim_tick::SYSTEMS`, `*_seam` modules |
| `Port` and `Guest` row | schedule to Rust or lifted | Rust over guest memory (6 rows), or the lifted walk itself (3 rows: the object walks before and after physics, and finalise) | 9 rows | `SYSTEMS` |
| Callout (declared guest callee) | Rust to lifted | a `World` row or a port builds the callee's register and stack frame by hand | 1,698 owners; 1,234 callout lines in the ledger | `Builder::calls_guest*`, `Callee` tables |
| Shared memory | both | records live at retail addresses; a row imports and scatters the stores it names | 25 port and 10 guest row lines | `seam-ledger.toml`, `Host::scatter` and `gather` |
| Host answer | lifted to host | a library entry or data word is answered by an override | 251 entries and 67 data words | `boot::registration::host_answers` |

The ledger's callout lines per store (`[callout_rows]`): objects 403, rng 339, AI 327, physics 32, players 62, game 22, seats 16, effects 3, lights 2; anim, sound, scripts, ext and input are 0 in all three tables. Callout lines are the crash class: a wrong register in a hand-built frame corrupts a record some ticks later ([lifted-to-rust-map.md](sim-bridge/lifted-to-rust-map.md), "Why seams come first").

Gaps are `logging::gap!` sites: the run logs once and carries on (`H2_GAPS=panic` stops in tests). 154 sites across `crates/rewrites`, none outside it:

| Crate | Sites |
|---|---:|
| `engine` | 94 |
| `sim-ai` | 29 |
| `sim-bridge` | 15 |
| `sim-effects` | 14 |
| `sim-objects`, `native-render` | 1 each |

## Groups

Each section: what Rust owns, what is still lifted, the seams, the gaps. Crate line counts are Rust source lines at the commit.

### AI

| | |
|---|---|
| Rust owns | `sim-ai` (51,000 lines): the update frame, actors, perception, targeting scoring, clumps, path references and build, firing positions. The `ai` row (`engine::ai_update::row`) is a `World` row |
| Still lifted | 1,375 functions, 426 KB: behaviours, aim and fire, movement, squads, orders, swarms, command scripts, dialogue, path search. The boundary is "senses and routes in Rust, how it decides retail" ([ai-boundary.md](sim-ai/ai-boundary.md)) |
| Pruned | 22 functions, 4.9 KB |
| Seams | `World` row to guest: 327 ledger callout lines, the `sim_ai::x` wrappers (`engine::ai_update::callees::TABLE`); the level lookups move no store and the getters (an object's position and type, an actor's tag elements) write none. Lifted to Rust: entries such as target scoring are replaced. Script builtins and the UI call AI entries (HaloScript, UI/HUD). Shared memory: both sides read and write the same guest records |
| Gaps | 30 (`sim-ai` 29, `ai_update/row.rs` 1) |

### HaloScript

| | |
|---|---|
| Rust owns | the interpreter: `sim_script::ScriptRuntime` over `crates/formats/hs`, natives as bodies over area host traits (`sim-script`, 5,500 lines), `engine::hs_runtime` (7,300 lines). 208 builtin entries are replaced |
| Still lifted | 484 functions, 47 KB: the builtins without a Rust body and the console evaluators. A builtin with no body is a named panic |
| Pruned | 9 functions, 2.0 KB |
| Seams | the scheduler is a `Port` row (`script_scheduler`) over guest memory; natives reach objects, units and AI through `GuestHost` pool walks (shared memory) and, for the stores with a typed API, typed calls. The runtime mirrors its state to the world's `hs` record. Ledger: scripts 0 |
| Gaps | 67 (`hs_runtime/host/unit_enter.rs` 28, `unit_actions.rs` 28, `leaves.rs` 9, `host.rs` and `builtins.rs` 1 each) |

### Physics/Havok

| | |
|---|---|
| Rust owns | `sim-havok` (22,000 lines): the heap (bytes at retail addresses), step, collide, solve, agents, convex and GJK; `engine::havok_*` (shell, bracket, pressure, eviction, rebuild, teardown) and `sim_physics` (9,000 lines). The step's shell is a `World` row (`havok_step`) |
| Still lifted | 1,809 functions, 381 KB: the library's vtable classes (every agent, shape and motion is a vtable) and the glue (world set-up, object bodies, biped and character, Halo shapes) |
| Pruned | 27 functions, 8.0 KB |
| Seams | `World` row to guest: ledger physics 32 callout lines, 3 port and 2 guest row lines. The heap stays guest bytes, ported bit for bit (shared memory). Lifted object code calls the glue (objects to physics) |
| Gaps | 17 (`havok_agent.rs` 10, `havok_array.rs` 4, teardown, shell and evict 1 each) |

### Animation

| | |
|---|---|
| Rust owns | `sim-anim` (5,200 lines: codecs, sampling, graph, channels, markers, skeleton) and `engine::sim_anim` with `animation_manager` (about 17,000 lines of register-level ports). 98 entries are replaced |
| Still lifted | 67 functions, 15 KB: cache datum services, the allocator, clock and wait services |
| Pruned | 69 functions, 72 KB (65% of the group) |
| Seams | typed entries replace the manager, graph search and transition install; the object and first-person code call into them (dashed arrows from Objects and Players). The ledger has anim at 0 in all three tables |
| Gaps | 1 (`sim_anim/manager/graph.rs`) |

### Objects/units/weapons/vehicles

| | |
|---|---|
| Rust owns | `sim-objects` (59,000 lines: core, walks, damage, lights, markers, functions, kinds for biped, projectile, weapon, creature, device, scenery, item), `engine::sim_objects` (17,000 lines of register-level ports), `sim_native` (7,000), `lights_seam`, `lifecycle_objects`. The `lights` row is a `World` row; the four object lifecycle slots are Rust over the table. 166 entries replaced, 69 hooked |
| Still lifted | 968 functions, 283 KB: most unit, vehicle and device bodies. The three walks (`objects_before_physics`, `objects_after_physics`, `objects_final`) are the only `Guest` rows of the tick |
| Pruned | 69 functions, 36 KB |
| Seams | the hub: 403 ledger callout lines (the largest), 3 port and 3 guest row lines. Lifted AI, script and player code call object entries (replaced or hooked); `World` rows call lifted object leaves. Shared memory: the objects table is scattered and gathered at row seams |
| Gaps | 2 (`sim-objects` 1, `engine::sim_objects/transform.rs` 1) |

### Collision

| | |
|---|---|
| Rust owns | `sim-collision` (32,000 lines: BSP, MOPP, queries, clusters) with the `collision` module of `sim_native`. 71 entries replaced; no store (the data is static) |
| Still lifted | 28 functions, 8.2 KB: conservative roots (vtable words, scan entries inside replaced bodies) and the two MOPP walks under Havok |
| Pruned | 4 functions, 1.3 KB |
| Seams | replaced entries only: the object, AI, player and effects code reach Rust through the replaced query entries. No ledger line |
| Gaps | 3 (`sim-bridge/src/sim_native.rs`: a collision entry declined) |

### Effects

| | |
|---|---|
| Rust owns | `sim-effects` (11,400 lines: tree, attachment, bodies, lifecycle, particles, safety queries), `engine::effects_seam`, `particle_walk` and `particle_emission`. The `effects` row is a `World` row. 28 replaced, 5 hooked. Decals are drawn on the GPU from effect events |
| Still lifted | 248 functions, 75 KB: part creation, emitters, the function evaluator shared with objects and lights |
| Pruned | 17 functions, 4.4 KB |
| Seams | `World` row to guest: ledger effects 3 callout lines, 2 port and 1 guest row lines. The objects' update calls effect entries |
| Gaps | 14 (`sim-effects`: particle walk 5, shape 3, emitter 2, others 4) |

### Players/input/camera/FP

| | |
|---|---|
| Rust owns | `sim-players` (7,700 lines: store, system, apply, membership, leaving, seats), `engine::players_seam`, `players_phases`, `sim_seats` (11,000 lines: first person, shake, camera). `World` rows: `players_before`, `input_random`, `players_after`, `first_person`, `screen_shake_players`. `crates/platform/input` is the host side. 18 replaced, 29 hooked |
| Still lifted | 615 functions, 142 KB: control, aim assist, the director and observer, profile and controller code |
| Pruned | 33 functions, 7.3 KB |
| Seams | `World` rows to guest: players 62 and seats 16 ledger callout lines; the record envelope (`engine::envelope`) applies `TickInput` and runs the player-set change. The network and UI code call player entries. Input is 0 in the ledger |
| Gaps | 4 (`envelope.rs`: the leave path's notice, announcement and event flush) |

### Game engine

| | |
|---|---|
| Rust owns | `sim-game` (3,700 lines: clock, rounds, results, timers, save policy), `engine::game_seam` (3,900) and `game_shared` (1,500), the rules host (`crates/extensions/game`). Seven `World` rows and one `Port` row (`game_engine`). 6 replaced, 19 hooked |
| Still lifted | 360 functions, 77 KB: retail modes and the engine's rule slots. Modes are `.rules` scripts, so these are deleted rather than ported |
| Pruned | 27 functions, 6.4 KB |
| Seams | game 22 callout lines, 4 port and 1 guest row lines: the round leaves, the engine's state virtual and retail's save |
| Gaps | 0 |

### Network

| | |
|---|---|
| Rust owns | `sim-net` (10,900 lines: pure kernels for defaults, relevance, priority, packet rate, the control client) and the layer over the stores, `sim-bridge::net_world`. Sessions, parties and matchmaking are `crates/live`; co-op is `crates/extensions/lockstep`. 3 replaced, 26 hooked |
| Still lifted | 1,396 functions, 266 KB: session, transport and replication. The lifted server still carries multiplayer ([netcode-options.md](../live/netcode-options.md)) |
| Pruned | 1,114 functions, 226 KB: the XOnline and XNet sections (1,295 functions, 254 KB across the section) are cut |
| Host | 188 entries and data words answered by `live-hle` |
| Seams | hooks on `SIM_UPDATE_APPLY` and the update record; objects and players call the dirty-marking entries; the menus call session entries (221 per the older map). No ledger line |
| Gaps | 12 (`net_world.rs` 3, `net_world/units.rs` 5, `net_world/receive.rs` 4) |

### UI/HUD

| | |
|---|---|
| Rust owns | `ui-prim` (2,800), `hud-kit-core` (15,800), `ui_kit` from content packages (screens are data), `engine::hud_effects`, `hud_sensor`, `ui_model`, `ui_backdrop`. The HUD tick is the `hud` `World` row. 14 replaced, 67 hooked |
| Still lifted | 1,989 functions, 252 KB: screen and widget classes (671 indirect sites). A screen's behaviour is a hook on a named point |
| Pruned | 287 functions, 94 KB: the Bink section (255 functions, 82 KB) |
| Host | 13 Bink entries answered by `bink-hle` |
| Seams | 172 named points, mostly mid-function row and text sites: hooks (lifted to Rust). UI code calls AI, network and game entries |
| Gaps | 0 |

### Render front-end

| | |
|---|---|
| Rust owns | `native-render` (90,600 lines, the stages), `render-bridge` (56,800, the hooks into the guest frame), `scene-extract` (22,900), `frame-scene` (10,000), `engine::render` and `render_loop` (16,000). 109 replaced, 20 hooked, 14 `render_row` owners |
| Still lifted | 1,054 functions, 284 KB: shared helpers the sim, AI and network call, and the D3D8 and XPP sections (484 functions, 89 KB, which the host does not yet answer wholesale) |
| Pruned | 214 functions, 101 KB |
| Host | 108 D3D entries answered by `render_bridge::guest_entries` |
| Seams | replaced frame entries (lifted to Rust); `scene-extract` reads `&World` and guest memory into a `FrameScene`. [The holders note](notes/2026-11-29-render-front-end-holders.md) lists what holds the range |
| Gaps | 3 (`native-render/gpu.rs` 1, `engine::sim_lightmap` 2) |

### Sound

| | |
|---|---|
| Rust owns | `sim-sound` (6,300 lines: instances, loops, starts, chooser, ambience, spatial, history), the sound-history and class phases (`engine::tick_phases`), `crates/platform/audio`. 27 replaced. `Sounds` is a Rust store |
| Still lifted | 838 functions, 152 KB: the sound cache, streaming, the channel driver, DirectSound (467 functions, 46 KB) and the WMA decoder (141 functions, 49 KB) |
| Pruned | 129 functions, 30 KB |
| Seams | the sound store is 0 in all three ledger tables. Script natives, the shell and the UI call sound entries |
| Gaps | 0 |

### Cache/tags/IO/pools/shell

| | |
|---|---|
| Rust owns | `sim-world` (4,100 lines: `Pool`, schedule, save, hash, rng), `sim-tags` (3,600), `sim-state` (1,600), `crates/formats/map` and the asset store, `boot`'s lifecycle table (`engine::lifecycle`). 43 replaced, 23 hooked |
| Still lifted | 420 functions, 60 KB: texture and geometry caches, resource prediction, async IO, the game state arena and checkpoints |
| Pruned | 11 functions, 1.6 KB |
| Seams | every port reads tags through guest memory (shared memory); lifecycle slots are `Slot::Native` where the store is Rust. UI, render and the shell call the cache entries |
| Gaps | 1 (`engine::lifecycle`: a Rust slot with no store access) |

### Maths/CRT/XDK

| | |
|---|---|
| Rust owns | `sim-core` (3,400 lines: exact lanes, x87 transcendentals) where a port needs retail's operation order. 3 replaced, 9 hooked |
| Still lifted | 3,397 functions, 437 KB: the CRT, XAPI, XHV and unidentified XDK code. Across the XDK range (`0x2d0000` to `0x379c60` in the owner map) 4,402 functions, 632 KB are lifted and 102 functions, 29 KB pruned |
| Pruned | 92 functions, 26 KB |
| Host | 7 entries (`xapi`: input, memory unit and device statics) |
| Seams | host answers only (lifted to host); the maths helpers are called by objects and players |
| Gaps | 0 |

## Rules and limits

- A group is a window of the owner map; a window holds neighbours' functions, and a port names its functions from the call graph.
- Pruned is a build fact, not a deletion: a pruned function can never run quietly, because the run stops and names it ([lift-pruning.md](../recompiler/emit/lift-pruning.md)).
- The page states what runs. What is next, by group and cost, is [lifted-to-rust-map.md](sim-bridge/lifted-to-rust-map.md).

## Evidence

| Fact | Label | Source |
|---|---|---|
| Per-group function and byte counts, the owner counts, the seam mechanism counts | **Run** | `python3 scripts/sim-attribution/overlay_table.py` over `~/Library/Caches/h2recomp/graph/h2.db` (built 2026-11-30 07:19, 18,647 functions) |
| Row kinds of the tick (18 `World`, 6 `Port`, 3 `Guest`) | **Code** | `engine::sim_tick::SYSTEMS` |
| Ledger lines | **Code** | `crates/rewrites/sim-bridge/seam-ledger.toml` |
| Gap sites | **Code** | `rg -c 'gap!\(' -g '*.rs' crates/rewrites`, mapped to groups by module |
| Rust line counts | **Code** | `find <crate> -name '*.rs' \| xargs cat \| wc -l` |

## Not verified

- The graph predates 324 commits, mostly `sim-ai` ports, so AI's Rust and hooked counts are low by the entries those lanes replaced after 07:19. Rebuild with `h2 graph build` and rerun the script.
- Group membership at window edges follows the owner map's confidence (H, M, L); a function near a boundary can sit in the neighbour.
- Gap sites are grouped by module path, so `sim_lightmap` (lighting) is under Render front-end and the `envelope` leave path under Players.

## Related

[lifted-to-rust-map.md](sim-bridge/lifted-to-rust-map.md), [sim-rewrite.md](sim-rewrite.md), [lift-pruning.md](../recompiler/emit/lift-pruning.md), [graph.md](../apps/cli/graph.md), [ai-boundary.md](sim-ai/ai-boundary.md).
