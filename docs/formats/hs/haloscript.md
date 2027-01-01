# HaloScript in the retail Xbox cache

Status: Built. Code: `crates/formats/hs`. The [Rust VM](hs_vm.md) runs scripts. The format reader is unconditional.

`crates/formats/hs` reads the compiled scenario tables, recovers the executable's type
and builtin descriptors, and renders Lisp-like source. `h2 hs` prints source to
the terminal; no game scripts, extracted tables, or binary fixtures are build
inputs. Keep menu scripting running; it needs a small builtin subset.
A native VM with the retail evaluator's semantics lives in `hs::vm`; its
evidence, binding layer and disc validation are in
[engine/hs_vm.md](hs_vm.md). It is not yet wired into the game.

## Evidence and scope

Surveyed 2026-11-14/15 against the owner's `disc/halo2.iso`, cache build
`02.09.27.09809`. XBE SHA-256:
`03215919bb7163259257d361f4c7bf802a7ab12aa85e2689436369b5c427935d`;
title `4D530064`, certificate version 3, entry `0x002d0aee`.

Addresses below are guest VAs. Descriptive function names are assigned from
behaviour, not recovered debug symbols. Evidence is static instructions, tables,
and cache contents, not an execution trace.

Sources are the local executable and disc, inspected using this repository's
`h2 disasm` and bounded cache reader. The starting anchors and source-use policy
are [engine-map.md](../../retail/engine-map/README.md) and [map-format.md](../map/map-format.md).

The prior scenario schema supplied the initial `+0x1a8/+0x1b0` leads. The engine
map supplied the HS address window, pools and stride leads. No outside HS
layouts, opcode lists, implementation bodies, or XML were fetched, translated,
copied, or used as build inputs for this work.

**E** below means directly supported by inspected engine instructions/data.
**D** means tested against every disc map. **Inference** identifies an
interpretation with a narrower evidential limit. Bounds alone are not semantic
proof. The limited tables below each have their own evidence, rather than a
copied scenario child-block catalogue.

Reproduce instruction evidence with your own disc (the address/count are
examples, not an instruction dump):

```sh
cargo run -p cli --release -- disasm disc/halo2.iso 0x20a750 30
cargo run -p cli --release -- disasm disc/halo2.iso 0x209940 25
cargo run -p cli --release -- disasm disc/halo2.iso 0x2a0c40 30
```

## Scenario tables and per-table provenance

Descriptors are `u32 count, u32 guest_address`, except the strings descriptor's
count is bytes. Integers are little-endian. Each nonempty table starts on a
four-byte boundary. A zero count ignores the address.

In `crates/formats/hs/src/scenario.rs`, `Scenario::decode` bounds each span by
the supplied scenario payload. `Scenario::read` reads the descriptors from
the indexed scenario root and bounds each span by the map's ordinary metadata.

This allows a packaged map to append script tables while keeping the root in
place. Both paths preflight all five spans before allocating the tables.

| Table / scnr field | Layout | Provenance and evidence |
|---|---|---|
| Legacy syntax data, `+0x1a8` | Byte count/address; no supported body | Prior schema lead; **D:** byte count is zero on all 30 maps. Populated legacy blobs are rejected, not parsed as the runtime table. |
| Token strings, `+0x1b0` | Byte count/address; NUL-terminated byte strings | **E:** `0x002a09c1–0x002a0a2f` loads `scnr+0x1b4`, selects type 9 nodes, adds node `+0xc`, writes the resulting runtime pointer to `+0x10`. **D:** all needed string/symbol offsets terminate inside this blob. |
| Scripts, `+0x1b8` | Count/address; stride `0x28` | **E:** `0x00209244–0x00209284` walks count/pointer with 40-byte increments and tests kind at `+0x20`; `0x00209520` selects command-script kind 5 from the same table; `0x00209883–0x002098d0` evaluates root `+0x24`. Return type `+0x22` is read by `0x00209b2d–0x00209b40`. **D:** printable fixed names match script-call tokens; all kinds, types and salted roots validate. |
| Globals, `+0x1c0` | Count/address; stride `0x28` | **E:** `0x002090ff–0x00209229` reads descriptors and advances by 40; root at `+0x24`, type at `+0x20`. `0x00209a55–0x00209a6b` selects a scenario global's declared type. **D:** references' retained names agree with these definitions. `+0x22` is preserved without assigned meaning. |
| Script tag references, `+0x1c8` | Count/address; stride 8: FourCC, salted tag datum | **D:** all 2,307 records fit, resolve full tag IDs and match classes/ancestry using the existing map reader; all bytes pass codec symmetry. **Inference:** this adjacent dependency list is identified as script tag references from its contents/context; a specific runtime consumer of this scnr field has not been established. Do not infer residency or loading order from it. **V:** it lists every tag a tag-typed atom names (01b, 03a, 05a; syntax node `+0x10` below). |
| Runtime syntax slots, `+0x238` | Count/address; stride `0x14` | **E:** `0x0020a777–0x0020a783` passes these two fields to `0x0016b6b0`; that function publishes the data pointer, scans first-word salts and rebuilds occupancy. `0x0020a720–0x0020a727` sets node stride 20 and maximum capacity `0x9000`. **D:** all live links and roots resolve with full salts; all slots, including free slots, pass codec symmetry. |

