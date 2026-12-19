# Retail-ground places, first look · 20 December 2026

Code: the commit adding this note (parent `93c8971d51`). Design:
[retail-ground.md](../retail-ground.md).

## Reproduce

```sh
scripts/agent-build cargo build --release -p h2-tools -p studio-director --bin h2-tools --bin region-export
target/release/h2-tools playspace terrain 05a_deltaapproach 05b_deltatowers 03a_oldmombasa ascension coagulation zanzibar \
  --out "$RUSH_KEEP/terrain/windows.jsonl" --stats content/incursion/terrain/placement-stats.json
REGION_EXPORT="$RUSH_KEEP/terrain/regions.json" REGION_RETAIL="$RUSH_KEEP/terrain/windows.jsonl" target/release/region-export
```

Captures: a Node driver boots Incursion (`--incursion-force delta`, seed
42), sets the regions with `world.patch.set`, spawns their objects with
`sim.spawn` and takes eye, oblique and overview shots.

## Windows

| Level | Windows | Placements in windows (tree / boulder / rock / bush) |
|---|---|---|
| 05a_deltaapproach | 208 | 82 / 68 / 5 / 107 |
| 05b_deltatowers | 175 | 1 / 12 / 0 / 16 |
| 03a_oldmombasa | 17 | 17 / 21 / 0 / 9 |
| ascension | 7 | 0 / 0 / 0 / 0 |
| coagulation | 52 | 12 / 28 / 92 / 0 |
| zanzibar | 7 | 16 / 6 / 0 / 12 |
| 07a_highcharity | 1 (all built, left out) | — |

Delta's ground labels are almost all `unknown`: its shader names carry no
ground keyword. Most natural dressing is instanced geometry (Coagulation's
trees and rocks, Delta's boulders) or structure geometry (not counted).
Delta's densest window holds 16 trees, 19 bushes and 26 boulders.

## Regions (seed 11)

| Region | Relief wu | Objects | Nearest archetype: distance / gap | First window unvaried |
|---|---|---|---|---|
| delta0 | 23.9 | 30 | a0: 0.423 / 0.078 | a0: 0.416 / 0.046 |
| delta1 | 26.4 | 34 | a0: 0.402 / 0.088 | a0: 0.422 / 0.108 |
| beach0 | 9.2 | 24 | a12: 0.449 / 0.300 | a9: 0.472 / 0.215 |
| beach1 | 8.2 | 35 | a12: 0.417 / 0.288 | a12: 0.426 / 0.286 |
| ascension0 | 43.3 | 6 | a0: 0.421 / 0.109 | a12: 0.450 / 0.127 |
| ascension1 | 47.0 | 6 | a0: 0.400 / 0.082 | a0: 0.427 / 0.169 |

Every route crosses walkably; reach 0.96 to 1.00. A varied region scores
within 0.03 of its own retail window, so the metric sees them as alike.
The fitted procedural regions reach 0.19 on a2 because they were fitted to
the archetype mean; one retail window is itself about 0.4 from any mean.

All `sim.spawn` calls succeeded (no tag refused).
