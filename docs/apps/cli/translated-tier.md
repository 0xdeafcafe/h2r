# Hybrid porting: cut, rewrite, port, prove

Status: Partly built. `h2 graph cut`, `h2 graph brief` and the rewrite tool `h2 port plumb` are built; `ports/clusters.toml` and `ports/names.toml` have their formats here but no committed file yet, and the per-function differential is a design.
Code: `crates/apps/cli/src/graph/` (`analysis.rs` `cut`, `brief.rs`), `crates/apps/cli/src/port/` (the rewrite tool), `crates/rewrites/engine/tests/sim_parity.rs` (tick parity). Tests: `crates/apps/cli/src/graph/tests.rs`, `crates/apps/cli/src/port/tests.rs`.
Switch: none.

Lifted code moves to Rust one graph cluster at a time, in the area the graph
scopes (simulation and rendering now). A tool does the mechanical plumbing;
an agent writes the logic as structured, idiomatic Rust from a generated
brief; tick parity proves the cluster exact before its lifted code is
pruned. The one rule: a cluster is lifted or Rust, never half of each.

| Step | Who | Tool | Output |
|---|---|---|---|
| 1. Scope | coordinator | `h2 graph clusters`, `h2 graph cut` | a pinned cluster in `ports/clusters.toml` |
| 2. Brief | tool | `h2 graph brief <id>` | one markdown page: members, disassembly, cut, globals, existing Rust |
| 3. Port | agent | the brief, `guest-layout` | the cluster's functions as Rust |
| 4. Plumb | tool | the rewrite tool ([below](#the-rewrite-tool)) | cut calls, guest calls and field offsets in their one form |
| 5. Prove | tests | the rungs ([below](#exactness)) | each function `proved`, `unreached` or `failed` |
| 6. Flip | coordinator | `tier = "rust"`, the prune | the members leave the lifted image |

```text
 h2 graph build ──► graph db ──► clusters / core / cut ──► ports/clusters.toml (pinned)
                                                                │
                         guest_layout::points, layout!, GLOBALS ─┤
                                                                ▼
                                                      h2 graph brief <id>
                                                                │ agent
                                                                ▼
                                                   Rust port (draft) ──► rewrite tool ──► Rust port
                                                                                              │
                                     function differential ◄─────────────────────────────────┤
                                     tick parity (sim_parity.rs) ◄───────────────────────────┤
                                     h2 sim diff ◄───────────────────────────────────────────┘
```

| Tier | Written by | Proved against |
|---|---|---|
| lifted | `emit` (C) and `clif` | the instruction oracle ([oracle.md](../../recompiler/oracle/oracle.md)) |
| Rust port | an agent, plumbed by the rewrite tool | the lifted cluster on `ir::interp` ([exactness](#exactness)) |

## Scope and membership

`h2 graph clusters` proposes communities; `h2 graph cut c<id>` scores one
(calls in, calls out, data both sides write, unresolved indirect calls).
Louvain ids move between runs, so membership is pinned by hand.

`ports/clusters.toml` (committed) holds one table per cluster.

| Key | Holds |
|---|---|
| `name` | the cluster's name: its most central named point, else the region most members touch |
| `area` | `sim` or `render`: the area `h2 graph cut` scoped it from |
| `members` | address ranges, `["0x000e01d0..0x000e0a40", "0x000e5d50"]` |
| `tier` | `lifted` or `rust` |
| `module` | the Rust module the port lives in, `sim-objects::biped` |

A recluster never moves a function between pinned clusters; a change to
`members` is a deliberate edit, scored with `h2 graph cut` first. A cluster
too large to port in one lane is split in the manifest, and the halves flip
one at a time.

A first cluster is chosen by these rules, in order.

| Rule | Read from |
|---|---|
| under the tick, entered by at least three parity scenarios | `h2 graph reach`, the trace index |
| 20 to 150 functions | `h2 graph clusters` |
| the smallest cut among those: few calls in, no region both sides write | `h2 graph cut` |
| no unresolved indirect call inside | `cut`'s `indirect_calls` |
| a hand port exists for one of its functions | the brief's "Existing Rust" |

**S**: the biped movement cluster around `BIPED_UPDATE` fits; its facing
update has a hand transcription (`crates/rewrites/sim-objects/src/biped/facing_update.rs`).

## Names

`ports/names.toml` (committed) holds addresses and names only, as named
research points.

| Entry | Example | Used by |
|---|---|---|
| a function with no point | `[fn."0x000e5d50"] name = "biped_step_facing"` | the brief, rule 2 |
| an argument or local | `[fn."0x000e01d0".args] object = "Object"` with its view type | rule 3 |
| a global with no `GLOBALS` entry | `[global."0x004e8c10"] name = "biped_globals"` | the brief, rule 2 |

Function names come first from `guest_layout::points` (`points::by_base`),
then `names.toml`. Field names never go here: they go in a `guest-layout`
`layout!` view or the tag definitions, where every port reads them.

## The brief

`h2 graph brief <cluster id | fn> [--image F] [--limit N] [--db F]`
(`crates/apps/cli/src/graph/brief.rs`) prints one markdown page; `--json`
prints the same data. A function no stored cluster holds is briefed alone.

| Section | Contents | Source |
|---|---|---|
| Functions | address, name, side, bytes, point signature and evidence page | the graph's `functions`, `points::by_base` |
| The cut | calls out and calls in with edge kinds; each far side `already Rust`, `lifted` or `dropped`; indirect call sites | the graph's `calls`, `indirect_calls` |
| Globals touched | name and kind, offsets, readers, writers, and how many functions outside write it | `accesses`, `regions` |
| Existing Rust | each member's owner rows: `rust`, `hook`, `guest_call`, with feature and source | `owners` |
| Disassembly | each member in `h2 disasm`'s format, calls and jumps to functions labelled `inside` or `cut, <side>`, absolute operands and immediates named by region | the image the database was built from, or `--image` |

The disassembly reads the bytes from `[addr, end)` of each function, at
most `--limit` instructions (4,000). Without an image it is left out by
name.

## The rewrite tool

The tool turns a draft port's plumbing into the one form each kind of
plumbing has, so agents spend their tokens on logic and every port reads the
same. It rewrites by text span: only the matched expression changes, the
rest of the file keeps its bytes. It is idempotent.

**Command.** `h2 port plumb <cluster id> [--check] [--json] [--db F]`, code
in a new `port` module beside `graph` in `crates/apps/cli/src/`, parsing with `syn` 2 (`full`, `visit`) and
`proc-macro2`'s `span-locations` for byte offsets.

### Inputs

| Input | Gives | Read how |
|---|---|---|
| `ports/clusters.toml` | the cluster's members, `module` and `tier`, and every cluster's tier | TOML |
| the graph database | each callee's side, the cut | `model::Model::load` |
| `guest_layout::points::ALL` | point name, address and `Sig` (argument `Loc`s, return, `ret n`) | linked: `cli` depends on `guest-layout` |
| `guest-layout`'s `layout!` invocations | `(view, KONST, field, offset, type)` per field | parsed from `crates/hooking/guest-layout/src/**.rs`; `FieldInfo` lacks the constant's name |
| `guest_layout::global::GLOBALS` | global names by address | linked |
| `ports/names.toml` | names and view types for arguments and locals | TOML |
| the port's files | every `.rs` under `module` | `syn::parse_file` |

### Outputs

| Output | When |
|---|---|
| the files rewritten in place | default |
| exit 1 and the diff, files untouched | `--check` (CI and lanes) |
| a report: per rule, sites rewritten and sites left with the reason | always; `--json` for the coordinator |
| `ports/registration/<cluster>.rs`: one `replaces_guest_at` (or `implement_async` for a point) per member the cut's `calls_in` enters | rule 1 |

`ports/clusters.toml` is `[[cluster]]` rows of `id` (`12` or `"c12"`),
`module` (a directory, or a file stem, relative to the repository) and `tier`
(`"lifted"`, the default, or `"rust"`). `ports/names.toml` has a
`[functions]` table (`"0x000c4410" = "NAME"`) and a `[views]` table
(`"fn.var" = "Unit"`, or `"*.var"` for any function). `--ports <dir>` moves
both, and `ports/registration/`, off `ports/`. A field's size is read from
primitive types only (`u8` to `u64`, `i8` to `i64`, `f32`, `f64`, `bool`); a
field of another type never matches.

A site the tool can't rewrite stays as written and is a report row, never a
guess: `no point at 0x..`, `Sig has ecx, call sets none`, `no field at
Unit+0x3dc size 1`.

### Rule 1: calls across the cut

| Callee | Draft | Rewritten |
|---|---|---|
| a member of this cluster, or of a `tier = "rust"` cluster | `h.call("..", GuestCall::new(0xe5d50).ecx(u).args(vec![a, b])).await` | `biped::step_facing(h, u, a, b).await`: arguments in the order of the callee's port signature, values from the registers and stack slots its `Sig` names; `eax`, `al` or `st0` of the answer is the return value |
| a member, called by lifted code (`calls_in`) | nothing | a registration row in `ports/registration/<cluster>.rs` naming the point and the port function |

The port function is named by its point: the lower-cased point name, bare
inside the cluster's own module and `module_leaf::name` for a member of
another `tier = "rust"` cluster. Registration rows read
`reg.implement_async(&points::NAME, "NAME", |cx| Box::pin(leaf::name(cx)));`,
one per member that lifted code (a caller whose side is `lifted`) enters.
Only the call expression changes; what the draft does with its answer is
the agent's. The callee's port signature comes from its `Sig`. A member with no point
gets none and its calls stay guest calls until it has one (the report names
it).

### Rule 2: guest calls

| Draft | Rewritten |
|---|---|
| `GuestCall::new(0x000c4410)`, or a local `addr::F_C4410` constant | `GuestCall::new(points::UNIT_NEW.base)` |
| the label argument of `h.call(label, ..)` | the point's name, `"UNIT_NEW"` |
| registers and stack arguments | unchanged, checked against `Sig`: every register argument set, `args.len()` equal to the stack arguments, a set register the `Sig` lacks reported |

A target with no point and a `names.toml` name is rewritten to a named
constant in the module's `addr` block; with neither it is reported. A local
`addr` constant no call uses after the rewrite is deleted.

### Rule 3: raw field access

| Draft | Rewritten |
|---|---|
| `h.read_u32(unit.wrapping_add(0x134))`, `h.read_u32(unit + 0x134)` | `h.read_u32(Unit::FLAGS.at(unit))` |
| `h.write_u16(obj.wrapping_add(0x3c), v)` | `h.write_u16(Object::<KONST>.at(obj), v)` |
| `g.read_f32(p + 0x44)` where `p` has no known view | unchanged, reported as a raw access |

A base has a view when it is an argument or local typed in `names.toml`, or
is bound by `let x = View::at(..)` and used as `x.addr`. The rewrite applies
only when the view declares a field at exactly that offset whose size
equals the access width; `Off::at` is `wrapping_add`, so the access is
bit-identical. Each reported raw access is a candidate field for
`guest-layout`, and the per-cluster count is a ratchet that only falls.

## What the agent writes

The brief is the agent's whole input. The port is structured Rust: `if`,
`loop`, `match`, named locals, views from `guest-layout`, no `match pc`
dispatch, no register locals. It keeps retail's arithmetic exactly.

| Retail | Port |
|---|---|
| integer arithmetic | wrapping, at retail's width |
| x87 and SSE floats | the float rules of [sim-rewrite.md](../../rewrites/sim-rewrite.md) "Float rules for every Rust sim kernel"; `st(0)` crossing a call is `F80` |
| a frame slot whose address escapes | kept at its retail address below the entry `esp` (`GuestCall::reserve`) |
| a call to a lifted function | a `GuestCall` through the module's `Callout`, as today; rule 2 normalises it |
| a store the port alone touches | still guest memory until the cluster has flipped ([sim-world-design.md](../../rewrites/sim-world/sim-world-design.md)) |

Ports follow [sim-rewrite.md](../../rewrites/sim-rewrite.md) §1 "Headroom". Calls into
lifted code use the existing async `GuestCall` path; guest threads keep
their current stacks.

## Exactness

Exact means bit-identical to the lifted cluster at every observable point:
memory outside the dead stack, results, FP state (bar E of
[sim-rewrite.md](../../rewrites/sim-rewrite.md) "Determinism and exactness").

| Rung | Compares | Runs | Covers |
|---|---|---|---|
| 1. Function differential | each port against `ir::interp` on captured entry states: memory, results, FP state | `cargo xtask test -p <crate>`, the `*_differential.rs` pattern in `crates/rewrites/engine/tests/` | every function a trace reaches |
| 2. Tick parity | the tick with the cluster ported against the lifted `GAME_TICK` on the interpreter | `crates/rewrites/engine/tests/sim_parity.rs`, `scripts/sim-parity.sh` | call order, frames, the cut |
| 3. Run digests | arena digests of whole scenarios | `h2 sim diff` | long runs, RNG order |

Entry states for rung 1 come from the parity traces: while the oracle runs
a trace it records, per function, the first N distinct entry states
(registers, FP state, the pages the call reads).

| Status | Meaning | Ships |
|---|---|---|
| `proved` | rungs 1 and 2 pass with at least one state | yes |
| `unreached` | no trace enters it | yes; logs a gap once by name on first call (`logging::gap!`) |
| `failed` | a rung differs | no: the cluster stays lifted |

## How a cluster flips

```mermaid
flowchart LR
  P[pinned, lifted] --> B[brief] --> D[ported, plumbed] --> R[rungs pass] --> F[tier = rust] --> X[members pruned]
```

| Step | Action | Check |
|---|---|---|
| 1 | pin the cluster in `ports/clusters.toml` | `h2 graph cut` on its members |
| 2 | `h2 graph brief c<id>` | every member named, or named in `names.toml` |
| 3 | the agent writes the port in `module` | `cargo check` on the crate |
| 4 | `h2 port plumb c<id>` | `--check` clean; the report's raw-access count no higher than before |
| 5 | rungs 1 to 3 | no `failed` function |
| 6 | set `tier = "rust"`, land `ports/registration/<cluster>.rs` | `h2 graph build`: every member `rust` or `dropped` |
| 7 | the prune drops the members from the lifted image | `h2 graph reach` from the entries finds no lifted member |

## Rules and limits

- A cluster flips whole. No member stays lifted after `tier = "rust"`.
- A port never routes an unhandled case back to the lifted function.
- Plumbing is changed by changing the rewrite tool or its inputs (points,
  `layout!` fields, `names.toml`), not by hand after the tool has run.
- Committed inputs hold addresses and names only. Disassembly and briefs
  are printed on demand and never committed.

## Not verified

- The rewrite tool, the two TOML files, the registration output and the
  per-function entry-state capture are designs; the next lane builds the tool.
- `h2 graph brief` has run only on the synthetic models in `tests.rs`, not
  on a built database.
- The cluster sizes and cuts with the current weights ([graph.md](graph.md) "Not verified").
- How many functions the current parity scenarios reach, which sets how
  many ship `unreached`.

## Related

- [graph.md](graph.md): `clusters`, `core`, `cut`, `brief`, `touches`.
- [sim-rewrite.md](../../rewrites/sim-rewrite.md): bar E, the float rules, the verification ladder, Headroom.
- [lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md): the groups and the order ports follow.
- [sim-world-design.md](../../rewrites/sim-world/sim-world-design.md): the stores ports own after a flip.
