# The translated tier

Status: Design. Nothing here is built; the sizes and times marked **S** are estimates the first cluster measures.
Code: `crates/recompiler/rustgen` (new: the generator), `crates/rewrites/translated-rt` (new: what generated code calls), `translated/` (new: the committed inputs). Tests: none.
Switch: none.

Every function of the game is Rust, in one of two tiers. `translated` is
generated from the lifter's IR, bit-exact to retail and never edited by
hand. `native` is hand-written, idiomatic Rust over Rust-owned stores. A
system moves from translated to native as a whole graph cluster. The one
rule: generated code is changed by changing the generator or its inputs
(names, layouts, the cluster manifest), never the output.

```text
 retail XBE
    │ analyze, lift, opt                 (crates/recompiler: unchanged)
    ▼
 IR: IrFunction / IrBlock / IrInsn       one guest instruction per IrInsn
    │ rustgen: signatures, values, frames, types, control flow, names
    ▼
 SIR: structured IR                      typed places, locals, if / loop / match
    │ ├─ SIR interpreter  ── differential against the IR interpreter
    │ └─ printer
    ▼
 <image>/translated/                     a cargo workspace, outside git
   tr-abi/        every function's signature and slot
   tr-<group>-<cluster>/                 one crate per cluster, one file per function family
    │ cargo build (kache)
    ▼
 libh2translated.dylib ── slots ──► native crates in the host binary
```

| Tier | Written by | Data it addresses | Proved against | Changed by |
|---|---|---|---|---|
| lifted | `emit` (C) and `clif` | guest memory through `CpuAbi` | the instruction oracle ([oracle.md](../lifter/oracle.md)) | the lifter |
| translated | `rustgen` | guest memory through typed views, raw offsets where no field is named | the IR interpreter, per function and per tick | the generator and `translated/*.toml` |
| native | a person or an agent | `World` stores ([sim-world-design.md](sim-world-design.md)) | the translated cluster it replaces | editing it |

## How it works

The generator runs seven passes over each function, then prints. Each pass
either succeeds or leaves the function in its fallback form, which is still
correct Rust; a count per fallback is a ratchet that only falls.

| Pass | Input | Recovers | Fallback | Ratchet |
|---|---|---|---|---|
| Signature | IR, callees' signatures | arguments, results, clobbers, `ret n`, x87 depth change | the raw form: `fn(g, &mut Regs)` | `raw_abi` |
| Values | registers and flags per instruction | SSA values, folded conditions, dead flags removed | none: always succeeds | none |
| Frame | `[esp+d]`, `[ebp+d]` accesses | Rust locals for slots that never escape | a guest frame at the retail `esp` | `guest_frames` |
| Types | pointer seeds, field tables | typed views and field getters | `raw_u32(base, 0x..)` | `raw_accesses` |
| Control | the CFG | `if`, `loop`, `while`, `match`, labelled `break` | `loop { match pc { .. } }` | `dispatch_fns` |
| Floats | x87 and SSE intrinsics | named `st` locals, `f32` and `f64` values | the `Fpu` and `Xmm` state objects | `dynamic_x87` |
| Names | points, symbols, the names file | function, argument, local and field names | `fn_<addr>`, `v<n>`, `arg<n>` | `unnamed_fns` |

`crates/rewrites/sim-objects/src/biped/facing_update.rs` is what every
fallback at once looks like: a `match pc` dispatch, registers as `u32`
locals, a flags value threaded through, every access a raw offset. The
generator's worst output equals that hand port; its target output is below
(the names and counts in the sample are illustrative).

```rust
/// `BIPED_FACING_UPDATE`. Proved: 412 states, 3 scenarios.
pub fn facing_update(g: &mut Guest, object: ObjectDatum, step: Ptr<FacingStep>) -> bool {
    let unit = g.objects.unit(object);
    let tag = g.tags.biped(unit.definition());
    match unit.movement_mode() {
        3 | 6 => return finish(g, unit, step),
        2 if unit.parent_seat() <= 0 => {
            let rate = if unit.flags_148() & 0x8 != 0 { TURN_RATE } else { tag.raw_f32(0x24c) };
            ...
```

### Modules and names

