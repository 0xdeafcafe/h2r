# Engine map: Cache/tags/IO/pools/shell

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Cache/tags/IO/pools/shell` (cache files and tags, async IO, the game-state arena, datum arrays and memory pools, game time, the main loop, map transitions, locale strings, preferences and saves).
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 447 functions, 70 KB; 393 lifted, 43 Rust, 11 dropped (**Graph**) |
| Windows | async IO, preferences, fonts, cache tags, animation cache `0x120a90`; game-state arena `0x123b30`; main loop `0x12b0e0`; texture and geometry caches `0x12c0d0`; tag block accessor `0x137bd0` (M); systems and tick `0x137c20`; lruv cache `0x13bf00` (M); game time and RNG `0x146240`; datum arrays `0x16b570`; predicted resources `0x16e000`; memory pool `0x18e1f0`; transitions `0x18e700`; locale `0x1a0000`; cache files `0x2136c0`; `0x225700` (L) |
| Lifecycle slots | 3 game time and RNG (`0x146240`); 15 (`0x225700`); 16 game-state arena (`0x123b30` init, `0x123bf0`, `0x123c20`, `0x123d20` new BSP); 17 game time (`0x146550`, `0x1465b0` new map, `0x146610` old map); 47 (`0x225a40`); 53 lruv cache (`0x13bf00`); 66 (`0x225f80`) (**Confirmed** table rows) |
| Frame | the main loop itself ([main loop](README.md#frame-phases-in-observed-call-order)) |
| Tick | the game tick `0x137fe0` and its shell phases: input and random `0x138db0`, cluster visibility `0x138c10`, game-over check `0x138e40`, script-globals step `0x138eb0`, save policy `0x226050`, time clock `0x13c680`, object list update `0x123430`, net flag decay `0x225730` ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 82: 62 unresolved, 17 vtable |

## Calls in and out

| Other group | Into Shell | Out of Shell |
|---|---:|---:|
| UI/HUD | 416 | 61 |
| AI | 105 | 7 |
| Render front-end | 104 | 48 |
| Objects/units/weapons/vehicles | 97 | 30 |
| Effects | 77 | 9 |
| Network | 70 | 28 |
| Sound | 66 | 32 |
| HaloScript | 55 | 3 |
| Players/input/camera/FP | 54 | 59 |
| Maths/CRT/XDK | 40 | 228 |
| Physics/Havok | 39 | 36 |
| Game engine | 39 | 26 |
| Collision | 16 | 14 |
| Animation | 9 | 4 |

**Graph.** 1,187 pairs in from all 14 other groups. The eight datum primitives
alone take 479 caller edges from outside.

## Entry points

215 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x16b840` | `datum_new` | 131 (UI 62, AI 18, sound 12, effects 12) | **Confirmed** |
| `0x16ba40` | `datum_delete` | 87 | **Confirmed** |
| `0x16bc00` | `data_next_index` | 65 | **Confirmed** |
| `0x16b790` | `data_make_valid` | 56 (UI) | **Graph** |
| `0x16bae0` | `datum_try_and_get` | 52 (UI 40) | **Graph** |
| `0x1473d0` | | 48 (UI 47) | **Graph**; at the edge of the UI window |
| `0x16b7a0` | `data_delete_all` | 47 | **Graph** |
| `0x137bd0` | tag block accessor | 37 (render 15, effects 14) | **Likely** |
| `0x1a0180` | `localized_tag_string_get` | 32 (UI 25) | **Confirmed** |
| `0x1469f0` | `GAME_SECONDS_TO_TICKS` | 31 (AI 17) | **Graph** |
| `0x12de70` | | 27 (render 21) | **Graph**; geometry cache window |
| `0x18f1c0` | `request_mainmenu` | 11 (UI 10) | **Confirmed** |
| `0x16e5e0` | `PREDICT_RESOURCES` | 11 | **Graph** |

