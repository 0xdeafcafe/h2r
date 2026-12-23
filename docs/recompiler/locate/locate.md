# Where every memory operand can point

Status: Partly built. P0 (the location model and its outputs), P1 (the per-function value-set analysis with call summaries), P2 (values across functions: bindings from callers, global words, ESP across calls) and P4 (calls: indirect targets to a fixpoint, the stack change of calls no summary gives, the registers an unresolved call keeps) are built; P3 and P5 to P8 are design, with their plug-in points named below.
Code: `crates/recompiler/locate/src/` (`analyse` in `summary.rs`, the walk in `walk.rs`, the stack pins in `pin.rs`, the bindings and global words in `bind.rs`, the domain in `domain.rs`, the report in `report.rs`). Tests: `crates/recompiler/locate/src/tests.rs`, `crates/recompiler/locate/tests/residue.rs` (disc), `crates/apps/boot/tests/guest_call_live_in.rs` (disc), `crates/hooking/guest-layout/src/entry/live_in/tests.rs`.
Switch: `H2_GUEST_LIVE_IN`, `H2_UPDATE_LIVE_IN` ([switches.md](../../runtime/switches.md)).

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

Under A7 an unresolved indirect call keeps EBX, ESI, EDI and EBP and reads none of them. The possible targets are the pointer targets (`bind::pointer_targets`): every lifted function an aligned word of a data section holds (`Image::data_holds`) or an instruction uses as a constant. After the passes, the driver (`summary::analyse_keeping`, `analyse_with`) checks each pointer target that returns: a register whose exit value is anything other than its entry value or a register a callee returned is a violation, listed by `report::passes_markdown`, which also counts per register the targets whose walks cannot prove the register kept. The assumption stays on for every call, violators included: the ones read by hand are mid-function fragments the lifter took for function entries (0xc0120 restores EBX, ESI, EDI and EBP from stack words) and code that reloads EBP from memory; whether an unresolved call reaches them is what a run-time check of A7 has to test.

### Across functions

`bind::run` runs after the summaries, in rounds (at most 4). Each round walks, callers first, every function whose binding or global words changed. A walk with a binding replaces the function's sites and keeps the summary of its walk without one, so summaries and live in hold for any entry.

