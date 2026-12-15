# The simulation world: end state and migration

Status: Design. O1 is built but for two items (the O1 row): the object writers and the pool's block headers run on the World's objects store. O2 is built: `ObjectCore` is a `record!` record over the first `0x12c` bytes of a body, and `sim-state`, the walk set, the bounds and the wakes have table forms over its accessors. Slice L1 is built: row 16 is a `World` row over `engine::lights_seam`. Slice E1 is built: the effects table is `sim_effects::EffectTable` (`Effect` via `record!`), and row 15 is a `World` row over `engine::effects_seam` with 13 callouts. Slice P1 and P2 are built: the players are held by value, and rows 1, 2 and 18 are `World` rows over `engine::players_seam` with 31 callees. Slices G1, G2 and G3 are built: rows 6, 7, 17 and 22 are `World` rows too (`game_seam::{engine,results,rounds,policy}`; the engine globals and rounds are typed in `sim_game::{engine,rounds}`, row 6's lifted update is its own callee for the engine's shared steps, the game's rules are the rules host's and a retail engine index stops the row by name, and retail's save `0x12b790` is a callout until Z1), and rows 19, 20, 21 and 23 are `World` rows over `sim_game::rows` (their guest calls are F3 callouts), the game store's seam is `engine::game_seam`, and rows 24 and 25 are the frame's services, `engine::frame_services`. The pools, save, hash and RNG it builds on are built ([sim-world.md](sim-world.md)); the other typed stores, the schedule's store sets and the seams are not.
Code: `crates/engine/sim-world/src/lib.rs` (`World`), `crates/engine/engine/src/sim_tick.rs` (`SYSTEMS`), `crates/engine/sim-bridge/src/world.rs` (`WORLD`, the imports). Tests: the differential suites named per slice under "Migration order".
Switch: none.

The simulation is an ordered table of Rust systems over the `World`'s typed
stores, and the `World` is the truth. The shape stays Blam's: one tick, salted
datum pools, objects, players and tags, in retail's phase order. Guest memory
is a copy written at named seams for the lifted callers that remain, and the
seams fall to zero. The one rule: a result is bit-exact against retail while a
lifted body exists to compare with, and after that it is the same on every
machine.

## Decisions this page implements

| Decision (owner) | Where it lands here |
|---|---|
| Ordered systems over Rust `World` pools; the `World` is the truth | "The World", "The schedule" |
| The Rust `World` owns sim state, one subsystem at a time | "Migration order": one store per slice |
| Exact against retail while guest code exists, then the same on every machine | "Determinism" |
| `World::save` is the only save format | "Save and hash" |
| 30 Hz, with the rate a parameter | "The tick rate" |
| Recognisably Blam, clear data flow, typed Rust-owned state, no new features | the store table keeps retail's arrays, handles and order |
| The Havok heap stays a byte store for good: its addresses are state | "Stores": physics is the one untyped store |
| First-person, HUD and screen-shake state stay in the sim (saved and hashed); none of it may hold a screen-space value, so the World never depends on resolution or aspect | S1a: each field is checked; a screen-space value moves to `Seats` |
| The rules VM replaces the retail game engine (row 6); the retail engine path is deleted, not ported | G2 |
| Lockstep and actor-net input (`TickInput`) replace the retail update record on the paths that run on the World; distributed multiplayer replication moves to the native layer `sim-net`, a slice over the objects, units and players ([netcode-options.md](../../live/netcode-options.md)) | P3a to P3d |
| AI comes last, after scripts | A1.. |
| Only 30 Hz until every system is rate-clean | "The tick rate" |
| Films and co-op peers carry `TickInput`'s own encoding; films of an earlier file version do not play (pre-launch, no migrator) | P3b |
| Rows 26 to 29 run on every peer for all four user slots from the shared `Rng`, as retail does: hashed, `Present::Always` only | S1b |

This reverses the state rule of [sim-rewrite.md](../sim-rewrite.md) section 2
("guest memory holds the complete persistent sim state"): that rule holds
only inside a seam.

## Starting point

Read from the code, so each slice knows what it replaces.

| Fact | Where (**Code**) |
|---|---|
| The tick imports objects, lights, effects and players at entry and exit, and the Havok heap after port rows that write physics; nothing scatters at the tick's edge | `sim_bridge::tick::body` (`sim-bridge/src/tick.rs`) |
| Objects, lights, effects and players are retail-layout bytes: `ObjectRecord.body: Vec<u8>`, `LightRecord.bytes`, `Effect` (a `record!` record), `PlayerRecord.bytes` | `sim-objects/src/table.rs`, `lights.rs`, `sim-effects/src/table.rs`, `sim-players/src/lib.rs` |
| Sound, scripts and ext are typed records | `sim_sound::instances::Sounds`, `sim_script::ScriptTable`, `sim_world::ext::State` |
| The World owns the players and physics by value. Shared tables have a mutex and remain accessible during callouts. | `World::get::<PlayersState>()`, `World::get::<PhysicsStore>()`, `sim_objects::store::{OBJECT_TABLE, LIGHTS}`, `sim_bridge::world::{objects, effects}` |
| 27 rows: 13 Rust, 4 guest (`game_engine`, the three object walks) and 10 `World` rows (the three players rows, `effects`, `lights`, the game's four and `havok_step`) | `engine::sim_tick::SYSTEMS`, `sim-bridge/tick-ledger.toml` |
| The Rust rows read and write guest memory (`GuestMemory`, `Cx`), not the `World` | `engine/src/tick_phases/*.rs`, `players_before.rs`, `players_after.rs`, `players_phases.rs` |
| The object bodies are register-level ports over retail frames, 21,500 lines in the top level of `engine/src/sim_objects/` and 39,700 with its subfolders | `engine/src/sim_objects/` |
| The table writers import, run and scatter around each call | `sim-bridge/src/sim_object_writers.rs` |
| Readers already go through a memory view of the pool: `PoolMem`, `PlayersMem`, `SimOwned` | `sim-objects/src/table.rs`, `sim-players/src/lib.rs`, `render-bridge/src/sim_view.rs` |
| The lockstep hash is the arena's (`hash_sim(SimRegion::HALO2)`) with ext folded in; a checkpoint is the `World`'s section plus the arena's machine snapshot | `crates/extensions/lockstep/src/lib.rs`, `sim_bridge::world::SimWorld` |

## The World

```text
                 World (sim-world)                     outside the World
  +---------------------------------------------+   +----------------------+
  | clock   rng   game   players   objects      |   | Seats (per local     |
  | lights  effects  physics  sound  scripts    |   |  user: first person, |
  | ai      ext                                 |   |  HUD, shake, camera) |
  +---------------------------------------------+   | static: tags, Defs,  |
     | save (H2WS)   | sim_hash   | seams           |  clips, BVHs         |
     v               v            v                 | derived: poses,      |
  checkpoints,   lockstep,    guest memory          |  caches, cursors     |
  films, saves   films        (lifted callers only) +----------------------+
```

The `World` owns every store by value: one `&mut World` goes to the tick
driver, and the per-store statics and their mutexes go. The renderer and the
agent API read a `&World` between ticks (`render_bridge::sim_view`). Static
and derived state stay outside it, as [sim-world.md](sim-world.md) "Pools"
defines them: never saved, never hashed.

`sim-world` stays pure (it depends on `sim-core` only), so it cannot name
`sim_objects::ObjectTable`. The `World` keeps `Store` and gains a typed
lookup: `world.get::<S>()` and `get_mut::<S>()` index the store by its kind
and downcast, with no lock. A missing store panics with the kind's name.

### Stores

One typed store per subsystem. "Kind" is the section kind in
`sim_world::kind`; kinds marked (new) are added by the slice that fills them.

| Kind | Store | Owner crate | Records | Retail array it is |
|---|---|---|---|---|
| 1 rng | `Rng` | `sim-world` | the shared seed | `[0x4e7408]` |
| 2 objects | `Objects`: `Pool<Object>` and the body placement | `sim-objects` | `Object { header, core, kind: KindState }`; `KindState` (`sim_objects::kind_state`) is one variant per object type (biped, vehicle, weapon, equipment, garbage, projectile, scenery, machine, control, light fixture, sound scenery, crate, creature), each holding its own typed part (`KindState::of`, `KindState::store`); `Kind` is the variant alone, from the type byte, with the type's ancestry levels in retail order; the animation channels are a field of the unit part | the objects array, `0xc`-byte headers, 2048 slots; bodies in the object memory pool `[0x4de2ec]` |
| 3 physics | `Heap`, plus `Pool<Component>` and `Pool<Activity>` | `sim-havok` | the Havok heap stays bytes at retail addresses; the components (`0xa0` bytes, `[0x51e9b8]`) and the activity pool (`[0x51ebfc]`) are typed | Havok's memory system and its glue |
| 5 players | `Players`: `Pool<Player>`, `PlayerGlobals` | `sim-players` | `Player` (`0x21c` bytes in retail), the local-user map | the players array, 16 slots; `0x4e8c20` |
| 6 sound | `Sounds` | `sim-sound` | instances, loops, starts, the chooser, the history counters `[0x51e9ec]` | built |
| 7 effects | `Effects`: `Pool<Effect>` | `sim-effects` | `Effect` (`0x190` bytes in retail) | `[0x4ea93c]` |
| 8 ai | `Ai`: actors, squads, props, the dialogue queues, the timers' pair tables | `sim-ai` (new) | one pool per retail AI array ([AI function list](../sim-ai/notes/2026-11-28-ai-function-list.md)) | the AI arrays |
| 9 scripts | `ScriptTable` | `sim-script` | threads, frames, globals, host strings, object lists | built; object lists join it |
| 10 ext | `ext::State` | `sim-world` | rules VM and Forge records | none (ours) |
| 11 lights | `Lights`: `Pool<Light>` | `sim-objects` | `Light` (`0x110` bytes in retail) | `[0x4e030c]` |
| 12 game (new) | `Game` | `sim-game` (new) | `Clock` (tick, rate), game globals, game engine globals (scores, round state), the timers `[0x4f55ec]`, the timed block `[0x510c50]`, game-over state, the results block `0x510cb0`, the checkpoint request `0x4701ec` | the game globals and game-time records |

Kind 4 (animation) is deleted: the channels live in the unit record, as
they live in the object body in retail (**Design**). The Havok heap stays a
byte store because the port is bit for bit and Havok's structures hold
addresses ([sim-rewrite-havok.md](../sim-havok/sim-rewrite-havok.md)); it is the one
store that is bytes by design.

### Outside the World

| State | Home | Why it is not a store |
|---|---|---|
| First-person block, HUD state, screen shake, countdown requests, observer camera | `Seats`, one per mapped local user (`sim-players`, module `seats` (new)) | presentation: `hash_equal_with_0_and_4_views` already holds the hash equal with 0 and 4 views; rebuilt from the `World` on load |
| The `0x4048`-byte update record | `TickInput`, a typed value the driver builds once and lends to every system | transient: one tick's input |
| The resource cache's tick (row 24), the net levels' fall (row 25, reads `KeTickCount`) | host services the frame loop steps | not simulation: wall clock and cache age |
| Node matrices, bounds caches, key cursors | derived, per store | a rebuild recomputes them |

## The schedule

`SYSTEMS` stays one ordered table in `engine::sim_tick`. A row gains the
stores it reads and writes, and its owner is one of three:

```rust
pub struct System {
    pub name: &'static str,
    pub entry: u32,             // the retail phase it stands for; the differential oracle
    pub reads: StoreSet,        // a bit per kind
    pub writes: StoreSet,
    pub run: Run,
}
pub enum Run {
    World(fn(&mut Access<'_>, &Tick)),  // Rust over typed stores; touches no guest memory
    Port(PortFn),                       // Rust over guest memory; a seam
    Guest(Form),                        // the lifted body; a seam
}
pub struct Tick<'a> { pub tick: u32, pub rate_hz: u32, pub dt: f32, pub input: &'a TickInput }
```

`StoreSet`, `Access` and `Tick` live in `sim_world::schedule` (new).
`Access::read::<S>()` and `write::<S>()` hand out the stores; a store outside
the row's declared sets panics with the row's and the store's names. The
sets drive three things: which stores a seam copies, which section hashes go
stale, and which rows may share a tick slice when
[sim-rewrite.md](../sim-rewrite.md) section 6 adds threads.

```mermaid
flowchart LR
  subgraph tick
    direction LR
    A[World row] --> B{next row}
    B -- World --> A
    B -- Port or Guest --> C[scatter: dirty slots of reads and writes]
    C --> D[run on guest memory]
    D --> E[import: the row's writes]
    E --> B
  end
```

### End-state rows

Retail order is kept; the row numbers are `SYSTEMS`'. The store sets are
read from the phase descriptions in
[the guest-call note](../sim-bridge/notes/2026-11-28-sim-guest-calls.md) (**S**: each
slice fixes its row's sets, and `Access` proves them).

| # | Row | System | Reads | Writes |
|---|---|---|---|---|
| 1 | `players_before` | `sim_players::spawn` | game, objects, input, players | players, objects, rng |
| 2 | `input_random` | `sim_players::input_random` | input | rng |
| 3 | `ai` | `sim_ai::update` | objects, players, scripts | ai, objects |
| 4 | `pool_walk_4f5724` | named by its slice (**S**: no map of it yet) | | |
| 5 | `periodic_sound_walk` | `sim_sound::history` | game | sound |
| 6 | `game_engine` | `sim_game::engine` | players, objects | game, ext |
| 7 | `stats_update` | `sim_game::results` | players | game |
| 8 | `script_scheduler` | `sim_script::run` | every store | every store (the builtins) |
| 9 | `cluster_visibility` (`0x138c10`) | `sim_game::clusters` | players, objects, ai | game |
| 10 | `objects_before_physics` | `tick_phases::object_walks::rows` (World, bracketed) | physics | objects, physics |
| 11 | `havok_step` | `sim_havok::step` | objects | physics, objects |
| 12 | `objects_after_physics` | `tick_phases::object_walks::rows` (World, bracketed) | physics, players, game | objects, effects, lights, rng, physics |
| 13 | `objects_final` | `tick_phases::object_walks::rows` (World, bracketed) | | objects, effects, lights (the free tree `b8460`, a typed entry over `sim_objects::object_delete::free_tree`, calls `bee60`, which ends the object's effects and deletes its lights) |
| 14 | `game_save_update` | `sim_havok::activity` | players | physics |
| 15 | `effects` | `sim_effects::walk` | objects | effects, objects, rng, lights (the update's light parts) |
| 16 | `lights` | `sim_objects::lights::walk` (a `World` row) | objects | objects, lights |
| 17 | `post_game` | `sim_game::round` | players | game |
| 18 | `players_after` | `sim_players::after` | objects, game, input, players | players, objects, rng |
| 19 | `state_4f55ec_update` | `sim_game::timers` | | game, ai |
| 20 | `game_over_check` | `sim_game::game_over` | players | game |
| 21 | `script_globals_step` | `sim_game::game_over_fade` | | game, sound |
| 22 | `game_save_policy` | `sim_game::checkpoint` | every store | game; asks the driver for `World::save` |
| 23 | `time_clock_13c680` | `sim_game::timed_block` | | game |
| 30 | the sound step | `sim_sound::step` | objects | sound |

The update record is not a row. Its apply `0x683a0` is
`sim_players::apply_input`, run by the driver before row 1 over
`TickInput` (reads input, objects; writes players, game: **S**), and its
build and close are the driver's (P3a to P3d, `engine::envelope`). The
retail entry `0x683a0` stays as the edit point where the film and co-op
hooks change the record: the driver calls it after the build, and its body is
a return.

Rows 24 and 25 leave the table for the frame loop. Rows 26 to 29 are table rows over the
players store from the shared `Rng` (a), as the decision in "Decisions this
page implements" records (S1b); there is no `Seats` pass. The pose pass (`engine::tick_poses`) is derived
state and follows it.

## Guest memory and the seams

A seam is a place where guest memory must agree with the `World` because
lifted code, or a Rust port that still addresses guest memory, runs there.
There are two kinds, and nothing else touches guest memory for sim state.

| Seam | Where | Before | After |
|---|---|---|---|
| Row seam | a `Port` or `Guest` row | scatter the dirty slots of the row's `reads` and `writes` | import the row's `writes` |
| Callout seam | a guest call made by a `World` system (`engine::sim_tick::Callouts`) | the same, for the callee's declared sets | the same |

A pool tracks dirty slots since its last scatter, so a scatter costs what
changed. A system holds no record borrow across a callout: it resolves the
handle again afterwards, the rule the object views already keep
(`sim-objects/src/view.rs`). An import after a guest row replaces the store's
slots from the arena, which is correct because the guest was handed the
truth before it ran. The game store's leave is in
[sim-world.md](sim-world.md#world-rows-and-callouts).

The import of the objects and effects arrays reads the held table in place
(`ObjectTable::resync_with`, `EffectTable::resync_with`): bulk reads of
the array, and a slot that already agrees is left alone. Both follow the
guest's allocations, frees and new salts in place (`Pool::sync_slot`,
`Pool::sync_state`); another array (header, data address, name, capacity
or stride) or a corrupt one falls back to a whole import. The effects
read into buffers the table keeps, compare each held element with the
guest's where it lies, and copy only an element that differs. A debug
build and `H2_OBJECTS_COMPARE` check each in-place read against a whole
import; `the_in_place_import_is_a_whole_import_after_every_step`
(`sim-effects/src/table/tests.rs`) checks the effects' seam against a
whole import over seeded runs of Rust writes, lifted stores, the guest's
allocations and frees, and reverts.

### The lights import

The frame entry, a callout that declares the lights and a row that writes
objects or lights all read the lights array over the same write watch
(`sim-bridge/src/light_writes.rs`, `LightReads`, `sim-world lights` in
`profile.stores`) rather than imported whole each time. The subscription
covers the array's header, elements and bitmap (`LightTable::read_span`).
The held table is kept, with no read, when all of these hold
(`LightTable::agrees_with`, `sim_objects::store::import_lights_with`):

- it was imported from the array now at `[4e030c]` and was read at or after
  this watch's previous drain (`LightTable::read_at`);
- it is clean: no dirty slot and no freed body waiting for a scatter;
- the watch saw no store to the header, any element or the bitmap since.

Otherwise the array is imported whole, as before. A Rust scatter writes the
pages, so the next read is whole. Debug builds check a kept table against a
whole import, and `light_writes_tests.rs` runs the watched read against a
whole import after every step of seeded runs of Rust writes, scatters and
guest stores, allocations and frees. A tick leaves guest memory and the
table byte-identical; the saving is the whole import (about 0.47 ms a tick
measured as `callout import lights`) on each callout that wrote no light.

### The effects import

The frame entry and the callout seam (`sim_bridge::world::import_callout`)
read the effects array over the runtime's write watch (`sim-bridge/src/effect_writes.rs`,
`EffectReads`), as the objects are (docs/engine/sim-objects/sim-rewrite-objects.md,
"Reading the guest again"). One subscription covers the elements' span
(`[data, data + capacity * 0x190)`, `EffectTable::elements_span`) and is
drained at each read.

The array header and the bitmap are read every time,
and when the table is current none of the slots are walked: `EffectTable::is_current`
holds when the table is clean, its last read ran to its end, the header
names the array and the allocation state (high water, scan start, next
salt) the table holds, the bitmap's bytes are the ones that read left, and
the watch vouches for every element below the high water. Then the read
would change nothing, and `sim_effects::table::import_with` makes none (a
debug build checks the kept table against a whole import). The test
`a_current_table_is_not_read_and_stays_identical_to_the_per_call_import`
runs a skipping table beside a per-call one through seeded Rust writes,
scatters, guest stores and reverts, and the two are equal after every
import. Otherwise an element is kept without a read when all of these hold:

- the table was read at or after this watch's previous drain, by any
  watch (`EffectTable::read_at`, a drain in the process-wide sequence; a
  decoded or newly imported table has no stamp);
- the table is clean: no dirty slot, freed grave or released attachment
  waiting for a scatter;
- the watch saw no store to any page of the element since that drain;
- the element's bitmap bit says what the table holds (set for a live slot,
  clear for a free one).

The salt word is in the element, so an unwritten element keeps the held
salt, and the bit decides liveness. Every other element is read, in runs,
and compared as above.

The watch is complete for every store to RAM (lifted
code in every tier, HLE and kernel copies, `Guest::write_bytes`;
`crates/runtime/runtime/README.md`, "Write watch"), and a remap or a
restore moves its epoch and starts the subscription over, which vouches for
nothing. A memory that is not the runtime's (a test's) has no watch and
every element is read.

Frame entry (`import_frame_tables`) and row reads (`import_stores`) share that watch. The sim rig's
`import_objects` reads every element and keeps the stamp. The next drain
still covers every store since that stamp.

`EffectTable::scatter` stores only the elements, bitmap and allocation state
that differ from the guest's, so a scatter leaves the pages of the slots it
did not change unwritten for the next read.
`the_watched_import_reads_only_written_slots_and_is_a_whole_import`
(`sim-effects/src/table/tests.rs`, with a page-level watch model) and
`the_watched_read_is_a_whole_import_after_every_step`
(`sim-bridge/src/effect_writes_tests.rs`, over the runtime's own watch)
check the read against a whole import over seeded runs of Rust writes,
scatters, lifted stores, the guest's allocations and frees (with and
without their salt word), and reverts.

The AI's entries keep their own table between calls and read only the
bodies a write watch cannot vouch for
(docs/engine/sim-objects/sim-rewrite-objects.md, "Reading the guest
again"). The physics store watches the Havok allocation and refreshes
written pages in place after port or guest rows whose `writes` name
`Physics` (see [the physics heap](sim-world.md#the-physics-heap)).

Callees are declared like rows: `GUEST_CALLS` lists gain each callee's
`reads` and `writes`. The seam ratchet is `sim-bridge/seam-ledger.toml`
(new), beside `tick-ledger.toml`: the count of `Port` rows, `Guest` rows
and callout targets per store, which only falls. A store whose count is 0
has no `import`, no `scatter` and no memory view, and those functions are
deleted in that commit.

```text
seams per store      slices land ->
objects   ████████████████▓▓▓▓▓▓▒▒▒▒░░░░ 0   import/scatter/PoolMem deleted
players   ████████▓▓▓▓▒▒░░ 0
lights    ██░ 0
game      ████▓▓▒▒░░ 0
                                         all 0: the arena holds no sim state
```

The lifted callers that hold seams open longest, and the slice group that
closes each:

| Lifted code | Stores it pins | Closed by |
|---|---|---|
| The object bodies' callouts (`engine/src/sim_objects/callouts.rs`) | objects, physics | the object kind slices; the replicated transform `a9570`, the type new dispatch `108a90`, the deferred fire `fd910`, the collector `bf380` and the spatial visit `bb050` are typed entries over `sim_objects::object_callouts` (`sim_bridge::sim_object_callouts`, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Walk callouts"), their register-level bodies serving the native walk table alone |
| the Havok glue (`havok_step`'s shell `0x1c3d30` is a `World` row since HV2, [havok-world-design.md](../havok-world-design.md)) | physics, objects | the physics slices |
| `HS_THREAD_EXECUTE` `0x209850` and the builtin evaluators | every store | the scripts slice |
| `game_engine` `0x15c150`, the round leaves, the engine virtuals | game, players, objects | the game slices |
| The update record `0x682e0`, `0x683a0`, `0x684e0`, and the gather `0x69260` | players, game | P3a to P3d |
| The six AI systems' 28 helpers | ai, objects | the AI slices |
| `hud` `0x1917b2`, the first-person leaves | players, objects (read only) | H0, S1a, S1b |
| `objects_after_physics` `0xb7060` (a `World` row whose type updates create effects and lights) | effects, lights, sound, rng | the object kind slices (the type slots its callouts still reach) |
| `pool_walk_4f5724` `0x1fb510` (declares every store: its unit delete `0xb8540`, the typed entry `sim_bridge::sim_object_delete`, reaches the attachments through its eleven guest calls) | every store | the object delete's effect leaves, then narrowed sets |
| The effect update `0x1792b0` (with `0x179020`, `0x179fb0`, `0x17a380`, `0x17a8a0`), the function value `0xbab40`, the safety query `0x1778d0` (needs `0x17ae50` and `0x17aec0`) | effects (the first two also objects, rng; the update also lights: a light part is `0xc0350`) | the effects slices (effects-parts.md, "Not verified") |
| The light link `0xc2d00` (calls `0xc0840`, `0xb8c40`, `0xb8d30`, `0x142570`, `0xc28b0`, `0x11bed0`, `0xba300`, `0x1cac60`) | lights, objects | the objects track |
| The checkpoint save `0x12b790` | every store | Z1, the hash and save cutover |

## Save and hash

`World::save` (`H2WS`) is the only save format. A checkpoint, a film
keyframe, a campaign save and a co-op join state are each one `World::save`;
`World::restore_into` is the only load. Retail's snapshot `0x123e20`, revert
`0x123f60`, restore `0x124380` and save `0x12b790` have no callers once
`sim_game::checkpoint` asks the driver to save. There are no migrators: a save belongs to the build that
wrote it.

| | While any seam is open | With every seam closed |
|---|---|---|
| Checkpoint | `World::save` plus the arena's machine snapshot, in one call | `World::save` |
| Lockstep and film hash | `lockstep::hash_sim` over the arena, ext folded in | `World::sim_hash` |
| What a restore must also do | scatter every store to the arena | drop derived state, rebuild `Seats` |

The hash moves in one slice, not per store: two hashes over two partial
truths would both be weaker than either whole one. Until then
`World::sim_hash` is a debug check: after each tick, a store with seams must
encode to the bytes its arena import gives.

## Determinism

| Bar | Applies | Proof |
|---|---|---|
| Exact: bit for bit against the lifted body | every system whose lifted body is still in the image | the differential test named in its slice: the typed system runs, the store scatters, and RAM equals the lifted phase's |
| Same on every machine | every system, always | x86-64 and arm64 tick hashes equal; the `sim-core` float rules (`mul_add` banned, no `HashMap` iteration into saved state) |

Three things carry exactness through the conversion. Pools keep retail's
slot order, salts and allocation cursor, so every handle and every walk
matches. The one `Rng` is drawn in retail's order: a system that draws
declares `rng` in `writes`, which also keeps it out of any parallel slice.
Float fields are stored as bits, so a NaN keeps its payload through save,
scatter and import.

A system's differential test is kept after its lifted body leaves the
image: its expected values are recorded from the last run against the
lifted body and become a golden file under the crate's `tests/` folder.

## The tick rate

`Clock { tick: u32, rate_hz: u32 }` is the first record of the game store,
so the rate is saved, hashed and fixed for a `World`'s life. The driver
computes `dt = sim_tick::tick_length(rate_hz)` once and passes it in `Tick`.
No system holds a literal 30 or 1/30.

| Retail constant | How a system writes it |
|---|---|
| A length in seconds from a tag or a global (`[0x45dc0c]`, `[0x45e1f4]`) | compared with `ticks as f32 * dt`, as retail does |
| A per-tick step baked into code (a counter that falls by 1, a decay factor) | `Tick::per_tick(per_second)`, with the 30 Hz value pinned by the system's test |
| A tick count in a record (a timer, a cooldown) | stays ticks; a spawn converts seconds with `Tick::ticks(seconds)` |

Only 30 Hz is held to the exact bar. Another rate is deterministic and
plays differently (physics above all), and every golden is per rate.

## Converting a byte store to typed records

A store converts in three steps, and the record's API does not change
between the second and the third. Objects go first.

```mermaid
flowchart LR
  B0[bytes, arena is truth<br/>import at tick edges] --> B1[1. truth flip<br/>bytes in the pool are truth<br/>scatter at seams]
  B1 --> B2[2. typed API<br/>record! accessors over the bytes<br/>no Rust names an offset]
  B2 --> B3[3. storage flip<br/>plain fields<br/>no byte view exists]
```

| Step | Storage | Rust readers and writers | Guest readers | Ends when |
|---|---|---|---|---|
| 1 Truth flip | retail-layout bytes in the pool | bodies run on `PoolMem` as `MemMut`, not on the arena | scatter at seams | no code imports the store outside a seam |
| 2 Typed API | the same bytes | `rec.position()`, `rec.set_position(v)`; register-level bodies not yet rewritten still use `PoolMem` | scatter is a copy of the bytes | no Rust outside the record's module names an offset |
| 3 Storage flip | plain typed fields | unchanged | none exist | the store's seam count is 0 |

### `record!`

`guest_layout::record!` (new) declares a record once, in the form `layout!`
uses (`crates/hooking/guest-layout/src/macros.rs`), and generates the type,
a getter and setter per field, `sim_world::Record`, and the field list.

```rust
guest_layout::record! {
    /// The part of a body every object type shares.
    pub struct ObjectCore: 0x12c, storage = bytes {
        definition   @ 0x00: Datum,
        body_flags   @ 0x04: u32,
        next_sibling @ 0x0c: Handle,
        first_child  @ 0x10: Handle,
        // ...
    }
}
```

| `storage` | The type holds | Getter | Save | Byte view |
|---|---|---|---|---|
| `bytes` | `[u8; SIZE]` in retail layout | decodes at the field's offset | the bytes | the bytes themselves |
| `fields` | one Rust field per line | returns the field | the fields in declaration order | none: `PoolMem` does not compile for it |

Bytes no field names are the record's untyped remainder. They are carried
unchanged while storage is `bytes`, and `fields` storage refuses to compile
while any remain, so a flip proves every byte has a name or is padding.
`sim-bridge/untyped-bytes.toml` (new) counts them per record and only
falls. The flip changes the section's version; the save has no migrator.

### Objects in particular

| Part | Step 1 | Step 2 | Step 3 |
|---|---|---|---|
| Header (`0xc` bytes) | already fields (`ObjectRecord.flags`, `kind`, `cluster`, `body_size`) | | |
| Body placement (`body_addr`, the memory pool `[0x4de2ec]`) | state: a header names its body's address, and compaction `0x18e470` moves bodies | kept | deleted with the last guest reader of a body: a typed body has no address |
| Core (`0x12c` bytes) | first `0x12c` bytes of `body` | `ObjectCore` accessors | fields |
| Kind part (the rest of the body) | the tail of `body` | one `record!` per type: `BipedPart`, `VehiclePart`, `WeaponPart`, `ProjectilePart` from their slices, the other nine in `sim_objects::kinds::parts` (each the whole part, its fields named as kernels read them) | `KindState` variants |

Readers keep working at each step without a change of their own:

| Reader | Reads through | Changes |
|---|---|---|
| `sim-state` (`objects`, `object`, `players`, `anim`) | `PoolMem`, `PlayersMem` | moves to the accessors in the core slice; its public API is unchanged |
| The native renderer and the HUD inputs | `SimOwned` inside `render_bridge::sim_view::with_sim_owned` | moves to `sim-state` per reader; `SimOwned` goes with the last |
| `scene-extract` | `PoolMem` | the same |
| Register-level bodies (`engine/src/sim_objects/`) | guest memory | `PoolMem` at step 1; rewritten per type at step 2 |
| Lifted code | the arena | the seams' scatter |

Not chosen: typed fields first with a byte view synthesised per access. The
21,500 lines of register-level bodies and every lifted reader want bytes at
offsets on each access, so that order pays an encode and decode per access
for the whole migration and makes scatter a re-encode.

### How a kind's entries install

A kind's typed entries replace register-level bodies of
`engine::sim_objects::BODIES` one module at a time. Each `sim-bridge`
module of typed entries exports one row, `TYPED: TypedEntries`
(`sim_bridge::typed_entries`): the points it replaces under its hook
label, the guest call lists it declares and its installer.
`typed_entries::ALL` lists the rows, one line per module.
`sim_objects::table` leaves every replaced point out of the body table
(`sim_objects::typed`), and `sim_objects::install` declares each row's
call lists and runs its installer in `ALL`'s order. A slice fills its
own module's row and edits no shared function. A standalone port of
`engine::sim_physics::PORTS` stands down at a typed entry's point as at a
body's (`sim_bridge::sim_physics`).

The object core's entries install the same way. `sim_bridge::sim_transforms`
replaces the transform setters and getters (`b7430`, `b7740`, `b9dd0`,
`b9fc0`, `ba1d0`) and the bounds update `bdef0` with kernels in
`sim_objects::transforms` and `sim_objects::bounds::update` over a host
trait (`TransformHost`). The live host reads and writes the guest bodies
in place and awaits the partition, replication, physics and pose callees.
A Rust caller whose host lends its `Cx` (the creature, the sound follow
and listener updates) calls the kernels with its own stack reserve
instead of the guest entry.

## Migration order

Each slice is one lane: a few hundred to two thousand lines, one crate plus
its bridge, one commit that lowers a ledger. "Differential" is the lifted
body on the IR interpreter with RAM compared (the pattern of
`engine/tests/tick_phases_differential.rs`); "trace" is the retail trace
(`h2 sim diff`).

```mermaid
flowchart TD
  F1[F1 schedule and seams] --> O1[O1 objects truth flip]
  F1 --> F3[F3 World rows and callouts]
  F3 --> L1[L1 lights]
  F2[F2 record!] --> L1
  F1 --> L1
  F1 --> G1[G1 game store]
  F1 --> P1[P1 players]
  F2 --> G1
  F2 --> P1
  O1 --> O2[O2 object core]
  F2 --> O2
  O2 --> K[K1..K7 object kinds, in parallel]
  O2 --> E1[E1 effects]
  K --> W[W1 the three walks]
  W --> H[H1 H2 physics]
  G1 --> G2[G2 G3 game engine, results, rounds]
  P1 --> P2[P2 players rows]
  F3 --> P3a[P3a record envelope]
  P3a --> P3b[P3b TickInput and wire]
  P3b --> P3c[P3c apply in Rust]
  P2 --> P3c
  P3c --> P3d[P3d build and close]
  P1 --> H0[H0 HUD port]
  H0 --> S1a[S1a seat fields typed]
  P2 --> S1a
  S1a --> S1b[S1b seat rows]
  P3d --> S1b
  G2 --> SC[SC scripts]
  K --> SC
  SC --> AI[A1.. AI]
  H --> Z[Z1 hash and save cutover]
  AI --> Z
  S1b --> Z
  P3d --> Z
  Z --> Z2[Z2 storage flips]
```

| Slice | Converts | Crate | Seams removed | Test | Parallel with |
|---|---|---|---|---|---|
| **F1** schedule and seams | `System` gains `reads`, `writes`, `Run`; `Access`, `StoreSet`, `Tick`; the whole-tick imports become row seams; dirty-slot tracking in `Pool`; `seam-ledger.toml` | `sim-world`, `engine`, `sim-bridge` | none: it counts them | `tick_matches_lifted` unchanged; `every_port_and_guest_row_has_a_seam`; `seam_ratchet_does_not_grow` | F2 |
| **F2** `record!` | the macro, both storages, the untyped count | `guest-layout`, `sim-world` | none | a record round-trips any bytes in `bytes` storage; both storages give equal getters; `untyped_ratchet_does_not_grow` | F1 |
| **F3** World rows and callouts (built) | the driver lends the World to a `World` row (`Rows::world`); `Run::World` is an async body with a `Callouts` handle; a callout scatters the callee's dirty slots, calls, imports its writes and is counted per row in the `Ledger`; `[callout_rows]` in `seam-ledger.toml` | `engine`, `sim-bridge` | none: it counts them | `a_world_row_runs_over_a_world`; `a_callout_scatters_before_the_call_and_imports_after`; `the_ledger_counts_a_callout_under_its_row`; `seam_ratchet_does_not_grow` | F2 |
| **L1** lights (built) | `Light` via `record!`; `lights::walk` and `record::update` as a `World` row over accessors; row 16 leaves the guest ledger | `sim-objects` | the import, run, scatter of `sim_bridge::sim_lights`; row 16's guest seam | differential against `c1400` and `c0c80` (`engine/tests/sim_objects_differential.rs`) | O1, G1, P1 |
| **O1** objects truth flip (built) | the pool is the truth for headers, bodies and placement; the table writers (`b9890`, `bc300`, `bc280`, `18e470`) and `object_new` run on `PoolMem`; the tick's edge imports go | `sim-objects`, `sim-bridge` | the two `import_objects` in `tick::body`; the per-call import and scatter of `sim_object_writers` | `import_reads_the_arena_and_scatter_writes_it_back_bit_for_bit` after every row of a recorded match; trace on one multiplayer map | L1, G1, P1 |
| **G1** game store (built) | `sim-game`: `Clock`, the timed block, the timers, game-over state; rows 19, 20, 21, 23 as `World` rows, the AI's notice and the end fade their callees; rows 24 and 25 move to `engine::frame_services` | `sim-game` (new) | four `Port` rows | each module's test in `tick_phases_differential.rs`, retargeted: typed system, scatter, compare | L1, O1, P1 |
| **P1** players store (built: the records, the accessors, row 2 as a `World` row on F3's driver, the players held by value and reached through the World's typed lookup, the statics, `PlayersStore` and `import_players` gone; `PlayersMem` stays for the HUD until Z2) | `Player` and `PlayerGlobals` via `record!`; `sim-state::players` on accessors; row 2 as a `World` row | `sim-players` | the two `import_players` in `tick::body`; `PlayersMem` for `sim-state` | `scatter_writes_the_state_back_bit_for_bit`; `input_random`'s differential | L1, O1, G1 |
| **O2** object core (built; the wake leaves `b7360`, `baf80`, `bba20` and `bc7b0`, the early-mover wake `109580` and the getters `b6780`, `b8bd0`, `badc0`, `bf5a0`, `bfc90`, `bfe20`, `bfe80`, `bfed0` and `bff10` are typed entries over `sim_objects::{wake, object_getters}`, `sim_bridge::sim_wake_getters`, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Wake leaves and getters") | `ObjectCore` via `record!`; `sim-state`, `walk`, `bounds`, `wake`, `phase` on accessors (`sim_state::table_objects`, `WalkSet::gather_table`, `Bounds::store`, `sim_objects::wake_table`) | `sim-objects`, `sim-state` | `PoolMem` for `sim-state` | `the_object_table_reads_as_the_arena_does`; `the_core_names_the_fields_the_guest_layout_names`; the bounds and wake differentials (`wake_table/tests.rs`, `a_table_gather_has_the_rows_a_guest_gather_has`) | E1, G2, P2 |
| **E1** effects (built) | `Effect` via `record!`; the table moves to `sim-effects`; the effect walk and its three Rust callees as a `World` row | `sim-effects` | `import_effects`; row 15's port | the effects differentials; 4,096 parts per class against the guest, as [effects-parts.md](../sim-effects/effects-parts.md) | O2, K |
| **K1** units (built: the record, the table's unit view, and the systems of `c6b30`'s shell, `c6740` timers, `c6810` camouflage, `c6990` team, `c85c0` idle, `114c60` dialogue, `c50a0` light, `c5eb0` powered seats with `ce0c0` control refresh, `c49b0` control and `c58f0` state, the movement `c60c0` with the clamp `cba50` and the aim update `c7840` with its callees `c7300`, `c75d0` and `c7750` (`unit_update::{movement, clamp, aim, fx}`: the x87 trigonometry, `_CIacos` and the normalise `30bf0` typed; the world turn `11f0d0`, the frame `b9fc0`, the matrix `1420f0`, `11d000`, `11ce20` and `1201a0` are typed in `unit_update::world` (their x87 steps on `fx`, the host answering `pi`, the turn's factor, the projection's axis and the parent's node matrix), and the wake `bba20` is the host's one callout there, their guest bodies staying in the lift for their many other callers; the leaves `c4970` with `c48f0`, `cc380`, `10f5f0`, `c7070`, `f42f0`, `e4050`, `e6fe0`, `113da0`, `113df0`, `cbec0` and `b7360` are typed methods of the kinds' records, `sim_objects::kinds::{unit, biped}`, and `10f720`, `1143d0`, `113d20`, `113d60`, `d1540`, `cffc0`, `d0d20`, `d0c10` and `d1080` typed functions of `unit_update::leaves` (the host answers the animation graph's element `1daea0`, the animation step `1d9240`, the delay's notice `d6660` with `d7b80`, the controller binding `a94b0`, `a9440`, `a7bc0` and `a9500`, the state calls `e69c0` and `e6900`, and the marker frame `b8d30` with the position `b9dd0`); the guest bodies of `c4970`, `c48f0`, `1143d0`, `113d20`, `113d60`, `113df0`, `cbec0`, `d1540` and `cffc0` are left out of the lift (their last lifted caller was the update's tree), the others stay for the vehicle's and the biped's trees and the weapons; the seat facing `d0080` and the weapon hold `110ab0` are typed (`unit_update::{seat_facing, weapon_hold}`; the actor's facing `1e3370` the one guest call left), entries with the contact test `cc010` and the damage response `ca0b0` in `sim_bridge::sim_units::kernels` ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Unit callouts"), the animation state's callees `10dc70`, `10eaf0`, `10ee70`, `10eea0`, `110fc0`, `111010`, `113910`, `10ee20` (with `e6800` inline), `10eef0` (with `10f630` inline) and `1103a0` are typed kernels (`unit_update::{anim_leaves, anim_state}`; `1d9320`, `c7070` and `1ce180` the guest calls left) that `111650` runs directly, entries in `sim_bridge::sim_units::anim_leaves`, and `c49b0`, `c58f0` and `111650` are typed entries, their register-level bodies gone, as are `c85c0`, `cba50`, `d0620`, `d0690` and `d1210`, entries in `sim_bridge::sim_units::leaves`; the base and unit function imports `bcc20` and `c6b90`, with `d1410` inline, are typed (`sim_objects::{base_import, unit_import}`), entries in `sim_bridge::sim_type_imports_a` marked `replaces_guest` ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Function imports")), and the live entries `c6b30`, `c49b0`, `c58f0` and `c60c0` over them (`sim_bridge::sim_units`, the World’s watched object table)) | `UnitPart` via `record!` beside `ObjectCore`, `TableObject::as_unit`; `unit.rs`, `unit_rest.rs` as typed systems over a `UnitHost` (`sim_objects::unit_update`), their guest callees as its async callouts | `sim-objects`, `sim-state` | their callouts | `the_part_names_the_fields_the_guest_layout_names`; `the_table_reads_a_unit_as_the_arena_does`; `unit_update/tests.rs`; `kinds/{unit,biped}.rs` tests; `sim_units/tests.rs`: `c49b0`, `c58f0` and `c60c0` typed against the lifted functions (the leaves above run inline in them; the stub answers `xmm0`, six stack words and writes through out-pointers; `cba50`, `c7840` and their callees are inline in the lifted `c60c0`), and `c7840` typed against the lifted function with its callees (needs the XBE); `sim_units/tests/kernels_diff.rs`: `d0080`, `110ab0`, `cc010` and `ca0b0` each against its lifted body; `sim_units/tests/anim_leaves_diff.rs`: the ten animation callees each against its lifted body; `sim_type_imports_a/tests.rs`: `bcc20`, `c6b90`, `d1410` and `de3b0` each against its lifted body | every K |
| **K2** unit animation (built: `111650` as `unit_update::animation_state` over an `AnimHost`, the channels read in place from the body (`anim_channels`, `UnitPart::channels_offset`), its entry and live host in `sim_bridge::sim_units::anim`; the pose slots `f0f50` and `107000` are typed entries over `sim_objects::poses_crate`, `sim_bridge::sim_poses_crate`) | the channels as a field of the unit part; `slot_pose.rs` | `sim-objects`, `sim-anim` | the manager callouts | `sim-bridge/tests/unit_differential.rs` (`the_unit_animation_state_matches_lifted`); `anim_reads_the_manager_channels` | every K |
| **K3** bipeds and creatures (built: the four leaves `baf40`, `1469f0`, `dd300` and `e4050` as `sim_objects::biped_leaves` with their entries in `sim_bridge::sim_biped_leaves`; the action callbacks `e6830`, action request `e68c0`, timer update `e2d80`, fall update `e45e0`, animation state `e4c50` and look update `de190` as `sim_objects::biped` over `BipedHost` with their entries in `sim_bridge::sim_biped` (the biped's body is an `ObjectRecord` the host holds in an `ObjectTable`: the kernels read and write it through `BipedPart` (`kinds::biped`), the unit part and the core, and the host publishes dirty records before each callout and reads changed pages through the World’s watch after it; guest memory is read only for the image, tag data, globals, the physics components and the kernel's stack frames); the post update `dd990` with its steps, probe and input in `biped::post`, the update `dd360` as `sim_objects::biped::update` over `BipedHost` with `sim_bridge::sim_biped::update` (the facing update `e01d0`, movement input `dc5c0`, movement step `e24f0`, state 3 step `e0ef0` and move `e3c90`, airborne move `e40d0` and walk move `e4450` are kernels the host runs in place of callouts; so are the seat update `e3380`, fall test `e3700`, state 3 turn `e3910` and post state `113e40` (`biped::{seat, turn, queries}`), which with the root scale `e1670` are typed entries in `sim_bridge::sim_biped::callees` marked `replaces_guest`, and so are the animation start `e16b0`, periodic `e1a80` and tick `e0e00` (`biped::state1`) that the state 3 step runs, the placement `e1b60` (`biped::place`) the first two call in Rust, and the crouch gate `dfa60`, vectors `e59e0`, crouch walk `e0c70` and state record `e2e90` (`biped::movement_callees`) that the movement input and step run, each at retail's `ESP` for its call; guest callouts left into the biped window: the movement input's seat clearance `df5f0` and seat aim `df380`, the movement step's state 4 finish `e6f90`, timer `e5930` and crouch rate `dd7d0`, the state 3 step's fallback `e18d0`, and the facing update's `e5d50` and `e63b0` (each of `df5f0`, `df380`, `e6f90`, `e5930` and `e18d0` held by a lifted caller: `dcf10`, `de9d0`, `ea1f0`, `de540` and `e4bd0` among them); outside it the normalise `30bf0`, vectors `1e5af0`, entity event `b58c0` and unit animation state `111650`, beside the callouts of its typed callees), the function import `de3b0` as `sim_objects::biped_import` with its entry in `sim_bridge::sim_type_imports_a`, and `creature.rs` as `sim_objects::creature` with `sim_bridge::sim_creature`, its leaves `119380`, `1197b0`, `119bc0`, `119500`, `1195c0` (with `119650`) and `11a140` as `sim_objects::creature::{leaves, unparented}`, typed entries the update calls directly (`sim_creature::tests` against each lifted body); open: the movement and animation callees above) | `biped/`, `creature.rs` | `sim-objects` | their callouts | `sim-bridge/tests/unit_differential.rs` (`leaves`, `biped::update`: `the_biped_update_matches_lifted`); `biped_leaves` tests; `sim_biped::{callees_tests, state1_tests, movement_callees_tests}` | every K |
| **K4** vehicles (built: `VehiclePart` via `record!` beside `ObjectCore`; the update `efde0`, its gate `f1320` and contact reset `f06c0` as `sim_objects::vehicle::{update, gate, reset_contacts}` over `VehicleHost`, with its leaves, physics, gather, steering, effects and contact sounds in `sim_objects::vehicle_*`; the pose channels `f0760` and callback `f06e0` as `sim_objects::vehicle_pose`; the vehicle physics types `f1cd0`, `f1f80`, `f2360`, `f3010`, `f4800` and the contact solver `2056e0` and its contact forces `206090` as `sim_objects::vehicle_physics::{f1cd0, f1f80, f2360, f3010, f4800, solve, forces}`, each type calling the solver kernel directly and the solver the forces kernel; nine typed entries in `sim_bridge::sim_vehicle`, `sim_vehicle::pose` and `sim_bridge::sim_vehicle_forces` (the five above, the tread `f1cd0`, the wheel `f1f80`, the solver `2056e0` and the forces `206090`), the five register-level bodies gone; the pose slot `f0f50` as `sim_objects::poses_crate::vehicle_pose`, a typed entry of `sim_bridge::sim_poses_crate`; the function import `f6d10` as `sim_objects::vehicle::import`, a typed entry of `sim_bridge::sim_vehicle_import`, its callees `d1210`, `f5d70`, `e6fe0`, `f78e0`, `f78b0`, `24590`, `f8070` and `11d580` guest calls, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Type function imports") | `VehiclePart`; the register-level bodies of the five entries | `sim-objects`, `sim-bridge` | their callouts: `efde0`, `f1320`, `f06c0`, `f0760`, `f06e0`, `f1cd0`, `f1f80`, `2056e0` and `206090` are typed entries; the update's kernels call `f1cd0`, `f1f80`, `2056e0` and `206090` as Rust, not guest calls | `sim_vehicle/tests.rs` over fake callees; `sim_vehicle/body_tests.rs` and the other `sim_vehicle/*_tests.rs` against the lifted originals (needs the XBE; `sim_vehicle/solve_tests.rs` for `f1cd0`, `f1f80` and `2056e0`, `sim_vehicle/forces_tests.rs` for `206090`, the lifted x87 stack held to its start) | every K |
| **K5** items and weapons (built: the item update `10b4d0` as `sim_objects::item` over `ItemHost`, its follow `10b850`, spin `10d5f0`, attached move `10d710` and contact `10c880` as `sim_objects::item::{follow, spin, attached, contact}` typed entries the update and the follow call directly (their other callees guest calls; [object-update.md](../sim-objects/object-update.md#the-item-follow)), the weapon update `fdfb0` as `sim_objects::weapon` over `WeaponHost`, and its callee tree, the barrel fire `104150` and the leaves and writers, as `sim_objects::weapon_fire` and `weapon` kernels, typed entries in `sim_bridge::{sim_weapon_fire, sim_weapon_leaves, sim_weapon_writers}`; no weapon function stays lifted for the Rust weapon path alone: the heat cue `101db0` and the mode gate `106030` are its only callouts into the weapon window, each held by a lifted caller, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Weapon update callees"; the function import `ff5f0` is a typed entry over `sim_objects::weapon::import` in `sim_bridge::sim_type_imports_b`, its callees `102070`, `10cf50`, `162b10` and `162b70` guest calls, "Type function imports") | `item.rs`, `weapon/` (both deleted) | `sim-objects` | their callouts | differential | every K |
| **K6** projectiles (built; the function import `fbe70` is a typed entry over `sim_objects::projectile::import` in `sim_bridge::sim_type_imports_b`, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Type function imports") | `ProjectilePart` via `record!` beside `ObjectCore` (`ObjectRecord::part`, `projectile`; `TableObject::projectile`); `projectile_step.rs` (2,073 lines: two lanes, flight then impact) as `sim_objects::projectile_step::step` over `StepHost`, live in `sim_bridge::sim_projectile::step`; `f8eb0`'s 28 callees are F3 callouts, the update calls the step in its own entry | `sim-objects`, `sim-bridge` | `f8de0`'s callouts: the step is no guest call; `f8eb0` is a typed entry | differential (`sim_projectile/step_tests.rs`, typed against the register-level body); `projectile_tests.rs` | every K |
| **K7** devices, machines, scenery, damage (built: `scenery.rs`, `device.rs`, `machine.rs`, `mover_record.rs` and the damage update's register-level body are gone; `engine/src/sim_objects/damage.rs` keeps the event recorders; the section states `d9f70`, `da110`, `daaa0`, `dae60` and the area object `d74e0` are typed entries over `sim_objects::damage::{section, area_object}` that the damage kernels run directly, `sim_bridge::sim_damage_appliers::sections`, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Section states"; so are their callees `d72e0`, `d73c0`, `d6f90` (the area tests), `d9e70`, `d9ff0`, `da860` (the state change callees) and the scale's owner chain `d7ae0`, over `sim_objects::damage::{area_test, state_tail, owner_chain}`, `sim_bridge::sim_damage_appliers::section_callees`, "Area object tests" and "State change callees"; the device pose `107000`, the scenery after-root `10a390` and the crate update `11bce0` are typed entries over `sim_objects::poses_crate::{device_pose, scenery_after_root, crate_update}`, `sim_bridge::sim_poses_crate`, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Pose slots, scenery after-root and crate"; the pending damage `dbfb0`, the section effects `dbc80` and the body and shield steps `d8cb0`, `d9110` are typed entries over `sim_objects::damage::{effects, body, shield_damage}`, `sim_bridge::sim_damage_appliers::effect_callouts`, "Damage effect callouts"; open: `d8b50`, still a guest call; the function imports `106d70` (devices) and `11bd60` (machines and crates, the component import `1d3550` a guest call) are typed entries over `sim_objects::{device, machine}::import` in `sim_bridge::sim_type_imports_b`, "Type function imports"; the device group set `1071e0` and the overlay selects `1086e0`, `1087c0` are `device_use::group_set` and `device_slots::overlay_select`, typed entries their callers run directly (`sim_device_use::tests`, `sim_device_slots::tests`)) | `device.rs`, `machine.rs`, `scenery.rs`, `damage_update.rs`, `mover_record.rs` | `sim-objects` | their callouts | differential | every K |
| **W1** the walks (built: the per-object updates `bc470` and `bc820` and the type dispatchers `108cd0`, `109050` and `1090d0` are typed entries over `sim_objects::object_update`, `sim_bridge::sim_object_update`, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Per-object updates and type dispatchers"; the walks and `108c60` are typed entries over `sim_objects::object_walks`; the three type dispatchers `match` on the object's `Kind` and run the slots with a typed kernel in `sim-objects` (`f0f50`, `107000`, `10a390`, `118b80`) as Rust when the descriptor holds retail's address, `object_update::rust_slot`; rows 10, 12 and 13 are `World` rows over them, `engine::tick_phases::object_walks::rows`, [object-update.md](../sim-objects/object-update.md), "The tick's object rows") | rows 10, 12, 13 as `World` rows over the kinds' systems; the type dispatchers as a `match` on `KindState` | `sim-objects` | three `Guest` rows; `sim_objects::BODIES` | `objects_walks_match_lifted` on a recorded tick; trace | H1 |
| **H1** physics glue | `Component` and `Activity` pools; row 14 as a `World` row | `sim-havok` | row 14's four callouts | `physics_activity`'s differential | W1 |
| **H2** the Havok step | row 11's shell in Rust over `Heap`; the heap is written by Rust only | `sim-havok` | row 11; `PhysicsStore::import` | the heap digest per tick against the trace | G, P |
| **G2** game engine (built) | game engine globals typed; row 6 with no retail rule behind it (the shared steps of `0x15c150` stay its callee) | `sim-game` | row 6 | differential per engine virtual; scoring trace per game type | O2, P2 |
| **G3** results, rounds, checkpoint (built) | rows 7, 17, 22; `round_state`, `post_game` | `sim-game` | their leaves; retail's save `0x12b790` | their differentials | G2 |
| **P2** players rows (built: rows 1 and 18 as `World` rows, their 31 guest calls the callees of `engine::players_seam::calls`; `sim_bridge::sim_players` and `Rows::players` gone; the systems are tested over the stores in `sim-players`, the seam in `engine::players_seam`) | rows 1 and 18 as `World` rows (`players_before` and its `leaves`, `calls`; `players_after`) | `sim-players` | the spawn, respawn and reply leaves | the system tests of `sim-players` (`system/tests.rs`) over fake seams, `engine::players_seam` tests of the seam; no lifted-body differential for either row | G2 |
| **P3a** record envelope (built) | the build, the edit point and the apply as one F3 `World` row before row 1, the close as the same row after the last (`engine::envelope`); the record stays guest bytes on the stack; a `GUEST_RESERVE` constant is the stack reserve of guest calls in `game_seam/rows.rs`, `players_seam/seams.rs`, `tick_phases`, `ai_update`; row 9 is `cluster_visibility` in `SYSTEMS`, `tick-ledger.toml` and [sim-rewrite-tick.md](../sim-bridge/sim-rewrite-tick.md) | `engine`, `sim-bridge` | the gather's five guest calls, the edit point, the apply's six and the save table's five, the close's three: counted callouts | `tick_matches_lifted` (the control word and the phases); `the_ledger_counts_a_callout_under_its_row` for the envelope | P2, G2 |
| **P3b** `TickInput` and the wire (built: `TickInput` carries the update number, `mask`, the 16 entries and the apply's part (`ApplyInput`: the unit controls, the player-set change, the events, the save flag); `encode` and `decode` are its own bytes, and `ApplyInput::encode` zero-padded to `ENCODED_MAX` is the film's body column) | `TickInput` over the record, read twice per tick by `players_seam::tick_input` (`import_full` for the apply, `import` after it, which rows 1 and 2 read) and written back by its `export`, `export_actions` and `export_apply`; the film and co-op hooks of `SIM_UPDATE_APPLY` (`theater/actions.rs`, `theater/film_play.rs`, `coop_jip.rs`, `coop_look.rs`) read and write the update as a `TickInput` at the edit point, which the driver calls after the build and reads after them (the film file is version 5; a film of an earlier version does not play); the record is still guest bytes for the callees that take pointers into it | `sim-players`, `sim-world`, `game` (extension) | the four `SIM_UPDATE_APPLY` hooks, which wrap the edit point | `TickInput` round-trips its bytes; `an_exported_input_imports_as_it_was`; `import_full` reads every field of the record; a film plays back; a co-op lockstep run | P2 |
| **P3c** the apply (built) | `683a0` is `sim_players::apply_input` over `TickInput`'s `ApplyInput`: the per-slot unit controls (`apply::unit_control`, `0xbadc0` and `0xc6de0` in Rust, in slot order before anything else, which keeps the trick inputs' timing), the player-set change `14c630` (`sim_players::membership`, with guest callees `1872d0`, `1682bf`; the player removal `152df0` is `sim_players::leaving`), the event kinds `84f30` to `854c0` and the save table, as `ApplySeams` whose guest callees are counted callouts until their owners port them (`engine::envelope::Seams`) | `sim-players`, `engine` | the apply's five and the save table's five callouts | `apply_input_calls_in_the_lifted_order` (the lifted `683a0` with its callees stubbed, the same callees in the same order and arguments over random records); `unit_control_matches_lifted` | G2 |
| **P3d** build and close (built; the record stays guest bytes) | `682e0` (the zero, the mismatch flag `[net+0x2c]`) and the gather `69260` (engine type 3 takes the queued record; otherwise the update number, tick and seed word, then the change `68350` (`engine::record_callees::gather_change`, with its roster reset `84270` and the peer reset `84c90`), the events `83610`, the run test `68250` (`engine::envelope::run_gate`) and the local controls `69110`; the save request) and `684e0` (engine types 2 and 4 call the peers `69880`, `69a00` and `69b50`; every type sets `[net+0x28]` to the update number plus one) are the envelope's open and close (`engine::envelope`); the pre-save entries `68090` and `16eff0` (with `11bed0` and the BSP walk `14a280`) are Rust too (`record_callees::{pre_save_net, pre_save_leaves}`). The gather's remaining callees (`6ac30`, `83610`, `69110`) are guest calls. The close walks the peers of kind 2 in Rust (`69880`, `record_close::PeerWalk`) and calls the send `860b0` for each (the network stack `75e80` below it is guest code); `69a00` and `69b50` pack each seat's state for the clients through `823d0`, `824d0`, their tail `82d20` (with `82b70`, `82c10`, `82ac0`) and the moving test `1a1d55`, all `engine::record_close`; the record leaves guest memory when the gather's three and the send are Rust | `engine` | the gather's three and the close's send, the apply's six and the save table's three remaining | `tick_matches_lifted` (the control word and the phases); `run_gate_matches_lifted`, `gather_change_matches_lifted`, `pre_save_net_matches_lifted`, `pre_save_leaves_matches_lifted`, `close_entries_matches_lifted`, `close_controls_matches_lifted`, `unit_moving_matches_lifted`; the mismatch test in `engine::envelope`; a co-op lockstep run | S1a |
| **H0** HUD port (built) | row 28 `hud` `0x1917b2` as a `Port` row over guest memory (`engine::players_phases::hud`), as `players_phases/{slot,finish}.rs` port the first-person leaves; its four callees (`1a22b4`, `1391ed`, `24d8d3`, `24cdd8`) stay guest calls, counted and listed in `GUEST_CALLS`; the guest entry is `replaces_guest` | `engine` | row 28's `Guest` seam | `hud_matches_lifted` (callee calls, operands and RAM against the lifted body over random user states and overlay gates) | P3a, P3b |
| **S1a** seat fields typed | the first-person block, HUD state and shake as `record!` types in the players store; `players_phases/`, `screen_shake.rs` and H0's port on accessors, still `Port` rows; each field checked for screen-space values, which move to `Seats` | `sim-players` | the first-person leaves' offsets | `first_person_slot_refresh_matches_lifted`; `hud_matches_lifted`; `untyped_ratchet_does_not_grow` | P3c, P3d |
| **S1b** seat rows (partly built: rows 26 to 29 are `World` rows; the HUD's four callees and first person's 11 (`players_phases::row::CALLEES`) are their callouts. The first-person player input comes from `PlayersState`. Callouts share live seat records with the arena) | rows 26 to 29 on every peer from the shared `Rng`, over the typed stores; `Present` and its switch deleted | `sim-players`, `sim-bridge` | rows 26 to 29's seams | an equal hash across peers with 1 and 4 local users; `tick_matches_lifted` | SC |
| **SC** scripts | the Rust VM answers every thread; builtins as `World` functions; object lists in the scripts store | `sim-script` | `209850` and the evaluators | the hs differential over every disc map (`sim_native/hs_differential.rs`) | A |
| **A1..** AI | one pool and its system per lane, in the order of the AI function list | `sim-ai` (new) | the 28 helpers; row 3; row 4 if it is the AI's | differential per system; a campaign trace | SC |
| **Z1** hash and save cutover | lockstep and films hash `World::sim_hash`; a checkpoint is `World::save` alone | `lockstep`, `sim-bridge` | the arena's machine snapshot section | a film recorded before a checkpoint replays through it; x86-64 and arm64 hashes equal | none |
| **Z2** storage flips | `storage = fields` per record, one commit each | each owner | `PoolMem`, `PlayersMem`, `SimOwned`, every `import` and `scatter` | every golden unchanged | each other |

F1 and F2 land first and are the only serial start. L1 goes before the
objects' kinds because it takes one store through all three steps in about
1,100 lines, which proves the mechanism where a mistake is cheap.

## What each slice deletes

Deleted in the slice's own commit. A gap panics with its name; nothing is
kept as a fallback.

| Slice | Deletes |
|---|---|
| F1 | the entry and exit imports in `sim_bridge::tick::body`; `Owner` and `Form` on `System` (folded into `Run`) |
| L1 | `engine/src/sim_objects/lights/`; the import and scatter in `sim-bridge/src/sim_lights.rs`; `LIGHT_TABLE`, `LightStore`, `import_lights` |
| O1 | `sim-bridge/src/sim_object_writers.rs`'s `GuestMem` path; `import_objects` at the tick's edges; `OBJECT_TABLE` (the `World` owns the store). Done: the per-call import and scatter (the writers use `*_synced`), the tick's exit import (F1), the pool's block headers in the store (`BlockPool`; the writers touch no guest memory, `GuestMem` is only the hook's seam memory and the compaction of a pool that is not the objects'), `OBJECT_TABLE` (the `World` holds the store, reached by `World::get`; `world::objects()`), the per-row compare (`H2_OBJECTS_COMPARE`, `world::check_objects_level`). Open: `object_new` on `PoolMemMut` (the typed entry `sim_bridge::sim_object_new`, whose kernel `sim_objects::object_new` reads and writes guest memory through its `Callout` host around 35 guest calls; it moves with the World-row driver, F3), the tick-start `TICK_ENTRY` import (the loader and frame loop still write the arena) |
| G1 | `engine/src/tick_phases/{time_clock,game_over_check,game_over_fade,state_4f55ec}.rs` (gone); `object_list_update.rs` and `net_flag_decay.rs` (gone: `engine/src/frame_services/`) |
| P1 (built) | `PLAYERS_STATE`, `PlayersStore`, `import_players`; `engine/src/tick_phases/input_random.rs` (gone: `engine::players_seam`) |
| O2 | `PoolMem` for `sim-state` (the re-export; its table views read `ObjectCore`). Open: the offset constants stay in `guest_layout::Object` for the register-level bodies and the guest-memory readers (`scene-extract`, `render-bridge`), which keep `PoolMem` until they move to the table views; a test pins `ObjectCore`'s field list to `Object`'s meanwhile |
| E1 | `sim-objects/src/effects.rs`; `EffectStore`, `import_effects`; `engine/src/effects_phase.rs`, `engine/src/effect_update/` (gone; the effects table's import is `sim_effects::table::import`) |
| K1 to K7 | the matching files of `engine/src/sim_objects/` and their rows in `callouts.rs`; `engine/src/function_eval.rs` once curve kinds 9 and 10 are in the kernel. K1: the native walk calls `c6b30` as a guest call, which `sim_bridge::sim_units` answers with the typed update, the register-level shell, `c6740`, `c6810`, `c6990`, `114c60`, `c50a0`, `c5eb0` and `ce0c0` bodies are deleted; the `c49b0` and `c58f0` bodies (`unit_state/`) stay as the differential's oracle until it passes; the `c60c0` register body is deleted (the typed movement is the live entry, marked replaced for the prune report); `cba50` stays a body only for the biped's look (`biped/look.rs`). `d0620`, `d0690` and `c85c0` have other callers and stay until those are typed K2: `unit_anim.rs` stays the same way (`111650` is the typed entry `sim_bridge::sim_units::anim`, off the native walk's `TYPES`) and goes with W1; `slot_pose.rs` and `bloc.rs` serve only the native walk table (their points are typed entries, `sim_bridge::sim_poses_crate`) and go with W1. The function values: `bab40`, `ba8c0`, `108d90` and `be8e0` are typed entries (`sim_bridge::sim_function_values` over `sim_objects::functions::values`, [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Function values"); their register-level bodies in `functions/value.rs` and `functions/colors.rs` stay for the fused transcripts; `functions/library.rs` keeps the Rust evaluator for the native draws, the native exports and the every-tick exports |
| W1 | `engine/src/sim_objects/{walks,native_walk,object,post,after_root,frame,mod}.rs`; `sim_objects::BODIES`; the `sim_physics::object_update` oracles. `object.rs` serves only the native walk table and the oracles (its six points are typed entries: `108c60` in `sim_bridge::sim_walks`, the rest in `sim_bridge::sim_object_update`) |
| H1, H2 | `engine/src/tick_phases/physics_activity.rs`; `PhysicsStore::import`; the capture arms of `engine/src/sim_physics/` |
| G2, G3 | `engine/src/{post_game,round_state}.rs`, `post_game/`, `round_state/`; `tick_phases/{game_results,game_save_policy,sound_history,sound_classes}.rs` |
| P2 | `engine/src/{players_before,players_after}.rs` and their folders |
| P3b | the guest-layout point `SIM_UPDATE_APPLY` once the record is not guest bytes |
| P3d | the update record's constants in `sim_tick.rs` (`RECORD_SIZE`, `RECORD_BUILD`, `RECORD_BEFORE`, `RECORD_AFTER`, `RUN_FLAG`) |
| H0 | `hud` from `GUEST_CALLS` and the guest ledger |
| S1b | `engine/src/{players_phases,countdown_requests}.rs`, `players_phases/`, `tick_phases/screen_shake.rs`, H0's port; `impl.sim.present`, `Present::LocalOnly` and `PRESENT_SEEDS` |
| SC | `engine/src/{hs_update,hs_runtime,hs_guest,hs_pool,hs_syntax,hs_object_lists}.rs` and their folders |
| A1.. | `engine/src/{ai_update,squad_pool}.rs`, `engine/src/ai_pools/`, `ai_update/` |
| Z1 | `lockstep::hash_sim` and its block variants; `SimWorld`'s arena pairing; `tick-ledger.toml` and `seam-ledger.toml` at 0 |
| Z2 | `PoolMem`, `PlayersMem`, `SimOwned`; `ObjectTable::import` and `scatter`; `untyped-bytes.toml`; the `bytes` arm of `record!` |

`engine/src/tick_phases/` and `engine/src/sim_objects/` are empty after G3
and W1 and are removed with their `mod` lines. [sim-world.md](sim-world.md)
"Store slots" and [sim-rewrite-tick.md](../sim-bridge/sim-rewrite-tick.md)'s phase table
are updated by each slice that changes a row or a store.

## Rules and limits

- A `World` system reads no guest memory. Its crate has no `runtime`
  dependency, so the rule is a build error, not a review comment.
- A slice changes one store's truth. A row that writes two stores converts
  when both are typed, and stays a `Port` until then.
- A slice adds no feature and changes no result at 30 Hz.
- The Havok heap is bytes for as long as the port is bit for bit.
- `script_scheduler` and `game_save_policy` declare every store, so they
  never share a slice of a tick with another row.

## Not verified

| Supposed (**S**) | What would verify it |
|---|---|
| The per-row store sets in "End-state rows" | each slice's `Access` panics in its differential run |
| Row 4 (`0x1fb510`) belongs to the AI | `h2 disasm 0x1fb510` and the global `0x4f5724`'s allocator |
| The first-person block feeds no simulation result (a first-person animation event that fires a weapon would) | a lockstep run with the block zeroed each tick on one peer |
| Dirty-slot scatter is cheaper than the whole-tick imports it replaces | `sim.ledger` per-row times on the lab Mac before and after F1 |
| `Rng` covers both seed words at `[0x4e7408]` (`+0` and `+4`) | `present.rs`'s `PRESENT_SEEDS` against `sim-world/src/rng.rs` |

## Related

- [sim-world.md](sim-world.md): the pools, save, hash and RNG as built.
- [sim-rewrite-tick.md](../sim-bridge/sim-rewrite-tick.md): the driver and its ledger.
- [sim-rewrite.md](../sim-rewrite.md): the float rules (section 3), threading (section 6).
- [sim-rewrite-objects.md](../sim-objects/sim-rewrite-objects.md): the object bodies and their guest boundary.
- [notes/2026-11-28-sim-guest-calls.md](../sim-bridge/notes/2026-11-28-sim-guest-calls.md): every guest call the sim makes.
- [havok-world-design.md](../havok-world-design.md): slices H1 and H2 in
  detail (its HV1 to HV12).