## Cache files, tags, strings, and allocation

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x0018f1c0` `request_mainmenu` | Confirmed | Uses the mainmenu scenario-path literal at `0x004533e4`, builds game options, queues them through `0x0018e790`. |
| `0x0018e810` / `0x0018e8b0` `process_transition` / `start_game` | Confirmed | Pending-options flags lead to teardown, cache acquisition `0x0018eaa0`, then game activation `0x0018f000`. |
| `0x0018eaa0` `load_requested_scenario_cache` | Confirmed | Switch branch calls `0x001228f0` at `0x0018eae0`, then resource preparation and `0x0018ec60`. This branch is missing from Ghidra's abbreviated decompilation. |
| `0x00214db0` `cache_path_build` | Confirmed | Xrefs `0x0045693c`/`0x0045694c`: map-file path formats, disc path and alternate storage prefixes. |
| `0x002136c0` `cache_services_initialize` | Likely | Initializes cache records, language/build invalidation and backing-file setup. `0x00214a60` selects an opened cache record. |
| `0x00122870` `cache_header_validate` | Confirmed | Tests `head`, `foot`, version 8, file-size/type/name constraints. Build compatibility is also checked through `0x00012130`. |
| `0x001228f0` `cache_tags_load` | Confirmed | Copies a `0x800` header, allocates tag space, reads index/metadata, checks `tags`, publishes index and entry pointers, resolves scenario/globals roots. |
| `0x00122d60` `cache_read_wait` | Confirmed | Submits via `0x00213760`, yields with SwitchToThread until completion, checks completed byte count. A fake successful file read without completion cannot satisfy it. |
| `0x00122c10` `tag_get_checked` | Confirmed | Validates slot bounds and full salted datum; accepts group/parent/grandparent using `0x00122d00`; returns metadata pointer or zero. ID is in ECX and expected group is in EBX on this body. |
| `0x00122d00` `tag_group_find` | Confirmed | Searches the index's 12-byte group records using `0x0013ddd0` and comparator `0x00122cf0`. |
| `0x00122c70` `tag_iterator_next` | Confirmed | Walks 16-byte tag entries, skips absent group/datum slots, optionally filters through the same ancestry records. |
| `0x00122b40` `cache_bsp_load_and_fixup` | Confirmed | Checks `sbsp`; replaces BSP/lightmap tag-entry metadata pointers from region header. Critical because ordinary index entries need not contain resident BSP pointers. |
| `0x0012c0d0`, `0x0012d8b0`, `0x002185d0` `texture/geometry/sound_cache_initialize` | Confirmed | Allocation-name xrefs at `0x004534d8`, `0x00453514`, `0x004570b0`; common cache constructor `0x0013d170`. Cache-content decoding remains outside this survey. |
| `0x00120a90` `async_io_initialize` | Likely | Initializes a request pool, mutexes, worker state; creates a thread at `0x00120c30`. Cache reads and preferences wait on completion flags. |

The BSP switch `0x0011c1b0` is in [collision.md](collision.md#key-functions).
Important globals, confirmed by loader stores and subsequent reads:
`0x00547700` is the **inline header buffer**, `0x00547f00` holds the tag-index
pointer, `0x004e3b44` the tag-entry pointer, `0x004e0350` the scenario pointer,
`0x004e034c` the globals pointer, `0x004e0348` the active BSP pointer, and
`0x004e0344` the lightmap pointer. The header at `0x00547700` is copied
inline, not fetched through another pointer.

The root identities `scnr`/`matg` follow their index roles and layouts, rather
than literal FourCC comparisons in every caller. Explicit local constants
include `sbsp` at `0x00122b70`, `ltmp` at `0x0012def0`, `bitm` at
`0x0012c654`, `obje` at `0x000a5bdb`, and `bipd`/`coll`/`phmo` in resource
preparation `0x0011c840`. Constants alone identify an expected tag class, not a
whole function. Read FourCCs as numeric little-endian storage, preserving
punctuation in `snd!` and `ugh!`. [Format rules](../../formats/map/map-format.md)

**Rewrite constraint:** the checked accessor is only one path. The common
release path inlines `(datum & 0xffff) * 0x10`, loads `0x004e3b44`, then takes
entry `+8`; the graph counts 1,146 functions in all 15 groups reading that
global.

A Rust override must keep the published guest index and guest metadata
addresses valid until those consumers are replaced. Do not silently replace
engine behaviour with the stricter host parser: the checked accessor here
sign-extends the low 16-bit slot, whereas the fast inline path masks it.
Capture the actual contract for each entry.

### String IDs and localised menu text

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x001a01e0` `locale_tables_load` | Confirmed | Allocates an eight-byte-per-entry index plus string blob and reads both through `0x00122d60`; marks locale resident. Called during `0x0018ec60`. |
| `0x001a0180` `localized_tag_string_get` | Confirmed | Resolves a tag datum, selects language, reads the tag's range at `+0x10 + language*4`, calls `0x001a0350`. This matches `unic` language ranges. |
| `0x001a02d0` `locale_string_id_find` | Confirmed | Scans a bounded locale-index range, compares the **full** string-ID key, returns blob base plus matched offset; miss returns an empty-string address. |
| `0x001a0350` `localized_string_copy` | Confirmed | Requires loaded locale state, invokes lookup, conversion helper `0x00140440`, and bounded wide-string copy. |

A StringID's high byte encodes length and low 24 bits its identifier
(unverified here; see [map-format.md](../../formats/map/map-format.md) for the
on-disc checks). The local **localised** resolver compares the packed value;
do not strip its high byte before that comparison. The general
StringID-to-debug/name-string resolver for the map header's string table is
**not identified**. It is distinct from resolving menu text through `unic`
and `matg`.

The runtime locale record: local code uses `matg + 0x188 + language*0x1c`,
with two resident pointers followed by count/size/file offsets, so the count
is at `matg + 0x190`.

### Arenas, pools, and datums

