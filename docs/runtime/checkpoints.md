# Checkpoint acceptance

Status: Built. An ignored acceptance test; it needs the retail XBE.
Code: `crates/platform/xapi/tests/checkpoints.rs`.
Switch: none.

`crates/platform/xapi/tests/checkpoints.rs` is an ignored retail acceptance harness. It
reads `$H2_XBE`, lifts the storage owners, compiles generated C for the host,
and registers it with the real Runtime and kernel. Its game-state bytes and
scenario are synthetic. Generated code, headers and game bytes stay in scratch;
the test never writes the disc.

Run from the repository with clang available:

```sh
CARGO_TARGET_DIR="$TMPDIR/checkpoints-target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=2 H2_XBE=/absolute/path/default.xbe cargo test -p xapi --test checkpoints -- --ignored --nocapture
```

The harness checks these separate contracts:

- `0x123e20` alternates the two N: snapshots and invokes the real writer at
  `0x2151f0`. One commit uses staging; the other exercises allocation fallback.
  Both retain exact `0x3fe000` completion counts and byte-exact state. Files are
  independently reserved to `0x40b000`, which is not the snapshot size.
- `0x123f60` reverts to each slot after state mutation. The generated read job
  and `0x2152e0` count checks run. State comes from generated XPhysicalAlloc;
  generated XPhysicalProtect enforces read-only backing during snapshots and
  after restore. Attempts to modify protected state fail.
- A fresh Runtime, kernel, handle table and host VFS reopen the same private
  directory under `$TMPDIR`. Full restore at `0x124380` checks the header and
  dispatches the expected synthetic scenario/BSP before reading state. N: files
  are opened without retaining the old writer handles: the full restore helper
  opens with read sharing and cannot share those writable handles. Its input is
  a base path; it appends `.bin`.
- Generated XCreateSaveGame writes the UTF-16LE BOM, Unicode name and NoCopy
  metadata under U:. The hash is checked against independent 128-bit arithmetic.
  Generated find/next/close exercise the 836-byte find-data layout, terminated
  directory/name arrays, enumeration-end error 18 and kernel handle cleanup.
  The directory, metadata bytes and creation time survive Runtime replacement
  without recreating the save.
- A separate U: payload and signature fixture survives the same restart and
  passes through full restore. Generated XCalculateSignatureBegin/Update/End
  use kernel SHA-1 with a synthetic, explicitly seeded signature-key export.
  Split and single updates match; changing state changes the signature; identical
  bytes and key produce identical signatures in the fresh Runtime.
- A small volume fails after a partial write. Exact counts invalidate that slot
  while the older slot remains recoverable. Short reads, a truncated header,
  and incorrect build, allocation identity, backing address or compatibility
  fields fail. Header fixtures close their writable handle before restore;
  a valid control uses the same file and sharing setup. Observers record the
  generated ReadFile result and the bytes seen by both real header validators.
  Each malformed-header case also disables its validator temporarily and
  verifies that restore then succeeds, breaking the rejection assertion.
  Identity failures leave all lifecycle callbacks and state untouched;
  compatibility failures may load scenario/BSP metadata but never enter the
  state callbacks or read the bulk state. A truncated header must show a
  successful short ReadFile and reach neither validator.

The fixture supplies the worker allocator/queue synchronously, then repeatedly
runs the **generated** I/O job until completion. Engine allocators and the
synthetic scenario/options/BSP lifecycle are explicit test seams. It does not
replace checkpoint policy, copies, count checks, header checks, XAPI metadata,
file wrappers or signatures. Native save overrides remain disabled.

The fixture validates storage boundaries. The
`game_save -> 0x226050` safety/delay policy, concurrent worker scheduling,
asset-backed scenario loading, save-and-quit UI/profile selection and game-level
signature rejection still need runner acceptance.

N: holds disposable snapshots. The U: fixture tests persistence separately.
The fixture uses a synthetic key.

Boot must supply a stable per-title and console signing-key policy before
generated signing runs. Runtime's unconfigured key DATA exports remain
placeholders.

## Extension records on a full restore

The in-process checkpoint slots in `sim_world::ext::State` belong to the
world that wrote them. A full restore from a file replaces that world.
The file has no extension records, so `sim_bridge::sim_ext` discards both
slot copies and the live records on a complete arena read.

At `GAME_STATE_FINISH_CALLBACKS` (`0x199540`), return address `0x12445f`
identifies the full restore path. AL still holds the read result from
`0x124640`. The callbacks can change it before `0x124380` returns.
Header rejections, short reads and ordinary reverts skip this reset.

