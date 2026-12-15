# The simulation world: pools, save, hash and RNG

Status: `crates/engine/sim-world` is built with unit tests. Sound
(`sim_sound::instances::Sounds`) and the object table
(`sim_objects::ObjectTable`) are on its pools, and the Havok heap
(`sim_havok::heap::Heap`) is its physics store: the process's `World`
(`sim_bridge::world::WORLD`) holds all three at boot, with the players,
lights, effects and scripts stores and the small tick phases' stores
([the phase stores](#the-phase-stores)).

The native simulation keeps its state in a Rust `World`, and that is the
truth ([sim-rewrite.md](../sim-rewrite.md)). The crate is pure: it depends on
`sim-core` and `sim-section` and reads no guest memory or tags.
`sim-section` owns the section kinds, `Store`, restore errors, build stamp and
canonical hash. The world re-exports these types. Scripts depend on the
section contract and use the full world only for integration tests.

## Pools

`Pool<T>` (`src/pool.rs`) is retail's datum array ([datum_new.md](../../hooking/guest-layout/datum_new.md))
as a typed pool. A `Handle` is `salt << 16 | index`, `0xffffffff` is none, and
a slot is live when its salt is non-zero. `alloc` follows `datum_new`: scan
from `free_scan_start` to `high_water`, else take `high_water`; the salt comes
from `next_salt`, seeded `name | 0x8000`, and skips `0xffff`. `free` lowers
`free_scan_start` and walks `high_water` down past free slots. Iteration is in
slot order, so script ids, net ids and every walk match retail's.

One difference from retail: `get`, `get_mut` and `free` check the salt. A
stale handle returns `None` or `StaleHandle`; retail frees whatever the slot
holds.

A store is a `Pool<T: Record>`. `Record::write` and `Record::read` carry
simulation state only. Derived state (caches a rebuild recomputes) and static
state (tag data) are not written, so they are not saved and not hashed.
`World::hold_derived` holds projections such as the decoded animation
graph name blocks. Their adapters invalidate them when the source changes.
See [animation-manager.md](../sim-anim/animation-manager.md).

### Dirty slots

A pool tracks the slots that changed since it last agreed with the guest's
arena, one bit per slot index. `alloc` marks the slot it takes, `free` the
slot whose salt and bit clear in the guest, and `get_mut` the slot it lends.
`dirty_slots` lists them in slot order, `is_dirty` asks, and `clear_dirty`
is what a scatter or an import does afterwards. A pool built by `from_parts`
(an import) is clean; one built by `decode` (a restore) has every slot dirty,
because its guest copy is not known to agree. The bits are not state: they
are not saved and not hashed. `ObjectTable`, `LightTable` and `EffectTable`
pass the three calls through, and `PlayersState.players` is the pool itself.

A pool built by `in_place` (the AI's arrays, `sim_ai::Ai::refresh`) holds
the salts and no record: each live record is read from the pool's `Source`
the first time it is touched, and `get_loaded` answers without reading.
Its scatter writes the dirty slots it holds and skips the ones it never
loaded ([ai-boundary.md](../sim-ai/ai-boundary.md), "Two copies, one state").

### Stamps

`Pool::stamp` names a pool in its present state. Every `&mut` access (an
alloc, a free, a `get_mut`, a reset, a resync) takes a new one, beside the
section hash's clear, from one counter shared by every pool, so no two
pools and no two states of one pool share a stamp. Something built from a
pool's slots keeps the stamp it was built at and is built again when the
pool's differs: `ObjectTable` keeps the last `PoolMem` shape (the array
header, the headers, the bitmap and the bodies sorted by address), which
the HUD's seams, each reading the sim through a new `PoolMem`
(`render-bridge/src/sim_view.rs`), share while the pool is unchanged.

`ObjectTable::scatter_slots` writes only the given slots (header, bitmap
word, body, allocation state), and `agrees_with` compares the table's
allocation state with the arena's. The object writers (`b9890`, `bc300`,
`bc280`) use them on the World's table instead of a whole-arena import and
scatter per call ([object-update.md](../sim-objects/object-update.md), "Table writers").
The object memory pool's header (`[4de2ec]`) and block headers are store
state too (`sim_objects::heap::BlockPool`, in the objects section): the
writers allocate, free and compact blocks on the store, and the guest sees
the headers only through a scatter (`scatter_slots` writes the changed
blocks with the slots). A `PoolMemMut` over the table takes the writes a
register-level body makes through guest addresses (a live slot's header, a
live body's bytes) and refuses the allocation state and the pool's headers.
`object_new` (`b7b40`) still addresses guest memory.

`World::get::<T>()` reaches a held store by the type of the shared handle it
keeps its state in (`Store::handle`); the objects store's handle is
`Arc<Mutex<ObjectTable>>`, which `sim_bridge::world::objects()` takes from
the process's World. There is no object-table static.

## The schedule's types

`sim_world::schedule` holds what a tick row declares
([sim-world-design.md](sim-world-design.md), "The schedule"):

| Type | Role |
|---|---|
| `StoreId` | one store (or the state a row touches that the world does not hold yet: `Game`, `Input`, `Seats`); the bit in a set |
| `StoreSet` | a const set of stores; `StoreSet::EVERY` is every store, `without` takes some out. A row whose sets are unmapped declares `engine::sim_tick::EVERY`: every store a seam carries, less `RUST_OWNED` |
| `Access` | a `World` row's borrow: `read(store)` and `write(store)` panic with the row's and the store's names for a store outside the row's `reads` and `writes` |
| `Tick` | the tick number, the rate and `dt` |

The anim, scripts, ext and input stores are `engine::sim_tick::RUST_OWNED`: no
guest mirror, so no scatter, import or memory view (`sim_bridge::world::seam_held`
is false for each), and no `Port` or `Guest` row or callee names them
(`seam-ledger.toml` at 0 in all three tables; `the_rust_owned_stores_have_no_seam`).
The input is `World::input`, set by the envelope.

`engine::sim_tick::SYSTEMS` rows carry the sets; the bridge reads them to
decide which stores a seam copies ([sim-rewrite-tick.md](../sim-bridge/sim-rewrite-tick.md),
"Row seams").

### World rows and callouts

A `World` row (`engine::sim_tick::Run::World(WorldRow)`) is an async body over
`Access` that calls the guest only through a counted callout, until a later
slice ports the callee. The driver (`run_table`) lends it the World through
`Rows::world` (`sim_tick::WorldLend`; the bridge's `ProcessWorld` moves
`WORLD` out for the row and puts it back, so the row's future holds no lock
guard), builds its `Access` from the row's `reads` and `writes`, and awaits
the body. A `World` row has no row seam, but the seam brackets it: `Seam::enter`
imports what the row reads from outside the stores (derived state in the
world: `World::input`, a store's `env`) and `Seam::leave` writes what the
guest's remaining readers take from it. The tests' seam does neither.

The Havok shell and its callees use the arena directly, where nested writers refresh and flush each edit (`sim_objects::writers`).
The bridge normally scatters and refreshes objects once per call sequence, including sibling calls through one virtual slot.
With grouping enabled, one scatter precedes the shell and one refresh follows it, even on error.
Object comparison still checks each sequence and the ledger counts each call.

The object walks (rows 10, 12 and 13, `engine::tick_phases::object_walks::rows`) are `World` rows whose kernels read and write the arena between their calls.
The driver brackets each as a `Port` row: `Seam::bracket_before` scatters the row's stores from the lent world before the body and `Seam::bracket_after` imports its writes after it, and the callouts between have no seam.
The ledger still counts each callout ([object-update.md](../sim-objects/object-update.md), "The tick's object rows").

The game store's import replaces every record, so the bridge's leave
(`engine::game_seam::leave`, from `sim_bridge::tick::WorldSeam::leave`)
scatters the game records a row changed before, after a row that writes
the players, it reads the store's inputs (the players' globals) again.
The guest holds every game record a `World` row changed before any later
import runs, the tick's first one included. A bare import there would put
back the guest's stale copy: row 20's game-over flag and countdown would
start again every tick at `first_person`'s leave, and a death would never
ask for the revert (`0x547f6f`;
`a_death_runs_the_countdown_out_through_a_players_rows_leave_and_asks_for_the_revert`,
`engine/src/game_seam/tests.rs`).

```text
row body                     Callouts::call(a, callee, call)
  a.write(store) ...           seam.before(callee)  scatter dirty slots of callee.reads + writes
  c.call(a, &CALLEE, ..).await -> guest call        (Ledger::record_callout under the row)
  a.read(store) again          seam.after(callee)   import callee.writes
```

To write one:

1. Declare each guest function as a `Callee { entry, name, reads, writes }`.
   Its sets lie inside the row's own `reads` and `writes`; `call` panics for
   a callee the row did not list or whose stores the row does not declare.
2. Write the body as `fn body<'a>(a: &'a mut Access<'_>, t: &'a Tick, c:
   &'a Callouts<'a>) -> RowFuture<'a> { Box::pin(async move { ... }) }`. Read
   and write stores through `a`; make a call with
   `c.call(a, &CALLEE, c.guest_call(&CALLEE).ebx(..)).await?`, which returns
   the callee's `Regs`. The call takes `a` because the seam around it reaches
   the world through `Access::lend`; a row whose stores are all shared tables
   (the lights and the effects, which hold them as `Arc<Mutex<..>>` and have
   no `a` across the call) uses `c.call_shared(&CALLEE, ..)`, whose seam works
   on the process's tables and panics by name if the callee names a store held
   by value (the players). `c.read(|m| ..)` and `c.write(|m| ..)` read and
   write guest memory the stores do not hold (tag definitions, image
   constants, the clock); `c.scratch(bytes)` reserves a block below the
   entry's `ESP` for a callee's pointer arguments, and
   `c.guest_call_below(&CALLEE, bytes)` puts the call under it.
3. Hold no record borrow across a call: the callee may change any slot of
   its `writes`, so resolve the handle again afterwards. A body that holds a
   store out of the world for a long system (rows 1 and 18 take the players
   and the object table out) gives it back into the world before each call
   and takes it again after. `c.read` and `c.write` are the only guest
   access a body has: the argument block a callee takes by pointer and the
   guest bytes no store holds.
4. Put `Run::World(WorldRow { body, callees: &[CALLEE] })` in the row's
   `System`, and set the row's `callout_rows` lines in
   `sim-bridge/seam-ledger.toml` in the same commit.

Virtual calls declare entry zero. The driver identifies their store sets
by the declared name so the Havok allocator touches only physics while
collision agents also synchronize objects. `Callouts::call_sequence`
shares one scatter and import across consecutive calls to a single slot.
Between calls the row can advance guest frames, with no access to World
records. The [Havok pair passes](../sim-havok/havok-collide.md#the-pair-passes)
use this for a list's child agents.

`Ledger::callouts(row)` and `total_callouts()` count the calls per row
(`sim.ledger` reads the same ledger). `seam-ledger.toml`'s `[callout_rows]`
table is the ratchet: per store, `engine::sim_tick::callout_rows` counts the
callees of `World` rows that read or write it, and
`seam_ratchet_does_not_grow` fails when a count is above its line. The tests
are in `engine/src/sim_tick.rs` (`a_world_row_runs_over_a_world`,
`a_callout_scatters_before_the_call_and_imports_after`,
`the_ledger_counts_a_callout_under_its_row`).

## Save and restore

`World::save` writes `H2WS`, a length-prefixed build stamp (`BUILD_STAMP`),
then one section per filled store in ascending kind order: `u16 kind | u16
version | u32 len | bytes`. Integers are little-endian. A pool section holds
`capacity, next_salt, free_scan_start, high_water, active`, then per slot below
the high water its salt and, when live, its record. Free slots keep their
place because allocation order is state.

`World::restore` builds a new world and fails with a named `RestoreError`:
another build stamp (`OtherLayout`, naming the stamp it found), bad magic,
truncation, out-of-order or unknown or missing sections, a section version
this build does not write, trailing bytes, or counts that disagree.
`World::restore_into` replaces `self`'s state only on success, so a refused
restore changes nothing.

A subsystem crate that depends on this one holds its store in the world
through `Store` (`kind`, `version`, `encode`, `decode`, `install`):
`World::attach` puts it in its kind's place. `restore_into` decodes every
section first and installs only when all are valid; a held store the save
lacks is `MissingSection`, and `World::restore`, which starts from a world
with no store, refuses a subsystem's section as `UnknownKind`. Test:
`a_held_store_saves_in_its_kinds_place_and_restores_in_place`. There are no migrators: a save belongs to the build that
wrote it.

## Hash

`World::sim_hash` is fnv64 (`crates/engine/sim-section/src/hash.rs`) over `(kind, version, section
hash)` for each section in order, where a section hash is fnv64 of the
section's bytes. A pool caches its section hash until a `&mut` borrow
(`alloc`, `free`, `get_mut`), so a tick that touches one store re-encodes only
that store. The cli's own fnv64 copies are private; this one is shared.

## RNG

`Rng` (`src/rng.rs`) is the one shared stream, retail's generator at
`[0x4e7408]`: `seed = seed * 0x19660d + 0x3c6ef35f` mod 2^32, and a draw
returns the new seed. The world has one; callers draw in slot order. Its
state is the first section. The unit test `rng_stream_is_golden` pins the
first draws and an fnv64 of the first 1,024 from seed 7.

## Store slots

`kind` names the reserved sections: objects, physics heap, animation, players,
sound, effects, AI, scripts and the extension records. Each is filled by its own slice; until then it
writes no section and a save that carries one is refused as `UnknownKind`.

| Kind | Store | Pools | Held by |
|---|---|---|---|
| sound | `sim_sound::instances::Sounds` ([sound-instances.md](../sim-sound/sound-instances.md)) | instances (384), loops (128), starts (16), and the chooser | `sim_bridge::sim_sound::entries::SoundTable`, every run; the `World` holds it as `world::SoundStore` |
| objects | `sim_objects::ObjectTable` (`crates/engine/sim-objects/src/table.rs`) | the objects array (capacity from the guest array, 2048 in retail), each slot a header and its body bytes | `sim_objects::store::OBJECT_TABLE`; the `World` holds it as `store::ObjectStore`, and `sim_bridge::world::objects()` is its handle |
| ext | `sim_world::ext::State` (`crates/engine/sim-world/src/ext`) | the rules VM and Forge records, and one copy of both per checkpoint slot | `sim_world::ext::global`; the `World` holds it as `ext::store::ExtStore`, attached by `sim_bridge::world` |
| lights | `sim_objects::LightTable` (`crates/engine/sim-objects/src/lights.rs`) | the lights array (`[4e030c]`, `0x110`-byte elements; capacity from the guest array, 350 in retail, `LightLimits`), each slot the element bytes | `sim_objects::store::LIGHTS`; the `World` holds it as `store::LightsStore`, and a callout's seam imports it after a callee that writes it |
| effects | `sim_effects::EffectTable` (`crates/engine/sim-effects/src/table.rs`), `Effect` via `record!` | the effects array (`[4ea93c]`, `0x190`-byte elements; capacity from the guest array, 256 in retail, `EffectLimits`), each slot the element bytes | the `World` holds it as `sim_effects::table::EffectsStore`; `world::effects()` is its handle, imported with the objects |
| scripts | `sim_script::ScriptTable`, holding `hs::vm::VmState` (`crates/engine/sim-script/src/table.rs`) | the thread pool (`0x140` slots, salts and allocation cursor kept), each thread's frames, the global cells and the host strings | `sim_script::ScriptRuntime` updates it each tick; the `World` holds it as `sim_script::ScriptStore` |
| players | `sim_players::PlayersState` (`crates/engine/sim-players`) | the players array (16 slots of `0x21c` bytes), the players' globals block (`0x130` bytes), the first-person block (`0x8330` bytes) | held by value in the `World` (`World::get::<PlayersState>()`); no static and no lock |
| physics | `sim_havok::heap::Heap` (`crates/engine/sim-havok/src/heap.rs`) | none: one byte store, the heap at its retail addresses | held by value in the `World` as `sim_bridge::world::PhysicsStore` |
| game | `sim_game::GameState` (`crates/engine/sim-game`) | none: records for the results block, game over, timers, the timed block, the save policy, the engine globals (`engine::State`), the rounds, the cluster sets and the clock (`time::Clock`); derived `Inputs` (not saved, not hashed) carry what the rows read from the guest | `sim_game::GAME`; the `World` holds it as `sim_game::GameStore` |
| activity | `sim_havok::activity::Activity` | the physics activity pool (`0xa0`-byte entries) and its rank list | `sim_havok::activity::ACTIVITY`; `ActivityStore` |
| sound history | `sim_sound::history::History` | the snd! history bit cells | `sim_sound::history::HISTORY`; `HistoryStore` |
| screen | `sim_players::screen::ScreenState` | the screen-shake block and four user records, and the recording playbacks pool | `sim_players::screen::SCREEN`; `ScreenStore` |
| cache | `sim_world::cache::Cache` | the resource cache's entries, placements and requests, its frame and age bounds | `sim_world::cache::CACHE`; `CacheStore` |
| net | `sim_world::net::Net` | the two timed net levels | `sim_world::net::NET`; `NetStore` |
| h1 | `h1_sim::H1Store` (`crates/games/h1-sim/src/store.rs`, [h1-physics.md](../../games/h1/physics.md)) | none: one record per object whose definition names an `h1mv` entry, by handle; section kind `h1_sim::store::KIND` (the second game kind) | the unit tests; no live world attaches it yet |
| test | `Probe` | one | the unit tests |

### The phase stores

The tick's small phases ([sim-rewrite-tick.md](../sim-bridge/sim-rewrite-tick.md), "The
phase stores") keep their state in typed records in the owning crates, each
a `Record` with a section `VERSION`, a process static, a `Store` and tests
(`tests.rs` beside it: round trip, the system on typed records, and the
World's save and restore of the store).

The system is pure Rust over the
record and a typed `Inputs`; what it needs from another subsystem is read at
the seam, and what it writes there is a named seam write or guest call.
Retail's layout appears only in `engine::tick_phases` (and, for the game store's `World` rows 6, 7, 17 and 19 to 23, `engine::game_seam`, whose `leaves` module holds the retail leaf functions the rows once called, ported over guest memory no store holds; for the players' `World` rows, `engine::players_seam`; for the resource cache and the net levels, `engine::frame_services`), which imports the
record before the phase, scatters the owned fields after it, and keeps the
guest calls in retail's order. The guest's other writers remain, so the
import runs at every phase; when a writer is ported its seam goes away. No
phase runs over a `GuestMemory` view of its bytes.

### The object table

`ObjectTable` is retail's objects datum array as a `Pool<ObjectRecord>`:
`alloc` is `datum_new` (`0x16b840`), `delete` is `datum_delete` (`0x16ba40`),
and a record is the header (flags, type, cluster, body size) and the body
bytes with the address the guest's object memory pool put them at, which is
state. `ObjectTable::import` reads the guest array in (its `next_salt` and
`free_scan_start` too, since the next handle is part of the truth);
`scatter` writes the pool back to the arena (headers, bitmap, allocation
state, bodies) for the guest readers that remain.

The first `0x12c` bytes of a body are `ObjectCore`, a `record!` record
(`sim-objects/src/object_core.rs`): `ObjectRecord::field(ObjectCore::POSITION)`
reads one field in place, `core()` copies the record and `set_core` puts it
back; a body shorter than the core is a named panic. The table forms of the
readers use it: `sim_state::{table_objects, table_object}`,
`WalkSet::gather_table`, `Bounds::store` and `register`, and the wakes of
`sim_objects::wake_table` (`wake`, `root`, `wake_for_post`, `wake_children`;
a link to a free slot or a parent cycle is a `WakeError`). They carry no
memory view and no register contract. `guest_layout::Object` stays the
view over guest memory, and a test pins the two field lists together.

A unit's body (bytes `0x12c..0x348`, before a biped's or vehicle's own part)
is `UnitPart`, a `record!` record beside the core
(`sim-objects/src/unit_part.rs`; its offsets are from the part's start):
`ObjectRecord::unit_field(UnitPart::TEAM)`, `unit_part()`, `set_unit_part`.
`sim_state::TableObject::as_unit` reads it (`TableUnit`), with the answers
of the guest-memory `UnitView`. The unit update's typed systems
(`sim-objects/src/unit_update/`) read and write it through a `UnitHost`
that also carries their callouts; see [sim-world-design.md](sim-world-design.md),
slice K1.

The unit, animation and biped systems (`sim_bridge::sim_units::UnitCalls`
and `sim_bridge::sim_biped::BipedCalls`) run on the World's object table.
`sim_bridge::object_writes::UpdateObjects` takes it for the synchronous
part of an update, publishes dirty records and returns it before every
callout. A nested update takes the same records. On return the World's
write watch picks up changes anywhere in the pool, including contacts
outside the biped's tree. See [Reading the guest again](../sim-objects/sim-rewrite-objects.md#reading-the-guest-again).

Lifecycle calls refresh a tree with `ObjectTable::resync_tree`. They can
share the array header across the slots in one memory borrow. The next
refresh reads the header again, even when it visits the same tree.

`PoolMem` shows the table as guest memory (the objects global, the array
header, headers, bitmap, and bodies at their real addresses) for the
readers that still take guest memory (`sim_objects::Objects`,
`scene-extract`, `render-bridge`), handed `PoolMem::new(&table)`. The guest's own writers (`object_new` `b7b40`, the deletes `b83b0`
and `b8460`, the memory collection `bf380`, the flag writes) still write the
arena, so the World reads their edits at each boundary. A checkpoint is
the world's section plus the arena's machine snapshot, taken in one call
(`SimWorld`'s snapshot section); `ObjectStore::install` puts the decoded
pool in the table and the arena returns with its snapshot. Tests:
`slots_and_salts_follow_datum_new`, `import_reads_the_arena_and_scatter_writes_it_back_bit_for_bit`,
`the_views_read_the_pool_as_they_read_the_arena` (`sim-objects`),
`the_object_table_reads_as_the_arena_does` (`sim-state`, over `table_objects`),
`the_core_names_the_fields_the_guest_layout_names`, `the_core_reads_a_body_as_the_guest_view_does` (`sim-objects`),
`the_world_saves_the_object_table_and_restores_it_into_its_table` (`sim-bridge`).

### The players store

`PlayersState` is retail's players array (`players_initialize` `0x0014b4b0`)
as a `Pool<Player>`, with two blocks the simulation owns beside it.
`Player` (`0x21c` bytes, the salt left to the pool) and `PlayerGlobals`
(`0x130` bytes) are `guest_layout::record!` records on `bytes` storage
(`crates/engine/sim-players/src/records.rs`, "Typed records"), so the
retail layout is the state, the accessors name the offsets, and the phases
that still address a field by its datum offset use `Player::u8_at` and its
siblings. Allocation is `datum_new` over the name seed `"pl"`
(`0x6c70`), so handles match retail's; the save keeps free slots in place.

| Block | Global | Bytes | Holds |
|---|---|---|---|
| players' globals | `guest_layout::global::PLAYER_GLOBALS` (`0x4e8c20`) | `0x130` | `PlayerGlobals`: the local player count at `+8`, the local-user map at `+0xc` (four player indices, `-1` for an unmapped user) |
| first-person state | `guest_layout::global::FIRST_PERSON` (`0x4e9bc8`) | `0x8330` | four users' `0x20cc`-byte blocks (`first_person` phase `0x00165dc1`): the unit shown at `+4`, a key at `+8`, two `0x1010`-byte weapon slots from `+0xc` |

Seat callouts scatter the player datums and globals while retaining the live
first-person block in the arena. Row 26 captures the block on exit so later
scatters carry its final writes.

The object walks install first-person reload and weapon switch animations
in the arena through `0x168896` and `0x166992`. On entry to the
effects walk, `sim_bridge::tick::WorldSeam::enter` captures the block once
after all three walks, including the update of newly spawned objects.

The effects walk publishes that block before the first update. Later
updates can reuse the guest copy when plain reads prove every byte still
matches. A nested write or a refused comparison triggers a full publication.

Player scatter can reuse a comparison buffer and still read every byte.
The light walk can retain image constants until the row ends.

Each block keeps the address the guest's allocator gave it, which is state.
`PlayersState::import` reads the three arrays at the tick's entry and after each row that writes them
(`sim_bridge::world::import_stores`), `scatter` writes them back, and `PlayersMem` shows
the state to the typed views as guest memory, as `PoolMem` does for objects.

`sim-state` reads it through accessors on the `PlayersState`: `players`,
`local_users`, `local_player_count` and `first_person` take `&PlayersState`
and no `Mem`. `local_player` and `player_by_datum` return guest addresses for
the HUD and stay views over `PlayersMem` until the seats slice (S1); `anim`
reads an object's three animation channels, which live in its body in the
objects pool, so the animation state is saved with the objects section.

The `World` holds the state by value and a system reaches it through the
typed lookup, `World::get::<PlayersState>()` (`get_mut` to write): the
store is the `Store` impl on `PlayersState` itself, with no static and no
lock. A reader between ticks takes the process world's lock
(`sim_bridge::world::with_players`); a `World` row holds the world the
driver lent it. Row 2, `input_random`, is a `World` row
(`engine::players_seam::rows::RANDOM`) over
`sim_players::input_random::input_random`, which reads `World::input`
(the sticks of the set slots of `TickInput`'s entries, which the envelope builds from the record once per tick: `players_seam::tick_input`) and steps `rng`; the
seam in `engine::players_seam::random` imports the sticks and the seed
word before the row and writes the seed back after it. Tests:
`import_reads_the_array_and_its_allocation_state`,
`scatter_writes_the_state_back_bit_for_bit`, `allocation_follows_datum_new`,
`players_mem_reads_as_the_arena_does` (`sim-players`),
`the_players_list_in_slot_order_without_free_slots`,
`anim_reads_the_manager_channels` (`sim-state`),
`the_world_saves_the_players_and_restores_them_into_its_state` (`sim-bridge`).

A render reader that takes `&dyn GuestMemory` reads the sim's tables when it runs
inside `render_bridge::sim_view::with_sim_owned`: `SimOwned` answers the object
pool, the object bodies, the three player globals and their blocks from the
sim and every other address from the guest (read only). It holds both tables'
locks, so a reader reaches them through `GuestMemory::sim_objects` and
`sim_players` (`sim_view::with_objects_of`, `with_players_of`) and never locks
them again. The scene-list builders (`native_scene_lists::install`) and the
HUD walk, inputs, controls tokens, sensor and menu text run inside it.

A subsystem whose records live here is the truth for them. Where guest code
still reads that state, `sim-bridge` is the only place that touches guest
memory for it: the sound readers are `sim-bridge/src/sim_sound/`.

### The physics heap

Havok is ported bit for bit ([sim-rewrite-havok.md](../sim-havok/sim-rewrite-havok.md)),
so its state is the heap's bytes at their retail addresses, in retail's
allocation order. `Heap` holds the memory system's seven globals
(`0x00479888..0x004798a4`: the base, the block `0x0012d520` frees, the
pool mode and the four pool objects) and the block `[base - 8, base + size)`: the size and offset
words `0x00146b30` stores below the base, then every pool, world, island,
body and agent the allocator ([havok-step.md](../sim-havok/havok-step.md), "Allocator")
hands out. The size is the header's: retail's `0x105470`, or the page
limit's (`Heap::accepts`, `ClassPages::heap_bytes`; havok-step.md, "Page
limit"). A section is `globals | u32 len | bytes`; a base of 0 (no heap
reserved) has no bytes, and a length other than the size word's block, or
a size neither retail's nor the limit's, is `Corrupt` "heap size".

`PhysicsStore::import` in `crates/engine/sim-bridge/src/physics_store.rs`
refreshes the heap after a port or guest row that writes physics. The store
owns its write subscription. Each refresh reads the globals and the
header's size word, then copies consecutive dirty pages of a block at the
same address and length together, clipped to the block. The store takes
the size of the limit `0x146b30` reserves at
(`sim_physics_components::LIMITS`) besides retail's: a size the store's limit does not take
is a `gap`, logged once, and so is a heap with a page that faults (the
import reads one byte of each page before it changes the heap): the store
keeps its last heap and reads the next good one whole.

A new base, a restore, a changed mapping or a memory without a valid watch requires
a full read. A zero base clears the block.

The watch is excluded from saves
and hashes. The `world import physics` row in `profile.stores` counts block
bytes copied and kept, excluding the globals.

`Heap::scatter` gives the writes that put it back. A checkpoint is
the section plus the machine snapshot, as for the objects. Tests:
`the_heap_imports_from_its_base_and_scatters_back_byte_for_byte`,
`a_save_restores_the_same_heap_and_a_bad_one_is_refused_by_name`,
`no_base_is_an_empty_heap_and_a_fault_or_a_foreign_size_is_refused`,
`a_raised_heap_round_trips_at_its_size_and_other_limits_refuse_it`
(`sim-havok`), `a_raised_heap_imports_and_round_trips_at_the_limits_size`, `the_world_saves_the_havok_heap_and_restores_it_into_its_heap`
(`sim-bridge`).

## Systems

A tick phase over the World is a system: a function over `Stores` (the
`PlayersState`, the `ObjectTable` and the World's `Rng`) and a read-only
`Env`, the globals retail keeps outside the stores (engine mode and machine,
the tick rate and count, the display flags, the scenario's switch volumes,
the tick record's entries). The stores are the truth while the system runs.
What is still guest code is a seam: a trait whose methods take the stores
and are async, one guest function each. `crates/engine/sim-players/src/system/`
holds the first two systems, `players_before` and `players_after`
(`before.rs`, `after.rs`, with the entry record and its leaves in `entry.rs`
and `leaves.rs`).

`engine::players_seam` is their adapter: rows 1 and 18 are `World` rows
(`players_seam::rows::{BEFORE, AFTER}`). The guest callees are declared in
`players_seam::calls`. Before a row
`players_seam::system::enter` puts the world's dirty slots out to the guest
and reads the stores again (the guest phases before it wrote the arena beyond
the sets they declare, so the World's copy may be stale), the `Env` into
`PlayersState::env` and the `Rng` from the seed word `[[0x4e7408]]`. The
object table is read by the seam's `ImportObjects` (`system::enter_with`):
the bridge's seam passes `sim_bridge::world::import_world_objects_watched`,
which reads again only what the world's write watch saw written
([sim-rewrite-objects.md](../sim-objects/sim-rewrite-objects.md), "Reading the
guest again"); a seam with no watch compares every body
(`system::import_objects`).

The row takes the players, the object table and the `Rng` out of the world
for the system's run. Around each callout the seam swaps them back into the world:
the bridge's seam scatters the players (whole), the object table (when a slot
is dirty) and the seed from there, and after the call imports what the callee
`writes` (the players, the whole object table when the callee can create,
delete or change objects, and the seed), so the system resolves its handles
again.

After the row `system::leave` scatters the players, the dirty objects
and the seed once more, and the bridge imports the game store's inputs. Every
stateful callee reads the players, the objects and the stream. The callouts
that write objects declare them in their write set. The inline-packet
transport reads the session and the packet on the frame.

Pure leaves run in Rust over typed records: `14d0a0` (`Entry::applies`),
`14d040` (`Entry::neutral`), `14f6f0` (`entry::apply_flags`), `162c50`
(`leaves::spectate`), the co-op trio `138820`, `1388a0`, `14cd80`
(`leaves::coop_game`, `coop_respawns`, `coop_start`), the unit flag walk
`b7360` (`leaves::flag_unit`, the object header's bit 1 on the unit and its
parents), the respawn timer, the
pick (one `Rng` draw when there are two candidates or more) and `fistp`
(round to nearest even under the tick's control word, the integer
indefinite out of range).

| Typed player system | Retail entry | Boundary data |
|---|---|---|
| `respawn::refresh` | `15ed60` | the engine's limits and team mask, and the replication flags of players whose restriction changes |
| `leaves::neutral_unit` | `150790` | the unit's control fields in `ObjectTable` |
| `user_input::History::apply` | `1e6b00` | the local user's input history and action counters, published by `players_seam::user_input` |
| `damage_reply::owner` and the shared damage data initialiser | `d66d0`, `d6660` | the unit's driver and attribution fields and the damage reply's record |
| `fade::Existing::tint` and `fade::Existing::flash` | `153bd0` | the slot row and shared screen-effect records, encoded by `players_seam::fade` |
| `leaves::advance_camo_timer` and `leaves::advance_secondary_timer` | `1521d0` | the two player timers, camouflage expiry on the unit, and its replication flags |
| `messages::announcement_payload` and `messages::spectate_payload` | `a7c50`, `a9400` | typed player identifiers encoded as inline packets for the session transport |
| `volumes::contains` | `11c470` | the scenario's trigger volume, its attachment's node pose and the unit's bounds centre |

The remaining seams are:

| Phase | Seam | Guest function |
|---|---|---|
| `players_before` | `prologue` | `14d2a0` |
| | `spawn_ok`, `respawn_a`, `spawn_at` | `15dd40`, `14f0f0`, `14f2e0` |
| | `coop_walk` | `14cdd0` |
| | `display_test` | `163b60` |
| | `hud_flags` | the bytes `[0x547f70..0x547f73]`, written by the row's callouts handle |
| | `reply_c`, `reply_d` | `14f820`, `1505f0` |
| | `may_mark`, `mark` | the mark count, limit and kernel tick in `players_seam::seams` |
| | `client_mark`, `local_mark` | the inline transport `b5a70`, and `162d00` |
| `players_after` | `controls`, `holds` | `176780`, `cc460` |
| | `death_reply` | the inline transport `b5a70`, then `19eb30` and `d7b80` |
| | `entity_flags` | `b58c0` for the player's entity (`a7840` inlined), as `players_seam::env::entity_flags` over the network block's guest memory |
| | `clear_slot_record` | the `0x88`-byte record at `[0x502120]`, written by the row's callouts handle; `153cd0` (the fade's end) is the same write |
| | `switch` | `12b850` |
| | `step`, `slot_step` | `1508e0`, `1e6bd0` |

Tests (`sim-players`, `system/tests.rs`) run each system over stores with
seams that log their calls: the pick and its single draw, the respawn timer,
the team copy from the topmost parent, the unit and no-unit paths of the
record entries, the counters, the death reply, the switch volumes and the
pending record's age, and each leaf on its own.

### Automatic structure switches

`players_after` reads the scenario's automatic switch records at
`scnr+0x130`. Each 14-byte row starts with the trigger index, source BSP
and destination BSP. Only rows for the active BSP can request a switch.
Ordinary triggers test each unit's bounding centre against the oriented
box in `engine::players_seam::volumes`.

Composite structures can share global cluster numbers while each holds
complete collision for a different part of a level. The converter gives
each part a dedicated world-space switch volume in `scnr+0x108`, with
the same 68-byte layout. `map::scenario_layout::cluster_switch` stores
the first and last cluster indices, inclusive, in the low nine bits of
the node word at `+6` and padding at `+0x42`. The high bits must match
`0xc600` and `0x5a00` respectively, with attachment and kill index both
`-1`.

For these switches the first controlled player can request the change
once every controlled unit's root belongs to the target range in the
active BSP. Passengers follow the vehicle's location. A split team, a
stale parent, an unlinked root or a pending switch defers the request.

Both paths call `0x12b850`. The usual
[BSP lifecycle](../engine/world-teardown.md) relinks live objects and
rebuilds physics through the destination's tags. The predicate stores
no extra state across saves and never moves an actor. The converter
must keep collision and navigation for actors that need to stay active
across the crossing.

## Typed records

A pool's record that mirrors a retail structure is declared once with
`guest_layout::record!`'s typed form (`crates/hooking/guest-layout/src/record.rs`;
the design is in [sim-world-design.md](sim-world-design.md), "`record!`").
The macro generates the type, a getter and `set_` setter per field, an
`Off` constant per field, `FIELDS`, `UNTYPED`, `Default`, `RecordImage`
(`from_retail`, `to_retail`) and this crate's `Record`. `sim-world` stays
free of `guest-layout`: the macro names `::sim_world::Record`, so a crate
that declares one depends on both.

```rust
guest_layout::record! {
    pub struct LightRecord: 0x110, storage = bytes, salt_bytes = 2 {
        flags @ (field::FLAGS): u8,
        owner @ (field::OWNER): u32,
    }
}
```

| `storage` | The type holds | Save |
|---|---|---|
| `bytes` | `pub bytes: [u8; SIZE]`, retail layout | the bytes after the salt prefix |
| `fields` | one private Rust field per line | the fields in declaration order |

The getters and setters are the same in both, so a record flips by
changing the word and nothing that calls it. `salt_bytes = n` leaves a datum
array's salt prefix to the pool: zero in the record, not saved. Offsets are a
literal or a parenthesised path to a constant. Declarations are checked at
compile time: fields stay inside the record, none overlap, and `fields`
storage fails to compile while any byte is untyped (declare padding as a
`[u8; n]` field).

`UNTYPED` counts the bytes no field names. `sim-bridge/untyped-bytes.toml`
holds each record's number, and `untyped_ratchet_does_not_grow`
(`crates/engine/sim-bridge/src/untyped.rs`) fails when one is above its
line or a record is missing from the file or from the test's list. The lights
table's `LightRecord` is the first record on `bytes` storage. Tests:
`a_record_round_trips_any_bytes_in_bytes_storage`,
`both_storages_give_equal_getters` (`guest-layout`).

## Rules

No `HashMap` iteration feeds saved or hashed output, and `mul_add` is banned by
`clippy.toml` (the float rules in [sim-rewrite.md](../sim-rewrite.md)).
