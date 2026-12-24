# HaloScript VM (`hs::vm`)

Status: Partly built. The Rust VM runs the loaded map's scripts: threads,
globals, scheduling, map initialisation and disposal are Rust. The game's
interpreter is `sim_script::ScriptRuntime` (`engine::hs_runtime` holds one
and keeps its hooks as thin adapters). Engine
builtins listed under [Builtins in Rust](#builtins-in-rust) run there (the
ported ones in `sim_script::natives`, over the area host traits); every
other retail one is a named panic. Only an evaluator a feature hooks or the
Halo 1 campaign rebinds runs in the guest through the guest adapter. The VM
and each body are checked against the lifted guest by test-only
differentials (see Validation). Campaign run parity and promotion are open.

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
  table `0x004de2d0`, index `0..0x280`). Any other source passes the handle
  unchanged;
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

`hs_update` (`0x00209310`) is Rust: tick phase 8 of the tick driver
(`crates/engine/engine/src/hs_update.rs`). The scheduler is the VM's
(`engine::hs_runtime::update`); the lifted execute `0x00209850` is not
called. [Guest adapter](#guest-adapter) says how the VM stands in the
running game.

| Step | What the update does |
|---|---|
| 1 | returns at once, with no tail call, if scripts are off (`[0x4f9388]` 0); else reads `game_time + 8` once |
| 2 | walks occupied slots in order with `data_next_index`, which re-reads the high-water mark |
| 3 | runs every thread that is not category 4 and has `0 <= wake <= now` |
| 4 | stops if the scheduler is disabled, then tail-calls `0x001deed0`, the object-list sweep: every list with no references (`+4` 0) is freed with its node chain (`0x2963b0`); Rust in `crates/engine/engine/src/hs_object_lists.rs` |

So a thread woken by an earlier slot runs in the same tick, and one woken by
a later slot runs on the next.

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

`engine::hs_runtime` holds the one runtime of the loaded map: a
`sim_script::ScriptRuntime` (`crates/engine/sim-script/src/runtime.rs`),
which wraps the `hs::vm::Vm`, owns the scripts section the world saves and
restores, and derefs to the VM for the host-control calls (threads, globals,
command threads, strings). Its `initialize`, `update` and `resume` commit
the section when a pass completes; the hooks in `hs_runtime.rs` (guest
mirror, string and global sync, console and command-thread entries) are the
adapters around it. The game's
`hs-runtime` feature (`extensions/game/src/hs_runtime.rs`) replaces the
new-map initialiser `0x002090a0`, so the guest never creates a thread:

| Event | What happens |
|---|---|
| Map load (`0x002090a0`, reached by `0x0020a750` after the string fixup) | The guest's thread records and cells sized for the map (`hs_pool::prepare`); the guest's own early outs and state (threads cleared, `[0x4f9388]` 1, `[0x4f938c]` -1); `Scenario::read_memory`, `Catalog::from_memory` and `VmImage::from_memory` read the loaded map's scripts, the builtin table and the evaluator shapes from guest memory; the limits are the guest arrays' ([Limits](#what-pins-each-limit-in-the-game)); a cell is created for each scenario global; `Vm::initialize`. A map whose scripts do not read or do not fit is refused by name (below). |
| Tick phase 8 | `hs_update::run`: scripts off returns; else the scheduler pass, then the object-list sweep. |
| Console evaluation with scripts off | The map's scripts load through the guest's new-map entry (so every hook on `0x002090a0` runs), the expression runs on a transient thread, and `hs_runtime::dispose` (`0x00209290`: thread flag cleared, global cells past the externals deleted, scripts off) ends it. |
| Each parked call | A hooked or rebound evaluator only (below): the VM's thread pool and scenario globals are written into the guest pools, the call frame is laid out, the guest evaluator runs, its answer is read back (above). |
| Segment end | The guest's thread records and global cells mirror the VM. |
| Segment start | Scenario globals are read back from the guest cells, so a store hook that changes a cell is seen. |
| Machine snapshot | The VM's `VmState` is a snapshot section; a load rebuilds the VM on the restored map's tables. |
| Checkpoint save | After each script step the VM's encoded state is the world's `hs` extension record (`sim_world::ext::HS`, `engine::hs_runtime::on_state`). `sim_bridge::sim_ext` copies the records into the slot the guest writes, `World::save` and film keyframes carry the record, and `lockstep::hash_sim` folds it into the arena hash. |
| Checkpoint revert | The extension records of the reverted slot come back, then the VM is rebuilt from the `hs` record on the restored map's tables (`game::hs_runtime`, after `sim-ext`'s observer). The guest's own pools hold the mirror the checkpoint copied. |
| [Paired campaign checkpoint](../../runtime/checkpoints.md#paired-campaign-checkpoints) | On a complete full restore the campaign hook checks the loaded arena against the supplied records, then imports the saved VM on the loaded map's tables. A standalone native save has no `hs` record. |

The VM's world queries run inside one `Cx::write` segment over guest memory
(`hs_runtime::GuestEngine`): game time, tick rate, the `+0x1120` gate,
the random seed `[[0x4e7408]]`, object type and name, new object lists
(`0x001ded60`, `0x001dedb0`) and their reference counts, external globals
(`0x0020a2e0`, `0x0020a490` by width through the variable table at
`0x00473468`), and the object marking a stored object global does. Retail
hooks on `0x0020a490` (`HS_GLOBAL_STORED`) run from the VM's write-back
through `hs_runtime::on_global_stored`.

A store hook can set a scalar result that the next expression reads in
the same tick. `GuestEngine::global_written` gives hooks a `StoreMemory`
view that mirrors writes to scenario value cells into the VM immediately.
A byte or short write keeps the high bits of the cell. This lets an AI
command query read its result before the segment ends.

`object_list_from_ai`
(`0x00272ea0`) walks the AI squad, squad-group, actor and member tables in
Rust (`hs_runtime/ai.rs`) and puts each actor's unit and linked object chain
in a new list. A string external global is the guest pointer
(`Engine::external_text`, `Engine::text_address`).

Custom-argument builtins (descriptor flag 2) evaluate their own arguments
and stay `UnsupportedCustom`.

### Builtins in Rust

The evaluators with a body are replaced, so the lift keeps their guest
callees only through `sim_script::natives::GUEST_CALLS`: every `SoundCall`
entry, `ThenIfZero` entry and pushed callback. The `hs-runtime` feature
declares them (`engine::hs_runtime::guest_calls`), and
`natives::tests::guest_calls` holds the lists to the bodies.

`GuestEngine::call` runs `hs_runtime::builtins::run` on the call's evaluator
address. A hit runs the body over guest memory inside the segment: no parked
pass, no mirror, no guest call. A body that needs the object delete
(`0xb8540`), which makes guest calls, stops at it (`Outcome::Delete`): the
adapter parks the pass, `hs_runtime::finish` runs `sim_objects::object_delete`
over the segment's `Cx`, forwarding the driver's entry `ebx` to the attachment
report (`0xbef30`), then runs the body again until it ends. Such a body
is a loop whose passes repeat idempotently up to the delete
(`cinematic_start`'s sweep).

A miss on a hooked or rebound evaluator
(`builtins::runs_in_guest`: the list under the ported table, and any
evaluator outside `0x0029ed00..0x002ae000`) parks and runs it in the guest.
Any other miss is a named gap (`builtins::gap`, `logging::gap!`): it logs
``hs builtin gap: `name` (index, evaluator) has no Rust body`` once, target
`gap`, and answers none for an object type and zero for any other, so the
script runs on. It never runs the lifted evaluator. `H2_GAPS=panic` (set by
`cargo xtask test`) makes it a panic. The gaps a map logs are the next ports.

The host builtins (`sun_set`, `sun_sweep`, `sun_strength`, `sun_reset`,
`time_of_day_set`, `time_of_day_speed`, `time_of_day_fade`, `time_of_day_get`, `cloud_cover_set`,
`cloud_cover_fade`;
[haloscript.md](haloscript.md#host-builtins)) have no evaluator. The runtime
binds them as `sim_script::Native`s by builtin name
(`engine::hs_runtime::render_calls::natives`); `Vm::binding` answers
`Override` for a bound host builtin and `Null` for an unbound one.

A body answers the value the evaluator hands to its return cast, at the
descriptor's return type, and the VM casts it as the guest does. The key is
the evaluator address, so builtins that share one (`object_get_health` and
`unit_get_health`) share a body.

Every body is a ported one: `sim_script::natives::{object, unit, ai, camera, campaign,
cinematic, sound, game, player, volume}`, one function per evaluator in a
`SPECS` table, reaching the world through the area's host trait (`GameHost`,
`ObjectHost`, ...), which `engine::hs_runtime::host::GuestHost` implements
over guest memory. The guest-pool walks no store has a typed API for yet
sit beside the host: `hs_runtime/ai.rs` (the squad, group and actor walks)
and `hs_runtime/builtins.rs` (the trigger-volume test and object positions).

Ported evaluators (each read against `h2 disasm`):

| Area | Evaluators | Builtins |
|---|---|---|
| `object` | `0x2a1010`, `0x2a1060` | `list_get`, `list_count` |
| | `0x2a1a20`, `0x2a1a90` | `object_get_health`, `unit_get_health`, `object_get_shield`, `unit_get_shield` |
| | `0x2a4850`, `0x2a4910` | `device_get_position`, `device_group_get` |
| | `0x2a1bd0`, `0x2a1850`, `0x2a1f90`, `0x2a1e20` | `object_get_parent`, `object_set_phantom_power`, `object_cannot_die`, `object_set_deleted_when_deactivated` |
| | `0x2a2580`, `0x2a2660` | `object_set_shield` (the fraction clamped to 0..1, a NaN kept, times the body's full shield), `object_set_shield_stun_infinite` |
| | `0x2a2140`, `0x2a21e0`, `0x2a2230` | object flag bits 19, 21, 24 (`+4`) set from a boolean (callees `0xbbf40`, `0xbc150`, `0xbbf80`) |
| | `0x2a1920`, `0x2a19a0`, `0x2a1b50` | the byte `+0x19` bits 1 and 0, the byte `+0xc0` bit 7 (which a true argument clears) |
| | `0x2a1610` | `object_hide` (`0xb9c60`: body flag bit 0, the attachment refresh `0xbef30`, the light unlink `0xc3220`, the object lights `0xc1720` and the prediction record `0xb8b70` in Rust (`hs_runtime/host/unit_lists.rs`); the light link `0xc2d00` is the typed kernel `sim_objects::light_link`, its callees guest calls; an unhide that links lights parks the pass and the driver links them in walk order, then records the prediction (`hs_runtime/light_link.rs`, `Outcome::Relink`)) |
| | `0x2a20c0`, `0x2a2100` | `object_cannot_take_damage`, `object_can_take_damage` (`0xd87e0`: bit 7 of the word `+0x10a` over the list, then the children with flag bit 26) |
| | `0x2a2610` | `object_set_shield_stun` (the tick rate times the real, `fistp`, clamped to 0..0x7ffe) |
| | `0x2a1b00` | `object_scripting_set_shield_effect` (callee `0x10ad90`: an amount and seconds both equal to 0 clear the effect, bit 3 of `+0x10b`, the reals `+0xf4` and `+0xfc`, the ticks byte `+0x108` back to `0xff`; otherwise the seconds become ticks, `fistp` capped at 0x7f and stored as a byte, the step is the stored start to the amount over the ticks as a signed byte, or with no ticks the start is the amount) |
| | `0x2a1770`, `0x2a17c0` | `object_clear_function_variable`, `object_clear_all_function_variables` (leaves `0x10aca0`, `0x10ace0`: typed over `function_variables::FunctionVariableHost::free_function_variables`, one host call that frees an owner's slots (those of a name for the single clear) in the 32-slot table at `[0x5107f4]`, whose layout `host/function_variables.rs` writes once for these and for the start leaf `0x10ab80`; a slot freed to `u32::MAX`; the all form tests bit 1 of byte `+0xc1` first and clears it) |
| | `0x2a1e80` | `object_model_target_destroyed` (leaf `0xd88f0` counted as a signed short, true above 0; `0x2a1ee0` is the same leaf as a generated shell) |
| | `0x2a4780`, `0x2a46b0`, `0x2a4a20` | the device float `+0x134`, device word `+0x1cc` bits 4 and 2 (checked, type mask `0x80`) |
| | `0x2a2820` | `objects_distance_to_object` (`0x29fad0` over the position `0xb9dd0`) |
| `unit` | `0x2a3ce0` | `unit_in_vehicle` |
| | `0x2a41a0` | `unit_set_seat` (unless none: the string id stored at `+0x2c` past the signed offset the unchecked body's `+0x33e` short holds) |
| | `0x2a3ca0` | `unit_enable_eye_tracking` (callee `0x1130a0`: bit 24 of `+0x134`, cleared whatever the byte when either eye bone byte `+0x1f6`, `+0x1f7` is `0xff`; no none test) |
| | `0x2aa4c0` | `vehicle_count_bipeds_killed` (the long at `+0x3ac`, 0 for none) |
| | `0x2a58a0` | `ai_scripting_is_attacking` (retail answers false without reading the AI) |
| | `0x2a3970`, `0x2a39c0`, `0x2a3a80`, `0x2a3890`, `0x2a3e10` | unit flag bits 11, 12 (cleared by a true argument), 31, 1 and (checked, mask 3) 17 of `+0x134` |
| | `0x2a3910`, `0x2a4270`, `0x2a42c0` | checked unit reads of `+0x138` (short), `+0x248`, `+0x24c`; -1 for none |
| | `0x2a4380`, `0x2a43e0` | whether a unit holds an item of a definition (`0x0cd5c0`, the four words at `+0x218`; `0x11a4d0`, the two hand slots) |
| | `0x2a9040`..`0x2a93d0` (eleven) | held-bit tests of the action block (`+4`): bits 1, 7..13, 18, 19, and `0x2a91c0` which also asks bit 0 |
| | `0x2a8e90`, `0x2a8f80`, `0x2a8fa0` | the action block's four player slots reset; whether any player's unit holds 1.0 at `+0x264` or `+0x2b0` |
| | `0x2a8ee0`, `0x2a8f30`, `0x2a8fc0` | `player_enable_input`, `player_disable_movement`, `player_camera_control` |
| | `0x2a9020`..`0x2a9550` | the `player_action_test_*` family: reset, the held-bit tests, accept and cancel (which also ask), the look begins and end |
| | `0x2aa7a0`, `0x2aa840` | `hud_show_training_text`, `hud_enable_training` |
| `ai` | `0x2a4dc0` | `ai_dialogue_enable` |
| | `0x2a4e10` | `ai_get_object`, `ai_get_unit` (`0x00272d90` and `0x00272e20`) |
| | `0x2a5940`, `0x2a5ad0`, `0x2a5a10` | `ai_living_count`, `ai_nonswarm_count`, `ai_strength` (`0x00273f30`, `AiHost::ai_counts`) |
| | `0x2a5b30` | `ai_actors` (`0x00272ea0`'s walk, then `ObjectHost::new_list`) |
| | `0x2a5d70`, `0x2a5db0` | `ai_vehicle_get`, `ai_vehicle_get_from_starting_location` (`0x00275e20`, `0x00272c90`) |
| | `0x2a5cb0` | the reference to a biped's or vehicle's actor (`0x00272ff0`) |
| `player` | `0x2a0d10` | `players` (the units, then `0x001ded60` and `0x001dedb0`) |
| `volume` | `0x2a0e40`, `0x2a0ec0`, `0x2a0f20` | `volume_test_object`, `volume_test_objects`, `volume_test_objects_all` (`0x11c470` over the volume's world matrix `0x11c380`: the axes `0x1420f0`, the marker node `0x16da90`, the composition `0x142a60`; the list walk `0x29f6c0`) |
| `hud_timer` | `0x2aaee0`..`0x2ab0a0` | `hud_set_timer_time`, `hud_set_timer_warning_time`, `hud_set_timer_position`, `show_hud_timer`, `pause_hud_timer`, `hud_get_timer_ticks` share the HUD countdown at `[0x5023f4] + 0x1398`. The clock stores simulation ticks. Scripts read a signed short at 30 Hz, zero when hidden. |
| `camera` | `0x2a8b80` | `camera_set_first_person` enables mode 4 for the full unit datum. A missing unit leaves the view unchanged. |
| `camera` | `0x2a8bd0` | `camera_time` (the clock times the tick length times 30, `fistp`, low short) |
| | `0x2a8dc0`, `0x2a8e70`, `0x2a2f50` | `pvs_set_object`, `pvs_clear`, `texture_camera_off` |
| | `0x2ab400`, `0x2ab3b0`, `0x2ac620` | `cinematic_set_far_clip_distance` (settings `+0x194`), `cinematic_set_near_clip_distance` (`+0x190`; both skipped without settings), `rasterizer_bloom_override` |
| `cinematic` | `0x2a9740`, `0x2a9760`, `0x2a9780`, `0x2a97a0`, `0x2a9810`, `0x2ac3e0` | `cinematic_start` (`0x13bff0`: scene, input, dialogue and cinematic bytes, the projectile sweep `0xf8190`, render and game bytes, ambience on, shadows off; the sweep's delete `0xb8540` is `sim_objects::object_delete`, run between segments: the body stops at it, `engine::hs_runtime::finish` deletes the object over the segment's `Cx` (`hs_runtime/delete.rs`) and resumes the scan at the following slot, even if the deleted object remains allocated until the tick ends), `cinematic_stop` (`0x13ca80`: the reverse, with the camera settings reset and the camera clock words zeroed), `cinematic_skip_start_internal`, `cinematic_skip_stop_internal`, `cinematic_show_letterbox_immediate`, `cinematic_outro_start` |
| | `0x2aa590` | `hud_cinematic_fade` (`0x13b306`: the HUD fade block `[0x510c4c]`, the step over the seconds in ticks) |
| | `0x2a2e00` | `recording_kill` uses `engine::tick_phases::recording_playback::kill` to scan the live slots at `[0x4f5724]` in the order of `0x1fb760`. The first full unit match gets bits 0 and 1 set in byte `+0xa`. The playback phase owns cleanup. |
| `calls` | `0x2a1170`, `0x2a1340`..`0x2a1590` (the object creates and destroys), `0x2a12f0`, `0x2a26c0`, `0x2a2400`, `0x2ac4b0`, `0x2ac500`, `0x2a8c20`, `0x2a3c30`, `0x2a3070`, `0x2a3110`, `0x2a54f0` | `object_create` (`0xbb670(name, 0)`, none skipped), `object_set_permutation` (`0xba410`), `object_type_predict` (`0x16e5e0` over the tag data `+0xb4`, `edi` 2), `predict_model_section` (`0x16e330`), `predict_structure_section` (`0x16e510`, `cx` the BSP short), `camera_set_field_of_view` (`0x16c740`), `unit_set_emotional_state` (`0x10e9a0`, the ticks times `[0x45dc6c]`), `scenery_animation_start_relative` and `scenery_animation_start_at_frame` (`0x10a660`, the latter with an unsigned 16-bit frame and no relative object), `ai_allegiance` (`0x2742f0`, `ax` the second team and `cx` the first, both short; it appends to the allegiance list at `[0x4f55ec]` and `ai_allegiance_remove` and `ai_allegiance_broken` stay on the guest, hooked), `effect_new_on_object_marker` (`0x2a0650`), the object creates and destroys (`0xbb670`, `0x29fd80`, `0x29fe10`, `object_destroy` as `0xbeb30` then `0xb8540` when its `al` is 0, the `*_containing` ones `0x29ff60`, which is retail's own loop over the scenario's object names): each is one guest call, a `SoundCall` run between segments (`hs_runtime/sound.rs`) |
| `calls` | `0x2a12f0`, `0x2a26c0`, `0x2a2400`, `0x2ac4b0`, `0x2ac500`, `0x2a8c20`, `0x2a3c30`, `0x2a3070`, `0x2a3110`, `0x2a54f0` | `object_create` (`0xbb670(name, 0)`, none skipped), `object_set_permutation` (`0xba410`), `object_type_predict` (`0x16e5e0` over the tag data `+0xb4`, `edi` 2), `predict_model_section` (`0x16e330`), `predict_structure_section` (`0x16e510`, `cx` the BSP short), `camera_set_field_of_view` (`0x16c740`), `unit_set_emotional_state` (`0x10e9a0`, the ticks times `[0x45dc6c]`), `scenery_animation_start_relative` and `scenery_animation_start_at_frame` (`0x10a660`, the latter with an unsigned 16-bit frame and no relative object), `ai_allegiance` (`0x2742f0`, `ax` the second team and `cx` the first, both short; it appends to the allegiance list at `[0x4f55ec]` and `ai_allegiance_remove` and `ai_allegiance_broken` stay on the guest, hooked): each is one guest call, a `SoundCall` run between segments (`hs_runtime/sound.rs`) |
| `cinematic_calls` | `0x2a8a00`, `0x2a8a50`, `0x2a8aa0`, `0x2a8af0`, `0x2a8b40`, `0x2a8c70`, `0x2a8cc0`, `0x2a9640`, `0x2a9870`, `0x2a98c0`, `0x2a9960`, `0x2a99b0`, `0x2a99d0`, `0x2ab210`, `0x2ab4e0`, `0x2ab620` | the camera set/animation calls (`0x16c2f0`, `0x16bf70`, `0x16c110`, `0x16c0b0`, `0x16c4f0`, `0x16c5f0`), `fade_in` (`0x154220`, `xmm0` the red), `cinematic_set_title[_delayed]` (`0x13c1e0`), `cinematic_subtitle` (`0x13cb50`), the depth of field (`0x1fc30`) and three more leaf calls; `0x2ab130` and `0x2ab6c0`, the stubs unimplemented slots share, have no body: the Halo 1 campaign hooks both, so they run in the guest and the lift keeps them. Each is a `SoundCall` (now with XMM singles) |
| `hand_calls` | `0x2a1120`, `0x2a1cc0`, `0x2a1f40`, `0x2a2530`, `0x2a2870`, `0x2a2f80`, `0x2a3320`, `0x2a3390`, `0x2a3450`, `0x2a3740`, `0x2a3b70`, `0x2a3f60`, `0x2a4230`, `0x2a4570`, `0x2a5080`, `0x2a54a0`, `0x2a5cf0`, `0x2a5f10`, `0x2a5f60`, `0x2a63e0`, `0x2a6440`, `0x2a64a0`, `0x2a6530`, `0x2a65a0`, `0x2a8e30`, `0x2aa520`, `0x2aae20`, `0x2ab8c0`, `0x2ac2f0` | the one-call builtins the generator refuses, each a `SoundCall` with its branch in Rust: `object_set_facing` (`object_teleport`'s leaf `0x29ffb0` with the words 0 and 1), `unit_set_emotion` (`0x10e9f0`, none skipped, 1.0 on the stack and in `xmm0`), `vehicle_riders` (`0x11b040`, answers the leaf's list), `unit_suspended` (`0x11a770`: the unit in `eax`, the boolean byte on the stack), `object_pvs_set_camera` (`0x138a40`, the word in `ax`), `hud_clear_messages` (`0x24cdaf`), `effect_new`, `objects_detach` (the child's parent word `+0x14` must be the first handle), `object_damage_damage_section`, `objects_distance_to_flag` (answers the leaf's `xmm0`, `SoundThen::Xmm0`), `render_lights_enable_cinematic_shadow`, `unit_kill` and `unit_kill_silent` (the body byte `+0x10a` bit `0x20` or `0x40`, then the wake `0xb7360`), `unit_get_custom_animation_time` (`max(fistp(xmm0 * [0x45dcfc]) - 2, 0)` as a short, `AnimationFrames`), `unit_custom_animation_at_frame` (`0x11b4a0`: the graph and frame word on the stack, the unit in `edx`, the name in `ecx`, the boolean's byte over the graph's `al`; answers `al`), `unit_set_maximum_vitality` (skipped when the body byte `+0x10a` has bit 2; the leaf `0xd5c90` takes pointers to two reals, which the call keeps as `locals` and `refs`), `ai_place_in_vehicle`, `ai_migrate` (skipped when the second cell has a top bit), `ai_trigger_test`, `ai_vehicle_enter(_immediate)`, `ai_play_line*` (the leaf's short as a real, `ShortReal`; `0x2a64a0` reads the seconds the leaf wrote to a local, `LineTime`), both `ai_scene`s (`0x291b40`, a none first cell answers 0), `biped_ragdoll` (a live biped: bytes `+0x10a` bit `0x40`, long `+0x134` bit `0x8000000`, then `0xb7360`), `play_credits` (`0x223aa8` over a `0x100`-byte local, then `0x156090` when its `al` is set, `ThenIfSet`), `set_global_sound_environment` (six cells to the sound globals `+0x228`, then `0x220fd0(eax block)`) |
| `world` | `0x2ab270` | `cinematic_screen_effect_set_crossfade` (the screen effect block `[0x5093e0]`: `+0x170` 1, `+0x174` the real `[0x45dbc0]`, `+0x178` the double `[0x4858a0]` as a single, `+0x17c` that double plus the argument as a single; the sum is a double, where the x87 sums at its precision control) |
| `guest_calls` | 85 evaluators, the table `guest_calls::EVALUATORS` | generated (see "The generator"): the one-call builtins whose leaf has no Rust port, each a `SoundCall` into the retail leaf: `object_teleport`, `objects_attach`, `object_set_scale`, `damage_new`, `unit_set_current_vitality`, `ai_kill`, `ai_vehicle_exit`, `cs_run_command_script`, `cs_aim_object`, `objectives_show_up_to`, `interpolator_start`, the recordings (`recording_play`, `_and_delete`, `_and_hover` into `0x1fb360` with the flag 0, 8 or `0x10`; `recording_time` into `0x1fb4c0`), `unit_enter_vehicle` (`0x11ade0`), `unit_close` (`0x11a910`), `vehicle_hover` (`0xf0fd0`), `object_beautify` (`0xbc100`), `scenery_animation_start` (`0x10a660`), `game_all_quiet` (`0x225fe0`), `hud_set_help_text` and `hud_set_objective_text` (`0x24c831`, `0x24c878`) and the rest |
| `sound` | `0x2ac9f0` | `sound_suppress_ambience_update_on_revert` |
| `game` | `0x2a8d30`, `0x2a8d70` | `game_difficulty_get`, `game_difficulty_get_real` |
| | `0x2a9580` | `switch_bsp_by_name` (`0x12b850`: the request word `0x547f78` and pending byte `0x547f73`; the campaign's player notice follows in `hs_runtime/host/bsp_notice.rs`: `0x24cdaf` frees the HUD messages, `0x1a0180`/`0x1a0350`/`0x140440` look up string `0xf0006a3` (cancel) or `0x110006a2` (request) in the HUD `unic`, `0x24ccdb`/`0x24cbee` insert it for the first local user; a language not yet chosen is a named gap) |
| | `0x2a95c0`, `0x2a9a30`, `0x2a9a70` | `structure_bsp_index`, `game_is_cooperative`, `game_is_playtest` |
| | `0x2a9a10`, `0x2a9aa0` | `game_revert`, `game_can_use_flashlights` |
| | `0x2a2060`, `0x2a2080`, `0x2a37f0`, `0x2a3840`, `0x2a4660`, `0x2a2ea0` | the scene block bytes (`[0x4de2f4]` `+1`/`+2`, `+0x80`, `+0x81`, `+0x82` set when the argument is 0) and the flashlight mode byte |
| | `0x2a9c30`, `0x2a9c90`, `0x2a9cd0`, `0x2ac3a0`, `0x2a9c70` | `game_save`, `game_save_no_timeout`, `game_save_immediate`, `game_save_cinematic_skip` (each taken only when the level word is below its level), `game_save_cancel` |
| | `0x2a9d10`, `0x2a9d40` | `game_saving`, `game_reverted` |
| | `0x2ab7a0`, `0x2ab810` | `objectives_clear`, `objectives_finish_up_to` |
| `world` | `0x2a2c70`, `0x2a2cb0`, `0x2a9910`, `0x2a9bd0`, `0x2aa700`, `0x2aa770` | `breakable_surfaces_enable` (the byte at `[0x4ed280]`), `breakable_surfaces_reset` (`0x1080` words and one byte of -1 over it), `cinematic_suppress_bsp_object_creation` (cinematic block byte `+7`), `game_safe_to_speak` (false while a projectile lives, the object walk `0xfa9a0` over mask `1 << 5`, or while the player-control byte `+5` is set), `enable_hud_help_flash` (the flash block `[0x5023f4]`: byte `+0x1384`, the start tick `+0x1380` stamped when it turns on from off), `hud_help_flash_restart` (stamped again while on) |
| `world` | `0x2a0d70`, `0x2a2320`, `0x2a2b30`, `0x2a2b80`, `0x2a2be0` | `kill_volume_disable` (the kill index's bit in the set at `[0x51e9c8]`), `cinematic_lighting_set_ambient_light`, `physics_set_gravity` (times `0x40857af5`), `physics_set_velocity_frame`, `physics_disable_character_ground_adhesion_forces` (seconds clamped to 0..5, a NaN kept, times the rate, `fistp`, plus the tick) |
| | `0x2a9690`, `0x2a97c0`, `0x2aa7f0` | `fade_out` (the count short times 1/30 times the rate, `fistp`, low word, over the fade block `[0x510c5c]`), `cinematic_show_letterbox`, `hud_set_training_text` |
| | `0x2aa5e0`, `0x2aa640` | `show_hud` (the byte at `[0x510c4c] + 0x1d2`), `show_hud_help_text` (the byte at `[0x510c98] + 1`); each answers its boolean |
| | `0x2aac10`, `0x2aac70`, `0x2aace0`, `0x2aad30`, `0x2aadb0` | `player_effect_set_max_translation` (three reals at `[0x510c5c] + 8`), `player_effect_set_max_rotation` (times pi/180), `player_effect_set_max_rumble`, `player_effect_start`, `player_effect_stop` |
| | `0x2ab1a0`, `0x2ab370` | `cinematic_screen_effect_start` (the `0xac`-byte clear when reset or `+0xad` is clear), `cinematic_screen_effect_stop` (`0x3fc` bytes cleared) |
| | `0x2ac270`, `0x2ac400`, `0x2ac700`, `0x2ac750`, `0x2ac9d0`, `0x2aca10`, `0x2aca30` | `ice_cream_flavor_available`, `cinematic_enable_ambience_details`, `rasterizer_bloom_override_threshold`, `rasterizer_bloom_override_brightness`, `cache_block_for_one_frame`, `cinematic_lightmap_shadow_disable`, `cinematic_lightmap_shadow_enable` |
| `cs` | `0x2a7240` | `cs_moving` (the actor record's byte `+0x50c` and word `+0x504`) |
| | `0x2a7ee0`, `0x2a8830` | `cs_crouch2` (the crouch byte `+0x5c`, and for seconds above 1e-4 the rate `+0x60` as one over them), `cs_set_style` (the style handle `+0x88` and its set byte `+0x86`) |
| | `0x2a7e80`, `0x2a83b0`, `0x2a8410`, `0x2a84c0`, `0x2a8520`, `0x2a8580`, `0x2a85e0`, `0x2a8640`, `0x2a86b0`, `0x2a8710`, `0x2a8770`, `0x2a87d0`, `0x2a88a0`, `0x2a8910` | the `cs_` flag setters: one field of the current command script's record (index `[0x502410]`, `0xd4` bytes in `[0x502408]`'s data), skipped with none current (`cs_crouch`, `cs_ignore_obstacles`, `cs_turn_sharpness`, `cs_vehicle_boost`, `cs_abort_on_alert`, `cs_abort_on_damage`, `cs_abort_on_combat_status`, `cs_enable_targeting`, `cs_enable_looking`, `cs_enable_moving`, `cs_enable_dialogue`, `cs_suppress_dialogue_global`, `cs_force_combat_status`, `cs_enable_pathfinding_failsafe`) |
| `cs_commands` | 39 evaluators, `0x2a6920`..`0x2a8370` (the table `TABLE` of `natives/tests/cs_commands.rs`) | the `cs_` builtins that give the running command script its next command, in three shapes. Atom: the record's kind word `+4` then its cells (`+0x28`, `+0x2c`, a real at `+8`, `+0xc`, a word at `+6`) for `cs_go_to` (kind 1, `0x2a6e90` and `0x2a6f20` with the real), `cs_go_by` (2, `0x2a6fb0`, and `0x2a7040` with the real), `cs_go_to_and_face` (3), `cs_go_to_vehicle` (6), `cs_jump` (7), `cs_jump_to_point` (8), `cs_die` (kind `0xd`, evaluator `0x2a7d70`, the low word of its argument at `+6`), `cs_set_behavior` (`0xe`), `cs_fly_to` (`0xf`), `cs_fly_by` (`0x10`), `cs_fly_to_and_face` (`0x11`), `cs_start_to` (`0x13`), `cs_grenade` (5) and `cs_deploy_turret` (`0x15`), each skipped with none current, and `0x2a7f60` (builtins 420 and 424, whose names exist only in map tokens), which stores nothing and only parks. Guest call: the AI's entry as a `SoundCall` (`cs_switch` `0x2768d0`, `cs_go_to_nearest` `0x2769d0`, `cs_move_in_direction` `0x277120`, `cs_pause` `0x277250`, `cs_custom_animation` `0x2772b0`, `cs_play_line` `0x291ea0` over the actor and script words, `cs_teleport` `0x2773d0`, `cs_approach` and `cs_start_approach` `0x276b40`/`0x276c00`, the player forms `0x276cc0`/`0x276d50`, `cs_approach_stop` `0x259e70`, and the faces `cs_face`, `cs_face_player`, `cs_face_object` `0x276f80`/`0x276fd0`/`0x277060`, which set the flag bytes `+0x50`, `+0x51` after the call when the boolean is on, `SoundThen::ScriptBytes`). Field: `cs_look`, `cs_look_object` (the flag byte `+0x46`, and when on the kind word `+0x48` and handle `+0x4c`), `cs_shoot` (`+0x45`), `cs_vehicle_speed` (the flag `+0x64` and real `+0x68`, set when the speed is above `[0x45dbd8]`). All but the fields and `cs_teleport` and the faces then park the calling thread: `[[0x4f9384] + 0x44] + 0x418 * thread + 8 = -3` after the answer, even with no script current (`CommandScriptHost::park_thread`; the adapter keeps the thread in `builtins::PARKED` and the VM stores the wake after the call returns, `Engine::thread_wake`, `Vm::apply_wake`). The context words `[0x50240c]` (actor) and `[0x502410]` (script) are set by the command script update `0x258880` around its run of the script's thread (`0x209580`) and cleared after, so they hold on that thread only |
| `campaign` | `0x2aa890`, `0x2aa8d0` | `player_training_activate_flashlight`, `player_training_activate_stealth` (`0x1e7800`, `0x1e7960`: each local player slot that holds a player whose profile word is not -1 gets bit 0 or 2 set in its profile's byte `+0x194`) |
| | `0x2a9400`, `0x2a9430` | `player0_looking_up`, `player0_looking_down` (the pitch `0x187f30`, `fpatan(z, fsqrt(x*x + y*y))` over the first player's unit body `+0x18c`, against the threshold global `[0x54e880]` (15 degrees, 0.2618 rad: `0x3777d0` copies `[0x45dcdc]` at start-up); down compares `0 - pitch`) |
| | `0x2a6200`, `0x2a6270` | `flock_start`, `flock_stop` (`0x2958a0` finds the used flock whose definition name matches; its byte `+0xe` is set or cleared; answers whether one was found) |
| | `0x2a36e0` | `custom_animation_list` (`0x11a9a0`) submits one chain to the animation driver. It checks each handle immediately before use, skips stale handles and non-units, and stops on the first failed start. Empty lists succeed. |
| | `0x2a37a0` | `unit_is_playing_custom_animation` checks the live unit channel through `0x11b930`. A missing unit, graph or animation returns false. |
| | `0x2a3600`, `0x2a3670`, `0x2a3db0` | `custom_animation_relative`, `custom_animation_relative_loop` (the leaf `0x11b520` with the relative object as its `all` word), `vehicle_test_seat` (`0x11ab60`: the unit's parent and seat word against the vehicle's seats, `0xc8a40`) |

An evaluator a feature hooks or the Halo 1 campaign rebinds to its own
meaning has no body, and stays on the guest (it parks) (`0x2a3200`, `0x2a3a10`, `0x2a4310`, `0x2a4d00`,
`0x2a4d40`, `0x2a4d70`, `0x2a4f20`, `0x2a4fd0`, `0x2a5010`, `0x2a53b0`,
`0x2a5540`, `0x2a55f0`, `0x2a5760`, `0x2a57b0`, `0x2a5850`, `0x2a59a0`,
`0x2a5b70`, `0x2a5d50`, `0x2a5ec0`, `0x2a9340`, `0x2a9370`, `0x2ab130`,
`0x2ab760`, `0x2ac600` and the entries in `points.rs`'s `HS_*`; `0x2a5210`,
`0x2a5850`, `0x2a5c10` and `0x2ab6c0` among them), and `0x2a8370` (`cs_approach_stop`, which
after its call stores -3 in the calling thread's wait word, out of a body's reach). A Rust
body there would bypass the hook, because the VM reaches the body before the evaluator.

The evaluators with a Rust body are marked `replaces_guest` by the
`hs-runtime` feature (`extensions/game/src/hs_runtime.rs`), so the lift may
leave them out (docs/recompiler/emit/lift-pruning.md).

What is a named panic, by what it waits for. Each call has a lifted callee
and no Rust owner of what it changes; none is routed back to the lifted
evaluator.

| Builtins | Callee they make | Waits for |
|---|---|---|
| `object_create*`, `object_destroy*` (`0xbb670`, `0x29fd80`, `0x29ff60`, `0xbeb30` and `0xb8540`, `0x29fe10`), `object_hide`, `object_set_function_variable`, `object_dynamic_simulation_disable`, `objects_attach`, `objects_detach`, `object_at_marker`, `object_set_scale`, `object_set_velocity`, `object_teleport`, `object_set_permutation`, `object_set_region_state`, `object_model_targets_destroyed`, `object_damage_damage_section`, `object_can_take_damage`, `object_cannot_take_damage`, `objects_predict*`, `object_type_predict*`, `objects_can_see_*`, `objects_distance_to_flag`, `list_count_not_dead`, `volume_return_objects*`, `volume_teleport_players_not_inside`, `kill_volume_enable` | the object system's create, delete, attach, marker and damage entries | `sim-objects`' typed create, delete and edit API (its tables hold records; the entries are still called as guest functions) |
| `unit_kill*`, `biped_ragdoll`, `unit_set_active_camo`, `unit_is_emitting`, `unit_set_emotional_state`, `unit_exit_vehicle`, `unit_*_vitality`, `units_set_*_vitality`, `unit_doesnt_drop_items`, `unit_impervious`, `unit_add_equipment`, `weapon_hold_trigger`, `custom_animation*`, `unit_*custom_animation*`, `vehicle_test_seat*`, `vehicle_load_magic`, `vehicle_unload`, `scenery_animation_start_*`, `scenery_get_animation_time`, `device_set_*`, `device_group_set*`, `device_operates_automatically_set`, `device_closes_automatically_set`, `device_animate_*`, `device_group_change_only_once_more_set` | the unit, vehicle, device and animation entries (`0xb7360`, `0x11a220`..`0x11b2b0`, `0x107140`..`0x108670`, `0x10a460`) | `sim-objects` unit and device kinds, `sim-anim` |
| `ai_*` (the placement, kill, erase, orders, allegiance, vehicle, scene and play-line entries `0x2730c0`..`0x276160`, `0x291b40`..`0x292080`), `flock_*`, `cs_run_command_script`, `cs_queue_command_script`, `cs_stack_command_script`, `cs_command_script_*`, `cs_aim*`, `cs_shoot*`, `cs_movement_mode` | actors, squads, orders and command scripts | `sim-ai` entry points (the crate holds the records, not these entries) |
| `sound_impulse_*`, `sound_looping_*`, `sound_class_*` (the evaluators `0x2a9d70`..`0x2aa3f0`) | Rust bodies in `sim_script::natives::sound`: one `SoundCall` each into the script-line functions `0x189a50`, `0x189b20`, `0x189cd0`, `0x18a1c0`..`0x18a530`, `0x18d1c0`, `0x221a20`, `0x225ef0`, run between segments (`engine::hs_runtime::sound`; those functions are still guest code that calls the sound table's Rust entries); the class gain targets `0x221980` and `0x2197f0` are Rust (`tick_phases::sound_classes`) | `sim-sound` start and class entries |
| `set_global_sound_environment` (the body is `hand_calls`; its leaf stays lifted) | `0x220fd0` | `sim-sound` environment entry |
| `cinematic_set_title`, `cinematic_subtitle`, `cinematic_clone_players_weapon`, `cinematic_lighting_set_primary_light`, `cinematic_lighting_set_secondary_light`, `cinematic_screen_effect_set_depth_of_field`, `cinematic_screen_effect_set_crossfade` (an x87 double constant), `hud_cinematic_fade`, `camera_control`, `camera_set*`, `camera_predict_*`, `camera_set_field_of_view`, `fade_in`, `switch_bsp*`, `game_won`, `game_safe_to_save`, `bink_time`, `interpolator_start`, `weather_*`, `damage_new`, `damage_object`, `damage_players`, `controller_*_look_invert`, `player0_looking_*`, `player_training_activate_*`, `*_team_nav_point_*`, `objectives_show_up_to`, `ice_cream_flavor_stock`, `predict_*_section`, `texture_camera_set_object_marker`, `render_lights_enable_cinematic_shadow`, `physics_*` not above | the cinematic, camera, effect, HUD and cache systems | their typed entry points |

The console, debug-print and debug-draw builtins are not ported
(docs/engine/sim-bridge/lifted-to-rust-map.md, "HaloScript").

`sim_bridge::sim_native::hs_differential::builtins` runs each body against
its lifted evaluator on two copies of one populated world and compares the
value at its width and every byte of the object, list, node, player and
world pools, the blocks the ported bodies reach through pointer globals
(seeded with a pattern so a store or a cleared bit shows), the game and AI
globals blocks and the image globals the save, revert and texture-camera
bodies write. Stateful builtins run in the order that takes and refuses each
branch. `sim_script::natives` has its own unit tests over an in-memory host
(`natives/tests.rs`).

### The generator

`cargo xtask gen hs-gen` reads each gap evaluator's disassembly, the parameter
and return types from `FUNCTION_TABLE`, and the builtin names from the maps.
It distinguishes a single leaf call after unpacking from stores, branches,
SSE comparisons and multiple calls.

The call target selects a port in `engine/src/hs_runtime/host/leaves.rs`.
For example, the doc block immediately above `pub fn leaf_device_set_power`
starts with `` /// HS leaf `0x00107190(value, device)` ``. The key is the
eight-digit lowercase retail address. The generator rejects missing or malformed declarations,
duplicate addresses and duplicate Rust names.

Evaluators that call the same
address share a host method. For example, `custom_animation` and
`custom_animation_loop` pass different loop flags to
`leaf_unit_start_user_animation_private` (`0x0011b520`).

For each ported evaluator, `--emit` writes the `Spec` and body
(`sim_script::natives::generated`), the `GeneratedHost` impl over guest memory
(`hs_runtime/host/generated.rs`) and the argument sets of the differential
(`hs_differential/builtins/generated_cases.rs`: none, valid and stale
handles, extreme reals, both booleans). A generated body that does not match
its lifted evaluator in `hs_builtin` can be excluded with `--drop 0xADDR`.
`cargo xtask gen hs-gen --emit --eval 0xADDR=name` adds evaluators the census does
not reach. It needs `h2` on `PATH`, `$H2_XBE` (the disc's `default.xbe`) and the
gap list from `cargo xtask gen crash-census` (`crates/tools/xtask/src/generators/`).

An evaluator that branches on the current command script, stores several fields or parks its thread is hand-ported (`sim_script::natives::cs_commands`, the `cs_` commands above); the generator lists it under `hand-port:` and leaves it.

A one-call evaluator whose leaf has no port is a guest call
(`sim_script::natives::guest_calls`): the body loads the cells into the
registers and stack words the evaluator loads and names the leaf as a
`SoundCall`, which the driver runs between segments like the hand-written
`calls` bodies. The generator emits one only when nothing is guessed:

| Check | Else |
|---|---|
| every stack word and register input is a cell (`long`, `word`, `sword`, `byte`, at a 4-byte cell offset) or a constant | hand-port |
| the leaf reads no register before writing it (its fallthrough path, past `jcc` and calls, to the first `jmp`/`ret`) that the evaluator does not load | hand-port |
| a void builtin answers `xor eax,eax`; any other the leaf's `eax`, or its `al`/`ax` (`SoundThen::EaxMask`) | hand-port |
| no real answer | hand-port |

| Width | Load | Rust |
|---|---|---|
| dword (a real's bits too) | `mov r32,[eax+n]`, `movss xmmN,[eax+n]` | `long(a[i])` |
| word | `movzx`, `mov r16` | `word(a[i])` (zero-extended) |
| signed word | `movsx r32, word` | `sword(a[i])` |
| byte | `mov r8`, `movzx` | `byte(a[i])` |

`guest_calls::EVALUATORS` keeps each evaluator's bytes from the unpack's
return to the leaf call. The table test
(`natives/tests/guest_calls.rs`) runs those bytes over probe cells with
a small x86 reader and checks each body makes the same call: entry,
registers, stack words, xmm singles. Every other evaluator (a branch on its
arguments, several calls, a store, a real answer) is listed under
`hand-port:` with the reason.

The AI leaves (`0x2732e0` `ai_vitality_pinned`, `0x273f30` `ai_swarm_count`,
`0x274090` `ai_fighting_count`, `0x275d70` `ai_spawn_count`, `0x275eb0`
`ai_vehicle_reserve_seat`, `0x275fc0` `ai_vehicle_reserve`, `0x274470`
`ai_enter_squad_vehicles`, `0x276050` `ai_combat_status`, `0x2766f0` `cs_command_script_running`, `0x276770`
`cs_command_script_queued`, `0x277380` `cs_stop_custom_animation`) walk the
AI reference through `hs_runtime/ai.rs` (`Walk`, `Tree`) over guest memory.
`0x1a6fe0` (the first behaviour layer of a kind) is ported in `leaves.rs`
(`behaviour_layer`); `ai_fighting_count` of an actor ends on it for kind
`0x38` (`0x1e1de0`).

`0x274470` (`ai_enter_squad_vehicles`) lists the seats of the
squad's vehicles (`0xc8a40`, at most `0x140`), marks the taken ones
(`0xc8f60`, the reservation words), scores each free seat by its marker flags
(`0x274400` finds the driver seat of the top unit) and sends the nearest free
actor (`0x1a6fe0` layer `0x4c`, positions through `0xb9dd0`, single-precision
distances) to the best one. The push of the behaviour layer (`0x1a80e0`) is a
named gap, so no actor is sent and the answer is 0 until it is ported.

A leaf's inputs are its stack arguments (the last push first), then the
registers `ecx`, `edx`, `eax`, `esi`, `edi`, `ebx` and `xmm0`..`xmm7` that an
evaluator loads from the unpacked cells (one input when a register is copied
from another). Two evaluators that share a leaf (`custom_animation` and its
loop) pass the leaf's constant stack words as parameters too, which tell them
apart. The object, device, vehicle and unit leaves are a submodule of
`leaves.rs`; a callee in them that is not ported is a `logging::gap!` naming
it. `object_model_targets_destroyed` finds markers (`0xb8d30`: `0xb8ca0`,
`0x10cf50`, `0x1d8f00`, the filter of `0x1d8f50`) and `device_group_set`
sets the effect flag (`0xb58c0`). The eight device setters (`device_set_power`,
`device_set_position_immediate`, `device_group_set_immediate`,
`device_operates_automatically_set`, `device_closes_automatically_set`,
`device_group_change_only_once_more_set`, `device_animate_position`,
`device_animate_overlay`; leaves `0x107190`, `0x107370`, `0x107430`,
`0x107590`, `0x1075e0`, `0x107630`, `0x108600`, `0x108670`) and the per-device
trigger `0x107980` of `device_group_set`, `device_set_position` and
`device_set_power` are Rust (docs/engine/sim-objects/devices.md, slice 2).

A group walk that reaches a trigger of an effect or a sound makes guest
calls (`0x176780`, `0x189060`), so the leaf records the rest of the walk
(`engine::hs_runtime::device_steps`) and stops the body like the custom
animation; the driver runs it and resumes the pass with the builtin's
answer. `vehicle_load_magic` (`0x11b0c0`) and `vehicle_unload` (`0x11b2b0`) have no
port: they are generated guest calls (`natives::guest_calls`), so the seat
collector `0x2116f0`, the compatibility test `0xc8200`, the unit action request
`0xe6900` with its handlers over the table at `0x4677c8` (the seat entry
`0xea830`, the exit `0xeab80`, the leave `0xeaea0`, the permission walk
`0xc92c0`) all run in retail. The hidden-bit setter
`set_hidden` (`0xb9c60`, with the refresh `0xbef30`) stays in
`hs_runtime/host/unit_actions.rs`. The gaps left:

| Builtin | Callee not ported |
|---|---|
| `objects_can_see_object`, `objects_can_see_flag` | the marker frame of `0xb8d30` (`0x142a60` node matrices) and the angle test `0xcc2b0`; both run in Rust (`hs_runtime/host/eye.rs`: the eye position is `sim_native::marker::world_position`, the x87 vector math and cosine compare are the guest's), tested against the lifted `0xcc2b0` in `tests/eye_differential.rs` |
| `device_set_position_track` | `0x1420f0`, `0x1cbf50`, `0x1cbde0`, `0xb8bd0`, `0x142a60` |
| `device_set_overlay_track` | `0x1087c0` (`0x1cb4c0`, `0x1dbc80`, `0x1c6470`) |

`custom_animation`, `custom_animation_loop` (leaf `0x11b520`, with the start
`0x1101e0`) and `cs_stop_custom_animation` (leaf `0x277380`, with the stop
`0x11b710`) run in `hs_runtime/animation.rs`. They make guest calls, so they
run between segments like the object delete: the leaf records an `Animation`
(`animation::request`) and stops the body, `builtins::run` answers
`Outcome::Animate`, and the driver (`finish`, `animate_and_resume`) runs the
async kernel and resumes the pass with its value.

The channel set `0x1c6470`
and the rest of the `sim_anim` manager stay the one port each: the kernel
calls `0x1cb0d0`, `0x1cb490`, `0x1ccae0`, `0x1daea0`, `0x1dd0b0`, `0x1c63f0`
as guest calls. The other callees (`0x10f1e0`, `0x10f260`, `0x10f430`,
`0x10fd40`, `0xb7290`, `0xb7360`, `0xb75a0`, `0xb77d0`, `0xb8600`, `0xb8840`,
`0xb8890`, `0xb8bd0`, `0xb9a50`, `0xb9b90`, `0xba350`, `0xba3d0`, `0xbd020`,
`0x114330`, `0x142a60`) are guest calls too. The differential
answers an `Animate` outcome with the lifted evaluator on the Rust world.

`camera_control` (`0x2a8970`, leaf `0x155a30`) and `camera_set` (`0x2a89b0`,
leaf `0x16c2f0`) are ported leaves. `camera_control off` classifies each
player's unit with `classify_seat` (`0x155810`, with `0xbadc0`, `0x10f5f0`,
`0xc7070`; over guest memory in `leaves.rs`): answer 1 installs the following
camera `0x23cbb0`, any other the first-person one. `camera_set` queues the
immediate director `0x1554b0(0)` and observer `0x16f280(1e-4)` updates
(`sim_seats::camera::frame::queue_immediate`): the next director and observer
entries run them first, before the frame reads the camera. Retail runs them at
the call; the two entries are async and cannot run inside a sync leaf.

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

The adapter differential in the same file runs the Rust VM with every
engine-facing call parked and answered by the lifted evaluator through
`engine::hs_guest` on a second copy of the guest, for map initialisation
and 12 ticks. Its threads, globals, dispatch counts and engine calls match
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

Both guests hold an empty world: valid object, AI actor, squad,
squad-group and link pools and an object-name table with
nothing placed (`hs_differential.rs`, `POOLS`); the scenario pointer
`0x004e0350` stays the scenario's own. An evaluator that reaches
past it faults on both sides at the same tick, and the harness compares
the two faults (`run_entry` records the entry's own fault on the oracle); the
comparison stops there and says so. A retail builtin with no Rust body panics
the Rust side by name (`hs builtin gap`); the harness catches it, reports it
with the map's line and stops that map.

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
