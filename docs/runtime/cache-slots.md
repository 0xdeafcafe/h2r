# Campaign cache integration gate

Status: Built.
Code: `crates/extensions/game-core/src/map_slots.rs`, `crates/extensions/game-core/src/map_copy.rs`, `crates/engine/engine/src/map_status.rs`, `crates/engine/sim-bridge/src/sim_status_poll.rs`, `crates/apps/cli/src/sim_cmd/cache_template.rs`, `crates/runtime/vfs/src/host.rs` (`seed`), `crates/runtime/vfs/src/slot_view.rs`, `crates/platform/xapi/src/vfs_storage.rs` (`mount_cache`). Tests: `crates/runtime/kernel/tests/cache_slots.rs` (ignored; needs the disc), `crates/engine/engine/tests/map_status_differential.rs` (needs `H2_XBE`), `sim_cmd::cache_template::tests`, `map_copy::tests`, `crates/platform/xapi/tests/cache_seed.rs`.
Switches: `map-copy.lobby` ([Copy speed on the loading screen](#copy-speed-on-the-loading-screen), on for light hosts), `map-copy.menu` (the same section, on by default), `map-copy.direct` ([The payload, copied by the host](cache-slots-host-copy.md#the-payload-copied-by-the-host), on by default), `map-copy.keep` ([N: kept across launches](cache-slots-host-copy.md#n-kept-across-launches), on by default for a player's boot), `H2_SIM_CACHE_TEMPLATE` ([Sim batches: a warm Z:](#sim-batches-a-warm-z), on by default).

`crates/runtime/kernel/tests/cache_slots.rs` is an opt-in retail integration test.
It reads and analyses the supplied XBE at runtime, lifts the cache path and its
callees, compiles a bounded C module in scratch space, and runs it against the
real kernel/runtime/VFS. No retail bytes or generated code belong in Git.

Run from the checkout with `TMPDIR` set to scratch space:

```sh
CARGO_PROFILE_TEST_OPT_LEVEL=1 \
H2_XBE=/path/to/default.xbe H2_DISC=/path/to/halo2.iso \
cargo test -p kernel --test cache_slots -- --ignored --nocapture
```

The ISO is opened read-only by `DiscBackend`. Cache files and generated output
are temporary and removed on test exit, including panic. Allow roughly 2 GiB
of disk scratch in addition to the Cargo target. The default volume limits are
750 MiB each; guest memory stays under the runtime's separate 64 MiB budget.

The fixture enters `0x2141f0` at state 3 after opening the source. Retail code
owns header validation, slot choice (`0x214b80`), invalidation, payload work
(`0x1a1100`), MMX checksum (`0x123110`), publication and source close/staging
teardown. Engine job constructors and file workers, including the generated
XAPI file wrappers, run as lifted code. A deterministic FIFO adapter runs their
callbacks and completion flags without starting the full engine thread pool.
The clock and title allocator are the only other overridden entries; generated
XAPI ReadFile/WriteFile/SetFilePointer/GetFileSize/FlushFileBuffers/CloseHandle
call the actual kernel. The job adapter completes each submitted job inline,
so concurrent cancellation and thread scheduling are outside this fixture.
The title arena allocator/free boundaries delegate to the kernel's contiguous
allocator/free; a fixed FILETIME keeps eviction ordering reproducible.
The fixture initialises the XBE TLS template and publishes its signed index
for generated XAPI last-error storage, because it enters after startup.

This gate covers the storage boundary, not a whole campaign activation. It does
not execute `0x18f000`, new-map/BSP callbacks, or GPU/audio resource disposal.
Those remain runner integration checks; stable cache staging mappings cannot
establish that renderer or sound ownership is leak-free. It also does not
replace the engine's map/tag/BSP loader with the Rust map reader.

The run first fills menu (slot 2), shared (0), and SP-shared (1), then introduction
(4), tutorial (5), and Cairo (4). Shared and campaign headers require the menu
record; testing campaign without those prerequisite headers fails retail
validation. Slot selection is also checked with both active campaign slots and
with files exceeding each map type's capacity.

For every file, assertions cover exact payload completion counts and final
header count, the retail accumulated checksum, an independent scalar checksum
of the persisted payload, a streaming byte comparison against the read-only ISO
from offset 0x800 through physical source EOF, invalidation before copying, a
payload flush before valid-header publication, and byte-for-byte disk/resident
header agreement.
The expected header preserves the source fields with only the retail path and
timestamp edits. Reopening the cache handle, discarding/reloading its header
through the generated read worker, and submitting a warm request must cause
neither disc I/O nor payload writes.

The byte oracle uses a separate, unaudited `DiscBackend` and two 64 KiB buffers;
its reads do not change the guest I/O counts or consume injected failures. Cache
capacity beyond source EOF is excluded, and source/cache truncation is an error.
Synthetic regressions cover checksum-preserving corruption beyond the router
sample, short reads, a final partial-qword byte, and truncated streams. XOR
checksums remain checked as part of the retail publication contract, but do not
serve as evidence of byte-exact copying.

After each campaign transition a generated raw-resource read uses a separately
allocated kernel buffer; freeing it must unmap it. At the end, all four resource
selectors are checked against the correct cache files. Every copy and warm
reload must restore the guest mapping baseline and leave no continuation or
source handle alive. The baseline includes one reusable file-object pool page:
freed kernel pool capacity intentionally remains mapped. Successful formatting
of both scratch volumes after shutdown checks that no cache file object remains.

One-shot short read, short write, disk-full, and corrupted-payload injections
must leave slot 5 invalid, preserve active Cairo in slot 4, close the source,
and free staging. A pause after the invalidation flush and a destination reopen
must expose an invalid cache; resuming the retail copy must recover normally.
The full active Cairo payload is compared against the ISO after every injected
failure and after recovery; the recovered tutorial payload is also compared.
This pause/reopen test does not terminate and relaunch the whole runner.

## Converted campaign slots

At boot any installed store campaign reserves 640 MiB each for slots 4
and 5. With `map-copy.alias` their row is 1,000 MiB, of which the host files
hold 640 ([Rows past the host files](#rows-past-the-host-files)). This includes Halo 2 scenarios rebuilt from loose tags and imported
levels loaded directly without a campaign menu manifest. For Halo 2,
`boot::store_status::campaign_headers` reads the type and internal header
name from the scenario manifest via `TagRepo::scenario_identity`.

Loose converted Halo 1 campaigns reserve the largest required size
rounded up to a MiB, between 280 and 520 MiB.

Both the allocator and the selector read the campaign row at `0x448fc8`.
The validator checks its absolute 520 MiB bound before the type-specific
call.

The campaign hook at `CACHE_VALIDATE_HEADER` runs on return from
`0x122870`, with the original header in ESI. Only a failed check of a
campaign over 520 MiB can change AL. The hook checks both signatures,
version 8, type 0, a terminated name in the 32-byte field, registration
at boot and both the slot capacity and `map::writer::store_campaign_file_limit`
(`NATIVE_STORE_CAMPAIGN_FILE_LIMIT`, or `VIEW_STORE_CAMPAIGN_FILE_LIMIT` with
slot views). A registered store campaign over them keeps its rejection and
is logged once (`map_copy` warning naming the level and the limit).

An oversized loose override excludes its internal name from this extension.
Editor file reloads keep the 520 MiB maximum. Unregistered campaigns
outside the loose Halo 1 set retain the 280 MiB limit.

With a store multiplayer level and both store campaign slots, N: holds
200 + 520 + 2 × 640 = 2,000 MiB in a 2,030 MiB partition. Each file
remains below the 30-bit raw offset boundary. The tag memory limit applies
independently to the loaded metadata.

The VFS adds two slots' worth of growth to each selectable utility partition and
accounts for the extra space in the synthetic disk geometry. The size
lookup, slot selection and source inventory are documented with the
converter. [Campaign audio](../games/h1/assets/sounds.md#campaign-loops-and-cache-slots-built).

## Native multiplayer slot

Every boot gives slot 3 (multiplayer) 200 MiB, so any multiplayer map up
to `0x0c800000` loads: a converted Halo 1 map such as Sidewinder, a
package or a disc map. Slot 2 (main menu) gets the same 200 MiB: the
main menu carries one picture per multiplayer list slot, and the grown
list ([map-select.md](../extensions/game/map-select.md)) puts it past
retail's 80 MiB. Shared and single-player shared keep retail's
capacities. Code: `crates/extensions/game-core/src/campaign_cache.rs`
(the `multiplayer-cache` feature, always on, no switch).

A boot whose store holds a multiplayer level (`<data>/tags/<game>/levels`,
kind `multiplayer`) gives slot 3 `NATIVE_STORE_MULTIPLAYER_FILE_LIMIT`
(`0x20800000`, the validator's absolute bound) instead: the level is built
on open, so its image size is not known at boot, and an imported Halo 3 map
(Deadlock, Snowbound) with its sounds and effects passes 200 MiB. The
validator answers slot 3's word, so it accepts the same size, and
`level_sandbox::file_size_limit` checks such a level's build against it.
Every other boot keeps 200 MiB (`campaign_cache::multiplayer_slot`).

Forge and editor reloads read slot 3’s allocated capacity through
`campaign_cache::multiplayer_capacity`, capped at the validator’s absolute
bound. Forge checks the logical source length before allocating its snapshot,
then verifies the map type, name and checksum against the active level.

The slot table at `0x448f98` holds `{first slot, last slot, capacity}`
rows, read by slot initialisation (`0x2139d4`), selection (`0x214bd0`) and
`0x214c90`, `0x214cc0`:

| Row | Address | Slots | Retail capacity | Ours |
|---|---|---|---|---|
| main menu | `0x448f98` | 2 | `0x05000000` | `0x0c800000` |
| shared | `0x448fa4` | 0 | `0x0b400000` | the same |
| single-player shared | `0x448fb0` | 1 | `0x20800000` | the same |
| multiplayer | `0x448fbc` | 3 | `0x05000000` | `0x0c800000`, or `0x20800000` with a store multiplayer level |
| campaign | `0x448fc8` | 4-5 | `0x11800000` | up to `0x28000000` for store campaigns ([above](#converted-campaign-slots)); `0x3e800000` with `map-copy.alias` ([rows past the host files](#rows-past-the-host-files)) |

| Limit | Where | Multiplayer |
|---|---|---|
| Slot 3's and slot 2's capacities | the rows' words, written at boot before guest code runs | `NATIVE_MULTIPLAYER_FILE_LIMIT` (`NATIVE_STORE_MULTIPLAYER_FILE_LIMIT` with a store multiplayer level), `NATIVE_MAINMENU_FILE_LIMIT` |
| Header validator | `0x122870` calls `0x214ed0` for the type; the hook answers slot 3's capacity for type 1 and slot 2's for type 2 at that call (return `0x1228bd`) | the same words |
| Absolute | `0x12289b`, `0x20800000` | unchanged |
| Map writer and builds | `map::writer::cache_size_limit`; `level_sandbox::file_size_limit` for a store multiplayer level | `NATIVE_MULTIPLAYER_FILE_LIMIT`, `NATIVE_MAINMENU_FILE_LIMIT`; `NATIVE_STORE_MULTIPLAYER_FILE_LIMIT` for a store level |
| Editor reload | `campaign_cache::reload_limits` for slots 2 and 3 | the slot's capacity |

**Disk.** Each slot is its own file, sized to its capacity at boot, so
slots do not overlap. N: holds slots 2-5 and every utility partition grows
by slot 2's 120 MiB, slot 3's 120 or 440 MiB and both campaign slots' growth
(`vfs::Config::extra_cache_bytes`, at what each host file holds, not a
raised row's capacity), keeping retail's 30 MiB spare on N:;
the raw disk grows by three times that. Z: (slots 0-1, 700 MiB) is
unchanged. A `cache003.map` left at retail's size by an earlier build is
resized and zeroed by the boot's slot pass, which deletes the slots above
it, so the first boot copies those maps again.

**Guest memory.** The slot file is streamed; only the header's `+0x1c`
(index, BSP and metadata) is loaded into the arena, bounded by
`map::writer::max_metadata_size`, which is unchanged
([Growing the metadata](../formats/map/map-format.md#growing-the-metadata)).

Tests: `campaign_cache::tests` (the rows, the validator's type 1 answer,
the partition sums), the map crate's
`multiplayer_and_the_menu_have_the_native_limits`, and
`campaign_cold_warm_cache_slots`, which selects slot 3 for a
`0x0c800000` map on the resized row and none one byte over.

## Changed maps

A static read of the slot code (1.0 XBE), made when map packages became
installable while the game runs (docs/formats/content/maps.md §3):

- **Reuse is by path alone.** `0x214a60` normalises the requested path
  (`0x214db0`, which makes `d:\maps\<name>.map`, lowercased) and compares
  it case-insensitively (`0x11c920`) with each slot's resident header
  path. That path is header `+0x20`, which is record `+0x24` from
  `0x557c90` (stride `0x804`). Nothing else is compared: no valid flag,
  size, timestamp or `+0x2d0` checksum.
- **The path comes from the copier.** Copy state 4 (`0x214343`) writes it
  and stamps a FILETIME at header `+0x14c`. The source map supplies
  neither.
- **The source is not opened on a hit.** The status function `0x213f10`
  returns 3 on a path match. The copy machine's idle state, the request
  API `0x213d20` and the loader `0x18eaa0` all take 3 as ready to use.
  The DVD file is opened only in state 1, after a miss.
- **What invalidates a slot.**
  - Being picked for another map of its type: state 7 zeroes the
    resident header and writes a zero header to the slot file.
  - A failed copy.
  - At boot, `0x2136c0`.

  Only slot 1 is ever checked against the DVD again (`+0x144`), and only
  at boot.
- **Slots by type** (`0x214b80`):

  | Type | Map | Slot |
  |---|---|---|
  | 0 | campaign | 4-5 |
  | 1 | multiplayer | 3 |
  | 2 | main menu | 2 |
  | 3 | shared | 0 |
  | 4 | single-player shared | 1 |

  Slots 0-1 are on Z:, 2-5 on N:.

If the bytes at a path change within a session, the game can reuse a
stale copy while the slot still holds that path. Generated mods have
their own `T:\$c\<offer>\<name>.map` paths, so a mod and its retail
base already have distinct cache identities.
[Generated offers](../formats/content/maps-new-maps.md#package-offers)

Without invalidation, a stale multiplayer copy persists until another
multiplayer map loads. A campaign copy can survive up to two other
levels. The game keeps no copy
of the header outside guest memory during a session, so the on-disk
slot header does not matter. The record's resident header is the only
thing checked.

**The fix: the `map-slots` feature** (`crates/extensions/game-core/src/map_slots.rs`).

- **When it runs.** The main thread lists the slots after the sound service
  following `RENDER_FRAME`, and a worker looks at their maps, at least two
  seconds between looks. Resolving an inactive level reads hundreds of tags
  and variant tables, some 40 ms, so the next frame only drops what the worker
  found. Active campaign frames skip this work. The queue hook checks all
  eligible slots before campaign transitions and restarts.
- **What it checks.** Only while the copy machine is idle (`0x55bd04` is
  0), and only for slots 3-5 that are not the current map's (`0x55aca8`).
  It translates the disc or content path to its VFS name and asks
  `Vfs::map_changed`.
- **What it does.** A generated path is stale when its registered source
  changed or was removed and no open handle holds the old resolution.
  The hook zeroes the slot's 0x800-byte resident header, as state 7 does.
  The next request misses. The VFS then resolves the current source if
  the path is still installed.
  [VFS content maps](../../crates/runtime/vfs/src/content_maps.rs)
- **What an open file does.** A level's image stays the one a handle opened
  until the last handle closes, and a copy started meanwhile reads that
  one. A film's worker, which hashes the map after a match starts, has a
  reader of its own (`Backend::film_source`) and holds no handle.
- **What it leaves alone.**
  - Slots 0-2: copies of other maps check their headers as dependencies
    (state 4, `0x214390`).
  - The copy failure table (`0x55acac`): a path that failed three times
    stays refused for the session.

**A queued game** (`OPTIONS_QUEUE`, before: the menus, `game.load`, a
rules restart) checks slots 3-5 with the current one included
(`queued_candidates`), and clears the first path byte of each changed one
(`retire_keys`). The running map plays on to its transition. The queued
game can be the running store level under another sandbox
([asset-store.md](../games/h1/asset-store.md#settings)); a path hit would
run the old build's tags under the new build's entry and renderer source.

A background copy protects its destination while other resident paths
remain eligible for retirement. State 7 selects the destination at
`0x214477` and clears its header in the same main-thread step. States
8–19 protect that slot (`0x55bd10`) on both inspection and write.
When a queue overlaps a copy, the first idle return from `CACHE_COPY_STEP`
rechecks the resident keys, including the newly published copy.

A level image reports a change once per source path. Each check shares
that result across matching slots. The periodic sweep defers an inactive
duplicate of the current file until the queue can check both keys together.
Full header drops and explicit reload reservations still require an idle copier.

**Native readers open the slot's source.** The renderer's loaders, the
HUD kit and the menu overlay read the running map through
`native_map::open`, which opens the file the active slot was copied from
(`map_slots::active_file`, published by `loaded_map` before
`GAME_ACTIVATE` and again at the start), not a path built from the map's
name. A disc map, a mod or Live map in the data partition's content
store (`m-<id>-<MapId prefix>`), a Forge build and a rewritten or
spliced file (`vfs::FileSource::Memory` or `Spliced`) all resolve
through it. A slot path the VFS cannot serve fails the open, naming the
path; only a map that is not the running one (a disc map named by a
caller) is found by `<cdrom>\maps\<name>.map` or the disc's headers.

The mount lives as long as the boot (`boot::run_configured`). The map
builds take turns in three lanes (`native_map::begin_load`), one build at
a time in each, grouped by the state they share:

| Lane | Builds | Shares | Waits for |
|---|---|---|---|
| World | BSP, screen effects | nothing with the others | an older world build |
| Objects | object definitions, first person | the object pass memo (`object_program::clear_pass_memo`), which an object load empties as it starts and ends | an older object build |
| Lights | light models (`native_lights_glue::models`) | nothing: its own map reader, shader library and buffers | an older light model build |

A long object preload walks every definition; the world and the light
models start beside it. Each lane's builds still take turns, so its
scratch headroom holds one build at a time. A stage without a lane of
its own waits in the objects'. A build queued in its lane
can still run after the guest has ended; its open then fails with "the
game ended before the load ran", not "the map's VFS is not mounted",
which means no boot mounted one.

**Reloading an editor play copy.** Queueing the same scenario can hit the
active slot without opening the source. The copier closes the DVD source
after publishing its header. Subsequent resource reads use the cache slot's
file handle. The warm lookup, source close and resource routing are covered
in `crates/runtime/kernel/tests/cache_slots.rs`.

For `map.reload {file}`, a worker prepares and validates the play copy.
At the tick boundary the agent checks the active source, idle copier and
readability of the pending options and their flag. It reserves the DVD source and clears the first byte of each matching
resident path. An open guest handle refuses the reservation. If a write
fails, the host retains the original keys for rollback. It restores a
key only while that slot still belongs to the old source. A slot claimed
by a later load keeps its new key.
The cache file, slot handle and other header fields stay intact.

After an interrupted queue call, the host compares the pending options
with the reload's options before the transition runs. A match publishes
the binding and applies the staged skull selection. Missing, superseded
or unreadable options finish the request with an error and release the
DVD reservation. Later ticks retry any outstanding key restoration.

The expected sequence for a same-map reload is a **static inference**.
The pending transition tears down the active slot, the path lookup at
`0x214a60` misses, and state 1 reopens the DVD source for the retail
copier. The storage fixture exercises the individual copy and warm-lookup
paths. An end-to-end fixture for active-slot teardown followed by that
reopen is pending. [Level boot](../apps/app/level-boot.md#how-the-game-starts-its-first-map)

Tests: `map_slots` (synthetic guest memory: drops, the current slot, a
copy in flight, the shared slots, a refilled slot, a queued game's keys;
one store level queued under three sandboxes in turn over a VFS) and
`crates/runtime/vfs/tests/packages.rs` (`map_changed`). Nothing here is checked
in game; see the lane report for the in-game checks.

Known gaps:

- An explicit `H2_MAP_DIR` override for `shared`, `single_player_shared`
  or `mainmenu` takes effect when its slot is refilled. Slots 0–1 are on
  Z:, which survives a reboot.
- Without an explicit file rebind, a map loaded again straight after itself
  can reuse its current slot. The multiplayer
  lobby runs on the main menu (slot 2), so between games slot 3 is not
  current. That is expected, not checked.

## Slot views

A slot file can be served as a view of its source map, so nothing is
copied and the slot takes no disk. `Vfs::bind_slot_view(slot, source,
capacity)` binds the slot file open as `slot` to the file open as `source`
(`crates/runtime/vfs/src/slot_view.rs`, `SlotView`). The copy machine binds
it at each payload's first chunk with `map-copy.alias`
([The copy machine binds the view](#the-copy-machine-binds-the-view)).

```
offset   0 ......... 0x800 .................. source end ........ capacity
         | header    | source bytes            | zeros            | EOF
         | overlay   | (read from the source)  |                  |
```

| Operation on a bound slot | Answer |
|---|---|
| Read `0..0x800` | the header overlay, zeros when bound |
| Read past `0x800` | the source's bytes, then zeros up to the capacity |
| Length (`query_information`, `query_path`, directory listings) | the capacity |
| Write inside `0..0x800` | kept in the overlay, in memory |
| Write past `0x800`, bytes equal to what the view serves | accepted and discarded |
| Any other write past `0x800`, or one past the capacity | refused whole, nothing applied: `SlotViewError` names the slot and offset on stderr, the guest gets `STATUS_MEDIA_WRITE_PROTECTED` |
| `set_end_of_file` | the capacity is accepted; any other length is refused the same way |
| `flush` | nothing to do |
| `host_file`, `file_source`, `identity`, mapped guest reads | none: the slot's host file is not its bytes |

Rules:

- The binding belongs to the slot's path, not its handle: every later open
  sees the view. It ends with `Vfs::unbind_slot_view` (which returns the
  view and its header), an overwrite or deletion of the slot file, or a
  format of its volume. Binding again replaces it.
- The source is opened once, at the bind, and held, so a replacement of
  its path does not reach the view. Its identity (`Backend::identity`: path,
  region, length, modified time, inode, as in the slot-sources records of
  [N: kept across launches](cache-slots-host-copy.md#n-kept-across-launches))
  is recorded. `Vfs::check_slot_views` names each source again and returns
  `SlotViewError::SourceChanged` for every view whose identity differs; a
  changed view keeps serving its held source and reports the change until
  the caller binds it again. A source with no identity never reports one.
- The bind fails, binding nothing, when the source or the header is longer
  than the capacity (`STATUS_FILE_TOO_LARGE`), when the source's backend
  gives no `FileSource`, when the raw overlay edits the source, or when the
  source changes while it is opened.
- A snapshot, a relaunch and N:'s format carry bindings
  ([bound slots across launches](cache-slots-host-copy.md#bound-slots-across-launches)).

Tests: `crates/runtime/vfs/tests/slot_view.rs`, `slot_view::tests`.

### The copy machine binds the view

`map-copy.alias` (on by default, with `map-copy.direct`;
`crates/extensions/game-core/src/map_copy_direct.rs`, `advance`, `bind`,
`jump`) replaces the host copy of
[the payload](cache-slots-host-copy.md#the-payload-copied-by-the-host)
with a view. The game's own steps around the payload stay as retail's.

```
state 8    the game zeroes the slot's header (the slot file, unbound)
state 11   payload start (offset 0x800, moved 0):
           host: unbind any view the slot had (note_start)
                 bind the slot to the source at its row's capacity
                 checksum cached?  yes: jump to after the penultimate chunk
                                   no:  read the chunks (no writes), as the copy would
           no copy buffer yet (a session's first copy)? the game allocates it and
           copies this chunk itself; the host binds at the next
state 11   the game's last chunk: read the source, write the slot (equal: the view takes it)
state 12   the game folds it into the checksum, compares with the header's
later      the game writes the header: it lands in the view's overlay
```

| Piece | What it is |
|---|---|
| Capacity | the slot table row (`0x448f98`, {first, last, capacity}) that holds the slot (`map_copy_direct::slot_capacity`), raised for store campaigns ([Rows past the host files](#rows-past-the-host-files)) |
| The bind | `kernel::Kernel::bind_slot_view` (both guest handles through `file_handle`, then `Vfs::bind_slot_view`); it returns the source's identity |
| Left after the bind | `offset` at the last chunk's start, `asked` and `moved` one chunk, the job serial counted once per chunk stood in for, the buffer holding the penultimate chunk, `checksum` as retail's state 12 leaves it after that chunk: exactly the globals retail's own chunks leave, so the game's next state 11 submits the last chunk's job |
| The checksum | `map_copy_direct::CHECKSUMS`: the XOR of every whole qword of `0x800..total` (counted from `0x800`, unseeded, unfolded), keyed by `v<SLOT_FORMAT> <identity>` and the range. The first copy of a source reads it chunk by chunk as the host copy reads (the game's own chunks in between folded from its buffer), then reads the last chunk to complete it. With it cached, the bind reads only the last two chunks, and those the game copied before the bind: the machine's checksum is the cached XOR less the last chunk's qwords, seeded per chunk as `0x123110` seeds an odd qword count, folded |
| Source changed | before a cached value is used, `Vfs::check_slot_views` (`Kernel::slot_view_changed`): a change of the slot's source drops the value, binds again and reads again |
| No identity | a source with none (the raw overlay, a memory file) is bound but never cached: every copy reads it |
| A bind that fails | logged once a payload (`map_copy` warning naming the slot and the VFS error); any view the slot had ends, and the host copies the payload into the slot file as `map-copy.direct` does. The copy is the game's own behaviour, so this fallback is allowed |
| A view that ends mid-payload | (the slot file overwritten or its volume formatted) the payload bytes before the current offset are copied into the slot file then, with a warning, and the copy goes on into the file |

**The log.** The payload's `map_copy` line reads `slot N: alias, <MB> MB
in <ms> ms (a view of the source, nothing copied; <MB> read by the host[,
checksum cached])`.

What stays: the slot's host file is not written past its header while
bound, so N: grows by nothing for the payload. The header the game zeroed
at state 8 stays zero on disk; the binding, its header and the checksum are
recorded beside it and come back at the next launch
([bound slots across launches](cache-slots-host-copy.md#bound-slots-across-launches)).
`H2_FEATURES=-map-copy.alias` copies as `map-copy.direct` does.

Tests (`map_copy_direct::tests`, the synthetic machine with a modelled
view): the bind leaves the globals, the job serial and the compare as the
game's own steps, with no payload byte written and the slot reading as the
source past its header, first by reading every chunk and then from the
cache with one read; a paced game's copy caching the checksum across its
own chunks; a changed source bound again and read again; a failed bind
taking the copy, tried once; the row capacity lookup; a source past the
held row bound at the raised row, and refused (copied) at the unraised one.

### Rows past the host files

A bound slot's capacity costs no disk, so with `map-copy.alias` the boot
raises the campaign row past what slots 4 and 5's host files hold
(`campaign_cache::configure`, `campaign_row`, `raised_slots`). A slot that
is not bound keeps its host file at the size it has without the raise; the
VFS answers the rest (`vfs::RaisedSlot`, `vfs::Config::raised_slots`).

| | Without views | With views (store campaign installed) |
|---|---|---|
| Campaign row (`0x448fc8 + 8`) | 640 MiB | 1,000 MiB (`VIEW_STORE_CAMPAIGN_FILE_LIMIT`) |
| Host file of slot 4, 5 | 640 MiB | 640 MiB (`held`) |
| N:'s growth (`extra_cache_bytes`) | from 640 | from 640: the raise adds nothing |
| Validator hook ceiling, store build limit | `NATIVE_STORE_CAMPAIGN_FILE_LIMIT` | `VIEW_STORE_CAMPAIGN_FILE_LIMIT` |

```
host file   0 ................ held (640 MiB)
guest       0 ................ held ........ capacity (1,000 MiB)
                                 | zeros, no host bytes
bound       0 header | the source's bytes ... | zeros ... capacity
```

**Preallocation of a raised slot**, the slot file not bound:

| Operation | Answer |
|---|---|
| Length (stat, query, listings) | a host length in `held..=capacity` reads as `capacity`; any other is the host's, so an empty or odd-sized file still reads as the wrong size to `0x213970` |
| `set_end_of_file(capacity)` (`0x213970` sizing a slot) | the host file is set to `held`, or left as it is when already in `held..=capacity` |
| `set_end_of_file` to any other length | set as asked |
| Create's allocation hint | capped at `held` |
| Read past the host file, before `capacity` | zeros |
| Write | to the host file as asked: past `held` it takes partition space |

Bound, the view answers as in [Slot views](#slot-views) at the raised
capacity and the host file stays at `held`. Every raised slot file reads at
the row's capacity, so the boot's slot pass accepts a slot kept or blanked
across launches at `held` as it does today.

**Where the raise stops.** A copy into the host file of a map larger than
`held` (a bind that fails, or a view that ends mid-payload) takes
partition space N: does not reserve: with retail's 30 MiB spare it fails as
a full disk does, and the game's copy failure path refuses the map (three
fails refuse its path for the session). Only store campaigns are raised;
loose Halo 1 levels keep the 520 MiB validator bound, and slots 2 and 3
keep their rows. The web runtime grows its VFS rather than building it from
`vfs::Config`, so it raises nothing (`configure`'s `slot_views` false).
Bindings do not carry over a relaunch: the slot is bound again at its next
copy.

**The store build.** `level_sandbox::file_size_limit` gives a store
campaign `map::writer::store_campaign_file_limit`, 1,000 MiB with slot views;
the boot sets it from the switches (`level_sandbox::set_slot_views`,
`map_copy_direct::alias_enabled`), on until told. A build over it fails
naming the level and the limit
(`level <stem> under sandbox <s>: map exceeds the engine's cache size limit (…, limit …)`).
`level_sandbox::size::measure` measures a level over the limit too, and the
example `level_size` of `h3-import` prints what takes the room.

Tests: `campaign_cache::tests::slot_views_raise_the_campaign_row_past_the_host_files`
(the row, the raised files, the validator's answer and acceptance),
`crates/runtime/vfs/tests/slot_view.rs`
(`a_raised_slot_answers_its_capacity_with_no_host_bytes_behind_it`),
`slot_view::tests` (`RaisedSlot`), `map_copy_direct::tests`
(`a_source_past_the_held_row_is_bound_at_the_raised_row`), and the map
crate's `multiplayer_and_the_menu_have_the_native_limits`.

## Copy speed on the loading screen

**The finding.** A level or menu load on a map that is not in its slot
yet is paced by frames, not by the disc. The loading-screen loop
`0x163890` (called from `GAME_ACTIVATE` at `0x18f14b` and from the menu
paths) steps the copy machine (`CACHE_COPY_STEP`, `0x2141f0`) once per
iteration and draws and presents a loading frame in between:

```text
0x163955: progress; if [0x55bd0c] { 0x2141f0() }   ; at 0x1639bd
          SwitchToThread()                          ; 0x2d2084
          draw the loading screen, present, frame wait
          while the copy status is 0, 1 or 2
```

Each step submits one job of at most 1 MiB (a read, then a write; the
sizes at `0x448ff0`) and clears the job-done byte `0x55bd0c`
(`0x1a1286`); the worker sets it when the job is finished, and the loop
steps only while it is set. On the console the DVD set the pace. Here a
read is a synchronous host read, finished by the worker's next slice, so
the copy runs at exactly 1 MiB every two loading frames.

From a 03a_oldmombasa headless boot on fresh data (master 26f45a90,
`H2_FRAME_STATS_CSV`): presents 1 to 1744 are all the loading screen
(20 draws each), 824 of them read exactly 1 MiB, 838 MiB in all (main
menu, shared, single-player shared, then the level), and the level is
loaded at present 1744. The d3d report counts 15 vertical blanks over
those 1,744 presents: the loop does not wait on the display, so guest
time barely moves and the pacer never sleeps. The load costs 1,744 times
whatever one loading frame costs the host: 3.2 to 5.7 s headless, far more
in a window where each present is dearer.

**The fix: the `map-copy` feature** (`crates/extensions/game-core/src/map_copy.rs`, on by
default, `H2_FEATURES=-map-copy` turns it off). When the copy machine is
called from the loading-screen loop (return address `0x1639c2`), a
`before` hook answers with an async body that runs the step the loop
asked for, then up to 15 more (127 more when the batch starts in payload
state 11 or 12 for one of the shared or menu slots 0–2), each once the
job before it is done,
yielding with `SwitchToThread` as the loop does (at most 8 yields a job;
a job still running is left to the next frame). The loading loop's batch
also stops after 60 ms of wall time (`FRAME_LIMIT`, at least one step), so a
slow host still presents a frame and advances the bar between batches. It stops when the machine
is idle (`0x55bd04` is 0). The machine sees the same calls in the same
order with the same job results, only with fewer frames drawn between
them; the game's own flush loop `0x213fa0` steps it back to back with
nothing drawn. The flush loop's call is left alone.
`H2_FEATURES=-map-copy.boot` uses the 16-step budget for all slots.

**The main loop's copy.** The main loop steps the machine once a frame
too, only while the job-done byte is set (the test at `0x12b564`, the
call at `0x12b56c`, returning to `0x12b571`; it ignores the result). That
is the copy the System Link lobby waits on while the match's map goes
into slot 3, and the copy a campaign start from the difficulty menu waits
on behind the menu's loading widget: 1 MiB every two main-loop frames.
`0x2141f0` has three direct callers: this one, the loading-screen loop
(`0x1639bd`) and the flush loop (`0x213fc0`).

| Where the main loop runs | Sub-feature | Answer while copying |
|---|---|---|
| A light host (a sim or a dedicated host) | `map-copy.lobby`, on there (`profile_switches`, `crates/extensions/game/src/registration.rs`), off elsewhere | up to 16 steps, step-counted |
| Any host, while the main menu is the active game (`level_boot::active_mode` is 3) | `map-copy.menu`, on by default | up to 16 steps, handing back after `MENU_FRAME_LIMIT` (16 ms) |
| A campaign or multiplayer game | none | the original call |

- **Same calls.** Either boost makes the same calls in the same order
  with the same job results, in fewer frames. The title still owns reads,
  checksums, invalidation, flushes and header publication.
- **Idle.** The main loop calls the machine every frame, idle too. An
  idle machine gets the original call (the mode is not read); a copy that
  call starts is boosted from the next frame.
- **The menu's limit** keeps the menu and its loading widget drawing
  while the copy runs.
- **A/B arms:** `H2_FEATURES=-map-copy.lobby`, `H2_FEATURES=-map-copy.menu`.
  Numbers: [notes/2026-12-05-load-cpu-waits.md](notes/2026-12-05-load-cpu-waits.md).

Tests (`map_copy::tests`, a synthetic copy machine and worker): the same
bytes, checksum and step sequence in 3 frames instead of 42 for 21
chunks; from the main loop's return address with `map-copy.lobby`, the
same bytes, checksum and steps in 6 frames instead of 82 for 41 chunks;
with `map-copy.menu` in the menu, in 4 frames instead of 62 for 31
chunks; a slow worker; a job that outlasts its yields; idle; the plan.

### The source not resolved yet

The main loop copies more than the level being loaded. Each frame
`0x12b571` calls `0x163820`, which picks the session's campaign level
(`0x163680`, then `0x163610` through `0x19c270` and `0x19c440`) and
requests it with `0x213d20`. In the menus the main loop copies that
level ahead.

| State | Where | Does |
|---|---|---|
| 0 | `0x214222` | Normalises the request at `0x55bf28` into `0x55bd21` (`0x214db0`), giving `d:\maps\<name>.map` |
| 1 | `0x214292` | Opens `0x55bd21` (`0x1a0b40`), keeps the result at `0x55bd00`, then goes to state 2 |

The states are the switch at `0x21421b` over the table at `0x214858`.

A store level resolves when the VFS first opens it, which takes 4 to 5 s
for a Halo 2 campaign level. On the main loop that wait is the game
thread's.

**The hold: `map-copy.ready`** (on by default; `map_copy::source_waits`,
`opening_source`, `may_hold`, `player_waits`). The `map-copy` hook checks the call
before it runs:

1. The machine is in state 1, and the call returns to the main loop
   (`0x12b571`) or the loading screen (`0x1639c2`).
2. `native_map::level_waits_for` looks at the source's VFS file as a
   background reader.
3. If the file is a store level that is not ready, the hook asks for it
   (`Vfs::prepare`) and returns AL 0 without stepping. Both callers drop
   AL.
4. The loop draws and calls again next frame. When the level is ready,
   the step opens it without waiting.

Only the requested level resolves
([asset-store.md](../games/h1/asset-store.md#resolved-ahead)):

| Held from | Who waits | The level resolves |
|---|---|---|
| The main loop (`0x12b571`) | nobody: a prediction | on the DVD level backend's worker, at background QoS |
| The loading screen (`0x1639c2`) | the player | urgently (`vfs::level_map::as_urgent`), on a `vfs-level-open` thread at a load's QoS; a level the worker already has in hand raises the worker instead |

The flush
loop `0x213fa0` steps back to back with nothing drawn, so its call opens
at once, as retail's does. A path that is not a store level, or that
cannot be made ready off the VFS lock, is never held. Each hold logs one
`map_copy` line when it starts and one with its milliseconds when it ends.
`H2_FEATURES=-map-copy.ready` opens at once.

Tests: `map_copy::ready_tests`.

### A level that is still to come

On a phone, an Apple TV or a headset that ick plays on, the disc's maps come
while the game runs
([device-play.md](../apps/device-play/device-play.md#what-the-game-waits-for)).
`maps_coming.rs` has which of them are not there; no other game has any.

| The machine opens | It is not there | Because |
|---|---|---|
| A level that lacks something | the step is skipped, from the main loop and the loading screen, and once more before each step of a batch | the menu's loading widget and the loading screen draw on and call again. A request of the same or a higher priority still takes the machine: `0x214990` moves it on from state 1 |
| `shared.map`, `single_player_shared.map` | it fails, as retail's open does | the main loop asks for them ahead at priority 5 and 3, and a held one would keep every level out |

After three failed copies the status `0x213f10` answers 4 for a map and nobody
asks for it again: eight of `0x108` bytes at `0x55acac`, the path first, the
count at `+0x104` (`0x214100` adds one, `0x2141d0` tests it).
`maps_coming::arrived` clears the entry of a map that came, as retail's
`0x2141b0` does after a good copy, so the next ask copies it.

A level asked for at priority 1 (a screen waits for it) or 2 (the loading
screen) is what the person picked, and goes to the front of what is sent. One
at 0 is the game's own guess.

Tests: `maps_coming::tests`,
`map_copy::tests::a_level_that_is_still_to_come_waits_and_the_sending_goes_on`.

## The status poll

A static read of the 1.0 XBE, and a memo of its answer, always on
(`crates/engine/engine/src/map_status.rs`,
the hooks in `crates/engine/sim-bridge/src/sim_status_poll.rs`, registered
on light hosts).

- **The poll.** `0x163680` (called by `0x163820`) picks the map to load
  next. Each call asks the status `0x213f10` about scenario paths held in
  `0x4687fc`, `0x468800`, `0x468804` and `0x468808` (the main menu's is
  `scenarios\ui\mainmenu\mainmenu`): two to five calls, each from the same
  stack depth with the same paths, every frame of a game.
- **The status.** `0x213f10` (EAX a C string) returns 3 when a slot holds
  the path (`0x214a60`, case-insensitive over the six resident paths at
  `0x557cb4`, stride `0x804`), 4 when a copy request names it and its state
  at `+0x104` is 3 or more (`0x214060`, exact compare over eight requests
  of `0x108` bytes at `0x55acac`), 2 when the first queued path
  (`0x55bd21`) matches and `0x55bf24` is not -1 (`0x213e30`), 1 when the
  second (`0x55bf28`) matches and `0x55c028` is not -1 (`0x213e90`), else 0.
  Each step normalises its side again with `0x214db0`: the name after the
  last `\` (a `t:\` or `w:\` path whole), cut at the first `.`, lowercased,
  then `sprintf` to `d:\maps\%s.map` (`%s.map` for `t:\` and `w:\`). One
  answer costs two to seven `sprintf` calls and their CRT string compares.
- **What it reads and writes.** Besides the path: the six slot paths, the
  request block, the bytes `0x55bd21` to `0x55c02b`, and the CRT locale
  handle `0x480ce8` (`tolower`, `0x321846`, reads tables only when it is
  not 0). It writes only its own stack below the entry ESP, preserves EBX,
  ESI, EDI and EBP, and leaves EAX, ECX, EDX and the arithmetic flags,
  whose last writer is `add esp, 100h`.

`engine::map_status::Cache` keys an answer on the entry ESP, the path
pointer, the path's bytes (at most 240, so every compare ends inside the
blocks), and a copy of everything else listed above. A `before` hook on
`MAP_STATUS` returns the kept EAX, ECX, EDX and arithmetic flags on a hit;
on a miss the original runs and an `after` hook keeps its answer if the
path and the blocks still read as they did at the entry. Any change to a
read byte is a miss, so the copy machine, `map_slots` and a loaded
snapshot need no notice. A longer path, a queued path with no NUL in its
block, or a locale other than C runs the original every time; the first
such call prints one line. Not reproduced: the original's stores to the
dead stack, and the continuation token the `after` hook's shadow call
leaves at the entry ESP during a miss.

Tests: `map_status::tests` and `sim_status_poll::tests` (synthetic guest
memory: keys, every block, a change during the call, bypasses, the plan);
`map_status_differential` (needs `H2_XBE`): the status and the frame poll
against the lifted original over seeded slots, requests and queues, each
case run seeded (a miss), with fresh dead-stack garbage (a hit) and after
one changed byte, comparing every register and every store outside the
dead stack.

## Sim batches: a warm Z:

Each `h2 sim batch` and `h2 sim train` run has a data directory of its own
(`<out>/runs/<id>/data`, [sim.md](../live/sim-bench/sim.md)), so every boot copies maps from
the disc into the cache slots. What survives a boot decides what can be
kept warm.

**What makes a map cached.** All of it is in files under the data root,
and the boot reads it back:

- **The preferences.** `z:\preferences.dat` (0x1fc bytes, signed) is
  read at boot (`0x121350`) before the cache services start. A missing or
  invalid file leaves the defaults (`0x121220`): language -1 at
  `0x510838`, build 0 at `0x510a08`. The cache services (`0x2136c0`) then
  compare those with the running language and build `0x2651`; on a
  mismatch they delete `cache000.map` to `cache005.map` on both Z: and N:
  (`0x2138f0`) and store the current values, which the main loop saves
  to the file (`0x121120`). So a data directory with slot files but no
  preferences file loses its slots at boot and copies every map again.
  The file is the 0x1e8 bytes after a 20-byte signature, which the load
  checks with the bytes read (0x1fc) and the version word (8). The
  signature is non-roamable (`XCalculateSignatureBegin(1)`, `0x2d6765`):
  HMAC-SHA1 keyed with `XboxSignatureKey`, then again keyed with
  `XboxHDKey` (`0x2d6532`). Where `XboxHDKey` reads all zero, as ours
  does, `0x2d6532` keys with the EEPROM's bytes 0x36 to 0x46
  (`XC_MAX_ALL`), so the kernel answers that query with its image
  ([XAPI.md](../../crates/runtime/kernel/XAPI.md)), zero there. Left
  unanswered, the key is 16 bytes of whatever the stack holds, the
  signature differs between the save and the next boot's load, and every
  boot deletes all six slots.

- **The slot files.** Slot *n* is `cache%03d.map`: slots 0-1 on Z:
  (`disk/Partition5`), slots 2-5 on N: (`disk/Partition4`)
  ([xapi.md](../platform/xapi/xapi.md#the-second-cache-volume-n)). Each starts with the
  map's 0x800-byte header (`head` at 0, `foot` at 0x7fc). The copier
  writes a zero header first and the map's header only after the payload
  is flushed, so a valid header means a finished copy
  ([the integration gate](#campaign-cache-integration-gate)). The resident
  record at `0x557c90` is loaded from that header; reopening a slot and
  reloading its header causes no disc read or payload write
  (`crates/runtime/kernel/tests/cache_slots.rs`).
- **The FATX metadata.** Each file's times and attributes are a record
  under `metadata/PartitionN/<name in hex>/record`
  (`crates/runtime/vfs/src/host.rs`, `record_path`). A missing record
  reads as the host file's times.
- **The cache database** (which partition is whose, raw-disk byte
  0x800) is not on disk: the kernel seeds it in memory on every boot
  (`crates/runtime/kernel/src/rawdisk.rs`).

**What survives a boot.** XapiInitProcess mounts Z: without a format
(`fFormatClean = FALSE`, [xapi.md](../platform/xapi/xapi.md#launch-utility-and-startup)),
so slots 0 (`shared`) and 1 (`single_player_shared`) persist. N: is
formatted by `XMountCacheDrive` on every boot
(`crates/platform/xapi/src/cache.rs`, `VfsStorage::mount_cache`). On
retail, and on a light host or a sim, the main menu (slot 2), the
multiplayer map (slot 3) and campaign levels (slots 4-5) are copied again
on every boot. A player's boot keeps the ones whose source is unchanged
([N: kept across launches](cache-slots-host-copy.md#n-kept-across-launches)). The map the System
Link lobby waits for is in slot 3, on N:.

**What the boot accepts.** After that check, `0x213970` opens each slot
file with `OPEN_ALWAYS`. A file whose size is not its slot's capacity is
resized and gets a zero header (and the first such file has the higher
slots' files deleted). A file of the right size has its header read
(`0x2149c0`) and checked by `0x122870`; only slot 1 is also checked
against the DVD. Slots 2 to 5 on N: are taken as slot 0 on Z: is,
so a valid slot file on N: after the format is used.

**What a slot depends on.** The payload is the disc map's bytes. The
header is the map's header with two edits: the path (copy state 4,
`0x214343`) and a FILETIME at `+0x14c`, the guest's clock at the copy.
The FILETIME orders eviction between campaign slots 4-5 and nothing
else reads it. Nothing in Z:'s slots names the run, its seed, its
session or its match. The boot checks slot 1 against the DVD (`+0x144`),
and `0x2136c0` invalidates on the language or build the preferences
hold, so a template made by the same image from the same disc, carrying
its preferences file, passes both.

**What a warm Z: changes.** Only work before the match: a boot that
finds slots 0-1 valid skips their copy, so the loading screen draws
fewer frames before the main menu. The sim writes the shared random seed
(`RANDOM_SEED_PTR`) and the spawn words at the match's first tick
(`crates/extensions/game-core/src/sim_glue.rs`), and its tick 0 is the match
start. Lobby length and frame counts can already differ between cold
runs (a copy job still running is left to the next frame, `map-copy`),
and repeated runs give identical `state_hashes_v1`
([notes/sim.md](../live/sim-bench/notes/sim-mode.md)). That a warm Z: leaves every tick hash
unchanged is inferred from this, not yet measured: an A/A `h2 sim diff`
of a warm run against a cold one on the same seed checks it.

**The template.** `h2 sim batch` and `h2 sim train` (`play_runs`) keep
the finished cache files per image in `<out>/sim-cache/utility/<key>/`, one directory a part, each
with `disk/` (the files) and `metadata/` (their records):

| Part | Files | Placed |
|---|---|---|
| `utility/` | Z:'s finished `cache000.map` and `cache001.map`, and `preferences.dat` | into the run's Z: before it boots |
| `cache/mainmenu/` | N:'s `cache002.map` holding `d:\maps\mainmenu.map` | into N: after the boot's format ([a warm N:](#sim-batches-a-warm-n)) |
| `cache/<map>/` | N:'s `cache003.map` holding `d:\maps\<map>.map` | the same |

The key hashes the image's build stamp (`<dylib>.stamp`), the disc's
path, length and mtime, and the running `h2`'s, so a new build, disc or
`h2` starts a new template; saving any part removes the other keys'. The
map is not in the key: each map's slot 3 is a part of its own. A Z: part
is saved only with its preferences file, since without it the boot
deletes the slots. A slot 3 part is saved only when its header names
the run's map on the disc; a Map Pack map (a `t:\` path) has none.

- **Populating a run.** Before a run boots, the batch puts the
  template's Z: files and their records into the run's
  `disk/Partition5` with `fclonefileat` (copy-on-write on APFS, so the
  runs share one copy's blocks). Where cloning fails it copies
  (`std::fs::copy`, which shares extents through `copy_file_range` on
  Linux filesystems that can) and the run's status line says
  `copied, no clone`. A Z: that already has one of those files is left
  alone and never becomes the template. The run's other Z: files never
  enter the template.
- **Making it.** The first run of each map that finds a part of the
  template missing claims that map; the batch's other runs of that map
  wait for it to finish rather than copy the same maps at once. It uses
  the parts that exist. If it exits 0, each missing part is staged in
  `.staging-<key>-<pid>-<n>` and renamed into place, so concurrent savers
  (two maps, or two batches on one image) leave one whole part. A batch
  claims once a map: if that run saves nothing, the map's other runs go
  on without.
- **Cleanup.** The batch removes `<out>/runs/<id>/data` after each run
  and `h2 lab` removes every `runs/*/data`
  (`crates/apps/h2-lab-client/src/simbench.rs`, `remove_run_data`). The
  template is under the image's `--out`, not the batch's, and the run's
  copies are clones, so neither touches it.
- **The switch.** `H2_SIM_CACHE_TEMPLATE=0` (or `off`, `false`, `no`)
  makes every run copy Z: and N: from the disc, the cold reference.

## Sim batches: a warm N:

Every boot formats N: (`XMountCacheDrive`, `VfsStorage::mount_cache`),
and the format stays. Straight after it, before the title opens anything
on N:, the VFS clones the directories `vfs::Config::cache_seed` names
into the empty partition (`Vfs::seed_device`, `HostBackend::seed`): each
directory's `disk/` files and their `metadata/` records, with
`fclonefileat` where it can (`vfs::clone_or_copy`). A sim batch names
the template's `cache/mainmenu` and `cache/<map>` parts in
`H2_SIM_CACHE_SEED` (joined as `PATH` is) on each child; the boot reads
it on a light host. The boot then finds valid slot 2 and slot 3 headers
([what the boot accepts](#sim-batches-a-warm-z)) and copies neither, and
the System Link lobby's status for the match's map is 3 at once.

The batch seeds N: only behind a warm Z:, and slot 3 only with slot 2:
at boot the first slot file of the wrong size (an empty slot 0 or 2)
makes `0x213970` delete every higher slot's file, a seeded one too.

- **Exactness.** The guest reads the same payload bytes. The header's
  FILETIME (`+0x14c`) is the producer's, and orders eviction between
  campaign slots only. The preferences file is the producer's at its
  exit: the language and build, plus menu-time values it saved (such as
  the lobby's last map at `0x51098c`). A cold run starts from defaults.
  That none of this reaches `state_hashes_v1` is not measured; an A/A
  `h2 sim diff` of a warm run against a cold one on the same seed, with
  `impl.sim.arena-hash`, checks it.
- **Failure.** A seed that cannot be placed (a name already there, a
  read error) formats the partition again and prints
  `vfs: N: not seeded (...)`; the title finds an empty N: and copies, as
  a cold run does. A file open on N: refuses the seed as it refuses the
  format. A placed seed prints `vfs: N: seeded with <n> files`.
- **Disk.** On APFS the seeded slots are clones of the template, so a
  run's `disk/Partition4` adds no blocks until the guest writes it.

Tests: `crates/platform/xapi/tests/cache_seed.rs` (a seeded N: holds the
slots and records after its format, an unseeded one is empty, only N: is
seeded, a failed seed leaves it empty); `cache_slots.rs` copies Lockout
into slot 3, keeps it as a seed, formats and seeds N:, and reopens the
slot with no disc read or payload write.