A script definition is a 32-byte fixed name, `u16 kind`, `u16 return_type`,
`u32 root_datum`. A global definition substitutes `u16 value_type`, an
uninterpreted `u16`, then the initializer root. Name padding is retained.
The six script-kind name pointers at `0x0046fff8` identify startup, dormant,
continuous, static, stub and command_script; kind behaviour is corroborated by
initialisation and completion paths below.

### Syntax node wire record

| Offset | Width | Meaning / engine evidence |
|---|---|---|
| `+0` | u16 | Salt; zero means free. `0x0016b6f4` tests it while reconstructing occupancy. |
| `+2` | u16 | Builtin/script index on call nodes; original value type on literals. `0x00209946` selects builtin; `0x00209964` selects script; `0x00209a8f` supplies literal source type to conversion. |
| `+4` | u16 | Expression/result type; supplied to conversion at `0x00209a8b`; type 9 tested at `0x002a0a1d`. |
| `+6` | u16 | Flags: bit 0 atom, bit 1 scenario-script call, bit 2 global atom, bit 3 retained node. Tests at `0x00209a28`, `0x00209940`, `0x00209a2f`, `0x0020a923`. |
| `+8` | u32 | Next sibling datum. `0x00207d91–0x00207db6` traverses it; argument evaluator `0x00209e51` advances through it. |
| `+0xc` | u32 | Token-string offset where applicable; source-only offset otherwise. String fixup at `0x002a0a28`. |
| `+0x10` | u32 | First child datum for calls; value bits/global index for atoms. `0x00207d85`, `0x00209a35`, `0x00209a88`. An atom of a tag type holds the salted datum of the tag it names: `0x00209a88` hands the word to the cast `0x0020a290`, which returns it unchanged when source and result types match (`0x0020a293`), and a builtin such as `object_type_predict` (`0x002a2400`) tests it against -1 and indexes the tag entries `[0x004e3b44]` with its low word. **V:** on 01b, 03a and 05a every live non-global atom whose word equals a tag datum of the map (1,511, 458 and 542 of them) has type 32 `snd!`, 33 `effe`, 34 `jpt!`, 35 `lsnd`, 36 `jmad`, 38 (`bipd`, `mach`, `weap`) or 41 `mode`, and each datum is also in the script tag references (`+0x1c8`). The tag definition types the word `nodedata` (docs/formats/tags/tag-definitions.md). |

Datums encode low 16-bit slot, high 16-bit salt; `0xffffffff` terminates lists.
The engine often masks directly, but the host decoder validates the entire
handle. Free slots can contain `0xba` poison beyond their zero salt: attempting
to decode their remaining fields semantically invents corrupt links/types.

Observed live flag combinations are 8, 9, 10 and 13. Other supported combinations
have the same lower bits without the retained bit; unknown combinations fail.

For cache export and transplant, `tags::schema::Field::resolve` reads the
source type at `+2` on live literal atoms (flags 1 or 9, result type other
than 2). In the Xbox type table at `0x0046ff00`, type 11 is a string ID
and types 32 through 43 name tags. Extraction stores their text or tag key
so the builder can assign new indices and salts. Sibling and child links,
function names, global indices, nulls and free slots retain their bits.

A call node's child is a type-2 function-name atom; its sibling chain is the
argument list. The call and its name atom both carry the opcode. For bit-1 calls
that index selects the scenario script table, **not** the builtin table. Mapping
all type-2 atoms to builtins incorrectly gives hundreds of conflicting names.

Calls and argument links are a graph; validation rejects stale salts, free-slot
links, malformed heads and cycles, including in unrooted live slots.

