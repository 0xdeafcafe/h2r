# How Studio chooses an Incursion layout

Status: Built.
Code: [place builder](../../../crates/apps/studio-director/src/director/live/place.rs) and [checks](../../../crates/apps/studio-director/src/director/live/place/check.rs).
Switch: none.

Part of [Incursion with the neural Director](incursion-neural.md). This page covers how a destination's shape is chosen and checked.


The opening uses a seeded draw with neutral travel signals and existing materials.
A compact tunnel gives a facility, a wide tunnel a cliff terrace, a compact pass
an alpine cut and a wide pass a dry shingle beach.

The [procedural terrain](../../../crates/apps/studio-director/src/director/live/place/ground/environment.rs)
and [structure builder](../../../crates/apps/studio-director/src/director/live/place/kit/forerunner/environment.rs)
use the same [route](../../../crates/formats/pathfind/src/incursion/environment.rs)
as the host. The road sits at elevation 4 in world units.

| Kind | Environment | Approach and return | Lower floor / control |
|---|---|---|---|
| Freight | `gorge` | Descend under two rock arches to a river vault and climb out upstream | −4 / −0.5 |
| Shore | `island` | Leave the seafront by vehicle and cross the shallows to an offshore island | 4 / 11 on the mainland |
| Shore | `seafront` | Visit the coastal temple and descend the sand beach to the sea | 4 / 11 |
| Landing | `ridge` | Double back under a [split rock roof](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/overhang.rs), take the high walk through two [lit gateways](../../../crates/apps/studio-director/src/director/live/place/kit/forerunner/environment/summits.rs) and descend through the basement | 6 / 11 |

Every station deck has a canted skirt overhanging both walking edges, with
a trim band on its face. Each cheek end has an inset panel. Two raked
pylons stand off the far edge and rise 3.7 units above the deck, so the
station reads from the yard.

The ridge basement has a canted cornice on both eaves and a raised spine
on its roof. Both break over a gap in the roof that lets a shaft of sky
into the passage. A canted hood stands over the passage mouth facing the
yard, and the walls are panelled.

Following forerunner-lighting, walls and rims are unlit. Light comes only
from roof gaps, light wells and focal pieces: the stores' well and lit
column, the gallery console, the temple's suspended pointer, the crypt's
hologram lens and the ridge gate lights. The station test fails if any
other station piece carries light.

The stores under each deck are furnished as a Forerunner interior. Prism
ribs hang 0.3 under the soffit as coffers. The beam breaks over the middle
into a light well up to the deck's underside, framed in trim. Under the
well on the far side, a lit column between two dark fins is the room's
focal point, flanked by two pilasters with trim capitals.

Trim inlays run either side of the spawn line. Both doorways have trim
jambs up the raked cheeks and a lintel. The long sides stay open as the
sightline out.

The stores' spawn line, the stores point and the native navigation strip
stay clear, with at least 2.15 units of headroom under the ribs. The design
follows the forerunner-architecture, forerunner-scale, forerunner-lighting
and holograms articles. No reference card covers an interior yet.

The walk's flight is ribbed on both sides: raked buttresses every 6 units
with chamfered caps, under a trim band along both edges. All of it stays
below the walking surface and outside its width.

Only the pylons rise above the deck top, and only off its far edge. The
skirt hangs 0.15 below the beam and the hood keeps 3 units over the mouth,
so the walk, stores and landing checks are unchanged. The well and the
column light the room through the built-light bake.

The [interior kit](../../../crates/apps/studio-director/src/director/live/place/kit/forerunner/environment/interior.rs)
fits a wall complex in the gorge and a relic temple on either coast. The
gorge control gallery has a screened flank behind the gun line and a
service room with a river window below.

The temple has a split roof over the return bridge, a glazed upper gallery and a second porch entrance to the relic room.
The lower window frames a faceted socket that remains after the player takes the relic.

