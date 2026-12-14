# Incursion neural traversal

Status: Studio composes routes offline and runs active traversal on a paired private host. Native actors and standalone play remain [design targets](director.md#incursion-design-target).
Code: [Composition and observations](../../../crates/apps/studio/src/director/live/creative.rs), [policy](../../../crates/apps/studio/src/director/live/creative/policy.rs) and [publication](../../../crates/apps/studio/src/director/live/play.rs).
Tests: `incursion_compose_replays_checked_geometry_offline` and `incursion_neural_requires_seeded_live_traversal` in `crates/apps/studio/src/api/director.rs`.
Switch: none.

| [`director.incursion`](director.md#incursion-api) on the owner socket | Effect |
|---|---|
| `{"action":"compose","seed":42,"signals":[[1,1,0,0,0,0],[0,0,1,0,1,1]]}` | Solve two destinations offline. The first responds to a high drive, the second to exploration on foot and a return to the deck. |
| `{"action":"start","source":"neural","seed":42}` | Publish the canyon, observe the player and plan the next place during play. |
| `{"action":"status"}` | Read the seed, mode, evidence, current and pending plans, and the source of the last published place. |
| `{"action":"stop"}` | End the run and leave the published ground in place. |

Start alive on the pad of a fresh, resumed [private Incursion host](editor-scenario.md#new-maps)
with zero Clankers. Studio requires `incursion.status.traversal_ready`.
The [host](../../extensions/agent/agent-api-sim.md#incursion-encounters)
runs captures and rewards. Studio opens the earned gates.

The neural source always plays traversal. It sends no opponents or redirects,
opens no Rush session or match socket and calls no language model.
Both `start` and `compose` require an unsigned 32-bit seed.

## What informs a proposal

| Signal position | Live evidence |
|---|---|
| 1–2 | High-road share and moving vehicle share, measured by distance |
| 3 | Exploration on foot, reaching 1 at 32 world units |
| 4–5 | Voluntary interest in the yard and on the deck, using [qualified visits](director.md#incursion-api) |
| 6 | Revisits after leaving the area |

`compose` takes 1–4 rows of six numbers in [0, 1], one row per destination.
Use `[0.5,0.5,0,0,0,0]` for no evidence. Live play derives `signals`
from samples and resets them on publication. Only committed destination
designs enter `history`.

Studio fits the local network once from synthetic examples of design
preferences. It combines evidence with seeded variation and recent
designs to propose terrain, architecture, a control and an objective
sequence. It favours proposals distinct from committed places.
The [offline scorer](incursion-scorer.md) is a separate model.

## Check the result

| Evidence | What it establishes |
|---|---|
| Offline `journey` row | `index`, `signals`, `plan`, `report`, `policy`, `attempt`, `rejections` and `seam_checked`. The solver checks each join starting at the canyon. If all four attempts fail, the call reports the causes. |
| Live `proposal` trace row | Links the policy output to the observation and queued decision or refusal. A revision can replace the unseen proposal. |
| Live `reveal` trace row | Names the actual published plan and source. If no proposal is ready or the upload is definitively refused, a checked reserve can open the exit. Look for `committed_by: "fallback"` in status. |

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