### Paired campaign checkpoints

The campaign hooks in
`crates/extensions/game-core/src/campaigns/checkpoint.rs` can capture and
restore an additional record payload. The native file stays byte-for-byte
unchanged. Without a request the hooks neither copy nor hash the arena.

1. A campaign controller calls
   `state.selection.checkpoints.capture_next()` before an eligible save.
   This leaves save timing and safety checks to the game. The `sim-ext`
   observer at `GAME_STATE_SAVE` copies the live records to the next slot.
   After the game selects that slot, the campaign hook runs at
   `GAME_STATE_WRITE_SLOT` (`0x2151f0`, return address `0x123e81`), after
   `larger-pools` has packed its pools into the block and before staging or
   disk I/O. It checks AX against the slot index and compares
   the slot's `hs` record with the live VM. It copies the writer's exact
   `0x3fe000` bytes from the source and length at `0x5020dc` and `0x5020e0`.
2. The ticket returns `Captured { slot, arena, records }`. The controller
   owns persistence of the pair. Capture confirms the image at the writer,
   independent of the eventual disk result. The slot number alone cannot
   identify an image because the game reuses both slots.
3. With a compatible map build, sandbox, difficulty and player roster, the
   controller calls `supply_full_restore(&arena, &records)` before starting
   the native load. This validates both inputs and decodes the saved VM.
   The controller supplies the same arena to the native load. The request
   itself neither opens a file nor starts a level.
4. After the complete read and the `sim-ext` reset, the campaign hook checks
   the loaded arena against the supplied hash. On a match it rebuilds the
   VM from the loaded map's tables and publishes the saved records only if
   the VM import succeeds. Both old slot copies stay empty.

A failed read, a different arena or a failed VM import completes the ticket
with an error. In the latter two cases the native read has already happened.
The controller must treat that launch as failed.

Keep the ticket until `ticket.result()` returns `Some(Ok(_))` or
`Some(Err(_))`. Dropping it cancels an unclaimed request. A pending
request excludes another request and blocks machine snapshots. A full
restore interrupts an outstanding capture.

The record payload is `H2SX`, one version byte (`1`), a 32-byte digest and
the canonical `SEXT` bytes. The digest is
`SHA256(header || SHA256(arena) || SEXT)`, including the version in the
header. The inner container retains its CRC, type versions and size limits.
These checks detect corrupt or mismatched pairs without authenticating
the source or establishing content compatibility.

A pair carries the game-state block and the extension records. The pools past
the original's sizes are packed in the block before the pair hashes it
([Pools outside the block](#pools-outside-the-block)).

## Pools outside the block

The pools past the original's sizes live outside the block. The
`larger-pools` feature packs them into the block's unused bytes before a slot
is written and reads them back at `GAME_STATE_FINISH_CALLBACKS`, for a revert,
a full restore and the load of a saved image. A restore of a block that holds
none, or another build's, fails and the log says why
([pool-sizes.md](../engine/pool-sizes/pool-sizes.md#outside-the-block)).

## SaveMeta.xbx initial allocation

Generated XCreateSaveGame at `0x330f74` passes a one-byte initial allocation for
SaveMeta.xbx, aliasing that LARGE_INTEGER with its output IO_STATUS_BLOCK.
NtCreateFile reads the input allocation before publishing the IOSB and
passes it through VFS's allocated-open methods. Negative sizes are rejected.

HostBackend reserves cluster-rounded **logical FATX capacity** without extending
EOF. Writes consume the reservation. EOF changes and the owner's last handle
close trim unused capacity.

Each reservation belongs to its creating file object and its duplicate handles.
Closing an independent handle leaves the reservation intact. Overwriting
transfers ownership to the new file object.

Ordinary cleanup flushes data and timestamps independently. Unwritten
reservations last for the session, while file bytes and metadata persist.
Capacity checks precede create/overwrite so disk-full failures
do not truncate an older file.

Ordinary opens of existing files and directories ignore the allocation hint.
Backends without reservation support (the `Backend` default) ignore the hint
and create or overwrite an empty file. The hint never changes EOF.

The NT initial-allocation contract is documented in
[Microsoft's NtCreateFile reference](https://learn.microsoft.com/windows/win32/api/winternl/nf-winternl-ntcreatefile).
The harness establishes the observed Xbox caller, not every NT filesystem's
physical preallocation policy.
