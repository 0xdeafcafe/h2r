# AI: where the port ends

Status: Design. The boundary is proposed, not agreed; `sim-ai` holds 174 written functions, 16 of them hooked.
Code: `crates/engine/sim-ai/src`, `crates/engine/engine/src/ai_update/row.rs` (row 3). Tests: `crates/engine/sim-ai/tests/differential/`.
Switch: none.

Measured at: `04a35de12`, from the call graph and the `sim-ai` source ([the note](notes/2026-11-30-ai-boundary.md)).

```text
 AI in the image: 1,460 functions, 461.5 KB        lifted 447.6   hooked Rust 9.0   dropped 4.9

                        KB   written
 behaviours          120.4      0    ░░░░░░░░░░░░░░░░░░░░░░░░  retail
 knowledge            53.9    7.2    ██░░░░░░░░░                Rust (B)
 aim, fire            45.0      0    ░░░░░░░░░                  retail
 actor update         36.7   16.0    ████░░░░                   Rust (A)
 squads, orders       35.8    0.2    ░░░░░░░                    retail
 swarms, flocks       35.5    8.3    ██░░░░░                    retail, heads in Rust
 movement             34.5      0    ░░░░░░░                    retail
 path                 31.6   11.6    ███░░░░                    Rust (A: search, B: all)
 command scripts      23.6      0    ░░░░░                      retail
 dialogue             19.7      0    ░░░░                       retail
 perception           16.3   14.6    ████                       Rust (B)
 firing positions      8.4    0.3    ░░                         Rust (B)
```

[ai-port-plan.md](ai-port-plan.md) ports all 1,485 functions in six lanes.
This page sets where that stops: Rust owns the frame of the update, what an
actor knows and where it can go; retail keeps how it decides, aims, moves,
talks and follows scripts. The one rule: a retail function and its Rust port
read and write the same guest records, so either side can call the other at
any point of the tick.

## How it works

### The subsystems

Size and state, as the census at `04a35de12` measured them ([the note](notes/2026-11-30-ai-boundary.md)); the chart above is the same snapshot, and ports since then are under "Limits", not in these counts. "Written" is Rust that exists; "hooked" replaces the guest
function for every caller; "live" runs only because row 3 or a hooked entry
calls it from Rust; "not reached" is written code no caller arrives at.

| Subsystem | Windows (census pieces) | Fn | KB | Lifted KB | Hooked Rust KB | Dropped KB | Written fn (KB) | Live fn (KB) | Not reached fn (KB) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Actor update | top, actors | 151 | 36.7 | 32.0 | 3.6 | 1.2 | 50 (16.0) | 31 (9.2) | 12 (4.0) |
| Swarms, flocks | swarms, flock refs, flocks | 94 | 35.5 | 35.2 | 0.2 | 0.1 | 23 (8.3) | 18 (7.3) | 3 (0.7) |
| Perception | perception | 56 | 16.3 | 14.6 | 1.5 | 0.1 | 55 (14.6) | 28 (9.2) | 22 (3.9) |
| Knowledge (props, targets, clumps) | targeting, clumps | 147 | 53.9 | 52.3 | 1.5 | 0.0 | 19 (7.2) | 15 (5.0) | 2 (0.7) |
| Firing positions | firing positions | 28 | 8.4 | 8.4 | 0.0 | 0.0 | 3 (0.3) | 1 (0.2) | 2 (0.1) |
| Decisions and behaviours | behaviours, action, joint | 483 | 120.4 | 120.4 | 0.0 | 0.0 | 0 | 0 | 0 |
| Aiming and firing | look and aim, fire | 84 | 45.0 | 44.3 | 0.8 | 0.0 | 0 | 0 | 0 |
| Dialogue | dialogue | 47 | 19.7 | 19.0 | 0.7 | 0.0 | 0 | 0 | 0 |
| Movement and steering | movement | 55 | 34.5 | 34.2 | 0.3 | 0.1 | 0 | 0 | 0 |
| Path search | path refs, path build, path search | 82 | 31.6 | 31.6 | 0.0 | 0.0 | 17 (11.6) | 0 | 17 (11.6) |
| Command scripts | command scripts, script commands, recorded animation | 103 | 23.6 | 22.7 | 0.5 | 0.4 | 2 (0.0) | 2 (0.0) | 0 |
| Squads and encounters | squads, orders | 130 | 35.8 | 32.8 | 0.0 | 3.0 | 1 (0.2) | 1 (0.2) | 0 |
| All | | 1,460 | 461.5 | 447.6 | 9.0 | 4.9 | 170 (58.2) | 96 (31.0) | 58 (21.1) |

Written but not hooked, counted statically: of 174 written functions (157
`PORTS` rows and the 17 of `sim-ai/src/path/`), 16 are hooked, 96 are live
from row 3, 61 are reached by nothing (58 in the windows, 3 outside) and one
(`1c79f6`) is a point inside a function. The
61 are 22 perception queries whose callers are retail, the whole path search
(its one entry `270930` is not written) and 22 others; the note lists each
with its callers.

