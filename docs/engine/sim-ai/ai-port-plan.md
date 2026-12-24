# AI: design and port plan

Status: Design. Nothing here is built; the six systems of `engine/src/ai_update/` are the only AI Rust and they run over guest memory.
Code: `crates/engine/sim-ai` (new). Tests: `crates/engine/sim-ai/tests/differential/` (new).
Switch: none.

Measured at: `5348c1698`, on the clang tier's C shards built 2026-11-28 ([the census](notes/2026-11-29-ai-census.md)).

```text
 AI in the lift: 1,485 functions, 471 KB, 180 entries called from outside, 418 table roots

 lane 6 behaviours            ██████████████████████████  123 KB  491 fn   115 descriptors, shallow
 lane 2 perception, targets   █████████████████            81 KB  231 fn   tallest tree (13)
 lane 1 store, top, actors    ████████████████             74 KB  257 fn   46 entries, swarms, flocks
 lane 3 paths, movement       ██████████████               67 KB  137 fn   most x87 trigonometry
 lane 4 aim, fire, dialogue   ██████████████               65 KB  133 fn   unit control
 lane 5 squads, scripts       █████████████                61 KB  236 fn   85 HaloScript entries
```

[ai-boundary.md](ai-boundary.md) sets which of these lanes are ported and which stay retail. Slice A of [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md) as six lanes that
write at once and wait for nobody. `sim-ai` owns store kind 8, `Ai`, and row
3 of the schedule. The one rule: a call that leaves a lane's own function
list is written against a name the coordinator binds, so no lane needs
another lane's code, the unit lanes' code or the script lanes' code to
finish its port.

## How it works

### The census

A function belongs to a lane by its address window; the note lists every
function by lane and height, each lane's entries by caller, and the data
tables that root functions no code calls.

| Lane | Pieces (windows in the note) | Fn | KB | Tallest | Entries from outside | Table roots | Called by other lanes | Draw the seed | Use x87 |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | top, actors, swarms, flocks | 257 | 74 | 8 | 46 | 19 | 92 | 15 | 37 |
| 2 | perception, targeting, clumps, firing positions | 231 | 81 | 13 | 1 | 23 | 96 | 2 | 52 |
| 3 | path refs, path build, path search, movement | 137 | 67 | 7 | 8 | 9 | 55 | 3 | 43 |
| 4 | look and aim, fire, dialogue | 133 | 65 | 9 | 15 | 0 | 53 | 11 | 36 |
| 5 | squads, orders, command scripts, script commands, recorded animation | 236 | 61 | 6 | 102 | 10 | 57 | 3 | 35 |
| 6 | behaviours, action behaviours, joint behaviours | 491 | 123 | 5 | 8 | 357 | 16 | 38 | 107 |

The count differs from the map's 1,426 functions and 456 KB. This census
counts the 40 tails the lifter split at unaligned addresses inside AI
windows, and two ranges the owner map gives to the UI that the behaviour
table roots: `0x2551c0` to `0x255b10` and `0x1c2130` to `0x1c2330`.
`0x1c7450`, first in the top window, is the animation group's event
dispatch and stays there.

Who calls in, and what the AI calls out to (distinct functions):

| Direction | Group: functions |
|---|---|
| In (180) | HaloScript builtins 95, units 29, bipeds 12, collision 12, the tick and lifecycle 7, physics glue 6, players 5, weapons 4, devices 4, others 16; a function two groups call counts in both |
| Out (267) | units 53, objects 37, maths 26, collision 19, physics glue 19, devices 13, cache 10, bipeds 9, weapons 8, vehicles 8, UI and seat state 8, debug draw 7, datum primitives 7, sound 7, game time 6, CRT 6, allegiance 5, network 5, HaloScript 4, Havok 3, animation 2, models 2, players 1, damage 1, effects 1 |

Three facts shape the lanes.

| Fact | Consequence |
|---|---|
| 454 AI functions have no direct caller; 418 are rooted by a data table, 346 of them by the behaviour table `0x46eeb8` | lane 6 ports descriptors, not call trees; its tallest tree is 5 and 334 of its 491 functions call nothing else in the lane |
| 95 of the 180 entries are HaloScript builtins, 85 of them into lane 5 | lane 5 is the script-facing lane; the others have almost no inbound seam |
| Lanes call each other through 369 functions | the `x::` rule below; no lane order can remove them |

### The update

```mermaid
flowchart TD
  U[row 3: 1c83c0] --> P[1c81c0 player slots L1]
  P --> S[201c80 squads L5]
  S --> M[268510 clump maintenance L2]
  M --> A[1e2f50 actors L1]
  A --> D[20fb30 dialogue queues L4]
  D --> F[293830 flock slots L1]
  A --> A1[pass 1 per selected actor: 1e3b60]
  A1 --> A2[pass 2: 1e34e0]
  A2 --> T[262ba0 266640 267c50 targeting L2]
  T --> C[258660 command script L5]
  C --> B[1a7cc0 behaviours L6]
  B --> PC[25a380 perception L2]
  PC --> LA[1f3190 1f38c0 look and aim L4]
  LA --> MV[298370 movement L3]
  MV --> FR[1fc7e0 fire L4]
  FR --> UC[1e4390 unit control L1]
```

Five active actors a tick get the full update, picked by a cursor in the AI
globals; `engine/src/ai_update/actors.rs` documents the rotation. Pass 2
calls, in address order, `1a6f70`, `1e3790`, `262ba0`, `204ca0`, `26dde0`,
`266640`, `267c50`, `1e36d0`, `258660`, `1a7cc0`, `1a82d0`, `1e3860`,
`1a8320`, `28f700`, then after a conditional return `25a380`, `1f3190`,
`1f38c0`, `298370`, `1fc7e0` and `1e4390` (**E**). The teardown `1e3240`
runs once when AI goes off.

AI state also changes outside row 3: the script row calls the 95 builtin
entries, the object walks and damage call the notices (`1c95d0`, `1c9c80`
and the other unit entries), row 19's game timers call the notice `1c9830`
as a callout, and row 9 (`cluster_visibility`) calls `1c9b50`. Two more tick
rows lie in AI windows and are already Rust: row 4, the recorded animation
`1fb510` (`engine/src/tick_phases/recording_playback.rs` over
`sim_players::screen::Playbacks`), and row 5, the sound history `20b660`
(`tick_phases/sound_history.rs`, `sim_sound::history`). Those rows name
`ai` in their `writes`.

### The store

