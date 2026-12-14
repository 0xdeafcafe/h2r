# The Ghidra project

Status: Built. The export and its tests need no Ghidra; the apply script and `h2 ghidra build` run on the owner's machine and are not covered by a test (see "Not verified").
Code: `crates/apps/cli/src/ghidra/` (`export.rs`, `scan.rs`, `build.rs`), `scripts/ghidra-scripts/` (`ApplyH2Knowledge.java`, `ExportH2Gzf.java`, `ExportFunctions.java`). Tests: `crates/apps/cli/src/ghidra/tests.rs`.
Switch: none. `GHIDRA_HEADLESS_MAXMEM` (default 8G here) is Ghidra's own.

A Ghidra project of the retail XBE that carries what the repository knows about it: what each address is called, how it is called, which Rust code stands in for it and where the evidence is written down.

```text
repo sources                    h2 ghidra export                  Ghidra (headless)
 guest_layout::points  ──┐
 boot plans (3 profiles) ┤                                       analyse (first import)
 analyze (starts, ends)  ├──►  disc/ghidra/h2-knowledge.json ──► ApplyH2Knowledge.java ──► h2 project
 symbols (XDK names)     │                                       ExportH2Gzf.java      ──► disc/ghidra/h2.gzf
 record!/layout!, tag defs
 docs/**/*.md headings   ┘
```

Everything the commands write stays under `disc/`. A Ghidra project, an export or an archive holds bytes of the disc, so none of it goes in git (CONTRIBUTING.md).

## Commands

| Command | Does |
|---|---|
| `h2 ghidra export [--out FILE] [--xbe FILE] [--no-symbols] [--db DIR]` | writes the knowledge as JSON (default `disc/ghidra/h2-knowledge.json`) and prints the counts. Without `disc/default.xbe` the JSON has no functions, prune state or library names, and says so in `notes`. |
| `h2 ghidra build [--project DIR] [--json FILE] [--gzf FILE] [--no-symbols] [--db DIR] [--verbose]` | extracts `default.xbe` if `disc/` lacks it, runs the export, imports it into the project `h2` (auto-analysis) when the project has no program of that name, else opens it with `-noanalysis`, applies the JSON and writes `h2.gzf`. Prints the apply counts. Logs go to `h2-build.log` and `h2-gzf.log` in the project directory. |

`build` runs `.tools/ghidra_12.1.4_PUBLIC/support/analyzeHeadless` (from `scripts/setup-ghidra.sh`) with a JDK 21 or later (`JAVA_HOME`, else macOS `java_home`). Stop the resident Ghidra that `scripts/ghidra` starts first; two processes cannot open one project.

`scripts/ghidra-export.sh` still writes the function list `h2 analyze --against` compares with; it runs `ExportFunctions.java`.

## What the JSON holds

`version` is 1; a script refuses another version. The file is the same for the same inputs: every list is sorted and there is no timestamp.

| Key | Rows | From |
|---|---|---|
| `functions` | start, end, section, how found, `prune` (`kept` or `dropped`, with `dropped_by`) | `analyze` starts, the CFG's last block end, the lift's keep set (`emit::pruned::Replaced::keep`) |
| `points` | address, name, aliases, `function` or `site`, argument and result locations, bytes the callee pops, hot, class, doc page | `guest_layout::points::ALL`, `point_shapes::DECLARED`, `abi::OVERRIDES`, the points the plans name |
| `owners` | address, point, feature, label, hook kind, `replaces_guest`, `replaced`, `crates/...rs:line`, boot profiles | `boot::registration::plan_facts`, `host_answers` |
| `libraries` | address, XDK name, library, build, LTCG | `symbols::identify` |
| `labels` | address, name, `global` or `const`, doc, `code` or `data` | `guest_layout::global::GLOBALS`, the image-address constants of `guest_layout` |
| `structs` | name, size, fields (offset, name, type, count) | `record!` and `layout!` declarations in `crates/` |
| `tags` | the same, with block and embedded structs as their own rows | `tags::defs::Defs::builtin()` |
| `docs` | path, line, heading, addresses | `docs/**/*.md` headings with an address in backticks |

Argument locations are `eax`, `al`, `ax`, `ecx`, `edx`, `ebx`, `esi`, `edi`, `xmm0`, `xmm5` or `stack N`, the N-th dword at `[esp + 4 + 4N]` at entry.

Owners come from the three boot profiles (window, playback, host) with default switches, merged: a row lists the profiles that hold it. `hooks::Hook`, `tick::Row` and `render_rows::Row` carry `source`, the `std::panic::Location` of the builder call (`Raw::implement`, `before`, `after`, the tick and render rows, `Frame`, `Game`); those methods are `#[track_caller]`. Rows made by `Builder::replaces_guest_at` have no hook and no source. `host_answers` rows identify the layers that answer library entries (`host:bink`, `host:d3d`, `host:dsound`, `host:xapi`, `host:live`). `host:data` rows are numbers that equal a library function's address by coincidence.

