# Incursion with the neural Director

Status: Direct play requests native actors. Studio supports offline route composition, traversal and native encounters. Squad travel remains a [design target](director.md#incursion-design-target).
Code: [Composition and observations](../../../crates/apps/studio-director/src/director/live/creative.rs), [policy](../../../crates/apps/studio-director/src/director/live/creative/policy.rs) and [publication](../../../crates/apps/incursion-live/src/director/live/play.rs).
Tests: `incursion_compose_replays_checked_geometry_offline` and `incursion_neural_requires_seeded_live_traversal` in `crates/apps/studio/src/api/director.rs`.
Switch: none.

See the [encounter matrix](incursion-encounters.md) for squads, controls and rewards.

## Choose how to start

Players select Incursion through [Change Rules](../../extensions/game/party-lobby.md).
The game type supplies the world without a map selection or preview.

For a development run use `h2 play --level incursion`. The [private host](editor-scenario.md#new-maps)
uses the local Open kit and packed navigation. The Director runs inside the
game process ([in-process](editor-scenario.md#new-maps)) and prints the seed
and trace directory. Leave that run under its control.

```text
 h2 play (one process)
 ├─ game thread ── agent queue ◄── LineRpc ── Director thread (incursion-live)
 └─ socket ◄── h2 agent, Studio (read-only checks)
```

`h2 play --level incursion --seed N` fixes the Director's seed (0 to
4294967295) for a reproducible run; without it the Director draws one.
The log prints the seed, the game shows it while GAME MENU (or a campaign
pause) is open, and the
[run summary](#finish-the-run) repeats it.

For tests, `--incursion-force LIST` turns seed-gated features on for that
run, comma-separated:

| Name | Forces |
|---|---|
| `pelican` | The opening Pelican flight (seed bit 2) |
| `warthog` | The Warthog in that flight (bits 2 and 4) |
| `marine` | A Marine passenger in the Warthog (bits 2, 4 and 5) |
| `island` | A seafront on destination 1 and the run's one island on destination 2, as the [route rules](#route-rules) require |
| `causeway` | The same, with the island as a peninsula on a causeway (implies `island`) |
| `carrier` | The capital ship on the first island visit with ten or more defenders, outside relief |
| `delta` | Destination 1 in the Delta Halo biome: a ridge when the route allows, Delta's moss and granite ground (`place::Biome::Delta`, the `delta.*` roles) and up to 36 of its ancient trees, leafy trees and bushes in dense groves. The pieces come from `05a_deltaapproach` through the template's `import` |

The flags apply only to direct private play, not to rounds started from
the Incursion menu or the lab. The other seed bits still come from the
seed, so `--seed N` with the same list repeats the run.

The island is forced only where the rules allow it, straight after a
published seafront. If destination 1 falls back, its ladder tries the
seafront first so destination 2 can still raise the island.
Code: [`Force`](../../../crates/apps/studio/src/director/live/brain.rs) and
[`MenuOptions::force_coast`](../../../crates/apps/studio-director/src/director/live/gate.rs).

### Rate a Director action

During desktop gameplay press **↑** to like the latest action or **↓** to
dislike it. A two-second notice names the target. An opposite vote changes
the rating.

Holding a key or voting the same way twice adds no extra vote.
The arrows retain their normal function in menus and text entry.

The direct-play Director reports the starting area, a committed destination
or a confirmed patrol warning. A fresh challenge on familiar ground names
the same destination with its own tick. Hidden plans and gate cuts leave
the target unchanged.

A vote rates the latest reported action even after
backtracking. Feedback stays local and does not change play or train a model.

The game saves `feedback.jsonl` beside `incursion.jsonl` in the printed trace
directory. Each line contains `action`, `vote` and `voted_at_ms`. Use the last
vote for each combination of run, kind, index, tick and elapsed_ms.

### Launch options

**Menu play** passes the selected Incursion variant's options to the
Director at launch. Both settings default to Director.

In native play Sweep requires clearing the defenders and reaching the upper deck.

Recover places a carryable flag inside the stores on a generated route.
Bring the flag to the yard while defenders are still alive or after
clearing them. Losing the flag leaves its marker at the dropped object.

If the host cannot set up a flag safely it reports the reason and uses intel.
Enter the room after nearby guards move away, clear the remaining defenders
and deliver to the marked control. Losing the carrier resets the intel.

Extract accepts either marker after
clearance. Director can also mark a specific Elite, assign a stores clear,
or offer a contested hill or territory.

The route can include tunnels or open passes after
destinations 1–3. These options apply only to destinations.

Studio applies these choices before comparing candidate routes and to
each checked reserve. A forced neural tunnel uses the same proposal's
section. A forced pass removes it. The neural reserve is the first rung of the [fallback ladder](#when-a-destination-fails) that builds, a gorge with fixed terrain controls unless the route rules rule it out.

The run trace records nondefault choices under `config.menu`. Scores
still describe the model's prediction. The reveal records the plan played.

**Separate Studio sessions** use the owner socket. Only live play needs
a paired game. Lab jobs and editor launches leave the Director to the caller.

| [`director.incursion`](director.md#incursion-api) request | Effect |
|---|---|
| `{"action":"compose","seed":42,"signals":[[1,1,0,0,0,0],[0,0,1,0,1,1]]}` | Solve two destinations offline. The first responds to a high drive, the second to exploration on foot and a return to the deck. |
| `{"action":"start","source":"neural","seed":42}` | Travel freely with optional objectives and no population. |
| `{"action":"start","source":"neural","seed":42,"population":"native"}` | Request the same native population as direct play. Omit `traversal`. |
| `{"action":"status"}` | Read the seed, mode, evidence, current and pending plans, and the source of the last published place. |
| `{"action":"stop"}` | End the run and leave the published ground in place. |

Start alive on the pad of a fresh, resumed [private Incursion host](editor-scenario.md#new-maps)
with zero Clankers. Studio requires `incursion.status.traversal_ready`.
The [host](../../extensions/agent/agent-api-sim.md#incursion-encounters)
runs optional challenges and rewards. Driving past an unfinished task
leaves it behind without an award.

### Continuous travel

The network ranks unseen layouts using travel signals and the history of
installed designs. Studio uploads one stretch ahead when the player is
within 104 world units of the join on foot or 132 in a vehicle. It clears
the temporary barriers while the current encounter stays active.

Crossing the approach line changes the active challenge, even during a fight.
A late sample can trigger both operations together.

All four stretches stay in the same map. The last court holds the
[extraction](#finish-the-run). In native play, after 15 seconds on the fourth or a later
visit and before the extraction is offered, returning along another generated site's road can bring a new
challenge. It keeps the terrain, navigation and open doors.

The host prepares each staged stretch as a set of terrain BSPs while
the starter map stays loaded. Collision and drawing share each tile's
indexed triangles. The host checks shared edges and publishes the land,
structures and navigation at a tick boundary. The renderer keeps unchanged
sections resident and uploads replacements on the next draw.

The starter map reserves paired navigation sectors for each road crossing.
Opening the passage binds these to live ground on both sides.
[`world.region.status`](../../extensions/agent/agent-api-edit.md#incursion-regions)
reports the bindings, collision trees and render residency.

On a return visit only the task and population are reconsidered. The host must confirm retirement
before another squad starts. The run ends at the extraction, or when stopped or failed.

Native play also requires `incursion.status.native_ready`. Check
`native_refusal` if unavailable. The ground must be ready before crew activation.

In native play, Studio sends an optional `guide_walk` from the destination
checks in [place/check.rs](../../../crates/apps/studio-director/src/director/live/place/check.rs).
Both walks start at the yard and must pass in both directions.

| Task | Checked route used for guidance |
|---|---|
| Recover | `checks.intel_route` leads to the lower entrance and the pickup. A physical flag has its own live marker. |
| Sweep on a compact fixture | `checks.dispatch_walk` takes the short ramp beside dispatch to the upper deck. |
| Sweep on a generated route or wide fixture, or Extract | No `guide_walk`. The usual objective markers apply. |

The host checks the route against the objective and deck coordinates.
The [objective HUD](../../../crates/extensions/game/src/agent_methods/incursion/objective.rs)
points to the yard on the central approach. Within 1.5 world units of
the walk it shows the next turn, advancing when the player gets within
0.55 units or passes the turn. The road centreline also leads to the first turn.

On the final leg or away from the walk on a
flank or the original ramp, the marker points to the destination.
Defender cleanup and delivery keep their own markers. The native squad
still uses the original ramp and its bound walk.

A living player
on either fork activates the encounter 12 world units before the Marine
on foot or 44 in a vehicle. Both distances are measured
along the route's X axis.

The host checks each post against the live floor binding, classes and teams.
At full strength, four guards defend the landing, three occupy the stores
and six cover the approach. Native perception controls their turns after
placement.

### Moment-to-moment response

[Tempo](../../../crates/apps/incursion-live/src/director/live/play/tempo.rs)
reads the player's body and shield and the verified roster every sample
(at least six game ticks apart). Three nearby defender losses within
12 seconds with the Marine alive, shield at least 60% and body at least
75% earn a reward. Nearby means within 24 units at the previous reading.
This measures local progress without attributing individual kills.

A second burst after a ten-second cooldown can add pressure. Missing
readings or gaps over one second interrupt the evidence.

Death or two seconds at or below 20% shield takes priority. Relief
reduces an unplaced squad to six. Ordinary compact and wide groups have
ten and twelve defenders respectively.

Pressure can add one and request hostile traffic. Consecutive groups cannot both escalate. The Director leaves actors already in view in place.

On reveal or revisit, `island_visit` records continuous travel from the shallows onto the previous island's dry patrol strip. This prevents a vehicle bypass from increasing pressure by itself. Combat can still earn rewards or trigger relief.

A reward or relief opens a stocked side room from anywhere once the
player is alive. Exploring the passage on foot can also open it on a
first foot approach or with support.

Studio checks the pickup handle
before removing the shutter. A missing item leaves it closed. See
`reveal.pacing`, `pacing_changed` and `side_room_open.reason` in the trace.

An ally can transfer squads when boarding. The host verifies the seat
and actor identity, then leaves the receiving squad intact on retirement.
If the private Director fails, the desktop shows an error and keeps the
game open. Restart Incursion to resume directed play.

The seam and control remain navigation checks. A segment
between the posts at 0.6 world units above each floor must clear the
solid hulls. This checks geometry only. A placement or publish failure falls back to a simpler design for the same slot; see [When a destination fails](#when-a-destination-fails).

Studio reports `mode: "native"`, `native: true` and `traversal: false`.
The encounter's `native.actors` list identifies the roster. Studio requires
`area_orders: true` on activation.

The Marine starts on the flat approach and holds the first navigation
sector. The upper ramp point remains a sightline check. The Director
uses the chosen approach, timing and active objective to select a formation
and records it in `reveal.formation`.

A timing byte of 96 or above on a
switchback or 160 or above on a split moves the screen uphill. Missing
timing defaults to 128.

A Single encounter uses the deck formation even for a stores clear. Relays start in stores.
Only an Either encounter targeting the yard uses the forward screen.

This rule varies sentry spacing and the stores
leader's position within the same flight. Landing guards stay at the
control. The layout network does not set individual actor coordinates.

`mobile: false` excludes patrols
between sites. The [Rush pilot](director.md#incursion-pilot)
uses opposing bots and separate redirect rules.

Both neural modes use local inference without Rush or a language model.
Owner requests for neural `start` and `compose` require an unsigned 32-bit seed.

## Finish the run

Destination 4 ends in a turning court with no portal. When its encounter
is done, the host drops it as a bypass, or the player reaches the court
without finishing it, the Director offers the run's one extraction. Studio
then stops offering revisits.

```text
destination 4 done / bypassed / court reached
        │
        ▼
incursion.extraction {at: checks.extraction.pickup}
        │   Pelican flies the starter's pass and holds over the spot
        ▼
board it, or stand within 6 wu of the spot while it hovers
        │
        ▼
incursion.summary ──► Merit summary on screen, log line, trace row "summary"
        │
        ▼
Director state "completed"; the Director thread ends
```

The [proposal check](../../../crates/apps/studio-director/src/director/live/place/check.rs)
gives every terminal place `checks.extraction`: the first court spot near
the exit that is level within 0.5 over a 3-unit ring, has standing room,
is walked both ways from the exit at no more than 15 degrees and has no
solid within 6 units across the 30 units above it. A terminal place
without one is rejected like any failed check.

The game's [pickup](../../extensions/agent/agent-api-sim.md#end-a-run)
uses the starter's Pelican survey from the side seed bit 3 picks. It
prefers the low cargo hover and falls back to the high one. With no
transport or a failed flight, the zone alone ends the run. A marker names
the Pelican or the spot over every other Incursion marker.

The summary lists the total Merit, each opened destination with the Merit
banked there and whether its objective was done (a revisit's Merit counts
for its physical site), objectives done, deaths and game time, and the
seed. It stays on screen until the map changes. The play log
closes with the same figures:

```text
play: Incursion extraction complete, seed 42, 1350 Merit [1:300, 2:475, 3:275, 4:300], 4 objectives, 1 deaths, 812s
```

Code: [play/finish.rs](../../../crates/apps/incursion-live/src/director/live/play/finish.rs).
Tests: `every_terminal_place_offers_a_checked_extraction_on_its_turning_court`,
`the_ledger_banks_merit_and_completions_per_site_and_counts_each_death_once`
and the game's `a_pickup_holds_its_hover_until_released_then_leaves_on_the_full_departure`.

## What informs a proposal

| Signal position | Live evidence |
|---|---|
| 1 | High-road share of longitudinal travel on the two fork roads |
| 2 | Vehicle share of total horizontal travel while driving or walking |
| 3 | Exploration on foot, reaching 1 at 32 world units |
| 4 | A [qualified visit](director.md#incursion-api) to the yard |
| 5 | A qualified visit to the opening lookout (`rim`) or a destination deck (`deck`) |
| 6 | A qualified return after leaving a visit area |

`compose` takes 1–4 rows of six numbers in [0, 1], one row per destination.
Use `[0.5,0.5,0,0,0,0]` for no evidence. Live play derives `signals`
from samples and resets them when the active visit changes. Only committed destination designs enter `history`.

The first two shares each stay at 0.5 until they have 3 world units of
eligible travel. For the fork, both ends of a step must match the same
high or low road. Absolute progress along x must exceed the change in
lateral offset from that road's curved centre line. Reversing along a
road counts, while walking straight across the fork gives neither road credit.

Signals 4–6 stay at 1 once observed in that place. Driving the high road
alone leaves signal 5 unset. The lookout requires a voluntary stop on
foot or a qualified return, just like a deck.

## How Studio chooses a layout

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

### Route rules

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

## How a tunnel responds

For a tunnel exit in slots 1–3 the network proposes `design.section`
separately from `design.shape`. Each entry is an integer from 0 to 255.

The [fortress entrance](../../../crates/apps/studio-director/src/director/live/place/kit/forerunner/fortress.rs)
leads to a skylit guard station and a taller power hall. A window above
the desk faces the drive. The instrument on the desk is decorative.

The lookout frames the crossing. Each pane occupies its own
collision hull and transmits [daylight](../../engine/sim-collision/terrain-patches.md#draw).

The desk projects a schematic of the crossing. The temple's socket
projects the relic. Both use a solid lens and a translucent, camera-facing
image without collision. The projection brief `9348a871adef` uses holograms,
Forerunner lighting and Covenant architecture, with no approved cards.

A flank behind the screens connects the rooms on foot. The central drive passes under
the lintel onto three open spans over a cut in the ground. Raked piers
support the ends. The seal carries its latch light away when it opens.

Projection controls pier depth, position shifts the entry bend and
selects an extra skylight, and width controls the roof aperture.

The solver checks both directions through the rooms, then checks the
deck underneath the centre and both wheels in both directions. Inspect
`report.checks.fortress_walk`, `bridge_spans` and `return_drive`.
The generated opening uses the same crossing choices. Terminal sites
end at a turning court.

An open pass carries the wheel tracks around a bend. A coastal strand,
gorge bench or ridge shoulder blends into the common boundary. Up to
three of the ten reserved tree positions sit on that bench. Both joins
preserve the connecting profile before the next selection is known.

For plans without a generated environment or opening, the
[tunnel builder](../../../crates/apps/studio-director/src/director/live/place/kit/forerunner.rs)
changes the five bays between the mouth and the sealed end.

| Section entry | Geometry | Training preference |
|---|---|---|
| 1 | Shoulder projects up to one extra world unit inward. Values above 128 also lower and narrow the ribs between openings. | Exploration on foot favours a deeper overhang |
| 2 | Skylights in bays 1 and 4, 2 and 4, or 2 and 5, with breaks at 85 and 170. The entry curve shifts up to 3 world units toward the first opening. | A return favours light farther along the bend |
| 3 | Opening length along the road grows from 3.2 to 5.2 world units | Driving and lookout interest favour wider openings |

The third bay lies between the two openings. At maximum projection its
central clearance falls to 3.8 world units and the two feet stand 8.4
units apart. The solver sweeps a vehicle envelope of radius 1.5 and
height 2.5 along every four-unit road segment through the five bays.
The last 32 units of the centre line keep the same bend and gate sightline.

The network can also choose a pass. A section
requires a shape and a nonterminal tunnel. A shaped tunnel without a
section derives its dimensions from the fork's relief, cut and vault.
The policy receipt reports `section` as null when unused.

### Surface profiles

A separate offline network learns material proportions from classified
Halo 2 surface areas. Material names suggest open or covered settings.
Ambiguous settings contribute half the area to each. Treat profiles
without direct evidence for a setting as estimates.

Studio embeds [the Halo 2 profiles](../../../content/incursion/halo2-surfaces.json).
It checks the source game and availability before using the profile.
Other games and concept notes stay outside this fit.

For tunnels with a section, `report.experimental_roof_finishes` lists
five predictions in travel order. The section and bay determine a
repeatable sample from the open or covered Forerunner profile. Each
prediction covers a full bay including both halves of a skylight.
Only metal, masonry and panel qualify for a dormant structure.

These are diagnostic predictions. The renderer keeps the authored
materials. The profiles do not change collision, player observations,
squad placement or the layout network. The [training recipe](../../../scripts/incursion/surfaces/README.md)
describes the source split and how to reproduce the fit.

### Offline studies

The [concept study](../../../scripts/incursion/eras/README.md) keeps each
game's evidence separate. Multiple views of a site share a vote. The
builder of a structure and the occupants of a temporary camp have
separate labels. Unknown game credits stay available for reference.

The [connected route study](../../../scripts/incursion/space/composition/README.md)
compares predictions of the next change in walkable floor area against
simple frequency tables. Its inputs describe local floor geometry.
They cannot establish ceiling height or identify a tunnel on their own.
Neither study changes live selection.

## How the passage opens

Only four fixed joins can open. The opening and destinations 1–3 each have
two front leaves and three solid panels called webs. Other walls cannot
be excavated. Slot 4 ends in a turning court.

The trigger sits past the bend, 24 world units before
the join and 12 before the leaves. Studio checks the sightline from the
road centre, each web's full span from wall to wall and floor to roof,
and the open drive on the permanent ground.

| Step | What changes |
|---|---|
| Stream ahead or reach the join | One staged `world.region.set` installs the checked destination and removes the front leaves. All three webs remain solid. Native runs include the solved `checks.native_corridor.walk` in this upload. |
| Mark the opening | When the renderer detects the new destination, dust falls briefly on the separating webs and upper jambs. It fades within 0.6 seconds and leaves the road and collision unchanged. Slow frames can skip intermediate cuts. |
| Clear the passage | After the gameplay check, Studio removes the webs at 9, 6 and 3 units before the join, in order. Each edit removes one instance and its collision together. The ground, roof, walls and return route stay in place. |
| Paint the destination in | Wire appears at the join. After the first web clears and the player comes within 18 world units, the destination forms outward in 2.5 to 4.5 seconds. A band of panels fills the outlines and cools into the material. |

Every piece and its collision arrive with the staged upload. Each cut removes
its web and collision together. The paint-in changes drawing only. It follows
the floor up the walls to the roof and continues if the player turns back.

The order and the noise come from the published geometry, so a replay of the same plan paints the same way. A late frame jumps ahead, and the destination draws whole once the fill has crossed. Details are in [Incursion passage formation](../../engine/native-render/objects/native-objects-programs.md#incursion-passage-formation).

`report.webs` lists the release order. A `stream` row records early
publication and `streamed` names the installed stretch ahead. Each
acknowledged removal adds a `portal` row.

A `reveal` starts a new visit on fresh ground. A `revisit` reuses a physical `site` with a fresh encounter `index`, without adding terrain or design history.

The return check uses the Marine's bound start post. One consecutive, plausible movement sample can carry the approach through retirement of the old roster, including a dismount. A pause, death or changed binding discards it.

Live `counts` keeps the destination totals and walk binding while
`at`, `commit` and `live_instances` advance with each cut. Native start
uses the final commit. Studio retires the previous pair with their own
original commit.

Before publication the leaves protect the existing route. After publication,
Stop or an unconfirmed cut halts further removals and encounter startup.
Studio keeps the committed history and never replaces the destination or
rebuilds a removed panel.

## When a destination fails

A proposal that fails placement spends one of its four attempts. When a
proposal or the checked reserve can't be placed, seamed, counted or
published, Studio rebuilds the same slot from a simpler design and tries
again, up to `FALLBACK_TRIES` (3) rungs of a ladder
([`creative::fallbacks`](../../../crates/apps/studio-director/src/director/live/creative.rs)):

| Rung order | Design |
|---|---|
| Gorge, ridge, seafront | Fixed terrain controls (`shape` all 128) |
| Compact before wide | Each later rung changes the environment or the scale |

Only rungs that keep the route rules are offered. The gorge is the
known-good reserve; the reserve for the next slot is built after the
stretch it follows is known, so it never repeats it.

Each fallback writes a `fallback` trace row with `index`, `rung`,
`design`, `stage` (`place`, `publish` or `published`, the last with
`after`, the failures before it) and `error`, and a line on stderr. The
run stops only when every rung fails too, with
`destination N: K fallbacks all failed`, or when a
refused upload may already be visible (`cannot confirm region commit`).
Offline `compose` uses the same ladder after its four attempts and
records the rung in the leg's `fallback`.

## Check the result

| Evidence | What it establishes |
|---|---|
| Native `capacity` trace row | A [pool snapshot](../../extensions/agent/agent-api-world.md#simpools) at the opening, crew start or refusal and objective completion. Compare map-local drops with changes in process-wide path searches and `render_effects.particles.skipped.capacity`. Renderer totals come from a separate read. Missing renderer data is null. |
| Offline `journey` row | `index`, `signals`, `plan`, `report`, `policy`, `attempt`, `fallback`, `rejections` and `seam_checked`. The solver checks each join starting at the opening. If all four attempts fail, the slot falls back down the ladder (`fallback` names the rung); if that fails too, the call reports the causes. |
| Live `proposal` trace row | Links the policy output to the observation and queued decision or refusal. A revision can replace the unseen proposal. |
| Live `reveal` trace row | Names the actual published plan and source. `geometry` is the published place's report (road `waypoints`, `entry`, `yard`, `exit`, `checks`); the `canyon` row carries the opening's. If no proposal is ready or the upload is definitively refused, a checked reserve can open the exit. Look for `committed_by: "fallback"` in status. |
| Live `fallback` trace row | One per failed or used fallback rung: `index`, `rung`, `design`, `stage` and `error`. |
| Live `crew_activated` and `crew_retired` rows | A native crew started for `index`, and its host confirmed retirement (the next join, or the extraction for destination 4). |

Offline `compose` returns top-level `counts`. Live status and `reveal` rows
use `journey_counts` for the same cumulative totals.

The route can use up to 256 `patches` and 1,024 `instances`. Studio adds
the opening and each accepted destination, including gates even after
removal. Rejected and superseded proposals consume no capacity.

For exact replay on the same build, pass the row's `index` and complete
`plan.design` as `design` to `geometry`. Compare its `report` with the
row's report. Omit both `shape` and `section` for the fixed design.

| Position in `design.shape` (eight integers from 0 to 255) | Effect |
|---|---|
| 1–6 | Outer fork span, inner bend, fork timing, road elevation, ridge relief and cut position, in order |
| 7 | Values of 128 or more open a foot crossing between the rim and wash |
| 8 | 0–84 leave the rim exposed, 85–169 add a broken canopy and 170–255 form a gallery |

The connection points, four destination slots, building parts and
control rules remain shared. The original forms follow Studio brief
`723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f`
with article guidance only and no approved cards.

## Test it

`scripts/agent-drive incursion-run` plays one whole run with no player and
judges it. It starts `h2 play --level incursion --seed N --offline` with its
in-game Director, follows the Director's `incursion.jsonl` and drives `player.0`
over the agent socket. In a lab job it adds `--lab-director`.

```sh
scripts/agent-drive incursion-suite --h2 target/debug/h2 --out /tmp/inc
scripts/agent-drive incursion-run --seed 7 --force island,causeway --out /tmp/inc7
```

The suite runs seed 20 with `warthog`, seed 42, and seed 7 with
`island,causeway`, one game each, and writes `suite.json`.

| Step | How the harness does it |
|---|---|
| Walk | `player.bot` plays the seat on a route along each place's road `waypoints`, over the [live mesh](../../live/bots/navigation/bots-navigation.md#the-live-mesh). A skipped waypoint is a `stuck` finding. With no progress it teleports to the waypoint and logs a `teleport` finding. `--drive route` uses `input.route` and teleports instead. |
| Warthog | `sim.unit.enter` seat `warthog_d`, then `input.pad` steering. An 8-second stall moves the vehicle to the next point. It gets out at destination 1. |
| Encounters | It waits for each crew and watches it move, then the bot fights through the yard and deck for up to 150 game seconds. An objective left undone is an `objective_not_taken` finding. `--god` turns the god cheat on. |
| Finish | Walks to the pickup and boards the Pelican with `sim.unit.enter`, else stands in the zone. |

`--record FILE` records `--record-ticks` (default 1,800, 60 seconds) with game
sound after the arrival, through `scripts/agent-hook record` with
`H2_AUDIO_CLOCK=logical` and `H2_MIX_THREAD=0`. The recorder holds the
session, so the bot gets destination 1's route first and plays on while
the recorder steps the game. `report.json` lists
the bot's `findings`: deaths, stuck spots, teleports and objectives left.
Limits count game seconds (ticks over 30), so a slow debug build gets the
same play time as an optimised one; wall time caps each at ten times.

Each run writes `report.json`, `game.log` and four captures per place to
`--out`. It exits 1 when any check fails:

| Check | Passes when |
|---|---|
| `destinations_published` | A `reveal` row for destinations 1 to 4 |
| `encounters_started`, `encounters_stopped` | `crew_activated` and `crew_retired` for each |
| `squads_moved_on_live_ground` | A live crew member inside the place moved 1.5 units |
| `director_kept_running` | No failed or stopped `end` row and no exhausted fallbacks |
| `extraction_offered`, `summary_with_seed` | An `extraction` row, and a `summary` with the run's seed |
| `seed_on_game_menu` | Start shows the seed line (`seed_line`); closing GAME MENU hides it |
| `four_views_per_place` | Four captures at the opening and each destination |

Code: [incursion.go](../../../scripts/agentdrive/incursion.go).

## Not verified

Offline checks establish neither runtime placement nor squad movement.
Opening visibility, timing, visual quality and player response need live evidence.