`Ai` is one `Pool` per retail datum array plus the fixed blocks, in retail's
slot order with retail's salts. Sizes and counts are the arguments of the
allocator calls (**E**, `h2 disasm` at the store address); the counts are
fields of `sim_ai::Limits`, which the store is built with ("Fixed counts"). The datum
array primitive `16b5f0` takes the element size in `edx` and the count in
`ebx` (`16b650` stores them at the array's `+0x24` and `+0x20`); a block
from `163ba0` is one fixed size at `[esp+0x10]`.

The retail name is the string `16b5f0` is passed. Record names are ours (**Design**); a role
marked **S** is from which windows use the array.

| Global | Record | Retail name | Element | Slots | Stored at | Module | AI users | Read from outside the AI |
|---|---|---|---:|---:|---|---|---:|---|
| `[0x4f55d0]` | `AiGlobals` | block | `0x374` | 1 | `1c77d2` | `store` | 114 | units `ca700`, weapons `fd560`, cache `13bff0` `13ca80`, 5 builtins |
| `[0x4f55cc]` | `PlayerSlots` | block | `0x1c` | 2 in the guest, `Limits::player_slots` in the store | `1c77f9` | `notices` | 12 | players `14bc68` (`1c80f0`), `14b5ea` and `14b612` (`1c7fe0`), `14c320` `14c540` |
| `[0x4f55f0]` | `Actor` | `actor` | `0x888` | 256 | `1dfb22` | `actors` | 767 | units `c6990` `c96b0` `caa60` `1147e0`, damage `d5de0` `d8cb0` `d91f4`, biped `dd7d0`, weapon `104150`, `226190`, builtin `2a7240` |
| `[0x50241c]` | `Prop` | `prop` | `0xc4` | 256 | `25c1b3` | `perception` | 77 | none |
| `[0x502418]` | `PropRef` | `prop_ref` | `0x3c` | 1024 | `25c1ec` | `perception` | 237 | none |
| `[0x502414]` | `Track` | `tracking` | `0x124` | 100 | `25c219` | `perception` | 82 | none |
| `[0x502420]` | `Clump` | `clump` | `0x50` | 20 | `1c788a` | `clumps` | 80 | none |
| `[0x502424]` | `Joint` | `joint state` | `0xbc` | 20 | `1c78c3` | `behaviour::joint` | 52 | none |
| `[0x51eca4]` | `FiringSet` | `dynamic firing points` | `0x484` | 15 | `1c78f8` | `firing_positions` | 18 | none |
| `[0x51e9d8]` | `Squad` | `squad` | `0x98` | 335 | `20098f` | `squads` | 78 | none |
| `[0x51e9dc]` | `SquadGroup` | `squad group` | `0x38` | 100 | `2009bc` | `squads` | 20 | none |
| `[0x5044c8]` | `Swarm` | `swarm` | `0x34` | 32 | `28d973` | `swarms` | 42 | none |
| `[0x5044c4]` | `SwarmSpawner` (**S**) | block | `0x190` | 1 | `28d9a2` | `swarms` | 6 | none |
| `[0x51ecb4]` | `Flock` | `flocks` | `0x28` | 10 | `1c7982` | `flocks` | 19 | builtins `2a6200` `2a6270` |
| `[0x502408]` | `CommandScript` | `command scripts` | `0xd4` | 40 | `257d43` | `command_scripts` | 54 | 50 builtins, `2a6980` to `2a8910` |
| `[0x502404]` | `JointCommandScript` | `joint command scripts` | `0x8c` | 10 | `257d70` | `command_scripts` | 10 | none |
| `0x5023fc`, `0x502400`, `0x50240c`, `0x502410`, `0x502428`, `0x50242c` | `CsContext` | words | | | `258a2a`, `2588f3` | `command_scripts` | 21 | the same builtins |
| `[0x4f9398]` | `Vocalisation` | `vocalization records` | `0x54` | 15 | `20b9a2` | `dialogue` | 20 | none |
| `[0x4f939c]` | `DialogueGlobals` | block | `0xfb8` | 1 | `20b973` | `dialogue` | 12 | none |
| `[0x4f93a0]` | `PathRefs` (**S**) | block | `0x640` | 1 | `1dfb70` | `path::refs` | 8 | none |
| `[0x557c6c]` | `FiringPositionOwners` | `actor firing-position owners` | an lruv cache (`13e1a0`: `ebx` `0x100`, `0x400`, hash `25dd20`, equality `25dd30`) | | `1dfb7d` | `targeting` | 7 | none |
| `[0x5044cc]`, `[0x5044d0]`, `[0x5047f4]` | `SwarmGlobals`, `FlockGlobals`, `ScriptGlobals` (**S**) | block | `0x20`, `0x10`, `0x24` | 1 | `1c7851`, `1c7934`, `1c79aa` | `swarms`, `flocks`, `command_scripts` | 15 | none |
| `[0x4f5724]` | `RecordedAnimation` | (`1fb310`) | `0xa0` | 1 | `1fb328` | built: `sim_players::screen::Playbacks` (`engine/src/tick_phases/recording_playback.rs`) | 7 | none |

Globals no allocator names, read or written only by AI functions (**Code**,
roles **S**):

| Address | Written by | Read by | Role |
|---|---|---|---|
| `0x46fc80` | `1e2f50`, `1e34e0` (lane 1) | `273670`, `2736c0` (lane 5) | the actor being updated; `CURRENT_ACTOR` in `ai_update/actors.rs`; initialised `-1` |
| `0x557c74` to `0x557c84` | `200930` sets all five to `-1` | `202e90` (lane 5), `1a7b30` (lane 6) | squad words |
| `0x5047f8` to `0x504938` | `298d90` (lane 3) | `29a190` | a table of `0x14`-byte rows indexed by a word |
| `0x4f5728` to `0x4f5768` | `1fb940` (lane 5); `1c7790` sets `0x4f5768` to `0xffff` | `1fb940` | a recorded animation cache: 16 words and its tag index |
| `0x51e9b0`, `0x51e9b4` | `1caae0` (lane 1) | `1cab80` | a lazily built value and its built flag |
| `0x4f55b4` to `0x4f55bc`, `0x4f55df` to `0x4f55ea` | no direct store seen | lanes 1, 2, 4, 5, 6 | read-only bytes and words; debug switches or set outside the lift |

`0x557c44` to `0x557c48`, read by six behaviours, are words of the
`0x557c40` block `1a7cc0` fills (`edi` `0x557c40` at `1a7ce9`).

The guest arrays are made at `Limits`' counts, or a reservation's, by `engine/src/ai_pools/`
([ai-pools.md](ai-pools.md)); the guest's capacity becomes the `Pool`'s.

The actor is one record of nested blocks. The boundaries are **S**: they
are the bucketed displacements of the functions that index the actor array,
and each lane fixes its own block from its disassembly.

| Offsets | Block | Mostly used by | Known fields (**Code**: `guest-layout/src/actor.rs`, `ai_update/actors.rs`) |
|---|---|---|---|
| `0x000` to `0x090` | `meta` | actors, every lane | active `+9`, team `+0x24`, squad `+0x30`, selected `+0x48`, update level `+0x84` |
| `0x090` to `0x1c4` | `stack`: behaviour layers, `0x40` each | behaviours | the layer's behaviour index is its first word (**E** `1a7cc0`) |
| `0x1c4` to `0x200` | `impulses`: three `0xc` records | behaviours | read by `1a7cc0` |
| `0x200` to `0x4c0` | `state`, `target` | behaviours, targeting | |
| `0x4c0` to `0x640` | `look` | look and aim | |
| `0x640` to `0x700` | `movement` | movement, path | |
| `0x700` to `0x800` | `firing` | fire | |
| `0x800` to `0x888` | `control`, `script` | actors, command scripts | |

Records convert as [sim-world-design.md](../sim-world/sim-world-design.md) "Converting a
byte store to typed records" sets it:

| Step | `Ai` records | Guest readers | Ends when |
|---|---|---|---|
| Port | `record!` with `storage = bytes`; a lane adds a field the first time it reads one | import and scatter are byte copies | every lane has landed |
| Flip | `storage = fields`; `sim-bridge/untyped-bytes.toml` reads 0 for every AI record | none | the outside readers above call `sim_ai` |

Not in the store:

| State | Home | Why |
|---|---|---|
| Behaviour scratch: `0x46f348`, `0x4ee4ec` to `0x4f0a5c`, `0x557c40` | `behaviour::table::Pass` holds the stamp and masks for one call. The selector callbacks read their guest mirrors and the impulse columns | transient |
| `0x46fbe4` (`0xffff`), `0x46fbe8` (`0xfffe`) | constants | nothing stores to them; 111 and 54 AI readers |
| The behaviour table `0x46eeb8` | `behaviour::table` reads the live descriptors. The visit stamp at `+8` and the active stack stamp at `+0xc` are shared with the descriptor callbacks | transient |
| `0x4f0a60` and `0x4f2cc0` (`0x50` a behaviour, 131), read by `1a73c0` | `1a6d80` with `1a6ea0` builds them at init from the descriptors and `0x470e70` | static, derived |
| `0x5044d8` to `0x5047f4` | `Ai::flock_tables` (`flocks::FlockTables`), as `292130` builds it at init (x87 `fsin`, `fcos` through `X87::sin`, `cos`) | static, derived; lane 1 |
| Characters, styles, dialogue tags, the scenario's squads, zones, firing positions, orders, point sets and flocks | `AiTags` (`sim-ai/src/tags.rs`), typed views read at map load by `AiTags::load_guest` through `sim_tags::TagBytes` (`sim_objects::defs::GuestTags` over the guest), with the offsets of `crates/formats/tag-defs-data/defs/*.txt`: the scenario's flocks (`scnr+0x350`), the structure bsp's cluster bytes and planes (`sbsp+0x9c`, `+0x64`), the globals tag's AI block (`matg+0xc8`), every vehicle's flags, kind and seats, every character's parent chain and blocks (`+0x34`, `+0x64`, `+0xcc`, `+0xdc`), the scenario's style palette (`+0x150`) and squad block (`+0x240`, the palette index at `+0x20`) with every `styl` tag's byte `+0x32` and word `+0x24` (what `272a00` answers), and the word at `+0xbc` of each unit, item and projectile definition and at `+0xe6` of a projectile's | static |
| Structure planes and sound tables | `AiTags` and `Lane2Tags` | Character queries can precede BSP activation. `guest::tags` refreshes these views when the active BSP pointer changes. |
| Sectors, links, refs, the 2D BSP, hints, object refs | `Nav`: `tags::pathfinding::PathfindingData` per structure BSP (`crates/formats/tags/src/pathfinding.rs`, [pathfinding.md](../../formats/tags/pathfinding.md)) | static |
| A path being built or searched | `path::Search`, a value on the system's stack (**S**: `2c0bf0` to `2c4e10` name no global of their own) | transient |
| A path an actor follows | the actor's `movement` block | saved with the actor |

A read the views do not hold reads what retail reads there, from guest memory
(`sim-ai/src/tags/retail.rs`), once a gap per site: an index past a block
that retail does not bound (a seat, a region, a plane, a squad, a negative
stance index), a tag of the wrong group (`tag_get` reads any tag's
definition), and views read with no scenario, bsp or globals tag (an entry
that reads no tag). A character's parent chain that loops ends as a chain
with no such block, where retail walks it for ever; a tag in a chain that
`Lane2Tags::chain_block` walks and the views hold no character of ends that
walk (the borrowed block has no guest copy to lend). `1e3b60` for a character with
no block at `+0x34` anywhere in its parent chain (`1e4990` returns 0) goes on
with that null pointer: its only read through it is `test byte [eax], 2`
(`1e3cc5`), the byte at guest address 0, which the game never writes, so the
flags are 0 (**S**: the byte is not read from a running image).

### Behaviours

`crates/engine/sim-ai/src/behaviour/table.rs` runs `1a7cc0` for the World
actor loop and the call at `1e3574` (return address `1e3579`). The latter
uses the `AI_UPDATE_BEHAVIORS` replacement in `sim_ai_entries`. Both check
`Host::behaviour_held` before advancing the update stamp.

| State | Owner and readers |
|---|---|
| Four 64-byte layers and three pending impulses | `Ai::actors`. The stack lookup, impulse insertion, root install, child selection and unwind all use this record. |
| Eligibility | `1a7b30` takes the command script, squad or default mask and intersects it with the applicable object or character style. `1a7ad0` requires both the actor level and target state. |
| Selector input | `Pass` publishes the masks and groups impulses by owner for `1a7030` and `1a73c0`. Each selector gets a zeroed 64-byte request. |
| Transition | A selector can stop, keep its child or nominate a child. `1a8080` selects a layer by parent. `1a80e0` tests entry before retiring old layers from the top down. |
| Action | Acceptance ages impulses via `perception::actor_stimulus_clear` and refreshes the active stack stamp. `1a82d0` and `1a8320` run the action slots around `1e3860`. |

The table has 16 null slots, 44 short descriptors (only a ranking
callback at `+0x10`) and 71 selectors or actions. Only these last two
kinds have enter, leave, event and update slots. The action slots at
`+0x44` and `+0x48` hold count and data on selectors.

`behaviour/callbacks.rs` initialises action requests and runs entry and exit
tests. A rejected request leaves the stack intact. Random durations draw from
the World stream and round at the retail x87 stores. `behaviour/action.rs`
writes the look, pose and target requests on the actor. `behaviour/joint.rs`
clears references in the actor layer and the joint record together.

The remaining callbacks
use `engine::ai_update::callees::TABLE`, including the imported campaign's
uncover hooks. Callback calls operate on the current actor layer or a
request buffer. The dispatcher holds no actor borrow across a callback.

### The skeleton

Lane 1's first push. The other lanes write against this table and do not
wait for it.

| Item | Shape |
|---|---|
| `AiCx<'a>` | `ai: &mut Ai`, `objects: &mut ObjectTable` (`sim-objects/src/table.rs`; `sim_objects::view::Objects` is the guest view), `players: &PlayersState`, `game: &GameState`, `rng: &mut sim_world::Rng`, `tick: Tick`, `tags: &AiTags`, `nav: &Nav`, `host: &mut dyn x::Host` (`Host: Send`; `callout` returns a boxed `Send` future) |
| A ported function | `pub async fn name(cx: &mut AiCx, <register arguments in the order eax, ecx, edx, ebx, esi, edi, ebp>, <stack arguments, lowest first>) -> R`; a function that reaches no callout stays `fn`; `al` is `bool`, `eax` an integer or `Handle`, `st0` or `xmm0` an `f32`; a datum argument is a `Handle`, a record pointer is that record's `Handle` |
| `PORTS` | per module: `&[(u32, &str)]`, guest address to Rust path, one row per function |
| `x::<group>::f<addr>(cx, ...)` | every call that leaves the lane's list; groups are `ai`, `unit`, `obj`, `biped`, `veh`, `weap`, `dev`, `dmg`, `coll`, `havok`, `anim`, `sound`, `fx`, `game`, `players`, `hs`, `seat`, `cache`, `math` |
| `gap!(default, name, addr)` | logs `sim-ai gap: <name> (<addr>)` once and answers `default` (`H2_GAPS=panic` panics); the only body an unported case may have |
| `ENTRIES` | per module: the address, its `Sig` and a thunk returning a boxed future (`Thunk`), for each function called from outside the AI |
| `Mem` | a pointer argument: up to `entry::MEMS` (4) blocks per call, each in a register or stack slot, passed by address and read back (`Args::with_mem`, `x::call_mem`); the case compares them with `Cmp::Mem` |
| `case!` | one differential case: the address, typed seed records, the arguments, the stores compared |

## Interfaces

### How `x::` is bound

`sim-ai/src/x/` is generated by the coordinator from the `PORTS` tables and
the object and script crates' own tables. A lane never edits it.

| Callee | In a differential test | In the game |
|---|---|---|
| An AI function another lane has landed | the Rust port | the Rust port |
| An AI function not landed | the lifted callee on the IR interpreter: scatter, run, import | `gap!` |
| A unit, object, script or physics function with a typed port | the typed call | the typed call |
| The same, not ported by its owner | the lifted callee on the interpreter | a callout seam: a `Callee` on row 3's `World` row (`engine/src/sim_tick.rs`, `Callouts::call`, which is `async`), counted under `[callout_rows]` in `sim-bridge/seam-ledger.toml`; it scatters and imports the callee's declared stores |
| Debug draw `259a0` `259d0` `3ea30`, the console evaluator `2093d0`, the network predicates `6b380` `a7b30` `a7bc0` `690d0` `a7870` | a no-op the case asserts the lifted side matches | not ported: the draw is deleted; `6b380` is `false` under `TickInput` (**S**) |

The interpreter oracle is test code, as the old per-function ports are in
`engine/tests/differential.rs`. A callout seam is another group's lifted
function reached through the ledger; it is never an arm inside an AI
function. When a group's typed port lands its `f<addr>` rebinds and the
ledger line goes. `x` is deleted by a mechanical pass that rewrites each
call site to the bound path, so the final code names no address.

### Object position (`b9dd0`)

`b9dd0` is the call 24 AI sites share (`x::obj::object_get_origin`). The AI reads it from its own object table, with no
guest call, through one helper, `x::obj::object_origin` (`sim-ai/src/x/obj/origin.rs`).

| Object | Answer |
|---|---|
| No parent (body `+0x14` none) | its position, body `+0x64` |
| A parent | the position through the parent's node matrix (body `+0x116` nodes offset, `+0x18` the child's node, `0x34` bytes a node), scaled first unless the matrix scale is the image's `1.0`: `sim_objects::transforms::{scaled, rows}`, the arithmetic of `transforms::world_position_of` |
| A slot the table does not hold live, or a body or matrix that ends short | the guest call `b9dd0` |

