# Map copies the host shortens

Status: Built.
Code: `crates/extensions/game-core/src/map_copy_direct.rs` (`advance`, `note_start`), `crates/runtime/vfs/src/lib.rs` (`format_cache_device`, `note_slot_source`), `crates/runtime/vfs/src/host.rs` (`format_keeping`). Tests: `map_copy_direct::tests`.
Switch: `map-copy.direct`, `map-copy.keep` (both on by default for a player's boot), listed in [switches.md](switches.md).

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
with nothing recorded for it, says so once, and the game copies the rest.

- **Same results.** The slot's bytes, the checksum and its compare, and
  every global the machine leaves are retail's; the source and slot file
  positions are set by the game's own last job. Not reproduced: the job
  worker's queue passes for the chunks the host copied (each job is
  submitted and completed, so the queue ends as it began).
- **Where.** Only where the call is boosted: the loading screen, the menu
  (`map-copy.menu`) and a light host's lobby. In a game the main loop's
  call keeps its pace.

Tests (`map_copy_direct::tests`, a synthetic machine shaped as states 11
and 12 with their globals at retail's addresses): a 41-chunk payload
copied by the host but its last chunk, with the same slot bytes, checksum
compare, globals and job serial as the game's own steps, in one frame; a
short host read leaving the rest to the game with the same result; no
copy outside state 11, cancelled, or with the buffer at another size;
the checksum.

### N: kept across launches

`map-copy.keep` (on by default for a player's boot; not on a light host
or in a sim, which seed N: from their template). Retail empties N: at every
boot, so every launch copies the main menu into slot 2 behind a loading
screen, and a level played last time is copied again.

- **What is recorded.** As each payload starts (state 11, offset 0x800,
  nothing moved: the slot's header was zeroed on disk at state 8), the
  copy machine's hook records the slot file's source
  (`vfs::Vfs::note_slot_source`): its volume, path and identity, in
  `<data>/metadata/slot-sources/<partition>/<slot file>`. The hook runs on
  every call of the machine, whoever makes it. A source the VFS cannot
  name removes the record.
- **The identity** (`vfs::Backend::identity`): the host file region the
  bytes come from (`host_file`) with that file's length, modification
  time and inode; through a package rewrite (`RewriteBackend`) that, plus
  the overlay's id or the hash of whole new bytes; a file the raw overlay
  edits has none.
- **At the format.** `VfsStorage::mount_cache` formats N: with
  `Vfs::format_cache_device`: each slot file whose record's source has
  the same identity now moves aside with its FATX record, the volume is
  formatted, and they move back (`HostBackend::format_keeping`, renames).
  The other records go. The game's boot then reads the kept headers as it
  reads Z:'s ([what the boot accepts](cache-slots.md#sim-batches-a-warm-z)): a valid
  slot 2 means no copy before the menu, a valid slot 4 or 5 no copy of
  that level. A slot whose copy did not finish has a zeroed header, which
  the game does not use. `vfs: N: kept ...` names what stayed.
- **Off.** `-map-copy.keep`, or `-map-copy` (no hook records sources),
  formats N: as retail, and a plain `Vfs::format_device` (Z:'s
  `XFormatUtilityDrive`) drops the device's records.
- **Exactness.** The guest sees what a retail boot sees after a copy it
  made itself with the same bytes; the header's FILETIME is the one the
  copy stamped, which orders eviction between campaign slots only.
