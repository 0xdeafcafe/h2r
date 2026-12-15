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