Numeric/void atom `+0xc` values can point beyond the retained string blob; they
refer to discarded source, not retained text. Render their stored bits instead.

Type-9 runtime pointer words are also not portable cache pointers: use the
retained offset just as the engine's load-time fixup does. Some strings contain
non-UTF-8 bytes; the renderer preserves those as `\xNN`, not replacement chars.
Symbolic resource/object/AI/enum literals retain their original token spelling;
the renderer does not claim to decode every type's packed runtime value.

## Executable builtin and type tables

The actual retail function descriptor is smaller than an editor definition.
**There is no builtin-name pointer in it.** Searching for expected command names
and following the interpreter instead finds the following:

| Table | Layout / provenance |
|---|---|
| Builtin pointer table `0x004744e0` | 911 u32 guest descriptor pointers. **E:** interpreter indexes it at `0x0020994d`, calls descriptor `+4`, and reads return type through it at `0x00209b21`. **D:** all 911 descriptors/parameter types validate. Adjacent count word `0x0044f6bc` is 911, agreeing with pointer/descriptor extents. |
| Type-name pointer table `0x0046ff00` | 62 u32 pointers to NUL strings. Located from the type-name string at `0x00453f10` and pointer xrefs, then checked against typed descriptors and node values. **E:** conversion dispatch `0x0020a2c7` uses stride 62; literal and string handling corroborate scalar indices. A full parser using this name table is not claimed. |
| Script-kind names `0x0046fff8` | Six u32 string pointers, immediately after the 62 type names; startup/dormant/continuous semantics corroborated by interpreter branches. |
| External globals `0x00473468` | `0x41d` descriptor pointers; declared type u16 at descriptor `+0`, external value pointer at `+4`. `0x00209a41–0x00209a50` reads type; `0x0020a2e0` onward refreshes values. The catalogue reads types only. Names are not inferred for unused entries. |

Builtin descriptor fields:

| Offset | Type | Interpretation |
|---|---|---|
| `+0` | u16 | Return type index |
| `+2` | u16 | Flags; 0, 1 and 2 observed (844, 42, 25 entries). Exact bit-0 semantics unresolved. |
| `+4` | u32 | Evaluate guest VA; slot 3 is null, retained as such |
| `+8` | u32 | Optional usage/argument-help string pointer, **not the function name** |
| `+0xc` | u16 | Parameter count |
| `+0xe` | u16[count] | Parameter type indices; descriptor storage rounds up to four bytes |

Parameter interpretation is direct: wrapper `0x002a0c40–0x002a0c69` reads the
count at `+0xc`, passes the array at `+0xe` to `0x00209d50`, which checks argument
types and allocates four-byte result slots. Flags-2 special forms have custom
argument evaluation, so a zero parameter count does not mean zero arguments.
For example `sleep` has custom optional arguments, while `camera_set` has two
ordinary parameters, type 15 and type 7.

A compiled call that reaches a null evaluator fails at dispatch.
No inspected disc call reaches the null slot.

Builtin names are recovered at inspection time by joining each **builtin call**
index with its child token's string offset. Across all 30 maps this yields 390
names, without conflicting spellings for an index. The Map Pack's maps add
none. The XBE does not supply the missing names in this layout.
`Catalog::observe` retains the map-derived names in memory and rejects
conflicting evidence transactionally.

One map calls few of them, a multiplayer map hardly any. `Learnt`
(`crates/formats/hs/src/learnt.rs`) keeps the names each map's calls give,
with the map each is from. The names of several maps add up with
`Learnt::take`, which answers the indices two maps name differently and keeps
the first. Studio learns them from the whole disc and the Map Pack
([scripts.md](../../apps/studio/design/scripts.md)).

### Where a name comes from

`Naming::of(catalog, learnt, doc)` gives each builtin the surest name there is
and says which it is (`NameFrom`, `NameFrom::id`):

| Order | `id` | The name is from | Of the 921 |
| --- | --- | --- | --- |
| 1 | `map` | a call in the open map's scripts | |
| 1 | `host` | `HOST_BUILTINS`, the ten the host adds | 10 |
| 2 | `disc` | a call in another map's scripts (`Learnt`) | 390 with the map's own |
| 3 | `halo1` | Halo 1's builtin with the same types at the same place in the list | 101 |
| 4 | `doc` | the documentation listing the user chose | not counted |
| 5 | `code` | the engine's function behind the evaluator | 74 |

