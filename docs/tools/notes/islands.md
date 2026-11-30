# Islands: where Halo 2's code can be cut

Supports [graph.md](../../apps/cli/graph.md) (`h2 graph islands`) and [translated-tier.md](../../apps/cli/translated-tier.md) (hybrid porting).

## 2026-11-30: retail against now, at `bbdd517fa`

An island is the code reachable only through one entry (its dominator
subtree over direct calls). One entry means one call to rewire when the
island moves to Rust or leaves the lift.

![Retail Halo 2 against now: one bar of all-original code above one split into Rust, pruned and original, then 20 address slices each split the same way](../../images/engine/islands-retail-and-now.svg)

The two bars are the whole game; each row below is one 195 KB slice of
the executable in address order (the linker laid it out module by
module), split into Rust, pruned and original. Library code (XDK, CRT)
is left out.

| | KB |
|---|---:|
| Retail game code | 3,900 |
| Rust now | 257 |
| Pruned from the lift | 653 |
| Still original (lifted) | 2,989 |

### What the shape says

- **The forest is flat.** About 5,800 functions are entered through
  pointers (object type tables, callbacks, vtables), so most islands are
  small. 3.1 MB sits under an entry point with no single owner.
- **Clean islands are 10 to 16 KB, not huge.** The largest with one or two
  callers and almost no shared written state:

| Island | KB | Callers | Shared written globals | State |
|---|---:|---:|---:|---|
| AI path search (`0x270930`) | 16 | 1 | 5 | porting |
| Havok closest query (`0x303dd0`) | 11 | 1 | 3 | Rust; fallback removed |
| `0x1f6090` (AI and Havok) | 11 | 2 | 5 | lifted |
| `0x2cb5b0` (variant list UI) | 9 | 1 | 0 | lifted |
| Decal builder (`0x17ee20`) | 16 | 1 | 19 | planned ([decal-builder-port.md](../../rewrites/sim-effects/decal-builder-port.md)) |

- **Big single-entry islands are tangled through data, not calls.** The
  startup chain under `mainXapiStartup` (42 KB, 281 shared written
  globals) and `NETWORK_PRE_UPDATE`/`NETWORK_POST_UPDATE` (41 KB, 134)
  hang off one call each but share most of their state.
- **The network stack is not dead.** 120 KB at `0x337000` to `0x389000`
  is six self-contained islands the tick never reaches, but
  `profile.entries` shows it running: on the main menu `0x36c47d`
  (`XNetGetEthernetLinkStatus`), `0x373496`, `0x373b6a`, `0x373b74`,
  `0x37ad25` and `0x37b844` ran 9,057 to 60,380 times in the first
  seconds; in a cyclotron game 7 functions ran 40 times over 150 ticks.
  It stays lifted until the coverage ledger shows which parts never run.
- **The graph marks Rust by hooks only.** A region whose functions are
  ported as Rust inside a bigger port (the closest query's 24 functions in
  `sim-havok/src/gjk.rs`) still shows as lifted until its entry replaces
  the guest body.

### Systems, largest first

| System (largest named function) | KB | Original | Rust | Pruned |
|---|---:|---:|---:|---:|
| 0x320d70..0x3dcff4 | 105 | 99% | 0% | 0% |
| 0x1cf380..0x36c430 | 87 | 100% | 0% | 0% |
| ANIM_ADDITIVE_NODES and 100 more | 78 | 7% | 1% | 90% |
| 0x36d220..0x3f50e0 | 78 | 0% | 0% | 99% |
| VEHICLE_FUNCTION_IMPORT and 79 more | 53 | 88% | 4% | 6% |
| HUD_TEXT_WIDGET and 238 more | 52 | 83% | 2% | 13% |
| OBJECT_DAMAGE_UPDATE and 116 more | 48 | 72% | 26% | 1% |
| HAVOK_CLOSEST_QUERY and 96 more | 47 | 100% | 0% | 0% |
| DECAL_CREATE and 95 more | 40 | 83% | 11% | 4% |
| UNIT_AIM_UPDATE and 103 more | 39 | 76% | 21% | 1% |
| OBJECT_NODE_MATRICES and 82 more | 36 | 71% | 14% | 14% |
| 0x1ab3d0..0x2c41b0 | 36 | 100% | 0% | 0% |

### Reproduce

```sh
h2 graph build disc/halo2.iso          # needs scripts/setup-xbsymboldb.sh for library names
h2 graph islands --limit 30
python3 -I scripts/islands-treemap.py ~/Library/Caches/h2recomp/graph/h2.db \
  --poster docs/images/engine/islands-retail-and-now.svg
# the dense treemap and table (no longer in the doc)
python3 -I scripts/islands-treemap.py ~/Library/Caches/h2recomp/graph/h2.db islands.svg islands.html islands-table.md
# the zoomable page: retail/now toggle, search, tooltips, named regions (template scripts/islands-treemap.html)
python3 -I scripts/islands-treemap.py ~/Library/Caches/h2recomp/graph/h2.db --html islands-v2.html [--ledger FILE]
h2 agent profile.entries '{"ranges":[["0x337000","0x389000"]]}'   # on a running game
```
