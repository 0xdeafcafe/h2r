# The call and data graph

Status: Built; the code and its tests are written but not yet compiled or run (see "Not verified").
Code: `crates/recompiler/analyze/src/access.rs` (the facts), `crates/apps/cli/src/graph/` (`build.rs`, `model.rs`, `query.rs`). Tests: `access.rs` (`mod tests`), `crates/apps/cli/src/graph/tests.rs`.
Switch: none. The `sqlite3` tool must be on `PATH` (it ships with macOS).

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
   │ h2 graph callers | callees | path | reach | touches | regions | boundary | vital
   ▼
text, or --json
```

## Commands

`<fn>` is a point or library name, or a hex address; an address inside a function means that function. `--direct` drops the `ref` and `vtable` edges. `--db FILE` picks another database. `--json` prints the result as JSON.

| Command | Answers |
|---|---|
| `build <xbe\|iso> [--no-symbols] [--symbols-db DIR]` | writes the database |
| `callers <fn> [--depth N]`, `callees <fn> [--depth N]` | who calls it, whom it calls, N levels (default 1); `callees` also counts indirect call sites in the closure |
| `path <a> <b>` | the shortest chain of edges, with the kind of each |
| `reach <fn> [--limit N]` | the closure: functions and bytes by side (lifted, rust, dropped) and the edges crossing between lifted and Rust |
| `touches <region\|addr> [--span BYTES]` | functions reading or writing a region, or the bytes `[addr, addr+span)`: absolute accesses and accesses through the pointer stored there |
| `regions [filter]` | the named regions with the number of access rows at each |
| `boundary <set>` | the interop surface of owning a set in Rust (below). `<set>` is `@owned` (everything replaced now), a file (one function per line, `#` comments, names allowed) or `a,b,c` |
| `vital [--root fn] [--top N] [--side lifted\|rust\|dropped\|all]` | functions reachable from the root (default the game tick, `0x137fe0`) ranked by calls from tick functions, then by tick functions they reach; default side `lifted` |

## What is recorded

| Table | Rows | From |
|---|---|---|
| `functions` | entry, end, bytes, section, how found, name, side | `analyze`; names from `guest_layout::points` and `symbols`; side from the overlay |
| `calls` | caller, callee, kind, first site, count | kinds `call`, `tail`, `branch`, `switch` from the CFG; `ref` when the code holds the callee's address; `vtable` for each slot of a table of code pointers the code names |
| `indirect_calls` | caller, site, how resolved, global, offset | `access::CallVia` |
| `accesses` | function, base, offset, absolute or through a pointer, size, read, write, array, first site, count | `access::collect` |
| `regions` | name, address, size, kind, doc | `guest_layout::global::GLOBALS`, `guest_layout` and sim-bridge address constants, doc headings that cite a data address |
| `owners` | address, side, point, feature, label, hook kind, source | the boot plans (`boot::registration::plan_facts`), host answers, and the declared guest callees (`Replaced::calls`) |

### Data accesses

`access::collect` walks each block with the registers it has learned, from `[G]` loads and data-section addresses. A memory operand is one of:

| Operand | Recorded as |
|---|---|
| `[G]`, `[G + i*s]`, or `[r + d]` with `r` a data-section address | absolute access at that address (array when indexed) |
| `[r + d]` with `r` loaded from `[G]` | access to the region `G` points at, at offset `d` (`ptr`) |
| `[esp + d]`, `[ebp + d]`, unknown base | not recorded |
| `fs:` and `gs:` operands | not recorded |

Indirect calls are `vtable` (`mov r,[G]; mov v,[r]; call [v+slot]`), `field` (`call [r+off]` with `r` from `[G]`), `variable` (`call [G]`, or `call r` after `mov r,[G]`), `table` (`call [G + i*4]`) or `unresolved`. Block-local tracking means a pointer loaded in one block and used in another is not followed, and any call clobbers `eax`, `ecx` and `edx`.

### Sides

| Side | Meaning |
|---|---|
| `rust` | a replaced entry in a boot plan (`replaces_guest_at`): Rust runs in its place |
| `dropped` | out of the lift: reachable only through replaced code (`emit::pruned::Replaced::keep`) |
| `lifted` | compiled from the retail code |

A declared guest callee is a lifted function Rust calls; it has an `owners` row with side `guest_call`.

## The boundary

`boundary` takes the functions to own in Rust and lists what a generator has to cover, counting only functions that stay in the lift (not `dropped`).

| Output | Meaning |
|---|---|
| `calls_out` | callees outside the set, with the inside callers: Rust calls into the lift |
| `calls_in` | entries in the set called from outside, with the outside callers: the lift calls into Rust |
| `shared_data` | regions touched by both sides, with each side's readers and writers; `both_write` flags regions both write |
| `indirect_calls` | indirect call sites inside the set and how far each resolved |

## Ranking

`vital` walks forward from the root over every edge kind. Per function it reports tick callers (distinct callers inside the closure), tick descendants (functions it reaches inside the closure), depth, regions touched and all callers. The sort is tick callers, then tick descendants, then address.

## Not verified

- The code and tests are written but not compiled or run.
- The database builds by piping SQL to `sqlite3`; the queries read it with `sqlite3 -json`. No test runs the tool.
- Regions have no extents except where a source gives one, so a region matches by its start address (`--span` widens it by hand). Store address lists that are arrays rather than constants are not read.
- Pointer tracking stops at block ends and calls; vtable calls through an object held in a local are `unresolved`.