Without a listing 575 have a name and 346 have only their index. The table of
`halo1` and `code` names is `crates/formats/hs/src/identified.rs`, each row
with its index, return type and parameter types. A row names nothing when the
executable's descriptor is not the one it describes, and the `halo1` rows name
nothing at all unless every one of them fits: an executable with other tables
gets no names from them.

- A `halo1` row is a Halo 1 builtin whose return and parameter types are the
  descriptor's, between neighbours that are Halo 1's neighbours too. Where two
  descriptors could take the name, neither has it.
- A `code` row is the name of the engine's function at the descriptor's
  evaluator. It says what the builtin does, and a script may spell it another
  way. A body several builtins share, or whose name only describes a field,
  gives no name.
- An evaluator of `DISCARDED` does nothing in this game.

`Purpose::of(name)` (`crates/formats/hs/src/purpose.rs`) sorts the named
builtins into groups by their names, for a list to be read by.

### Builtins that share a name

Some names are two builtins': one takes more arguments than the other (going
to a point, and going to it within a distance). A call takes the one with as
many parameters as it has arguments. With none, the compiler says the counts
there are (`call.arity`); with two alike, it lists their indices
(`call.ambiguous`), and `#builtin:<index>` picks one. The editor's checks,
hover and signature help choose the same way.

### Builtin names from a documentation listing

`crates/formats/hs/src/script_doc.rs`. The editor's Scripts tab can name
more builtins from a script documentation listing that the user supplies:
the `hs_doc` text from their own copy of the retail editing kit for Halo 2
on MCC. The listing is read at run time from the path the user gives, and
is never stored, committed or quoted. `ScriptDoc::parse` reads each entry
as a signature line, `(<return> name <param> ...)`, followed by
description lines up to a blank line. A `;` line opens a section, and
entries after one that names globals are external globals. A text with no
entries is an error, not an empty listing.

`Naming::of` gives an entry's name to a builtin only when the
descriptor's return type and parameter types, by type name and in order,
are the entry's, and the pairing is not ambiguous:

- A builtin named by the maps, the host or Halo 1 whose entry has the same
  signature is an anchor.
  The longest run of anchors in the same order in both lists is kept.
  An entry that names a map-named builtin with other types is reported as
  a disagreement. That name never moves.
- Between two anchors, the unnamed builtins and the unused entries pair
  in order when there are as many of each and every pair matches.
  Otherwise a builtin takes an entry only when each is the only one
  between those anchors with that signature.
- An entry with optional, repeated or grouped parameters (`[<x>]`,
  `<x(s)>`) names nothing, and neither does a name the listing repeats. A
  flags-2 builtin reads its own arguments, so its parameter list is not
  its argument count: it takes no listing name.

Every other builtin stays `#builtin:<index>`. The listing's order and
format are matched against the user's copy when it is chosen. The editor
reports how many entries were read, how many agree with the map's names,
how many disagree and how many builtins were named.

The supported XBE is checked by title/certificate/entry, count and dispatch
instruction anchors, then bounded table reads. These are compatibility guards,
not a cryptographic identity check; modified executables with the same anchors
still require review. All function/type metadata is read from the supplied XBE.

## Menu requirements

The menu needs a small builtin subset. Inspect the exact subset at runtime with
`h2 hs mainmenu --builtins --disc disc/halo2.iso`. The tool reads the owner's disc;
no per-script call list or script-derived summary is retained here.

## VM structure recovered from the interpreter

- Nodes pool pointer: `0x004f9394`; thread pool: `0x004f9384`; global-value pool:
  `0x004f9380`; current-thread datum: `0x004f938c`; scheduler enabled byte:
  `0x004f9388`. Their data-array payload pointer is at `+0x44`.
- `0x00208ff0` allocates up to `0x140` (320) threads of `0x418` bytes and `0xc00`
  global slots of eight bytes. The first `0x41d` global slots are external
  globals. Scenario globals occupy subsequent slots. Node global-index bit 15
  selects external versus scenario global; it is not part of a scenario index.
- Thread `+0`: datum salt; `+2`: thread category byte; `+3`: flags; `+4`: script
  index (or -1); `+8`: signed wake time/state; `+0xc`: saved sleep state;
  `+0x10`: current frame pointer; `+0x14`: value storage; `+0x18`: start of the
  1,024-byte inline stack. Constructor `0x002097c0` establishes the root frame.
  Category zero is ordinary scenario execution. Other categories have distinct
  synchronous/transient/command paths; they are not all script-kind values.
