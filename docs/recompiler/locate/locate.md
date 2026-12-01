# Where every memory operand can point

Status: Partly built. P0 (the location model and its outputs) and P1 (the per-function value-set analysis with call summaries) are built; P2 to P8 are design, with their plug-in points named below.
Code: `crates/recompiler/locate/src/` (`analyse` in `summary.rs`, the walk in `walk.rs`, the domain in `domain.rs`, the report in `report.rs`). Tests: `crates/recompiler/locate/src/tests.rs`, `crates/recompiler/locate/tests/residue.rs` (disc), `crates/apps/boot/tests/guest_call_live_in.rs` (disc).
Switch: none.

`locate` proves, for every load, store, indirect call, jump, switch and return of the lifted image, the set of locations it can touch, or says why it cannot. It runs over the lifted IR (`ir::IrFunction`), callees first, and assumes no calling convention: the image is link-time optimised, so a register keeps its value across a call only when the callee's summary proves it does. A site the analysis cannot bound is residue, and every residue site carries one [`Reason`](#reasons). The emit census (`emit::sim`), `h2 graph build` and the guest-callee live-in table all read it.

## How it works

The driver (`summary::analyse`) orders the functions into strongly connected components of the call graph, callees first, and walks each function once (`walk::analyse_function`). A recursive component starts with its members as "never returns" and is walked until its summaries settle, at most 8 rounds; from the second round each summary is widened with the last, and a component that still does not settle is walked again with every call inside it unknown. A first pass finds the calls through constant tables; a second pass adds their targets as call-graph edges, so those callees are summarised before their callers.

### The domain

A value (`domain::Val`) is a set of at most 4 pairs (base, strided interval), or `top` with a reason. Each value also carries the entry resources it was computed from (its dependencies: the 8 registers, the 7 flags and the stack arguments).

| Base | Meaning |
|---|---|
| `abs` | an absolute address or a plain integer |
| `near` | a global base plus an index the walk could not bound |
| `frame` | ESP at entry plus the interval |
| `fs` | an offset in the fs segment |
| root | a value the function does not compute: a global's contents, a stack argument, an entry register, a register a call returned, an allocator result (P2), a thread-local word |
| field, deep | one load, or more, through a root |

An interval is `[lo..hi]/stride` over 64-bit integers with `inf` ends, so wrap-around is visible. A loop head is widened after 3 visits and given up after 16.

### The walk

The walk is a forward abstract interpretation per function, joined at block starts. It tracks the 8 registers, the flags (what each was last compared against), the frame slots below entry ESP and the slots that held a function's own pushes since its last call.

- A store to a single frame slot replaces it; a store to a range of slots joins into each (a weak update). A store through an unknown pointer leaves the frame alone unless the frame's address has escaped.
- A branch on a compared register or slot narrows it on each edge: an index checked against a bound stays inside its array.
- `rep movs` and `rep stos` touch the range their count allows.
- x87 and SSE results are never pointers; a load of more than 4 bytes gives an integer or `top(float_or_vector)`.
- An fs access is thread-local, and a word loaded from fs is a thread-local root.
- A load from a read-only section at a known address gives the constant there; a bounded index into a read-only table gives each entry, which is how calls and jumps through constant tables resolve.

### Calls

A call applies the callee's summary (`summary::Summary`): which registers every return preserves, each register's exit value in terms of the callee's entry state, ESP's change, what it reads and writes of the caller's frame, and which entry resources it uses, writes through or stores.