The tree is group, then cluster, then function. Groups are the rows of
[lifted-to-rust-map.md](lifted-to-rust-map.md) "The groups"
(`scripts/sim-attribution/owner_map.py`). Clusters come from
`h2 graph clusters` ([graph.md](../tools/graph.md)).

| Thing | Named from | When nothing names it |
|---|---|---|
| Crate | `tr-<group>-<cluster name>` | the cluster's id in the manifest |
| Cluster name | its named point with the highest betweenness (`h2 graph core`), else the region most of its functions touch | `c<id>` |
| File | functions that share a caller-side prefix or a region, at most about 1,500 lines | `part_<n>.rs` |
| Function | `guest_layout::points` (1,016 points), `symbols` for library code, `translated/names.toml` | `fn_<addr>` |
| Argument, local | the point's signature, the field a value was loaded from, `names.toml` | `arg<n>`, `v<n>` |
| Global | `guest_layout::global::GLOBALS`, the graph's `regions` table | `g_<addr>` |

Louvain's cluster ids move between runs, so membership is pinned.
`translated/clusters.toml` (committed) lists each cluster's name, group,
tier and member functions as address ranges. `h2 graph clusters` proposes;
a change to the manifest is a deliberate edit, so a recluster never
reshuffles functions between crates.

`translated/names.toml` (committed) is where a reader improves the output:
a name for a function, an argument, a local at a definition site, or a
global. Field names go in `guest-layout` and the tag definitions, where
native code reads them too.

### Signatures and the one ABI

`emit::sim::Tier::build` already recovers, per function, the registers,
flags, XMM registers and x87 state read before written, what is written,
the x87 `TOP` change and `ret n`, as a fixpoint over the call closure. The
signature pass reuses it and adds stack arguments.

| Recovered | Becomes |
|---|---|
| stack arguments read at `[esp+4..]` | positional parameters, typed where the type pass knows |
| registers live in (`ecx` of a thiscall, register arguments) | parameters, named by register until named |
| `eax`, `edx:eax`, `al` live out | the return value (`u32`, `u64`, `bool`, a datum) |
| `st(0)` live out | `F80` (ten bytes), never `f64` |
| callee-saved registers | nothing: the pass proves they are restored |
| anything else live out | a field of a per-function `Out` struct |

Every function gets one generated signature and one slot in `tr-abi`,
keyed by entry address. A function whose address is taken, or that an
unresolved indirect call can reach, also gets a raw thunk
(`fn(&mut Guest, &mut Regs)`) that moves between registers, the guest
stack and the typed form. Nobody writes either by hand.

### Values, flags and conditions

Registers stop being variables. The value pass builds SSA over the
function, with a register's sub-slices (`al`, `ax`) as bit operations on
the value, then folds each flag formula into the branch that reads it.

| Retail | Generated |
|---|---|
| `cmp a, b` then `jl` | `if (a as i32) < (b as i32)` |
| `test x, 8` then `jnz` | `if x & 0x8 != 0` |
| `sub`, `shl`, `and` whose flags nothing reads | `wrapping_sub`, `<<`, `&` with no flag value |
| a flag read across a call or by `pushfd`, `lahf`, `setcc` far away | an explicit `Flags` value from `translated-rt::x86` |
| `rep movs`, `rep stos` | `g.copy(dst, src, n)`, `g.fill(dst, v, n)` with the retail overlap direction |

`opt`'s dead-flag and lazy-flag passes (`crates/recompiler/opt`) supply the
liveness. All integer arithmetic stays wrapping and total, as the IR
defines it.

### Frames to locals

`esp` keeps its retail value at every call, so a pointer to a stack object
stored in a global has the bytes retail gives it. Only the stores are
elided.

| Slot | Rule | Generated as |
|---|---|---|
| never address-taken, every read dominated by a write | promote | a Rust local, typed by its accesses |
| address passed to a callee, or stored | keep | `g.frame` bytes at the retail address |
| read before any write on some path | keep, and list in `uninit_reads` | `g.frame` bytes: the value is whatever retail's earlier calls left |
| saved callee-saved registers, the return address | drop | nothing |

A function with any kept slot has a guest frame for those slots only. The
tick parity compare already leaves out the dead stack
([sim-rewrite.md](sim-rewrite.md) "Verification ladder"), so elided stores
do not show there.

### Typed access

