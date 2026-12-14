# Incursion neural traversal

Status: Studio composes routes offline and runs traversal or native encounters on a prepared private host. Native travel remains a [design target](director.md#incursion-design-target).
Code: [Composition and observations](../../../crates/apps/studio/src/director/live/creative.rs), [policy](../../../crates/apps/studio/src/director/live/creative/policy.rs) and [publication](../../../crates/apps/studio/src/director/live/play.rs).
Tests: `incursion_compose_replays_checked_geometry_offline` and `incursion_neural_requires_seeded_live_traversal` in `crates/apps/studio/src/api/director.rs`.
Switch: none.

| [`director.incursion`](director.md#incursion-api) on the owner socket | Effect |
|---|---|
| `{"action":"compose","seed":42,"signals":[[1,1,0,0,0,0],[0,0,1,0,1,1]]}` | Solve two destinations offline. The first responds to a high drive, the second to exploration on foot and a return to the deck. |
| `{"action":"start","source":"neural","seed":42}` | Publish the canyon, observe the player and plan the next place during play. |
| `{"action":"start","source":"neural","seed":42,"population":"native"}` | Require an open kit and bind a local crew member and a defender to each published crossing. |
| `{"action":"status"}` | Read the seed, mode, evidence, current and pending plans, and the source of the last published place. |
| `{"action":"stop"}` | End the run and leave the published ground in place. |

Start alive on the pad of a fresh, resumed [private Incursion host](editor-scenario.md#new-maps)
with zero Clankers. Studio requires `incursion.status.traversal_ready`.
The [host](../../extensions/agent/agent-api-sim.md#incursion-encounters)
runs captures and rewards. Studio opens the earned gates.

The neural source defaults to traversal. Native play requires `native_ready`
and a matching walk receipt. The host verifies both actor identities,
class and team before acknowledging the encounter. Each handover retires
the previous pair with their original commit. A placement failure ends the
run. The two sides use native perception without a scripted patrol.
Neither mode opens a Rush session or match socket or calls a language model.
Both `start` and `compose` require an unsigned 32-bit seed.

## What informs a proposal

| Signal position | Live evidence |
|---|---|
| 1 | High-road share of longitudinal travel on the two fork roads |
| 2 | Vehicle share of total horizontal travel while driving or walking |
| 3 | Exploration on foot, reaching 1 at 32 world units |
| 4 | A [qualified visit](director.md#incursion-api) to the yard |
| 5 | A qualified visit to the canyon lookout (`rim`) or a destination deck (`deck`) |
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

| Policy field | Selection rule per attempt |
|---|---|
| `draws` | Draw one whole proposal with no history, otherwise 24. |
| `layout_repeats` | Prefer the fewest matches among committed destinations. Compare approach, presence of a foot crossing, vault type and exit. Ignore exit for every comparison in slot 4, which ends in a turning court. |
| `nearest_separation` | Break ties by maximising the distance to the closest previous shaped design. Distance is the mean absolute difference across eight shape bytes divided by 255. With no comparable design the value is null. |

Studio fits the local network once from synthetic examples of design
preferences. It combines evidence with seeded variation and recent
designs to propose terrain, architecture, a control and an objective
sequence. Mirroring a place or changing its kind alone earns no variety
credit. The solver checks the selected proposal and can reject it.

The policy favours physical variety without guaranteeing unique layouts.
The [offline scorer](incursion-scorer.md) is a separate model.

## How the passage opens

The canyon and destinations 1–3 have two front leaves and three solid
panels called webs. The trigger sits past the bend, 24 world units before
the join and 12 before the leaves. Studio checks the sightline from the
road centre, each web's full span from wall to wall and floor to roof,
and the open drive on the permanent ground. Slot 4 ends in a turning court.

| Step | What changes |
|---|---|
| Reach an eligible exit | One staged `world.region.set` installs the checked destination and removes the front leaves. All three webs remain solid. Native runs include the solved `checks.native_corridor.walk` in this upload. |
| See the new ground | The renderer starts a single cyan sweep across the webs and into the new place. It crosses the join in about 0.2 seconds from first observation. Frame timing can skip intermediate cuts. |
| Clear the passage | After the host advances three gameplay ticks, Studio removes the webs at 9, 6 and 3 units before the join, in order. Each inline edit removes one instance and its collision together. The ground, roof, walls and return route stay in place. |

`report.webs` lists the release order. The `reveal` trace records the
destination once, before the frame wait. Each acknowledged removal adds a
`portal` row with its own receipt.

Live `counts` keeps the destination
totals and walk binding while `at`, `commit` and `live_instances` advance
with each cut. Native start uses the final commit.

Before publication the leaves protect the existing route. After publication,
Stop or an unconfirmed cut halts further removals and encounter startup.
Studio keeps the committed history and never replaces the destination or
rebuilds a removed panel.

## Check the result

| Evidence | What it establishes |
|---|---|
| Offline `journey` row | `index`, `signals`, `plan`, `report`, `policy`, `attempt`, `rejections` and `seam_checked`. The solver checks each join starting at the canyon. If all four attempts fail, the call reports the causes. |
| Live `proposal` trace row | Links the policy output to the observation and queued decision or refusal. A revision can replace the unseen proposal. |
| Live `reveal` trace row | Names the actual published plan and source. If no proposal is ready or the upload is definitively refused, a checked reserve can open the exit. Look for `committed_by: "fallback"` in status. |

Offline `compose` returns top-level `counts`. Live status and `reveal` rows
use `journey_counts` for the same cumulative totals.

The route can use up to 256 `patches` and 1,024 `instances`. Studio adds
the canyon and each accepted destination, including gates even after
removal. Rejected and superseded proposals consume no capacity.

For exact replay on the same build, pass the row's `index` and complete
`plan.design` as `design` to `geometry`. Compare its `report` with the
row's report. Omitting `shape` preserves the fixed design.

| Position in `design.shape` (eight integers from 0 to 255) | Effect |
|---|---|
| 1–6 | Outer fork span, inner bend, fork timing, road elevation, ridge relief and cut position, in order |
| 7 | Values of 128 or more open a foot crossing between the rim and wash |
| 8 | 0–84 leave the rim exposed, 85–169 add a broken canopy and 170–255 form a gallery |

The canyon, connection points, four destination slots, building parts and
control rules remain shared. The original forms follow Studio brief
`723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f`
with article guidance only and no approved cards.

## Not verified

Offline checks do not establish that players recognise and exploit a changed
route, or that a native squad can navigate it during play.
