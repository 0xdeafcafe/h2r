# The XBE check in CI

Status: Built. The image tests require the repository's R2 secrets.
Code: `.github/workflows/xbe.yml`, `scripts/ci/fetch-xbe.sh`, `scripts/ci/xbe-boot.sh`. Tests: the workflow is the test.
Switch: none (`XBE_BOOT_PRESENTS`, the script's present limit, default 2000).

The generated C is checked every six hours on `master`'s head and on
manual dispatch, from the retail `default.xbe` alone: no ISO, no maps, no fonts. The job
emits the C, builds the clang module, runs emit and simulation boundary tests and boots
the module with no DVD to a fixed present. The one rule: nothing derived
from the XBE leaves the runner. No C, object, image or guest log goes into
the Actions cache or an artifact, because the repo is public and a fork's
pull request can read the default branch's caches.

## How it works

```mermaid
flowchart LR
    r2[(R2 h2-host-data<br/>ci/default.xbe)] -->|read-only key| fetch[fetch-xbe.sh<br/>SHA-256 pinned]
    fetch --> disc[disc/default.xbe]
    disc --> tests[cargo xtask test --disc -p emit]
    disc --> boundary[sim-bridge boundary tests]
    disc --> boot[xbe-boot.sh<br/>h2 run, H2_OPT=0, no DVD]
    boot --> ok{no panic,<br/>2000 presents}
```

| Step | What it proves |
|---|---|
| `fetch-xbe.sh` | the file is the retail XBE (SHA-256 `03215919…935d`) |
| `cargo build --profile play -p cli --bin h2` | the CLI builds; rust-cache keeps the Rust targets, never the image |
| `cargo xtask test --disc -p emit --no-ledger` | emit's tests, then its ignored tier with `H2_XBE`: the lifted entry compiled and checked against the interpreter, the differentials |
| `sim-bridge` boundary tests | nextest selects every `boundary::` test including ignored tests and fails on an empty selection or missing image |
| `xbe-boot.sh` | the whole image's C compiles at `-O0`, links, registers every entry and runs guest code with no DVD until `H2_BOOT_STOP_AT_PRESENT` |

`h2 run` accepts a raw XBE (`recomp::read_xbe`). With no XISO to mount it
warns and runs with no DVD (`boot::run_hosted`, "running with no DVD"),
so the guest comes up and presents with nothing loaded. The run builds
its module at `H2_OPT=0`, about 730 CPU seconds of clang against 2860 at
`-O1` ([2026-12-06-c-size.md](../recompiler/emit/notes/2026-12-06-c-size.md)),
with the object cache under the runner's temp directory, from a copy of the XBE
with nothing beside it for the game to import.

## Rules and limits

- Never on `pull_request`. A fork's run gets no secrets, and this job must
  not run a fork's code with the XBE on disk.
- `H2_OPT=0` checks that the C compiles and runs, not the `-O2` build
  players run, and not frame rate. Emitter bugs show at any level.
- No maps: the boot never reaches the main menu. A map-loading or render
  regression is the lab's to find ([lab.md](../apps/cli/lab.md)).
- The R2 key is read-only and scoped to the `h2-host-data` bucket:
  secrets `H2_CI_R2_ACCESS_KEY_ID` and `H2_CI_R2_SECRET_ACCESS_KEY`, with
  the existing `CLOUDFLARE_ACCOUNT_ID` for the endpoint. Without the key
  the image job fails.

## Evidence

- A local run of `xbe-boot.sh` on an M1 Max: 197 s to build at `H2_OPT=0`
  (879 clang compiles, 734 s CPU), stop at
  present 2000, exit 0. A cached rerun takes 5 s.

## Not verified

- Wall time on the 3-core `macos-latest` runner: about 4 to 5 minutes of
  clang expected from the CPU seconds, not yet measured.

## Related

[build-speed.md](build-speed.md) ("CI"), [build-cache.md](../recompiler/emit/build-cache.md).

## 0xidise runtime

Manual dispatch fetches the converter and its LFS models at the commit
pinned in `.github/workflows/xbe.yml`. Update the pin only after a
whole-image export succeeds with `scripts/port-plan/max-budget.toml`.
Use the full SHA from the converter checkout log. Commit timestamps
alone cannot identify the revision a runner fetched.

The job builds the converter before h2, then runs
[port-plan](../apps/cli/graph.md) against the same image as discovery.
The generated Rust workspace and its boot registrations exist only in
the runner checkout. The job builds the game with those registrations
and compares a second discovery against the bindings ledger before
booting that same converted executable with the clang tier to 2,000
presents without a DVD. On failure the converted boot reports the process
exit code, whether emit, build, registration, tier and panic markers appear,
and the stop category. The raw log stays on the runner.
The boot and simulation bridge differential
suites run after graph verification even if this smoke check fails.
Either failure fails the job. A separate
comparison runs generated integer returns against the original image
and fails if no matching entry runs. This job requires the R2 secrets.

The export job has a six-hour budget. Both discovery runs use the dev
profile so the differential suites can reuse compatible dependencies.
The workspace optimizes the analysis and lifting crates in this profile.
Generated code compiles without optimization or incremental state.
The converted build and subsequent test builds use two Cargo jobs.

The run summary separates installation decisions from measured graph
removals. The first count is available before the second build. Only a
successful discovery comparison publishes the removal count in both the
job log and the run summary. The bindings
ledger and source files stay on the runner.

The job derives `target.txt` from the entry column of the checkout’s
desktop discovery. It passes that file to `--entries` with
`scripts/port-plan/max-budget.toml`, hooks and learned reconstruction.
The profile enables `block_loops` to limit duplication of shared paths,
plus `stack_results` and `partial_cleanup` for call recovery.
`exclude_instruction_interiors` filters speculative starts inside an
instruction. The installer retains entries with XMM results and requires
proof that all 32 XMM lanes are unchanged for indirect bindings.
The export step requires `crate-parts.tsv`, `results.tsv` and
`results-xmm.tsv` from the pinned converter. An unproven lane keeps
even a direct entry lifted. When an export includes both
`results-xmm.tsv` and `lane-access.tsv`, installation fails if the
original instructions can write a lane reported as unchanged.
An absent access row grants no permission to omit inputs.
The installer checks each generated body and its linked Rust callees, including
those outside the discovery graph. It accepts plain seven-word host results
and, with both result ledgers, a 39-word result for a complete XMM frame.
The wide frame must carry all 32 input lanes, name the supplied stack pointer
as its return slot and have no x87 values or tail transfer. The bridge
returns the raw lanes in register order. Partial masks, extended seven-word
frames and unsupported shapes keep the caller lifted and count as
`unsupported_host_dispatch_width`. Entry signatures and host targets
still need separate approval.

The dispatch input `job` defaults to `all`. Both export modes skip the
separate unmodified boot job when selected individually. Each checks
its own converted image. A no-DVD boot does not exercise level play.

Use `job=boundary` to run just the simulation boundary checks against
the private image. Each test carries `#[ignore]` so ordinary
`cargo xtask test` runs can work without the image. The converted job
includes these tests through `cargo xtask test --disc`.

```sh
gh workflow run xbe.yml --ref port/zero -f job=boundary
gh workflow run xbe.yml --ref port/zero -f job=oxidise
gh workflow run xbe.yml --ref port/zero -f job=oxidise-subset
```

The subset passes `-subset` to the installer. It registers only compatible
host-free entries from the small packages listed in
`scripts/port-plan/subset.go`. If the export includes `crate-parts.tsv`,
each part inherits eligibility from its listed parent. A name suffix
alone never grants eligibility. The subset excludes the entire `math` family
because a single function in it can exhaust the runner's memory.
A private Cargo package re-exports those
packages and the converter runtime so unrelated large address groups
stay out of the build. Discovery, fingerprints, graph verification and
disc suites use the same checks as the full job. The ledger records
excluded entries as retained.

Full and subset exports have separate concurrency groups per branch.
A newer dispatch replaces the running export in its group. Scheduled
runs take only the clang boot job.

## Converter-only checks

Dispatch the converter job with the full SHA of a commit reachable from
0xidise main. The job runs independently of the game build and other
dispatches. Select a checked-in profile from `scripts/port-plan/`.
Use `-f profile=readability.toml` to test rule-based names and early exits
on the max-budget settings. The game install uses `max-budget.toml`.

```sh
gh workflow run xbe.yml --ref port/zero -f job=converter -f converter_sha="$SHA" -f profile=max-budget.toml
```

With no typing option, the converter discovers its own entries. This
population differs from the game target list produced by `h2 graph discover`.
Use `-f typing=inputs` to check availability of the matching signature file
and count possible linker maps without building. `-f typing=signatures`
requires the verified demangled signatures in read-only storage.
`-f typing=owners` first exports with signatures, ranks the entries in that
export, runs `scripts/port-plan/tables/generate.sh` against repository layouts
and exports again with the resulting tables. This omits the optional local
knowledge and annotation inputs. Typed jobs fail explicitly when the
signature file is unavailable. No table upload is required.

`scripts/ci/converter-check.sh` runs the export, `oxidise check` and an
offline workspace type-check with one Cargo job. The Actions summary
and the seven-day `converter-counts` artifact contain aggregate counts,
compiler error codes and the Cargo exit status. Source excerpts, paths,
the image and diagnostic text stay on the runner. Passing this check
does not exercise the game or compare behavior with the original image.