A pointer's type starts at a seed and spreads along assignments, calls and
returns, to a fixpoint over the whole image.

| Seed | Gives | Source |
|---|---|---|
| a datum array global indexed by a handle | the record type of that pool | `guest_layout::global::GLOBALS`, `guest_layout::datum` |
| a tag address from the tag index, with its group | the tag struct | `crates/rewrites/sim-tags/src/generated.rs`, `crates/formats/tags/src/defs` |
| a point's argument types | the argument's type | `guest_layout::points` |
| a block field of a typed tag | the element struct | the tag definitions |
| `names.toml` type hints | whatever is declared | `translated/names.toml` |

A typed base with a named field prints as a getter or setter
(`unit.movement_mode()`); the same getter serves `bytes` and `fields`
storage of `record!`, which is what lets a store change storage without a
regeneration diff. A typed base with no field at that offset prints as
`unit.raw_u8(0x3dc)` and counts in `raw_accesses`. An untyped base prints
as `g.read_u32(p + 0x44)`.

The MCC tag layout JSON is a hint for field names only. Xbox offsets come
from the definitions in `crates/formats/tags/src/defs`; a name is adopted
when the field's size and neighbours match.

### Control flow

The CFG is structured with the dominator tree and the loop headers
`emit::backedge` finds. Rust's labelled blocks (`'a: { .. break 'a; }`)
express every reducible CFG without duplicating code.

| CFG shape | Generated |
|---|---|
| a diamond or a triangle | `if` / `else` |
| a back-edge to a header that dominates its body | `loop`, or `while` when the exit test is first |
| a counted induction over a block | `for i in 0..n` only when the bound is loop-invariant; else `while` |
| `Control::Switch` with an immutable table | `match` |
| a forward jump out of nested regions | a labelled `break` |
| an irreducible region, or interior entries | `loop { match pc { .. } }` for that function |
| a tail transfer to another function | `return callee(g, ..)` |

Loop headers keep the scheduler poll the lifted tiers place there
(`crates/recompiler/emit/RUNTIME-CONTRACT.md`, "Loop safe points").

### Floats

Float semantics are shared with the lifted tiers by construction:
generated code calls the same crates.

| Retail | Generated | Exactness |
|---|---|---|
| x87 at a static stack depth | locals `st0..st7` of type `F80`, operations from `crates/recompiler/x87` | ext80, the control word's precision and rounding, C0 to C3 and PE |
| x87 arithmetic the proofs of [x87-native.md](../lifter/x87-native.md) cover | `f64` with the guard and the exact fallback | as the lifted native path |
| x87 at a dynamic depth, `fldcw`, `fsave`, transcendentals | the `Fpu` object and `x87::trans` | as the IR interpreter |
| scalar SSE | `f32` / `f64` host arithmetic, NaN results through `simd` | bit patterns including NaN payloads ([sse-native.md](../lifter/sse-native.md)) |
| packed SSE, MMX | `Xmm` values, operations from `crates/recompiler/simd` | as the IR interpreter |
| MXCSR and the x87 status word | fields of `Guest`, sticky flags kept | read back exact wherever retail reads them |

No `mul_add`, no host `libm`, no reordering: the float rules of
[sim-rewrite.md](sim-rewrite.md) "Float rules for every Rust sim kernel"
hold for generated code as for hand-written.

## The exactness contract

A translated function produces the same guest-visible bits as the lifted
function: every byte of memory outside the dead stack, every result in its
signature, the x87 and SSE state it leaves. No tolerance and no judgement
calls (bar E of [sim-rewrite.md](sim-rewrite.md) "Determinism and exactness").

```mermaid
flowchart LR
  T[sim.parity traces] --> S[entry states per function]
  S --> A[SIR interpreter vs IR interpreter]
  A -->|same bits| B[compiled Rust vs IR interpreter, sampled]
  B --> C[tick parity: cluster translated, oracle lifted]
  C --> D[h2 sim diff: whole runs, digests]
  D --> P[cluster proved]
```

| Rung | Compares | Runs | Covers |
|---|---|---|---|
| 1. SIR differential | the structured form against `ir::interp`, from each captured entry state: memory, results, FP state | in the generator, no compile | every function a trace reaches |
| 2. Compiled differential | the built Rust function against `ir::interp` on a sample of those states | `cargo xtask test -p tr-<cluster>` | printer and `translated-rt` bugs |
| 3. Tick parity | the tick with the cluster translated against the lifted `GAME_TICK` on the interpreter | `crates/rewrites/engine/tests/sim_parity.rs`, `scripts/sim-parity.sh` | the ABI, frames, call order |
| 4. Run digests | arena digests of whole scenarios | `h2 sim diff` | long runs, RNG order |

Entry states come from the parity traces. While the oracle runs a trace on
the IR interpreter it records, per function, the first N distinct entry
states (registers, FP state and the pages the call reads); those are the
fixtures for rungs 1 and 2.

Each function carries a status the generator prints in its doc comment and
`tr-abi` records.

| Status | Meaning | May it run in the game |
|---|---|---|
| `proved` | rungs 1 to 3 pass with at least one state | yes |
| `unreached` | no trace enters it | yes, logged once by name on first call (`logging::gap!`) |
| `failed` | a rung differs | no: the build fails |

A generator change reruns rung 1 for every function; it takes no compile,
so it is the gate on the generator itself.

## Interfaces

### Calls between the tiers

Calls inside a cluster are plain Rust calls. Every other call goes through
a slot: one table of function pointers indexed by a dense function id,
typed by `tr-abi`.

```text
 translated cluster A ── direct ──► same cluster
        │
        └─ slots[id] ──► translated cluster B     (clusters call in cycles, crates cannot)
        └─ slots[id] ──► native fn                (bound by the manifest)
 native ── tr_abi::objects::unit_update(g, ..) ──► slots[id]
 indirect call (vtable, table, callback) ──► raw thunk by guest address
```

| Caller | Callee | Path | Written by |
|---|---|---|---|
| translated | translated, same cluster | direct call, inlinable | generator |
| translated | translated, other cluster | slot | generator |
| translated | native | slot bound to the native function | generator, from the manifest |
| native | translated | the typed wrapper in `tr-abi` | generator |
| either | a guest code address held as data | the raw thunk table, by address | generator |
| translated | kernel, HLE | `g.kernel(ordinal, ..)` | generator, from the import table |

A native function that takes over a slot implements the signature `tr-abi`
generates for it. If the signature has parameters native code does not
want (a guest pointer where it holds a handle), the conversion is a
generated adapter declared in the manifest (`ptr -> handle of pool X`),
not hand-written glue. `seam-ledger.toml`'s row and callout counts fall to
zero for a store once both sides of every call on it are Rust.

Calls are synchronous. Each guest thread runs on its own host stack and
one runs at a time (a baton, handed over at kernel waits and loop safe
points), so a translated function calls another, or the kernel, as a plain
call. The `async` entries and `Callout` traits native ports use to reach
guest code have no caller left when their callees are translated.

### Data between the tiers

| Store state | Translated code reaches it by | Condition |
|---|---|---|
| in guest memory | typed views and raw offsets at guest addresses | default |
| Rust-owned, `bytes` storage | the same getters, through `g.<store>`; pointer arithmetic on a pool base becomes `pool.get(index)` | every access by a translated function is through a seed-typed base |
| Rust-owned, `fields` storage | the same getters | no translated function has a raw access to it (`h2 graph touches`, `raw_accesses` for the record is 0) |

A raw access to a Rust-owned store is a generation error naming the
function, the store and the offset. The fix is a field name in
`guest-layout`, not a seam.

### During the rollout

Lifted and translated functions coexist until the last cluster is
translated. The boundary is generated from `h2 graph cut --json`.

| Direction | Mechanism |
|---|---|
| lifted calls translated | the raw thunk registered as an `H2Handler` at the entry, as a Rust override is |
| translated calls lifted | a nested run of the lifted runner to the return token, on the calling guest thread's host stack |

## Moving a cluster to native

```mermaid
flowchart LR
  L[lifted] --> U[translated] --> P[translated, proved] --> N[native beside it] --> O[native owns the slots] --> F[stores flip to fields]
```

| Step | Action | Check |
|---|---|---|
| 1 | `h2 graph cut c<id>`: calls in, calls out, shared regions, indirect sites | the cut is the native module's interface |
| 2 | write the native module against `World` stores, implementing the cluster's `tr-abi` entry signatures | compiles against generated traits |
| 3 | run both: the translated cluster is the oracle, at compiled speed | tick parity and `h2 sim diff`, translated against native |
| 4 | set `tier = "native"` on the cluster in `clusters.toml` | the generator stops emitting the crate and binds its entry slots to native |
| 5 | flip the stores only this cluster's functions touched raw to `fields` | `h2 graph touches` shows no translated reader |

A cluster moves whole. A cluster too large to move is split in the
manifest first, and the halves move one at a time. Interior functions of a
native cluster have no slot: only its entries (the cut's `calls_in`) keep
one.

## Build and compile time

| Quantity | Estimate | Basis |
|---|---|---|
| Functions translated | 12,800 to 15,000 | 18,607 lifted less 5,780 library functions ([lifted-to-rust-map.md](lifted-to-rust-map.md)) gives 12,827; the top of the range is library code with no host answer yet |
| Generated Rust | 1.5 to 2.5 million lines | **S**: 100 to 170 lines a function; the first cluster measures it |
| Crates | 80 to 150 | clusters of at most 300 functions (`h2 graph clusters --max-size`) |
| Generation, whole image | under 60 s | **S**: the Cranelift tier lifts and lowers the image in under a minute ([cranelift-tier.md](../lifter/cranelift-tier.md)) |
| Rung 1, whole image | under 5 min on all cores | **S** |

| Build | Budget | How |
|---|---|---|
| Nothing changed | 0 s of rustc | the generator writes a file only when its text changes; kache hits |
| One cluster's input changed (a name, a field) | under 30 s | one crate recompiles; callers go through slots, so no dependant rebuilds unless a signature changed |
| A signature changed | under 2 min | `tr-abi` and the clusters that name the slot |
| Generator changed, cold | under 10 min wall on the build Mac | crates compile in parallel, `opt-level = 1`, `codegen-units = 16`, no debug info for `tr-*` |
| Agent checks | `cargo check` on one `tr-*` crate, under 20 s | checks never build the whole tier |

The output is deterministic: sorted, no timestamps, formatted by the
printer (no `rustfmt` pass over two million lines). A field name added in
`guest-layout` changes only the files that touch that field.

Play and perf builds use `opt-level = 2` for `tr-*` crates; that build is
`h2 lab`'s, not an agent's. If one function's compile time dominates its
crate (a 5,000-line dispatch function), the printer splits it into
per-region helper functions.

## What stays out

| Code | Functions | Why | What answers it |
|---|---:|---|---|
| CRT, XAPI, XHV and other XDK code in `.text` | 3,122 | library code with host equivalents | `translated-rt` and the HLE crates |
| XOnline, XNet | 1,295 | replaced by Live | `crates/live` |
| D3D8, the render front-end's device calls | 232 | the native renderer owns drawing ([native-renderer.md](../graphics/native-renderer.md)) | `native-render` stages |
| DirectSound, WMA, Bink, XPP | 1,131 | platform services | `crates/platform` |
| Kernel imports | none lifted | never guest code | `crates/runtime/kernel` through `g.kernel` |

A translated function that calls library code calls the host's answer for
it through the same slot table. A library function with no host answer is
translated like game code and filed under `tr-xdk-*` until it has one.

## Rollout

| Stage | Scope | Exit |
|---|---|---|
| 0 | guest threads on their own host stacks; `rustgen` prints every function in full fallback form; rung 1 runs | the whole image generates and rung 1 passes for every traced function |
| 1 | one cluster end to end: all seven passes, all four rungs, in the game | the cluster runs translated on the fast tier's place in a parity scenario, with the measured lines and seconds per function |
| 2 | the tick's closure (`h2 graph reach` from `GAME_TICK`), cluster by cluster in `h2 graph core` order | no lifted function under the tick |
| 3 | the rest of the game code; the generated boundary to lifted code is deleted | the image has no lifted game function |
| 4 | clusters move to native in the order of [lifted-to-rust-map.md](lifted-to-rust-map.md) "The order" | a group's `tr-*` crates are gone |

The first cluster is chosen from the graph by these rules, in order.

| Rule | Read from |
|---|---|
| under the tick, entered by at least three parity scenarios | `h2 graph reach`, the trace index |
| 50 to 150 functions | `h2 graph clusters` |
| the smallest cut among those: few calls in, no region both sides write | `h2 graph cut` |
| no unresolved indirect call inside | `cut`'s `indirect_calls` |
| it has x87, scalar SSE, a loop, a switch and a guest-frame function | `analyze::fpstats`, the CFG |
| a hand port exists for one of its functions | the `owners` table |

**S**: the biped movement cluster around `BIPED_UPDATE` fits. Its facing
update has a hand transcription (`sim-objects/src/biped/facing_update.rs`)
to compare the output against line by line, and it reads typed unit and
biped fields. `h2 graph cut` on the built database confirms or replaces it.

## Rules and limits

- Nothing under `<image>/translated/` is edited or committed. It is the
  retail game's code in another language and the repository is public.
  `h2 translated show <fn>` prints a function for reading.
- The committed inputs (`clusters.toml`, `names.toml`) hold addresses and
  names only, as named research points.
- A native function never calls a translated function by address or by a
  hand-written `GuestCall`; it calls the `tr-abi` wrapper.
- A fallback is correct code. Structure is recovered where it is proved,
  and the ratchets (`dispatch_fns`, `raw_accesses`, `guest_frames`,
  `raw_abi`, `unnamed_fns`) record what is left, in
  `translated/ratchets.toml`.
- No function is half translated, and no cluster half native.
- The lifted tiers stay until stage 3 ends. The IR interpreter stays after
  that: it is the oracle and needs no compiled image.

## Risks

| Risk | Effect | Answer |
|---|---|---|
| Wrong signature (a register argument missed, an indirect callee with a different convention) | a wrong value, silently | rung 1 runs on real entry states; any function reachable by an unresolved indirect call keeps its raw form |
| Type propagation gives a pointer the wrong struct | wrong field names, right bits | getters read the same offset, so exactness holds; rung 1 still passes and the name is fixed in the inputs |
| Read of an uninitialised frame slot | depends on bytes the tier no longer stores | `uninit_reads` keeps the frame for that function and its callers' elided stores are restored for the slots it reads |
| Parity traces do not reach a function | `unreached` code runs unproved | coverage per cluster is printed; menu, network and campaign scenarios are added before stage 3 |
| Compile time over budget | slow iteration | slots stop rebuild cascades; split large functions; measure at stage 1 before stage 2 starts |
| Pointers into a Rust-owned store kept as raw `u32` | a store cannot leave guest memory | generation error per access; the store stays in guest memory until its count is 0 |
| Louvain clusters cut across a system | modules that read badly | the manifest is hand-pinned; `h2 graph cut` scores each proposed change |
| Nested runs of the lifted runner during stages 1 and 2 | re-entrancy faults in the runner | stage 0 lands host stacks first; the boundary is generated, so it is one mechanism to fix |
| Self-referential or patched code, SEH | not expressible as structured Rust | none is known under the tick; such a function stays in raw dispatch form and SEH frames stop by name |
| Readable output invites hand edits | drift from retail | the tree is outside git and regenerated on every build |

## Not verified

- Every number marked **S**. Stage 1 records lines, generation time and
  compile time per function in `docs/engine/notes/`.
- That `emit::sim`'s signature fixpoint settles for the whole image: the
  experiment ran it on five roots ([sim-tier-experiment.md](sim-tier-experiment.md)).
- The share of functions with a reducible CFG and a static x87 depth.
- The cluster sizes and cuts: `h2 graph clusters` with the current weights
  has not been run on the built database ([graph.md](../tools/graph.md) "Not verified").
- That one baton and a host stack per guest thread keeps the scheduler's
  order, which films and lockstep depend on.
- How many functions the current parity scenarios reach.

## Related

- [lifted-to-rust-map.md](lifted-to-rust-map.md): the groups, their sizes and the order native ports follow.
- [sim-world-design.md](sim-world-design.md): the stores native code owns, `record!` and its two storages.
- [sim-rewrite.md](sim-rewrite.md): bar E, the float rules and the verification ladder.
- [graph.md](../tools/graph.md): `clusters`, `core`, `cut`, `touches`.
- [LIFTER.md](../lifter/LIFTER.md), [cranelift-tier.md](../lifter/cranelift-tier.md): the IR and the lifted tiers.
- [sim-tier-experiment.md](sim-tier-experiment.md): signature recovery and registers as locals, in C.
