# xtask

`cargo xtask`, the workspace's test and check runner. It works out
which packages a branch can have changed, tests all of them in one
`cargo nextest run` so the tests of every crate share the cores, runs
their doctests, and prints one line per package. The alias is in
`.cargo/config.toml`. The runner reads only the fields it needs from
Cargo metadata to map files to packages and follow workspace dependencies.

```sh
cargo xtask test                    # check cli, then test the affected packages
cargo xtask test --dry-run          # the packages and the exact commands, nothing run
cargo xtask test -p tags -p map     # these packages
cargo xtask test --all --web        # every package, and the web app
cargo xtask test --disc             # and the disc tier
cargo xtask check                   # cli checks, crate rules and table, changed docs
cargo xtask affected --why          # the affected packages, one per line
cargo xtask prune --dry-run [DIR]   # preview the automatic cleanup
cargo xtask prune --compact --dry-run [DIR]  # include old library feature variants
cargo xtask crate-graph layers --check   # the crate domain rules
cargo xtask crate-graph closure cli --features host   # what a build compiles
cargo xtask crate-table [--check]   # the crate table in docs/ARCHITECTURE.md
cargo xtask docs-check [--strict] [PATH...]   # the docs against the repository
cargo xtask docs-move --only graphics/ [--apply]   # move pages, repoint citations
cargo xtask census-slots [--pruned DIR] [--md PATH]   # hard-coded object and physics counts in the image
cargo xtask census-slots --limit-sites                # the object pool's limit sites and their status
cargo xtask features-match            # h2 and h2studio resolve one feature set
cargo xtask host-no-wgpu              # h2's host build reaches no GPU renderer
```

| Option | Meaning |
|---|---|
| `--base <rev>` | compare against the merge base with `<rev>` (default `origin/master`) |
| `-p`, `--package <p>` | these packages instead of the affected ones; repeatable, or `a,b` |
| `--all` | every package |
| `--lib` | Run library unit tests only. With `--disc`, include ignored library tests. Skip doctests, separate disc steps and the package ledger. |
| `--disc` | Include ignored disc tests, the lift oracle and the differentials. Both tiers bypass the ledger. |
| `--web` | `test`: `bun test` and `bun run typecheck` in `web/` beside the Rust tests; automatic when `web/` changed |
| `--no-ledger` | `test`: run every package, record no pass |
| `--why` | `affected`: which file put each package in the set, on stderr |
| `--dry-run` | print the plan, run nothing |
| `--compact` | `prune` on one target only. Keep the newest library per profile, target, flags and output kind, libraries built in the last 48 hours and all retained dependencies. Returning to another feature set can require a rebuild. |

A filter or an explicit package with `--lib` must run at least one test
across the selected tiers. A disc-only match counts. In a union of plain
`test(name)` terms, every name must match.

The modules:

- `manifests`, `crate_graph`, `crate_table`, `docs_check`, `docs_move`: the
  repository commands. They read `Cargo.toml` files, `scripts/crate-domains.toml`,
  the sources and the docs directly (no `cargo metadata`, no build), so they run in the
  middle of a move; `check` runs `crate-graph layers --check`, `crate-table
  --check` and `docs-check` on the changed docs. Their flags and
  output are in docs/dev/crate-structure.md and docs/meta/docs-style.md.
- `workspace`: the packages from `cargo metadata --no-deps`, changed
  paths to packages, reverse dependencies, the files outside a crate
  that its sources name.
- `report`: nextest's JUnit report, `cargo nextest list` and
  `cargo test` output read into one summary per package. On GitHub
  Actions xtask skips the list and its cleanup pass to avoid a second
  compilation. Nextest reports the total skipped.
- `ledger`: passes keyed on a package's inputs, shared by every
  checkout on the machine.
- `xml`: just enough XML for the JUnit report.
- `prune`: after a run, deletes the test executables it made stale
  (other hashes of the executables nextest listed).
- `superseded`: after a run, and for `cargo xtask prune`, deletes the
  workspace-crate units a newer build superseded, under cargo's lock.
- `git`, `proc`: the git questions it asks, and running commands.
- `census_slots`: `cargo xtask census-slots`, the census of instructions in
  the retail image (`$H2_XBE` or `disc/default.xbe`) that hard-code the
  object pool or physics component counts in a function that touches their
  globals, plus every address into the visit marks. It walks the functions
  `analyze` finds and decodes them with iced-x86; `--pruned` reads the
  lift's `h2gen_pruned.c` for each function's status (lifted, replaced,
  dropped). Output is TSV on stdout and `--md PATH` for a markdown table;
  `--function ADDR` reports every listed immediate in that function too.
  `--limit-sites` prints the rows that pin the object pool with the
  status read by hand (`LIMIT_SITES`: ported, hooked, harmless, open) and
  exits 1 on an unreviewed row
  (docs/engine/sim-objects/notes/2026-12-15-slot-count-census.md).

How the affected set, the ledger and the test run work is in
[docs/dev/build-speed.md](../../../docs/dev/build-speed.md), sections 3
to 5; the tiers are in
[docs/dev/crate-structure.md](../../../docs/dev/crate-structure.md),
"Gates". The nextest profile it runs, `xtask`, is in
`.config/nextest.toml`.