- Frame `+0`: parent pointer; `+4`: current expression datum; `+8`: result
  destination; `+0xc`: u16 local byte cursor; locals begin at `+0xe`. Frame push
  at `0x00209aa0–0x00209acf` places the next frame at old frame + cursor + `0x10`.
  Return `0x00209ae0` converts the value to the expression's expected type
  (casts: `hs::castable`, below),
  writes through the saved destination and restores the parent frame. These
  are guest stack addresses, not Rust references.
- `0x002099f0` evaluates atoms immediately or pushes a call frame. Thread flag
  bit 0 marks first entry; `0x00209850` clears it before dispatch and passes
  that status to evaluate. Evaluators retain progress in frame locals across
  yields. Bit-1 call nodes take `0x00209bf0`, which evaluates the script root.
- New-map initialisation `0x002090a0` evaluates global initializers first and
  creates ordinary threads for script kinds 0, 1 and 2. Kind 1 starts with wake
  state -2 (dormant); other ordinary threads start at zero.
- `hs_update`, `0x00209310`, checks enabled state, reads tick count through
  `0x00510c54 +8`, enumerates occupied thread slots, skips category 4 and negative
  wake states, and runs threads whose wake time is <= current tick. This is
  called in the simulation tick by `0x00137fe0`, as documented in engine-map.
- On completion, startup/dormant threads receive -1; continuous threads retain
  their root frame and are eligible to start again on the next update
  (`0x0020997e–0x002099d5`). Transient category-2 threads are deleted. An idle
  scheduler therefore is not equivalent to removing scripting from the menu.
- Sleep evaluator `0x002087e0` evaluates a duration and optional script target.
  The positive duration path at `0x00208925–0x0020899a` converts authored
  30-Hz units through `1/30` at `0x0045dc6c` and the current tick rate at time
  globals `+2`, then adds current tick. It preserves an interrupted thread's
  previous sleep state in `+0xc` under thread flag bit 1. This is not evidence
  that the whole runtime is invariably 30 Hz.
- Wake helper `0x00209c80` leaves -1 completed/permanent-sleep threads alone;
  otherwise it clears wake time, restores a saved sleep state when flag bit 1
  is set, and has explicit frame-unwind handling for opcode `0x15` (the
  condition-wait evaluator at `0x002089b0`). Script-to-thread lookup is
  `0x00209e70`. A Rust VM must preserve dormant, completed and timed waits as
  distinct states; an OS-thread sleep is not an equivalent implementation.

The VM in [engine/hs_vm.md](hs_vm.md) reproduces these structures in
Rust; its stack bound is a host policy. No guest-compatible VM ABI is promised here. The
interpreter uses register arguments in several helpers; these notes must not
be turned directly into ordinary C calling conventions. Retain generated VM
execution until replacement behaviour is tested against a runtime trace.

## Validation and use

Run against a personally supplied disc:

```sh
cargo run -p cli --release -- hs --all --disc disc/halo2.iso
cargo run -p cli --release -- hs mainmenu --disc disc/halo2.iso
cargo run -p cli --release -- hs example_map --script example_script --disc disc/halo2.iso
cargo run -p cli --release -- hs mainmenu --builtins --disc disc/halo2.iso
```

A local `.map` path is accepted too; the XBE still comes from `--disc` (or
`H2_DISC`). `--builtins` reports statically reached signatures and guest evaluate
addresses. Script filtering prints one definition only. Missing/ambiguous script
names are errors.

The command writes source to stdout and accepts a closed output pipe.
Never commit redirected source or use it as a test fixture.

All 30 disc maps passed, including the shared resource maps and maps with only
free syntax slots. Aggregate counts: **338,867 slots; 295,322 live nodes;
5,297 scripts; 798 globals; 2,307 references**.

All live call indices resolve to one of the 911 builtin descriptors or
their scenario script definitions. No unrooted
live nodes or salt mismatches were found. Every retained table passes byte-for-byte codec symmetry, including 43,545 free slots, name padding and reserved words.

The decompiler preserves each call node and function-name atom as one Lisp
list, without collapsing implicit `begin` wrappers. `Scenario::decompile_each`
renders each global and script alone, with the byte span of every atom and
call name (`Token`), for the editor's linked source. Its independently tokenized
output contains exactly **295,322 reconstructed node occurrences**. This is a
**node-count** check, not a compiler capable of reconstructing original
salts, cache addresses, resource bindings or inferred types. Whitespace/comments
from original source are unavailable. Nonfinite reals use a lossless
`#real-bits:XXXXXXXX` notation; non-UTF-8 string bytes use escapes. These are
readable inspection forms, not a promise of unchanged H2EK compiler input.

