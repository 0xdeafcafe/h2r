# Incursion regions

Status: Partly built. Regions are built, measured and fitted to every retail archetype offline; nothing places them in a run yet.
Code: [`region::build`](../../../crates/apps/studio-director/src/director/live/place/region.rs), [`fit::train`](../../../crates/apps/studio-director/src/director/live/place/region/fit.rs), [`Mlp`](../../../crates/apps/studio-director/src/director/live/place/region/mlp.rs), trainer [`region-train`](../../../crates/apps/studio-director/src/bin/region-train.rs). Tests: [region tests](../../../crates/apps/studio-director/src/director/live/place/region/tests.rs).
Switch: none.

A region is a 64 × 64 wu block (2 × 2 terrain patches) built from 16
controls in 0..1, a ground type and a seed. Its route enters at `(0, 32)` and
leaves at `(64, 32)`, so regions chain edge to edge. It is measured with the
same [play-space metrics](../../formats/pathfind/play-space-metrics.md) as a
retail level, so its controls can be fitted to each Halo 2 space archetype
and to each archetype's main source levels. The same arguments always build
the same region.

## Controls

| # | Control | 0 | 1 |
|---|---|---|---|
| 0 | `tiers` | one tier | six tiers |
| 1 | `rise` | 0.5 wu a tier | 10 wu a tier |
| 2 | `plateau` | rolling ground up to 10 wu | flat tier tops |
| 3 | `sharpness` | 16 wu ramp between tiers | 0.3 wu cliff |
| 4 | `roughness` | smooth | 3 wu bumps every 4 wu |
| 5 | `enclosure` | no walled cells | every cell walled, doors kept |
| 6 | `roof` | no roofs | every cell roofed |
| 7 | `span` | 4 wu cells (corridors) | one 64 wu cell (a field) |
| 8 | `symmetry` | free noise and route | noise mirrored within each 32 wu space, straight route |
| 9 | `cave` | no tunnel | 80% of the route tunnelled; walled cells of rock |
| 10 | `clutter` | no cover | about 110 cover blocks |
| 11 | `layout` | tiers step along the route | tiers step across it (valley or ridge) |
| 12 | `ceiling` | roofs 2.5 wu up | 12 wu up |
| 13 | `aspect` | square cells | cells 4 × longer along the route |
| 14 | `level` | walled cells keep the ground | walled built cells have level floors |
| 15 | `bounds` | open sides | 24 wu walls along both route sides |

The ground type is an index into `GROUNDS` (unknown, sand, earth, rock,
snow, built). It labels the terrain for the metrics and picks the paint.

## How it works

```
controls ─▶ Params (world units)
  route plan: (0,32) → 3 bends → (64,32), 0.5 wu points
  heights (0.5 wu): tiers + rolling + roughness (symmetry blends folded noise)
  cell grid (span, aspect): enclosed / roofed / rock per cell
    level walled built cells ─ rock rims (raised ground) ─ tunnel sides
  route bed: ground along the route, smoothed, held to grade 0.6, pressed in
  hulls: cell walls (door gaps, route gaps), side walls, roofs, tunnel roof, cover
  reach (1 wu cells, 45°, hull headroom) ─▶ ramps cut to unreached ground (≤ 32)
  ─▶ Region { patches, instances, route, reach, route_ok }
```

- Doors: a random gap on about half the interior walled edges, a gap
  wherever the route passes, then gaps until every cell joins the route's
  cells (`Layout::edges`).
- Reach: a step between neighbouring cells is barred by any hull across the
  line between their centres that leaves under 1.6 wu of headroom
  (`Reach::passable`). A ramp runs to the nearest reached cell far enough
  away to climb at grade 0.6; inside a turn its two legs are blended.

## Measuring and the loss

`Region::tiles` builds the soup (every 1 wu terrain cell, a 32 wu ring of
ground continuing each edge at its height, every hull face), samples only
the reached floors, and calls `metrics::tiles` with 160 samples a space,
as `h2 playspace --tiles` does. Terrain carries the ground label, hulls
`built`.

| Term | Value |
|---|---|
| distance | mean `metrics::distance(tile, target profile)` over the region's spaces |
| gap | weighted RMS of mean features − target centre; shape features 1, ground shares 0.5 |
| reach | 0.25 × share of standing floor not reached |
| empty | 2 when no space is measured |

The retail baseline is the same loss for 4 of the target's own retail spaces
drawn at random (300 draws): what a region of real Halo 2 spaces would
score. A fitted loss at or under it matches as well as Halo 2 matches itself.

## Trainer

