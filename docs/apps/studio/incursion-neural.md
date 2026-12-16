# Incursion with the neural Director

Status: Direct play requests native actors. Studio supports offline route composition, traversal and native encounters. Squad travel remains a [design target](director.md#incursion-design-target).
Code: [Composition and observations](../../../crates/apps/studio/src/director/live/creative.rs), [policy](../../../crates/apps/studio/src/director/live/creative/policy.rs) and [publication](../../../crates/apps/studio/src/director/live/play.rs).
Tests: `incursion_compose_replays_checked_geometry_offline` and `incursion_neural_requires_seeded_live_traversal` in `crates/apps/studio/src/api/director.rs`.
Switch: none.

## Choose how to start

**Direct play** uses `h2 play --level incursion`. The [private host](editor-scenario.md#new-maps)
uses the local Open kit and packed navigation. A matching `h2studio`
runs the Director headlessly and prints the seed and trace directory.
Leave that run under the companion's control.

### Rate a Director action

During desktop gameplay press **↑** to like the latest action or **↓** to
dislike it. A two-second notice names the target. An opposite vote changes
the rating.

Holding a key or voting the same way twice adds no extra vote.
The arrows retain their normal function in menus and text entry.

The private companion reports the starting area, a committed destination
or a confirmed patrol warning. Hidden plans and individual gate cuts leave
the target unchanged. A vote rates the latest reported action even after
backtracking. Feedback stays local and does not change play or train a model.

The game saves `feedback.jsonl` beside `incursion.jsonl` in the printed trace
directory. Each line contains `action`, `vote` and `voted_at_ms`. Use the last
vote for each combination of run, kind, index, tick and elapsed_ms.

### Launch options

**Menu play** passes the selected Incursion variant's options to the
companion at launch. Both settings default to Director.

In native play Sweep requires clearing the defenders and reaching the upper deck.

Recover marks the stores while the garrison is strong. Once its guards
move away, enter the room to take the intel even during combat. Clear
the remaining defenders and deliver to the marked control. Losing the
carrier resets the pickup.

Extract accepts either marker after
clearance. Director selects the task. Exits can require tunnels or open passes after
destinations 1–3. These options apply only to destinations.

Studio applies these choices before comparing candidate routes and to
each checked reserve. A forced neural tunnel uses the same proposal's
section. A forced pass removes it. A reserve uses its fixed geometry.

The run trace records nondefault choices under `config.menu`. Scores
still describe the model's prediction. The reveal records the plan played.

**Separate Studio sessions** use the owner socket. Only live play needs
a paired game. Lab jobs and editor launches leave the Director to the caller.

| [`director.incursion`](director.md#incursion-api) request | Effect |
|---|---|
| `{"action":"compose","seed":42,"signals":[[1,1,0,0,0,0],[0,0,1,0,1,1]]}` | Solve two destinations offline. The first responds to a high drive, the second to exploration on foot and a return to the deck. |
| `{"action":"start","source":"neural","seed":42}` | Start traversal with objectives and gates, without native actors or opposing bots. |
| `{"action":"start","source":"neural","seed":42,"population":"native"}` | Request the same native population as direct play. Omit `traversal`. |
| `{"action":"status"}` | Read the seed, mode, evidence, current and pending plans, and the source of the last published place. |
| `{"action":"stop"}` | End the run and leave the published ground in place. |

Start alive on the pad of a fresh, resumed [private Incursion host](editor-scenario.md#new-maps)
with zero Clankers. Studio requires `incursion.status.traversal_ready`.
The [host](../../extensions/agent/agent-api-sim.md#incursion-encounters)
runs captures and rewards. Studio opens the earned gates.

Native play also requires `incursion.status.native_ready`. Check
`native_refusal` if unavailable. The portal opens first.

In native play, Studio sends an optional `guide_walk` from the destination
checks in [place/check.rs](../../../crates/apps/studio/src/director/live/place/check.rs).
Both walks start at the yard and must pass in both directions.

| Task | Checked route used for guidance |
|---|---|
| Recover | `checks.intel_route` turns at the loading door and follows the start of `checks.stores_walk` between the bulkheads to the intel. |
| Sweep on a compact site | `checks.dispatch_walk` takes the short ramp beside dispatch to the upper deck. |
| Sweep on a wide site or Extract | No `guide_walk`. The usual objective markers apply. |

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

The Director selects ten defenders for compact layouts and twelve for
wide ones. A vehicle rush can add one defender and hostile traffic.
Two successive sites cannot both escalate.

A death reduces the next garrison to three landing guards, two stores
guards and a single Grunt watching the yard from the ramp. Finishing with the Marine
alive earns support. The
layout network proposes the site and rules choose the response from
travel evidence, the previous roster and the objective receipt.

On a first foot approach or a support site, exploring the side passage
on foot opens a stocked cache once. The Director checks the pickup handle
before removing the shutter. A missing item leaves the shutter closed.
The trace records the choice in `reveal.pacing` and the successful
opening in `side_room_open`.

An ally can transfer squads when boarding. The host verifies the seat
and actor identity, then leaves the receiving squad intact on retirement.
If the private Director fails, the desktop shows an error and keeps the
game open. Restart Incursion to resume directed play.

The seam and control remain navigation checks. A segment
between the posts at 0.6 world units above each floor must clear the
solid hulls. This checks geometry only. Placement failure ends the run.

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

Single encounters always resolve on the deck. Relays start in stores.
Only an Either encounter targeting the yard uses the forward screen.

This rule varies sentry spacing and the stores
leader's position within the same flight. Landing guards stay at the
control. The layout network does not set individual actor coordinates.

`mobile: false` excludes patrols
between sites. The [Rush pilot](director.md#incursion-pilot)
uses opposing bots and separate redirect rules.

Both neural modes use local inference without Rush or a language model.
Owner requests for neural `start` and `compose` require an unsigned 32-bit seed.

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
from samples and resets them on publication. Only committed destination
designs enter `history`.

The first two shares each stay at 0.5 until they have 3 world units of
eligible travel. For the fork, both ends of a step must match the same
high or low road. Absolute progress along x must exceed the change in
lateral offset from that road's curved centre line. Reversing along a
road counts, while walking straight across the fork gives neither road credit.

Signals 4–6 stay at 1 once observed in that place. Driving the high road
alone leaves signal 5 unset. The lookout requires a voluntary stop on
foot or a qualified return, just like a deck.

## How Studio chooses a layout

Before the first player observation, the fitted policy takes a seeded
draw with neutral travel signals. A compact tunnel gives a facility,
a wide tunnel a cliff terrace, a compact pass an alpine cut and a wide
pass a shingle beach. These are terrain and structure profiles using
the existing materials. The beach has no simulated water.

The [terrain profile](../../../crates/apps/studio/src/director/live/place/ground.rs)
changes both the near shelf and the far ridge at a destination.
Freight has staggered cliffs and a rock overhang on the low road when
`shape[7]` is below 170. Landing has stepped terraces and two projecting
wings above dispatch. Shore leaves the deck open across a winding channel
under the pier, with a single headland on the opposite bank.

The channel uses a rendered water surface at zero elevation. The pier
and its published terrain select the bank. Water adds no swimming or
vehicle physics. The banks and bed use ordinary terrain collision.

The [facility](../../../crates/apps/studio/src/director/live/place/kit/human.rs)
keeps the radio and deck controls on an older structure. Tents, service
yards and cranes belong to unshaped fixtures. The opening lookout keeps
its radio when the Director chooses the facility or terrace.

The [scenery pass](../../../crates/apps/studio/src/director/live/play/scenery.rs)
searches both banks for dry ground off the routes. Groups of cedar and
alder can occupy separate ledges, up to ten trees per place.
It uses the starter's retained scenery and keeps acknowledged objects
for the return trip.

The trace records placement, unavailability
and cleanup. An ambiguous spawn reply stops further planting until the
next run and can leave an unidentified tree until map teardown.

Studio checks
the spawn, routes and join before publishing. The opening counts as
history for the first destination. Later draws use published destinations.
The offline `opening` report includes the design, scores and rejected tries.

| Policy field | Selection rule per attempt |
|---|---|
| `draws` | Draw one whole proposal with no history, otherwise 24. |
| `layout_repeats` | Prefer the fewest matches among committed destinations. Compare approach, presence of a foot crossing, vault type and exit. Ignore exit for every comparison in slot 4, which ends in a turning court. |
| `nearest_separation` | Raw distance to the closest previous shaped design, measured as the mean absolute difference across eight shape bytes divided by 255. |
| `ranking`, `affinity` | Responsive ranking breaks ties on distance, affinity, scale and task history. Affinity combines the player's road choice, driving, exploration, visits and returns with the passage and stores responses. Distance and affinity are null without a previous shaped design. |
| `passage_response` | The portion of affinity that scores the transition between the last exit, the next approach and its outlet. The first proposal uses the opening as its predecessor. |
| `stores_response` | The portion of affinity that scores where the stores aisle ceiling drops. It contributes zero without shape values for both designs. |

A scale change adds 0.32 to the score, or 0.95 after two consecutive
destinations of one scale. Repeating the last published task costs 0.65.
A forced task applies to all candidates.

After two equal scales, half
the draws move driving and walking evidence toward neutral, retaining
one quarter of its strength. The network predicts each complete layout.
Ranking uses the actual observations. The winning draw records its
`travel_weight` alongside the original signals.

On shaped compact sites the high road follows a cliff edge beyond the
crossing. At 64 world units from the join, leave the vehicle and turn
toward dispatch. The [covered passage](../../../crates/apps/studio/src/director/live/place/kit/forerunner/veranda.rs)
turns under rock and opens across the yard at 76. Cross the wash to
join the front ramp walk.

Drivers can follow the rim around the rock and rejoin the centre line
at 92. Wide sites keep an open bank and turn toward the yard earlier.

Studio reports the dismount, reveal, waypoints and steepest grade in
`checks.veranda_walk` on compact sites with a shape. The inner bend
sets the width, the vault sets roof height and the rim span and fork
timing set how far the shelf projects.

Studio checks the walk in both directions. The exit must be hidden
from the dismount and elbow, and the yard visible from the mouth.
The squad uses the same front ramp on either scale.

After an open pass, the Director favours a compact approach. After a
projecting tunnel rib, it favours a wider approach. On a wide approach,
exploring on foot increases the preference for a low tunnel at the exit.
Driving favours headroom and longer openings, while revisiting favours
daylight farther around the turn.

In [stores](../../../crates/apps/studio/src/director/live/place/kit/human.rs),
`shape[2]` moves the low ceiling along the main aisle. The bypass narrows
overhead at the opposite end. The low stretch runs for 8 world units on
compact sites and 5 on wide sites. `shape[7]` sets the underside between
1.92 and 2.10 units above the yard.

The [ranker](../../../crates/apps/studio/src/director/live/creative/policy.rs)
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

## How a tunnel responds

For a tunnel exit in slots 1–3 the network proposes `design.section`
separately from `design.shape`. Each entry is an integer from 0 to 255.
The [tunnel builder](../../../crates/apps/studio/src/director/live/place/kit/forerunner.rs)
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
| Reach an eligible exit | One staged `world.region.set` installs the checked destination and removes the front leaves. All three webs remain solid. Native runs include the solved `checks.native_corridor.walk` in this upload. |
| Mark the opening | When the renderer detects the new destination, dust falls briefly on the separating webs and upper jambs. It fades within 0.6 seconds and leaves the road and collision unchanged. Slow frames can skip intermediate cuts. |
| Clear the passage | After the gameplay check, Studio removes the webs at 9, 6 and 3 units before the join, in order. Each edit removes one instance and its collision together. The ground, roof, walls and return route stay in place. |
| Paint the destination in | When the renderer sees the first web gone, the destination forms from the join outward in 2.5 to 4.5 seconds. Wire outlines lead, a band of hard-light panels fills them, and the panels cool into the material. Ground rises into place behind the fill. The order follows the structure, from the floor up the walls to the roof. Until the first cut, the destination draws whole behind the webs. |

The paint-in changes drawing only. Every piece and its collision arrive with the staged upload, and each cut removes its web and collision together. The fill starts at the join while two webs still stand, so it leads the player into the destination.

The order and the noise come from the published geometry, so a replay of the same plan paints the same way. A late frame jumps ahead, and the destination draws whole once the fill has crossed. Details are in [Incursion passage formation](../../engine/native-render/objects/native-objects-programs.md#incursion-passage-formation).

`report.webs` lists the release order. The `reveal` trace records the
destination once, before the frame wait. Each acknowledged removal adds a
`portal` row with its own receipt.

Live `counts` keeps the destination totals and walk binding while
`at`, `commit` and `live_instances` advance with each cut. Native start
uses the final commit. Studio retires the previous pair with their own
original commit.

Before publication the leaves protect the existing route. After publication,
Stop or an unconfirmed cut halts further removals and encounter startup.
Studio keeps the committed history and never replaces the destination or
rebuilds a removed panel.

## Check the result

| Evidence | What it establishes |
|---|---|
| Native `capacity` trace row | A [pool snapshot](../../extensions/agent/agent-api-world.md#simpools) at the opening, crew start or refusal and objective completion. Compare map-local drops with changes in process-wide path searches and `render_effects.particles.skipped.capacity`. Renderer totals come from a separate read. Missing renderer data is null. |
| Offline `journey` row | `index`, `signals`, `plan`, `report`, `policy`, `attempt`, `rejections` and `seam_checked`. The solver checks each join starting at the opening. If all four attempts fail, the call reports the causes. |
| Live `proposal` trace row | Links the policy output to the observation and queued decision or refusal. A revision can replace the unseen proposal. |
| Live `reveal` trace row | Names the actual published plan and source. If no proposal is ready or the upload is definitively refused, a checked reserve can open the exit. Look for `committed_by: "fallback"` in status. |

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

## Not verified

Offline checks establish neither runtime placement nor squad movement.
Opening visibility, timing, visual quality and player response need live evidence.