A slot is found as the original finds it: `handle & 0xffff`, the salt not compared. The cases in
`sim-ai/tests/differential/obj_origin.rs` run the lifted original against `object_get_origin` and check which cases the typed
read answers and which fall to the guest; every other case that reads a position runs the typed read too. The
mock tests of the callers seed positions in the bodies and assert that no `b9dd0` call is made.

The same module reads the forward and up axes (`b9fc0`, body `+0x70` and `+0x7c`). It rotates only the requested axes using the parent node, without scale or translation. For the outermost parent (`baf80`), `wake_table::root_with` follows `+0x14` and returns the final handle with its salt intact. The differential cases check both results and whether missing data caused a call to the original.

### Units, bipeds, vehicles, weapons

| | |
|---|---|
| AI calls | 53 unit, 9 biped, 8 vehicle, 8 weapon, 13 device and 1 damage functions |
| Most called | units `110ab0` (26 callers), `c8a40` (12), `c8f60` (10), `10f630` (8), `114b60` `cbf60` (7), `d0620` `d0690` `cbd50` (6); bipeds `e6900` (29), `e68c0` (17); vehicles `f5dc0` (4); weapons `fa1a0` (5) |
| The control hand-off | `1e4390` writes the unit's control packet through `c6de0`, `c6ef0`, `cbf60`; the typed target is `UnitPart`'s `control_flags` to `control_aim_assist` (`sim-objects/src/unit_part.rs`), which exists |
| They call AI | 29 unit, 12 biped, 4 weapon, 4 device, 2 damage, 2 vehicle entries: the notices in lane 1, dialogue in lane 4 (`20b140` `20b3c0` `20b5c0` `20ba00` `20d220` `20d570` `20fd50` `20fec0`), seven behaviour queries in lane 6 |
| They read AI memory | the nine object-side functions in the `Actor` row, and `ca700`, `fd560` for the globals |

`sim-ai` depends on `sim-objects`, so the reverse calls cannot be direct.
`sim-objects` declares `trait AiHooks` with one method per entry it calls
(**Design**); `Ai` implements it and the driver passes it to the object
rows. The calls stay synchronous, as retail's are: a queue would move the
notice past reads later in the same object update.

### HaloScript

