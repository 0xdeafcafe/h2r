# Guest layout, switch table and point shapes

Change 5 of the [November 2026 architecture review](../../reviews/2026-11-20-architecture.md)
(sections 2.6 and 3.4): one place for every guest offset and global
address, one bounded table of `impl.*` switches, and hook points that fail
by name when their address is wrong.

## `crates/hooking/guest-layout`

A crate with few dependencies (`paste`; `runtime` only behind its
`runtime-glue` feature), so bots, telemetry, the agent API, the engine and
the native renderer can all read guest structures without pulling each
other in.

A structure is declared once with `layout!`:

```rust
guest_layout::layout! {
    /// A unit's body (bipeds and vehicles), past the shared object fields.
    pub struct Unit: 0x2c8 {
        /// The unit's player datum, or none (confirmed).
        PLAYER player @ 0x13c: Datum,
        WEAPON_INDEX weapon_index @ 0x212: i8,
        WEAPONS weapons @ 0x218: [Datum; 4],
    }
}
```

It generates the view (`Unit { addr }`, `Unit::at`), a typed offset per
field (`Unit::PLAYER: Off<Datum>`, `Unit::PLAYER.offset` for code that
still adds by hand), a getter per field generic over any `Mem`
(`unit.player(m)?`), `get`/`set` with an `Off`, and `FIELDS`, which the
crate's tests check for overlaps and bounds.

The menu pointer and the scene reader share the guest widget header and
canvas coordinates in `crates/hooking/guest-layout/src/ui.rs`.

`layout!` is for runtime structures: objects, players, globals. A tag
definition is not a view: the simulation reads tags through the typed
store, whose structs are generated from the definition files
([tag-store.md](../../engine/sim-tags/tag-store.md)).

- **Memory.** `Mem` and `MemMut` are two byte methods, implemented for
  `dyn GuestMemory`, `FakeGuest` and `FlatMemory`; `MemFault` is
  `Fault`. Through a concrete memory a
  field read is a bounds check and a load; through `dyn` it is one
  virtual call, as before. `FlatRam` is a flat region for tests and for
  copied-out state. A record crossing the boundary moves in spans where
  the memory allows it (below).
