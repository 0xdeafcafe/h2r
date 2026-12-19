# Incursion encounters and activities

Status: Native Director play offers optional challenges. The last table lists design proposals.
Code: [Live play](../../../crates/apps/incursion-live/src/director/live/play.rs), [host](../../../crates/extensions/game/src/agent_methods/incursion.rs), [rules](../../../content/modes/rules/incursion.rules).
Tests: [Host objectives](../../../crates/extensions/game/src/agent_methods/incursion/objective.rs), [rules runtime](../../../crates/extensions/game-rules/src/rules/runtime/tests.rs).
Switch: none.

## One road, several ways to play

Select Incursion under Change Rules. The game type owns the generated
world. Setup shows no map name, preview or map picker.

Drive past a fight, take a side path, or head back to a familiar landmark.
The main road stays open. Only the current visit can pay out.
A later visit can use the same ground with another task.

### Activity matrix

The control gallery belongs to the gorge and the relic temple to the
island. Either can appear on either bank. The base column is Merit.
The player must be alive for an award.

| Activity | Where to look | What counts | What can go wrong | Base |
|---|---|---|---|---:|
| Officer | Marked Elite on the upper landing | That specific Elite falls | Killing the other Elites leaves the target alive | 200 |
| Protect the Marine | Wide coastal return, near the escort | Repel the advancing strike team and keep the Marine alive | A lost Marine or a clear from outside the fight leaves the road open without Merit | 200 |
| Activate controls | Gorge gallery | Defeat the officer, clear the console and hold Action on foot for one second | Releasing Action, moving away or renewed contest interrupts the hold | 200 |
| Extract relic | Island temple, below the landing | Take the relic and carry it back to the yard | The first pickup calls pursuit. Recover a dropped flag or retake virtual intel after death | 300 |
| Clear the stores | Lower room | All guards posted to the room fall, even if they move | Walking into an empty room while the guards are outside earns nothing | 200 |
| Hill | Hill boundary on the upper deck | Defeat two nearby defenders while inside, or wipe the garrison anywhere | Leaving pauses progress. Idle time adds nothing | 200 |
| Territory | Numbered point on the upper deck | Same combat condition as the hill | Leaving or dying forfeits partial control | 250 |
| Recover | Flag in stores and return marker in the yard | Physically carry the registered flag home, even under pressure | Drop or death ends the carry. Recover it where it lands | 300 |
| Sweep | Upper deck and ramp crest | Eliminate the garrison and secure the landing | The stores and ramp guards count too | 200 |
| Extract | Yard or upper deck | Eliminate the garrison and take either extraction point | Getting there first earns nothing | 250 |
| Intel recovery | Stores and yard | Take intel when nearby guards are gone, then clear the garrison and deliver | Used if flag setup fails cleanly. Death loses the intel | 300 |
| Explore | Road, side room, old ground | Find an open cache, skip a fight or circle back | No Merit for travel or time spent | 0 |

The Director offers each site's task on a first visit or after sustained
exploration or backtracking. A familiar approach can draw another task.
Relief favours the officer at selection time. Damage on approach can
reduce an unplaced force while keeping the revealed objective intact.

When the squad activates, the player sees which action earns Merit and
that the route stays open. Recovery names the flag or intel according to
the pickup that actually spawned. A pickup or award on that first tick
takes priority over the invitation.

The menu can pin Sweep, Recover or Extract.
If the flag cannot be installed cleanly, use Action on foot by the
unguarded relic. The same player must reach the yard.

On a hill or territory a living player must occupy the marked volume.
A defender within 24 world units of the centre on this sample or the preceding
occupied sample establishes contact. Each casualty counts towards control
only if that defender was last seen alive within that radius.

The Marine can help defeat those guards.
For example, defeating one guard in the hill and backing away leaves one
of two marks. Doing the same at a territory leaves zero. Defeating every
defender completes either challenge without a trip back to an empty marker.

The rules script reads the verified roster because ordinary multiplayer
player counts omit AI. It keeps the result for this visit until the host
can award it once. A missing roster, a missing rules result or an empty
spawn request supplies no success.

Timed capture in unpopulated traversal and the bot pilot exercises controls only.

### Squads and rewards

One Marine starts at the foot of the approach. The table counts physical
posts at deployment. The Director assigns teams across those posts.
The marked officer is the landing Elite with normal campaign stats.

Native defenders use team 2 against a team 0 player and team 0 otherwise.
The [friendly-fire test](../../../crates/engine/sim-ai/src/friendly.rs)
protects every player from shots by team 1 allies, even if a player belongs
to another team. The Marine stays on the player's team. The host checks
both sides against the game's allegiance rules before deployment.

