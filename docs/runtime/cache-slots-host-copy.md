# Map copies the host shortens

Status: Built.
Code: `crates/extensions/game-core/src/map_copy_direct.rs` (`advance`, `note_start`, `observe`, `idle`, `census`), `crates/extensions/game-core/src/map_copy.rs` (`paced_direct`), `crates/runtime/vfs/src/lib.rs` (`format_cache_device`, `blank_slots`, `note_slot_source`, `slot_removed`), `crates/runtime/vfs/src/host.rs` (`format_keeping`). Tests: `map_copy_direct::tests`, `crates/runtime/vfs/tests/storage.rs` (`the_cache_format_keeps_unchanged_slots_and_empties_the_slots_below`).
Switch: `map-copy.direct`, `map-copy.alias`, `map-copy.keep` (all on by default for a player's boot), listed in [switches.md](switches.md).

Two ways a player's game spends less time on retail's cache-slot copy
([cache-slots.md](cache-slots.md)) while the game sees the results of its
own: the host moves a payload's bytes at disk speed, and N: keeps the
slots whose source has not changed between launches.

## How it works

### The payload, copied by the host

`map-copy.direct` (`crates/extensions/game-core/src/map_copy_direct.rs`,
on by default). The boosted copy above still moves 1 MiB a job: each job
waits for the guest's job worker, which reads and writes its chunk a
piece a worker slice, and 05a's 814 MB took 17.8 s behind the menu's
widget at about 1.5 MB a frame
([notes/2026-12-05-load-cpu-waits.md](notes/2026-12-05-load-cpu-waits.md)).

The payload states of the copy machine, read from the 1.0 XBE:

| State | At | Does |
|---|---|---|
| 10 | `0x21451a` | `moved` (`0x55bcf0`) 0, `offset` (`0x55bcf8`) 0x800 |
| 11 | `0x214545` | the buffer at the type's chunk size (`0x213fe0`, sizes at `0x448ff0`); `asked` (`0x55bcf4`) = min(chunk, `total` - `offset`); a copy job (`0x1a1210`, serial `0x4e28f0` + 1): read `asked` bytes of the source (`0x55bd14`) at `offset` into the buffer, write them to the slot file at `offset`, `moved` the count |
| 12 | `0x2145c4` | `moved` == `asked`, else the copy fails; `checksum` (`0x55c02c`) ^= `0x123110(buffer, moved)`; `offset` += `moved`; at `total` (`0x55bcfc`) state 13 with `checksum` == the header's (`0x55b7c0`), else 11 |

`0x123110` XORs the buffer's whole qwords, starting from
`0x8040201008040201` when their count is odd, and folds the result to 32
bits; bytes after the last whole qword are not read.

With the switch on, before each step of a boosted call, at state 11 with
the buffer at the chunk size and no cancel (`0x55bd20`), the host copies
the chunks but the last itself, through the game's own handles
(`kernel::Kernel::read_at`, `write_at`: the VFS reads and writes
`NtReadFile` and `NtWriteFile` make), and leaves `offset`, `checksum`,
`asked`, `moved`, the buffer (the last chunk it copied) and the job
serial as retail's state 12 leaves them after that chunk. It stops at the
call's time limit (at least one chunk) or, in a light host's step-counted
lobby, at the last chunk. The last chunk is the game's: its job, its
checksum, the compare with the header and the states after the payload.
A read or write that moves less than a chunk stops the host at that chunk
with nothing recorded for it, says so once (a `map_copy` warning naming the payload offset and the file's error, kept for `map_copy_direct::last_stop`), and the game copies the rest. The game meets the same read error at that chunk, and its copy fails with no word of why: the source's own line names the file (for a store level, `level maps: <path>: <raw hash and range>`).

With `map-copy.alias` (on by default) the slot is bound as a VFS view of
the source instead, and the host writes none of the payload: see
[The copy machine binds the view](cache-slots.md#the-copy-machine-binds-the-view).
The copy described here is what a bind that fails falls back to. A slot
that was a view is not kept across launches: its file's header is the
zeroed one, so the sample digest at N:'s next format does not match.

`0x55bf24` is the copy's priority, not the map's type: the request's
argument to `0x213d20`, raised in place when a caller asks again for the
map being copied (`0x213db6`). It indexes two seven-entry tables, so it
runs 0 to 6 (`addr::TYPES`): the chunk size at `0x448ff0` is 256 KiB for 0
and 1 MiB for 1 to 6. The host copies at every one of them. A raise from
0 changes the chunk size, and the host waits for the game's next state 11
to size the buffer again.

**The log.** One `map_copy` line a slot copy, printed at the machine's
next idle call: `slot N: direct` (the host copied all but the last chunk)
or `slot N: in-frame` (the game's jobs copied all of it), the payload's MB,
the milliseconds from its first chunk to the first call that finds the
machine past it (`map_copy_direct::observe`), and the MB on each side.
The idle call can come much later: after the launch's main menu copy it
is the main loop's first call, after the menu's load. At the
machine's first call, after the boot's slot pass, one line a slot:
`slot N: kept, <map> (<MB>) ready at boot, no copy`, or `empty at boot`.

- **Same results.** The slot's bytes, the checksum and its compare, and
  every global the machine leaves are retail's; the source and slot file
  positions are set by the game's own last job. Not reproduced: the job
  worker's queue passes for the chunks the host copied (each job is
  submitted and completed, so the queue ends as it began).
- **Where.** Wherever the machine copies a payload from the loading
  screen or the main loop. Where the call is boosted (the loading screen,
  the menu with `map-copy.menu`, a light host's lobby) the host copies
  within the boosted call's time limit. In a game the main loop's call
  keeps its pace, one step a frame, and the host copies before that step
  for at most `map_copy::GAME_FRAME_LIMIT` (2 ms, at least one chunk) a
  frame (`map_copy::paced_direct`): the next level's copy behind a game
  (05b into slot 5 during 05a) takes a few seconds, where the game's
  jobs alone take about a minute at 1 MiB every two frames.

Tests (`map_copy_direct::tests`, a synthetic machine shaped as states 11
and 12 with their globals at retail's addresses): a 41-chunk payload
copied by the host but its last chunk, with the same slot bytes, checksum
compare, globals and job serial as the game's own steps, in one frame; a
game's paced copy, one step a frame, ending the same in fewer frames; the
log line's time ending at the first call past the payload; a
short host read leaving the rest to the game with the same result; a
host copy at every priority 0 to 6 and none at 7; no copy outside state
11, cancelled, or with the buffer at another size; the checksum.

### N: kept across launches

`map-copy.keep` (on by default for a player's boot; not on a light host
or in a sim, which seed N: from their template). Retail empties N: at every
boot, so every launch copies the main menu into slot 2 behind a loading
screen, and a level played last time is copied again.

- **What is recorded.** As each payload starts (state 11, offset 0x800,
  nothing moved: the slot's header was zeroed on disk at state 8), the
  copy machine's hook records the slot file's source
  (`vfs::Vfs::note_slot_source`): its volume, path, identity and a digest of a
  sample of the source's bytes as the VFS serves them (the map header, the
  first 0x800 bytes, and 16 windows of 4 KiB at fixed fractions of the
  length, the last at the end), in
  `<data>/metadata/slot-sources/<partition>/<slot file>`. The hook runs on
  every call of the machine, whoever makes it, and the host copy records
  a payload that began inside a boosted call before it copies its first
  chunk. A source the VFS cannot name removes the record. A slot file the
  title deletes (`Vfs::close`) loses its record, and
  `vfs: the title deleted <device>\<slot file>, a cache slot copied from <path>`
  names it: the boot's slot pass and the preferences check
  ([what the boot accepts](cache-slots.md#sim-batches-a-warm-z)) delete
  slots, and a deleted slot is copied again. The preferences check
  deletes all six when `z:\preferences.dat` does not load, which needs
  its non-roamable signature to come out the same at each boot: the
  kernel's `XC_MAX_ALL` answer keeps it so
  ([what makes a map cached](cache-slots.md#sim-batches-a-warm-z)).
- **The identity** (`vfs::Backend::identity`): the host file region the
  bytes come from (`host_file`) with that file's length, modification
  time and inode; through a package rewrite (`RewriteBackend`) that, plus
  the overlay's id or the hash of whole new bytes; a file the raw overlay
  edits has none. The recorded identity is prefixed with `SLOT_FORMAT`
  (`vfs`), which is bumped when the copy or the serving of maps changes,
  so every slot kept under an older version is copied again once. The
  identity covers the source, not the slot's bytes: the sample digest does.
- **At the format.** `VfsStorage::mount_cache` formats N: with
  `Vfs::format_cache_device`: each slot file whose record's source has
  the same identity now, and whose sample windows read from the slot file
  and from the source through the VFS both hash to the recorded digest,
  moves aside with its FATX record, the volume is
  formatted, and they move back (`HostBackend::format_keeping`, renames).
  The other records go, and a slot dropped for a changed identity, source
  bytes or slot bytes is named by
  `vfs: N: slot K re-copied: <why>`. The game's boot then reads the kept headers as it
  reads Z:'s ([what the boot accepts](cache-slots.md#sim-batches-a-warm-z)): a valid
  slot 2 means no copy before the menu, a valid slot 4 or 5 no copy of
  that level. A slot whose copy did not finish has a zeroed header, which
  the game does not use. `vfs: N: kept ...` names what stayed.
- **The slots below a kept one.** The boot's slot pass (`0x213970`)
  deletes every slot above the first slot file whose size is not its
  slot's capacity, and a file the format removed comes back at size 0. A
  campaign boot never fills slot 3 (multiplayer), so a kept slot 4 or 5
  would go at the next boot. Each other slot file below the highest kept
  one (`Vfs::blank_slots`) therefore stays too, at its size, with its
  0x800-byte header zeroed: the boot reads it as an empty slot, as it reads
  a file it has just resized, and keeps the slots above it.
  `vfs: <device>: kept cache003.map empty ...` names them.
- **Off.** `-map-copy.keep`, or `-map-copy` (no hook records sources),
  formats N: as retail, and a plain `Vfs::format_device` (Z:'s
  `XFormatUtilityDrive`) drops the device's records.
- **Exactness.** The guest sees what a retail boot sees after a copy it
  made itself with the same bytes; the header's FILETIME is the one the
  copy stamped, which orders eviction between campaign slots only.

### Bound slots across launches

A slot the copy machine binds as a view of its source
([slot views](cache-slots.md#slot-views)) holds no payload in its host
file, so the kept-copy check above cannot judge it. Its binding is
recorded instead and comes back with it. Code: `crates/runtime/vfs/src/lib.rs`
(`persist_view`, `restore_view`, `restorable_views`, `slot_checksum`),
`crates/runtime/vfs/src/state.rs` (`SavedView`).

| Record | Where | Written |
|---|---|---|
| The binding: source volume, path, `v<SLOT_FORMAT> <identity>`, capacity | `<data>/metadata/slot-views/<partition>/<slot file>` | at the bind and at each write to the header overlay (the game's publish) |
| The header overlay (0x800 bytes) | beside it, `<slot file>.header` | the same |
| The payload checksum, by `v<SLOT_FORMAT> <identity> <from> <to>` | `<data>/metadata/slot-checksums/<hash of the key>` | when the first copy of a source completes it (`map_copy_direct::cache_checksum`) |

```
launch n    bind (state 11) -> record; publish header -> record + header
launch n+1  N: format: record holds?  yes: keep the slot file (and empty the slots below)
                                      no:  drop the record; the slot is copied
            0x213970 opens the slot -> bound again, header put back
                                    -> "vfs: slot N: bound (... nothing copied)"
```

- **When a record holds** (`Vfs::view_record`): `map-copy.keep` is on, the
  row's capacity now (`vfs::Config::bindable_slots`, every row's word as
  `campaign_cache::configure` leaves it, empty without `map-copy.alias`)
  is the recorded one, the source's volume is mounted, its identity is the
  recorded one and the header file is whole. Any other record is removed
  and named once: `vfs: slot N: not bound again, it is copied: <why>`.
- **At N:'s format** (`format_cache_device`) a slot whose record holds is
  kept with its slot-sources record, without the sample-digest check of
  its empty host file (`unchanged_slots` skips it), and counts as kept
  for the slots below it (`blank_slots`).
- **The bind comes back as the title opens the slot file**, existing
  (`open_resolved`, `CreateInformation::Opened`): the boot's slot pass on
  N:, and the first open on Z:, which is not formatted. A slot file the
  title creates or overwrites drops its record; so do `unbind_slot_view`
  (the next payload into the slot), its deletion and a plain format. A
  map larger than a raised slot's host file
  ([rows past the host files](cache-slots.md#rows-past-the-host-files))
  comes back only this way.
- **The checksum** is read through `PayloadFiles::stored_checksum`
  (`Kernel::slot_checksum`) when the process has none in memory, so the
  first copy of a source in a new process reads only its last chunk.
- **Snapshots** carry the bindings and their headers (`VfsState::views`,
  kernel snapshot version 5): a load binds exactly the saved views,
  checking each source's identity (a changed one refuses the load,
  `StateError::ViewSource`), drops any other, and rewrites the records to
  match. Carrying them is a smaller change than rebinding from the records,
  which hold the latest binding, not the snapshot's.
- **Off.** Without `map-copy.keep` nothing is recorded or restored and
  N:'s format removes the records; without `map-copy.alias` the rows are
  not bindable and every record is dropped at the format.

Tests: `crates/runtime/vfs/tests/slot_view.rs`
(`a_bound_slot_comes_back_bound_after_a_relaunch`,
`a_changed_source_drops_the_binding_and_the_slot_is_copied_again`,
`the_cache_format_keeps_a_bound_slot_and_it_binds_again`,
`a_slot_checksum_outlives_its_process`,
`a_snapshot_restore_serves_the_bound_payload`), `map_copy_direct::tests`
(`a_stored_checksum_makes_a_new_processes_first_copy_instant`),
`campaign_cache::tests` (the bindable rows).