| | |
|---|---|
| Builtins call AI | 95 entries: 85 in lane 5 (orders `272c90` to `275fc0`, script commands `276050` to `277680`, `201520`, `258340`, `259e70`, the recorded animation's `1fb360` `1fb4c0` `1fb760`), 9 in lane 1, `2963b0` in lane 3 |
| AI calls the VM | `209520` creates a command script's thread (from `257d80`, `257e70`); `209580` runs it (from `258880`); `209490` evaluates an expression (from `290f60`) ([hs_vm.md](../../formats/hs/hs_vm.md)) |
| Builtins read AI memory | 50 command script builtins read `[0x502408]` or the `CsContext` words (`2a7240` also reads an actor); 5 read the AI globals; 2 read flocks |
| Shared state | a `CommandScript` holds its thread's handle in `ScriptTable`; the thread's frames stay the script store's |

The typed side is `sim_script::natives::ai`, one function per builtin that
unpacks arguments and calls the entry's Rust function. `x::hs::f209580` is
the seam that pins every store while the interpreter is lifted, since it
reaches `HS_THREAD_EXECUTE` `0x209850`.

### Objects, collision, Havok and the rest

| Group | AI calls | Notes |
|---|---|---|
| Object core | 37: `b9dd0` (63 callers), `bfe60` (21), `badc0` `b8d30` (20), `baf80` (17), `b8540` (16), `b9fc0` (11), `baf40` (10), `b7360` (8) | reads of the object record, the world basis and the walks' helpers; `ObjectCore` accessors cover the field reads |
| Collision | 19: `1697c0` (13), `14a280` (6), `1dee80` (5), `11c010`, `11bed0` | `sim_collision::queries`; line of sight `29dd50` is lane 3's and calls `1697c0` |
| Physics glue and Havok | 22, one caller each: 13 from lane 5 (recorded animation, squad placement), 3 from lane 1, 2 from lane 4, 1 from lane 3 | physics calls back into `1fc4b0` `1fc620` (lane 4), `1fa810` `1faa20` `1faeb0` `277840` (lane 5) |
| Game | allegiance `1df560` (29), `15e020` (20); game time `1469f0` (16) | `sim_game`; `Tick` replaces the time reads. `AiCx::game` is `engine::game_seam::ai_view`, read from the guest at each AI row and Rust entry: the engine globals and, in the campaign, the live pair tables at `[0x4f55ec]`, so a script's `ai_allegiance` holds at once |
| Sound | 7: `219430` (6) | `sim_sound`, from dialogue |
| Seats | `1e9700`, `1e96a0`, `1e9720` | per-player targeting state, read by lanes 4 and 6 (**S**: lifecycle 21 in the owner map) |
| Datum primitives, maths, CRT | 7, 26, 6 | `Pool`, `sim-core`; `320560` is the stack probe |

### Where the AI waits

| Step | Waits on | Why | The cut |
|---|---|---|---|
| Six lanes write | nothing | | `x::`, the skeleton table |
| Per-function differentials pass | nothing | the oracle runs any callee not yet in Rust | `case!` |
| Row 3 runs from `Ai` in the game | done: the store kind 8 is registered with its import and scatter (`sim-ai/src/guest.rs`), the row runs the six systems over it and its unported callees are guest calls | a gap panics | none wanted |
| The AI's callout lines reach 0 | units 53, bipeds 9, vehicles 8, weapons 8, devices 13, objects 37, physics 22, `209520` `209580` `209490` | each is a hand-built frame until its owner lands | the lists above go to those lanes as their priority order |
| `Ai` leaves guest memory | the outside readers in the store table: 11 object-side functions, 2 player functions, 57 builtins, and `226190`, `13bff0`, `13ca80` | they read AI arrays at guest addresses | each becomes an accessor call on `Ai` in its owner's port |
| The AI group leaves the lift | the builtins and the object-side code that call the 180 entries are Rust | a kept caller holds an entry's body | the prune report |

An entry is marked `replaces_guest()` as soon as its Rust body has no
`gap!`: the hook stays while lifted callers exist, and the body leaves the
lift. Marking does not wait on the callers.

## Port order and lanes

```mermaid
flowchart LR
  SK[lane 1: skeleton push] -.-> L2 & L3 & L4 & L5 & L6
  L1[lane 1] --> G1
  L2[lane 2] --> G1
  L3[lane 3] --> G1
  L4[lane 4] --> G1
  L5[lane 5] --> G1
  L6[lane 6] --> G1
  G1[compile, bind x, per-function differentials] --> G2[the seven system differentials, retargeted]
  G2 --> G3[row 3 from Ai; campaign tick parity]
  G3 --> G4[flip to fields; delete x and engine/src/ai_update]
```

Every lane ports leaf first: height 0 of its list in the note, then 1, and
so on. Lanes push per height, so the coordinator compiles and runs cases
while the lane continues.

### Rules for every lane

1. The source is `target/play/h2 disasm <addr> <count>` on the retail XBE. One Rust function per guest function, its doc comment opening with the address, a row in the module's `PORTS`.
2. State is read and written through record fields. A field a lane needs is added to the record in `sim-ai/src/records/<record>.rs` at its retail offset; no offset appears anywhere else.
3. A call to a function outside the lane's list in the note is `x::<group>::f<addr>(cx, ...)`, with the arguments the callee's own prologue shows.
4. A case the lane cannot port is `gap!`. Never a call to lifted code; its default is the safest carry-on value (a skipped call, none, zero), see docs/engine/sim-rewrite.md, "Named gaps".
5. Floats follow "Float rules for every Rust sim kernel" in [sim-rewrite.md](../sim-rewrite.md): operations in instruction order, x87 code through `sim_core::det` and the `x87` crate, comparisons through `det::comiss` or `det::ucomiss` as the instruction is, no `mul_add`, no `std` transcendental.
6. A site that updates `[0x4e7408]` is one `cx.rng.next_u32()`, at the same place in the control flow. Conditions keep the instruction order, so a short circuit skips the same draws.
7. Walks go in slot order through `Pool::iter`. No record borrow is held across a call; the handle is resolved again.
8. Each function gets `case!` rows in `sim-ai/tests/differential/<module>.rs`: its early exit, each branch family, a zero-length or NaN vector where it normalises, and a draw where it draws.
9. A function called from outside the AI gets an `ENTRIES` row, and `replaces_guest()` when no `gap!` remains under it.
10. The lane does not compile, build or run. Its report lists functions ported, gaps by name, entries marked and open questions.

### Lane 1: store, top, actors, swarms, flocks

| | |
|---|---|
| Systems | `1c83c0`, `1c81c0`, `1e2f50` (with `1e3b60`, `1e34e0`, `1e46c0`), `293830`, teardown `1e3240`, unit control `1e4390` |
| Lifecycle roots | `1c79c0`, `1c79e0`, `1c7b20`, `1c7bb0`, `1c7f60`, `1c7f80`, `1c8560`, `1c8700`, `1c88c0`, `1c9f30`; the swarm table's `28d090` `28d170` `28d180` `28d320` `28d470` `28d560` `28d6f0` `28d840` |
| Allocation | `1c7790` becomes `Ai::new`. In lane 1's windows: `1dfae0`, `28d930`, the reset `1c7fa0`, the flock table `292130`. In other windows, ported by their lanes and called through `x::ai`: `25c170` (lane 2), `200930` and `257d00` (lane 5), `20b930` (lane 4), and `1a6d80` with `1a6ea0` (outside every window; lane 6's table) |
| Entries | units `1c9500` `1c95d0` `1c9c80` `1c9e10` `1ca260` `1e2a90` `1e3370` `1e4a10` `1e4f90` `1e5240` `1e54d0`; builtins `1c84a0` `1df5d0` `1df770` `1e1a00` `291b40` `291ea0` `292080` `2937a0` `2958a0`; players `1c7e70` `1c7fe0` `1c80f0` `1ca2d0` `1ca630` `1ca670`; damage `1c8440` `1e2570` `28fc50`; actor resets `1e1500` `1e23c0`, `1e4990`; perception `25c570` `25db60`; swarms `28fdf0` `290250` `290b90`; the rest in the note |
| Folds | `engine/src/ai_update.rs` and its `player_slots`, `actors`, `slot_updates`, `teardown` |

```text
Lane 1 of docs/engine/sim-ai/ai-port-plan.md: sim-ai skeleton, store, top, actors, swarms, flocks.
Read: that page's "The skeleton", "The store", "Rules for every lane", "Lane 1";
  docs/engine/sim-ai/notes/2026-11-29-ai-census.md "Lane 1"; crates/engine/engine/src/ai_update/actors.rs.
Push 1 (before any port): crates/engine/sim-ai with AiCx, gap!, PORTS, ENTRIES, case!, x::Host,
  and records/*.rs: one record! (storage = bytes) per row of "The store", sizes and slots as listed.
Then port, leaf first by the note's heights: windows 0x1c7450-0x1cac00 (not 1c7450 itself),
  0x1df5d0-0x1e5500, 0x28d000-0x296000. Modules: store, update, notices, actors, swarms, flocks.
Systems: 1c83c0 1c81c0 1e2f50 1e3b60 1e34e0 1e46c0 293830 1e3240 1e4390.
  Allocation: 1c7790 1dfae0 28d930 1c7fa0 292130; the other lanes' allocators through x::ai.
Re-express engine/src/ai_update/{player_slots,actors,slot_updates,teardown}.rs over Ai; keep their order.
The actor's meta and control blocks are yours; other blocks belong to the lane that reads them most.
Source: target/play/h2 disasm <addr> <count>. A call outside your list: x::<group>::f<addr>(cx, ..).
  An unported case: gap!(name, addr). No lifted call, no default. Rules 5 and 6 for floats and RNG.
Tests: case! rows per function in sim-ai/tests/differential/; ENTRIES row and replaces_guest() per entry.
Do not compile or run. Push after each height. No docs.
Report in 12 lines: ported, gaps by name, entries marked, questions.
```

### Lane 2: perception, targeting, clumps, firing positions

| | |
|---|---|
| Systems | `268510` (with `268700`, `268840`, `269870`, `26a210`, `26b290`); per actor `25a380`, `262ba0`, `266640`, `267c50`, `26dde0` |
| Named points | `AI_TARGET_SCORE` `265d30`, `AI_SELECT_INTEREST` `266640` |
| Entries | biped `25aad0`; table roots `25e430` to `25ff90` (16, table `0x44ad94`), `26b630` to `26b750` (6, table `0x470fb4`), `25dd50`; cache callbacks `25dd20`, `25dd30` |
| Folds | `engine/src/ai_update/maintenance.rs` |

```text
Lane 2 of docs/engine/sim-ai/ai-port-plan.md: perception, targeting, clumps, firing positions.
Read: that page's "The skeleton", "The store", "Rules for every lane", "Lane 2";
  docs/engine/sim-ai/notes/2026-11-29-ai-census.md "Lane 2"; docs/games/h1-runtime/ai-control.md for 265d30 and 266640.
Port, leaf first by the note's heights: windows 0x25a000-0x26e3d0.
  Modules: perception (0x25a000), targeting (0x25e000), clumps (0x268000), firing_positions (0x26c000).
Systems: 268510 and its five callees; per actor 25a380 262ba0 266640 267c50 26dde0.
Records you own: Prop, PropRef, Track, Clump, FiringSet, FiringPositionOwners, and the actor's target block.
  Add each field at its retail offset in sim-ai/src/records/ the first time you read it.
Tables: 0x44ad94 (16 targeting roots) and 0x470fb4 (6 clump roots) become a match on the index.
267c50 uses x87 f2xm1 and fscale; 263740 fpatan: use the x87 crate's exact operations.
Source: target/play/h2 disasm <addr> <count>. A call outside your list: x::<group>::f<addr>(cx, ..).
  An unported case: gap!(name, addr). No lifted call, no default. Rules 5 and 6 for floats and RNG.
Tests: case! rows per function in sim-ai/tests/differential/; ENTRIES row and replaces_guest() per entry.
Write against the live descriptor table. Do not compile or run. Push after each height. No docs.
Report in 12 lines: ported, gaps by name, entries marked, questions.
```

### Lane 3: paths and movement

| | |
|---|---|
| Roots | per actor `298370`; line of sight `AI_LINE_OF_SIGHT` `29dd50`; the search `2c0bf0` to `2c4e10`; path build `26f150` to `272000` |
| Entries | collision `296270` `2962e0` `296330` `296370` `2963b0` `296520`; device `2101d0`; animation `2963f0`; builtin `2963b0`; table roots `29ec30` to `29ecd0` (6), `2c4d60` `2c4da0` `2c4de0` |
| Static data | `Nav` over `tags::pathfinding::PathfindingData`; no new parser |

```text
Lane 3 of docs/engine/sim-ai/ai-port-plan.md: paths, the path search, movement.
Read: that page's "The skeleton", "The store" (with "Not in the store"), "Rules for every lane", "Lane 3";
  docs/engine/sim-ai/notes/2026-11-29-ai-census.md "Lane 3"; crates/formats/tags/src/pathfinding.rs.
Port, leaf first by the note's heights: windows 0x210000-0x210db0, 0x26f150-0x272000,
  0x296000-0x29ed00, 0x2c0bf0-0x2c4e10. Modules: path::{refs, build, search}, action::movement.
Roots: 298370 (per actor), 29dd50 (line of sight), the table roots 2c4d60 2c4da0 2c4de0, 29ec30-29ecd0.
Sectors, links and refs come from Nav (PathfindingData), never from a guest address.
Records you own: PathRefs and the actor's movement block. A search's working set is a local value.
33 functions use x87 sqrt, sin, cos or atan: each through the x87 crate, operand order kept.
The open list's comparison and tie order decide the path: keep both exactly.
Source: target/play/h2 disasm <addr> <count>. A call outside your list: x::<group>::f<addr>(cx, ..).
  An unported case: gap!(name, addr). No lifted call, no default. Rules 5 and 6 for floats and RNG.
Tests: case! rows per function in sim-ai/tests/differential/; ENTRIES row and replaces_guest() per entry.
Write against the live descriptor table. Do not compile or run. Push after each height. No docs.
Report in 12 lines: ported, gaps by name, entries marked, questions.
```