Both upper halls are coffered with prism ribs at least 3.5 units over the
deck, kept clear of the roof cuts, which stay their only daylight. The
nave's west mouth is framed as a portal, with a trim lintel and jambs
against both parapets. Their focal points are the lit console and the
suspended pointer, and their sightlines out are the open water side and
the nave's open bays. The rooms below them are the furnished stores.

The [proposal check](../../../crates/apps/studio-director/src/director/live/place/check/interior.rs)
walks each flank in both directions, checks cover between the aisles and
requires 1.2 world units of clearance at the interaction. The report's
`checks.interior` gives the player routes and anchors in world coordinates.
The guards use the packed flight and lower aisle, with the verified
positions in `checks.native_corridor.defense`.

The two interiors follow
Ick brief `80e7eae959ca` using valley-landmarks, forerunner-terrain and
forerunner-buried-works. The interior details follow model brief
`7046b6de02e5` and material brief `f71a6b8f5188` from Forerunner
architecture, lighting, materials and glyphs. All three use articles
without approved cards.

The [vehicle road](../../../crates/apps/studio-director/src/director/live/place/ground/road.rs) bends away from the station after the dismount or pier junction.
The same curve guides both wheel tracks and the exposed outer bank.
The road returns to the centre before the next passage. At nonterminal exits,
`checks.return_drive` lists the 17 checked points from the seam back through both mouths of the passage.

For Shore the sixth shape logit selects the seafront when negative and the island otherwise.

