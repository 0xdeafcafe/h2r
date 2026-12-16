# Choosing bases on the Fold

Run the offline survey on the reopened [landscape](README.md) with its
matching scene plan. The saved scenery rows must match, in order.

```sh
"$TMPDIR/fold" bases finished-mesh.json rules-73.json finished-trees.json bases.json
go test *.go -run TestBase -fold-survey "$RUSH_KEEP/basin"
```

[The planner](bases.go) proposes level footprints. It makes no BSP edits,
spawns or playability claims. Each row gives the selected form, supporting
fixture, front and return doors, their road approaches, maximum proposed
cut and fill and peak centreline grade on entry. Distances use metres.
Heading points out of the entrance in radians counterclockwise from +X.
Road numbers start at zero. A missing role stays empty. Rejection counts
record the first failed check for each candidate tried.

| Existing fixture | Purpose and preferred fit | Compact option |
|---|---|---|
| South beam emitter, a30 clusters 36, 1, 31, 32 | Service an archive in a 15 × 12.5 m court. Prefer the back wall tucked into a rising bank. | 9 × 5 m relay kiosk |
| North lift pad, a50 cluster 10 | Receive supplies on a level 12 × 9 m apron. Minimize grading. | 9 × 5 m stores bay |
| Ravine conduits, a30 clusters 8, 7 | Inspect the paired conduits from a 9 × 4 m terrace near their axis. Keep the tubes scenic. | Omit if unsuitable |

The search tests the landmark side of each road, several setbacks and
three facings at roughly three-metre intervals. It checks the larger form
first. Proximity, approach grade, front alignment, bank shape and a small
seeded variation rank the survivors. The full footprint gets ground,
slope, water and obstruction samples at intervals of at most one metre.
Samples keep seven metres from road centrelines and avoid jump run-outs,
pod approaches and saved scenery. Both door paths use the
[walking survey](ai.go) with a 15° limit. The bounded cuts and fills are
work a builder must still do. Recheck final collision, interior routes,
visibility from both driving directions and vehicle access after building.

The local Studio assembly catalogue records b30b cluster 8 at about
12.04 × 14.63 m in plan. Only the archive court reserves that envelope.
A joined copy passed seam samples in its source BSP. That result cannot
certify a room in the Fold. The compact forms require their own designs.
The existing [fixtures](fixtures.go) remain static. The [encounter
briefs](encounters.md) describe prospective uses.

Studio briefs `80e7eae959ca` and `b0707be192bc` supply the valley landmarks,
Forerunner terrain and buried works articles. Neither brief contains cards.