Tangle. Calls are distinct functions over direct calls; "shared written
globals" are globals some function writes that code outside the subsystem
also touches.

| Subsystem | Called from outside the AI | Calls outside the AI | Called by other AI | Calls other AI | Rust calls retail today | Retail calls Rust today | Table roots | Shared written globals: AI / outside | Islands (KB), biggest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| Actor update | 35 | 82 | 81 | 106 | 20 | 25 | 13 | 40 / 27 | 3 (4.4), `1c7bb0` 1.8 |
| Swarms, flocks | 11 | 49 | 38 | 36 | 1 | 0 | 9 | 31 / 24 | 1 (4.0), `28f700` |
| Perception | 1 | 19 | 42 | 39 | 9 | 8 | 3 | 17 / 12 | 1 (2.8), `25ae40` |
| Knowledge | 0 | 50 | 55 | 84 | 9 | 12 | 25 | 24 / 20 | 2 (4.3), `264b50` 2.4 |
| Firing positions | 0 | 9 | 23 | 17 | 0 | 0 | 0 | 8 / 6 | none |
| Decisions and behaviours | 8 | 60 | 16 | 154 | 0 | 0 | 358 | 31 / 15 | 3 (6.4), `1af810` 2.5 |
| Aiming and firing | 6 | 58 | 45 | 88 | 2 | 0 | 1 | 20 / 14 | 1 (10.5), `1f6090` |
| Dialogue | 9 | 31 | 9 | 21 | 1 | 0 | 1 | 20 / 16 | 2 (12.0), `20c440` 9.6 |
| Movement and steering | 7 | 31 | 19 | 39 | 0 | 2 | 6 | 12 / 12 | 1 (4.5), `2980d0` |
| Path search | 1 | 28 | 40 | 15 | 0 | 0 | 6 | 22 / 16 | 2 (20.3), `270930` 15.7 |
| Command scripts | 52 | 66 | 18 | 39 | 5 | 0 | 16 | 24 / 20 | 3 (5.0), `277a00` 2.6 |
| Squads and encounters | 50 | 44 | 41 | 47 | 0 | 0 | 3 | 26 / 23 | none |

The actor and unit seam is the AI's outer edge and is the same under every
option: 180 AI functions are called from outside (95 from HaloScript
builtins, 47 from units, bipeds, weapons, vehicles and damage), and the AI
calls 268 functions outside itself, 220 of them lifted
([ai-port-plan.md](ai-port-plan.md), "Interfaces"). The control hand-off is
`1e4390`, in the actor update.

Four facts decide the boundary.

| Fact | Consequence |
|---|---|
| Every store is read across subsystems: 380 behaviour functions touch `Actor`, 128 touch `PropRef`, 38 `Track`, 22 `Clump` (note, "Which stores") | no AI array can leave guest memory while any behaviour is retail; records keep retail's layout under every option but the full port |
| Any cut inside the AI is wide: 110 to 231 owned functions are called from retail code (note, "The seam") | a boundary is a rule for two copies of a function, not a list of a few calls |
| 358 of the 483 behaviour functions are table roots, 8 are called from outside the AI, and the group calls 154 other AI functions | behaviours are leaves over everything else: they are replaced one descriptor at a time and never need a port to be changed |
| Path search is the one large clean island: `270930`, 15.7 KB, one caller (`1f8a70`), 5 shared written globals | it moves whole |

### The actor's tick across the boundary

`actors::actor_update` is one actor's update; row 3 calls it for five actors a
tick. The right column is the side under option B.

```mermaid
flowchart TD
  R[row 3: 1c83c0, Rust] --> SQ[201c80 squads: retail]
  SQ --> CL[268510 clump upkeep: Rust]
  CL --> A[1e2f50 actor loop: Rust]
  A --> S[sense: 25a380 perception, 262ba0 266640 267c50 targets, 26dde0 firing positions: Rust]
  S --> D[decide: behaviour dispatch 1a6f70 1a7cc0 1a82d0 1a8320 in Rust]
  D --> CB[descriptor callbacks, 204ca0 squad, 258660 command script: retail]
  D --> Q[queries back: props, targets, firing positions, 270930 path request: Rust]
  D --> X[act: 1f3190 1f38c0 look, 298370 move, 1fc7e0 fire: retail]
  X --> U[1e4390 control hand-off to the unit: Rust]
  A --> DQ[20fb30 dialogue queues: retail]
  DQ --> F[293830 flock slots: Rust]
```

### Two copies, one state

The rule that makes a cut this wide cheap (**Design**; it is rule (c) of
[sim-rewrite.md](../sim-rewrite.md), "Who owns state", applied to the AI):

| Case | What runs |
|---|---|
| Rust calls an owned function | the port |
| Retail calls an owned function that only reads | the lifted copy stays; both read the same guest record |
| Retail calls an owned function that writes, or whose answer the port changes (a raised limit, a better score) | an `Entry` hook marked `replaces_guest`; the lifted copy is pruned |
| Rust calls a retail function | `x::<group>::f<addr>`, a guest call |