The path request under `270930` (21 functions, `1f8a70` its only caller: the route search `2c41b0`, its open list, the
smoothing `2c2060` and the disc tangent geometry) is documented in the header of `sim-ai/src/path/search.rs`.
Ported as typed internals with no hook of their own: the tangent geometry (`2c0c40` `2c1c00` `2c1d90` `2c2740`
`2c2910`), the open list (`2c3550` `2c35c0` `2c3cc0`), the search block (`2c3680` `2c3900` `2c39f0` `2c3d40` `2c4030`,
`path/block.rs`: `Search::{add_node, start, expand, step, run}`) and the route search `2c41b0` (`path/route.rs`:
`plan`). Retail's 64s (nodes, open list, discs, the four waypoints out) are `block::Limits` and `RouteLimits`
values, which the head takes from the store's `sim_ai::Limits` ("Fixed counts"), and
the calls that leave the island (`26ccb0` `26c590` `2104b0` `210690`) are the `Cut` and `RouteCut`
traits the region's entry binds to `x::` wrappers.

The discs round a way (`2c0d60` `RouteCut::build_discs`, with the
tests `b9ce0`, `b8bd0` and `142570` it uses) are `path/obstacles.rs`, a walk over a `Scene` that `Region`
implements: guest reads where the data lies, and `x::obj` for `bb050`, `ba160` and `b9dd0`; `2c1fb0` is
`discs::refine`.

The ground movement hints the walk reads (the vault, mount and hoist markers, `26f2d0` to
`270130`) are `path/hints.rs`: `hints::gather` over a `MarkerSource` (`b8d30`; `Scene` requires one),
`HintMarker::faces_up` and `HintMarker::closest_point`, the height bands (`hoist_range_valid`,
`vault_range_valid`) and the pickers `find_vault_marker`, `find_mount_marker` and `find_hoist_marker`. Their
`PORTS` rows stay in `path::build`'s list.

The smoothing is `path/smooth.rs`: `smooth` (`2c2060`: the route's
segments to at most four waypoints, by sweeps from the far end of each run of -1 segments and, when a link of the
pathfinding graph stopped the sweep, a tangent apex round its corner), `prefers_first` (`2c2a70`: which of two corners
to try first, by turning angles or by path length) and `find_corner` (`2c3030`: the vertex of the sector mesh to turn
round, by walking links, hints and the ring of links at a vertex). They read the graph through `path/net.rs` (`Net`, a
borrowed view of the pathfinding element) and leave the island through `Gate` (`1fa6b0`) and `SmoothCut` (`322bd8`
`2104b0`, `26ccb0` with its found flag, `26c4e0`); the 4 waypoints, the 20 units of reach and the 50 links around a
vertex are `SmoothLimits`.

The head is `path/head.rs`: `270930` (`path_state_build_path`), `270d90`, `26f3f0` and `270400`, which only `270930`
reaches. `path/region.rs` binds `Gate`, `Cut`, `RouteCut` and `SmoothCut` to the `x::path` wrappers
(`1fa6b0`, `26ccb0`, `26c590`, `26c4e0`, `2104b0`, `210690`, `270240`, `26d100`;
`322bd8` is `fp::acos`) and reads the pathfinding element and actor from guest memory, and the path state
through `path::state` ([path-state.md](path-state.md)). Its `replaces_guest` entry is `270930` (`AI_PATH_REQUEST`,
`path::search::ENTRIES`, installed by `sim_bridge::sim_ai_entries`): play runs the Rust head, smoothing and route
search, and the other three leave the lift with it. The sector-graph search that fills the state and its readers
(`2715a0`, `271630`, `270750`, `270640`, `272700`, `271fd0`, `271ef0`) are entries too.

