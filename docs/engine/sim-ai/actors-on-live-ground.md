# Actors on live ground

Status: Incursion binds checked live hits to packed sectors. Actor travel
and arrival on those sectors still need a game run.

Code: `crates/engine/sim-collision-bridge/src/queries/query.rs` (`beneath`, `Record::carry_keys`). Tests: `query::extra_tests`.
Switch: none.

```
     actor
       |  place cast, flags 0x84000d (bit 18: pathfinding)
       v
 ~~~~~~X~~~~~~~~~~  live ground (a terrain patch or a live hull)
       :            the hit: its position (+8) stays here
       :
       :  second cast: the level alone, straight down, up to 128 wu
       v
 ______X__________  the level's surface
     sector 41      its surface (+0x50) and instance (+0x3c) go into the hit
```

Live ground consists of the patches and hulls in the whole collision
query's extra arm ([collision-queries.md](../sim-collision/collision-queries.md),
"Extra hulls"). The diagram shows the default rule. A pathfinding cast
keeps the live position and borrows keys from the level beneath it.

A bound Incursion strip or road join uses its own surface records. The winning patch
or hull supplies the position and plane in both cases.

## Incursion corridor

Studio checks the route to dispatch on every solved Incursion destination
in `crates/apps/studio-director/src/director/live/place/native.rs`. The canyon has
no dispatch.