Each thread reuses the storage for bitmap, salt and record reads. A smaller
read borrows only its own prefix. A failed slot read clears that prefix
before decoding, so a prior slot cannot supply the record.

The AI's arrays stay in guest memory in retail's layout and `Ai` reads
them in place (**Built**). A crossing moves no whole array:

```
 crossing in                     the port runs                  crossing out
 (Ai::refresh)                   (Pool::get / get_mut)          (Ai::scatter)
 ┌───────────────────────┐       ┌─────────────────────────┐    ┌───────────────────────┐
 │ per array: header,    │       │ first touch of a slot:  │    │ the dirty slots the   │
 │ bitmap, set bits'     │ ───▶  │ its record read through │──▶ │ pool holds, then the  │
 │ salts; the blocks     │       │ the GuestReader, kept   │    │ header words; the     │
 │ no record             │       │ until the next crossing │    │ blocks                │
 └───────────────────────┘       └─────────────────────────┘    └───────────────────────┘
```

| Part | Where | What it does |
|---|---|---|
| `Pool::in_place` | `sim-world/src/pool.rs` | a pool built from salts and a `Source`; a live slot's record is a `OnceLock` filled from the source the first time `get`, `get_mut`, `iter`, `free` or `encode` reaches it |
| `Pool::get_loaded` | same | the record if the pool holds it, never reading the source: what a scatter writes |
| `Ai::refresh` | `sim-ai/src/guest.rs` | each array's header (one read of its `0x4c` bytes), bitmap and set bits' salts (`Take::InPlace`; `read_salts` reads the salts that share a page in one plain span); the blocks and words as before, the pointer globals and words in six runs read once each (`Globals`) where the memory allows plain spans ([guest-layout.md](../../hooking/guest-layout/guest-layout.md), "Span accesses") |
| `InPlace<T>` | same | the `Source`: `T::SIZE` bytes at `data + i * T::SIZE`, through the process's `GuestReader` |
| `reading` | same | a crossing in (`Callouts::memory` in the row, the entry's `Cx` in `run_entry`) installs the reader over its `Cx` and holds the returned `Reading`; on the process's memory (`Cx::process_memory`, the runtime's) the reader stays after the crossing for a load outside one (a world save), on memory the entry owns (a harness's) the drop puts the previous reader back, so no entry handle outlives its entry |
| `read_game`, `Entry::reads_no_game`, `Entry::reads_only_engine_mode` | `sim-bridge/src/sim_ai_entries.rs`, `sim-ai/src/entry.rs` | an entry's crossing in reads the engine's globals (`engine::game_seam::ai_view`, which reads the engine object at `[0x55e4d0 + 4 * [[0x4e9ae8]+0xc14]]` and its virtual table), the game time and the stream's word, and its crossing out writes the stream back (`GameReads::Full`). An entry whose retail body reads none of the game (`reads_no_game`: the player slot walks `1c7fe0`, `1c8390`, `1c8150`, `1c8180`, which read only the slot block `[0x4f55cc]`) reads and writes none of them; one whose body reads only the engine mode (`reads_only_engine_mode`: `1c80f0`, `1c8010`, which test `[[0x4e6948] + 8]` first) reads that word alone. `1c7fe0` runs at a multiplayer map's load (`14b5ea`), where the engine index names a table word that is no engine object yet |
| `set_reader` | same | a harness's reader, over memory it keeps |
| `Ai::import` | same | every record now (`Take::Whole`): the harnesses' read, whose memory is gone after it |
| `Ai::refresh_with` | same | a watched crossing: a pool whose global names the array the last crossing read (`PoolPlace`), which holds no write of its own and whose header, elements and bitmap the `Unwritten` source vouches for, is kept as held, loaded records and all, and so is a block whose bytes the source vouches for (`Watched::blocks`) and the spawners (`Watched::spawners`); every other pool and block, and every word, as `Ai::refresh` reads it. The flock tables are read and decoded again only when their bytes changed (`Watched::flock_tables`) |
| `retain_records`, `Pool::keep_loaded` | `sim-ai/src/guest.rs`, `sim-world/src/pool.rs` | a pool the watched crossing reads again (a page of its array was written) keeps the records the held pool had loaded for each slot whose salt is the same and whose element the source vouches for, when the array did not move and the pool holds no write of its own: one actor written does not cost the others their loads (`RECORDS_KEPT`). Debug builds check each kept record against the guest's element |
| `scatter_pool`, `store_runs` | `sim-ai/src/guest.rs` | The writer skips matching 64-byte blocks and finds the exact changed bytes inside the first differing block. It joins changes separated by fewer than 16 equal bytes. A record borrowed with `get_mut` and left unchanged writes nothing, so its pages stay unwritten for the next watched crossing. Bitmap words and allocation state also update only on a difference. |
| `Watched::blocks`, `scatter_block` | `sim-ai/src/guest.rs` | the seven blocks (the globals, player slots, dialogue, path references and the swarm, flock and script globals) with the bytes the guest held at the last read or scatter: a watched crossing keeps a block whose address is the held one and whose bytes `Unwritten` vouches for (`BLOCKS_KEPT`; they are part of `Ai::read_span`), and a scatter of a block that encodes to the held bytes stores nothing and reads nothing (`BLOCKS_SKIPPED`), else it compares with the guest's bytes and stores when they differ (`BLOCKS_COMPARED`). Debug builds check each kept or skipped block against the guest. A store's blocks equal its held bytes from each crossing in to the port's first write, and a port's change is scattered before any guest code runs (`GuestHost` scatters before each callout and reads back after), so the held bytes are the guest's at every scatter |
| `read_home`, `write_home` | `sim-ai/src/guest.rs` | the player slots past the guest's two (`Ai::more_player_slots`) and their home in guest memory (`set_more_player_slots_home`, mapped by `sim-bridge`'s `sim_ai_entries`): every crossing in reads the home's `0x18c` bytes (outside the write watch and `Ai::read_span`) once a crossing out has written its first word; every crossing out stores the slots when the home's bytes differ. No home, nothing read or stored ([ai-port-plan.md](ai-port-plan.md), "Fixed counts") |
| `Watched::spawners` | `sim-ai/src/guest.rs` | the five swarm spawners' address and records as the guest held them at the last read or scatter: a watched crossing keeps them when the address and records are the held ones and the source vouches for their bytes (they are part of `Ai::read_span`); a scatter of records equal to them neither encodes, reads nor stores (`SPAWNERS_SKIPPED`; debug builds check them against the guest), else it compares with the guest's bytes and stores when they differ. Every read of the store sets them, so a guest write the store has read is never skipped over |
| `AiReads` | `sim-bridge/src/ai_reads.rs` | the watched crossings in, one reader each for `run_entry` and a callout's seam (`import_ai_watched`): a write watch over every pool's array and every block (`Ai::read_span`), drained at each crossing; it vouches for a store any reader read at or after this reader's previous drain (`Watched::read_at`, a drain in the process-wide sequence of `sim-bridge/src/object_writes.rs`; a store read before a nested crossing's drain is read whole) |