Synthetic tests cover dead-slot poison and reserved-byte preservation, reference
wire order, salted/free/out-of-range links, cycles, malformed call heads, table
bounds/alignment, unsupported legacy blobs, script/global bounds, unknown
builtins/types, conflicting names, escaped byte strings, negative zero, script
selection, malformed source, and deep iterative traversal. No disc tests run in
the default suite; `hs --all` (and the optional example) explicitly opt into disc integration checks.

Verification commands:

```sh
cargo fmt -p hs --check
cargo clippy -p hs -p cli --all-targets --no-deps -- -D warnings
cargo test -p hs -p cli
```

`--no-deps` keeps lints in unrelated dependencies out of the check.

## Host limits and typed API

Token lookups inspect at most 4,097 bytes (4,096 bytes plus NUL); a longer or
unterminated token is an error. This bounds repeated scanning and UTF-8 checks
even when many nodes share one string offset. A blob is capped at 64 MiB.

Before decoding any record, the table reader checks every count and span:
65,535 syntax slots, 32,767 scripts/globals each, and 65,536 references.
Retail's node pool covers 36,864 slots (`hs::RETAIL_NODES`); the larger
limit is what the runtime provides for converted Halo 1 scenarios
(docs/games/h1/campaign/scripts.md, Syntax storage). The reference/string/output
limits reflect host resource policies.

Output appends check remaining capacity before writing,
including escaped atoms, definition headers and delimiters. The maximum source
size is 64 MiB; callers can request a smaller budget. Node expansion has a
separate bound for shared graphs.

Global indices must have canonical 16-bit storage: zero extension, or sign
extension for negative i16 external indices. The disc contains 906 sign-extended
external references; rejecting every upper word would reject retail maps.
Arbitrary upper bits are rejected.

Fixed-signature builtin calls check argument
count and expression types against the XBE parameters. Custom-argument forms
(flag 2) retain their custom evaluator contract; their arity/type rules are not
claimed to be validated by the fixed-signature check.

`Scenario`, `Catalog` and their invariant-bearing records expose read-only
accessors. `Scenario::expression(datum)` returns a borrowed `Expression`:
`Call`, `ScriptCall`, `Global` or `Atom`. Calls expose bounded child-datum
iterators. Script calls expose their target definition.

`Literal` distinguishes
void, boolean, real bits, short, long, byte string, function name and symbolic
values with their raw bits. Real bits preserve NaN payloads and negative zero.

The typed literal decoder dispatches on the original source type (node opcode),
with the function-name special case, and is shared by validation and rendering.
Use `validate(catalog)` before execution; a typed view alone is not a complete VM
semantic verifier. DAG sharing is preserved in storage and traversed without
recursion; emitted occurrences and unique node counts are reported separately.

`hs --all` performs codec symmetry plus a source node-count check, not compilation
back to a cache. `--builtins` traverses reachability without rendering source.
All HS output modes treat a closed output pipe as normal termination and
propagate other write failures.

## Host builtins

The host appends builtins after retail's table. `hs::HOST_BUILTINS`
(`crates/formats/hs/src/catalog.rs`) lists them by name, return type,
parameter types and usage; `Catalog::with_host_builtins` appends them at
indices `911 + i`, after the XBE's functions. Retail indices never move, and
the list only grows at its end. A host builtin has no descriptor or evaluator
in the executable (`Builtin::is_host`, evaluator 0), so the compiler resolves
it by name like any builtin, and the VM runs it only through a Rust body
bound by name, never through the guest. The game's script runtime
(`engine::hs_runtime`), Studio's script editor and `h2 scripts` build their
builtin table with them. `Scenario::without_host_builtins`
(`crates/formats/hs/src/without_host.rs`) puts a value in the place of each
call of one, for a map that goes to the original game
([xbox-export.md](../../apps/studio/xbox-export.md)).

