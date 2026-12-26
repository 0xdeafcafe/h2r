# What a rebuild of `h2` spends its time on (2026-12-26)

Evidence for [the engine edit loop's build](../../apps/studio/engine-loop.md#the-builds-profile).
Read from kache's event log, which has one line per compiler call with its
crate, time, checkout and output folder. Nothing was built for this note.
Host: Apple M1 Max, 10 cores, 64 GB, Rust 1.98.1, with other builds running.

## One edit in `native-render`

Checkout `a7753073`, `play` profile, 26 crates compiled. The same 26 crates
took 219 s and 235 s with all jobs free, and 740 s when the shared job budget
let one or two crates compile at a time (2026-12-21 14:24, 2026-12-22 10:57,
2026-12-21 16:28 UTC).

| Crate | Starts | Ends | Compiler time |
|---|---:|---:|---:|
| `native-render` | 0 s | 50 s | 49 s |
| `render-bridge` | 12 s | 36 s | 24 s |
| `agent` | 19 s | 57 s | 38 s |
| `game-core` | 27 s | 181 s | 154 s |
| `game-render` | 57 s | 160 s | 102 s |
| `workspace` | 57 s | 141 s | 83 s |
| `cmd-live` | 88 s | 190 s | 102 s |
| `game-forge`, `h3-import`, `game-theater` | 62 s | 147 s | 54 to 73 s each |
| the other 15 | 12 s | 167 s | 2 to 35 s each |
| `h2`: the `cli` crate and the link | 190 s | 219 s | 28 s |

- **The edited crate is under a quarter of the wait.** The rest compiles
  crates whose source did not change. Cargo rebuilds everything above an
  edited crate, and `game-core` alone covers 154 of the 219 s.
- **The link is about 3 s.** `ab_image`, a small executable over the same
  crates, compiles and links in 2.9 to 3.0 s (97 MB, release, six builds).
  The rest of `h2`'s 28 s is the `cli` crate's own code. Another linker
  can save at most those 3 s.
- **No build was incremental.** `CARGO_INCREMENTAL=0`, which agents' shells
  and `scripts/agent-build` set, wins over `incremental = true` in a profile.
  `play` then has the cost of 256 units and none of the gain:
  `game-core` takes 154 to 229 s in it.
- **Release has no `[profile.release]`**, so it is Cargo's default: level 3,
  16 units, ThinLTO between a crate's own units. `native-render` takes 170 to
  298 s in it in five builds since 2026-12-18 and 516 s in a sixth, against
  47 to 123 s in `play`. The two come from different checkouts and loads.

What incremental state gives, from dev builds and checks where kache kept it
(median of first compile with state, then of later ones):

| Crate | First | Later |
|---|---:|---:|
| `native-render` | 6.9 s | 2.9 s |
| `agent` | 5.5 s | 1.8 s |
| `game` (before `game-core` was split from it) | 33.6 s | 13.5 s |
| `boot` | 10.8 s | 4.9 s |
| `h2` | 13.2 s | 3.0 s |

These mix checks and builds, so they show the direction, not the size of the
gain in an optimised build.

## What an edit in each crate rebuilds

Crates above the edited one that `h2` needs, itself included, from the
manifests. The compiler time is the sum of each crate's median in the `play`
builds. It is work, not waiting: about five crates compile at once.

| Edited crate | Crates | Compiler time |
|---|---:|---:|
| `runtime` | 88 | 2215 s |
| `gfx` | 57 | 1774 s |
| `sim-objects` | 58 | 1922 s |
| `sim-ai` | 51 | 1878 s |
| `engine` | 50 | 1840 s |
| `frame-scene` | 48 | 1555 s |
| `scene-extract` | 45 | 1538 s |
| `native-render` | 44 | 1524 s |
| `level-light` | 39 | 1319 s |
| `kernel` | 23 | 1004 s |
| `sim-bridge` | 22 | 1205 s |
| `render-bridge` | 21 | 1098 s |
| `agent` | 20 | 1053 s |
| `game-core` | 19 | 987 s |
| `game-render` | 7 | 252 s |
| `game-vr` | 5 | 123 s |
| `physics-bridge`, `screen-bridge`, `game` | 4 | 73 to 89 s |
| `boot` | 3 | 73 s |

The manifests give 44 crates for `native-render` where the builds above
compiled 26: in that checkout `scenario-edit` did not wait for
`native-render`. It does since `b3f1123cea` turned
`scenario-edit/native-preview` on in `cli`, which adds the crates above it
(`h1-convert`, `content-kit`, `structure-import`, `studio-director`). The
table counts optional dependencies as on, so it is an upper bound.

Every engine crate but `physics-bridge` and `screen-bridge` is below
`game-core`, so which engine crate is edited changes the wait little.

## Reproduce

The log is `events.jsonl` in kache's store, with older lines under
`events.jsonl.archive/` (zstd). Take the lines with `"result":"miss"`, the
checkout in `root` and `target/play/` in `rebuilt_path`. `ts` is a compile's
end and `elapsed_ms` its length.

## `scenario-core`

With `scenario-core` split from `scenario-edit`, `h1-convert`,
`h1-objects`, `h1-campaign`, `h1-import`, `content-kit`, `blockout-build`,
`hud-kit`, `hud-edit`, `forge-nav`, `firefight-kit` and `structure-import`
have no path to `native-render`, read from the manifests. By the figures
above that is about 150 compile seconds (`h1-convert` 34, `content-kit` 40,
`h1-objects` 33, `blockout-build` 7, the rest unmeasured) off a
`native-render` edit. The longest chain is unchanged: it runs through
`render-bridge`, `agent`, `game-core` and `game-render`. Not yet timed.