Call `director.incursion` on the [Studio socket](../../apps/studio/director.md#incursion-api).

| Request | Where to look |
|---|---|
| `{"action":"check"}` | `fallback.checks.native_corridor` |
| `{"action":"geometry","index":1}` | `report.checks.native_corridor` for the first destination |
| `{"action":"check","all":true}` | The sweep names the slot and design on the first refusal. |

```text
         patch seam       front ramp       dispatch
start 0 -----|----- 1  _____/ 2 /___________ 3
                                             4  stores
```

The last four walking markers select a straight strip 1.2 wu wide.
Every patch cell it touches must be level, including both copies of the
seam. For the ramp, deck and stores floor, Studio checks that all four
corners of each quad lie on one convex top face.

Studio sweeps the centre line against hull planes with the pilot's
0.55 wu radius, 0.12 wu lift and 1.6 wu height. It measures shallow
surface detail at the start, on the deck and directly below in stores.
It checks clearance along the full stores aisle.

The [corridor generator](../../formats/tags/pathfinding.md#walking-corridors-pathfindcorridor)
builds five native sectors and 17 links. Studio checks the ordered links
outbound and back down the same ramp, then checks the surface refs against
the encounter editor's 3D sector lookup. The lower floor must be separate
within this sample.

The report lists the five clipped surfaces in key order, the sector
sequences and the measured points. A failed check rejects the proposal.

The Marine starts in sector 0, one unit before the seam. The `crew`
witness in sector 2 sits 0.4375 wu below the crest on every
[flight profile](../../formats/tags/pathfinding.md#packing-a-walking-corridor).
At eye height 0.6 wu it sees over the crest even on the steepest ramp.

Studio and the host clip the lines from this witness to every selectable
ramp and landing post. The stores posts use `below` as their witness.
Native perception and response remain up to the game.

### Binding a published flight

The Studio report stays offline. A native destination sends its
`checks.native_corridor.walk` object with the region. The request names
the destination and its signed lateral offset, for example
`{"walk":{"index":1,"y":23}}`.

| Stage | Check |
|---|---|
| Starter | `crates/tools/starter-map/src/incursion.rs` packs the pad, 40 strips, four road joins and eight beach pairs after the Open kit trims unreachable sectors. The pad tree and MOPP contain no path to these additions. |
| Before the swap | `crates/extensions/agent/src/hot/region/navigation.rs` compares the active collision rows and loaded navigation blocks with the checked layout. It checks the candidate's cells, support faces and clearance. |
| At the swap | `world.region.set` returns a commit nonce. A requested walk adds its generation, five global surfaces, five global sectors, navigation witnesses (`crew`, `deck`, `below`) and squad anchors (`start`, `defender`). |
| On a hit | `crates/engine/sim-collision/src/live_floor.rs` checks the collision snapshot, winning source, plane, footprint and height. Only the supported crossing paint and control plate can supply shallow detail. |

Each region transaction remeasures all surviving strips, including when a
new section, portal opening or shutter changes the live hull indices. An
unchanged walk keeps its original generation. A fresh request for the same
slot receives a new one.

Removing an entire section retires its bindings.
A partial cut that breaks a walk fails before publication, leaving the
previous region intact. Standalone collision edits and map resets retire
the snapshot. The host looks up a walk by map epoch and destination.

For a matched place cast or alternate biped cast (`0x800001`), the query
sets `+0x50` to the flight's global surface. Instance and object stay
empty. An unmatched live hit in the bound layout gets no keys.

The check excludes the rest of the yard, the other descent and moving
obstructions. A walk receipt establishes floor bindings only.

### Two-way road joins

The starter reserves one pair of sectors for each shared road entrance.
For incoming slot `i` from 1 through 4, the seam is at
`[224 + 256 * (i - 1), 0, 4]` in world units. The two sectors extend
eight units west and east. Their full two-unit edge is shared in XYZ.

`pathfind::incursion::join` follows both native rings in both directions
with a 1.1-unit body diameter. The loader compares those tables with
the active structure. A hit also has to match its current BSP index,
structure and collision pointers and the exact published grid and hull sets.

`crates/extensions/agent/src/hot/region/navigation/road.rs` waits for
the four solid patches meeting at the seam and the removal of both gate
leaves and three webs. It checks every road cell and the strip's headroom.
The west half may span a ravine when the final bridge deck supports its
whole footprint.

The winning collision hits must match the checked sources
on both sides and on the shared edge. A broken open join refuses the edit.

`world.region.status` lists the active `joins`. Each entry gives the
incoming `index`, `bsp_index`, the `west`, `seam` and `east` witness positions,
and two surface and sector keys in west-to-east order. A cast at each
witness can identify the native sector on that side.

These local road
sectors remain separate from the pad and dispatch flights. A route between
the road and a dispatch still needs intervening ground sectors and orders.

The agent test `native_road_join_waits_for_the_web_and_checks_both_level_and_bridge_hits`
routes between both witness positions using the complete starter tables.
In `sim-ai`, `incursion_road_search_crosses_both_ways_and_rejects_a_cut`
runs the native and lifted `0x2715a0` searches on a two-sector fixture with
the same dimensions. Both directions must reach the far sector through the
shared edge and fail with two coincident, independent edges.
Physical movement and pursuit still require an actor in play.

### Campaign orders

The campaign starter supplies one zone for each of the 40 possible
flights. `crates/tools/firefight-kit/src/ai/flights.rs` generates these
zones against the full sector table and verifies them after packing.

Sixteen island zones follow those flights: eight beaches, then eight
camps. Each spans two connected sectors and supplies four firing
positions, the beach on the dry saddle and the camp on the east plain of
a 96 or 128 wu island. Their hold orders follow all 160 mainland orders
in the same order. A 64 wu island has no ground at its camp, so the camp
never binds there.

The host checks both sectors
against the published island before issuing a local hold order. The
reserved squad bank uses slots 0 and 1 for drops, 2 and 3 for beach
sentries, 4 for a peninsula's crossing guard and 5 and 6 for the camp's
guards. Each slot's squad is retired by its slot, so a lone sentry and
the crossing guard need not be consecutive.

Each flight has four orders. The two hunt banks cover four positions
on the landing and three on the disconnected stores floor. The two
hold banks cover the approach and landing. A patrol can alternate
between them, while a passing column takes only the uphill leg.

Once all actors settle, the host rechecks the publication and ownership
and sends `AI_SET_ORDERS` to each living squad still on foot. Only a
strike or retaliation dispatch adds a single `AI_SEE_OBJECT` sighting
for each living player. Compare later positions with
`native.placement` to check actual travel.

## How it works

The following describes the default lookup outside a bound layout.

Three routines turn a point into a sector. Each casts down with the
whole query `0x1697c0` and hands the hit's words to the sector lookup
`0x1fa3a0`.

| Routine | Whose place | Cast | Runs as |
|---|---|---|---|
| `0xdfdb0`, casting in `0xdf880` | a biped's, once a tick, kept in its body (`+0x354` surface, `+0x358` sector, `+0x35c` instance, `+0x360` object) | from 0.4 back along the direction (down, or against the support normal) for 2 world units; flags `0x84000d`, or `0x800001` when `0xddf60` finds the last surface flagged | lifted |
| `0xf1070` | a vehicle's | from 0.4 above the position, 2 down; `0x84000d` | lifted |
| `0x26d100` | a point's: firing positions, goals, the callers of `0x26bfa0` | from 0.5 above the point, 4 down; `0x84000d` | `sim_ai::firing_positions::eval::cast_record`, and the lifted copy for retail callers |

`0x1fa3a0` reads the hit's object (`+0x40`), instance placement (`+0x3c`)
and surface (`+0x50`): an object gives its sector, else an instance the
pathfinding data knows gives the instance's, else the surface gives the
level's by a 2D walk under the point. With no surface it answers none.
`0xdfdb0` and `0xf1070` do not call it at all for a hit with no surface:
they store sector none.

So the record is the one thing all three share, and the rule lives where
the record is written (`query::plan_with`):

1. `extra_hit` finds the live hit nearer than the level and the objects.
   `Record::write_extra` writes it with no surface, and clears the liquid,
   the instance and the object (`+0x38`, `+0x3c`, `+0x40`), which an
   object farther along the segment may have set.
2. When the query's flags carry bit 18 (`query::PATHFINDING`, the bit
   that makes the instance filter `0x1689b0` pass only placements the
   pathfinding data knows), `beneath` asks the level again: from 1/64
   above the hit straight down for 128 world units (`beneath_ray`), with
   the query's flags less the liquids, the objects and the relocation,
   and the extra arm off.
3. A hit of that cast gives its `+0x3c` and `+0x50` to the record
   (`Record::carry_keys`). A miss, or a cast the native query declines,
   leaves them none: a live hit over no level has no sector.

The second cast's marks and floating-point state are dropped with its
plan. Everything else in the record is the live hit's: the position, the
plane, the default material, no leaf run (`+0x4c`).

| Choice | Why |
|---|---|
| keyed on bit 18 | every static use of the bit is a place cast (below); a cast without it pays nothing |
| straight down, not along the cast | `0x1fa3a0` finds the level's sector by a 2D walk under the point |
| 128 world units | the span of a patch's samples above its base (`u16::MAX / 512`), so a patch based at the ground it covers is reached at any height |
| objects off | the level's sector is wanted; a hit on an object would name the object's |
| position kept | the actor, its path points and its firing positions stand on the live surface |

Each bit-18 query whose nearest hit is live can require another walk
of the level and its pathfinding instances. With no live ground published
the query is untouched.

On bound terrain, `sim_objects::biped::post::update` can carry the
supporting surface directly from a type-6 patch contact. The active BSP,
collision publication, patch generation, face, contact point and normal
must agree with the floor binding. The post update writes the surface
at `+0x354` and resets the other ground words as for a level face.

The game's `0xdfdb0` can keep that surface in mode 1 and resolve the
sector through `0x1fa3a0`. Mode 2 clears both words. A hull or an
unmatched patch still leaves the lookup to the regular ground cast.

## Interfaces

The default record fields follow. The Incursion exception is described
under [Binding a published flight](#binding-a-published-flight).

| Word of the record | A live hit of a pathfinding cast | A live hit of any other cast |
|---|---|---|
| `+0x08` position, `+0x28` plane | the live surface's | the live surface's |
| `+0x3c` instance placement | the level's beneath, or none | none |
| `+0x40` object | none | none |
| `+0x4c` leaf run | none | none |
| `+0x50` surface | the level's beneath, or none | none |

The flag word `0x84000d` is at eleven sites in eight functions. The three
place routines read the keys; the others do not, so the rule changes
nothing they read:

| Function | Reads of the hit |
|---|---|
| `0xde9d0` | hit or miss |
| `0xe30c0`, the biped's ground probe (`sim_objects::biped::post::probe`) | the height |
| `0xe3380` | hit or miss, the plane |
| `0xe4d90` | the material (`+0x24`) |
| `0xeda70` | the position |

`place_squad` at a point casts with `0x840005`, the same flags without
the objects, so a squad's starts are ground this lookup stands on
([firefight.md](../../formats/firefight/firefight.md), "A squad at a point").

## Rules and limits

What compares a height against a sector or a stored point, and what an
actor 1 to 6 world units above its sector's plane meets there:

| Test | Where | Compares | Above the plane |
|---|---|---|---|
| sector under a point, `0x1fa3a0` | Rust (`sim_bridge::sim_hit_readers::sector`, a `replaces_guest` entry), called as a guest function; seam `crates/engine/sim-ai/src/x/coll.rs:118` | 2D, along the surface plane's axis | accepted |
| mesh trace `0x26c590`, sweep `0x26ccb0`, crossing `0x26c380` | `crates/engine/sim-ai/src/x/path.rs:85`, `:173`; `firing_positions/eval.rs:172` | 2D | accepted |
| region frame moves `0x210310`, `0x2104b0`, `0x210690`, `0x210850` | `crates/engine/sim-ai/src/path/refs.rs:330`, `:419`, `:444`, `:468` | none: a point in no region is copied | accepted |
| path start `0x2713f0` | `crates/engine/sim-ai/src/path/build2.rs:252` | the start's height above -1000 | accepted |
| path length budget | `crates/engine/sim-ai/src/path/head.rs:404` | 3D squared sum against a far limit | accepted; the legs count a little longer |
| smoothed waypoints | `crates/engine/sim-ai/src/path/smooth.rs:739` | none: a waypoint keeps its leg's height, the level's | accepted; the waypoint lies under the live ground |
| goal moved, `0x210a30` | `crates/engine/sim-ai/src/x/game.rs:133` | 3D, 0.1, between the asked goal and the stored one | accepted: both come from the same cast |
| firing set still stands, `0x26dc90` | `crates/engine/sim-ai/src/firing_positions/sets.rs:158` | 3D, 0.05 or 0.2, between a firing position's place and the set's stored point | accepted while the ground holds still; ground that moves under a set makes it stale once |
| object holds a position, `0x26df40` | `crates/engine/sim-ai/src/firing_positions/sets.rs:281` | 3D, 15 | accepted |
| arrived at a destination, `0x1f8780` | lifted (callers `0x1f3100`, `0x1f3430`, `0x1f8a70`) | 3D, the actor's `+0x238` against the firing position, within the destination radius (0.5 by default) plus 0.2 | **refused past about 0.7**: an actor standing over a firing position buried deeper never arrives |

None of these is changed. The last is a known gap: the zone's firing
positions keep the level's height, so a destination under more than about
0.7 world units of live ground is walked to and never reached.

Other limits:

- The sector is that of the first level surface beneath, whatever stands
  between: a hull bridging a gap with no level within 128 world units has
  no sector, and an object under live ground (a lift, a device machine)
  is passed over.
- On a slope the level's 2D walk uses the live hit's point, so near a
  sector's edge the sector may be a neighbour of the one straight below.
- A biped whose level surface beneath is flagged for `0xddf60` casts the
  next tick with `0x800001`, which has no bit 18: that tick's live hit
  has no surface and the sector is none until the tick after.
- A computed flag word with bit 18 that is no place cast would also pay
  the second cast; none was found among the immediates.
- Live ground is published on the machine that edits it. A machine
  without it gives its actors the level's sectors and the level's
  heights.

### Squads with no zone

A squad placed at a point may have no zone (`firefight::NO_ZONE`,
scenario squad `+0x38` = `0xffff`), and on the open kit every squad is
one ([firefight.md](../../formats/firefight/firefight.md), "The open
kit"). It has no firing positions and no order's areas. What its actors
do, by what each need reads:

| Need | Reads | With no zone | With no sector under the actor |
|---|---|---|---|
| a place at all | the squad's starts, written at placement from ground sampled around the point (`guest::place_squad_around`) | placed | placed |
| the squad's areas while it has no order | the squad's zone, `0x204f93` | none; the read takes -1 | the same |
| seeing and choosing a target | the perception and target routines | works: no zone or sector test was found in them | the same |
| knowing where the players are | `AI_SEE_OBJECT` for each living player (`guest::hunt`) | works | works |
| a path to anywhere | the actor's own sector: `0x2713f0` through `0x2715a0` | a path, when the actor has a sector | **none**: the path start is refused, `0x1f8a70` runs `0x1f8750` and leaves the move state (`+0x504`) at 3. A ground actor has no straight-to-goal move; the path kind without sectors (1, `0x29e730`) is taken only by an actor with byte `+0x229` set |
| a place to fire from | the zone's firing positions | none to choose; whether it fires from where it stands is not read | the same |

Incursion has static ground only at the pad. On a published flight or
road join an actor can obtain a sector from live ground. Elsewhere the path start
still needs a valid sector. The native crew uses local perception.

An area order would also need a zone and firing positions at the
actual floor height. The open kit leaves these empty.

## Evidence

| Fact | Label |
|---|---|
| the three routines, their casts and flags, `0x1fa3a0`'s three modes and its none for no surface, `0xdfdb0` and `0xf1070` skipping it | **E** `0xdfdb0`, `0xdf880`, `0xdfba0`, `0xddf60`, `0xf1070`, `0x26d100`, `0x1fa3a0` |
| the eleven sites of the flag word and what each reads | **E** `0xdedfb`, `0xdf880` (three), `0xe30c0`, `0xe3380` (two), `0xe4fdd`, `0xedc1c`, `0xf1182`, `0x26d18c` |
| the arrival test | **E** `0x1f8780` |
| the rule on a record | **Test** `the_place_lookups_flags_carry_the_pathfinding_bit`, `the_cast_beneath_goes_straight_down_from_just_above_the_hit`, `a_live_hit_takes_the_surface_and_the_placement_of_the_level_beneath`, `write_extra_fills_the_words_a_hull_hit_has_always_written` |
| the 2D rows of the table above, but for `0x1f8780` | **Code**, read once from the ports; not re-derived from the disassembly |
| the rows of "Squads with no zone": the path start's refusal with no sector, the move state 3, path kind 1's gate, the zone read taking -1, no sector test in perception | **E**, one read of `0x2713f0`, `0x2715a0`, `0x1f8a70`, `0x1f8750`, `0x29e730` and `0x204f93`; not re-derived, not run |

## Not verified

- That an actor walks onto live ground at all, and keeps a sector and a
  path there: the one game run so far showed nothing either way
  ([note](notes/2026-12-14-actors-on-live-ground.md)).
- That the level's instance hit leaves `+0x3c` and `+0x50` as `0x1fa3a0`'s
  instance mode reads them, through the native query.
- How often bipeds on unbound live ground repeat the ground cast.
- The arrival and off-path tests of `0x1f3190`, `0x1f4280`, `0x1f46f0`,
  `0x1f4810`, `0x1bcfd0` and `0x1c0670`, the path search (`0x271630`, the
  A* over sectors) and the smoothing's internals: not read for height
  tests. A waypoint under live ground may never count as reached.
- What an actor does at a destination it cannot arrive at (`0x1f8780`).
- What a squad with no zone does in a game: that zone `0xffff` on a
  placed squad faults nothing, that its actors see and fire, and that
  they stand still with no sector ("Squads with no zone"). The run is
  O2 of [firefight.md](../../formats/firefight/firefight.md), "What a
  run settles", then `h2 agent world.ai '{"movement":true}'` for each
  actor's `sector` and speed.

## Related

- [collision-queries.md](../sim-collision/collision-queries.md), "Extra hulls": the arm that answers live ground.
- [terrain-patches.md](../sim-collision/terrain-patches.md): the patches.
- [ai-boundary.md](ai-boundary.md): which AI routines run as Rust.
- [notes/2026-12-14-actors-on-live-ground.md](notes/2026-12-14-actors-on-live-ground.md): what was read, and the probe that verifies this page.
