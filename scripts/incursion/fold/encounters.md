# Encounters on generated ground

The [south ford](README.md#play-the-south-ford) in Fold Cascade is playable.
The other sites below are proposals. A player can ignore an offer, double
back or stay with one group. The route stays open.

Studio brief `80e7eae959ca` supplies the valley landmarks, terrain and
buried works articles. It contains no cards.

## Find a place before choosing a fight

1. Read the jump reservations and pod approaches from `scene.json`.
   Sample road verges, bends and cut benches. Key each site by seed,
   branch and distance along it. Record footprint, facing, first sightline
   each way, dry pull-off, entrances, return path and stacked floors.
2. Require a purpose visible from the road. A receiving bay needs a place
   to unload, a way into storage and a way out. Fit the whole building into
   the bank. Leave the driving line, jump landing and recovery space clear.
   Reject exposed spawns, water under the floor and doors into rock.
3. Rank checked site, activity and roster combinations alongside quiet
   ground. Use driving, exploration, voluntary stops and revisits. Measure
   along the local road tangent in either direction. A perpendicular crossing
   or mandatory hold gives no preference signal.

## Independent offers

These search areas use metres, Z up, from [fixtures.go](fixtures.go)
and [pass.go](pass.go). Divide by 3.048 for Studio. Each
example includes one allied Marine in addition to the listed defenders.

| Landmark and use | Choice and response | Existing activity and payout |
|---|---|---|
| South emitter (−79, −93), relay service base | A driver can leave the south road for the loading apron. A walker can take the sheltered bank to the lower archive and leave while the landing is occupied. | Recover the registered flag to the apron. 3 Elites and 7 Grunts. 550 Merit. |
| North pad (37, 78), supply transfer | After sustained damage, offer a smaller detail. Enter from the road or climb the rear slope. The stores guards can be engaged independently of the landing. | Clear the assigned stores detail wherever its members move. 2 Elites and 4 Grunts across the site. 350 Merit. |
| Ravine near X 156, conduit maintenance | A return from the overlook can reveal a contested inspection terrace on the same bank. Take the exposed stairs, approach around the abutment or watch from cover. Keep the conduits scenic. | Territory on a verified landing. 3 Elites and 9 Grunts. Two defender losses during occupied contact or a full clear. 550 Merit. |

[Existing rules](../../../docs/apps/studio/incursion-encounters.md) award
once per successful live visit, including an overshield. Figures include
25 per fielded defender before the surviving Marine bonus. A proposed
repair switch could open a stocked shelter after a confirmed use and
pickup check. A light, flyover or proximity alone earns nothing.

## Prove the routes

- Read the final triangles and collision after grading and dressing.
  [settle.go](settle.go) takes the highest ground hit for trees. Test
  each floor separately. Sweep both directions for headroom, grade,
  wheel tracks, turns and a route back without a jump. Recheck the ford
  near (−18.69, −7.31). Use the 15° centreline limit and sample depth
  independently of grade. Keep each bank usable without the crossing.
- The [native starter](../../../docs/engine/sim-ai/actors-on-live-ground.md#incursion-corridor)
  packs four sites with ten alternative flights each. Arbitrary Fold
  coordinates need generated collision surface references, sectors,
  zones, posts and orders bound to the same map generation. Verify support,
  body-width portals both ways, clearance and sightlines before spawning.
  The current stores floor is isolated. Require observed native travel
  before offering a pursuit, rescue or relief squad across a connection.

## Stream away from the player

Extend [live play](../../../crates/apps/incursion-live/src/director/live/play.rs)
to reserve candidates beyond bends on either branch. Compare measured
build and upload time at driving speed with time to first visibility from
either approach. Recheck visibility and occupancy before publication.
If late, keep the visible terrain quiet. Freeze visible structures and
crossings, including views from jump crests. Retain opened doors, claimed
supplies and promised objectives on return.

Use the region receipt and matching walk binding before activating one
native roster. Apply [tempo](../../../crates/apps/incursion-live/src/director/live/play/tempo.rs)
to unplaced crews only. Death or two seconds at ≤20% shields favours
relief. Keep an engaged group or active carry pinned.
Require confirmed retirement against the original commit before reusing
slots. A new visit can change the job without replacing ground.

Let native AI choose how to reach its orders. For a future patrol response,
require a sentry sighting and a connected route from an existing post.
Signal movement before the group leaves cover. Search the last sighting
if contact breaks. A long stop alone can leave the lookout peaceful.

Replay one seed driving straight through and again exploring on foot.
Compare candidate scores, rejection reasons, visibility at commit, actor
travel, retirement and awards in the trace. Reverse at the fastest reveal,
lose a sample and revisit a paid site. Repeat on a second seed to catch
dependence on the example coordinates.