Grunts carry plasma pistols and the Marine carries a battle rifle.
Elites keep the kit rifle. A sniper Jackal carries a beam rifle. Every
placement restores its class weapon, including when a reinforcement
reuses an earlier casualty's slot.

| Pacing and scale | Enemies | Elites | Grunts | Landing | Stores | Ramp |
|---|---:|---:|---:|---:|---:|---:|
| Relief, either | 6 | 2 | 4 | 3 | 2 | 1 |
| Hold or reward, compact | 10 | 3 | 7 | 4 | 3 | 3 |
| Pressure, compact | 11 | 3 | 8 | 4 | 3 | 4 |
| Hold or reward, wide | 12 | 3 | 9 | 4 | 3 | 5 |
| Pressure, wide | 13 | 3 | 10 | 4 | 3 | 6 |

Four [formations](../../extensions/agent/agent-api-sim.md) change the first
three ramp posts. Early deck, early yard, late deck and late yard put
different depth between the player and the sentries. Two alternating
banks each provide 14 actor slots including the Marine.

The host groups native actor slots by duty in
[`native/orders.rs`](../../../crates/extensions/game/src/agent_methods/incursion/native/orders.rs).
Each team receives one decision. Individual actors retain their identities,
perception and pathfinding.

| Duty | Orders and trigger |
|---|---|
| Guard | Defend the officer's landing or the separate stores floor |
| Patrol | Two landing guards travel to the approach. Reverse after every surviving walker stays in the destination area for two continuous seconds |
| Transit | At nine or more enemies, three ramp posts head uphill or drive the main road. The column has its own destination |
| Strike | At twelve or more enemies, dispatch two or three sentries once a healthy player closes within 32 units of the approach or deck |
| Retaliation | If the player is nearby, losing the officer redirects up to two surviving patrol members or available guards after two seconds, or six during relief or injury |
| Intercept | A relic pickup redirects the surviving connected garrison to the approach. Transit keeps its own destination |
| Reinforce | A Phantom brings a full bay of six (four in relief) when the Director selects one and contact warrants it |

Strike and retaliation teams choose the approach or landing from their
position relative to the player. Only members within 16 world units share
the team's single radio sighting. The others keep moving under their
area orders and rely on their own senses. At more than 20 units the lead
also resumes travel, even if the player retreats along the same ramp.

Three seconds out of contact end the search. Troops above the disconnected
stores cannot follow the player onto that floor.

The three transit members can fight on contact. The game and Director
exclude the same posts from objective progress, Phantom triggers and
nearby loss bursts. Clearing the garrison with the Marine alive earns
a clean win even if the convoy drives away.

On a first visit with ten or more enemies the Director can give them
a westbound Ghost route. The host checks the launch floor, vehicle and
driver. An unavailable seat leaves its assigned actor on foot.

When the lead driver yields to the player, both escorts brake on the same
steering update. Escorts leave more room behind the loaded carrier and
brake for vehicles that remain on the road after the convoy releases control.
When the kit provides a compatible cargo Shadow, a Grunt leads in the Shadow
with a Ghost in its cargo seat. The Elite and second Grunt escort it
on Ghosts.

The route stays inside one valley. At the destination the escorts
stop two and four waypoints behind the lead vehicle. The cargo stays
aboard the Shadow.

### Occupied approaches

The [placement search](../../../crates/apps/incursion-live/src/director/live/play/scenery.rs)
reserves two dry positions for crates and checks a lookout's footing,
clearance and sightline back to the drive. The [native garrison](../../../crates/extensions/game/src/agent_methods/incursion/native/bastion.rs)
checks the floor and nearby occupants before placing each group.

| First visit | Available defenses |
|---|---|
| Relief | Six defenders, no additional outpost equipment or convoy |
| Ten or eleven enemies | The upper corner guard can use a plasma turret overlooking the ramp |
| Twelve or thirteen enemies | A sniper Jackal with a beam rifle replaces that guard when available. A clear lookout can host a deployed watchtower |

The tower is an observation structure. The sniper holds the connected
landing. The Director never counts an optional vehicle or tower as a kill.
On either coast the [outpost search](../../../crates/apps/incursion-live/src/director/live/play/scenery.rs)
keeps the beach launch clear and leaves four world units between each
candidate and the routes to the pier, stores and return road.

The [coastal gateway](../../../crates/apps/studio-director/src/director/live/place/kit/forerunner/environment/architecture.rs)
recesses both sides of the arch to clear the turret and leave the centre
of the landing open. The gunner faces down the approach ramp.

On selected returns to a wide seafront or island, the Director can offer
[Marine defense](../../../crates/extensions/game/src/agent_methods/incursion/activity/protect.rs).
The player must join the Marine within 16 world units. The attack counts
when a member of the original strike team advances at least one world unit
towards the Marine’s starting position and comes within 16 units of the Marine.