- **Bindings (A4).** At each direct call, and each call through a constant table, the walk records the caller's registers and the stack words the callee reads (at most 32; 16 for a callee with no summary), and for a register that points into the caller's frame the first 4 words of the object there (`walk::OBJECT_WORDS`, so a callee's `call [[ecx]+n]` on an object its caller built resolves), whose values do not depend on the caller's entry: `abs`, `near`, `fs`, global and TLS roots, and pointers into the caller's frame, which the callee sees as its own frame above entry ESP (`walk::State::capture`). A frame pointer in the other frame space than ESP's is dropped. The join over all callers is the callee's entry (`bind::Entry`): one context per function, no call strings. A caller in the callee's own component hands what its walk without a binding found. A function is bound only when its direct calls are all its callers: no word of the image holds its entry (`Image::holds`, at every byte offset of every section), no instruction uses it as a constant, it has no interior entries and no block runs on into it. A call target a bound walk resolves that the first walks did not leaves that function unbound from the next round.
- **Global words (A5).** A global word's value set is the word the loader leaves (`Image::initial`: writable sections, not the kernel import slots or the TLS index) joined with the integers that exact 4-byte stores write to it (`bind::Globals`), widened each round it grows. A word has no set when a store of an unknown value, of another width or through an address range up to `report::TIGHT` wide may write it, or when it lies within 64 KiB (`bind::ESCAPE_WINDOW`) above a pointer the image's data holds (`Image::data_pointers`), a global address a function hands out, or the base of a `near` store. A load of a word with a set gives the set.
- **Settling.** The rounds settle when no global word's set changed and no table opened a function.

`report::binding_markdown` gives the rounds, the walks and seconds per round, and how many functions, registers and stack words were bound.

### Live in

A summary's `uses`, from the walk without bindings, is the set of entry resources the function reads before writing them on some path, callees included: in an address, a condition, a stored value, a callee's use or a changed exit value. Saving a register and restoring it is not a use. Resources that reach only an unresolved callee, or a restore from a frame the walk lost, are `unknown_uses` (the "maybe" column). Under A7 a kept register that only passes an unresolved call is not one of them.

XMM and x87 state come from `effect::signatures`, the register liveness the sim tier also uses.

Two narrower sets come with it:

| Set | What it holds |
|---|---|
| `own_uses` | read by the function's own instructions: an address, a condition, a stored value or an argument it builds. A callee's use, and a value that only shapes a callee's exit value, are not in it |
| `own_deep` | `own_uses`, and the entry resources the function passes on unchanged to a callee whose `own_deep` lists them (the register itself, or a stack argument slot) |

`uses` over-reports in ways `own_uses` does not: a register handed to a callee that only saves it counts, and so does a register a callee's exit value names. `own_deep` keeps the pass-through case (a function that tail-jumps with ESI as it came, to a function that stores ESI) without those.

Three rules keep a set-then-read register from counting as an entry read: `or r, -1` and `and r, 0` give a constant, as `xor r, r` does; a write of a register's low byte or word remembers what it wrote, so a later read of those bits while the register is unchanged depends only on that (`mov bl, [m]` then `test bl, bl` does not read EBX; the value read is still the one the whole register gives); and a register a callee's exit value depends on is a use of the caller only through `uses`.

## Interfaces

- `locate::analyse(functions, image, kernel)` returns an `Analysis`: per function its sites (`walk::Site`), register-return relations, summary and pins, the passes' counts and A7 check (`summary::Passes`), and the binding rounds' counts (`bind::Binding`). `analyse_keeping` takes the registers A7 keeps (`walk::CALLEE_SAVED` in `analyse`; 0 turns A7 off).
- `locate::analyse_with(functions, image, kernel, not_read)` is `analyse`, told that each listed function does not read the listed entry registers: in every summary pass they leave its `uses`, `own_uses`, `own_deep`, `unknown_uses` and the dependencies of its exit values, and so reach no caller through it. `Analysis::raw_uses` keeps what the walk found before.
- `locate::report`: `verdict` (resolved with a class, or residue with a reason), `tally` and `markdown` for the residue report, `passes_markdown` for the passes and the A7 check, `binding_markdown` for the rounds, `live_in` (with `own_regs` and `deep_regs`) and `live_in_markdown` for callees.
- `walk::Image` is what the analysis reads of the image: `read_only` bytes, and for the bindings `initial` (loader words), `holds` (which entries a word of the image holds), `data_holds` (which entries an aligned word of a data section holds, A7's targets) and `data_pointers`. `XbeImage` answers all five; `NoImage` holds nothing, so every function may be bound.
- `locate::{Closure, edges}` and `locate::effect` (`Signature`, `liveness`) are the closure and register liveness `emit::sim` re-exports.
- `h2 graph build` writes a `locations` row per site and a `live_in` row per declared guest callee ([graph.md](../../apps/cli/graph.md#what-is-recorded)).

### Live in of guest callees

`crates/apps/boot/tests/guest_call_live_in.rs` lists, for every guest function the boot plans' Rust calls (`PlanFacts::feature_calls`: `Builder::calls_guest`, `calls_guest_at`, `calls_guest_slice` and the `GUEST_CALLS` lists), the registers, flags, XMM registers and x87 state it reads at entry. A Rust call through `guest_layout::entry::GuestCall` that leaves one of those registers unset hands the callee whatever the last guest code left there. The test keeps four such callees as fixtures, each found by a fix that added the register.

`LOCATE_DUMP=<hex>[,<hex>...]` on that test writes each function's instructions, each direct call or tail jump with its callee's live in, and those callees the same way to a depth of `LOCATE_DUMP_DEPTH` (4 by default), as `target/tmp/live-in-<hex>.txt`; an address inside a function dumps the function. `LOCATE_ORIGINS=<file>`, lines of `<hex callee> <registers>`, writes `target/tmp/live-in-origins.md`: for each, the functions below it whose own code reads the register, following `own_deep`, and how many flagged callees each starts.

### Live-in check

A debug build checks every Rust call into a lifted guest function against the callee's live in, and fails at the call when the call leaves a register unset that the callee reads.

- **The table.** `crates/hooking/guest-layout/src/entry/live_in/table.rs` is generated: one row per guest callee the boot plans declare, with three masks over the registers a `GuestCall` sets (EAX, ECX, EDX, EBX, ESI, EDI): `own` (`own_uses`), `deep` (`own_deep`) and `all` (`uses` and `unknown_uses`). `H2_UPDATE_LIVE_IN=1 H2_XBE=/path/default.xbe cargo xtask test -p boot --disc -E 'binary(guest_call_live_in)'` writes it; without the switch the test fails when the file is not what it would write.
- **The allow-list.** `crates/hooking/guest-layout/src/entry/live_in/allow.rs` lists, per function, registers it does not read, each with the reason from its instructions. The generator passes them to `analyse_with`, so they leave that function's row and every caller's that reached them only through it. The test fails on an entry whose registers the walk no longer lists for that function.
- **The check.** `guest_layout::entry::Cx::call` (and `Cx::call_as`, for funnels that name the port) is `#[track_caller]`, and under `cfg(debug_assertions)` compares the registers the `GuestCall` sets with its target's row; the level-boot steps call `live_in::check` before their own guest call. A release build checks nothing. It names the callee, each unset register with how the callee uses it (reads it, passes it to a callee that reads it, or may read it), and the port: the funnel's label, else the Rust file and line of the call.
- **What it does.** `H2_GUEST_LIVE_IN` chooses. Unset or `own`, it panics on an unset register of `own` and counts the rest (`live_in::flagged`). `deep` panics on `deep`; `strict` on `all`; `warn` prints each to stderr; `log:<path>` appends each to the file; `off` does nothing. A missing register corrupts nothing at the call: the callee goes on with a stale pointer, and the fault comes ticks later somewhere else, so the default stops at the call.
- **Scope.** Calls through `Cx::call` and the level-boot steps. Calls made straight through the CPU interface (`ctx.call_guest` in layout and keyboard glue) are not checked. EBP, the flags, XMM and x87 are not in the table: a `GuestCall` cannot set EBP, and the XMM liveness lists a register a callee only saves.

Over the crates' tests (sim-bridge, engine, sim-objects, hooks, game, render-bridge, agent, sim-ai) the `own` tier with the allow-list flags nothing; `deep` and `all` still list registers that library functions only save ([the measurement](notes/2026-12-01-live-in-check.md)).

The weapon slot readiness call (`0xcdeb0`) takes four stack arguments. Its EBX, ESI and EDI entry values are saves restored on return; each is overwritten before any operational read or call. The allow-list records those instruction sites, and the live-in tests check the stack-only call while retaining the genuine ECX input of the registered weapon marker call (`0xb8d30`).

Weapon fit (`0xcd7b0`), may-take (`0xcd6a0`), attachment (`0xcea70`) and the neighboring `0xcb500` operation also exclude saved registers. Partial writes count only when subsequent reads use the written part or follow a full write; their allow entries trace entry bits through helpers too. Regression tests retain EDX for may-take and EAX/ECX/EDX for attachment.

Placement collection (`0xbf380`) uses BL as a local pass flag, initialized on every active-mode path. Entry EBX is preserved, including across stack-argument pass callbacks. Its exception excludes EBX; the adjacent placement compaction and creation calls retain their genuine EDI and EAX inputs.

The cluster table maker's lifted body (`0x1cabc0`) also saves EBX, ESI and EDI, then writes each before its first call; its three inputs are stack arguments. Rust makes the table (`guest_layout::game_state::cluster`) and calls the string formatter `0x11c9c0` (ESI, EDI) and the name maker `0x296270` (EAX, EBX) itself only for an allocator that is not the game-state one or an unmodelled format. The regression checks the body's allow-list entry, the formatter's own ESI and EDI, and the name maker's EAX and EBX as required.

The device overlay held check (`0x1cb4c0`) reserves an output word with `push ecx`; the lookup (`0x1dd0b0`) fills that entire word on every return before it is read. ECX is scratch space here. Tests keep the animation block in ESI required and retain the finder, channel start and transition inputs.

The Havok contact helpers (`0x2fa2f0`, `0x2e96a0`) preserve EBX, ESI and EDI and initialize each before operational use. The outer helper passes entry EBX only to the inner helper, which saves and overwrites it. Both require their genuine ECX `this` pointer; tests retain that input and the adjacent array lifecycle inputs.

Object damage update (`0xd5de0`) overwrites ECX with its stack object argument in its second instruction, before any use or call. Its exception excludes only ECX; the caller's other registered inputs remain checked.

Machine wake (`0x115b10`) and its pose helper (`0x20a9a0`) preserve entry EBX, using initialized BL or a fully written EBX for operational reads. Their exceptions retain the object in EAX and pose output in ESI. The pathfinding linker (`0x2101d0`) requires both EAX's validated data pointer and EDX's object; the machine placement host forwards both.

The aim cone flood (`0x14a6d0`) saves EDI but uses only DI after loading it from its local cluster queue. It makes no calls and preserves the unused high word. The exception excludes EDI while retaining the starting cluster in EDX and the real register arguments of adjacent cluster queries.

The UI sound call (`0x236299`) saves EBX, ESI and EDI and writes each before any operational read: ESI takes the sound index, EDI is loaded from the widget globals tag, and EBX is zeroed where a sound's permutations are searched. Until then the saved values reach only callees that leave them alone, so the exception lists all three and a `GuestCall` to it passes the index in EAX alone.

The AI's callout hosts (`engine::ai_update::row`, `sim_bridge::sim_ai_host`) give every register a value, 0 where a `sim_ai::x` wrapper names none, so the check sees all six set. `sim_ai::dialogue::tests` compares the registers each wrapper of the island sets with the table, and `live_in::tests` keeps the exceptions and the real inputs.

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
- The live-in check's flags by tier, the triage and the bug it found: [notes/2026-12-01-live-in-check.md](notes/2026-12-01-live-in-check.md).

## Not verified

- No game run checks the assumptions A1 to A7; the residue report counts the sites that rely on them.
- The live in over-approximates: a register an unresolved callee may preserve is a maybe, and a value that flows from a register into a callee's use counts as a use even when the callee then ignores it. `own_uses` still lists a register a function only saves when a read the walk cannot place exactly covers the slot it was saved in: a read through an ESP range, or a callee's stack-argument dependency whose argument span the summary does not bound, which the caller maps onto every slot above its ESP. A `push ecx` slot an x87 store fills counts too. The allow-list carries those.
- The `deep` tier is not triaged: over the crates' tests it flags 303 (callee, register) pairs on 120 callees, most of them through a few library functions.

## Related

- [sim-tier-writes.md](../emit/sim-tier-writes.md): the emit census, which shares this crate's closure and register liveness.
- [graph.md](../../apps/cli/graph.md): the `locations` and `live_in` tables.