`record!` and `layout!` build no table at run time, so `scan.rs` reads their text: attributes and comments are dropped, the size is the literal before the options (`Clump: 0x50, storage = bytes`), and offsets are literals, `const NAME: u32 = literal` (the file's own, else the one value a name has across `crates/`), `const NAME: u32 = Type::FIELD.offset` of a struct the scan reads, or sums and differences of these in parentheses (`(0x348 - 0x12c)`). A record declared with no fields is its size, opaque. A field whose offset it cannot resolve, or whose type it does not read, is a run of bytes or is left out.

## What the apply script does

`ApplyH2Knowledge.java` runs inside one Ghidra transaction and can run again with the same result.

| Thing | Rule |
|---|---|
| Functions | creates every `functions` and `function` point start that Ghidra lacks (disassembling first) |
| Names | namespace `h2`, source IMPORTED. The first name a run gives an address is primary unless a USER_DEFINED or loader name holds it; the rest (aliases, XDK names, labels) are second labels. A name another address holds in `h2` gets the address appended. |
| Signatures | custom storage from the argument locations, the result, and `setStackPurgeSize(pop)`; a USER_DEFINED signature stays |
| Comments | plate on a function entry or data, end-of-line on an instruction inside a function. Our text is between `--- h2 (h2 ghidra build) ---` and `--- end h2 ---`; text outside is kept and a rerun replaces only the block. |
| Block content | extent, how found, prune state, point and signature, doc page, Rust owner with `file:line`, XDK name, doc headings |
| Data types | `/h2/guest` from `structs`, `/h2/tags` from `tags` (blocks as a count and a pointer, tag and data references as two dwords) |
| Bookmarks (note) | categories `h2 point`, `h2 site`, `h2 owner`, `h2 docs`, `h2 pruned` |

It writes `key=value` counts (functions created, names set, signatures, comments, bookmarks, skipped rows) to the file `build` names, and `build` prints them.

## Halo 3 executable

The Xbox 360 `default.xex` of Halo 3 is the spec for the native ports ([import.md](../../games/h3/import.md)). It is a second program in the same Ghidra install, with its own project `h3` in `disc/ghidra/h3`. `scripts/setup-ghidra.sh` builds the XEXLoaderWV extension for the pinned Ghidra 12.1.4 and installs it beside the XBE loader. It has no release for 12.1.4, so the script builds the source of its 12.1.3 release (a pinned commit, checked by sha256) with Ghidra's own gradle wrapper (`-PGHIDRA_INSTALL_DIR`).

| Command | Does |
|---|---|
| `scripts/ghidra-h3.sh [--project-dir DIR] [--out FILE] [--no-analysis] [--export-only] XEX` | imports `XEX` into the project `h3` (default `disc/ghidra/h3`), runs auto-analysis, then `ExportFunctions.java` writes the functions TSV (default `disc/ghidra/halo3-functions.tsv`). `--no-analysis` imports only. `--export-only` reopens the existing program with `-noanalysis` and writes the TSV again. |

The loader gets no PDB or MAP; names in the TSV are the loader's `Function_XXXXXXXX` and Ghidra's own. An import without analysis already defines the 15831 functions the XEX header lists. The script runs `analyzeHeadless` with `GHIDRA_HEADLESS_MAXMEM` (default 8G) and a JDK 21 or later; stop a resident `scripts/ghidra` first, since two processes cannot open one project.

## Rules and limits

- A missing XbSymbolDatabase (`scripts/setup-xbsymboldb.sh`) is a warning and a `notes` row, not a failure; library names are then absent.
- Names, comments and bookmarks of the export are ours: delete the `h2` namespace and the marked comment blocks to remove them.
- The project is not a build input. Nothing in the lift, the runtime or CI reads it.

## Not verified

- A complete `h2 ghidra build` against the owner's disc: the Rust and Java compile, but the apply script has not run against the XBE project, so the counts and the custom-storage signatures have not been looked at in Ghidra.
- Whether `-process ... -noanalysis` on the project the resident `scripts/ghidra` made keeps its analysis state.

## Related

[building.md](building.md) (Ghidra setup), [guest-layout.md](../../hooking/guest-layout/guest-layout.md) (the points table), [feature-engine.md](../../hooking/hooks/feature-engine.md) (hooks and the plan), [lift-pruning.md](../../recompiler/emit/lift-pruning.md) (the keep set), [tag-definitions.md](../../formats/tags/tag-definitions.md) (the tag layouts).