- **Layouts today.** `object` (header and its flag bits, shared body and
  its physics flag bits, the definition's bounds, `ObjectType`), `unit`
  (unit, biped, weapon, device), `player`, `game` (game globals, options,
  variant, game time, player globals, engine statistics), `datum_array`
  (a datum array's header), `tag` (the tag index and its entries),
  `damage` (the damage report `d9640` applies), and `sound` (looping
  sounds, tracks, instances and channel-to-stream links for
  [`audio.loops`](../../extensions/agent/agent-api.md)).
- **Typed records.** `record!` has a second form that owns its state
  instead of viewing guest memory: `struct Name: SIZE, storage = bytes`
  (or `fields`), optionally `, salt_bytes = n`, with `name @ offset: Type`
  lines. It generates getters and setters that read the same in both
  storages, `FIELDS`, `UNTYPED` and `sim_world::Record`, and implements
  `RecordImage` (`src/record.rs`). The declaring crate depends on
  `sim-world`. See [sim-world.md](../../engine/sim-world/sim-world.md), "Typed records".
- **Globals.** `global` is the one table of global addresses; `points`
  re-exports it unchanged. New globals go here.
- **The guest boundary and the points.** `memory` (`GuestMemory`,
  `FlatMemory`, `MemFault`), `testing` (`FakeGuest`), `handle`, `datum`,
  `tags`, `view` (`record!`) and `points` (the one table of named guest
  functions and globals, `points!`) are this crate's. `engine` re-exports
  each module and macro, so `engine::points`, `engine::GuestMemory` and
  `engine::record!` name the same items. With `runtime-glue`,
  `GuestMemory` has `take_write_watch` and the runtime's `Guest` and
  `WritebackView` implement it (`src/memory.rs`).
- **Entries and adapters.** `entry` (async entries: Rust bodies that
  await guest calls), `abi` (the overridable functions'
  calling-convention adapters, `OVERRIDES`), `locale` (the localized
  string table those adapters read), `point_shapes` (what each point
  expects at its address) and, with `runtime-glue`, `runtime_glue` (the
  adapters' registration with the runtime) are this crate's too. `hooks`
  drives and installs them; `engine` re-exports them under the same
  names ([crate-structure.md](../../dev/crate-structure.md), S2).
- **Readers.** `view`'s player and object records take their
  offsets from the layouts; `live_telemetry::layout` keeps its names but
  every object, unit, biped, game and global value comes from here;
  `agent::sim::state` reads and writes through `Unit` and `Weapon`.
- **What sits on top.** `sim-objects` walks the objects pool over these
  views (live-slot scan, handles, child links, the definition table), and
  `sim-state` builds `ObjectView` and `UnitView` on it
  ([sim-rewrite-objects.md](../../engine/sim-objects/sim-rewrite-objects.md) section 8); both add
  typed ids and kinds, not new offsets.
- **Raw offsets.** `tests/raw_offsets.rs` counts `+ 0x..` and
  `wrapping_add(0x..)` in each reader crate's sources against a budget
  that may only fall.

### Span accesses

Code that copies records across the arena boundary (the stores' imports
and scatters: objects, lights, effects, players, the AI) would make one
access per field, each a virtual call and a page-table lookup. It reads
and writes whole spans instead, and the span gives exactly what the field
accesses would: the same bytes in the guest, the same fault at the same
address, the same values read.

| Piece | Where | What it does |
|---|---|---|
| `Mem::read_plain`, `MemMut::write_plain` | `src/mem.rs` | one access over a span the memory promises is plain: every byte readable (or writable), so it cannot fault, and read or stored as it is (no zeros for an unmapped page, no store dropped). `false`, nothing changed, when the memory cannot promise that. The default promises nothing |
| `GuestMemory::read_plain`, `write_plain` | `src/memory.rs` | the same on the engine trait; `dyn GuestMemory`'s `Mem` forwards to it |
| `Guest::read_plain`, `write_plain` | `runtime/src/guest.rs` | the fast page table's one-lookup case: the span inside one page, allowed, no device. A store takes the fast path's barrier (trial save, write watch, HLE write log). `RuntimeMemory` and `sim_object_writers::GuestMem` forward to it |
| `FlatRam`, `FlatMemory`, `FakeGuest` | `src/mem.rs`, `src/memory.rs`, `src/testing.rs` | plain whenever the access succeeds: no partial mapping, no side effect |
| `Span<M, N>` | `src/field.rs` | `N` bytes from a base read once; each field then decodes from the copy, or, when the read was refused, is read from the memory as `Off::read` would, in the order asked |
| `Mem::read_fields`, `MemMut::write_fields` | `src/mem.rs` | fields given as `(offset, len)`: read as one plain span, else one by one; written in order, adjacent fields as one plain store per run, else one by one. A gap between fields is never written |
| `datum_array::each_slot` | `src/datum_array.rs` | a datum array's slots: the bitmap once and each element once when plain, else each slot's word, salt and (when live) element, in that order |
| `testing::Logged` | `src/testing.rs` | a memory that logs each access and allows or refuses plain spans: the tests compare both paths over copies of one memory (`src/span_tests.rs`, and each store's tests) |

Why a refused span falls back rather than reading anyway: the runtime's
guest gives zeros for an unmapped read inside a Rust handler and drops an
unmapped store (`runtime/src/ffi/unmapped.rs`), so a span over a partly unmapped
range would read zeros where a field read gets bytes, or drop a whole
store where a field store lands. A plain span is exactly the case where
one access and the split accesses agree. Storing a run of adjacent fields
at once leaves the same bytes; the write watch and the HLE write log see
one range in place of several adjacent ones.

Rust accesses are not charged to the guest clock: the lifted code's
accessors charge (`runtime/src/ffi.rs`, `ExecCtx::spend_access`), `Guest::read_bytes`
and `write_bytes` do not, and under the block clock a Rust handler is a
fixed charge (`runtime::preempt::HLE_COST`). A span changes no charge.

## The switch table

`crates/hooking/hooks/src/switches/table.rs` lists every `impl.*` switch: its
default (on, off, following `impl.render.native`, or a group), its owning
area, the day it appeared and when it is deleted. `Switches::parse`
refuses an `impl.*` name that is not a row, a parent of one, or an engine
leaf key (`impl.engine.<group>.<function>`). A test scans every crate's
non-test sources so each `impl.*` read is listed and each literal default
matches its row. `BUDGET` bounds the count.

## Point shapes

`guest_layout::point_shapes` (`engine::point_shapes`) describes each hook
point with x86 instruction forms. By default a function point must follow
a return or padding. A `Site` has no default check.

`DECLARED` overrides the default for individual points. Call sites use
`call rel32` or `call r/m32`. A fallthrough entry can require a frame
prologue or opt out of the check. `COLLISION_SPHERE_RECORDS` shares the
query frame and requires the alignment instruction `mov edi, edi`.

At install (`hooks::verify`), each chain's point is checked against the
loaded image. A point that is not what it says turns its features off
with its name, address and the bytes found, as a missing original does.
Runtimes with no XBE header at `0x10000` (synthetic tests) are not
checked. `crates/engine/engine/tests/point_shapes.rs` checks the whole table
against the user's XBE:

```text
H2_XBE=/abs/path/default.xbe cargo xtask test -p engine -E 'test(point_shapes::)'
```
