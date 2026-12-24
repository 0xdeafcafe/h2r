# Marker transforms (`b8d30`'s lookup)

Status: Built. `b8d30` runs whole in Rust: the parent resolver `b8ca0` with
its attached test `10cf50`, the group scan `1d8f00` and the transform fill
`1d8f50` as one Rust call, the count test, the root-marker fill and the
epilogue. The other two guest entries into the family are Rust too: the
scan `1d8f00` (`marker::group`, `SIM_MARKER_GROUP`, called by the guest
function `168644`) and the wrapper `1d90b0` (`marker::fill`,
`SIM_MARKER_FILL`, called by `1662c1`, which passes a remap table). No
guest body of the family runs, so `b8d30`, `b8ca0`, `1d8f00`, `1d8f50` and
`1d90b0` are left out of the lift. Code:
`crates/engine/sim-anim/src/markers.rs` (`find_group`, `select`,
`basis`, `model_markers`), `crates/engine/engine/src/sim_anim/markers.rs`
(`run`, `fill`, `fill_call`, `scan`). Tests: `crates/engine/sim-anim/src/markers_tests.rs`,
`crates/engine/engine/src/sim_anim/markers/tests.rs`,
`crates/engine/engine/tests/marker_differential.rs`.
Native only, no switch. The marker port is the label
`sim.port.marker_transforms`; it installs where no subsystem body owns
its point.

The transform and world-position paths share `marker_source`. It reads
the model handle through the live `Obje` view. The transform path reads
the object's node offsets before following that handle to `Hlmt`.

If the owner or its model is absent, both paths use the original
object's root. A fault reading the render model propagates to the caller.

Phase 1c of the [simulation rewrite](../sim-rewrite.md). `b8d30` finds a
model's marker groups by string ID and turns a group's instances into
marker records for the caller: where a weapon attaches, where a grenade
leaves, where a seat sits. The register-level port
(`engine::sim_native::marker`) takes the entry, walks the parent chain
(`owner`: an inheriting definition hands the lookup to the parent, an
attached object to the object at `+0x154`) and reads the model; where
retail calls `1d8f50`, the adapter `engine::sim_anim::markers` gathers the
inputs, the kernel builds every record in Rust, and the scatter writes
what `1d8f50` writes. The port then runs `b8ded` onward itself and returns
to its caller: a non-zero count returns through the epilogue `b8ecc`; a
zero count, like a lookup with no model, writes the object's root frame
(`root`, `b8df8`). Nothing transfers into the entry's own text.

## How it works

1. **Gather** (`plan`). From the port's registers at the call: the
   render model's tag handle in `ecx` (the definition's model tag `+0x38`
   names the tag whose `+4` is this handle), the name in `edi`, the
   object's node array in `esi`, the node matrices in `ebp`, the output
   in `ebx`, the mirror flag at `[esp + 0xc]` and the capacity as the
   signed word at `[esp + 0x20]`. The render model's tag data holds the
   group count at `+0x58` and the group array at `+0x5c`, twelve bytes a
   group: name, instance count, instance pointer. The name-filter window
   is the 256 bytes around the node array (`base - 128`, because the
   filter indexes the array with a signed byte); the matrices are
   gathered to the largest node the selection names.