Its differential cases (`tests/differential/path/search.rs`, `objects.rs`) run the lifted
body and the port over seeded path states, pathfinding elements and objects at `Limits::RETAIL`. The head
takes its counts from `cx.ai.limits` (the game's store is built at `Limits::GAME`, "Fixed counts"). Named gaps,
logged once: the request's cache (`state+0x50`), a path record naming a negative leg (`270d90`), and a
`path_waypoints` past the answer block's 4 (held at 4).

### Lane 4: aim, fire, dialogue

| | |
|---|---|
| Systems | `20fb30` (with `20d570`, `20f960`, `20fda0`, `20fe20`); per actor `1f3190`, `1f38c0`, `1fc7e0` |
| Named points | `AI_FIRE_BURST` `1fe620`, `AI_FIRE_PAUSE` `1fed70`, `AI_DIALOGUE_ENQUEUE` `20d0c0`, `AI_DIALOGUE_EVALUATE_PATTERN` `20c440` (hooked, `dialogue::evaluate_pattern`) |
| Entries | units `1ff360` `20b140` `20b3c0` `20b5c0` `20ba00` `20d220` `20d570` `20fd50` `20fec0`; bipeds `1f5560` `1f55e0`; physics `1fc4b0` `1fc620`; weapon `1fddd0`; lifecycle `20b660` |
| Folds | `engine/src/ai_update/dialogue_queues.rs`; row 5 `20b660`, in this window, is built (`tick_phases/sound_history.rs`) and not ported again |

```text
Lane 4 of docs/engine/sim-ai/ai-port-plan.md: look and aim, fire, dialogue.
Read: that page's "The skeleton", "The store", "Rules for every lane", "Lane 4";
  docs/engine/sim-ai/notes/2026-11-29-ai-census.md "Lane 4"; docs/games/h1-runtime/ai-control.md for 1fe620 and 1fed70;
  crates/engine/sim-objects/src/unit_part.rs (the control fields).
Port, leaf first by the note's heights: windows 0x1f2fe0-0x1fa000, 0x1fc000-0x200000,
  0x20afb0-0x210000. Modules: action::aim, action::fire, dialogue.
Systems: 20fb30 and its callees; per actor 1f3190 1f38c0 1fc7e0.
Records you own: Vocalisation, DialogueGlobals, and the actor's look and firing blocks.
11 functions draw the seed (burst, spread, pause, line choice). 1fe620 uses x87 fptan and fpatan.
Unit calls (26 targets, 110ab0 most) are x::unit::f<addr>; write no unit field yourself.
Source: target/play/h2 disasm <addr> <count>. A call outside your list: x::<group>::f<addr>(cx, ..).
  An unported case: gap!(name, addr). No lifted call, no default. Rules 5 and 6 for floats and RNG.
Tests: case! rows per function in sim-ai/tests/differential/; ENTRIES row and replaces_guest() per entry.
Write against the live descriptor table. Do not compile or run. Push after each height. No docs.
Report in 12 lines: ported, gaps by name, entries marked, questions.
```

### Lane 5: squads, orders, command scripts, recorded animation

| | |
|---|---|
| Systems | `201c80` (with `201df0`, `201ea0`, `202370`, `2024c0`, `202720`, `203360`); row 4 `1fb510`; per actor `204ca0`, `258660`; `AI_COMMAND_UPDATE` `259430`; lifecycle `200d80` |
| Named points | `AI_SQUAD_PLACE` `201520`, `AI_ERASE` `2736c0`, `AI_SET_TEAM` `275b60`, `AI_SET_ORDERS` `275cb0` |
| Entries | the 85 builtin entries (the note lists each); bipeds `1fa3a0` `1faf30` `1faf80` `1fb6f0` `1fb7e0`; physics `1fa810` `1faa20` `1faeb0` `277840`; vehicle `2053c0` |
| Folds | `engine/src/ai_update/squads.rs`, `engine/src/ai_pools/squads.rs`; row 4 `1fb510` and `[0x4f5724]` are built (`tick_phases/recording_playback.rs`, `sim_players::screen::Playbacks`); the rest of the recorded animation window has no home yet |

```text
Lane 5 of docs/engine/sim-ai/ai-port-plan.md: squads, orders, command scripts, recorded animation.
Read: that page's "The skeleton", "The store", "HaloScript", "Rules for every lane", "Lane 5";
  docs/engine/sim-ai/notes/2026-11-29-ai-census.md "Lane 5"; docs/formats/hs/hs_vm.md "Re-entry";
  docs/formats/firefight/firefight.md for 201520, 2736c0, 275b60, 275cb0.
Port, leaf first by the note's heights: windows 0x1fa000-0x1fc000 (not 1fb510: built),
  0x200000-0x205400, 0x257d00-0x25a000, 0x272000-0x278000. Modules: squads, orders, command_scripts.
Systems: 201c80 and its six callees; 259430; per actor 204ca0 258660.
Records: Squad, SquadGroup, CommandScript, JointCommandScript, CsContext, ScriptGlobals, actor script block.
85 builtins call you: one ENTRIES row with its Sig each. The VM is x::hs::f209520 (create thread),
  f209580 (run), f209490 (evaluate); never interpret script yourself.
Source: target/play/h2 disasm <addr> <count>. A call outside your list: x::<group>::f<addr>(cx, ..).
  An unported case: gap!(name, addr). No lifted call, no default. Rules 5 and 6 for floats and RNG.
Tests: case! rows per function in sim-ai/tests/differential/; ENTRIES row and replaces_guest() per entry.
Write against the live descriptor table. Do not compile or run. Push per height. No docs.
Report in 12 lines: ported, gaps by name, entries marked, questions.
```

### Lane 6: behaviours

| | |
|---|---|
| Dispatch | `1a7cc0`, `1a6f70`, `1a7ad0`, `1a7b30`, `1a8080`, `1a80e0`, `1a82d0`, `1a8320` |
| Roots | the 115 descriptors of `0x46eeb8` (the note's "The behaviour table"): 357 callbacks |
| Entries | units `1bb570` `1bba20` `1bba70` `1bbc00` `1bbcc0` `1bbdf0` `1c1540`; `1b8c80` |
| Named points | the behaviour update `1a7cc0`, the uncover set `1b44d0`, `1b84a0`, `1b8540`, `1b85a0`, `1b89d0`, `1b8ae0` |

```text
Lane 6 of docs/engine/sim-ai/ai-port-plan.md: the behaviour table and its 115 behaviours.
Read: that page's "The skeleton", "Behaviours", "Rules for every lane", "Lane 6";
  docs/engine/sim-ai/notes/2026-11-29-ai-census.md "Lane 6" and "The behaviour table".
Pass 1: extend behaviour::table and behaviour::callbacks with the shared callbacks
  1a8370 1adcd0 1ad550 1b75a0 1bced0 26e4b0-26e710.
Pass 2: indices 1 to 65. Pass 3: 66 to 130. One file per behaviour in sim-ai/src/behaviour/, leaf first.
Windows: 0x1a6f70-0x1c2330, 0x2551c0-0x257d00, 0x26e3d0-0x26f150.
Records: Joint; the actor's stack, impulses and state blocks. Scratch globals (0x46f348,
  0x4ee4ec-0x4f0a5c, 0x46fbe4, 0x46fbe8) are locals. 38 functions draw the seed. A null slot is the default.
Source: target/play/h2 disasm <addr> <count>. A call outside your list: x::<group>::f<addr>(cx, ..).
  An unported case: gap!(name, addr). No lifted call, no default. Rules 5 and 6 for floats and RNG.
Tests: case! rows per function in sim-ai/tests/differential/; ENTRIES row and replaces_guest() per entry.
Write against the live descriptor table. Do not compile or run. Push per pass. No docs.
Report in 12 lines: behaviours ported by index, gaps by name, questions.
```

### After the lanes

| Gate | The coordinator does | Proof |
|---|---|---|
| G1 | compiles, generates `x`, runs every `case!` against the lifted body with `H2_XBE` | per-function differentials; a failing case goes back to its lane with the first differing field |
| G2 | retargets `engine/tests/ai_update/*` to the typed systems: import, run, scatter, compare | the seven system differentials |
| G3 | row 3 and row 4 become `World` rows; remaining seams are ledger lines | `scripts/sim-parity.sh` on the `ai-combat` scenario and on new ones with actors in a vehicle, in a command script and dying |
| G4 | records flip to `fields`; `x` is rewritten away; `engine/src/ai_update/`, `ai_update.rs` and `ai_pools/squads.rs` are deleted; each case's expected values become a golden file | `h2 analyze --prune-report` drops the AI windows; `untyped-bytes.toml` reads 0 |

## Rules and limits

- Faithful means the differential passes with no tolerance: every byte of every AI record, the seed word and the return value.
- No AI function has a lifted arm. `gap!` is the only stand-in, and row 3 does not run from `Ai` while one is reachable.
- `Pool` keeps retail's slot order, salts and free-scan start, so actor, prop and squad handles match retail's in every record that stores one.
- Not ported: debug draws and the AI's console commands, the editor-only path checks, the network predicates. The behaviour table walk becomes `TABLE`.
- The lane windows are the port's unit, not ownership forever: after G4 a function lives where its data does.
- AI entries and kernels are `async` behind host traits, as the sim-objects ports are, so any of them can reach a `Callouts::call` seam.
- `AiHooks` are handed the tables they read (as `UnitHost` is) and never lock a store themselves; a hook re-entering a held `Arc<Mutex>` is a bug.
- An entry is marked `replaces_guest` when no `gap!` remains under it. The Halo 1 combat timer registers `BEHAVIOUR_HELD` for `1a7cc0`. Its movement hook remains at `1e4390`. `265d30` (`AI_TARGET_SCORE`) is ported (`targeting::actor_compute_prop_target_weight`, with `265050`, `265290`, `2651e0`, `265550`, `264940` and `265c30`; `28fb50` in `swarms`, `25d810` in `perception`); its entry is `replaces_guest`, and the Halo 1 `after` hook on that point runs over the port's result. The perception chain is ported for `264330` (`targeting`), `25d020`, `25c230`, `25c3a0`, `25bcb0`, `25bcf0`, `25ae40` and `25d420` (`perception`); `25b6b0`, `25b120`, `25b440`, `25a380`, `25b9f0`, `25c9d0` and `25cb60` are ported in `perception` (their `x::ai` wrappers run the Rust bodies), as are `1e4500` (`actors`) and the clump maintenance `268510` (`clumps`), and `26c180` (`perception`, with `26be90`). The clump queries `26b660` to `26bfa0` (less `26b7a0`, `26b230` and `26be90`, ported in `perception`) are ported in `clumps::queries`, with `20f040` as `x::game::dialogue_team_get`; the `x::ai` wrappers of `26ba40`, `26ba60`, `26bf10` and `26bfa0` run those ports, and `26bfa0` still calls `dfdb0`, `f1070`, `26d100` and `210420` as guest callouts. `268510` calls `268700`, `268840`, `269870`, `26a210` and `26b290` as ports (their `x::ai` wrappers are the ports, and the AI row declares no callee for `26a210`, `26ace0`, `26ae30` or `26b290`); `269870` itself still calls the guest for the object iterator (`baeb0`), the object type check (`badc0`) and the actor's perception block (`1e51a0`) among others. The guest-memory body `engine::ai_update::maintenance` still calls the guest for `26a210` and `26b290`, and the `ai` World row does not reach it. The perception ports reach `263810`, `26c2d0`, `26d0e0` and `210850` as ports too, and `1f4460` as a guest callout; an entry above a remaining guest callout stays off `replaces_guest` until it is ported. The Halo 1 `after` hook on `265d30` runs over guest callers and over the entry; a Rust caller goes through `targeting::f265d30_scored`, which asks the host for the same hooks (`Host::target_score_after`, set for the guest by `sim_bridge::sim_ai_host::TARGET_SCORE_AFTER`, which `h1_ai_control` fills with the preference bonus). The differential oracle writes a case's `Fixture::tags` into the guest's memory with `AiTags::write_guest` (`sim-ai/src/tags/write.rs`), the inverse of `AiTags::load`: a tag's datum salt is kept when a fixture or the load gave it, and a slot's group is taken from the views that name it. `15e020` takes the reference word whole (its salt in the high half) at the `265d30` bonus site.
- `sim_ai::ENTRIES` is data (`Sig` rows); `sim-bridge/src/sim_ai_entries.rs` installs each as an `implement_async` hook that builds the `AiCx` of one call (the AI imported from the guest, the objects the last entry left read again for what the guest wrote since (`sim-bridge/src/object_writes.rs`), the players, the tags, the stream, a `GuestHost`) and writes the stores back after. Not installed: `1c83c0`, which the AI row owns, `1c79e0` (the new map: the Firefight gate hooks inside it, `guest_layout::points::ai_gates`) and `25c170`, whose Rust body makes Rust arrays only while lifted readers of the guest's prop arrays remain. A new entry needs a `points::AI_*` point (the hook panics by name without one). Every other entry is installed with its point (`AI_PLAYER_NOTICE` `1ca2d0`, `AI_PLAYER_NOTICE_ACTOR` `1ca630`, `AI_ACTOR_RESET` `1e1500`, `AI_ACTOR_CLEAR_REFS` `1e23c0`, `AI_ACTOR_DAMAGE_NOTE` `1e2570`, `AI_CHARACTER_FLAGS` `1e4990`, `AI_PROP_REF_TAKE` `25c570`, `AI_PROP_REFS_SWEEP` `25db60`, `AI_SWARM_OBJECT_DROP` `28fc50`, `AI_SWARM_OBJECTS_CLEAR` `28fdf0`, `AI_SWARM_SPAWN` `290250`, `AI_SWARM_SPAWNERS_RELEASE` `290b90`, and the player slots' six, "Fixed counts"), each `replaces_guest` (the map lifecycle's `AI_MAP_DISPOSE` `1c7b20`, `AI_RECORDED_NEW_MAP` `1fb330` and `AI_RECORDED_DISPOSE_MAP` `1fb350` are installed without it, as `sim_ai::lifecycle`) with differential cases. The perception-kind table's out-of-range rows (`actors::position_record`, `actor_handle_damage`) stay named `gap!`s that log and carry on.
- The AI row (`engine/src/ai_update/row.rs`) refreshes the AI at `enter`, runs the six systems over the `Ai` in the shared `sim_ai::guest::AI` handle and scatters at `leave`; its callees are `ai_update::callees::TABLE` (the guest descriptor callbacks and the groups the update reaches). Each AI callout scatters the dirty AI, objects and stream, calls the guest and refreshes them again; the AI's records stay in the guest and load on first touch ([ai-boundary.md](ai-boundary.md), "Two copies, one state").
- The `Players` and `Game` stores are read, not written, by the callees in the set; a callee that writes them leaves them stale until a later row imports them.
- Tests: `sim-ai/tests/differential/oracle.rs` runs each case against the lifted function (the guest's arrays laid out by `Ai::lay_out` above the image, callees answered by the lifted image). The object table is laid out the way the sim-objects differentials lay it (`lay_objects`: the array header behind `global::OBJECTS`, the headers, the bitmap, a body address for each seeded body, scattered with `ObjectTable::scatter`); the oracle's table and every callout's result are read back with `ObjectTable::import`, and `Cmp::Objects` compares the two tables' canonical bytes. The object memory pool (`[4de2ec]`) is laid out empty (`OBJECT_POOL_BYTES`, header with the region behind it, gap filling on), so a callee that allocates an object body (`18e2b0`) runs and its blocks come back with `ObjectTable::import`. A case whose function has no `Entry` is skipped (counted); it needs `H2_XBE`.
- Each actor block is its own `record!` file (`storage = bytes`, `salt_bytes = 2`, as `sim-effects/src/table.rs`), so lanes never share one actor file.
- Ports take code addresses as values where retail passes them (`259430`, `259d90`, `258cf0` into `258b60`).

### Fixed counts

`sim_ai::Limits` (`sim-ai/src/limits.rs`) holds every count retail writes as
an immediate; `Limits::RETAIL` is retail's and is what the differentials
prove. `Ai::with_limits` builds the store from it, and the ported
allocators `1c7790`, `1dfae0`, `25c170` and `28d930` size their pools from
`Ai::limits`. The retail allocators `200930` and `257d00` are hooked in their
`x::ai` wrappers (`limits::after_retail_allocation`): the guest's arrays
become the store's, the limit takes the guest's count, and a guest array
shorter than its limit is a named gap. An import sets the array limits to
the guest's counts (`ai_pools`' wide rows and reservation included, [ai-pools.md](ai-pools.md)).

A count raised past retail is safe only where no retail function repeats it.
These do (**E**: `h2 graph touches <global>`, then `h2 disasm` of each
toucher for the count, its `count - 1` mask and `count x element`; contexts
read by hand):

| Count | Retail | Allocated at | Repeated by | Owner |
|---|---:|---|---|---|
| `actors` | 256 | `1dfb09` | none in the 783 touchers | |
| `tidy_items` | 256 | | `1c875c`, `1c8816` (`cmp dx, 0x100`) | ported (`top::ai_find_inactive_squads`) |
| `props`, `prop_refs`, `tracks` | 256, 1024, 100 | `25c198`, `25c1d1`, `25c20a` | none | |
| `clumps` | 20 | `1c786f` | none: `269bcb` (`cmp word [esp+0x14], 0x14`) and `269d21` (`0x32`) bound a per-clump counter of the props `269870` makes (`269c26`) or keeps (`269d0e`), a budget, not the clump array's count | ported (`clumps::upkeep`, `CLUMP_PROPS_LOW_SCORE`, `CLUMP_PROPS`) |
| `joints`, `firing_sets` | 20, 15 | `1c78a8`, `1c78ea` | none | |
| `squads`, `squad_groups` | 335, 100 | `200974`, `2009ad` (retail, hooked) | none | |
| `swarms` | 32 | `28d959` | none (the `and 0x1f` hits are bitmap words) | |
| `swarm_spawners` | 5 | `28d9aa`, block `0x190` at `28d994` | none lifted: `28e27f` (loop of 5 in `28e200`), `290272` (`cmp ax, 5` in `290250`, which answers 5 when no spawner is free) and `290ba2` (loop of 5 in `290b90`) are ported to walk the block's length. `2902b0` and `2909b0` take a spawner index and address the block by it; `2902b0`'s `0x190`-byte frame is its locals, not a copy of the block | ported (`swarms::swarm_delete`, `swarm_spawner_new`, `swarm_spawners_handle_deleted_object`); `290250` and `290b90` are entries (`AI_SWARM_SPAWN`, `AI_SWARM_SPAWNERS_RELEASE`) |
| `flocks` | 10 | `1c796e` | none | |
| `command_scripts` | 40 | `257d28` (retail, hooked) | none | |
| `cs_records` | 10 | `257d61` (retail, hooked) | none: `258128` (`min(n, 10)` in `2580c0`) bounds the participants of one joint script record (`0x8c` bytes: the count at `+0xa`, 10 participants of `0xc` bytes from `+0x10`, then `+0x88` and `+0x8a`), not the joint script array's count | |
| `vocalisations` | 15 | `20b992` | none | |
| `pair_timers` | 8 | | `1df70b` (`cmp bp, 8`) | ported (`pair_timers::game_allegiance_create`); `sim_game::timers::MAX_TIMERS` is the guest table's size |
| `player_slots` | 2 | `1c77f9` (block `0x38`) | the guest's block: the lifted bodies of the players' swap `14c320` and delete `14c540` empty slots 0 and 1 (`[eax]`, `[eax + 0x1c]`), and their hooks empty the rest (below); the lifted copy of `266640` bounds the index it reads (`26692d`). Ported, over every slot: `1c7fa0`, `1c7fe0`, `1c8010`, `1c80f0`, `1c8150`, `1c8180`, `1c81c0` (`1c81cd`), `1c8390`, `1b8d80` (`1b8e7a`), `1bbcc0` (`1bbcf8`), `266640` (`26692d`, `266b8b`) | `Limits::player_slots`: `RETAIL` 2, `GAME` `sim_players::PLAYER_CAPACITY` (16). Slots 0 and 1 are the guest's block, the rest `Ai::more_player_slots` (the store's own, saved by `Ai::encode`, mirrored to their home in guest memory) |
| `perception_per_tick` | 5 | `1e2f50` (the slice it marks `selected`, `+0x48`) | the lifted copy `engine/src/ai_update/actors.rs` (`select`, `let mut left = 5`), run only where the AI row is not the Rust one; `262ba0` reads the mark, not a count | `Limits::perception_per_tick`: `RETAIL` 5, `GAME` `u32::MAX` (every live actor). The cursor word (`AiGlobals +0x368`) is `-1` after a tick that selects every actor, which is retail's value when fewer than five are live |
| teams | 16 | | `pair_timers::SIDE` (the 16 x 16 matrices) | `rules::Limits` holds the team count |
| `path_nodes`, `path_open` | 64, 64 | none: a Rust value per segment (`path::block::Search`) | `2c3680` (`cmp word [block+0x2a], 0x40`, `cmp word [block+0xd2c], 0x40`); `2c41b0`'s chain (`cmp dx, 0x40`) is held to `path_nodes`; the request cache's four search blocks (`+0x15be4`, `0xdb0` bytes each, a named gap) | ported (`path::block`); `GAME`: 512 each |
| `path_waypoints` | 4 | | `2c2060` (`cmp bx, 4`), `2c41b0` (`cmp word [a6], 4`); the answer block `270930` writes: 4 of `0x1c` at `+0x30`, count byte `+0x2d`, read by its caller `1f8a70` | ported; held at 4 by the answer block (`path::head::ANSWER_WAYPOINTS`) |
| `path_reach` | 20 | | `2c2060` (`[0x45e17c]`, `400.0`, the square) | ported; `GAME` keeps 20: `270d90` cuts the legs at 40 units first |
| `path_records` | `0x400` | the path state (`state+0xb0`, `0x44` bytes; a scratch-pool buffer) | `271630` (`cmp word [state+0xae], 0x400`), `271fd0` and `271630`'s push (`cmp word [state+0x110b0], 0x400`) | ported (`path::state`, [path-state.md](path-state.md)); past `0x400` the records, open list and hash are Rust-owned. `GAME` keeps `0x400` |
| `path_cost` | `0x7fff` | a record's `+0x3c` and the open list's key (signed words) | `2713f0`, `271630` (`cmp eax, 0x7fff`) | ported; past `0x7fff` the state is Rust-owned. `GAME` keeps `0x7fff` |

`Limits::GAME` is the game's (`Limits::default()`, `Ai::default()`, so `guest::AI`); `Limits::RETAIL` is the
differentials' (`Ai::new()`, `case::Fixture`). Their route searches differ only in `path_nodes` and `path_open`: a search
that fits in 64 of each is the same search at either. `sim_ai::stats::path_search` counts the searches, those
that filled the block or the open list, and those that went past retail's 64; the agent's `world.ai` reports
it as `path_search`. `sim_ai::stats::path_state` counts the sector-graph searches the same way against
`path_records` and `path_cost` (`world.ai`'s `path_state`).

Every array in the table above comes from the game-state block (`[0x4e6080]`, `0x3fe000` bytes): the
makers allocate through `[0x510c2c]`, whose vtable's `0x124700` bumps the block's cursor `[0x4e6084]`
(**E**, `h2 disasm 0x1dfae0`, `0x123b30`, `0x124700`). A raised count needs that room: the agent's
[`memory.state`](../../extensions/agent/agent-api-world.md#memorystate) reads the block's free bytes
and its least free this game, and `world.ai`'s `pools` each array's capacity, live count and marks.

Guest records that still pin a path count, whatever `Limits` says:

| Record | Count | Readers |
|---|---|---|
| the answer block of `270930` (the actor's stored path) | 4 waypoints, a byte count | `1f8a70` (lifted) and the movement code it hands the block to |
| the path state's records, open list and sector hash (`state+0xb0`, `+0x110b0`, `+0x120b6`) | `Limits::path_records` and `path_cost`; the guest block at retail's, Rust-owned past them | every reader and writer is a port or an entry ([path-state.md](path-state.md)); the lifted `272020`, `272810`, `26c4e0`, `210be0` and `26f3f0`'s callees read a record through the address a port passes |
| the request's cache (`state+0x50`, `+0x147b4` discs and `+0x15be4` search blocks, four slots) | 4 segments, 64 discs, 64 nodes | a named gap: the port plans as if there is none |
| sector numbers | `u16` (`-1` none) in the pathfinding element's links, the path state (`+0x20`, a record's `+0x24`) and each waypoint's `+0x18` | every reader of the element and the state; the Rust side keeps them `i16` |

The player slots hold every player the AI knows. `Ai::new` (`RETAIL`) has
the guest's two; `Ai::default` (`Limits::GAME`) has one a player. A game of
one or two players fills slots 0 and 1 the way retail does and leaves the
rest empty, so its bytes match retail's. The entries `1c7fe0`, `1c8010`,
`1c80f0`, `1c8150`, `1c8180`, `1c8390`, `1b8d80` and `1bbcc0` answer the
lifted callers from the store (`AI_PLAYER_SLOTS_EMPTY`,
`AI_LEVEL_PLAYER_SLOTS`, `AI_PLAYER_SLOT_ADD`, `AI_PLAYER_SLOT_INDEX`,
`AI_PLAYER_SLOT_OF`, `AI_PLAYER_SLOTS_FORGET_OBJECT`, `AI_SEAT_HELD`,
`AI_PLAYER_SEAT_NOTICE`).

The store's own slots have a home in guest memory, so every slot has an
address (`guest::home_slot_at`, mapped by `sim-bridge`'s
`sim_ai_entries::install_player_slots`):

```
[0x4f55cc] -> | slot 0 | slot 1 |                          the guest's block, 0x38 bytes
home       -> | "Aips" | slot 2 | slot 3 | ... | slot 15 |  0x18c bytes
```

A crossing in reads the home into `Ai::more_player_slots`, a crossing
out writes it back (`Ai::refresh`, `Ai::scatter`). Its first word is
zero until the first crossing out, and until then a crossing in leaves
the store's slots alone. With no home (a harness) the store keeps them.

| Function | Lifted callers | What they do with the answer |
|---|---|---|
| `1c8180` (`ebx` a player; `eax` the slot's address, 0 for none) | `1bbc00` (`1bbc32`), `1bbf40` (`1bc0b2`), `1fbac0` (`1fbbab`), the lifted copies of `267770` (`2678e0`), `267c50` (`2680ac`), `26ba60` (`26bb89`) | `1bbc00` writes `+4`, `+8`, `+0xa`; `1bbf40` reads them; `1fbac0` writes `+0xc`; the copies read `+0xc`. The answer is the guest block's slot or the home's (`notices::slot_address`), so each reaches any player's slot. `1bbcc0`, `1c9c80` and `25c050` also call it; they are entries that replace the guest |
| `1c8150` (`edx` a player; `eax` the index, `0x0000ffff` for none) | `1bbf40` (`1bc0bb`), the lifted copy of `264940` (`264ad5`) | `1bbf40` compares it with the actor's `+0x31c`; `264940` stores it in the actor's `+0x310`. The one reader that indexes the block with `+0x310`, the lifted copy of `266640`, bounds it first (`26692d`: `cmp ax, 2`), so an index of 2 to 15 never reads past the block. `1e2570` also calls it; it is an entry that replaces the guest |

The players' delete `14c540` and swap `14c320` stay lifted but for their
AI part, which runs over the home at the moment the lifted body empties
slots 0 and 1 (`notices::forget_player`, `guest::forget_player_at_home`;
in engine mode 1 only, as retail):

| Function | Hook | Player emptied |
|---|---|---|
| `14c540` delete | `before` on `PLAYERS_DELETE` (`14c540`) | `eax`, as the body empties slots 0 and 1 (`14c554`) |
| `14c320` swap, each side | `before` on `ENGINE_PLAYERS_SWAPPED` (`158000`, called only from the swap, once a side) | `ebx`, the side's old datum, before the body empties slots 0 and 1 (`14c4ca`, `14c50f`) and calls `1c80f0` with the new one |

The store's own slots also forget a player that has left the players
array by another path (`notices::forget_departed_players`) before a
player takes a slot (`1c80f0`) and before the update reads them
(`1c81c0`). An entry's guest callouts lend the store's own slots to the
shared store and take them back (`guest::lend_more_player_slots`).

Tests: `sim-ai/src/player_slots_tests.rs` (three to sixteen players: the
entries' answers, the home's mirror, the delete and the swap) and the
`notices` and `top` differentials (one and two, `1c8150` and `1c8180`
among them).

The perception slice is `Limits::perception_per_tick` actors a tick from the rotating cursor (`actors::actors_update`). Under `RETAIL` the five and the cursor bytes are retail's. Under `GAME` every live actor is selected each tick, so a target seen or moved is refreshed the same tick; the cursor ends at none (`-1`), a value retail itself writes, so a lifted `1e2f50` that reads it afterwards starts from the first actor.

The AI runs on the host only (`AiCx::is_client`); every session builds the store with `Ai::default`, so the rate is the build's, not a per-session setting. Tests: `actors::perception_rate_tests`.

Not counts (checked): the `0xff` and `-1` bytes among the actor touchers,
`0x14` stack adjustments, `1b404a` (`rep stosd` of `0x14` words, a clump-sized
local), `1b87b5` (`100` into a local of `1b85a0`, **S**), `20fc50` (`cmp si,
0xf`, a kind). The scan finds only functions that load the array's global; a
count repeated in a function that is handed a pointer is not found.

### Risks

| Risk | Where | Hold |
|---|---|---|
| Randomness | 72 functions update `[0x4e7408]` in line (lane 6: 38, lane 1: 15, lane 4: 11); a draw behind a short circuit happens or not by operand order | rule 6; every case compares the seed word; the store compare catches a missed draw one function later at worst |
| Tick order inside the update | five actors a tick by cursor; two passes; a callee can delete a later actor or switch AI off mid-walk | the walks re-read the enabled byte and resolve handles per step, as `ai_update/actors.rs` does |
| Tick order outside the update | notices arrive during the object walks, builtins during the script row, row 4 after row 3 | synchronous `AiHooks`; `ai` in those rows' `writes`; no queue |
| Cadence | `268510` and `201c80` act on the tick count modulo a period; firing and dialogue timers are tick counts | `Tick` supplies the count; periods stay ticks ("The tick rate" in sim-world-design.md) |
| x87 | 310 functions use x87; 104 take a square root, 26 a cosine, 23 a sine, 3 `fpatan`, 1 `fptan`; `267c50` raises a power with `f2xm1` and `fscale` | `sim_core::det` and the `x87` crate at the game's control word; no `f32::sqrt` where retail's is x87 |
| SSE and x87 mixed | 458 functions use scalar SSE; a value can cross from one to the other inside a function | the port keeps each operation in its unit; a store to memory rounds to `f32` exactly where the instruction does |
| Float to integer | CRT helpers `322bd8` (9 callers), `321460`, `322b0c`, `321379` and in-line `fistp` | **S** until read: each is truncation or the current rounding mode; the lane names which per site |
| NaN and comparisons | `comiss` against `ucomiss`, and x87 `fcom` flags, branch differently on NaN | `det::comiss`, `det::ucomiss`; a NaN case per normalising function |
| Blind signatures | caller and owner each derive a callee's arguments | both read the callee's prologue; a mismatch is a compile error at G1, never a silent register |
| Indirect calls | 62 sites: the behaviour slots, 5 other tables, lifecycle | each table is a `match` or a trait; the note lists every table root |
| Search order | the path search's open list and tie order pick the path | lane 3 ports comparison for comparison; a case with equal costs |
| Firing-position owners | `[0x557c6c]` is an lruv cache in the cache group's code (`13e1a0`, `13bff0`, `13ca80`): its use order picks what is evicted | `FiringPositionOwners` is saved and hashed with its use order; its lruv calls are `x::cache` |
| Draws outside the AI | 18 callees outside the AI draw the seed, 2 directly (`cfec0`, `119020`) and 16 through their callees (units `114b60` for 8 AI callers, objects `b7b40` for 7) | their callout seams and oracle runs declare `Rng` in `writes` |
| Lane 6's size | 123 KB, twice lane 5 | three passes; a seventh lane may take indices 66 to 130 without touching pass 1's files |
| Hooks on hot entries | the Halo 1 features hook `265d30`, `266640`, `1a7cc0`, `1e4390` and the uncover set (`crates/games/h1-runtime/src/h1_ai_control.rs`) | each hook becomes a call on the Rust function in the commit that marks the entry |

## Evidence

| Fact | Label | Source |
|---|---|---|
| Functions, sizes, heights, entries, lane-to-lane calls | **Code** | [the census](notes/2026-11-29-ai-census.md): direct calls and indirect sites in the clang tier's shards |
| Array element sizes, counts, names and store sites | **E** | `h2 disasm` at each "Stored at" address; `16b5f0`'s `edx` (size) and `ebx` (count), as `16b650` stores them; the name string it is pushed |
| The unnamed AI globals, the constants `0x46fbe4` `0x46fbe8`, the descriptor stamp | **Code**, **E** | stores in the lifted bodies (`H2_ST`); `h2 disasm 0x1a7dff`, `0x1a712e`, `0x1a6d80` |
| The behaviour table: 131 slots, 115 descriptors, 357 callbacks | **E** | the words at `0x46eeb8` and at each descriptor, read through `h2 disasm`'s byte column; the index bound `0x83` in `1a7cc0` |
| The update order and pass 2's calls | **E** | `h2 disasm 0x1c83c0 60`, `0x1e2f50 220`, `0x1e34e0 110` |
| Who reads AI arrays from outside | **Code** | functions outside the windows whose lifted body loads the array's global |
| Seed, x87 and SSE counts | **Code** | bodies that load or store `0x4e7408`; `H2X87` and `H2_SSE_RUN` lines; `h2x87n_unary` selectors |
| Actor block boundaries | **S** | displacement counts per window; fixed by each lane's disassembly |
| `x`, `AiCx`, `AiHooks`, `TABLE`, the record names | **Design** | |

## Not verified

- The record roles marked **S**, the roles of the unnamed globals under "The store", and whether `0x4f93a0` holds path refs or another per-actor table.
- That the behaviour scratch globals carry nothing between ticks. A write watch on `0x46f348` to `0x4f0a5c` across two ticks of a parity trace would show it.
- That `6b380` is constant under `TickInput`, and what the four other network calls do.
- The 36 AI functions with neither a direct caller nor a table word, 14 of them at aligned addresses. Some are callbacks passed as code immediates: `258a00` pushes `259430`, `259d90` and `258cf0` as the function argument of `258b60`, and `1dfae0` pushes `25dd20` and `25dd30` to `13e1a0`. The rest are tails, dead code, or reached from a table outside `0x43f000` to `0x4800fc`.
- The CRT helpers' rounding and the control word in force at each x87 site.
- That one parity scenario is enough. `scripts/sim-parity-scenarios.tsv` has `ai-combat`; G3 also names a vehicle, a command script and a death, which have none.
- Whether the three seat functions `1e9700`, `1e96a0`, `1e9720` read presentation state. If they do, AI results depend on a local user and the seam needs a sim-side copy.
- The lane sizes as work: 25 KB a lane is the map's guess, and these lanes are 61 to 123 KB each, run as a class over many pushes.

## Related

- [ai-boundary.md](ai-boundary.md): where the port ends: the subsystems by side, three boundaries, the recommended one and its lanes.
- [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md): the AI rows and "The order" this page implements.
- [sim-world-design.md](../sim-world/sim-world-design.md): the stores, `record!`, the seams and the seam ledger.
- [sim-rewrite.md](../sim-rewrite.md): the float rules, the verification ladder and the built six systems.
- [hs_vm.md](../../formats/hs/hs_vm.md): the script VM the command scripts enter.
- [notes/2026-11-29-ai-census.md](notes/2026-11-29-ai-census.md): every function by lane and height, and the behaviour table.
- [notes/2026-11-28-ai-function-list.md](notes/2026-11-28-ai-function-list.md): the 326 functions only the update reaches.
- [pathfinding.md](../../formats/tags/pathfinding.md): the navigation data `Nav` reads.