The player must stay nearby for the final loss and the rules confirmation.
The convoy, patrol and reinforcements never substitute for the two or three
attackers. Relief before deployment changes the offer to an officer hunt.

The [crossing](../../../crates/extensions/game/src/agent_methods/incursion/native/pickups/crossing.rs)
gives an outbound driver a second marker at the island landing.
On the way back, “Shoal crossing” points between the rocks as soon as
the vehicle heads home, including in reverse. Within three world units of
the crossing or once at sea, “Mainland beach” takes over.

As the driver heads home, the mainland objective replaces any directions
to an uncollected lookout rifle. A skid on the landing can keep that route for up to 24 ticks. The crossing marker yields to deliveries,
active captures and existing second targets.

The offshore lookout offers a detour for a rifle in the rear bay.
The host checks the route and tries a sniper rifle, carbine, then battle
rifle, using a loaded weapon distinct from the approach and side room.
It prefers a rifle absent from the player's inventory, including slung weapons.

If only a duplicate is available, it serves as spare ammunition. A player
already carrying that rifle gets directions back to the landing on reaching
the shelf, even with full magazines.
Reaching the lookout awards no score and leaves the mainland objective active.

On a supported island saddle, one Grunt watches the approach. From eight
mainland defenders, a second Grunt joins the watch. At eleven or more an
Elite takes the first post. Their four firing positions flank the driving
line.

On a peninsula one more Grunt holds the island end of the causeway from
the west alternate post on the saddle, whatever the garrison.

On a 3- or 4-patch island the Director can open a second area: a
[camp](../../../crates/extensions/game/src/agent_methods/incursion/native/runtime.rs)
on the east plain, reached on foot by a graded trail round the bay. It
sends `island_camp` when Studio checked the camp, the mainland holds six
or more defenders and it is not granting relief; relief drops it.

Two guards hold the camp's four firing positions behind cover beds, an
Elite leading from ten mainland defenders. They watch the trail, use
local perception and retire with the encounter. Bypassing them costs no Merit and leaves both reinforcement seats free.

After a continuous crossing onto the saddle, the first death on the island
can return the player behind a rock on the beach. The
[recovery check](../../../crates/apps/incursion-live/src/director/expedition/driver/beach.rs)
requires a parked, upright Warthog on dry ground with the driver seat open.
The original Marine may be in the passenger seat or on the gun if the
opening receipt matches the vehicle, actor, unit and local team.

The check measures clearance from the chassis and traces sight lines
from the saddle and other nearby live bipeds. The player faces the
gravel trail leading past the rock toward the ramp.

An exposed or occupied landing sends the player back to the road. Returning
to the beach adds no vehicle, ammunition or Merit. Losing the position fix,
leaving the island or dying again uses ordinary road recovery.

On landing, the lookout marker follows the turns of the switchback up to
the rifle. Inside 0.4 world units the pickup prompt has the view to itself.

Carrying that rifle back down reverses the directions to the landing.
Reaching the saddle, leaving the route with the rifle or remounting restores
the return guidance. Delivery guidance takes priority throughout.

Success grants an overshield and the base plus 25 per assigned defender.
Each consecutive win with the Marine alive adds another 50 to the rescue
bonus. A skipped challenge breaks the chain. For example, taking a hill
with ten enemies including three in transit and the Marine alive on the
first win pays 425.

### Ground and navigation

| Ground | Player routes | How the same encounter plays differently |
|---|---|---|
| Gorge | Descend to the river vault or use the upper path | Raid the stores low or approach the officer from above |
| Island | Turn off the road onto the pier, climb the tower or take the return | Take the flag out across the exposed causeway |
| Ridge | Enter the cave, reach the basement or cross the bridge | Clear the lower detail while bypassing upper guards |

The [packed navigation](../../engine/sim-ai/actors-on-live-ground.md) contains
four physical sites with ten signed approach offsets each. Each flight has
five walkable polygons.

The approach crosses a seam, then connects to the
ramp and deck. The stores occupy an isolated surface.

The host binds the chosen flight to the published ground and checks every
post before spawning. The AI can hold and hunt locally. Player shortcuts,
road travel between sites and the full return walk have no squad path.
The Director can reuse a site after the prior crew retires.

### Example choices in one run

| What the player does | What changes | What stays available |
|---|---|---|
| Drives past a hill in the gorge | The squad retires at handoff without paying Merit | The road stays open and the gorge stays in memory |
| Takes the island flag early | The return marker replaces the pickup target. Surviving guards remain active | Escape to the yard or drop the flag and come back during this fight |
| Takes sustained damage on the ridge approach | A staged garrison can shrink to six | If the group has spawned, its positions and identities are preserved |
| Returns to the gorge after exploring the whole map | A fresh visit can mark the officer or change the task | The same road, vault and shortcut remain in place |