| Address / assigned name | Label | Evidence / rewrite boundary |
|---|---|---|
| `0x00123b30` `game_state_arena_initialize` | Confirmed | Gets backing from `0x00214f10`, clears `0x3fe000` bytes, sets header/global allocations using base `0x004e6080` and cursor `0x004e6084`. |
| `0x00123dd0` `game_state_pool_new` | Confirmed | Bump-allocates a pool plus header from that arena and initialises it with `0x0018e250`. |
| `0x0018e1f0` / `0x0018e2b0` `memory_pool_new` / `memory_pool_allocate` | Confirmed | Allocator-backed pool construction; aligned block allocation, owner pointer/backlinks and free-byte accounting. Shared by objects/UI. |
| `0x0016b570` / `0x0016b5f0` / `0x0016b650` `data_new` / `data_initialize_contiguous` / `data_initialize` | Confirmed | Allocation and construction of named arrays with capacity, element stride, salt and occupancy bitmap. `0x0011cc20` is another arena-backed constructor. |
| `0x0016b840` `datum_new` | Confirmed | Finds free bitmap slot, clears element, assigns/increments salt, returns `(salt << 16) | slot`; failure is all ones. |
| `0x0016ba40` `datum_delete` | Confirmed | Clears occupancy bit and salt, updates free-slot/high-water/live-count fields; used by object rollback and script-thread retirement. |
| `0x0016bc00` `data_next_index` | Confirmed | Searches occupancy bitmap up to array high-water mark. |
| `0x0013d170` `lruv_cache_new` | Likely | Shared named animation/texture/geometry/sound-cache constructor over a data array. |

Array data and occupancy pointers are at `+0x44` and `+0x48`; the many
inlined consumers make immediate conversion to Rust-owned collections unsafe
for compatibility. Maintain generation/salt behaviour and allocation order
before changing ownership. The arena cursor `0x4e6084` is written by 45
functions in 11 groups (**Graph**): each system's initialiser bumps it inline.

### Game time

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x00146550` / `0x001465b0` `game_time_initialize` / `game_time_new_map` | Confirmed | First allocates `0x24` bytes and stores pointer at `0x00510c54`; second copies tick rate from game options and computes its reciprocal. Both need direct disassembly in the Ghidra project. |
| `0x00146660` `game_time_budget_ticks` | Confirmed | Pause/state/speed checks, fractional accumulator, bounded whole-tick count and elapsed simulation time. |
| `0x00137f70` / `0x00137fe0` `game_update_ticks` / `game_tick` | Confirmed | Loop over budgeted ticks; latter updates subsystems and increments `game_time +8`. Time step is `+4`, tick rate is `+2`, speed is `+0xc`. |

The game-time structure is `0x24` bytes; the local tick rate is read from
options, and 30 Hz is not a universally valid runtime contract.

### Preferences, saves and profiles

| Subsystem / anchors | Label | Evidence |
|---|---|---|
| Preferences `0x00121350` | Confirmed | File-path xref `0x0045333c`, async read, XCalculateSignature calls, version/size checks and defaults on invalid/missing data. |
| Save backing `0x00214f80`; snapshot/export `0x00124490` | Confirmed backing-file roles; likely snapshot semantics | Save-file path xref `0x00456968`; binary-output path references `0x004534a0`/`0x004534b0`. These identify I/O roles, not a complete save-game contract. |
| Profile/config cache `0x0007fa40` / `0x0007fb50`; profile type naming `0x00216b60` | Likely cache read/write; confirmed type naming | Shared configuration-cache pathname at `0x00450c68`; profile/variant naming branches. The cache pair sits in the network window and counts there. |

## Globals and pools

| Global | Role | Writers | Functions reading it | Label |
|---|---|---|---|---|
| `0x4e3b44` `TAG_ENTRIES` | tag entries | shell 2 | 1,146 in 15 groups (objects 410, render 123, AI 118, UI 91, sound 88) | **Confirmed** role |
| `0x510c54` `GAME_TIME` | game time | shell 6, UI 5 | 648 in 14 groups (AI 227, objects 163) | **Confirmed** role |
| `0x4e6948` `GAME_GLOBALS` | game globals | shell 12, objects 3, network 2, HaloScript 1 | 540 in 13 groups | **Confirmed** role (`engine_systems_initialize`) |
| `0x4e0350`, `0x4e034c`, `0x4e0348`, `0x4e0344` | scenario, globals tag, active BSP, lightmap | shell, collision | see [collision.md](collision.md#globals-and-pools) | **Confirmed** |
| `0x547f00` `TAG_INDEX` | tag index | shell 2 | shell 4 | **Confirmed** role |
| `0x4e6080` / `0x4e6084` | game-state arena base and cursor | shell 1 / 45 functions in 11 groups | 54 / 45 | **Confirmed** role |
| `0x510c50` `CINEMATIC_GLOBALS` | | shell 5, HaloScript 6 | render 9, players 7 | **Graph** |
| `0x510c6c` `TICK_CLOCK` | | shell 3, players 3, XDK 3, HaloScript 1 | | **Graph** |

## Data handed over

| To | What | Label |
|---|---|---|
| Every group | tag metadata through `0x4e3b44` and the scenario roots | **Confirmed** |
| Every group | game time, game globals, datum arrays and pools | **Confirmed** |
| Network, players | the tick loop's per-tick calls and the update-record envelope | **Confirmed** order |

## Not verified

- The `0x225700` window (L).
- A general StringID-to-name resolver, if one exists.