| Call | Parameters (degrees, hours, seconds) | Effect on the render-only live sun, its clock, the clouds and the exposure |
|---|---|---|
| `(sun_set <yaw> <pitch>)` | real, real | points the sun (`sun_live::set`); stops a sweep |
| `(sun_sweep <from_yaw> <to_yaw> <seconds>)` | real, real, real | sweeps the yaw over `seconds` of game time (30 ticks a second) from the current tick (`sun_live::sweep`); a pause stops it |
| `(sun_strength <scale>)` | real | multiplies the sun's strength; 1 is the tag's (`sun_live::set_scale`) |
| `(sun_reset)` | none | gives back the tag's sun at full strength (`sun_live::reset`) |
| `(time_of_day_set <hours>)` | real | sets the clock hour, 0 to 24 and wrapped, keeping its speed (`sun_live::set_time`); drops a set yaw and pitch, like `sun.time` |
| `(time_of_day_speed <hours_per_second>)` | real | runs the clock in clock hours a game second; 0 holds it (`sun_live::set_speed`, `sun.time.speed`) |
| `(time_of_day_fade <hours> <seconds>)` | real, real | glides the clock from its hour to `hours` over `seconds` of game time, always forward through the day (past midnight when `hours` is earlier), then holds it at speed 0 (`sun_live::fade_time`, `Live::fade_at`); from 12 when no time is set; 0 seconds sets it at once; a later speed or hour replaces the glide |
| `(cloud_cover_set <coverage>)` | real | sets the clouds' coverage, clamped 0 to 1, as the `clouds.coverage` param does (`cloud_cover::set`, `sky_clouds::set_override`); stops a fade. No change to a layer in the place of painted clouds, whose cover is the painting's |
| `(cloud_cover_fade <coverage> <seconds>)` | real, real | glides the coverage from its value now to the target over `seconds` of game time (30 ticks a second; `cloud_cover::fade`, run each frame by `cloud_cover::advance`), then holds it; 0 seconds sets it at once; a pause stops it |
| `(render_exposure <stops> <seconds>)` | real, real | takes the exposure of a level with [Halo 3's](../../games/h3/materials.md#exposure) to `stops` over `seconds` of game time and holds it (`scripted_exposure::set`); nothing on any other level |
| `(render_exposure_fade_out <seconds>)` | real | gives the exposure back to the level over `seconds` of game time (`scripted_exposure::release`) |
| `(film_lights_set <darker>)` | real | a film's shot starts: no object has lights of its own, and all but those is `darker` stops darker (`film_lights::set`) |
| `(film_light_keep <object> <share>)` | object, real | leaves the object `share` of the level's light (`film_lights::keep`); a Halo 3 object only |
| `(film_light_add <object> <x> <y> <z> <red> <green> <blue>)` | object, six reals | lights the object from the side `x y z` points to (`film_lights::add`) |
| `(time_of_day_get)` | none | answers the clock hour as a real, 0 to 24, or -1 when no time of day is set or no hook is installed (`sun_live::time_now`) |

Each returns void, bar `time_of_day_get`, and never touches sim state. The engine has no render
dependency: `engine::hs_runtime::render_calls` turns a call into a `SunCall`
for the hook the game installs (`set_sun_hook`, from
`game::registration::register_sun_hook`). `time_of_day_get` asks a second
hook (`set_time_hook`) for the hour. With no hook installed a call does
nothing and logs once (`time_of_day_get` answers -1).

## Compiling source

`hs::compile(scenario, catalog, source, options)`
(`crates/formats/hs/src/compiler.rs`) turns `(global ...)` and
`(script ...)` definitions back into nodes in a copy of the scenario's
tables. A definition with the name of one in the scenario replaces it at
its index; any other is appended to its table. Problems come back as
`hs::Message`s with a 1-based line and column, the byte span and a
stable code; nothing is returned unless the whole source compiles and the
new tables pass `Scenario::validate`.

Nodes are written as the decoder reads them: a call node (flags 8, or 10
for a script call) whose data is its function-name atom (type 2, the
call's opcode, the name's token), the arguments chained through `next`.
A literal atom (flags 9) has its source type as opcode and its parent's
type as value type; a global atom (flags 13) has the global's declared
type as opcode and its index as data (`0x8000 | i` for a game global, as
the map's scripts spell it). A string literal's data is its own token
offset, which the load-time fixup replaces. Numbers have no token
(`+0xc` is `0xffffffff`); a short is stored zero-extended.

**Types.** A node's type is its parent's: a fixed builtin's parameter, a
script's return type, a global's declared type. A builtin with custom
argument evaluation (flags bit 1) has no parameter list. Its arguments
take the type this map's own calls of it give that position (first,
middle, last, or only): the call's own type where every call seen agrees
with it, else one type where every call seen has it, else the argument's
own type.

The disc run below measures this inference (**S**). A builtin
the map never calls takes the types its evaluator reads
(`Cx::special_form`, [hs_vm.md](hs_vm.md)), so scripts compile into a
scenario that has none.

`set` gives its value the global's type. In a comparison the VM reads both
operands as the left type (`0x002084c0`, `0x00208570`): the left one's type
goes to a name on the right, and two numbers both take the wider of their
types. A value of another type than its node's is accepted only where
`castable` has the cast.

`Options::externals` names the game's own globals for a map whose scripts
use none. `Scenario::engine_globals` reads them from a map that does.

**Literals.** `true`, `false`, `none`, integers (short where it fits,
long otherwise, or the type the parent wants), reals and `#real-bits:`
are read by their form; quoted strings take the decompiler's escapes. A
symbolic literal (types from `script` on) resolves, in order, through the
caller's `Options::resolve` (the scenario's names as they are, read by the
editor), as this map's scripts already spell it for that type (harvested
from the existing nodes), then a script by its index. Anything else is an
error naming the type.

