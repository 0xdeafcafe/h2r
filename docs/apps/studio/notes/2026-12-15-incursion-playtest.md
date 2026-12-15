# Incursion playtest · 15 December 2026

The priority is the amount of play in each space. A long drive and a vast
ramp lead to a handful of actors. The next room feels like a reflection of
the last one. Taking the same route through a different backdrop still
feels like the same mission.

## Reproduce the baseline

At `1b3ecb7cf8`, select Incursion alone in Split Screen, or launch
`h2 play --level incursion`. Approach the first facility on foot and
compare with a second run in a vehicle. Record the seed, travel time,
first contact, AI focus, objective, music changes and route to the exit.

A direct Metal run of the earlier `dbd1bcb381` build with seed 2348988221
reached x=251 through the agent API. At ticks 303 and 380, all five enemies
focused on the Marine. The nearest enemy marker still read 198 metres
on approach. A count of living actors alone misses this problem.

## What to look for in the next build

| Area | Playtest criterion |
|---|---|
| Population | Large sites have active groups on approach, inside and at the objective. Campaign Marines help against mixed campaign opponents. Check who notices and pursues the player. |
| Traffic | Look for several usable vehicles and passing transports, including Pelicans and Phantoms where available. Traffic should serve the occupation of the site. |
| Infiltration | Enter a defended base, steal something identifiable and get it out. Clear the defenders to finish. A chain of individual kill markers gives too little reason to enter. |
| Close combat | Move from open terrain through a short approach to covered corridors and smaller rooms. Check cover, sightlines, ground pickups and return routes. |
| Variety | Compare two successive sites for differences in floor plan, route, scale, pacing and enemy placement. Record mirrored repeats and oversized empty ramps. |
| Director | Compare a direct rush with quiet exploration on the same seed. Look for an observable response during the current encounter, such as a secret room opening nearby. Preserve occupied floors and a way back. |
| HUD | Keep the objective and wayfinding legible in the game's HUD style. Large opaque boxes obscure the scene. |
| Sound | Remove the jarring multiplayer announcements. Listen for quiet music during infiltration, a build during sustained fighting and a gradual release through lulls. Short abrupt cues break continuity. |
| Adviser | The requested contextual voice adviser is still missing. Check event timing, relevance, repetition and interruptions separately from music. |
| Rendering | Compare the sun behind solid geometry and in the clear. Check flare, terrain lighting, shadow stability, flashlight and repeated textures. |
| Continuity | Start from the menu, play through a handover and exit without an application restart or stale map caption. Verify clean retirement if the ally has boarded a vehicle. |

These are acceptance criteria. Record which features actually ran, which
were inspected only in code and which are still missing. Use one combined
revision for the next owner playtest.

## Director review

Fable proposed recovery after pressure, Luna connected the cache to
exploration, and Sol proposed comparing routes on the same seed. The test
is whether the player can name a useful change that their choices earned.

| Run | Evidence to collect |
|---|---|
| Quiet approach | Follow the side passage on foot. Confirm a stocked room opens once and the path back stays usable. |
| Vehicle rush | Check the approach sentries, traffic direction and timing. A second rush must permit a lull. |
| Assisted clear | Keep the Marine alive and complete the objective. Check for support and supplies at the next site. |
| Retry | Die under pressure. Verify reduced pressure, no duplicate rewards and no carried intel on the replacement unit. |

Record the difference between aircraft crossing the site and actually
delivering combatants. The requested sandbox includes Pelican insertions,
Phantom reinforcements, ODST pods, usable vehicles and ground equipment.
A flyby alone does not demonstrate a deployment.

For adviser evaluation, check that each spoken line matches a verified
event and that the player has time to act on it. Track training completion
and listening approval separately from subtitles and event detection.

## Metal probes

Use the private game agent after the opening publishes. Set player zero
at (205, 0, 4.5), then (281, 0, 4.5) using `sim.state.set`. Read the
first crew member's Y from `incursion.status.native.placement`. Sample
`world.ai` on the approach and compare each focus handle to the player
and Marine units.

The first probe of the changes in `05427805fa` used seed 459014796.
It placed ten defenders and three pickups. Opening the shutter through a
standalone instance edit invalidated the active binding. The deletion
check also mistook a scheduled deletion for a live pickup.

The corrected probe with the changes in `228d84f6d5` used seed 1759429903.
Use exact positions (291.3, 34, 4.35), (364, 14, 4.35) and
(335.4, 34, 4.35) for the ramp, shutter and stores of this north landing.
These are teleports, so they do not prove continuous traversal.

| Tick | Observation |
|---|---|
| 363 | Twelve defenders focused on the Marine at the ramp. |
| 372 | The Director recorded a single shutter opening. The region receipt advanced to commit 6. |
| 398 | The encounter remained active under commit 5, generation 2. |
| 434 | Four surviving enemies focused on the player in stores and six on the Marine. |

Both runs selected Sweep. Neither verifies Recover, transport deployment
or handover. The second game exited normally on `host.quit`. That exit
closed the agent before final retirement could be verified.