### Responses during play

| Evidence | Immediate response | Effect on later play |
|---|---|---|
| Three nearby defender losses within 360 ticks, healthy player and living Marine | Offer a stocked side room if available | Another burst after the cooldown can raise pressure |
| Death or shields at or below 20% for 60 consecutive ticks | Offer supplies when alive and ease a pending squad | Delay reinforcements and send Grunts |
| Vehicle travel or exploration over several observations | Keep the road open while the player moves | Bias future route choice and pacing |
| Missing samples or a long gap | Discard partial evidence | Resume from fresh observations |

The [Director](incursion-neural.md) preserves the initial roster once placed.
Opening a cache needs a confirmed pickup behind its shutter.
Each visit can request one aircraft. Reserve troops occupy separate
slots and earn no additional Merit.

| Response | Trigger | Arrival |
|---|---|---|
| Phantom | A defender falls during contact or the relic is taken | The Phantom holds a verified hover over the exposed ramp until its bay is empty: up to six troops, ten ticks apart, at clear posts from any checked formation or on the ramp line between them (`pathfind::incursion::ramp_point`). The hover ends early when the fight does or after twenty seconds with seats left |
| Capital ship | First eligible fortress exit into an open island on a selected run | Slipspace opens and the ship's gravity beam covers the two staggered drops |
| Banshee | A pressure encounter with a narrow approach selected by the Director | One pass across the approach, dipping over the arrival lane where the terrain permits |
| Pelican | Clean win or a healthy burst of nearby losses during the previous encounter | On contact at the next site, a capsule drops beyond the entrance roof on the inside shoulder of the ramp. It yields one weapon after it settles |

The host prefers loaded weapons the player lacks, then ones absent from nearby racks. It favours a shotgun in the gorge and a sniper rifle elsewhere. A battle rifle and carbine are also candidates.

On foot within 24 world units of the landing site, a spare marker tracks the inbound Pelican, follows the falling capsule and then names the weapon. It yields to objective and crossing guidance and clears at pickup range.

The Phantom waits one second for a strong player, three for a mixed
fight or seven during relief. The bay opens with the same pair, two
Elites, a Grunt and an Elite, or two Grunts, and fills behind it
(`ford::waves::Wave::next`):

| Player | Bay |
|---|---|
| Strong | Elite, Elite, Grunt, Grunt, Elite, Grunt |
| Mixed | Grunt, Elite, Grunt, Grunt, Elite, Grunt |
| Relief | four Grunts |

Injury can ease the remaining seats. The aircraft use reserve slots 0
to 5; the island guards follow from slot 6 (`native/runtime.rs`).

When the last nearby guard falls, the fight stays active for up to eight
seconds while the player remains within 15 world units of that position.
This covers the longest Phantom delay. Leaving the area ends that window.
Convoy casualties and bodies found on arrival cannot start it.

Each passenger starts beneath the hull over a clear column. A Phantom
uses the corresponding seat exit with an airborne fallback. A carrier
uses only the airborne clip for the passenger's weapon. The ship stays
unoccupied.

Each placement clears saved step motion and the rigid body velocity so an earlier
fall cannot build up across ticks. Native gravity and combat AI take over
1.75 units above the ramp. Displacement, boarding or death ends lift control.

One quarter of run seeds allow the carrier opportunity. It replaces a
pressure Phantom and cannot replace a reward, fighter or relief pass.
The host requires both the ship exterior and slipspace effect. A missing
pair leaves the normal pressure pass available.

The hull drives its lift materials through `grav_lift_control`. A missing
control leaves passenger guidance active.

The carrier uses the same reserve as a Phantom. The objective remains
on the ground. The crew cannot board the ship. The ship withdraws after
the drops or after the landing window expires.

## Proposed combinations

These rows describe design options. They are outside the playable pool.

| Idea | Trigger and player choice | Squad or route response | Proof required for a reward |
|---|---|---|---|
| Veteran hunt | Pick a fight with a distinct higher-tier leader | Escort guards protect that actor | Verified loss of the named veteran, with a separate character definition |
| Call an airstrike | Capture a support console and spend a charge | A game support event affects a marked hostile group | Confirm the event and its outcome. A flyover alone earns nothing |
| Territory chain | Take either of two numbered positions | Survivors contest the other point via a connected route | Win both contested fights in either order. The through road stays open |
| Rescue and escort | Free an ally in the stores | The ally follows a validated route back to safety | The rescued actor reaches safety alive. Requires a connection out of the lower room |