The crossings in are `enter` and `body` in `engine/src/ai_update/row.rs`,
`import_ai` and `import_ai_watched` in `sim-bridge/src/world.rs` (a row's
seam and a callout's),
`take_stores` in `sim-bridge/src/sim_ai_host.rs` and `run_entry` in
`sim-bridge/src/sim_ai_entries.rs`. Every crossing out scatters first, so
a refresh drops what the pool held and loses nothing. `run_entry`'s
crossing in, a row's callout and a port's callout (`take_stores`, over
the entries' reader) keep the pools the guest left alone since
that reader's last crossing (`AiReads`), loaded records and all, and in a
pool the guest wrote they keep each loaded record whose element's pages
no store reached, so a port that calls out between two actors does not
read them again: the scatter stores a record's changed bytes, a pool's
valid byte and allocation state, a block and the spawners only when the
guest's bytes differ, so a crossing that wrote nothing to a pool leaves
its pages unwritten. A slot never loaded is the guest's record already:
the scatter skips it even when it is dirty.

```
 crossing out                       guest code                 crossing in (watched)
 store_runs: changed bytes only ──▶ stores land in the watch ──▶ pool untouched: kept whole
                                                                 pool written: header, bitmap,
                                                                 salts read; loaded records on
                                                                 unwritten pages kept
```

A port's callout to a callee that reads and writes no store moves none:
`x::call_level` sets `Args::storeless`, and `GuestHost::callout` then
neither scatters before the call nor reads back after it. The level
lookups of `x::coll` (a point's leaf and cluster, a cluster's flags,
planes and matrix bit, the sphere and segment tests) are such callees;
perception calls them for every actor and everything it notices.

A load takes guest memory for itself, so a slot loaded inside a memory
closure would take the runtime's memory lock twice. The crossings' own
closures (`refresh`, `scatter`) touch no unloaded slot, and a load inside
one panics by name. The swap of `Ai` around a callout (`exchange`) moves
the pools' slot vectors and the blocks, not records.

Headroom ([sim-rewrite.md](../sim-rewrite.md), §1): a crossing's cost is
the header, the bitmap and two bytes per live slot, whatever the record
size or the slot count, and a tick reads only the records its ports
touch. A larger actor array costs a crossing its salts, not its records.

### A handle to a free slot

Retail reads a record by a handle's low word, with no salt or free check,
and `datum_delete` (`16ba40`) zeroes only the salt word: a handle the guest
still holds to a freed slot reads the element as it was left. The port
reads every guest handle through one accessor, `sim-ai/src/slots.rs`, and
does the same:

| Read | What the caller gets |
|---|---|
| a live slot, any salt | the pool's record |
| a free slot (`slots::at`, `slot!`, `cx.actor`, `l2::prop`, ...) | a gap logged once per call site (`file:line`, by `#[track_caller]`), then the element as the guest's array holds it (`Pool::load_slot`) |
| a free slot, written (`slots::at_mut`, `slot_mut!`) | the same, in a copy (`Ai::stale`) the rest of the crossing reads and writes; the scatter writes live slots only, and the slot's next `datum_new` clears the element |
| a pool with no guest array (a harness's `Take::Whole`, an array the guest has not made), or an element whose read faults | zero bytes, as an unmapped guest read; the fault is a gap once per array |
| `slots::delete` of a free slot | a gap at the call site and nothing changes: retail clears the salt again and drops the live count by one, a count a pool (its live slots) does not hold |
| `l2::handle` of a free slot, for a call that takes a handle | a gap at the call site and `Handle::NONE`, which the callee refuses as stale |
| a free object slot (`cx.obj`, `cx.obj_mut`) | a gap at the call site, then `ObjectTable::stale_at`: the header the delete left (the table's own for a slot freed since its last scatter, else the guest's) and `body_size` bytes at its body address, through the crossing's reader (`guest::ReaderMem`) |
| a free player slot (`cx.player`) | a gap at the call site, then `PlayersState::stale_at`: the player as freed since the last scatter, else the guest's element |

`Ai::stale` is emptied at every crossing in (`read_in`), never saved or
hashed. A slot the port freed this crossing reads the guest's bytes from
the start of the crossing, not the record the free dropped.

Tests set `H2_GAPS=panic`; `logging::gap::carry_on` runs a closure with
its thread's gaps logged, for a test of what a caller does after the gap
(`sim-ai/src/slots/tests.rs`).

## Interfaces

### The options

| | A: frame and islands | B: senses and routes (recommended) | C: all of it |
|---|---|---|---|
| Rust owns | row 3, the actor loop, lifecycle and notices, the store's allocation and limits, the path search island | A, plus perception, props, targets and clumps, firing positions, path build and path refs | all twelve subsystems; the six lanes of the port plan |
| Stays retail | about 404 KB: everything an actor senses, decides and does | 314.6 KB: behaviours, aim and fire, movement, dialogue, command scripts, squads and orders, swarms and flocks past their written heads | nothing |
| Owned KB (fn) | 57.2 (182) | 146.9 (464) | 461.5 (1,460) |
| Still to write | 28.5 KB, 115 fn | 95.9 KB, 320 fn | 398.4 KB, 1,273 fn |
| Rust calls retail AI | 14 calls per actor update, 3 per tick; 106 functions in all | 10 per actor update (`1a6f70` `1a7cc0` `1a82d0` `1a8320` `204ca0` `258660` `1f3190` `1f38c0` `298370` `1fc7e0`), 2 per tick (`201c80` `20fb30`); 105 functions in all | none |
| Retail calls Rust | `1f8a70` into `270930`; 81 actor helpers from retail AI, 35 from outside | 183 functions from retail AI over 979 sites (542 in behaviours), 37 from outside; 94 of them are 128 bytes or less and stay as two copies | 180 entries from outside |
| Calls out of the AI | 82 (63 lifted) | 130 (107 lifted) | 268 (220 lifted) |
| Lanes | 10 | 27 | about 67 ports, then gates G1 to G4 |
| Records | guest layout | guest layout | Rust layout after G4 |
| Enables | actor, prop, squad and swarm limits as `Limits`; how many actors update a tick; routes with no 64-node or 4-waypoint cap | A, plus perception whose cost is ours to batch across actors and players, target scoring and firing-position choice we can change, navigation for larger and converted maps, new behaviours over typed knowledge | any change, typed AI state for stats and theatre, no lifted AI in the image |
| Does not enable | changing what an actor notices or whom it shoots | a new record layout; batched movement or aiming | |

A is B's first ten lanes, so choosing B does not delay A.

### Recommendation: B

| Reason | Number |
|---|---|
| It owns what grows with the lobby and the map: perception and targets are per actor per prop, routes are per map size | 147 KB owned, a third of the AI |
| It leaves the part that is retail's character and is cheapest to change in place | 120 KB of behaviours, 358 of them table roots; one descriptor slot replaces one behaviour |
| It leaves the parts welded to code that stays lifted | aim and fire call 58 functions outside the AI and movement 31 (units, animation, collision, Havok); command scripts, squads and orders have 102 entries from outside, 85 of them HaloScript builtins, while the VM is lifted |
| Half the perception and knowledge work is done or unhooked | 49.7 of 146.9 KB written; 61 written functions wait for a hook or a caller, not a port |
| C buys a record layout and costs four times the code | 398 KB against 96 KB; no measured cost sits in the behaviours |

Past B, a subsystem moves only when a feature needs to change it. Movement
is the first candidate (34.5 KB, 19 inbound functions), then aim and fire.

Better AI under B is three seams, none of them a port:

| Change | Where |
|---|---|
| a behaviour's choice or timing | its descriptor's slot in the behaviour table (`x::ai::behaviour_hook` calls the slots at `+0x1c` to `+0x34`); a Rust function takes the slot |
| what an actor notices, whom it prefers | `perception`, `targeting` (`265d30` is hooked) |
| where it stands and how it gets there | `firing_positions`, `path` |

## Rules and limits

### Lanes for B, in order

Every lane follows [ai-port-plan.md](ai-port-plan.md), "Rules for every
lane". A range is the unwritten functions of the census between the two
addresses, inclusive. Lanes within a stage are independent.

Stage 1, the frame and the island (option A):

| # | Lane | Functions | Size | Done when |
|---:|---|---|---|---|
| 1 | Store in place | `sim-ai/src/guest.rs` (`import`), `engine/src/ai_update/row.rs` (`exchange`), `sim-bridge/src/sim_ai_entries.rs` | design, then code | a callout and an entry move no AI array; row 3's differentials pass |
| 2 | Hook the written frame | entries for `1c8d20` `1c9290` `1c9500` `1c95d0` `1c9c80` `1c9a00` `1df5d0`; check `1c7790` `1c7fa0` `1c8940` `1c89b0` `1dfae0` are reached | 7 entries | each is `replaces_guest` or listed as a two-copy reader |
| 3 | Hook the written senses | entries for `25a130` `25aa10` `25aba0` `25ac00` `25bba0` `25bc20` `25bcb0` `25bcf0` `25bf10` `25c3e0` `25c440` `25c9d0` `25cb60` `25cca0` `25d420` `25d610` `25d670` `25d970` `25da00` `263ed0` `26dbd0` `26def0` `249c20` `249d60`; rebind `x::ai` `25c050` `25c170` `25d770` `26b230` to their ports | 24 entries | as lane 2 |
| 4 | Path request | `270930` `270d90` `26f3f0` `270400`; bind `RouteCut` and `Cut` (`2104b0` `210690` `2c0d60` `2c1fb0` `26ccb0` `26c590`) as `x::` | 4.1 KB, 4 fn | `270930` is `replaces_guest`; its caller `1f8a70` stays retail |
| 5 | Path search rest | `2c0bf0` to `2c4de0` (`2c0d60` is 3.7 KB of it) | 4.8 KB, 10 fn | no `x::` call from `path::route` |
| 6 | Top, first half | `1c7790` to `1c9f30` (`1c7450` is the animation group's and is not the AI's) | 4.8 KB, 21 fn | |
| 7 | Top and actors, tails | `1ca130` to `1cabc0`, `1e4c70` to `1e54d0` | 3.8 KB, 26 fn | |
| 8 | Actors, lifecycle | `1df640` to `1e0d50` | 5.6 KB, 14 fn | |
| 9 | Actors, update helpers | `1e0dc0` to `1e4be0` (holds `1e4390`) | 5.8 KB, 39 fn | |
| 10 | Limits | a `Limits` value into the allocators `1c7790` `1dfae0` `25c170` `28d930`, and hooks on the retail ones `200930` (squads) and `257d00` (command scripts); list every retail loop bound or mask that repeats a count | design, then code | `Limits::RETAIL` passes the differentials; the list of fixed counts is in the port plan |

Lane 2's seven are `replaces_guest` entries (`sim-bridge/src/sim_ai_entries.rs`, points `AI_FRIENDLY_RAY` `AI_FRIENDLY_ARC` `AI_UNIT_OF_OTHER_TEAM` `AI_KILL_NOTICE` `AI_INJURY_NOTICE` `AI_PROPS_REFRESH` `AI_TEAM_RELATION`). `1c89b0` and `1c8940` have only written callers; hooked `1c8d20` and `1c9290` reach them. `1c7790` has no direct caller (a lifecycle-table slot), so `1c7790`, `1c7fa0` and `1dfae0` are two-copy readers until lane 10 hooks the allocators; the guest copy allocates and the Rust copy is proved by its differential.

Stage 2, senses and routes:

| # | Lane | Functions | Size |
|---:|---|---|---|
| 11 | Path refs | `210020` to `210d60`, `271e50` to `271fd0` | 3.6 KB, 25 fn |
| 12 | Path build, first half | `26f150` to `270640` less lane 4's two | 4.2 KB, 19 fn |
| 13 | Path build, second half | `270750` to `271630` less lane 4's two | 3.3 KB, 7 fn |
| 14 | Firing positions, evaluation | `26c120` to `26d570` | 5.8 KB, 15 fn |
| 15 | Firing positions, sets; perception's last | `26d9c0` to `26e370`, `25dd50` | 4.0 KB, 11 fn |
| 16 | Clumps, upkeep | `2683f0` to `269da0` | 5.8 KB, 18 fn |
| 17 | Clumps, membership | `269de0` to `26b630` | 5.8 KB, 23 fn |
| 18 | Clumps, queries | `26b660` to `26bfa0` | 2.3 KB, 19 fn |
| 19 | Props, first | `25e430` to `25f7b0` | 5.7 KB, 11 fn |
| 20 | Props, second | `25fb60` to `260670` (`260670` is 3.0 KB) | 5.6 KB, 14 fn |
| 21 | Props, third | `261280` to `2628f0` (`261510` is 2.0 KB) | 5.8 KB, 14 fn |
| 22 | Target refresh | `262a30` to `264210` (`262ba0`, a step of the actor update) | 5.1 KB, 13 fn |
| 23 | Target scoring | `264b50` to `266540` | 3.6 KB, 6 fn |
| 24 | Target selection | `266640` to `267a80` (`266640` is 2.9 KB, a step of the actor update) | 5.1 KB, 9 fn |
| 25 | Target upkeep | `267c50` (a step of the actor update) | 1.9 KB, 1 fn |

Stage 3, closing the boundary:

| # | Lane | Work |
|---:|---|---|
| 26 | Behaviour slots | `behaviour::table` owns dispatch and stack changes. `behaviour::callbacks` handles local actions and notifications. Other slots use declared descriptor calls |
| 27 | Close | every owned function is hooked or a named two-copy reader; `x::ai` holds only the 105 retail callees; the owned windows leave the lift where no retail caller remains; [ai-port-plan.md](ai-port-plan.md) lanes 4 to 6 and gate G4 are deleted |

### Limits

- Swarms and flocks stay as they are: 23 written functions (21 live), no further lanes. Their arrays' counts are in lane 10.
- A two-copy reader is proved the same as any port, by its differential; the lifted copy is not pruned.
- The written senses (lane 3) are hooked in `perception.rs` and `firing_positions.rs` (`sim-bridge/src/sim_ai_entries.rs`, `SENSE_POINTS`), each `replaces_guest` but three. `25bcb0` and `25bcf0` retain their guest entries. Their helper `25d020` takes the destination reference in slot 3 and the reporting reference in slot 5. The latter supplies the initial level (default 2), newer observations and track direction. `25d610`, `25d970` and `25da00` take the prop reference's record (`[ecx+0x18]`, `[eax+0x24]`), not its handle; their thunks turn the pointer into the slot with the array's data (`[[0x502418]+0x44]`, `0x3c` a record), and the differential names the record with `PROP_REF_RECORD | slot`. `25d670` is a two-copy reader, not hooked: it answers a guest pointer into the prop or track array, which the Rust copy cannot give. `x::ai` `25c050`, `25c170`, `25d770` and `26b230` call their Rust ports; `25c170` is still not installed as a hook (the guest allocates its prop arrays).
- The dialogue pattern island is ported after the census ([2026-11-29](notes/2026-11-29-ai-census.md)), whose subsystem table still counts dialogue as unwritten. It is hooked at its entry `20c440` (`AI_DIALOGUE_EVALUATE_PATTERN`, `replaces_guest`), which the retail dialogue event `20cbd0` and reply `20cdc0` call for each pattern.

  `sim-ai/src/dialogue.rs` ports it with its matchers `20bbb0` (the 25 cause and subject types), `20c2f0` (AI type names) and `20bb70` (turrets). No guest caller of those three remains, so the differential oracle gives them entries of its own, as it does `25d020`. Those entries read the weight pointer before the call and write it back after.

  The matchers read the unit's weapon slot (`cbd50`) from the object body. They take the vehicle a unit rides from `top_tail::ai_get_root_vehicle` (`1caa10`) over `l2::object_get_root_object` (`baf40`). That runs the biped update's parent walk `sim_objects::biped_leaves::carrier` over the AI's object reads, as the AI's other callers of `baf40` do.

  The speaker searches are implementation details of `evaluate_pattern`, with no `PORTS` rows or guest callees of their own:

  | Module | Ports |
  |---|---|
  | `dialogue::eligibility` | `20d8c0`, the line a unit says |
  | `dialogue::nearby` | `20e720`, `20e460`, `20e580`; the AI-index walk `272d90`, `272e20` with its squad and group walks `204d30` to `204e10` and `272b70`; the actors near the subject over the clumps, `1e4770`, `1e47d0` |
  | `dialogue::groups` | `20ea60`, `20ec80`, `20eeb0` |
  | `dialogue::facts` | the actor facts the searches share |
  | `dialogue::selection` | the choice: `Line::hear` asks a candidate for the line, `Best` keeps the best score above 0 and answers the four values in a `SpeakerSearch` |

  The seat walks are Rust: `sim-ai/src/seats.rs` lists a unit's seats and those of the units it carries (`c8b80`, which is `c8a40` from a count of 0) and finds a seat's occupant (`c8f60`, the first child that is a unit with that seat word) from the object bodies. The last-man matcher, the vehicle search and the look's far reach (`263810`, targeting) share them; `x::unit` has no wrapper for either and the AI row declares no callee for them. The last-man and vehicle-search differential cases (`20bbb0` type 21, `20c440`) seed a real seat chain, so the lifted callers run the nested originals over it. `263810`'s cases cannot reach its seat walk (its floats come in `xmm`), so its unit tests cover the occupants there.

  The AI reads world position (`b9dd0`), orientation (`b9fc0`) and the outermost parent (`baf80`) from its object table. The wrappers in `x::obj` call the guest when the table cannot supply a required field. See [ai-port-plan.md](ai-port-plan.md), "Object position".

  The clump membership ports run in Rust on the path the `ai` World row takes, `sim_ai::update::ai_update`. There `268510` takes the aging passes `26a210` and `26b290`, perception takes `26ace0` and the notices take `26ae30`, and the `x::ai` wrappers of the four are the ports themselves. The AI row declares no callee for them, and `clumps::tests` runs `clumps_update` over a clump on a host that fails at a guest call of any of the four. The guest-memory body `engine::ai_update::maintenance` still calls the guest for `26a210` and `26b290`, and only `ai_update::run` and the differential tests reach it, because the driver runs the `ai` row as a World row.

  `269870`, the pass before them, still calls the guest for the object iterator.

  The stun reaches its actor through two ports with retail's registers. `1c9e10` takes the object in `eax`, a pointer to three direction floats in `edi` and the amount in `xmm0`. `top::ai_handle_stun` checks that the AI is enabled, reads the actor from the object body (`+0x12c`) and runs `actor_helpers::actor_handle_stun_at`, which is `1e28b0`. The amount is compared with the character's limit first, so `edi` is read only for an amount above it, and a direction of length 0 becomes the forward vector.

  No hook is installed for either address, so the lifted `1c9e10` and `1e28b0` still run in the game. `actor_helpers::actor_handle_stun` takes a direction array for Rust callers. The differential harness calls both ports through entries of its own in `oracle::entry_of`, with cases in `tests/differential/top.rs` and `actor_helpers.rs` that leave `edi` unmapped where retail never reads it.

  The World row calls the actor helpers directly for team changes, detachment, deletion, weapon trades, combat and weapon checks, erasure, object lookup, position sampling and boost. The team change (`1e1150`) passes the swarm in `eax` and the team in `si` to `290bf0`. The firing position check (`262890`) reads the actor's recent keys in Rust.

  Targeting reads the charge, weapon and vehicle properties through `actor_tail` (`1e4f90`, `1e5240`, `1e5450`). Clump upkeep passes the observation's `0x6a` bytes to `perception::prop_state_refresh` (`25ccd0`), leaving the adjacent two bytes intact. The reference frame, squared distance and sector trace (`210310`, `210a30`, `26d290`) use `path::refs` and `firing_positions::eval`. Only a trace that returns an output word writes it.

  A campaign notice can call the guest before it provokes an allegiance (`1df950`). The carrier’s team goes in `di` and the victim’s in `bx`, since each direction has its own flag. `pair_timers::provoke_live` reads the live table at `[4f55ec]` after those calls and writes only the first matching timer's ticks left at `+0xe`. The AI's game snapshot stays read-only.

  The guest calls that remain:

  | Call | Made by |
  |---|---|
  | `15e020`, the engine's allegiance test | `1df560` and `20f040`, in mode 2 only |
  | `20e190`, the player weighting | `dialogue::player_weighting`, only to fill the actor's cache; a unit with no actor, or one whose weighting is cached this tick, is answered in Rust |

  The AI-index walk has three named gaps where retail reads past its data. A free squad group slot reads as a group with no links, which ends the walk. A group below the walk's root with no parent ends it, and an actor index past the actor array names none.
- A raised limit is safe only for a count no retail function repeats as a constant. [ai-port-plan.md](ai-port-plan.md), "Fixed counts" lists them; one that exists puts its function on the owned list.
- The Halo 1 hold on `1a7cc0` uses `Host::behaviour_held` for the World row and lifted callers. The movement hold uses the raw hook on `1e4390`. See [Behaviours](ai-port-plan.md#behaviours).

## Evidence

- Every number: [notes/2026-11-30-ai-boundary.md](notes/2026-11-30-ai-boundary.md), with the method.
- The per-actor call order: `crates/engine/sim-ai/src/actors.rs`, `actor_update` (**Code**).
- The windows and the behaviour table: [notes/2026-11-29-ai-census.md](notes/2026-11-29-ai-census.md).
- What a port's callout costs under AI waves, before and after the storeless and watched callouts: [notes/2026-12-03-ai-waves-callouts.md](notes/2026-12-03-ai-waves-callouts.md).

## Not verified

- That the fixed-count scan is complete: it reads only the functions that load an array's global ([ai-port-plan.md](ai-port-plan.md), "Fixed counts").
- The cost of one hook crossing with the store in place. A count of crossings per tick on a campaign encounter, after lane 1, decides which small readers are worth a hook.
- "Live" and "not reached" come from a name match over Rust source, not a compiler's call graph.
- That a behaviour descriptor's slots are the only way a behaviour is entered (8 behaviour functions are called from outside the AI).
- Lane sizes assume about 6 KB of guest code a lane; no lane of this list has been run.

## Related

- [ai-port-plan.md](ai-port-plan.md): the store, the skeleton, the `x::` binding and the rules every lane follows.
- [sim-rewrite.md](../sim-rewrite.md): "Headroom" and "Who owns state".
- [islands.md](../../tools/notes/islands.md): the islands of the whole image.
- [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md): the AI slice among the others.
