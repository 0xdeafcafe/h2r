# The call and data graph

Status: Built; the last changes (weights, splitting, library marking, tick edges, pointer hop) are written but not yet compiled or run (see "Not verified").
Code: `crates/recompiler/analyze/src/access.rs` (the facts), `crates/recompiler/analyze/src/tables.rs` (table and declared edges), `crates/apps/cli/src/graph/` (`build.rs`, `model.rs`, `query.rs`, `analysis.rs`, `brief.rs`, `ran.rs`), `crates/extensions/game-core/src/coverage_ledger.rs` (the ledger). Tests: `access.rs` and `tables.rs` (`mod tests`), `crates/apps/cli/src/graph/tests.rs`, `coverage_ledger.rs` (`mod tests`).
Switch: none for the graph; `H2_COVERAGE` writes the ledger it reads for `ran` ([Coverage](#coverage)). The `sqlite3` tool must be on `PATH` (it ships with macOS).

`h2 graph` maps every function of the retail XBE to the functions it calls and the globals it reads and writes, then answers what is vital to port to Rust and what stays lifted behind generated interop.

```text
XBE / ISO
   │ analyze::analyze + prune::Graph + access::collect
   ▼
functions, edges, accesses, indirect calls
   │ + overlay: replaced entries, declared guest callees,
   │   point and library names, named regions
   ▼
~/Library/Caches/h2recomp/graph/h2.db  (SQLite)
   │ h2 graph callers | callees | path | reach | touches | regions | boundary | vital | grade
   │         dead | clusters | core | islands | cut | brief
   ▼
text, or --json
```

## Commands

`<fn>` accepts a function label or a hex address. An address inside a
function selects that function. `--direct` keeps only `call`, `tail`,
`branch` and `switch` edges. `--json` prints the result as JSON.

`--db FILE` picks another database. The writer reserves a sibling with
extension `.db.tmp` and replaces the database only after SQLite succeeds.
If the sibling already exists, the build fails and leaves both files alone.

| Command | Answers |
|---|---|
| `build <xbe\|iso> [--names FILE] [--no-symbols] [--symbols-db DIR] [--no-locations]` | writes the database. [Known starts](zword.md#supply-known-function-starts) guide discovery and nonempty labels take precedence. `--no-locations` skips the location analysis and leaves `locations` and `live_in` empty |
| `callers <fn> [--depth N]`, `callees <fn> [--depth N]` | who calls it, whom it calls, N levels (default 1); `callees` also counts indirect call sites in the closure |
| `path <a> <b>` | the shortest chain of edges, with the kind of each |
| `reach <fn> [--limit N]` | the closure: functions and bytes by side (lifted, rust, dropped) and the edges crossing between lifted and Rust |
| `touches <region\|addr> [--span BYTES]` | functions reading or writing a region, or the bytes `[addr, addr+span)`: absolute accesses and accesses through the pointer stored there |
| `regions [filter]` | the named regions with the number of access rows at each |
| `boundary <set>` | the interop surface of owning a set in Rust (below). `<set>` is `@owned` (everything replaced now), a file (one function per line, `#` comments, names allowed) or `a,b,c` |
| `vital [--root fn] [--top N] [--side lifted\|rust\|dropped\|all]` | functions reachable from the root (default the game tick, `0x137fe0`) ranked by calls from tick functions, then by tick functions they reach; default side `lifted` |
| `dead [--root fn] [--top N]` | functions no root reaches, largest first ([Structure](#structure)) |
| `clusters [--min N] [--top N] [--resolution G] [--max-size N]` | communities of the call and shared-data graph, library code left out; stores a cluster id per function |
| `core [--root fn] [--top N] [--samples N]` | k-core and betweenness per function (stored); clusters ranked by tick reach times centrality |
| `cut <ids\|@owned\|file\|a,b,c>` | the edges crossing a set's boundary and the data both sides touch |
| `islands [--limit N] [--ledger F]` | single-entry regions of lifted code by dominator tree, largest first ([Islands](#islands)); a `ran` column when a ledger exists |
| `unused [--min-sessions N] [--limit N] [--ledger F]` | lifted functions no session entered, by address region: prune candidates ([Coverage](#coverage)) |
| `brief --island <entry>` | the brief below, scoped to the region `<entry>` dominates instead of a cluster |
| `brief <id\|fn> [--image xbe\|iso] [--limit N]` | one markdown page to port a cluster from: members with names and point signatures, each one's disassembly (calls and named globals annotated), the cut with each far side marked Rust or lifted, globals touched and who else writes them, the Rust that already owns a member. A function no cluster holds is briefed alone; the image defaults to the one the database was built from ([translated-tier.md](translated-tier.md) "The brief") |

## Desktop lift discovery

```sh
h2 graph discover disc/default.xbe reports/lift --symbol-tables local/symbols --verify 2 --target 0
```

This command reads an XBE or ISO directly. It runs the desktop build's
analysis and pruning plan once, then reuses that graph for every trial.
It needs pruning enabled. Use a fresh output directory for each run.

The optional symbol directory has three tab-separated files with headers.
`functions.tsv` has `entry module name aliases`, one row per hexadecimal
address. A blank name preserves an ambiguous entry. The alias count
includes repeated function labels at that address.

`labels.tsv` has `address section scope kind symbol object`.
Only `function` rows supply labels. Names annotate existing entries,
so several labels can share an address and several addresses can have
the same name.

The `sha256` header in `names.tsv` must match the XBE. Its address
and name pairs must match the symbol tables. Its function starts never
affect the lift. Keep the reports with the local tables.

| File | Contents |
| --- | --- |
| `summary.json` | Image hash, keep digest, discovered and emitted counts, symbol coverage and one joint replay of the selected batches |
| `functions.tsv` | Each emitted address, symbol, aliases, guest bytes, first keep reason, callers, pointer slots, interior sites, Rust calls or resumes, gap evidence and instruction shape |
| `edges.tsv` | Source, edge kind, target address and owning entry for transfers into live code. Stored sources are table slots. Rust sources use zero. |
| `jump-targets.tsv` | CFG jump and switch targets. A held interior address outside this set keeps its owner reachable without declaring a callable entry. |
| `tables.tsv` | Contiguous runs of code pointers, live and dropped readers, slots pointed to by data and emitted targets |
| `batches.tsv` | Proposed entry addresses, estimated losses, replayed losses and any proposed entries that stay live |

An island starts at one entry. A module uses the entries reached from
outside it or rooted independently. A shape groups straight-line bodies
of at most 64 bytes by instruction codes, registers, addressing modes
and return pop. Constants and destinations can differ.

The stored batch requires every containing pointer run to have known
readers, all dropped, with no pointer to the run from data. A live
caller or address reference also excludes the callback. Check the
`native_readers` column before porting. For example, a Rust initializer
can still pass the original table to a guest constructor.

The gap batch screens discoveries from padding for static references.
It checks the graph, unaligned address words and relative 8-bit and
32-bit transfers. The counts include references to instruction starts
inside a body, so a table pointing just past alignment padding counts.
Local branches to other instructions in the same body do not count.

Computed targets and fall-through still need review. The image entry,
Rust targets and bodies with outside interior entries stay out of proposed
replacements.

Batches rank by the number of bodies disconnected in the current graph,
then by summed guest bytes. Guest byte counts include overlapping
instructions and say nothing about host binary size. `--verify N`
replays the top N per kind through the full library and keep rules
(default one, zero for estimates only). Blank replay fields mean untested.

With `--target N`, `target.tsv` lists a route toward N emitted bodies.
It starts with the groups that disconnect the most additional bodies
beyond their proposed entry points. Each step skips entries already
disconnected. The `goal` field in `summary.json` reports a separate
replay of the combined route, even if it falls short of N.

The joint replay counts shared callees once. Every replay assumes complete
native replacements without additional guest calls. It predicts the effect
of those replacements. Check the symbol, calling convention, stored
targets and actual port against retail before changing a plan.

### Assigning the remaining functions

From the repository root, join a discovery run to an optional 0xidise
export of the same image. Both input directories and the output path
below are relative to the Go module.

```sh
go -C scripts/port-plan run . -discover ../../reports/lift -oxidise ../../local/export -out ../../reports/ports
```

`methods.tsv` assigns each emitted address once, using the original
symbol module. Unknown modules stay separate by section and address
range. `modules.tsv` sorts the groups by the number of entries without
known outgoing edges, then by guest bytes. `dependencies.tsv` names both
ends of every cross-module dependency.

The export supplies file locations, translation failures and unresolved
shared state. The join uses addresses only. Check the image digest in
`image.txt` and verify the actual instruction bytes before using any match.
With no export, every row has status `absent`.

For each group, review indirect calls, aliases and resume sites. Test
registers, stack, memory and call order against the original. Rerun
discovery on the resulting boot plan to measure what actually left the
image.

Pass the earlier discovery directory as `-baseline DIR` to
`port-plan`. Both reports must have the same image digest. `changes.tsv`
lists removed, added and resized entries by guest address. `totals.tsv`
gives counts and guest bytes for both keep digests. A renamed entry
counts once and a change of extent only affects the byte total.

### What a replacement removes

Ask the discovery report before replacing anything. Entries are written as in
`functions.tsv`:

```sh
go -C scripts/port-plan run . -discover ../../reports/lift -impact 001995a0,00199740
go -C scripts/port-plan run . -discover ../../reports/lift -rank 50
```

`-impact` lists the functions that leave with those entries, then the ones only
they lead to that something else still holds: a data word, a Rust call or hook,
or a discovery root. A function in a data table of records counts when its words
lie within 64 bytes of the held ones and nothing else calls it, so check that
only the replaced code reads the table. If so, the range can go in
`emit::pruned::COLD` ([lift-pruning.md](../../recompiler/emit/lift-pruning.md#cold-ranges)).

`-rank` orders the functions by the bytes only they lead to. The groups
overlap, so the rows do not add up.

## What is recorded

| Table | Rows | From |
|---|---|---|
| `functions` | entry, end, bytes, section, how found, name, side, library | `analyze`, labels from `--names`, `guest_layout::points` and `symbols`, side from the overlay |
| `calls` | caller, callee, kind, first site, count | kinds `call`, `tail`, `branch`, `switch` from the CFG; `ref` when the code holds the callee's address; `vtable` for each slot of a table of code pointers the code names; `address_taken`, `indirect` and `declared` ([Edges the code does not make](#edges-the-code-does-not-make)) |
| `indirect_calls` | caller, site, how resolved, global, offset | `access::CallVia` |
| `accesses` | function, base, offset, absolute or through a pointer, size, read, write, array, first site, count | `access::collect` |
| `regions` | name, address, size, kind, doc | `guest_layout::global::GLOBALS`, `guest_layout` and sim-bridge address constants, doc headings that cite a data address |
| `owners` | address, side, point, feature, label, hook kind, source | the boot plans (`boot::registration::plan_facts`), host answers, and the declared guest callees (`Replaced::calls`) |
| `analysis` | function, cluster, k-core, betweenness (x1000) | empty after `build`; `clusters` and `core` write it |
| `locations` | function, site, op (`load`, `store`, `call`, `jump`, `switch`, `return`), bytes, verdict (`resolved` or `residue`), class, reason, value | `locate::analyse` over every lifted function ([locate.md](../../recompiler/locate/locate.md)); a residue row's reason says why its address or target is not bounded |
| `live_in` | callee, registers, maybe registers, flags and XMM and x87 state, reads stack arguments | `locate::report::live_in` for each `owners` row with side `guest_call` |

### Data accesses

`access::collect` walks each block with the registers it has learned, from `[G]` loads and data-section addresses. A memory operand is one of:

| Operand | Recorded as |
|---|---|
| `[G]`, `[G + i*s]`, or `[r + d]` with `r` a data-section address | absolute access at that address (array when indexed) |
| `[r + d]` with `r` loaded from `[G]` | access to the region `G` points at, at offset `d` (`ptr`) |
| `[esp + d]`, `[ebp + d]`, unknown base | not recorded |
| `fs:` and `gs:` operands | not recorded |

Indirect calls are `vtable` (`mov r,[G]; mov v,[r]; call [v+slot]`), `field` (`call [r+off]` with `r` from `[G]`), `variable` (`call [G]`, or `call r` after `mov r,[G]`), `table` (`call [G + i*4]`) or `unresolved`. Block-local tracking means a pointer loaded in one block and used in another is not followed, and any call clobbers `eax`, `ecx` and `edx`.

### Edges the code does not make

`analyze::tables` adds three kinds. A table is a run of stored code words (`prune::Graph::stored_at`) with at most `0x40` bytes between neighbours and at most `0x2000` bytes in all, so an array of structs with a function pointer in each is one table.

| Kind | Edge | Rule |
|---|---|---|
| `address_taken` | reader to each function a table stores | a function holds a data address inside the table, or up to `0x20` bytes before it (an array's base): an object type's definitions, a vtable, a handler table. This is what gives `BIPED_UPDATE` (`0xdd360`) and `BIPED_POST_UPDATE` (`0xdd990`) a caller |
| `indirect` | call site's function to the stored function | `call [r + off]` where `r` came from `mov r, imm` of a data address (`access::CallVia::Variable`), or `call [table + i*4]` (`Table`, read over the run of stored words) |
| `declared` | Rust port to guest callee; the game tick to each tick row; a row to its callees | the port's feature declares the callee (`Builder::calls_guest`, `calls_guest_at`, `calls_guest_slice` from the `GUEST_CALLS` lists); every replaced entry of the same feature gets an edge (`Plan::calls_by_feature`, `PlanFacts::feature_calls`); the engine's tick table adds the tick to each row entry of `engine::sim_tick::SYSTEMS` and `ENVELOPE_TABLE`, and each `World` row's entry to the `Callee`s it declares (`boot::registration::tick_edges`). `h2 graph callers 0xe24f0` then goes past the Rust port, and `path` from the tick finds it |

An `address_taken` edge is skipped where a call, `ref` or `vtable` edge already joins the pair.

A second hop (`analyze::tables::pointer_taken`) follows an array of data pointers: a function that holds the address of an object type registry, or of a static object with a vtable pointer, gets an edge to every function of each table a pointer in the array names (a pointer up to `0x100` bytes before a table's first word counts: it names the definition struct that holds the table). That is what gives `BIPED_UPDATE` a caller when the object dispatcher reads the type registry.

The pointer words are `Graph::data_words`. Tables no function reads are counted in `meta` (`orphan_tables`, `orphan_table_functions`): their functions keep no caller. `declared` is per feature, not per port: the callee lists are declared by feature, so a feature's ports all show the feature's callees. The world rows' `Callee` tables (`game_seam`, `havok_shell`) name a callee per row, not per guest entry, and are not read.

### Library code

`build` marks a function `library` when `h2 symbols` identifies it as XDK code (not a variable), and also the unnamed lifted functions in a run of at most 8 between two library functions (the CRT and math helpers the signature database lacks; `meta.library_functions`, `library_gap_functions`). Library functions stay in the graph for `callers`, `path` and `reach`, but are in no cluster, have no k-core or betweenness, and `vital` does not rank them. Run `scripts/setup-xbsymboldb.sh` once so the names exist; without it every function is non-library.

### Sides

| Side | Meaning |
|---|---|
| `rust` | a replaced entry in a boot plan (`replaces_guest_at`): Rust runs in its place |
| `dropped` | out of the lift: reachable only through replaced code (`emit::pruned::Replaced::keep`) |
| `lifted` | compiled from the retail code |

A declared guest callee is a lifted function Rust calls; it has an `owners` row with side `guest_call` and a `live_in` row: what a call into it from Rust must set.

## Structure

`dead`, `clusters`, `core` and `cut` read the database and compute in memory; `clusters` and `core` write their results to `analysis`.

| Command | Method |
|---|---|
| `dead` | a forward walk over every edge from the roots: the game tick, the image entry, functions found as addresses in data or held by code (thread entries, callbacks), every target of a `ref`, `vtable` or `address_taken` edge, every Rust port, and `--root`. Unreached functions are dead, with bytes by side |
| `clusters` | Louvain over a graph with a node per function and one per shared region; library code is not a node. A pair's weight is its strongest edge, summed over the two directions: a direct call weighs 1 (divided by `1 + ln(callers / 32)` for a callee with over 32 callers, so a utility ties little), `ref` 0.5, `indirect` 0.3, `vtable` and `declared` 0.1, `address_taken` 0.05, each of the last four divided by `sqrt(fan-out)` of the source within the kind (a feature's ports all list the feature's callees, so the fan-out is large and each tie weak). A region touched by `k` functions (`k` of 2 or more) ties each to the region with `min(0.5, 1/sqrt(k))`, a writer 1.5 times that. `--resolution G` (default 1) scales Louvain's expected-weight term: higher gives smaller communities. A cluster over `--max-size` functions (default 300) is cut again on its own subgraph at a resolution doubled until it splits (at most six times). Ids run from 1, largest first. The report gives size, lifted, rust and dropped counts, the regions most functions touch and a name; clusters under `--min` functions (default 2) are not listed |
| `core` | k-core numbers over the undirected graph of all edge kinds (library code left out), and betweenness on the directed one by Brandes' algorithm from at most `--samples` (default 256) evenly spaced sources, scaled to the full count. Clusters are ranked by tick reach (their functions the root reaches) times centrality (the sum of those functions' betweenness, each as a fraction of the largest), so a system the tick runs through outranks a pile of leaf helpers. Runs `clusters` first if none are stored |
| `cut` | the set is cluster ids (`3,7` or `c3,c7`; a bare number of up to three digits is an id) or what `boundary` takes. Lists each edge crossing out and in with its kinds, then the `boundary` report: calls out, calls in, regions both sides touch, indirect call sites. `--json` is what the interop generator reads |

## Grading library code

`h2 graph grade [--limit N] [--json] [--db F]` ranks the `library` functions (XDK, CRT, D3D and kernel code) so you can choose which to port (`crates/apps/cli/src/graph/grade.rs`). It prints a count and byte total per grade, then a table sorted by grade, then game call sites, most first: grade, calls, distinct game callers, reach (`tick`, `render` or both), the largest k-core among the callers (0 until `core` has run), whether a host replacement exists, bytes. Calls and callers count only non-library callers.

| Grade | Meaning |
|---|---|
| A | reached from the tick or a render cluster, no host replacement |
| B | reached, but a host replacement exists: an `owners` row of side `host` or `rust` at the function, or the function is `rust` |
| C | reachable from a `dead` root, not from the tick or a render cluster |
| D | dead: no `dead` root reaches it |

Tick reach is a forward walk over every edge kind from the game tick (its `declared` edges come from `boot::registration::tick_edges`). A render cluster is a stored cluster whose guessed name holds a render word (`render`, `draw`, `hud`, `d3d`, `shader` and the like, `RENDER_WORDS`), and render reach is the walk from its members; run `clusters` first, or no function is render-reached and the report says so.

## The boundary

`boundary` takes the functions to own in Rust and lists what a generator has to cover, counting only functions that stay in the lift (not `dropped`).

| Output | Meaning |
|---|---|
| `calls_out` | callees outside the set, with the inside callers: Rust calls into the lift |
| `calls_in` | entries in the set called from outside, with the outside callers: the lift calls into Rust |
| `shared_data` | regions touched by both sides, with each side's readers and writers; `both_write` flags regions both write |
| `indirect_calls` | indirect call sites inside the set and how far each resolved |

## Islands

`islands` (`graph/islands.rs`) finds code that has one way in. A function's region is everything it dominates in the call graph: every path from a root reaches those functions through it, so owning the region in Rust leaves one lifted-to-Rust entry.

- **Graph:** every edge kind except `address_taken`, `ref` and `vtable` (their targets become roots) and `declared` from a function that is not Rust. Roots are those targets, functions found as `Entry`, `CodeRef` or `DataPointer`, and the tick. A virtual root has an edge to every root. Dominators are Cooper, Harvey and Kennedy's iterative algorithm over the reverse postorder.
- **Kept:** the entry is lifted and not library code, and the region holds at least 5 lifted non-library functions.
- **Listed:** largest by bytes first, maximal regions only (one inside a region already shown is skipped), entries with at most 3 callers.

| Column | Meaning |
|---|---|
| bytes, fns | lifted non-library functions in the region |
| callers, root | distinct callers of the entry; `y` when the entry is itself a root |
| globals | globals (by base address) the region's functions touch |
| wshared | globals written inside and touched outside, or written outside and touched inside |
| calls to Rust | edges from the region to Rust functions outside it |
| tick | the tick reaches the entry without going through the virtual root |

`islands --json` lists the lifted non-library guest addresses in each
region's `members` array. Its length matches `functions`. Join these
addresses to `functions.addr` for names and `calls` for edges.

`brief --island <entry>` takes the region as the brief's members, Rust and dropped functions in it included.

## Coverage

Which lifted code runs at all is measured by play, not by the graph. `H2_COVERAGE=<ranges>|all` ([switches.md](../../runtime/switches.md)) counts entries to lifted functions from boot and keeps them in `~/Library/Caches/h2recomp/coverage/<image id>.json` ([agent-api-render.md](../../extensions/agent/agent-api-render.md#profile-where-a-frame-goes), "Coverage ledger"). `islands`, `grade` and `unused` read the newest ledger in that directory, or `--ledger FILE`; without one `islands` and `grade` print no `ran` column and `unused` stops with a message.

| Output | Meaning |
|---|---|
| `ran` (`grade`) | entries into the function over every session: a count, `never` when sessions counted it and none entered it, `-` when no session counted it |
| `ran` (`islands`) | the same, summed over the region's lifted non-library functions |
| `unused` | lifted functions (any library flag) that a ledger session counted, `--min-sessions N` or more of them (default 1), and no session entered. Neighbours up to `0x100` bytes apart form one region; regions are listed largest by bytes first with their function count and the fewest sessions that counted any member |

An entry is a CALL or JUMP that reaches the function through the runner. A function reached only from a function in its own generated body is a C call and reads `never` however often it runs: run `h2 graph callers <fn>` and prune only what has no caller outside its body, or none at all. The ledger says nothing about code outside the ranges the sessions counted, which is why `ran` shows `-` there instead of `never`.

## Ranking

`vital` walks forward from the root over every edge kind. Per function it reports tick callers (distinct callers inside the closure), tick descendants (functions it reaches inside the closure), depth, regions touched and all callers. The sort is tick callers, then tick descendants, then address.

## Not verified

- The first real run (the original database) gave one 4842-function cluster; the weights, the size limit and the library marking were written against that and have not been compiled or run. The edge weights, `--max-size`, the library gap (8) and the pointer slack (`0x100`) are untuned: read the cluster sizes, the orphan count and `h2 graph callers 0xdd360` after a `build`.
- The database builds by piping SQL to `sqlite3`; the queries read it with `sqlite3 -json`. No test runs the tool.
- Regions have no extents except where a source gives one, so a region matches by its start address (`--span` widens it by hand). Store address lists that are arrays rather than constants are not read.
- Pointer tracking stops at block ends and calls; vtable calls through an object held in a local are `unresolved`.

### Testing a converted workspace

The XBE workflow's manual 0xidise job creates a private export and installs
it only in its runner checkout. The discovery report includes
`returns.tsv` with the cleanup byte count and FNV-1a fingerprint for bodies
with consistent decoded returns. Use the same image for discovery and
conversion. Record its lowercase SHA-256 in the export's `image.sha256`.

In a disposable checkout, with a trusted bridge-enabled workspace outside
the game repository, generate the boot module and dependency together.

```sh
go -C scripts/port-plan run . -discover ../../reports/lift -oxidise ../../local/export -install ../.. -out ../../reports/bindings
```

`bindings.tsv` separates installed addresses from retained candidates.
For exports with `abi.tsv`, the installer takes arguments in declaration
order from their guest locations and checks result order against
`entries.tsv`. It matches `abi-calls.tsv` to the distinct host edges in
`bridges.tsv` and propagates unsupported frames through linked callers.
Both ABI files and both result ledgers must come from the same export.
Exports without either ABI file use the Rust declaration reader.

Use `-audit-abi -discover DIR -oxidise DIR -out NEW_DIR` to write only
`abi-screen.tsv`. This checks calling conventions against the supplied
graph using the export's cleanup values. It can run without an image
digest, return fingerprints or native host lists. Entries marked
`pending discovery checks` still need image verification, independent
return contracts and host resolution before installation.

An original replay hold excludes the body and every caller that links
to it transitively, even through entries outside discovery. Both ABI
readers apply these holds before selecting generated host targets.

The generated family uses the standard boot callback installation and
replacement plan. A body with interior entries, an unsupported register
signature or an unknown return contract stays lifted. Discovery includes
dispatcher jump targets inside a body even when no incoming edge names
them. Replacing the primary address alone would strand those jumps.
Discovery lists
synchronous callbacks without hooks in any profile in `native-hosts.tsv`.
The `hooked.tsv` list covers hook chains and replacements in every desktop
profile. Direct calls must preserve those entry points.
The generator resolves linked Rust callees and the targets in `bridges.tsv`.
A generated host target needs an unhooked entry and matching stack cleanup.
It must account for all seven word registers, as must stored, held and table
callbacks even in the host-free subset. Indirect callers can observe
registers unused by direct callers.

Without `results.tsv` these entries must explicitly return all seven words.
With the file, callbacks and generated host targets may omit only
`unchanged` words. A `restored` word relies on private stack slots and
callee-save conventions. It and `dropped_all_callers_known` are accepted
only for direct calls. The installer checks the eight ordered rows per
exported function against the register signature. A constant ESP delta
must match the return word plus the discovered cleanup. A returned ESP
uses the explicit post-return value instead. An `unproven` ESP keeps the
body lifted and cannot appear as a returned register.

Structured entries transfer XMM words as little-endian bits. A full
CPU callback can return lanes when each lane is returned, unchanged or
owned by the host. For a bridged entry callable by address, a `host`
row in `results-xmm.tsv` keeps the lane left in the CPU by dispatch.
On success the wrapper restores unchanged inputs and applies explicit
tuple results. An unproven lane still blocks installation.
A generated host target can receive
only seven words, so it must need no XMM inputs and leave all 32 lanes
unchanged. Legacy callbacks also require all lanes unchanged.
The installer checks one row per lane in register order
against the extra results in `entries.tsv`. Missing proof keeps indirect
targets lifted. An explicit `unproven` lane keeps even a direct entry
lifted. Conditional restoration and caller-specific drops are valid only
for direct calls.

Each callee gets its own target list.
Cycles and unresolved host calls keep the caller lifted. The runtime checks
each target and cleanup pair before dispatch. Held and table references
keep their exact callback addresses, including interior targets. Unconverted
callees stay rooted so each removal has a matching binding.
The install log groups candidates by export status and retention reason.

These experimental bindings project register results and guest memory.
They do not establish parity for flags, fault PCs, vector state or x87.
Keep generated bindings separate from the typed port ledger.

The image job compares generated register and immediate MOV returns
through the standard callback harness, including CPU state and scratch
memory. The harness requires at least one matching binding.

For an inner entry that returns ESP as the final tuple field, the
converter supplies the post-return stack pointer. The binding subtracts
the return word and the agreed cleanup size before the runtime reads the
return target. An ambiguous cleanup still excludes the entry.

### Verify generated replacements

Run discovery again with the game executable built against the generated
workspace. Compare that discovery with the one that supplied the install
targets. Both reports and the bindings ledger stay on the private runner.

```sh
go -C scripts/port-plan run . -baseline ../../reports/lift -discover ../../reports/converted -verify-bindings ../../reports/bindings/bindings.tsv
```

The exported count describes compiler output. The installed count covers
ABI-compatible bindings. Only the comparison of the two discovery reports
shows how many lifted functions leave the game.

### Owner tables for a signed export

Run `scripts/port-plan/tables/generate.sh EXPORT RAW_SIGNATURES` from the
checkout. Place `target.txt` beside the original four-column signatures
file. The export supplies its own signature decisions and source index.
Output stays private under `~/Library/Caches/h2recomp/rewrite-pairs/tables/`.
The optional third argument selects another private directory.

For converters supporting counted arrays, use
`generate.sh --counted EXPORT RAW_SIGNATURES OUTPUT` with a separate
output directory. This appends the `count` column to `fields.tsv`. The
default nine-column format remains compatible with the CI converter.
A variable loop bound alone does not establish a trailing array. The
scenario count controls visits to the 100 equipment slots embedded at
byte 2012 in the retail game engine globals. Each slot contains an object
handle and two signed counters. The
[extended equipment allocation](../../engine/engine/netgame-equipment.md)
uses a separate location.

The final field naming pass reserves `read_` and `set_` for converter
accessors. Decorator groups and decals use `decorator_set_index`. Other
fields with a reserved prefix gain `field_`. A name collision within an
owner stops publication.

For the retail render-submit signature at `00041040`, `tables/render.awk`
adds camera vectors, LOD scales, 850 render records, particle interfaces,
tag lookup, primitive lists and the transparent queue. Model sections,
clusters, instance definitions and placements each have a signed block
count and a pointer to the element type. A render record holds a model
tag index. Its low 16 bits select a render model payload. A template index
selects a template payload. Neither lookup tests the tag group.
The LOD lookup uses the particle interface for `PRTM` and `prt3`.
Submission also reads a word at `+0x3c` before dispatch and a byte at
`+0x16` on the transparent path. `variants.tsv` lists the concrete
`TagPayload` types. For `PRTM` these reads take the low word of the
scale Y function address and a padding byte. For `prt3` they take the
size input bits and the third byte of the parameter count.
Shader and template fields lead to packed 10-byte LOD levels.
The placement definition uses a signed 16-bit index in the image.

`globals.tsv` maps each fixed image address to an
owner and field with a byte extent, kind, array stride and count, Rust type
and evidence. A pointer row covers the pointer slot only. The three list
headers point to separate item allocations. Their capacities in list order
are 2,560, 1,024 and 512. Missing payload types and callback targets stay
unbound. Conflicting field evidence stops generation.

- `modules.tsv` assigns original object-file modules by the ordered rules
  in `scripts/port-plan/tables/modules.tsv`. An empty placement needs
  evidence. Generated crate names do not decide renderer or simulation ownership.
  The fifth column, `folder`, comes from the first matching rule for that
  crate in `scripts/port-plan/tables/folders.tsv`. Rules match the module
  without its library prefix. A blank folder leaves placement undecided.
- `owners.tsv` uses exact symbol names and recovered record names as keys.
  A view needs a traced base and at least one matching field. The minimum
  of four possible target accesses applies across the owner. Layouts
  without an established identity stay in `layouts.tsv` and `layout-fields.tsv`.
  Declared byte spans may cover only a prefix of a larger allocation.
- `fields.tsv` gives decimal offsets and byte widths. Conversion requires
  both to match. An unmatched access remains unresolved. Extraction
  conflicts appear in `extraction-rejects.tsv`.
  `geometry_part` and `geometry_section_info` retain the symbol names
  `GeometryPart` and `GeometrySectionInfo`. Widening is an extension policy.
  For `override:widen` rows, the original byte span identifies the source
  field. The core retains retail widths. The `extension` column names the
  provider of the wider `rust_type`, and `param` names the associated type
  selected by the app. For array fields it selects the element type.
  Blank cells leave the field independent of extensions. These rows come from
  `scripts/port-plan/tables/widen.awk` and take precedence over inferred
  fields. Use the cited decoder for packed bits, flags and sentinels.
  `sites.sh` lists overlapping reads and writes in `width-review.tsv` for
  known owners. Review the converted uses for narrowing casts, 16-bit
  comparisons and sign extension. This report cannot see register-only
  operations or accesses with an unresolved base.
- `ranked.tsv` orders owners by target access counts. Each read or write
  aggregate contributes to the upper bound when any accessor is a target
  and to the lower bound when all are. Named counts require a matching
  field. `summary.tsv` reports export totals separately. Region totals
  include accesses without recovered views and cannot serve as a denominator
  for these aggregates.

For exports produced with `analysis.access_sites`, run
`scripts/port-plan/tables/sites.sh EXPORT TABLES` against the same export
and its generated tables. `object-coverage.tsv` partitions target object
sites into exact matches, missing views, unknown owners, undeclared
offsets and width disagreements. `object-ranked.tsv` ranks known owners
by sites and `unplaced.tsv` ranks the remaining views. A read-modify-write
row counts once.

The Port plan workflow runs synthetic data through both scripts without a disc or private tables.

For symbol-based layouts, pass the private output directory followed by
the JSON from `h2 zword export` and the matching `annotations.csv` as
arguments three through five. This mode requires `jq`. `knowledge.tsv`
preserves the record catalog and `arguments.tsv` joins point arguments to
annotation names by address. The symbol mapping uses the exact C++ name
and repository source path to distinguish records with the same name.
Declared fields take priority over inferred names.

With the knowledge catalog, `tables/tag-fields.awk` follows named block
elements from mapped tag roots until no new records are reachable. It
splits eight-byte block descriptors into counts and typed pointers.
Tag references split into a group word and a datum index. Neither word
is a pointer to the payload. Existing runtime fields and extension
parameters take precedence. An ambiguous owner or inconsistent record
size stops the import. The catalog stays outside the repository.

`tables/records.awk` uses initializer allocation sizes for GameTime (36
bytes), GameGlobals (4,608) and PlayerGlobals (304) across all aliases.
It adds bitstream fields, vectors, matrices, datum array headers, session
peer indices and the common behaviour layer header. Behaviour-specific
payloads require a variant discriminator.

The generator projects game options and variant fields into GameGlobals
at their embedded offsets. It reads observer command offsets from the
seat validator and expands vector components in storage order. The
fog fields follow the view block writer and the frame ramp reader.

`tables/datum.awk` binds the knowledge catalog's player, effect and AI
records by declaration name and source path. It checks each stride,
preserves the pool salt at offset zero and records the retail capacity.
An array without a symbol uses its array type as the lookup key. Only
inferred view fields yield to overlapping declared fields. Conflicting
declared fields stop generation.

`tables/observation.awk` moves the matching fields of `PropDatum` at
offset 88 and `TrackingDatum` at offset 4 into one embedded `PropState`.
The 106-byte extent comes from `sim-ai/src/l2.rs`. A copy that also
includes the next two bytes does not extend the record. Conflicting
storage types or fields spanning the boundary stop generation.

`tables/records-extra.awk` binds global pointer slots to records using
the native allocation and access code. The slot is four bytes even when
the allocation size is unknown. Player controls have a 20-byte header
followed by four 148-byte records. The training text ID and shown flag
follow the four training records. An observed access alone does not set
the allocation size.
`tables/bindings.awk` reads global pointer slots from Rust declarations,
links fields to their pointee records, and represents arrays of pointers
with a separate slot type. Overlapping globals, conflicting field widths
and missing target records stop generation before publication.
The team relation root stores the count at byte zero and eight 20-byte
timers at byte four, followed by two pair bitsets. The command script
root uses the catalog's actor handles and countdowns. Each of the four
108-byte HUD user records stores shield strength at byte zero and nine
four-byte dashlights at byte 44. The current HUD record pointer sits at
byte 444 of the root, before the visibility byte and fade values.
Collision features have 256 slots per shape. Spheres start at byte 8,
cylinders at 8200 and prisms at 19464, with strides of 32, 44 and 108.
The replication
view holds 1024 entities at byte 36 with stride 20. The static aim-assist
array starts at zero and holds 64 targets of 96 bytes. Cloth vertex storage
spans bytes 32 through 4639 before the bitset. Its 128 slots describe capacity,
independent of the live vertex count.
The D3D namespace itself is excluded from object types. The concrete
device record uses the documented push-buffer layout. Network session
and observer arrays carry their element type, base offset and full extent.
The observer's 15 channels start at byte 168 with a stride of 1320 bytes.
Each observer channel embeds a 20-byte transport address at byte 92.
The separate 248-byte network channel embeds one at byte 112, where
its open routine copies five words from the incoming address. The first 16
bytes hold the address, followed by the port and signed length. Inferred
view fields starting beyond the address record are discarded. Explicit
out-of-bounds fields still stop generation.

The asynchronous work queue packs a slot and generation into the task ID
at byte 4 of each 64-byte entry. The active lightmap stores a group count
at byte 128 and its group pointer at byte 132. Only the pointer names a
pointee in the ownership tables.

An indexed pointer can point to a single element. The contact point and
path link each occupy 48 bytes per element. A full contact manifold keeps
four points and uses a separate temporary for the next candidate. In
contrast, the sound mixbin record contains eight 8-byte pairs followed by
its count. The antenna record contains room for 21 vertices including
the terminal point. These capacities do not determine live counts.
The portal stack begins with a count, then 256 records of 108 bytes
before the point count at byte 27652. A vertex declaration holds 16
attributes of 16 bytes each. The statistics owner has separate arrays
for 16 player records and eight team records, with strides of 28 and
18 bytes respectively.

Word-indexed flag sets use the number of 32-bit words needed for the
declared bit count. The cluster portal membership bits occupy the first
64 bytes before 512 signed list heads. The sound debugger's reference
bits precede the byte counters at offset 576. These layouts describe the
indexed storage without assigning a size to the enclosing type.

The miniport and device reference the same NV2A register type.
Only the register block has storage `device`. This marks memory-mapped
I/O for host reads and writes. The converter must skip generated
accessors and usage-derived fields for these records.

The `storage` and `capacity` columns describe existing storage. Unknown
values stay blank. A field's `pointee` identifies the referenced record
while the field retains its original byte width. The tables make no
changes to game memory, allocation or object identity.

Run `awk -f scripts/port-plan/tables/usage.awk owners.tsv fields.tsv usage-fields.tsv`
on private tables to report exact owner, offset and width matches. The
site weight is reads plus writes across the supplied export. Conflicting
widths stay separate from matches. A pointer disagreement needs review.
The generator takes names from scoped record declarations and documented
layouts. A usage-derived name or pointer alone cannot create a field.

The reliable queue array points to `NetworkConnection` records. The
constructor installs the connection vtable at offset zero and advances
by 2,428 bytes. The scoreboard's acknowledgement time and round-trip
measurement belong to that same record. The collision `Location` record
holds a leaf and two signed 16-bit indices for the cluster and BSP.

The actor behaviour layer's last 52 bytes carry the source marker
`union:per-state`. The current behaviour determines their interpretation.
The behaviour index, state and start tick remain independent header fields.

The Havok reference header declares two adjacent 16-bit words at offsets
4 and 6 for size and flags, then the reference count. A read spanning
both leaves their declared widths intact. The world's input source at
`+0xcc` supplies the island's input pointer and is distinct from the
collision record at `+0x254`.

Run `scripts/port-plan/tables/blockers.sh PRIVATE_DIRECTORY` from a clean
checkout to inventory the migration. `sites.tsv` records category, path,
line and evidence. `totals.tsv` and `crates.tsv` give matches and distinct
files. The all count includes every tracked Rust line under crates naming
`GuestMemory`. Outside excludes runtime and recompiler. Production further
restricts to source paths and skips common test modules and comments.

Read and write counts cover direct same-line method calls on the first
explicit guest-memory parameter. Candidates are scalar calls at a literal,
constant or base plus fixed offset. The five layout categories flag files
in known subsystems with guest type or mapping references. This lexical
screen can miss aliases, wrappers and multiline calls or count shadowed
names. Each candidate still needs a matching owner, all its readers and
writers migrated together, and replay evidence for identity and order.

### Existing native owners

Run `scripts/port-plan/tables/native.sh TARGET FUNCTIONS LEDGER PRIVATE_DIR`
with the target list, discovery’s `functions.tsv`, the typed port ledger
and the private table directory. The ledger columns are `address`, `symbol`,
`typed_owner`, `shim`, `patch` and `commit`. Use a full commit ID and a
source location like `crates/engine/sim-ai/src/pair_timers.rs:game_team_is_traitor`.

The generator checks ancestry and looks for a named declaration in the
source file. It derives the Rust path using conventional module names.
This does not resolve visibility, re-exports or conditional compilation.
The `rust` discovery column records incoming guest calls and resumes.
Endpoints without a typed ledger owner go to `native-unresolved.tsv`.

In `native.tsv`, the columns are `entry`, `crate`, `rust_path` and
`evidence`. Only the exact first token `proved` permits aliasing. By
default every owner is `unproved`. An optional fifth argument supplies
reviewed proof attestations as TSV with header `entry`, `crate`,
`rust_path`, `revision`, `status`, `proof`. Each must match the owner,
name the current full checkout revision, have status `proved` and cite
the accepted evidence. Approve only callable paths with replay coverage
for the required behaviour. Regenerate after changing revisions.

### Stage replayed Rust for review

Use the Port plan workflow's `port-plan-darwin-arm64` binary on a private
export. Keep the output and all image-derived inputs outside the repository.

```sh
port-plan -clean "$EXPORT" -tables "$TABLES" -signatures "$SIGNATURES" -targets "$TARGETS" -out "$NEW_DIRECTORY"
```

`README.tsv` has the columns `entry`, `name`, `signature`, `file`,
`replay_cases`, `paths_covered`, and `address_taken`. Entries are sorted eight-digit lowercase
hex target addresses. Each relative Rust file supplies one public function.
Both fractions use decimal counts with a positive denominator. All replay
cases must pass. The converter keeps rejected entries in a separate file.

The last column is exactly `0` or `1`. An address in the image or a possible
call from the host or refused code gives `1`. Intake treats legacy six-column
manifests as all ones and holds these entries for caller review. Clean bodies
may omit register results. Even a zero requires review of all direct Rust
callers together before integration. Never register a clean body at a guest
address. Indirect calls require a verified bridge or the lifted implementation.

`DIGEST` is the lowercase SHA-256 of the concatenated entry, tab, lowercase
file SHA-256 and LF for each row in order. Both files end in LF. This binds
addresses to source bytes. Replay metadata and signatures still require a
trusted producer.

Place `entry-copies.tsv` beside the target list. Its columns are
`entry`, `name`, `inside`, `inside_name`, and `sites`. Use a header-only file
when the analysis finds no secondary entries. Both addresses must be
targets. Intake rejects cycles and records the outermost `container` for
each `secondary-entry` in `intake.tsv`. These entries stay in the target
graph and share their container's module. Intake never stages a separate
source file for them.

The command joins raw signatures to `modules.tsv` and checks `native.tsv`.
It records every decision in `intake.tsv`. A pointer or reference in the
demangled declaration before the argument list requires review even when
the Rust body returns an integer. For known integer and boolean returns,
the manifest and source must both match the symbol's signedness and width.
A mismatch requires review even when the current callers use only the low
bits. Existing claims, incomplete path
coverage, missing placements, destination collisions and lexical screening
failures stay out of the candidate tree. Review each candidate's types,
callees and live callers before integrating it. Staging changes no game
sources and counts as zero replacements.
