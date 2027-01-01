# HaloScript VM (`hs::vm`)

Status: Partly built. The Rust VM runs the loaded map's scripts: threads,
globals, scheduling, map initialisation and disposal are Rust. The game's
interpreter is `sim_script::ScriptRuntime` (`engine::hs_runtime` holds one
and keeps its hooks as thin adapters).

[Builtins in Rust](hs-builtins.md#builtins-in-rust) run through `sim_script::natives` or the engine adapters. A missing
builtin logs a gap and returns none for objects or zero for other types. Tests run with gaps set to panic.
Feature hooks and Halo 1 campaign rebindings can route calls through the guest adapter.

The [validation suite](#validation) compares the VM and builtin bodies with the lifted evaluator. Campaign run parity
and promotion are open.

`crates/formats/hs/src/vm` runs a decoded `hs::Scenario` against the
XBE's `hs::Catalog` and an `Engine` trait. Rust owns thread frames,
value slots, globals, and the slot-order scheduler.
The decoder and table provenance are in [haloscript.md](haloscript.md).

Evidence is `h2 disasm` of the owner's `default.xbe` (SHA-256 `03215919…935d`).
Some functions were read through Ghidra decompilation and checked against
the disassembly. Names are descriptive, not recovered symbols. No disc data
is compiled in. `VmImage::from_xbe` reads the constants below from the
executable and refuses one that differs.

## Value model

Every value lives in a four-byte slot: thread locals, global cells, argument
arrays. Nothing tags the slot. The type decides how many bytes are read
(`Cell`, `HsType::size`, `Value::decode`):

| Width | Types |
|---|---|
| 0 | 0..=4 (unparsed, special form, function name, passthrough, void) |
| 1 | boolean |
| 2 | short, script, 13..=17, 20..=27, hud_message, enums 44..=49, object names 56..=61 |
| 4 | real, long, string, string_id, every datum, tag reference and object type |

The widths come from the store-width case lists in the external-global
refresh and write-back switches (`0x0020a2e0`, `0x0020a490`). At load they
are checked against the size table at `0x00445710` that `=` hands to
`repe cmpsb`. Narrow stores keep the slot's other bytes, and so does the VM
(`Cell::store`). Unbound externals (null value pointer) read as 0, as the
empty string (`0x00470010`), as `0xffff` or as `-1`, by width.

Strings are pointers. `=` on strings compares the pointers, not the text. The
VM encodes a script string as its offset in the string blob, which is the
offset the load fixup at `0x002a0a28` adds to the blob base. It encodes engine
text as a host-table index with bit 31 set.

That fixup rewrites the data word
of **every** node of type 9, whatever its flags. A string-typed call or
global atom would be corrupted, so the VM faults on one (`StringFixup`).
No disc map contains one.

## Casts

The atom path (`0x0020a290`) and the return path (`0x00209ae0`) cast from a
source type to the node's type `+4`, with the same guard:

- identity when the types match, the source is passthrough, or the
  destination is an object name;
- an object destination converts only from an object name (`0x000bb760`,
  table `0x004de2d0`, as long as
  [`object_names::limit`](../../engine/sim-objects/object-update.md#object-names)).
  Any other source passes the handle unchanged;
- otherwise call `0x004f5770[dest*62 + source]`. `0x0020a1a0` fills the table,
  and nothing else writes to it (Ghidra xrefs: two readers plus the
  initialiser).

| Entry (dest <- source) | Body | Behaviour |
|---|---|---|
| void <- 5..=61 | `0x0011ca70` | 0 |
| boolean <- real, long | `0x0020a000` | `test eax,eax; sete al`: **true when the bits are zero**; upper 3 bytes kept |
| boolean <- short | `0x0020a020` | true when the word is zero |
| boolean <- string | `0x0020a040` | true when empty; upper bytes are the length's |
| real <- short / long | `0x0020a070` / `0x0020a090` | `cvtsi2ss` |
| real <- enum 44..=49 | `0x0020a0b0` | `(value + 1) as real` |
| short <- real | `0x0020a0d0` | `cvttss2si`, low word (NaN gives 0) |
| short <- long | `0x0020a110` | slot unchanged |
| long <- real / short | `0x0020a0f0` / `0x0020a100` | `cvttss2si` / `movsx` |
| object_list <- object 50..=55 | `0x0020a170` | -1 stays -1, else a new one-element list |
| object_list <- object name | `0x0020a130` | name to object, then list |
| object_list <- ai | `0x00272ea0` | engine |

Unfilled entries are null, and the guest would call address 0. The VM reports
`InvalidCast` instead. The inverted boolean entries are live data:
short-to-boolean casts happen in retail scripts (see Validation). They deserve
a runtime trace before anyone "fixes" them.

## Threads

Thread datum `0x418` bytes (array `0x004f9384`, 320 slots at `0x00208ff0`;
the load sizes it for the map, [Limits](#limits)):

| Field | Meaning |
|---|---|
| `+2` | category: 0 script, 1 global init, 2 transient (console), 4 externally driven (skipped by `hs_update`) |
| `+3` | flags: bit 0 first entry, bit 1 saved sleep, bit 2 console inspect |
| `+4` | script index |
| `+8` | wake tick; -1 finished, -2 dormant |
| `+0xc` | saved wake (flag bit 1) |
| `+0x10` | current frame; frames are `parent, expr, dest, u16 cursor, locals` from `+0x18`, 1,024 bytes |

`0x002097c0` creates a thread. Dormant scripts start at -2, everything else at
0.

### A watched cutscene ends in a revert

Each campaign map's
`cinematic_skip_start` asks for a save of level 4
(`game_save_cinematic_skip`, `0x002ac3a0`) and answers `(not
(game_reverted))`; `cinematic_skip_stop` calls `game_revert` (`0x002a9a10`)
unless the game has just reverted. The revert puts the threads back as
they were at the save, so after the cutscene its dormant scripts (score,
foley, lines) read -2 again in `hs.threads`, and `game_reverted` sends the
startup script past the cutscene. `hs.calls` keeps what ran before the
revert.

A skipped cutscene takes the same revert early. A press of A
while the skip byte (`[0x510c50]+6`) is set asks the main loop for it
(`0x14d74b`, `0x12bad0`; `cinematic.skip` and `game.skip_cutscenes` ask
the same way, [agent-api-input.md](../../extensions/agent/agent-api-input.md#cinematic-play-a-cutscene)).

### Thread allocation

The VM allocates slots the way `datum_new` does: lowest free slot from the
scan start, then the high-water slot. Scheduling order is slot order.

`hs_runtime` replaces all four callers of `0x002097c0`, covering
new-map initialisation (`0x002090a0`), the
console evaluation (`0x002093d0`, category 2, `evaluate_console`), the value
evaluation (`0x00209490`, category 3, `evaluate_immediate`) and the command
script thread (`0x00209520` creates it, category 4; `0x00209580` runs it when
due and answers 0 finished, 1 released, 2 going). The guest frees a command
thread with the pool's own delete, so each VM entry first drops the VM
threads whose guest slot lost its salt (`hs_guest::adopt_deletions`).

New map (`0x002090a0`): delete all threads, then enable the scheduler. Then,
on one category-1 thread, evaluate each scenario global's initialiser in table
order straight into its cell (EBX = cell, `0x00209191`). A call initialiser
runs to completion synchronously (`0x002091a5`). Object-list globals take a
reference, and each global then goes through write-back.

Then delete that
thread and create a category-0 thread for each startup, dormant and continuous
script, in script-table order. Static (3) and stub (4) scripts get no thread.
Command scripts (5) are not created here.

`hs_thread_execute` (`0x00209850`) first sets wake to 0. If only the root
frame is left, it evaluates the script root again. Then it loops while a frame
is above the root. It breaks when wake < 0, when the scheduler is disabled, or
when the game-globals byte `+0x1120` is set and `now < wake`.

It clears the
first-entry flag and dispatches the top frame: builtins through descriptor
`+4` (`0x004744e0`), script calls through `0x00209bf0`. When the root is
reached again:

- category 0: startup and dormant scripts get wake -1; continuous scripts
  keep wake 0 and restart on the next update;
- category 4: wake -1;
- category 2: the thread is deleted.

`hs::vm::Vm::play_script` is host control with no retail caller: it gives a
script a category 0 thread whatever its kind, or starts the script's own
thread again, for the agent API's `cinematic.play`
([agent-api-input.md](../../extensions/agent/agent-api-input.md#cinematic-play-a-cutscene)).
Such a thread of a static script gets wake -1 at its root as a startup
script's does; `Vm::stop_script` ends one.

Because a continuous thread completes at its wake tick and only restarts on
the next update, `(sleep 10)` in a continuous script repeats every 11 ticks.

Phase 8 of the tick driver runs `hs_update` (`0x00209310`) in
`crates/engine/engine/src/hs_update.rs`. It calls the VM scheduler
(`engine::hs_runtime::update`). The scheduler, map, console, immediate
evaluations and command threads all use `Vm::execute`.

The `hs-runtime` feature declares the executor and the evaluators in
`Native::BY_ADDRESS` as replaced. The lift also omits the executor's private script-call helper
`0x00209bf0`, implemented by `Vm::script_call`. The [guest adapter](#guest-adapter)
still uses the argument and return helpers for parked calls.

| Step | What the update does |
|---|---|
| 1 | returns at once, with no tail call, if scripts are off (`[0x4f9388]` 0); else reads `game_time + 8` once |
| 2 | walks occupied slots in order with `data_next_index`, which re-reads the high-water mark |
| 3 | runs every thread that is not category 4 and has `0 <= wake <= now` |
| 4 | stops if the scheduler is disabled, then tail-calls `0x001deed0`, the object-list sweep: every list with no references (`+4` 0) is freed with its node chain (`0x2963b0`); Rust in `crates/engine/engine/src/hs_object_lists.rs` |

So a thread woken by an earlier slot runs in the same tick, and one woken by
a later slot runs on the next.

## Stops and steps

A thread is held before a call runs for the first time
(`crates/formats/hs/src/vm/debug.rs`). The thread loop of `Vm::execute` sees
the call on top with first entry set, asks the debugger, and when it is to be
held sets wake to `game_time + 1` and breaks without clearing the flag. The
next tick finds the call still unstarted and holds it again until
`Debugger::step` lets it through. Category 0 and 4 threads are held; console
and value evaluations and global initialisers are not, since their callers
read a result when the pass ends.

A `Debugger` keeps the stops (a call datum and the script whose text it is
in), the held threads and the steps under way. These are not VM state:
`VmState`'s bytes do not carry them, so a snapshot or checkpoint is the same
with or without them. `Debugger::live` is the process's, obeyed by every VM
not given its own with `Vm::set_debugger`, so it outlives the VM that
`hs_runtime::restore` builds from saved bytes. With none asked for, a call
costs one pointer check; with nothing set, one atomic load more.

A held entry is the slot's salt, the frame count and the call. It counts only
while the thread stands exactly there with first entry set, so a restore, a
swapped script or a thread restarted by `play_script` is no longer held.
`Vm::initialize` clears the debugger. A `wake` on a thread held before a
`sleep_until` leaves the wait in place.

| Step | Holds at the next call with |
|---|---|
| `On` | a stop only |
| `Over` | no more frames than the held call |
| `In` | any depth |
| `Out` | fewer frames than the held call |

A stop holds at any depth whichever step is under way.

### Places in source

`Scenario::place(script, datum)` answers the atom of a call and its line in
the script's decompiled text, and `Scenario::call_at(script, token)` the
call at an atom (`crates/formats/hs/src/source.rs`). `Place::token` counts
the atoms of the body from 0 in the order the renderer writes them, header
atoms excluded. `atom_span(definition, token)` finds the same atom in the
source of one definition laid out any way, comments skipped. A body written
as several expressions compiles to a `begin` the source does not spell:
it is token 0, and `atom_span` answers the script's name for it.

`Vm::position(slot)` is where a thread stands: the held call, or the
innermost call that has started, or the statement a `begin` ran last (a
`sleep` returns before its thread yields).

## Evaluation

`0x002099f0` evaluates an atom immediately into the destination: a literal
cast from its source type `+2`, or a global, with the external refreshed
first (`0x00209bc0`), cast from the global's declared type. A call stores the
destination in the current frame, pushes a frame and sets first entry. Return
(`0x00209ae0`) casts from the builtin's or script's declared return type,
writes through the parent's destination and pops. Fixed-signature builtins
use `0x00209d50`, which evaluates one argument per entry and checks each node
type against the descriptor's parameter list.

The VM binds natives **by evaluate address**, never by name. Names exist only
in map tokens.

| Address | Index | Semantics |
|---|---|---|
| `0x00207c20` | begin | each child into one slot; value of the last, 0 if none |
| `0x00207cf0` | begin_random | each entry steps the LCG and probes `(i + ((seed>>16)*n >> 16)) % n` for an unused branch; one-word bitmap (more than 32 branches would overrun it, so the VM faults) |
| `0x00207ef0` | if | false with no else returns 0 |
| null | cond (3) | null evaluator; the compiler lowers `cond`, and no disc call reaches index 3 |
| `0x00208070` | set | value evaluated straight into the global; write-back; object-list reference counts; returns the refreshed global |
| `0x002081e0` | and/or | start at index==5; fold bytes; continue only while the running value equals the start value |
| `0x00208310` | + - * / min max | first operand seeds the accumulator; `index - 7` jump table; SSE single. min takes the operand on `ja`; max takes it on `jbe`, so NaN wins in max |
| `0x002084c0` | = != | both operands typed as the **first** operand's node type; byte compare over its size |
| `0x00208570` | > < >= <= | real as real, long **converted to single**, otherwise the low word |
| `0x002087e0` | sleep | ticks = `fistp(d * (1/30) * rate)`, `0x0045dc6c` and `game_time + 2`; d < 0 or ticks <= 0 is a no-op (so `sleep 0` does not yield); finished targets ignored; sleeping another thread saves its wake once |
| `0x00208750` | sleep_forever | the optional script argument is *evaluated* (`0x0020879b` calls `0x002099f0`, so a script-typed global names the script it holds); that script's thread, or this one, gets wake -2 |
| `0x002089b0` | sleep_until | period default 30, timeout default -1. It returns when the last condition value was true or the timeout has passed. Otherwise it starts the condition and sets wake = now + max(1, period), capped at the timeout. The condition starts through `0x002099f0` (`0x00208bae`). A call condition only pushes its frame and, when sleeps yield (`+0x1120`), the loop stops before it runs, so it is first evaluated one period later. A literal or global condition is sampled on the call tick, but that sample is only acted on at the next wake. Either way the wait does not end on the call tick. |
| `0x00208c40` | wake | reads the script index from the atom's data word (no evaluation), then `0x00209c80` |
| `0x00208e10` | (23, inspect) | evaluate; console threads (flag bit 2) format through `0x0046fd70` |
| `0x00208f10` | unit | keep the object if `1 << type(+0xaa)` is in `0x004456d4[index-23]` (bipeds and vehicles), else -1 |
| `0x002a0c40` | not | `cmp byte,0; sete` |
| `0x002a0c90` | pin | low if low > x, high if x > high, else x |
| `0x002a29d0` | random_range | `low + ((high-low) * (seed>>16) >> 16)`, 32-bit, 16-bit result |
| `0x002a2a50` | real_random_range | `low + (high-low) * (seed>>16) * (1/65535)` (`0x0045dc50`) on the x87, rounded to single (computed in f64 here) |

The engine's random seed is shared (`*0x004e7408`; about 200 readers across
the engine). The LCG is `seed * 0x19660d + 0x3c6ef35f`.

Wake (`0x00209c80`) leaves finished threads alone and sets wake to 0. If a
saved state exists, it restores that and stops. Otherwise, if the top frame's
node has opcode `0x15`, it pops that frame; if the frame below has it, it
pops two and clears first entry.

The test reads node `+2` whatever the node's
kind, so a script-call frame for script index 21 matches too. The VM keeps
that.

**Marked calls.** A converted script can share a descriptor with a retail
builtin. Before map load, `hs::marked::register` declares the slots a game
uses. Validation and dispatch both check the function name, slot and marker
word through `Scenario::marked_operation`.

A match supplies the argument
types for evaluation, tracing and the parked guest frame. Even a discard
stub then reaches the engine. An ordinary call in that slot keeps its
original signature and binding.

**Retail-discarded builtins.** 306 of the 911 descriptors are stubs, and the
VM reproduces them. 297 are `mov ecx,[esp+8]; xor eax,eax; call 0x00209ae0;
ret 0Ch`, which returns 0 *without evaluating its arguments*. Nine evaluate
their arguments, then return 0; `print` (`0x002ab6c0`) is one of them.
`VmImage::from_xbe` decodes each evaluate body (iced-x86) and matches both shapes by mnemonic and operands, including the call targets, the builtin-table operand and `ret 0Ch`.
The VM passes a discarded string stub's text to `Engine::print`. That is an
observation hook, not retail behaviour.

## Binding layer

`Vm::binding(index)` resolves each builtin to one of:

- `Native` (above);
- `Override`, a Rust body registered with `vm.bindings.bind(index, ..)`;
- `Engine`, which goes to `Engine::call` with evaluated arguments and the
  descriptor's evaluate address, so an adapter can call the recompiled
  original;
- `Null`.

The `Engine` trait also supplies:

- game time and tick rate;
- the shared seed;
- object type, object-name lookup and object lists (for casts and `unit`);
- external-global refresh and write-back;
- object-list reference counts;
- the `0x0020a490` object marking (`global_stored`);
- print and inspect hooks;
- the `+0x1120` gate (`sleeps_yield`, default true).

`mock::RecordingEngine` answers by a `Neutral`, `Truthy` or `Random` policy
and records calls. `mock::Coverage` aggregates runs.

## Guest adapter

The Rust VM owns threads, frames, globals and scheduling. A builtin with
no Rust body still runs its recompiled evaluator. Guest calls are
continuations (a Rust body awaits `Cx::call`), so `Engine::call` cannot
make one: it returns `EngineError::Pending` and the VM parks the pass
(`crates/formats/hs/src/vm/suspend.rs`).

```
Vm::update / initialize ──▶ Pass::Pending ──▶ vm.pending(): PendingCall
        ▲                                         │ mirror, provision
        │                                         ▼
  vm.resume(answer) ◀── answer() ◀── guest evaluate(index, thread, 0)
```

| Part | Contract | Code |
|---|---|---|
| Suspension | The frame stays on the thread with every argument evaluated. `resume` completes that same dispatch and carries the pass (update or map initialisation) on from the next slot or global. Dispatch, builtin and thread-execution counts are not repeated. A parked console evaluation is an error. | `Vm::resume`, `Pass`, `Answer` |
| Thread records | Before each guest call the guest pool `[0x4f9384]` mirrors the VM: same slot and salt, category `+2`, flags `+3`, script `+4`, wake `+8`, saved wake `+0xc`, current frame `+0x10` at the root `+0x18`, except a thread whose evaluator is still running under a re-entry (below). Other slots are freed. The VM's state is the truth; the guest records are a view of it. | `engine::hs_guest::mirror` |
| Call frame | On the caller's record the root's destination is its own first local (`+0x26`). One frame above it (`+0x2a`) holds the call node, the arguments, the argument index at the count and next datum -1. `0x00209d50` entered with `first` 0 then returns the arguments at once. | `hs_guest::provision` |
| Call | `evaluate(index, salt << 16 \| slot, 0)`, stdcall, `ret 0Ch`. | `hs_guest::provision` |
| Re-entry | A guest evaluator can enter the VM from its body: `cs_`/`ai_` builtins create command threads (`0x00209520`, through `0x00257d80`/`0x00257e70`) and evaluate expressions (`0x00209490`, through `0x00290f60`), as retail runs them inside the caller's dispatch. Each entry (`0x00209520`, `0x00209580`, `0x00209490`, `0x002093d0`) sets the parked pass aside, runs its own pass with its own parks, and puts it back. The set-aside thread's record keeps the evaluator's frames, so its `0x00209ae0` pops through them; reset to the root, it reads the root's null parent (`+8` at 0). | `Vm::set_aside`, `Vm::take_back`, `Vm::calls_in_flight`, `hs_runtime::Reentry` |
| Answer | The evaluator's `0x00209ae0` casts to the node's type, writes the root's local and pops. The adapter hands that to the VM as `Answer::AtNodeType`, stored uncast. A frame left above the root means the body is not fixed-signature: `Answer::Failed`, and the thread faults. | `hs_guest::answer` |
| Wake | A `cs_` builtin that waits for its command stores -3 in its thread's wake word after it answers. A Rust body asks for it (`CommandScriptHost::park_thread`); once the call has returned the VM asks the engine `Engine::thread_wake(thread)` and sets the thread's wake to the answer, so the pass stops at the thread until the command script's advance releases it (`run_command_thread` clears -3). Both the synchronous return and the resume of a parked call ask. | `Vm::apply_wake`, `hs_runtime::builtins::take_park` |
| Trace | Before an engine-facing call goes out, and at each `wake` and `sleep_forever`, the VM reports it to `Engine::traced`: thread, its script, the innermost static script on its frames, the builtin index and the arguments. It has no retail counterpart and changes nothing; the game keeps a ring of them for the agent API's `hs.calls`. When the call returns, `Engine::traced_result` reports its value and the ring adds it to the record. | `Vm::trace`, `hs_runtime::calls` |
| Strings | A string cell is a script-string blob offset or a host-table index (bit 31), never a guest pointer. A string argument reaches the guest as its blob offset plus the scenario's string-data address (`scnr+0x1b4`), the address the load fixup `0x002a0a28` gives it, and reaches a Rust builtin body the same way (`hs_runtime::builtins::guest_strings`), so a body hands it on or reads its text at that address. A string the guest returns inside that data is its offset; the null address and the empty string `[0x470010]` are the empty string; other text is read out and interned with `Vm::host_string`. A string global's guest cell holds the address. Engine text has a guest address by its host index: slot `i` of a region the feature reserves (`hs_runtime::set_text_region`, 512-byte slots), written when a guest builtin argument, a script global's cell or an external string global needs it. A string external global's pointer is read back as an offset, the empty string or interned text (`Engine::external_text`). | `hs_guest::provision`, `hs_guest::string_result`, `hs_runtime::sync_globals` |

### The runtime in the game

[Map loading, scheduling and saved state](hs-builtins.md#the-runtime-in-the-game) connect the VM to the game.

### Builtins in Rust

[The builtin tables](hs-builtins.md#builtins-in-rust) list evaluator addresses, arguments, state changes and guest callees.

### The generator

[The generator](hs-builtins.md#the-generator) reads the catalogue and emits the supported evaluator bodies.

## Limits

Retail sizes each script store once, whatever the map. The VM takes each
as a field of `hs::vm::VmLimits` (`crates/formats/hs/src/vm/limits.rs`),
sized by the level's script data at load:

| Field | Retail (`VmLimits::RETAIL`) | Retail evidence | A map's need (`Need::of`) |
|---|---|---|---|
| `thread_slots` | `0x140` | `0x00208ff0`, 320 records of `0x418` | scheduled (startup, dormant, continuous) scripts + 1 free slot |
| `global_cells` | 3,072 (the first `0x41d` the engine's) | `0x00208ff0` | `0x41d` + scenario globals |
| `syntax_nodes` | `0x9000` | `0x0020a700` (`push 9000h`) | the node table's count, free slots included |
| `stack_bytes` | `0x400` | the record's inline stack from `+0x18` | not sized by the map |
| `step_limit` | 2^20 | none: a host bound | not sized by the map |

`VmLimits::for_scenario` raises each retail number to the map's need, so
a retail map gets `RETAIL` exactly: the same thread slots, salts and
order, and the same saved state. `with_thread_slots` raises the thread
count for a run that wants more. `Vm::new` and `ScriptRuntime::new` take
`for_scenario`; `Vm::with_limits` and `ScriptRuntime::with_limits` take
any limits and refuse a scenario they do not hold before anything runs,
naming the store (`LimitError::Exceeds`, "the scripts need N syntax
nodes; the limit is M"). A saved state with more thread slots than the
limit is refused on import.

`VmLimits::CEILING` is what a handle addresses, whatever the limits say,
and a limit past it is refused (`LimitError::PastCeiling`):

| Store | Ceiling | Why |
|---|---|---|
| threads | `0x10000` | a thread handle and the slot an `EngineCall` names are 16 bits |
| global cells | `0x41d + 0x7fff` | a scenario global is the low 15 bits of a global word |
| syntax nodes | `0xffff` | a node is the low 16 bits of its datum; slot `0xffff` would be none |

The node index is not widened in Rust: the datum is the tag's own
encoding (`scnr+0x238`'s `next` and child words, each definition's
root), the guest's syntax array and thread frames hold it, and the saved
state writes frame expressions as datums. Inside the VM a slot is
already a `usize` (`Datum::slot`).

Tests in `crates/formats/hs/src/vm/tests.rs`: a retail scenario gets
`RETAIL` (`a_retail_scenario_gets_retail_limits`); a scenario past each
retail number is refused under `RETAIL` and runs under limits sized for
it (`more_threads_than_retail_load_and_run_in_script_order`,
`more_globals_than_retail_cells_load_and_run`,
`more_nodes_than_retail_load_and_run`,
`a_deeper_stack_than_retail_runs_under_a_raised_limit`,
`more_steps_than_retail_run_under_a_raised_limit`); the refusals by name
(`a_scenario_past_its_limits_is_refused_by_name`). The game's limits from
the guest arrays: `the_guest_arrays_are_the_running_game_s_limits` in
`crates/engine/engine/src/hs_runtime/tests.rs`.

### What pins each limit in the game

The VM's stores are Rust: threads and frames in its pool, cells in a
`Vec` of the map's size, nodes in the decoded `Scenario`. The guest's
arrays stay because readers outside the VM use them at fixed addresses.
`engine::hs_runtime::guest_limits` takes the running game's limits from
those arrays as the load left them, so a retail map runs under `RETAIL`,
and a map past one is refused by name (key `map-scripts-unread`, below)
and loads with its scripts off:

| Limit | Guest array | Sized by | Reader that pins it |
|---|---|---|---|
| `thread_slots` | records `[0x4f9384]` | `engine::hs_pool::prepare` at the load | a guest evaluator's frame on its thread's record (`hs_guest::provision`, `answer`); the command-script code's delete of its thread (`hs_guest::adopt_deletions`); `hs.threads` |
| `global_cells` | cells `[0x4f9380]` | `engine::hs_pool::prepare` at the load | `sync_globals`, `pull_globals`, the store hooks (`on_global_stored`), the Halo 1 runtime's AI, command-list and conversation hooks by address, `hs.globals`, `hs.eval` |
| `syntax_nodes` | syntax array `[0x4f9394]` | `engine::hs_syntax::prepare` before each attach (`0x20a750`) | the guest evaluators: `0x00209ae0` casts a call's value to its node's type |
| `stack_bytes`, `step_limit` | none | | Rust only: a guest record holds only the root and one call frame |

Both arrays are game state, so a checkpoint copies them, but nothing
reads them back from it: a revert rebuilds the VM from the `hs` record.
`hs_pool::prepare` (`crates/engine/engine/src/hs_pool.rs`) runs in
`hs_runtime::initialize` before the threads are cleared. A retail-sized
table leaves the arrays as retail made them. A larger global table puts
the cell values in the tail of the thread allocation and gives up thread
records for them (`hs_pool::capacities`), so a map with many globals has
fewer than 320 thread slots. `hs_syntax::prepare` is the `hs-runtime`
feature's hook on `0x20a750` for every map: above `0x9000` slots the
array's bitmap moves to an `0x2000`-byte one covering `0xffff`. The Halo 1
converter refuses a level by the same rule (`hs_pool::limits`,
`VmLimits::admit_need`), so a converted level never reaches the refusal
at load.

## Host policies

These are not retail behaviour. Each reports a `Fault`, stops that thread and
leaves the others running:

- the frame stack, counted as `0x10` per frame plus the evaluator's
  cursor reservations, past `stack_bytes` (`StackOverflow`);
- more than `step_limit` dispatches in one execution (`StepLimit`);
- a full thread pool (`ThreadPoolFull`) when a console, value or command
  thread is asked for;
- null casts and null evaluators;
- argument type mismatches, which the guest would read as garbage;
- an initialiser that sleeps.

## Validation

`crates/formats/hs/tests/vm_disc.rs`, `#[ignore]`, reads `H2_DISC` (and optionally
`H2_XBE`, `H2_HS_TICKS`, `H2_HS_MAP`) and prints to stdout only. Each of the
30 maps runs under each of the three policies:

1. 3,000 ticks of `initialize` plus `update`;
2. every static and stub script called on a transient thread, with sleepers
   given 300 ticks per batch of 16;
3. every dormant script woken, then 3,000 more ticks.

Every map runs with no fault. The counts per builtin kind, the casts
performed and the share of scripts started are in
[notes/feature-engine.md](../../hooking/hooks/notes/feature-engine.md). Per-builtin lists are
printed by the test; they come from map tokens, so they are not reproduced
here.

The adapter differential in `crates/engine/sim-bridge/src/sim_native/hs_differential.rs`
runs the Rust VM with an invented script table for map initialisation and
12 ticks. It parks each engine call and runs its lifted evaluator through
`engine::hs_guest` on a second copy of the guest. Its threads, globals, dispatch counts and engine calls match
the lifted scheduler's run, and the mirrored records hold the lifted
scheduler's header words.

The disc differential in the same file (`#[ignore]`, `H2_DISC` and `H2_XBE`;
`H2_HS_TICKS`, `H2_HS_MAP`, `H2_HS_REPORT`) loads each disc map's scripts
into two copies of the guest after the string fixup. One runs the lifted
`0x002090a0` and `0x00209310`; the other runs `engine::hs_runtime::initialize`
and `engine::hs_update::run` themselves, with each parked evaluator running
lifted. It compares threads, globals (string cells by offset), dispatch and
builtin counts, and the mirrored record words after initialisation and
each tick.

Both guests hold an empty world with valid object, AI actor, squad,
squad-group and link pools and an empty object-name table.
The squad and group pools have the retail capacities of 335 and 100.
Scripts can index an empty row directly, so each link starts at
`NONE` to prevent a walk back to row zero. The scenario pointer
`0x004e0350` stays the scenario's own.

The report counts only maps that finish every requested tick as matches.
If an evaluator reaches beyond the empty world, the test checks that both
sides fault on the same tick and reports an early stop. A missing Rust
builtin (`hs builtin gap`) ends the map with a separate gap report.

A map whose script tables do not read from guest memory
(`engine::hs_runtime::read_tables`: for example a node table shorter than
the scripts reach, `node 0x... is out of bounds`), or whose scripts the
guest's arrays do not hold (`hs_runtime::guest_limits`, [Limits](#what-pins-each-limit-in-the-game)),
is a named gap, not a panic. `initialize` logs once, target `hs`, key `map-scripts-unread`, with
the scenario header's five `(count, address)` pairs (`header_summary`) and
the tag loader's state (`loader_summary`), and leaves scripts off as `dispose` does (`scripts_off`: the thread pool flag and
`hs_update::ENABLED` cleared, no VM held); the map loads without scripts.
The error shape is tested in `hs::tests`
(`a_node_table_shorter_than_the_graph_reads_as_out_of_bounds`) and the
off state in `hs_runtime/tests.rs`. The ignored disc test
`crates/formats/hs/tests/memory_disc.rs` reads every disc map's tables by
guest address (as `read_memory` does) and checks them equal to the file
reader's, every reached node of each (`03a_oldmombasa` among them) reads, and
a node past the table is an error.

The loader `0x1228f0` allocates the header's `+0x1c`
at the arena's low cursor (`[0x4e642c + 4 * [0x4e6420]]`), keeps that base
in `[0x5476fc]`, reads the index there, and takes the tag table from the
index's `+8` as the file holds it (`[0x4e3b44]`); the scenario pointer
`[0x4e0350]` is that table's entry for the scenario datum. Nothing is
relocated, so a base other than `0x80061000` means the tags are away from
their addresses and the scenario pointer is read from whatever lies at the
table's address. `loader_summary` names the header copy the loader read
(`0x547700`: name, `+0x10`, `+0x14`, `+0x18`, `+0x1c`), the base, whether it
is the tag base, the table and the slot (`[0x55aca8]`)
(`the_header_summary_says_where_the_loader_put_the_tags`).

The synthetic guest differential in
`crates/engine/sim-bridge/src/sim_native/hs_differential.rs` runs the
owner's lifted map initialiser and five updates on invented tables. Its
Rust arm receives the same ticks and engine query answers. It compares
salted thread slots, frame depth, wake state, globals, dispatch counts and
the ordered engine calls after initialisation and each tick.

The individual boundary tests exercise sparse slots, nested calls and external
global widths. The fixture data is independent of the executable used
for the lifted instructions.

## Not verified

Open items, in the order the game wiring needs them:

1. Verify the lifted differentials with the owner's XBE. Measure coverage
   on both census B levels, including sleeps, cutscenes, checkpoint
   restore and encounter transitions. Repeat the campaign runs with
   caches cold. Promotion requires matching thread and global state,
   engine effects and identical arena hashes on both architectures per
   the [verification ladder](../../engine/sim-rewrite.md#verification-ladder-every-phase-climbs-all-of-it).
2. Check checkpoint revert against the guest: the VM state after a revert
   matches the mirror the guest's pools hold, on both census B levels.
3. Resolve the `+0x1120` gate, the category-4/command-script path
   (`ai_command_scripts_initialize` `0x00257d00`), and the console path
   `0x002093d0` in full.
4. Move the remaining engine-facing builtins into `sim_script::natives` one
   family at a time, most-polled first (the static call counts over the
   campaign maps put the object-creation family and the `ai_`/`cs_`
   command families next), each with a case in the builtin differential.
