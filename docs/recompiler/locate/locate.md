# Where every memory operand can point

Status: Partly built. P0 (the location model and its outputs), P1 (the per-function value-set analysis with call summaries), P2 (values across functions: bindings from callers, global words, ESP across calls) and P4 (calls: indirect targets to a fixpoint, the stack change of calls no summary gives, the registers an unresolved call keeps) are built; P3 and P5 to P8 are design, with their plug-in points named below.
Code: `crates/recompiler/locate/src/` (`analyse` in `summary.rs`, the walk in `walk.rs`, the stack pins in `pin.rs`, the bindings and global words in `bind.rs`, the domain in `domain.rs`, the report in `report.rs`). Tests: `crates/recompiler/locate/src/tests.rs`, `crates/recompiler/locate/tests/residue.rs` (disc), `crates/apps/boot/tests/guest_call_live_in.rs` (disc).
Switch: none.

`locate` proves, for every load, store, indirect call, jump, switch and return of the lifted image, the set of locations it can touch, or says why it cannot. It runs over the lifted IR (`ir::IrFunction`), callees first, and assumes no calling convention: the image is link-time optimised, so a register keeps its value across a call only when the callee's summary proves it does. A site the analysis cannot bound is residue, and every residue site carries one [`Reason`](#reasons). The emit census (`emit::sim`), `h2 graph build` and the guest-callee live-in table all read it.

## How it works

The driver (`summary::analyse`) orders the functions into strongly connected components of the call graph, callees first, and walks each function once (`walk::analyse_function`). A recursive component starts with its members as "never returns" and is walked until its summaries settle, at most 8 rounds; from the second round each summary is widened with the last, and a component that still does not settle is walked again with every call inside it unknown.

