# Inspect the retail executable with Zword

Status: Built. Code: `crates/apps/cli/src/zword/`, `scripts/setup-zword.sh`, `scripts/zword`.
Tests: `crates/apps/cli/src/zword/tests.rs`, `annotations.rs`, `build.rs` and `functions.rs`.

Zword provides a second function index, cross-references and decompilation
for the extracted Xbox executable. The recompiler and runtime work without
it. Keep the store and all exports under the ignored `disc/` directory.

## Query the image

```sh
scripts/setup-zword.sh
h2 zword build
scripts/zword decompile 0x12000
scripts/zword xrefs 0x4e3b44
h2 analyze --against disc/zword/functions.tsv
```

The installer verifies the release archive and installs the CLI under
`.tools/zword/bin/`. The wrapper supplies `disc/default.xbe` and
`--store disc/zword/store` to commands that take an image. For a different
image or output directory, pass the matching paths to the CLI directly.

```sh
h2 zword build --xbe disc/default.xbe --dir disc/trial
.tools/zword/bin/zword decompile --store disc/trial/store disc/default.xbe 0x12000
```

Use `--zword FILE` to choose another CLI binary. Check the returned
`status` and compare pseudocode with `h2 disasm`. A partial result can
miss callers, targets or entire functions.

## What the commands write

| Command | Output under `disc/zword/` |
|---|---|
| `h2 zword export` | `h2-knowledge.json` with the repository's function boundaries, hook points, calling conventions, owners, labels, guest layouts, tag definitions and documentation references |
| `h2 zword build` | The JSON, `annotations.csv`, the local `store/` and `functions.tsv` for comparison and profiling |

Export works without Zword. Use `--out FILE` for another JSON path.
With no image it records which facts it omits.

Both commands accept
`--xbe FILE`, `--db DIR` for [XDK matching](../../recompiler/symbols/xdk-libraries.md)
and `--no-symbols` to skip XDK matching. A missing database produces a
warning and a note in the JSON.

Build filters annotations to mapped addresses, checks the image digest
and previews the import at the original guest addresses. It preserves
existing names and comments. Choose a fresh `--dir` to regenerate the
store from scratch.

Calling conventions stay in comments. Zword 0.2.4 rejects
`types-define` for XBE images, so the complete guest and tag layouts
stay in the JSON. Function ends from control flow can span unrelated
instructions and are omitted from the import.

## Supply known function starts

`h2 zword build`, `h2 analyze` and `h2 graph build` accept the same
tab-separated file with `--names FILE`. The first
line contains `sha256` and the lowercase SHA-256 digest of the extracted
XBE. Each subsequent line contains one hexadecimal guest address and
one name.

Leave the second field empty to specify only a start. Use one canonical
name per address. Duplicate addresses and starts outside file-backed
executable sections fail before the import. Discovery also rejects
instruction interiors, conflicts and incomplete analysis.

The analyser runs ordinary discovery first, then adds missing starts as
`Supplied` boundaries for control flow. `--explain` can show an earlier
function as the first to decode the instruction. `--functions` appends
nonempty labels. Omit `--names` for an independent `--against` comparison.
The lift uses ordinary discovery, so `--prune-report` rejects `--names`.

Zword identifiers use underscores for spaces and unsupported punctuation.
The original display label stays in the comment when the name changes.

The CLI defines these starts explicitly in Zword and leaves the repository
analyser's guesses out of that set. Definitions persist in the store.
Use **separate output directories** to compare independent discovery
with the supplied list. A successful build can report partial discovery.

`functions.tsv` lists guest address, confidence and name in address order.
A `user` start comes from a definition. A `name_only` row supplies an
exact-address label for [Xbox profiling](../uwp-host/xbox.md) and is
excluded from the analyser's start counts.

## Halo 3 executable

The [Halo 3 import](../../games/h3/import.md) uses a separate Xbox 360
XEX project. `scripts/setup-ghidra.sh` installs Ghidra and XEXLoaderWV
for that workflow. It requires JDK 21 or later.

`scripts/ghidra-h3.sh XEX` imports the executable in `disc/ghidra/h3`
and exports `disc/ghidra/halo3-functions.tsv`. Use `--no-analysis` for
import only, `--export-only` for a fresh export from the existing project,
or `--project-dir DIR` and `--out FILE` to change the paths.