2. **Kernel** (`sim_anim::markers`). `find_group` is the scan `1d8f00`:
   the first group whose name matches, with its guards (a `-1` handle or
   name, a zero name, no groups). `select` walks the instances in
   `1d8f50`'s order: an instance naming node `i8` passes the filter when
   the window's byte `128 + i8` equals its name byte, an instance naming
   no node (`0xff`) always passes, and a full output (the count reaches
   the capacity) stops the walk rather than skipping on. Then
   `model_markers` builds each record: the local transform (the basis
   leaf below, the scale 1.0, the instance's translation), the world
   transform (`skeleton::compose`, the same `142a60` the skeleton walk
   uses, of the node's matrix and the local one), and the instance's
   trailing float.
3. **Scatter** (`scatter`). The `0x70`-byte records - node `u16` at
   `+0`, local matrix `+4`, world matrix `+0x38`, the trailing float at
   `+0x6c` - and the count in `eax`. The stack stays at the port's own
   frame: the six arguments the guest pushes and `1d8f50`'s frame are
   dead bytes below `esp`, written by neither side of the comparison.

A mirrored object (the object's flags bit 10) negates the left column of
the world transform as `0 - x` through [`Fp`](../../../crates/engine/sim-core/src/det.rs),
not a sign flip: a zero column stays zero the way the guest's `subss`
keeps it.

### The basis leaf

`141e10` turns the instance's quaternion into the local transform's nine
basis floats, scalar `mulss`/`addss`/`subss` in the guest's dataflow:
the squared norm `((q0² + q1²) + q2²) + q3²`; at or below `[0x45dbdc]`
the scale factor is zero (and the basis comes out the identity), else
`[0x45dc0c] / norm` (2 divided by the norm, the kernel's one `divss`,
range-proved in `sim_core::det`); every product multiplies a component
into an already-scaled factor, and the columns are

| Column | Values |
|---|---|
| forward | `1-(q1²+q2²)s`, `(q0q1+q2q3)s`, `(q0q2-q1q3)s` |
| left | `(q0q1-q2q3)s`, `1-(q0²+q2²)s`, `(q1q2+q0q3)s` |
| up | `(q0q2+q1q3)s`, `(q1q2-q0q3)s`, `1-(q0²+q1²)s` |

with each `s`-product and each sum one rounded binary32 operation.

## Interfaces

- Entered only from the marker port's model path, by the port and the
  subsystem entry in `sim_native`'s `install_anim`; nothing else calls
  it. Rust callers (`g.call` in the manager's event consumer, the
  `GuestCall`s of the biped, unit, machine, damage and projectile bodies)
  reach the port through the entry's hook. No path returns into the left-out
  text (the crash `Pruned { caller: b8d30, target: b8ded }` was the old
  handoff to `b8ded`).
- Rust callers that want one marker's world position, not a register-level
  call, use `sim_native::marker::world_position` (the same parent
  resolution, kernel and root frame as `b8d30` with capacity 1 and `cl`
  clear; the record is returned, not written). The script eye test
  `0xcc2b0` is one (`hs_runtime/host/eye.rs`, tested against the lifted
  guest in `tests/eye_differential.rs`).
- The AI's marker lookups (`sim_ai::x::obj::internal_object_get_markers_by_string_id`, `fb8d30_into`,
  `fb8d30_list`, `x::path_build::fb8d30_records`) make no guest call and
  have no seam around them. The row's host
  (`ai_update::row::RowHost::marker_lookup`) runs the port itself,
  `sim_native::marker::lookup` (the registers and the three stack words of
  a `cl`-clear call, then `transforms`), over
  `ai_update::marker_lookup::View`: the AI's own object table as guest
  memory (`sim_objects::PoolMem`: the header words, the slot headers and the
  live bodies as the table holds them now), the guest for everything else
  (the tags, the model's groups, the image's constants), and two buffers
  for the call's frame and its records. The records, the root frame, the
  count and every decline are the port's, since it is the same function;
  the objects need no scatter before and no import after, since the call
  reads the table and writes nothing of it. A read half in a body or a
  buffer, a write past the records' buffer, an object the table does not
  hold or a faulting guest read gives no answer, and the caller makes the
  guest call, which answers it as before. A host without the method (the
  differential tests' lifted callee) always makes the guest call. The
  lookup runs under MXCSR `0x1f80` and writes none back; the sticky flags
  it would raise are read by nothing.
- A parent chain deeper than 4096 panics `anim marker: parent chain
  deeper than 4096`; retail loops forever on a cycle.
- Writes nothing outside the marker records and `eax`; the dead stack
  below the port's frame stays unwritten.
- `engine::sim_anim::markers::stats()` counts fills and records.
- `b8d30` passes no remap table, so its selection's node is the
  instance's byte. The wrapper `1d90b0` (`esi` the model handle, `edi` the
  name; stack words 0 the node array, 2 the remap table, 4 the matrices,
  5 the mirror byte, 6 the output, 7 the capacity, `ret 0x20`; words 1 and
  3 are never read) passes a table of one dword per node byte: a record's
  node is the entry's low word, and the matrices are read at that
  node. A zero node array means no name filter. The scan alone
  (`1d8f00`: `ecx` the handle, `edi` the name, `eax` the index or `-1`)
  loops to the model's group count, with no bound.

## Rules and limits

The fill declines, writing nothing, and the port panics
`anim marker: <reason>`, when:

- a remap table sends an instance to a node of `0x8000` or more, which the
  guest reads as a negative word (`Node`);
- an operation raises an SSE exception the guest's MXCSR leaves
  unmasked (`Unmasked`, the guest's `#XM`). Any other MXCSR runs: the
  kernel computes under it (`sim_core::det::Fp::guest`, the host result
  on the fast path, the `simd` crate's SSE model otherwise, PE not yet
  sticky included) and writes back the flags it raises;
- a guest read faults - an unmapped instance pointer or node window
  (`Fault`; the window is read eagerly, so a read the guest would not
  make can only decline, never change a result);
- the model has more groups than the port's scan bound (256) and none
  matched (`Scan`);
- the group has more instances than the kernel gathers, 4096 (`Count`);
- the output overlaps a range the call reads, as virtual addresses
  (`Alias`; the guest interleaves its writes with those reads).

Under those checks every operation is one correctly rounded binary32
add, subtract, multiply or divide, so host results equal the guest's on
arm64 and x86-64 and MXCSR does not change.

## Evidence

- `markers_tests.rs` (sim-anim): the scan, the selection's filter and
  capacity cut, the basis against the formula written out in plain
  `f32`, the identity branch, the fill against the leaves called
  instance by instance, the mirror negation, the record layout.
- `markers/tests.rs` (engine, no image): the port against the kernel
  called by hand on the same synthetic world - records, count, the return
  to the caller and the callee-saved registers - the root frame of a
  lookup with no marker, and every decline panicking by name. The
  `owner` tests in `sim_native/marker.rs` cover the parent and attached
  resolution and the cycle panic.
- `marker_differential.rs` (`H2_XBE`, its own test binary): the port,
  with the kernel inside, against the lifted `b8d30` with nothing
  stubbed; `b8ca0`, `10cf50`, `1d8f00`, `1d8f50`, `141e10` and `142a60`
  all run on the IR interpreter as the oracle. The wrapper and the scan
  have their own cases in the same file
  (`marker_wrapper_matches_the_guest`, `marker_group_scan_matches_the_guest`),
  compared on `eax` (in full), the callee-saved registers, `esp`, the next
  pc, MXCSR, the x87 words and memory outside the dead stack. Final guest state outside
  the dead stack, `ax`, the callee-saved registers, `esp`, the next pc,
  MXCSR and the x87 words, on host lanes and the scalar loop, over
  synthetic groups, instances, matrices, mirrors, capacities, names,
  `cl` set and clear, and attached objects.

## Not verified

- Run parity: the sim-budget match against the lifted build, identical `state_hashes_v1` and an empty `h2 sim diff`; the
  cross-architecture arm; the decline rate on real models, and the time
  saved per tick on Waterworks.

## Related

- [sim-rewrite.md](../sim-rewrite.md), section 5, phase 1c.
- [skeleton-walk.md](skeleton-walk.md): the `compose` leaf's contract.
- [anim-sampling.md](../sim-anim/anim-sampling.md): the node records the matrices
  are built from.