Where an object is wanted (`object` to `scenery`), the resolver is asked
for that type and then for its name type (`object_name` to
`scenery_name`), which becomes the literal's source type: the VM converts
an object only from a name ([hs_vm.md](hs_vm.md), "Casts"). An
`object_list` takes an object's name or an `ai` name; a name both have is
an error.

**Slots and strings.** Nodes that only replaced definitions reach are
freed (salt zero). New nodes take free slots in order, then new slots, up
to `RETAIL_NODES` or the scenario's own size; past it the compile is
refused with both counts. Salts count up from the largest in the table,
with bit 15 set. A token the string data already holds keeps its offset;
new tokens are appended, and existing offsets never move.

**Writing the result.** `hs::table_writes::writes(header, base, old,
new)` turns two sets of tables into a save's writes, by the scenario
header's five `(count, address)` pairs: a table no longer than the map's
is patched in place, run by run, and one that grew is a whole copy for
the save to append; it first checks that the new tables write out and read
back as the same bytes and graph (`Scenario::verify_written`). The Studio
side is in [rich-editors.md, "Scripts"](../../apps/studio/rich-editors.md#scripts).

**Round trip.** `hs::first_difference` compares two expression trees in
shape, opcode, type, flags and data (string literals by their bytes,
function names by spelling). On invented tables every construct the
decompiler prints compiles back to equal nodes and the same source
(`compiler/tests.rs`). On a disc, the opt-in run compiles every retail
definition from its decompiled source alone and reports the share that
round-trips:

```sh
H2_DISC=disc/halo2.iso cargo test -p hs --release --test compile_disc -- --ignored --nocapture
```

**Without the executable.** `Catalog::of_map(scenario)`
(`crates/formats/hs/src/interface.rs`) is a catalogue for compiling into a
map with no game executable at hand, as a package build does. It holds the
types and the calls a cutscene uses: control, objects, cameras, fades,
sounds, effects, animations.

The map's own scripts add theirs: a builtin
whose calls all have one shape gets those parameters, and one called in
different shapes is taken without a parameter list. A call neither has is
`call.unknown`, unless the catalogue is told of it: `Catalog::signature`
gives a function's name and types from the executable's catalogue, and
`Catalog::teach` takes them. A level's document carries them for the scripts
it changes
([level-document.md](../../tools/scenario-edit/level-document.md#the-scripts)).

**Tables from a tag.** `Scenario::from_tables(nodes, strings, scripts,
globals, references)` reads the five tables from their bytes, with no cache
around them. `Scenario::calling_after(caller, called)` makes one script run
another when it is done: the caller's body goes into a `begin` with the call
after it. The caller is a `startup`, `dormant` or `static void` script, since
a `continuous` one never ends and another's value is its last line.

## Casts (E)

`0x0020a290(value, to = cx, from = dx)` converts every evaluated value to
its node's type. Literal atoms use their source type (node `+2`,
`0x00209a88`), globals use the global's type (`0x00209a33`) and calls use
the return type (`0x00209ae0`).

`hs::castable(to, from)` and `Vm::cast` share the [VM's conversion
rules](hs_vm.md#casts) through `vm::convert::classify(from, to)`.
The validator rejects `Cast::Invalid`, a call through an empty slot in the
62 × 62 dispatch table. `Scenario::unrunnable` lists the reached nodes
with invalid casts, out-of-range builtin indices or missing evaluators.

V: none on the 30 retail scenarios (`tests/casts_disc.rs`).