| Callee | Effect on the caller |
|---|---|
| summarised | a preserved register keeps its value; any other register gets the exit value translated into the caller's terms (an entry register becomes the caller's register, an argument the caller's slot), or a register-return root for that call and register; ESP moves by the summary's `esp_delta` |
| kernel import | EAX, ECX, EDX and the flags change; EBX, ESI, EDI and EBP do not (the kernel's own convention); ESP moves by 4 plus the export's cleanup |
| unresolved | every register and flag becomes `top`, ESP becomes unknown, and the slots pushed since the last call (or the whole frame, once exposed) are clobbered |

A register the callee computed and the caller then reads is a register return (`walk::Relation`); a register whose exit value is unknown only because of an unresolved callee or a lost frame is not counted. The report gives how many reads rely on a register other than EAX.

### Live in

A summary's `uses` is the set of entry resources the function reads before writing them on some path, callees included: in an address, a condition, a stored value, a callee's use or a changed exit value. Saving a register and restoring it is not a use. Resources that reach only an unresolved callee, or a restore from a frame the walk lost, are `unknown_uses` (the "maybe" column). XMM and x87 state come from `effect::signatures`, the register liveness the sim tier also uses.

## Interfaces

- `locate::analyse(functions, image, kernel)` returns an `Analysis`: per function its sites (`walk::Site`), register-return relations and summary.
- `locate::report`: `verdict` (resolved with a class, or residue with a reason), `tally` and `markdown` for the residue report, `live_in` and `live_in_markdown` for callees.
- `locate::{Closure, edges}` and `locate::effect` (`Signature`, `liveness`) are the closure and register liveness `emit::sim` re-exports.
- `h2 graph build` writes a `locations` row per site and a `live_in` row per declared guest callee ([graph.md](../../apps/cli/graph.md#what-is-recorded)).

### Live in of guest callees

`crates/apps/boot/tests/guest_call_live_in.rs` lists, for every guest function the boot plans' Rust calls (`PlanFacts::feature_calls`: `Builder::calls_guest`, `calls_guest_at`, `calls_guest_slice` and the `GUEST_CALLS` lists), the registers, flags, XMM registers and x87 state it reads at entry. A Rust call through `guest_layout::entry::GuestCall` that leaves one of those registers unset hands the callee whatever the last guest code left there. The test keeps four such callees as fixtures, each found by a fix that added the register.

A later check consumes the table as a generated constant: a build step writes `(callee, register mask)` pairs from the `live_in` rows, and `GuestCall` asserts in debug builds that every register in its target's mask is set. A register in the "maybe" column is required too, since the check must not miss one.

## Rules and limits

### Assumptions

Each assumption is a residue site or a counted relation, so a run-time check can test it.

| | Assumption | Where it shows |
|---|---|---|
| A1 | A function whose returns do not prove ESP pops its return address and `ret n`'s bytes; its callers take that change | each such `ret` is a `return` site with reason `esp_not_static` |
| A2 | DF is clear at entry and after every call | none; a callee that reads DF lists `df` in its live in |
| A3 | An unresolved callee writes only the stack slots its caller pushed since its last call, unless the caller's frame address has been handed out | the call is an `indirect_target_unknown` site; later frame residue is `frame_clobbered` |

### Reasons

| Reason | Meaning | Lane that removes it |
|---|---|---|
| `esp_not_static` | ESP's offset from entry is not one number | P2, P4 |
| `callee_clobbered` | a callee with no summary wrote it | P2, P4 |
| `indirect_callee` | an unresolved callee wrote it | P4 |
| `frame_clobbered` | a callee may have written the frame slot | P2, P4 |
| `loaded_from_unknown` | loaded through an address the walk could not name | P3 |
| `symbolic_argument` | an offset from an argument or entry register | P2 (bind at call sites) |
| `register_return` | an offset from a value a callee left in a register | P2 |
| `allocator_return` | an offset into a block an allocator returned (none yet: P2 names the allocators) | P2 |
| `pointer_in_global`, `pointer_in_tls`, `pointer_in_memory` | an offset from a pointer read from memory | P3 (heap and object model) |
| `indirect_target_unknown`, `switch_unbounded` | a call, jump or switch target the walk could not bound | P4 |
| `unbounded_index` | a global base plus an index with no bound | P8 |
| `arithmetic`, `partial_register`, `partial_slot`, `flags`, `widened`, `too_many_bases`, `uninitialised`, `float_or_vector`, `intrinsic` | a value the domain does not model | P8 |

### Where the later lanes plug in

- P2 binds `symbolic_argument` and `register_return` roots at call sites: `walk::Relation` and the summaries' exit values say what each call returns, and `Root::Alloc` is the allocator result it names.
- P3 adds the heap and object model behind `Base::Field` and `Base::Deep`.
- P4 iterates `summary::analyse`'s second pass to a fixpoint with resolved indirect targets, and gives unresolved callees their cleanup.
- P5 to P8 take the remaining reasons in the table above.

## Evidence

- Residue before and after, register returns and fixtures: [notes/2026-12-01-p0-p1-residue.md](notes/2026-12-01-p0-p1-residue.md).

## Not verified

- No game run checks the assumptions A1 to A3; the residue report counts the sites that rely on them.
- The live in over-approximates: a register an unresolved callee may preserve is a maybe, and a value that flows from a register into a callee's use counts as a use even when the callee then ignores it.

## Related

- [sim-tier-writes.md](../emit/sim-tier-writes.md): the emit census, which shares this crate's closure and register liveness.
- [graph.md](../../apps/cli/graph.md): the `locations` and `live_in` tables.