An island follows only a seafront, and a run raises at most one: the mainland fills 240 of the 256 collision patches. The [policy](../../../crates/apps/studio-director/src/director/live/creative/policy.rs) turns an island draw that may not follow into a seafront (see [Route rules](#route-rules)).

The [coast generator](../../../crates/apps/studio-director/src/director/live/place/ground/coast.rs) banks sand under the pier return. A tapered [retaining wall](../../../crates/apps/studio-director/src/director/live/place/kit/forerunner/environment.rs) supports its outer edge. [Shingle and rocks](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/shorefront.rs) follow the waterline as it curves inland beside the wheel tracks.

A dune west of the launch offers a jump beside a [sand-capped shelf](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/strand.rs) that shelters infantry; its steep root stays under the sand, and its bands step in unevenly and slide west as they rise, from a scarp to a shoulder and up gentler bedding to a small tilted crown, so the bed reads as fractured rock with no sheer face and no centred peak. Where windblown sand feathers into grass, worn tracks break across the jump, resume on the sand and turn back inland. Two outcrops in the grass screen a vehicle west of the tree pair and back the alder against the slope. The roadside veranda, headlands and three sloped bands on the high cuts share the bank’s rock.

About 800 metres offshore, low rocks frame the [island landing](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/island.rs) and shelter dismounts. A tapered pier carries the lookout and its [lit crest](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/island/signal.rs) above the switchback. The console points through the window toward the mainland launch. Recessed lights frame the [rifle bay](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/island/cache.rs).

In the [opening cove](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/cove.rs), the first dry sample on the outer headland anchors a spur with two smaller stones stepping down into the surf. Two smaller groups follow the waterline back toward the beach. The wet stones sit on the sampled seabed, with open water between the groups. The [southern cliffs](../../../crates/apps/studio-director/src/director/live/place/kit/landscape.rs) rise to staggered crests that vary with the seed while their bases stay clear of the route.

The lookout bend has a broad downhill shoulder where drivers can steer back onto the trail. Worn wheel tracks mark both routes from the fork.

The eastern reef tapers towards the water. A sentry covers the turn at the foot of the switchback. With eight or more mainland defenders, sentries flank the dismount lane on both sides.

On the seafront, wind exposes shingle along the shoulders of the dune jump. The crest stays pale and the scoured patches fade before the surf. On the island [landing beach](../../../crates/apps/studio-director/src/director/live/place/ground/coast/landing.rs), a dark wet margin follows the water and two wide, nearly solid ebb lines of wet stone band the clean swash above it, strong enough to read from the approach; broken shingle marks the berm and warm sandstone tints the dry upper beach beside the wheel lane. Shape byte 1 at 128 or more makes the island grassy, with turf down to a narrow sand rim over shingle; its wheel lane and tyre tracks keep to the beach and turf covers the climb; byte 3 sizes it at 2, 3 or 4 patches a side, and a larger island keeps the landing and grows outward around a cliff-bound ridge, with a small cove round the lookout stair's footing and beaches all round.

At both ends of the crossing, paired tyre marks bend inland across the sand and fade before the foam. They change the surface blend and leave the driving surface level.

A [drainage channel](../../../crates/apps/studio-director/src/director/live/place/ground/coast/headland.rs) cuts into the western bluff above the island landing. Two [rock crowns](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/island/crag.rs) step back from the edge.

The [crossing check](../../../crates/apps/studio-director/src/director/live/place/check/sea.rs) follows the centre and wheel tracks down the beach and up the landing. Both join the same convex seabed 0.125 world units below sea level. `checks.sea_drive.turnaround` checks the wheel tracks and body clearance as the driver backs east off the saddle, turns between the two cover rocks and drives home. The shelf curves around the island, where `checks.lookout_walk` verifies the climb from the dismount to both lookout positions and back.

A [larger island](../../../crates/apps/studio-director/src/director/live/place/ground/coast.rs) spans whole patches: a 3-patch island reaches 64 wu east of the landing and 32 west, and its massif and ridge centre on that span. On its east plain a level camp at the beach saddle's height is the island's second encounter area, with [cover beds](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/island/camp.rs) in front of its guards and on both flanks. A graded trail (`CAMP_TRAIL`) climbs from the dry passage behind the saddle, crosses the neck west of the cove, passes north of the lookout stair's footing on a low bank and runs nearly level to the camp. The ridge is terrain (`ridge_profile`): a talus apron, a lower cliff band, a sloping bench and an upper band. Towards the camp the bench is broad; on the weather side the two bands close into one face. Slumps pull both bands back in places and spread their debris down the apron, and rubble paints the apron and bench. Low hummocks break the plain beyond the landing frame, except for a level glade west of the ridge where Studio plants the island's pair of trees. Jittered ledges stand on the ridge's lower band, the camp's cover beds vary in size and place, cover clusters of two or three stones sit on the plain away from the camp and its trail, and worn stones lie at the far beaches' waterline.

`checks.island_camp` holds on every 3- and 4-patch island: both camp quads level at the saddle height on one patch each with nothing solid across them, standing room at all four posts, a cover bed within five units in front of each guard, and the trail walked both ways at no more than 15 degrees, with its full graded width at least `CAMP_DRY` (1.5 units) above the sea (`trail.dry_margin`). On a peninsula, `checks.causeway_guard` confirms the crossing guard's post on the saddle has standing room and sees the spit's last section over the landing and every solid.

Every rock hull is [seated](../../../crates/apps/studio-director/src/director/live/place/check/footing.rs). `verify` refuses a place if a rock's base stands more than `SEAT` (0.35 units) above the ground or a supporting hull, or if a rock cuts more than `CUT` (0.3 units) into a hull of another structure. A structure's batches (`name:0`, `name:1`) and the cliff ribs that form each bank (`wall:N`) overlap by design, as do overlays, beach slabs, overhangs, caves and arches; architecture is judged by its own kit. Before the check, [`settle`](../../../crates/apps/studio-director/src/director/live/place/settle.rs) narrows a cutting rock about its foot or draws it back, then sinks it until its foot is in the ground again. Only rock moves; of two rocks, the smaller. The landscape kit sinks each rock's toe at least a tenth of its height below the lowest ground under it. [Rubble paint](../../../crates/apps/studio-director/src/director/live/place/ground/rubble.rs) moves the turf's share of each cell in a ragged ring round every rock's foot to the ground-rock layer. The ring grows with the rock's height. Cliff ribs end in tilted benches, not cones, and their backing is a broad block no taller than the rib, not a tall column.

The island leg's mainland shore differs from the seafront before it even with the same shape (`coast::surface` by environment, `sea_stack`): its beach swings in the other phase, the tall west point is a low terrace with a sea stack off its nose ringed by fallen blocks, the east ridge stands taller and farther out, and its shore stones come from a stream of their own. `an_island_leg_does_not_repeat_the_seafront_before_it` builds both legs from one design and holds the ground and stones apart.

The yard's [margins](../../../crates/apps/studio-director/src/director/live/place/margin.rs) break up open turf beside the route: up to five low swells (half a unit to a unit high, four to six across, turned at random) on a shuffled, jittered grid, each with two or three stones of mixed size off its crown, at least 15 units from every route line and stop (so the ground within six of the route keeps its grade), 7 from any structure and 17 apart. If a leg fails a check with its margins, it is built bare and `checks.margin.dropped` says why.

Bit 6 of shape byte 1 makes the island a peninsula: the same landmass, joined to the mainland by a [causeway](../../../crates/apps/studio-director/src/director/live/place/kit/landscape/causeway.rs) that costs no patches.

The spit is a tombolo of sand 0.35 above the sea, built from 14 convex [slices](../../../crates/apps/studio-director/src/director/site.rs) that share their crown corners. It runs 4 units past the mainland join and the landing, with 1 in 6 ramps buried in both beaches. Shape bytes 0 and 2 bend it into an S of 6 to 12 units, and byte 5 sets where the crown swells between 8 and 15 units across. Both sides shelve into the sea at 1 in 4, and five clusters of sandstone and wet stone sit at the waterline with open sand between them.

The crossing check then reports `checks.sea_drive.via` as `causeway` and drives `checks.sea_drive.causeway` along the bends, out and home, on the higher of the beach and the crown: level wheel tracks, a clear Warthog sweep, no grade over 15 degrees and no sample awash between the joins.

The sand detail takes its tint from the brightest tenth of the installed Zanzibar beach texture. Wind streaks cross the launch and lift the shoulders outside the wheel tracks. Sand darkens near the waterline on each active bank. Live lighting supplies the shadows.

Ocean water stays at world elevation 0 across slots and banks. The inland gorge river sits at −5.5. Scene depth keeps the bed visible in the shallows and attenuates light toward deep teal in the channel. On the ocean, two ripple layers follow broad curves shared across the beach and offshore meshes.

The [gorge](../../../crates/apps/studio-director/src/director/live/place/ground/environment.rs) has a drivable gravel bar below the west approach. Sand follows the shallows and breaks up on steep rock. On the far wall two tilted rock beds expose shelves above three groups of stones. The cut ends above the river, clear of the ford and driving line.

The blockouts follow Ick brief `bfe84520e83ad98823c376f740ac421225e8d58a5920fc93f70211f47f6a3e4b` using the valley-landmarks, forerunner-architecture and forerunner-terrain articles. There are no approved cards.

The [facility](../../../crates/apps/studio-director/src/director/live/place/kit/human.rs) keeps the radio and deck controls on an older structure. Tents, service yards and cranes belong to unshaped fixtures. The opening lookout keeps its radio when the Director chooses the facility or terrace.

The [scenery pass](../../../crates/apps/incursion-live/src/director/live/play/scenery.rs)
seats up to ten native cedars and alders on dry ground off the routes.
Each takes its size from the ground over it (`species`): a mature cedar
where ground within twelve units rises more than seven above its root, a
young alder under a lower bank, saplings and alders in the open, so no
sapling stands at a cliff foot.
A pair can grow behind the dune and another behind the western island ridge.
An alder and a sapling can frame the landing if each clears rock and
traffic. The Director keeps acknowledged trees for the return trip.

The trace records placement, unavailability
and cleanup. An ambiguous spawn reply stops further planting until the
next run and can leave an unidentified tree until map teardown.

Studio checks the spawn, routes and join before publishing. The opening counts as history for the first destination. Later draws use published destinations. The offline `opening` report includes the design, scores and rejected tries.

On a seeded live start, the game keeps its player spawn, variant loadout and vehicle bays. Studio's `play/arrival.rs` offers one secondary weapon on the south shoulder of the pad. The seed chooses between the first two weapons for that profile.

| Opening | Preferred extra equipment |
|---|---|
| Facility | SMG or plasma rifle |
| Terrace | Plasma pistol or carbine |
| Beach | Needler or SMG |
| Alpine | Carbine or plasma rifle |

`expedition/driver.rs` checks the loaded weapon catalogue, free space, solid ground and current map epoch. It can substitute another secondary from the profile. A missing kit, blocked pad or failed placement leaves the regular start intact.

Seed bit 2 requests a Pelican and bit 3 picks its direction. With bit 4 set too, the [opening flight](../../../crates/extensions/game/src/agent_methods/incursion/native/arrival/ride.rs) carries the Warthog and Studio places the weapon loose on the shoulder. Both bodies share the wireframe reveal. The Pelican lowers the vehicle over the forward bay and releases it facing the road.

The aircraft forms from the survey grid as it approaches the pad. On weapon flights the capsule must settle before the selected weapon appears beside it. One marker tracks the aircraft and its payload until departure. It yields to encounter guidance and disappears when the player boards, leaves the pad or reaches the pickup.

On vehicle flights, seed bit 5 requests a Marine in the passenger seat after landing. Hosts without the method or a safe equipped flight use the parked vehicle and loose weapon. After acceptance or an uncertain reply Studio cannot spawn the same payload again. The `arrival` trace records the secondary weapon choice.

| Policy field | Selection rule per attempt |
|---|---|
| `draws` | Draw one whole proposal with no history, otherwise 24. |
| `layout_repeats` | Prefer the fewest matches among committed destinations. Compare approach, presence of a foot crossing, vault type and exit. Ignore exit for every comparison in slot 4, which ends in a turning court. |
| `environment_cost` | Subtract 0.3 for each earlier match of the environment (the last one can't repeat; see [Route rules](#route-rules)). A new roof or opposite bank still counts as the same route. |
| `nearest_separation` | Raw distance to the closest previous shaped design, measured as the mean absolute difference across eight shape bytes divided by 255. |
| `ranking`, `affinity` | Responsive ranking breaks ties on distance, affinity, scale and task history. Driving favours either coastal pier, exploration and returns favour the ridge, and low-road travel favours the gorge. Affinity also includes the passage and stores responses. Distance and affinity are null without a previous shaped design. |
| `passage_response` | The portion of affinity that scores the transition between the last exit, the next approach and its outlet. The first proposal uses the opening as its predecessor. |
| `stores_response` | The portion of affinity that scores timing, which affects the native formation and the ceiling in fixed facilities. It contributes zero without shape values for both designs. |

A scale change adds 0.32 to the score, or 0.95 after two consecutive
destinations of one scale. Repeating the last published task costs 0.65.
A forced task applies to all candidates.

After two equal scales, half
the draws move driving and walking evidence toward neutral, retaining
one quarter of its strength. The network predicts each complete layout.
Ranking uses the actual observations. The winning draw records its
`travel_weight` alongside the original signals.

On shaped compact fixtures without `environment` the high road follows a cliff edge beyond the
crossing. At 64 world units from the join, leave the vehicle and turn
toward dispatch. The [covered passage](../../../crates/apps/studio-director/src/director/live/place/kit/forerunner/veranda.rs)
turns under rock and opens across the yard at 76. Cross the wash to
join the front ramp walk.

Drivers can follow the rim around the rock and rejoin the centre line
at 92. Wide sites keep an open bank and turn toward the yard earlier.

Studio reports the dismount, reveal, waypoints and steepest grade in
`checks.veranda_walk` on compact sites with a shape. The inner bend
sets the width, the vault sets roof height and the rim span and fork
timing set how far the shelf projects.

Studio checks the walk in both directions. The yard must be hidden
from the dismount, the exit from the dismount and elbow, and the yard
visible from the mouth. The veranda's rock or the ground hides them: on
retail ground a bank stands in for the veranda
([retail ground](../studio-director/retail-ground.md), "In the game").
The squad uses the same front ramp on either scale.

After an open pass, the Director favours a compact approach. After a
projecting tunnel rib, it favours a wider approach. On a wide approach,
exploring on foot increases the preference for a low tunnel at the exit.
Driving favours headroom and longer openings, while revisiting favours
daylight farther around the turn.

In fixture [stores](../../../crates/apps/studio-director/src/director/live/place/kit/human.rs),
`shape[2]` moves the low ceiling along the main aisle. The bypass narrows
overhead at the opposite end. The low stretch runs for 8 world units on
compact sites and 5 on wide sites. `shape[7]` sets the underside between
1.92 and 2.10 units above the yard.

The [ranker](../../../crates/apps/studio-director/src/director/live/creative/policy.rs)
favours earlier cover on foot and a longer opening view when driving.
With a neutral travel signal, the first destination favours a longer
view after a facility and earlier cover after an outdoor start.

Later
destinations favour moving the low stretch relative to the last site.
Exploration on foot or a qualified return increases that preference.
The score ranks whole proposals, so consecutive sites can still match.

Studio fits a local 31 → 32 → 22 network once from synthetic design
examples. Its inputs combine six player signals, eleven seeded values
and fourteen values summarising committed designs. Eight outputs shape
the approach, three shape a tunnel and eleven score choices including
the exit and objective sequence. The solver can reject a proposal.

For nonterminal exits a [second network](../../../content/incursion/local-cover.json)
estimates local overhead cover from opposing side clearances. Its
[training samples](../../../scripts/incursion/space/README.md) come from
Studio collision queries. The shared passage has 7.4 world units on
each side at eye height, so every proposal gets the same estimate.

This is a fixed influence on close decisions. Player signals and
history enter through the layout network.

The receipt keeps the raw exit score in `head_scores[14]`. Add
`0.2 × (cover_prior − 0.5)` to obtain `effective_exit_logit`. A positive
score selects a tunnel before menu overrides.

Mapping a local ceiling to a whole passage
and choosing this weight are design decisions. Neither the survey
nor the [offline concept study](../../../scripts/incursion/concepts/README.md)
measures player preference.

The policy favours physical variety without guaranteeing unique layouts.
Changing only the side, kind or tunnel section earns no variety credit.
The [offline scorer](incursion-scorer.md) is a separate model.

## Route rules

Every candidate keeps three rules, whatever its scores
([`route_allows`](../../../crates/apps/studio-director/src/director/live/creative/policy.rs)):

| Rule | Detail |
|---|---|
| An island only right after a seafront | The leg before an island is a seafront, so destination 1 is never an island. A run still raises at most one island. |
| No environment twice in a row | The opening has no environment and constrains nothing. |
| Destinations 1 and 4 differ | In environment or in template, the approach (split or switchback) and scale. |

The policy enforces them while decoding each draw, not by throwing
proposals away. A draw whose environment head breaks a rule takes its
strongest head that may follow and keeps every other head.

A Shore head
keeps its cut when it can and otherwise takes the other side of the same
control: an island cut becomes a seafront, and a seafront cut right after
a seafront carries on to the island. Right after a seafront each draw is
also ranked as the same layout out on the island, so the coast continues
when play favours it. An island that would keep the seafront's template
(approach and scale) takes the other approach, so its yard and structures
stand elsewhere (`part_from_seafront`), and its mainland shore is its own
(see the island leg's shore under the coast). Gorge and ridge differ, so a legal environment
always exists.

`five_hundred_routes_keep_the_rules_and_their_variety` composes 500 seeds
with varied signals, checks the rules leg by leg and holds a floor and
ceiling on each environment per leg. On 2026-12-18 the counts per leg
(gorge, island, seafront, ridge) were 174/0/145/181, 116/26/149/209,
155/50/184/111 and 111/103/93/193.