```sh
scripts/agent-build cargo build --release -p studio-director --bin region-train
REGION_RETAIL=<dir with tiles.jsonl and archetypes-14.json> \
REGION_REPORT=content/incursion/regions/archetypes.json \
REGION_BUDGET=700 REGION_LEVELS=2 \
  scripts/agent-build --worker target/release/region-train
```

| Step | What |
|---|---|
| targets | the 14 archetypes (spaces assigned to the nearest centre; outside spaces of `04a_gasgiant` and `04b_floodlab` dropped, as `h2 playspace archetypes` does), then each archetype's top 2 levels with 60 or more spaces |
| search | (1+6) evolution strategy, step-size adaptation, restarts; `REGION_BUDGET` evaluations a target on seeds 1–3; 4 targets at once |
| check | the winner rebuilt on seeds 11–14: the held-out loss |
| perceptron | 16 features → 24 tanh → 16 sigmoid controls, Adam on each target's centre → best controls (×8) and its near-best candidates' measured features → their controls |

`content/incursion/regions/archetypes.json` holds, per target, the controls,
losses, baselines, retail and region histograms, centre and measured
features, and the most missed features and histograms; then the perceptron's
weights. It holds no geometry. One evaluation (3 regions built and measured)
takes 0.1 to 0.25 s on one core.

## Looking at them

[`region-export`](../../../crates/apps/studio-director/src/bin/region-export.rs)
builds each archetype's fitted controls and writes the regions as game
uploads, side by side in a row so a driver can set them beside a running
Incursion map and capture them. With `REGION_RETAIL` it builds
[retail-ground regions](retail-ground.md) instead.

```sh
scripts/agent-build cargo build --release -p studio-director --bin region-export
REGION_EXPORT=<out.json> REGION_Z=6 target/release/region-export
```

| Variable | Default | What |
|---|---|---|
| `REGION_FIT` | `content/incursion/regions/archetypes.json` | the fit to read |
| `REGION_AT` | `-24,-24` | lattice cell of the first region's corner |
| `REGION_GAP` | `2` | patches between regions along +x |
| `REGION_Z` | `0` | lift in wu (the sea is at 0; 6 keeps every region dry) |
| `REGION_SEED` | `11` | build seed (the first held-out seed) |

Each region in `regions` has `name`, `ground`, `maps`, `controls`, `at`,
`start`, `end`, `route`, `reach`, `route_ok`, `patches` (`world.patch.set`
wires) and `instances` (`world.instance.set` instances), in world units with
ids prefixed by the archetype. 14 regions are 56 patches and about 100
instances. Incursion's Director refuses a map with patches already set, so a
driver sets these after the run's canyon is up.

## Results

The [first full fit](notes/2026-12-19-region-fit.md) (700 evaluations a target)
holds 9 of 14 archetypes and 14 of 25 levels at or under their retail
baseline on held-out seeds. Misses: built ramp spaces (a3, a4), built inside
halls (a7), open Delta slopes (a2, by 0.006) and sand and snow (a9).

### What the controls cannot reach

| Retail shape | Archetypes | What a region lacks |
|---|---|---|
| floors standing at 30–45° almost everywhere (95% of a3's samples, 83% of a4's), built | a3, a4, a11 | built ramps and stairs: sloped walkable hull floors, a stair share |
| flat floors with drops over 12 wu around them (a1: relief over 6 for 97%, no tier within 12 for 77%) | a1, a8 | stacked levels: platforms, bridges and balconies over deep ground; tiers top out at 10 wu |
| steep open ground that still sees 32 wu (a2: slope 0.62, sightline 0.99) | a2 | a shelf over lower ground beyond the region: rough ground here blocks its own side rays |
| wall area over twice the floor area | all | sheer mass outside the play floors (cliffs, facades); `bounds` gives some |
| two grounds in one space | a9 | a second ground type |

## Rules and limits

- `route_ok` holds when every route cell is walkable and reached and the
  route's grade stays under 1. The tests check it for 7 control sets.
- Reach is not guaranteed. Six 10 wu cliffs in 64 wu leave no run for a
  ramp, and 3 wu bumps are too steep to stand on: the loss charges what is
  left out, and only reached floor is measured.
- The `wall` histogram is a whole-map ratio in retail (most levels over 2);
  a 64 wu region cannot reach it without `bounds`.
- One ground type a region: archetype 9 (sand 0.40, snow 0.44) is fitted on
  snow alone.
- A retail space whose inside or outside class is empty scores 1 against a
  region where it is not, and the reverse (`metrics::per_histogram`).

## Related

- [Play-space metrics](../../formats/pathfind/play-space-metrics.md): the measures, spaces and archetypes.
- [Offline environment scorer](../studio/incursion-scorer.md): ranks whole destinations.
- [2026-12-19-region-fit.md](notes/2026-12-19-region-fit.md): the first fit, archetype by archetype.