Passes repeat until no new call target resolves (at most `summary::PASSES`, 4): each pass adds the targets of the calls and jumps the last one resolved (through constant tables, or through a value the walk knows) as call-graph edges, so those callees are summarised before their callers. A function walked alone in the last pass keeps that walk when the summaries of every callee it consulted are unchanged. Then the A7 check runs ([Unresolved calls](#unresolved-calls-a7)), and the binding rounds then walk the functions again, callers first, with what their callers hand them ([Across functions](#across-functions)).

### The domain

A value (`domain::Val`) is a set of at most 4 pairs (base, strided interval), or `top` with a reason. Each value also carries the entry resources it was computed from (its dependencies: the 8 registers, the 7 flags and the stack arguments, `domain::DEP_RESOURCES`) and the assumptions it rests on (`DEP_A4` to `DEP_A7`).

| Base | Meaning |
|---|---|
| `abs` | an absolute address or a plain integer |
| `near` | a global base plus an index the walk could not bound |
| `frame` | ESP at entry plus the interval; offsets at or below `domain::ALIGNED / 2` are the aligned frame |
| `fs` | an offset in the fs segment |
| root | a value the function does not compute: a global's contents, a stack argument, an entry register, a register a call returned, an allocator result (P3), a thread-local word |
| field, deep | one load, or more, through a root |

An interval is `[lo..hi]/stride` over 64-bit integers with `inf` ends, so wrap-around is visible. A loop head is widened after 3 visits and given up after 16.

### The walk

The walk is a forward abstract interpretation per function, joined at block starts. It tracks the 8 registers, the flags (what each was last compared against), the frame slots below entry ESP and the slots that held a function's own pushes since its last call.

- `and esp, -2^n` starts the aligned frame: ESP becomes `ALIGNED` plus its offset from the aligned point, a space of its own in the slot map, so pushes, spills and restores after it are exact (`walk::aligned`). The distance between the two frames is unknown, so a store into either frame forgets the slots of the other it may overlap (`walk::alias`). The old ESP comes back through the register that saved it (`mov esp, ebp`).
- A narrower read of a known slot gives its low bytes, or an integer of that width.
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
| summarised | a preserved register keeps its value; any other register gets the exit value translated into the caller's terms (an entry register becomes the caller's register, an argument the caller's slot, and a field loaded through either becomes a load through the caller's value), or a register-return root for that call and register; ESP moves by the summary's `esp_delta`, an exact ESP or a bounded range of it alike (`walk::moved`). When the summary's ESP change rests only on A1 and the call has a pin, the pin applies instead (a stack probe, below) |
| several targets | each target's effect applies to its own copy of the state, and the copies are joined (`walk::Walk::control`): a register keeps one value only when every target leaves it so, and different ESP changes give an ESP range |
| kernel import | EAX, ECX, EDX and the flags change; EBX, ESI, EDI and EBP do not (the kernel's own convention); ESP moves by 4 plus the export's cleanup, or by the call's pin when the cleanup is unknown |
| unresolved | EBX, ESI, EDI and EBP keep their values under A7 for an indirect call (not for a direct callee with no summary); every other register and flag becomes `top`; ESP moves by the call's pin (A6) or becomes unknown; the slots pushed since the last call are clobbered (only those below the ESP after the pinned cleanup, and not the slots holding the kept registers' entry values), or the whole frame once an address into it reaches the callee in a register or slot it may read; when ESP is a range, every slot from its lowest value up |

A register the callee computed and the caller then reads is a register return (`walk::Relation`); a register whose exit value is unknown only because of an unresolved callee or a lost frame is not counted. The report gives how many reads rely on a register other than EAX.

A value a callee's summary or a pin rests on carries that assumption's bit into the caller's values (`Summary::esp_assumed` for ESP).

#### Stack changes no summary gives (A6)

`pin::pins` solves, per function, the ESP change of each call whose callee gives none: a direct callee with no summary, one whose ESP change is not proven, a kernel export of unknown cleanup, an unresolved indirect call. Under A6 (ESP's offset is static at every instruction, a callee pops its return address and `n >= 0` bytes, and ESP is back at its entry value at every `ret` and tail transfer), each unknown change is a variable in `[4, 4 + 0xffff]` (a callee whose change rests on A1 is unbounded, since A1 can misread it), each block's ESP offset is a variable, and the edges, the returns and the known changes are equalities between them.

Interval propagation (at most 64 sweeps) narrows the variables; a call whose variable ends as one number gets that change. A contradiction, or no convergence, pins nothing in the function. A `ret n` that pops the arguments of a `stdcall` callee, a `cdecl` chain whose caller cleans up after each call, and a callee in the same function whose pinned change becomes its proven one all pin this way.

A stack probe (`_chkstk`, at 0x320560 on the retail image, sets ESP from a value it computes from EAX, then returns) looks to A1 like a plain `ret`; where its caller's pin solves to a different change, the pin wins (`FnResult::over_a1`), and the caller's frame offsets after the probe are those of the real frame.

#### Unresolved calls (A7)

Under A7 an unresolved indirect call keeps EBX, ESI, EDI and EBP and reads none of them. The possible targets are the pointer targets (`bind::pointer_targets`): every lifted function an aligned word of a data section holds (`Image::data_holds`) or an instruction uses as a constant. After the passes, `summary::analyse_keeping` checks each pointer target that returns: a register whose exit value is anything other than its entry value or a register a callee returned is a violation, listed by `report::passes_markdown`, which also counts per register the targets whose walks cannot prove the register kept. The assumption stays on for every call, violators included: the ones read by hand are mid-function fragments the lifter took for function entries (0xc0120 restores EBX, ESI, EDI and EBP from stack words) and code that reloads EBP from memory; whether an unresolved call reaches them is what a run-time check of A7 has to test.

### Across functions

`bind::run` runs after the summaries, in rounds (at most 4). Each round walks, callers first, every function whose binding or global words changed. A walk with a binding replaces the function's sites and keeps the summary of its walk without one, so summaries and live in hold for any entry.

- **Bindings (A4).** At each direct call, and each call through a constant table, the walk records the caller's registers and the stack words the callee reads (at most 32; 16 for a callee with no summary), and for a register that points into the caller's frame the first 4 words of the object there (`walk::OBJECT_WORDS`, so a callee's `call [[ecx]+n]` on an object its caller built resolves), whose values do not depend on the caller's entry: `abs`, `near`, `fs`, global and TLS roots, and pointers into the caller's frame, which the callee sees as its own frame above entry ESP (`walk::State::capture`). A frame pointer in the other frame space than ESP's is dropped. The join over all callers is the callee's entry (`bind::Entry`): one context per function, no call strings. A caller in the callee's own component hands what its walk without a binding found. A function is bound only when its direct calls are all its callers: no word of the image holds its entry (`Image::holds`, at every byte offset of every section), no instruction uses it as a constant, it has no interior entries and no block runs on into it. A call target a bound walk resolves that the first walks did not leaves that function unbound from the next round.
- **Global words (A5).** A global word's value set is the word the loader leaves (`Image::initial`: writable sections, not the kernel import slots or the TLS index) joined with the integers that exact 4-byte stores write to it (`bind::Globals`), widened each round it grows. A word has no set when a store of an unknown value, of another width or through an address range up to `report::TIGHT` wide may write it, or when it lies within 64 KiB (`bind::ESCAPE_WINDOW`) above a pointer the image's data holds (`Image::data_pointers`), a global address a function hands out, or the base of a `near` store. A load of a word with a set gives the set.
- **Settling.** The rounds settle when no global word's set changed and no table opened a function.

`report::binding_markdown` gives the rounds, the walks and seconds per round, and how many functions, registers and stack words were bound.

### Live in

A summary's `uses`, from the walk without bindings, is the set of entry resources the function reads before writing them on some path, callees included: in an address, a condition, a stored value, a callee's use or a changed exit value. Saving a register and restoring it is not a use. Resources that reach only an unresolved callee, or a restore from a frame the walk lost, are `unknown_uses` (the "maybe" column). Under A7 a kept register that only passes an unresolved call is not one of them.

XMM and x87 state come from `effect::signatures`, the register liveness the sim tier also uses.

## Interfaces

- `locate::analyse(functions, image, kernel)` returns an `Analysis`: per function its sites (`walk::Site`), register-return relations, summary and pins, the passes' counts and A7 check (`summary::Passes`), and the binding rounds' counts (`bind::Binding`). `analyse_keeping` takes the registers A7 keeps (`walk::CALLEE_SAVED` in `analyse`; 0 turns A7 off).
- `locate::report`: `verdict` (resolved with a class, or residue with a reason), `tally` and `markdown` for the residue report, `passes_markdown` for the passes and the A7 check, `binding_markdown` for the rounds, `live_in` and `live_in_markdown` for callees.
- `walk::Image` is what the analysis reads of the image: `read_only` bytes, and for the bindings `initial` (loader words), `holds` (which entries a word of the image holds), `data_holds` (which entries an aligned word of a data section holds, A7's targets) and `data_pointers`. `XbeImage` answers all five; `NoImage` holds nothing, so every function may be bound.
- `locate::{Closure, edges}` and `locate::effect` (`Signature`, `liveness`) are the closure and register liveness `emit::sim` re-exports.
- `h2 graph build` writes a `locations` row per site and a `live_in` row per declared guest callee ([graph.md](../../apps/cli/graph.md#what-is-recorded)).

### Live in of guest callees

`crates/apps/boot/tests/guest_call_live_in.rs` lists, for every guest function the boot plans' Rust calls (`PlanFacts::feature_calls`: `Builder::calls_guest`, `calls_guest_at`, `calls_guest_slice` and the `GUEST_CALLS` lists), the registers, flags, XMM registers and x87 state it reads at entry. A Rust call through `guest_layout::entry::GuestCall` that leaves one of those registers unset hands the callee whatever the last guest code left there. The test keeps four such callees as fixtures, each found by a fix that added the register.

A later check consumes the table as a generated constant: a build step writes `(callee, register mask)` pairs from the `live_in` rows, and `GuestCall` asserts in debug builds that every register in its target's mask is set. A register in the "maybe" column is required too, since the check must not miss one.

## Rules and limits

### Assumptions

Each assumption is a residue site or a counted site, so a run-time check can test it.

| | Assumption | Where it shows |
|---|---|---|
| A1 | A function whose returns do not prove ESP pops its return address and `ret n`'s bytes; its callers take that change, unless the caller's pin for the call (A6) differs | each such `ret` is a `return` site with reason `esp_not_static` |
| A2 | DF is clear at entry and after every call | none; a callee that reads DF lists `df` in its live in |
| A3 | An unresolved callee writes only the stack slots its caller pushed since its last call (below the ESP its pinned cleanup leaves, and not the saves of the registers A7 keeps), unless an address into the caller's frame reaches it | the call is an `indirect_target_unknown` site; later frame residue is `frame_clobbered` |
| A4 | A bound function's direct calls are its only callers: nothing reaches it through a pointer the image computes rather than holds | each site resolved with a bound value, in the report's "Resolved under an assumption" table |
| A5 | A store the walk cannot place (`top`, or an absolute range wider than `report::TIGHT`) writes no global word that has a value set | each site resolved through a global word's set, in the same table |
| A6 | ESP's offset from entry is static; every callee pops its return address and `n >= 0` bytes; ESP is back at its entry value at every `ret` and tail transfer | each site resolved with an ESP a pin moved, in the same table; the report counts the pinned calls by kind |
| A7 | An unresolved indirect call keeps EBX, ESI, EDI and EBP and reads none of them; its targets are the pointer targets | each site resolved with a value kept across such a call, in the same table; the report lists the pointer targets whose walks contradict it and counts those that do not prove it |

### Reasons

| Reason | Meaning | Lane that removes it |
|---|---|---|
| `esp_not_static` | ESP's offset from entry is not one number; the report's "Where ESP stops being static" table gives the cause per function (`walk::EspLoss`) | P3 (the targets of unresolved calls whose pins do not solve: an EBP frame whose `mov esp, ebp` hides the change, or several unknown changes in a row), P8 (`sub esp, eax`) |
| `callee_clobbered` | a callee with no summary wrote it | P3 |
| `indirect_callee` | an unresolved callee wrote it (EAX, ECX, EDX, or any register of a direct callee with no summary) | P3 |
| `frame_clobbered` | a callee may have written the frame slot | P3 |
| `loaded_from_unknown` | loaded through an address the walk could not name | P3 |
| `symbolic_argument` | an offset from an argument or entry register no binding gives: an address-taken function, or callers that pass their own arguments | P4 (callers through pointers) |
| `register_return` | an offset from a value a callee left in a register that its summary cannot express in the caller's terms | P3 |
| `allocator_return` | an offset into a block an allocator returned (none yet: P3 names the allocators) | P3 |
| `pointer_in_global`, `pointer_in_tls`, `pointer_in_memory` | an offset from a pointer read from memory | P3 (heap and object model) |
| `indirect_target_unknown`, `switch_unbounded` | a call, jump or switch target the walk could not bound; most are a pointer read from memory (an object's vtable) | P3 |
| `unbounded_index` | a global base plus an index with no bound | P8 |
| `arithmetic`, `partial_register`, `partial_slot`, `flags`, `widened`, `too_many_bases`, `uninitialised`, `float_or_vector`, `intrinsic` | a value the domain does not model | P8 |

### Where the later lanes plug in

- P3 adds the heap and object model behind `Base::Field` and `Base::Deep`, names the allocators (`Root::Alloc`), and gives global words a set: on the retail image no word keeps one, since every word with a loader value lies under an indexed store or a handed-out address P8 has to bound first.
- P3's resolved vtable calls feed the passes: a target the walk names becomes a call-graph edge, and the pass fixpoint summarises it before its caller. Binding the functions those calls reach needs their full caller set, so `bind.rs` leaves a function a resolved pointer call reaches unbound.
- P5 to P8 take the remaining reasons in the table above.

## Evidence

- Residue before and after, register returns and fixtures: [notes/2026-12-01-p0-p1-residue.md](notes/2026-12-01-p0-p1-residue.md).
- P2's residue by reason, ESP causes, bindings and the check against P1's resolved sites: [notes/2026-12-01-p2-residue.md](notes/2026-12-01-p2-residue.md).
- P4's residue, the sites under A6 and A7, the A7 check, and the check against P2's resolved sites: [notes/2026-12-01-p4-residue.md](notes/2026-12-01-p4-residue.md).

## Not verified

- No game run checks the assumptions A1 to A7; the residue report counts the sites that rely on them.
- The live in over-approximates: a register an unresolved callee may preserve is a maybe, and a value that flows from a register into a callee's use counts as a use even when the callee then ignores it.

## Related

- [sim-tier-writes.md](../emit/sim-tier-writes.md): the emit census, which shares this crate's closure and register liveness.
- [graph.md](../../apps/cli/graph.md): the `locations` and `live_in` tables.
