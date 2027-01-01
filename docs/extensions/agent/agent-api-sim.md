# Agent API: bots, routes and simulated players

Status: Built. Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.

## Bot combat

`h2 agent bots.stats` reads the host's brain-driven phantoms at a tick
boundary. It takes no parameters. The result contains `at` and a `bots`
array. Each row has the seat's `handle`, `name`, `player` (null until
bound to a game player), `skill`, `profile`, `combat` and `accuracy`.

`maintenance` measures the host's phantom roster work on render frames with
configured seats or pending removals. `frames` counts calls, `total_ns` sums
their wall time, and `max_ns` is the longest call. `unchanged_lobby_frames`
counts frames where the seated custom lobby's peer and player records matched
the previous sample. Subtract two readings in the same session to get a
window's mean cost (`Δtotal_ns / Δframes`) and cache hit fraction.

The write counters show how often the roster work changes the session's
membership, which makes the game rebuild what depends on it.
`write_frames` counts frames that wrote the membership and moved its
counters: a join, a removal, or a repair. One frame's repairs share one
bump. `props_writes` counts phantom peer properties rewritten to follow
this console's. `identity_writes` counts phantom names or looks written
back into the session's player records. `handicap_writes` counts phantom
handicaps put back to none there ([bots.md](../../live/bots/bots.md), "A phantom's
player configuration"). `team_moves` counts team
rebalance moves. `props_diff_chunks` is a mask of the 8-byte chunks of
the `0xc8`-byte peer properties that differed on any rewrite: bit `i`
covers properties bytes `8i` to `8i + 7`, so bit 12 is the map status at
`+0x60`. In a settled lobby `Δwrite_frames` stays near zero. If it grows
with `Δframes`, the game is undoing a phantom write every frame. The log
then says `bots: phantoms: the session's membership was rewritten on 30
frames in a row (...)` once per run of such frames
(`crates/live/bots/src/phantom.rs`, `churn_line`).

`facing_releases` is counted on the action gather, not on render frames.
It counts built actions after which the host cleared a phantom biped's
facing-set flag, as retail's control update does for a local player
([bots.md](../../live/bots/bots.md), "The facing release"). It rises by about
one per melee lunge. A bot whose aim stops following its right stick
while this stays flat points at a facing write the release does not
cover.

`profile` contains the card's `summary`, its `archetype`, `favorite_weapon`, the name's
`try_hard` score and the `weights` active for that difficulty and style.
The full vector contains `radar_use`, `noob_combo`, `dual_wield`,
`aggression`, `grenades`, `melee`, `weapon_preference`, `range_preference`,
`strafe`, `jump`, `reaction_jitter` and `retreat`. Each value ranges
from zero to one. Higher reaction jitter favours the later part of the
difficulty’s reaction window.

| Field in `combat` | Meaning |
|---|---|
| `tick`, `observation_tick` | Most recent think tick and the world sample the decision used. The sample can be older because perception takes time. |
| `goal`, `target`, `range` | Current activity, visible fight target's player index and distance in world units. The target and range are null outside a visible fight. |
| `weapon`, `weapon_role` | Held weapon's map definition datum and handling class, null before an inventory read. |
| `last_decisions` | Up to eight goal changes and combat input decisions, oldest first, each with `tick` and `action`. |
| `melee_presses`, `switch_presses`, `grenade_requests` | Attack or switch inputs chosen by the brain, counted once per press. |
| `weapon_switches`, `grenades_used` | Observed exchanges of the two carried weapon definitions and decreases in grenade inventory within a life. |
| `last_reaction_ticks`, `total_reaction_ticks`, `reactions` | Ticks from the selected target's first fight observation to the first attack decision on that target. The mean is the total divided by the sample count. |
| `think_ms`, `total_think_ms`, `think_ticks` | Wall time for the latest brain decision and controller update, accumulated time and sample count. Guest reads, worker queueing and retail input processing fall outside this interval. |
| `goal_decisions`, `standing_decisions` | Decisions per goal for the match, and those whose left stick (under 0.2) stood the bot still. `standing_decisions.recover / goal_decisions.recover` is the share of shield recovery spent standing. |
| `look_asked`, `look_stalled` | Decisions after one whose right stick asked for a turn (over 0.3), and those whose observed aim had not moved since. A healthy bot stalls only for its input latency. A stall share near one means the look is not reaching the unit ([bots.md](../../live/bots/bots.md), "The facing release"). |
| `sight`, `sight_fault` | What the brain's latest read of the guest found of the bot itself: `alive`, `no_living_unit` (dead or waiting to spawn), `no_player` (no listed player has its machine id, or no game the brain reads: a multiplayer one, or a co-op campaign) or `read_fault`, with the guest address that failed. Anything but `alive` leaves the brain nothing to steer from (`crates/live/bots/src/stats.rs`, `Sight`). |

`gather` says what the host's action gather gave the bot's unit
(`crates/live/bots/src/phantom/action.rs`, `GatherView`). A bot that
stands still is read here first.

| Field in `gather` | Meaning |
|---|---|
| `tick` | Game tick of the latest supply for the bot's slot. If it stays put across two reads while the game runs, the supply no longer reaches the bot's slot: the gather hook (`SIMULATION_SLOT_ACTION`) in a multiplayer game, the push after the player-control preparation (`PLAYER_CONTROL_PREPARE`) in a co-op campaign ([live-coop-clankers.md](../../live/coop/live-coop-clankers.md)). |
| `outcome` | `built` (an action from the pad, accepted by retail's check `0x14d0a0`), `replayed` (the last action repeated over one missed build), `round_closed` (the round takes no input), `no_player` (the slot's player is not listed or not the bot's machine), `no_unit` (no unit, or its object is gone), `no_action` (the build gave nothing: the `phantoms` log says why) or `rejected` (the built action failed `0x14d0a0`). |
| `neutral` | Why a built action came from a neutral pad: `retiring` (a think from the last game is retiring), `match_fade` (the match's opening fade) or `spawn_fade` (the bot's own spawn fade). Null for the brain's pad. |
| `built_tick` | The latest tick whose built action the slot took. |
| `counts` | Gathers by `outcome` since the bot was seated. |

`accuracy` groups the game's registered shots and credited enemy hits by
weapon and decision range at fire time. Close is under 3 world units,
mid is 3 to under 12 and long is 12 or more. An unknown range means
the shot had no sampled visible target distance. Each row includes
`damage_code`, `weapon`, `range`, `shots`, `hits` and their ratio
`accuracy`. One shot can earn one hit credit. An empty list means the
host has no registered shots to report for that seat.

## Bot timing

`h2 agent bots.timing` says what the bots cost per tick, stage by stage,
since the last reset (`crates/live/bots/src/timing.rs`). Recording is on
from start-up. Parameters, all optional: `reset` (clear the recorder
after this read, so the next read covers from now) and `enable` (switch
recording off or on). A reset clears only the recorder, never the game.

```sh
h2 agent bots.timing '{"reset": true}'   # start a window
# ... play ...
h2 agent bots.timing                      # read it
```

The result holds `seconds` (since the window's first call), `bots` and
`joined` (seats on the books, and joined), `mode` (the thinker's
`H2_BOT_THREADS`/`H2_BOT_PIPELINE` mode,
[bots-phantom-runtime.md](../../live/bots/phantoms/bots-phantom-runtime.md#55-brains-off-the-game-thread)),
`game_thread_ms_total` (the process's `GameThreadTimer` total) and
`stages`. Each stage has:

| Field | Meaning |
|---|---|
| `per_call` | `n`, `mean_us`, `p50_us`, `p95_us`, `p99_us`, `max_us`, `total_ms` of one call. A call is one bot's stage for `read*`, `think*` and `conclude`, one query for `nav.query`, one slot for `gather` and `build`, one sampling gather for `game_thread`, one render frame for `maintenance`. |
| `per_tick` | The same numbers for one tick's calls summed: the cost of all bots for that stage in a tick. The tick still open is left out. |
| `calls_per_tick`, `max_calls_in_tick` | Mean and most calls in one tick. |
| `allocations_per_call` | Mean heap allocations per call, counted by `h2`'s allocator per thread (`timeline::allocs`); null where nothing counts them, and for `gather` and `build`, which can suspend. |

Stages are inclusive: a stage's time includes the stages under it.

| Stage | Thread | What |
|---|---|---|
| `game_thread` | game | All phantom sampling on the game thread: reads, thinks run there, conclusions, waits for workers. `per_tick` is the bots' game-thread cost. |
| `gather` | game | One slot's gather hook whole (`Phantoms::slot_action`): seat checks, the sample, the build, retail's check. |
| `build` | game | The retail action build in its private executor. |
| `read` | game | One bot's read phase (`PadSource::observe`). Under it: `read.guest` (players, self, objective), `read.ground` (the object-table walk, once per tick), `read.actors` (Firefight or campaign actors), `read.vehicles` (vehicles and shots heard), `read.sight` (the sight filter's rays), `read.radio`. |
| `think` | game or worker | One bot's think. Under it: `think.mind` (the mind's step), with `think.decide`, `think.arms`, `think.vehicle` (riding, then the mount plan: two calls), `think.activity`, `think.act` (look, walk, trigger, grenades); and `think.controller` (the human-input controller). |
| `nav.query` | any | One A\* corridor search for a bot. |
| `conclude` | game | One bot's radio calls published. |
| `maintenance` | game | The render frame's roster upkeep (`Phantoms::tick`). |

In the serial mode `think` runs inside `game_thread`; batched, on the
workers, and `game_thread` holds the wait for them. A span costs two
clock reads and one short lock; `bots::timing::tests::a_span_costs_little`
prints the figure.

## Seating bots

`bots.add` and `bots.remove` seat Clankers in the game this console hosts
and take them off (`crates/extensions/game-core/src/editor_bots.rs`, wire types
in `agent_proto::bot_seats`). Every bot is a phantom peer
([bots.md](../../live/bots/bots.md#1-decision)): it is on the books at once and
joins on the game thread, so `bots.stats` shows its `player` a few frames
later.

| Method | Access | Params | Result |
|---|---|---|---|
| `bots.add` | act | `{count, difficulty?, team?, tuning?, name?}`: `count` 1 to 15; `difficulty` `easy`, `normal` (default), `heroic`, `legendary` or `mixed` (Normal, Heroic and Easy in turn); `team` 0 to 7, none to let the host balance; `tuning` and `name` as below | `{changed, seated}`: the bots seated now and all `bots.add` has seated, each `{handle, name, skill, team?}` |
| `bots.remove` | act | one of `{all: true}`, `{count}` (the last seated) or `{bots: [name or handle]}` | the same, `changed` the bots taken off |

- **Where.** A multiplayer game or a pregame lobby this console hosts on a
  distributed session: System Link, Xbox Live, `h2 sim`'s host or
  Studio's own game with bots ([game-view.md](../../apps/studio/game-view.md#bots)),
  or the lobby or game of a co-op campaign this console hosts
  ([live-coop-clankers.md](../../live/coop/live-coop-clankers.md); the
  Clanker Options of Game Setup take none there, so this is the way in).
  Anywhere else `bots.add` is `UNAVAILABLE` and says why: the main menu, a
  level boot's local game, Split Screen, a campaign played alone, a game
  another console hosts.
- **Split screen.** A phantom has no view on this screen: the split views
  are the local seats'. To have Clankers play a split-screen game, hand
  each seat to one with [`player.bot`](#playerbot-a-clanker-plays-the-players-seat)
  `{on: true, player: N}`.
- **Names.** The host's roster draw (`live_proto::bots::names`), skipping
  names a phantom has; the brain's personality is the stable hash of the
  name. Xuids are host-made (`local_xuid`, from `0x100`), apart from the
  Clankers page's.
- **A clanker of your own.** `tuning` is a bot tuning
  ([sim.md](../../live/sim-bench/sim.md#bot-parameters-from-a-file)) over
  the skill's numbers; its `skill` is theirs when `difficulty` is left
  out. `name`, 1 to 12 letters, digits and spaces, is the first one's
  gamertag, and the others have it with a number after it. Studio's
  [Training screen](../../apps/studio/design/training.md) seats what it
  trained this way.
- **Room.** 15 phantoms in all, the Clankers page's included; a count past
  the room left is refused whole.
- **Own only.** `bots.remove` takes off bots `bots.add` seated, never the
  Clankers page's or a sim's.

```sh
h2 agent bots.add '{"count":3,"difficulty":"heroic"}'
h2 agent bots.remove '{"count":1}'
```

## Incursion encounters

The [Incursion launch](../../apps/studio/editor-scenario.md#new-maps)
requires a private team game. Use `edit.map` for the epoch and publish the
[region](agent-api-edit.md#incursion-regions) before starting an encounter.
The game checks the human roster and the walk from yard to deck against
live collision.

| Method | Access | Params |
|---|---|---|
| `incursion.status` | read | `{epoch, index}` |
| `incursion.arrival` | act | `{epoch, weapon, rear, dir}` or `{epoch, vehicle: true, rear: false, dir, passenger?}` |
| `incursion.arrival.status` | read | `{epoch}` |
| `incursion.run` | act | `{epoch, seed}` |
| `incursion.extraction` | act | `{epoch, at, dir}` |
| `incursion.extraction.status` | read | `{epoch}` |
| `incursion.summary` | act | `{epoch, seed?, merit, destinations: [{index, merit, objective}], objectives, deaths, seconds}` |
| `incursion.encounter` | act | `{epoch, index, action: "start", yard, deck, exit, arrivals?, to_deck?, guide_walk?, squad_size, target, objective, sequence?, activity?, traversal?, native?, flyover?, flyover_role?, flyover_variant?, reward_room?, intel?}` |
| `incursion.encounter` | act | `{epoch, index, action: "redirect", target}` |
| `incursion.encounter` | act | `{epoch, index, action: "stop", commit?}` or `{epoch, index, action: "status"}` |

In private Incursion with rules, `incursion.arrival` requests one starter
delivery in the first 600 map ticks. Use a loaded secondary tag path from
the [opening profiles](../../apps/studio/incursion-neural.md), `rear` for
the near shoulder and `dir` of 1 or −1 for the flight along Y. The game
selects and checks the ground, aircraft clearance and release position.

A repeated request returns the same delivery's current state. If the
window closed without a delivery, the host declines. Only an explicit
`accepted: false` on the act call allows a parked vehicle or loose pickup instead.

Read `incursion.arrival.status` for `flight`, `departed`, `pod`, `ride` and `error`.
The receipt persists through the map epoch, independently of encounters.

For a Warthog, pass `vehicle: true`, set `rear: false` and omit `weapon`.
The host reserves the forward bay and checks the aircraft’s large cargo seat.
The Pelican descends vertically for release. If it cannot approach within
eight world units of the pad, the host declines the flight before launch.

If the forward bay stays obstructed for 42 ticks, the Pelican can slide
to the clear near bay. The receipt's `ground` follows that change.

The host slows the released vehicle before touchdown and gives up control
when the vehicle is occupied or leaves its descent path.
`ride.vehicle` and `ride.carrier` identify the vehicle and its Pelican.
Check the position and parent in `sim.objects` before boarding.

With `passenger: true`, the game offers seat 1 to an allied Marine once the
car settles. The optional `ride.passenger` receipt records the boarding
result (`aboard`, `on_foot` or `skipped`). A placed passenger has `actor`,
`unit`, `squad` and `team`. The driver seat remains available.

The receipt describes initial boarding. The Marine can move to the gun
when the driver gets in. To follow the Marine in `sim.objects`, match the
unit handle and trace its parent through the turret to the Warthog.

If the Marine steps out beside the parked car, the first driver entry
within 30 seconds can offer the same Marine the empty passenger seat once.
The optional `pickup` field records `aboard`, `on_foot` or a refusal with
`reason`. The game never replaces a missing crew member.

In the solo campaign map `incursion_fold_cascade`, the game starts the
[ford encounter](../../../scripts/incursion/fold/README.md#play-the-south-ford)
on its own. Read `incursion.status` with the current `edit.map` epoch and
`index: 1`. The result includes `phase` (waiting, placing, active,
reinforcing, complete or failed), `members` with unit handles, troop,
wave number and defeat flags, `alive`,
`overshield_awarded` and `error`. The campaign encounter has no start,
redirect or stop command.

`pace` reports the tier, damage, strain, contact timers, relief and
whether the player has earned a pod. `wave` records the pending drop,
its scheduled launch tick and seats sent. Check `members` for actual
placements and `waves_delivered` against `waves_total`. Initial guards
and reinforcements use area 0. The order can include the forward area.

`air` reports the current flight and whether the transport is overhead.
`air_errors` records flight and supply failures. A grounded wave still
deploys at clear posts. `supply` tracks capsule, landing and weapon
handles. Check it after the fight, as `complete` describes combat alone.

`next_site` reports route scores, visit history and the proposed activity.
Its `live` flag is false because the activity has no active objective yet.
On the Airlift layout, `reveal` reports each site's state (waiting, wire,
painting, occupied, solid or skipped), paint ticks and any failure.
Only solid pieces participate in collision.

On a procedural route, `index` increases with each encounter, including return visits. Finish the current objective or stop
its encounter before starting another. `target` and `objective` each
select `yard` or `deck`. Coordinates are world XYZ at the walking surface.
`to_deck` takes up to 24 ramp waypoints from yard to deck.

For the bot pilot, Studio ends `to_deck` with the deck control followed by
the dispatch window three units west and six toward the road at deck height.
The host checks both legs and holds the patrol at that window. Routes
ending at the control retain the centre post. Capture stays at the control.

**Merit** is banked once when the objective completes. Sweep pays 200,
Extract 250 and Recover 300. Add 25 per assigned defender and 50 times
the number of consecutive sites finished with the Marine alive. A lost
Marine or skipped site breaks the streak. A pickup alone pays nothing.

Native status exposes `merit.total`, `merit.last` and `merit.marine_streak`.
The host carries the total across native destinations in the same edit
epoch and queues the award for the Incursion scoreboard.

Native status also exposes the latest `adviser` cue or null. Deduplicate
by epoch, index and simulation tick. Each cue gives the objective zone,
sequence and event (`roster_ready`, `area_clear`, `intel_taken`, `intel_lost`,
`site_complete` or `expedition_complete`). Completion takes priority over
clearance on the same tick.

**Native activities** on a procedural route can set `activity` to `officer`,
`stores` or `hill` with `single`, or `territory` with `either`. Supply at
least six defenders. The [encounter matrix](../../apps/studio/incursion-encounters.md)
sets out each win condition and its base Merit.

On either coast, `protect` requires `single`, the deck objective and 12 or 13 defenders.
The escort is `challenge.target`. The `challenge.defense` record reports
`engaged`, `failed` and the nearest live `attacker` position.

Status echoes `activity` and reports `challenge` with `target`, `occupied`,
`contested`, `progress`, `goal`, `acknowledged` and `flag`. Progress counts
verified losses. The rules VM must acknowledge the result before payment.
Top-level `progress` expresses the fraction of the goal.

On a hill or territory, `challenge.contest.local_losses` counts defenders
last seen alive within 24 world units of the marker who have since fallen.
It accumulates across the visit. The rules count gains during occupation
and preserve the separate win condition for a complete garrison wipe.

On a generated relay the host registers the flag at `intel` in the stores.
`native.flag` records the object, team, tag, carrier slot, position, setup
fallback and retirement. A live flag reports `activity: "flag"`.
Carry it to the yard to deliver even while defenders remain.

If setup fails and cleanup succeeds, the relay uses intel.
A player within 1.2 horizontal units can take it once the control is clear.
The default sequences below require full clearance to finish.

| `sequence` | Native crew | Traversal or bot pilot |
|---|---|---|
| `single` (default) | Sweep the upper deck within 15 horizontal units and 1.5 vertically. Being there when the last defender falls counts. | Hold `objective`. |
| `relay` | Pick up intel at `intel` or, if omitted, `objective` and deliver it to the opposite control with the same living unit. | Hold `objective`, then the opposite control. |
| `either` | Reach either marked extraction point. | Hold either control. |

Intel pickup and delivery count when inside the eligible area. A lost or
replaced carrier resets `secured` and returns the intel to its origin.
For these defaults `progress` is zero until completion and one after it. Use `secured`
for the relay stage and `native.actors` for defender positions and deaths.

For `relay` and `either` the control volumes must be disjoint. Each control
has a horizontal radius of 3 units and a vertical tolerance of 1.5. A rider
uses the vehicle position.

Traversal and the bot pilot require 60 consecutive
living ticks per control. Leaving, switching controls or dying resets only
the unfinished hold in those modes.

The host grants one overshield on completion. Native environment
challenges report `reward: "overshield"` and leave the road open.
Fixed encounters report `reward: "exit"`. The HUD and objective checks continue between calls.

The solo HUD keeps the instruction at the top of the
screen and fills the line beneath it while the player holds a control.
Each active marker names the target and shows metres
from the living player. A target outside the view gets a directional
arrow at the edge. The native overlay projects the encounter points
through the game camera in `game-render/src/hud_overlay/incursion.rs`.

The score builds from quiet exploration as a defender approaches from 50
to 20 units. Contact within 20 units latches until outside 30. Damage to
the player or losing a defender can also start the combat mix.

The mix
holds for 12 seconds after contact and crossfades through lulls. Carrying
intel after clearance gives a quieter passage. Completion plays the ending once.

The game streams the `10retro` track from the local `05a_deltaapproach` map
through the music class fader and master volume. A missing track leaves
the encounter playable. Stopping the encounter or changing maps releases
its stream (`game-core/src/sound_feed/incursion.rs`).

**Traversal** (`traversal: true`) requires zero Clankers. Omit `arrivals`
or pass `[]`. The host keeps `squad_size` (1–4) and `target` as design
intent, deploys nobody and refuses redirects.

**Native crews** require `native_ready`. Check `native_refusal` if unavailable.
Use `traversal: true` to disable the bot pilot, `squad_size` from 1 to 13
for the defender count, no arrivals,
the solved `to_deck` points and `native: {commit, generation, start, deck, formation?, site?}`.

Use the current acknowledged region commit, including portal and side room edits. From the destination's
original `walk` receipt copy `generation`, `start` into `native.start` and
`defender` into `native.deck`. The top-level `deck` stays at the objective.

Optional `guide_walk` supplies player HUD waypoints for a native start.
Use `checks.intel_route` for Relay or `checks.dispatch_walk` for compact
Single. Omit the field for other routes.

The host checks the points against
the destination and aisle layout. For a procedural gorge, island, seafront or ridge the complete walk
must match [the selected route](../../../crates/formats/pathfind/src/incursion/environment.rs).
Only the final four stations define the AI approach. Fixed fixtures use six points.

For encounters 1–4 omit `native.site`. On later visits use the next
consecutive encounter index and supply the physical `native.site` (1–4).
The previous encounter must be explicitly stopped and retired in the
same epoch. Choose a different site.

Reuse its original walk generation
and positions. Status echoes the site. Cleanup uses the encounter index
and start commit, even if a newer edit has changed the live region.

The Marine holds the flat start. The `crew` point on the upper ramp
is a sightline witness. The host checks all distinct selectable positions
when binding the walk and checks the chosen ones again at placement.

The Marine's `team` matches the player. Native defenders, landing guards
and reinforcements use team 2 against a team 0 player and team 0 otherwise.
This keeps hostile actors outside the game's friendly-fire protection for
team 1. Flag designators remain separate from actor teams.

| Formation | Arrival | First three sentry depths below the crest in world units |
|---|---|---|
| 0 (default) | Early, deck or relay | 12, 21, 30 |
| 1 | Early, yard | 27, 33, 21 |
| 2 | Late, deck or relay | 9, 15, 21 |
| 3 | Late, yard | 18, 30, 9 |

Other values are refused. Formation changes preserve the squad bank,
class assignments and the separate orders for each floor.

Native `reward_room` requests an extra pickup behind the shutter.
`native.pickups` records `room`, `lookout`, position, item, tag, object and
error for each attempt. A measured `walk.lookout_cache` adds an optional
rifle at that post. Only an acknowledged room object can release the shutter.

`native.beach.members` lists the optional island guards separately from
`native.actors`. The guards do not change objective losses or wave counts.
`native.beach.error` reports a patrol failure without failing the mainland
encounter. Stop retires any guards already placed.
On a peninsula the beach also holds a `crossing_guard`.

`island_camp: true` garrisons a bound `walk.camp` with two `camp_guard`s;
it needs native crews on an island visit (deck offset 56).
`native.camp.members` and `native.camp.error` report them the same way.

Streaming ahead or removing one known shutter or portal web keeps an
active flight and pursuit orders alive when the host rechecks the same
walk and generation. A replacement walk or a map change invalidates them.
A new encounter still requires the latest region commit.

With native crews, `flyover` requests one unpiloted flight along Y.
Use `1` for positive Y, `-1` for negative Y or omit it for no pass (`0`).
The host checks local tags, vehicle bounds, terrain, live obstacles and
hulls. A missing asset or unsafe route skips the optional flight.

| `flyover_role` | Host response |
|---|---|
| `none` | No aircraft. |
| `pressure` | `flyover_variant` below 128 prefers a Banshee crossing. Higher values prefer a Phantom above the ramp. Either can substitute for the other if its tag is missing. |
| `support` | Studio requests a Pelican for an earned reward. It approaches when the player comes within 15 world units of a living defender. After the capsule settles beside the ramp, `pod.item` identifies the selected weapon and `pod.pickup` holds its object handle. |

The Phantom responds to a confirmed loss during contact or a relic pickup.
Shield, health and recent losses set a launch delay of 30, 90 or 210 ticks
and a manifest of up to two Elites or Grunts. Six or fewer initial defenders
keep the delayed Grunt pair.

`native.reinforcement.lifts[].departure` records animation availability,
refusal or start. A started clip reports the graph, index, length and
last observed frame. `replaced` records a change on the primary channel.

Only a verified hover over clear ramp posts
permits deployment. Drift pauses deployment while the flight continues.
Completion closes deployment. Relic pickup also directs
surviving upper landing and ramp sentries to intercept at the approach.

Track `native.flyover` for direction, phase, object handle, hover point,
`overhead` and error. A Banshee crosses in 300 ticks. A transport flies
two 165-tick legs with a 90-tick hover after confirmed arrival.

For a Banshee, `hover` gives the planned low point of the pass.
The [flight curve](../../../crates/extensions/game/src/agent_methods/incursion/native/flyover/fighter.rs)
follows the surveyed approach and levels out before the edge of the map.
The fighter never stops, so `overhead` stays false.

The transport descends from crossing height where the clearance around
the approach permits it. The ramp can receive troops at any checked
formation post within nine units of the drop axis.

`native.reinforcement.lifts` tracks each actor and unit from `start`
through its current `target` to `ground`. A sent seat counts deployment
at the hull. Phase is `descending`,
`released` or `interrupted`. Release hands off to native physics 1.75
units above the ramp.

An interrupted descent records `interruption.reason`. A `blocked` step
includes the blocking `object` handle. Both `blocked` and `displaced`
include the observed position. For `unavailable`, check `lift_error`.

`native.reinforcement` also reports `pace`, `wave`, `actors`, `alive`, `pod`,
`pursuit`, `ordered`, `interceptors`, `pursuit_error`, `pending` and `error`.
`interceptors` counts orders accepted during pursuit. A pursuit error
leaves the aircraft response independent.

Reserves use separate squad
slots and never alter the objective roster, loss counts or Merit.
Stop drains pending calls and retires the owned squads, loose supplies
and empty aircraft. Boarded or destroyed vehicles pass to the game.

The host checks the live binding, open kit, local player, empty phantom roster
and idle wave runtime. The host checks each post's floor and refuses
placement into a unit or crate.

The Marine uses slot `14 * ((site - 1) % 2)`, where `site` is the
physical destination (equal to `index` for the first four visits). Up to four guards defend
the landing, three occupy the stores and six face the approach.
Defenders four and ten (counting from one) take the third ramp post and
the fourth landing post respectively.

Both are Grunts. A six-defender
roster still covers the ramp.

The third ramp post faces the yard at placement. Other sentries look
toward the player's arrival position. Perception controls subsequent turns.

Incursion disables random major upgrades on
its 29 spawn slots so each actor keeps the requested campaign character.
The first 28 form two encounter banks. The last holds the opening passenger
independently of objective scoring and encounter retirement.

A placement mismatch reports the expected and observed character indices,
teams and positions along with the distance from the post.

Start acknowledges the complete verified roster. Stop requires its original
`commit` even after the next region publishes. It erases only owned squads
and waits for cleanup. If the reply is lost, check `native.retired` for the
same epoch, index and commit.

A failed cleanup blocks the next start. Retry
Stop with that same identity after correcting the failure. Each attempt
checks host authority, slot mapping and salted actor and unit identities.
An unresolved identity prevents erasure and leaves retirement unconfirmed.

`native.placement` preserves the first verified living roster through retirement.
It is null until all settle. A lost Start reply can be recovered with status
even after movement or a verified death. Match the receipt to the original
posts and each identity to the current roster.

`native.actors` lists each role, slot, scenario squad,
palette row, character index, salted actor and unit IDs, team, opposition
to the local player, position and living state. `native.area_orders` becomes
true after the ramp order step succeeds. The host skips dead actors and
transferred passengers.

`native.squads.groups` links each duty to its salted actor IDs, living
count and optional route. The route records its target, departure,
dwell tick and completed legs. `native.squads` reports the officer loss
tick, strike and retaliation decisions, pending work and dispatch error.

Strike and retaliation routes track a fixed `dispatch` point.
`nearest` measures live range to the player. Positive `closed` means
surviving members have reduced their mean distance to the dispatch point.
`radioed` records a sighting order within 16 world units.

At nine or more enemies the transit column uses posts 4, 8 and 9.
It counts toward the population only. Clearance, Merit and the rules
VM's loss count use the remaining garrison.

For native environmental encounters 1 to 4 with ten or more enemies,
`convoy` may supply 29 main road points at four-unit intervals from
local X 184 down to 72. Studio takes them from its checked drive.
`native.convoy.vehicles` reports each post, unit, vehicle, position,
waypoint and phase. Check `native.convoy.error` for a refused start or
failed steering call. A mounted actor keeps its placement identity and
records the vehicle handle in `driver_of`.

The optional `outpost` request accompanies that drive. It holds a
`lookout` point and a `supply` pair, each nullable. The host reports
placed pieces, the turret gunner and placement refusals in `native.outpost`.
The sniper uses class row 4 in post ten of a large garrison.

With `carrier: true`, a first visit to either coast may replace a pressure
transport with a capital ship. Inspect `native.reinforcement.carrier` for
the phase, beam position, owned scenery and any error. The hull reports `lift_control`
when setting its lift variable. Both passengers remain in the reserve.

Order submission does not prove travel. Compare
the current positions against `native.placement` for that. `native.mobile`
stays false because these squads cannot patrol between sites.

During play the host verifies every squad against the actor and object
pools. A death requires a depleted unit with the original salted ID.
After that observation its body may disappear. Missing pools, broken
ownership or an unexplained disappearance fail the encounter and trigger
cleanup.

Only active samples report a current roster. Studio checks the
receipt, every identity and the living counts on every update.

An ally may transfer squads when boarding a vehicle. `squad` keeps the
original scenario slot. `rider_squad` records a transfer verified by a
vehicle parent, occupied seat, reciprocal salted IDs, class and team.
The host tracks that same pair after dismount. Stop checks the original
squad for foreign occupants and leaves a transferred ally with the game.
It never erases the receiving squad.

Native AI uses its own perception. No wave, redirect or patrol order runs.
Failed placement stops the encounter without substituting a bot.

**Opposing bot pilot** (`traversal: false`, the default) requires one to
four distinct `arrivals`, at least `squad_size` (1–4). The host checks the
walk to the yard from each assigned landing. The HUD names the patrol's
destination. After 90 ticks (three seconds) the host seats opposing
[Clankers](#seating-bots), each with one life.

A redirect needs a living player, a deployed survivor and an unfinished
objective. The HUD warns immediately. For 90 ticks `target` stays unchanged
and `pending_target` names the new zone. Repeating either destination
leaves the deadline alone.

The host cancels on player death, loss of the warned patrol, deployment
failure, completion or stop. Capture takes precedence on the release tick.
A redirect never changes the objective.

A patrol that cannot deploy withdraws, leaving the control available.
Stop retires this encounter's phantoms.

Defeating or retiring the last defender keeps the round open for the
next patrol. The private command-line host skips the last-player forfeit
while its original squad still has one human. A local menu launch accepts
only native squads.

Both local encounter authority and the forfeit exception
require the menu's owned map and epoch, the Incursion team script, local
simulation and controller one alone. A connected squad must use local
protocol with no remote peers. This grants no phantom hosting rights.
Explicit game ends remain available.

Status reports `ready` and `refusal` for host admission. `traversal_ready`
requires both `ready` and an empty phantom roster. An unmatched index
returns `phase: "inactive"`. A matching encounter reports

- `mode` (`native`, `traversal` or `opposing_bot_pilot`), `traversal`, `phase`
  (`placing`, `traversal`, `cue`, `arriving`, `active`, `cleared`, `stopping`, `stopped` or `failed`) and `error`.
- `sequence`, `objective` (current zone, or last captured on completion),
  `secured` (zone strings in capture order) and `progress` (0–1 for the current hold).
- `objective_complete`, `reward` (`exit` once earned) and `overshield_awarded`.
- `target`, `pending_target` (zone or null), `alive` and `enemies`. Each defender
  reports handle, name, player slot, unit, position, team, current waypoint,
  arrival and retirement.

Only `objective_complete` earns the reward, even when the patrol is `cleared`.
[Studio](../../apps/studio/director.md#adaptive-incursion) fails traversal if the
host refuses or loses the encounter. Only the bot pilot allows an unrewarded
bypass. See `crates/extensions/game/src/agent_methods/incursion.rs`.

### End a run

`incursion.run` records the Director's seed for the map epoch. The game
shows `Incursion seed N` low on the left while a menu owns the screen
(GAME MENU in multiplayer play, which never pauses) or the game is paused.

`incursion.extraction` offers the run's one pickup on a checked spot `at`
([finish line](../../apps/studio/incursion-neural.md#finish-the-run)). The
host reuses the starter's Pelican pass from `dir` (1 or −1), holds its
hover over `at` and marks it on the HUD over every other Incursion marker.
A repeated request returns the same receipt. The spot must lie on the route:
x from 0 to 1280, |y| up to 160 and z from −8 to 40.

The run is `extracted` when the player boards the held Pelican (`how:
"boarded"`) or stands within `zone` (6 world units, 1.5 in height) of `at`
while it hovers (`how: "zone"`). Without a transport, or after its flight
fails, the zone alone counts and `reason` says why. The Pelican then leaves
on its surveyed departure.

Read `incursion.extraction.status` for
`flight`, `extracted`, `extracted_tick`, `how`, `departed` and `error`.
Its `seed_line` is the seed the pause screen draws now, or null, before
and after an extraction. The line follows GAME MENU; an agent pause
(`session.pause`) draws none.

`incursion.summary` is refused before extraction. It replaces the marker
with a centred Merit summary: the total, one line per destination with its
Merit and whether its objective was done, objectives, deaths, run time and
seed. The summary, the seed and the pickup clear when the map changes.
Code: [extraction.rs](../../../crates/extensions/game/src/agent_methods/incursion/native/extraction.rs).

## Bounce routes

A brain-driven bot can be sent somewhere by way of a superbounce
([bots.md](../../live/bots/bots.md#superbounce-routes), docs/live/superbounce/superbounce.md).
The API has no other method that sends a bot to a point; these are the way.

`bots.bounce_to {bot, to, mode?}` asks a bot for a route to `to`
(`[x, y, z]`, world units). `bot` is a `handle` from `bots.stats`, a
gamertag (any case) or a `player.<n>` id. It must be a brain seat: a
script or a recording takes no orders (`INVALID_PARAMS`). `mode` is
`help` (default: a bounce only where it gets the bot there when walking
cannot, or much sooner, else the plain walk) or `fun` (the highest launch
within reach, then on to `to`). The bot starts from where it stands: put it
at `x` first with `sim.state.set` (its `pos`), then ask. The reply
is `{bot, handle, mode, to}`; the route is planned at the bot's next
sample.

`bots.bounce_status {bot}` reads it back: `state` (`none`, `queued`,
`running`, `done`, `failed`), `to`, `mode`, `why` (`helps`, `fun`, or
`plain` when no bounce helped), `steps` (`walk_crouched`, `prime`, `walk`,
`bounce`, `drop`, `fly`, `nav`), `step` (the index it is on), `phase` (the
step's own: a prime's `start`, `in`, `release`, `out`; a drop's `line`,
`run`, `air`), `tries` (the step's try, from 1), `primed` (the level
pair word is at -3, so a landing bounces), `primed_read` (read from the
game, or assumed after the walk out because it could not be), `landing`
(the last touchdown in a bounce or a drop: `tick`, `at`, `speed_in`,
`vz_out`, `miss`, `result` `bounce`, `not_primed`, `missed`, `too_slow`
or `no_bounce`), `log` (each step and phase change, `{tick, step, what,
at}`, the last 64) and, for a failed route, `error`: `timeout`, `no_map`,
`no_path`, `goal_off_mesh`, `tail_stuck`, `path_lost_<check>_<leg>`
(the follower's check and the walk's leg, [bots.md, "Superbounce
routes"](../../live/bots/bots.md#superbounce-routes)), `prime_failed`, `pair_lost`,
`no_bounce`, `no_drop`, `stalled`, `state` (an internal fault), `enemy`,
`no_route`, `practice_off`, `died` or `map_changed`. While a route runs
the bot fights and picks up nothing. While the superbounce mode is on the
bots practise bounces instead of fighting, and `practice` gives the tally:
`state` (`idle`, `route`, `waiting`), `site`, `attempts`, `bounces` and
`spots` (each site's `stand`, `attempts`, `bounces` and `why`, by count)
([bots.md](../../live/bots/bots.md#practising-bounces)). In a sim's training run
([bounce-search.md](../../live/bots/training/bounce-search.md)) `practice.train` gives the
round the bot flies: `site` (the stand its learned line keys), `stage`
(`arms`, `shift`, `compass`, `scatter`), `axis` (in `compass`: `aim_along`,
`aim_side`, `from_side`, `yaw`, `back`, `run`, `early`, `gain`, `letgo`,
`drift`, `still`), `slot` (the try's, from 0) and `tries` (the site's
scored tries). `knobs` is what the route's site is flown with, by the
learned file's keys (`how`, `fx` `fy` `fz`, `ax` `ay`, `yaw`, `back`,
`run`, `early`, `gain`, `letgo`, `drift`, `still`; only those set): its
learned line's, or a training try's; `null` for the route's own. The
types are `crates/extensions/agent-proto/src/bot_bounce.rs`
(`LearnedKnobs`, `PracticeTrain`), filled in
`crates/extensions/game-core/src/sim_bots.rs`.

`superbounce.spots {map?, kind?}` lists the spots the bots know for a map
(default the loaded one): `map`, `scanned` (the nav worker has made or
read a scan; the measured spots are listed regardless) and `spots`, the
measured ones first, then the scan best first. Each has `kind` (`bounce`
or `crouch`; `kind` in the request filters), `source` (`measured` or
`scan`), `edge` (two points: a bounce spot's collision edge, its two
end vertices to the float, a busy point's vertex twice), `stand`,
`fall`, `launch`, `drift`, `score`, `need` and `fall` (measured
only: 0 for a scanned spot, which the game reads as the one threshold
every seam shares, [superbounce.md, "Speed"](../../live/superbounce/superbounce-spots.md#speed);
a measured spot with a recipe takeoff falls 2.43 from it), `status` (`proven` for a crouch spot at a measured priming place
or one the map's verified file proved, `failed` for one it failed, else
`likely`), `out` (a crouch spot's way out from `stand`, X and Y) and
`lip` (a crouch spot's edges overhead at `stand`, up to 8) and `shape`
(`slot`, or `crease` or `vee` for a single-crease bounce candidate, or
`busy` for a busy-point candidate). A bounce spot
with a line in the map's learned file has `learned`: `state` (`open`,
`learned`, `partial`, `dead`, `blocked`), `knobs` (as in
`bots.bounce_status`), `tries`, `hits`, `n`, `ok`, `score`, `best` and,
for a `dead` or `blocked` line, `why` (`SpotLearned`). A `dead` site is
listed, but the bots leave it out unless it is proven.

```sh
# a bot standing at x, sent to y over a ledge, bouncing on the way
h2 agent sim.state.set '{"player":"player.2","pos":[-12.0,3.0,-3.2]}'
h2 agent bots.bounce_to '{"bot":"Clanker","to":[-10.6,9.0,2.4],"mode":"fun"}'
h2 agent bots.bounce_status '{"bot":"Clanker"}'
h2 agent superbounce.spots '{"map":"ascension","kind":"crouch"}'
```

## `player.goto`: drive the player somewhere

`player.goto` drives `player.0` to a point or a spot with the bots'
route brain, in one call instead of stepping the pad
([bots.md](../../live/bots/bots.md#driving-a-player); the glue is
`crates/extensions/game-superbounce/src/player_goto.rs`, the autopilot
`bots::goto`). It plans over the map's nav mesh, follows the path
(jumps and drops included), plans again when the player strays or stops
getting nearer, and holds the first controller's pad through the pad
tap until it is over. It works with no bots in the game: the map's nav
mesh is loaded for it (built by the nav worker when stale, else read
from the cache; `h2 bots nav <map>` builds one by hand).

Params: `to`, a point `[x, y, z]` (world units) or a spot
`{"spot": n, "kind": "bounce" | "crouch"}` (default `bounce`), by its
index among the mode's scanned spots of that kind, best first: the
indices `superbounce.verify` uses (the mode must be on and its scan
ready). `within` (world units, default 0.3, 0.05 to 10) is how near a
point counts as there; a spot ends at its approach (a crouch spot's
start, behind a bounce strip or on its launch floor). `face` turns the
player to that yaw (radians from +X toward +Y) on arriving, with the
game's teleport and no move. `timeout_ticks` (default 3600). `then`:
`stop` (default), `crouch_recipe` (prime at the crouch spot, or at the
one the planner picks for a bounce spot, then walk to its approach) or
`bounce` (a bounce spot's whole route: prime unless primed, the jump or
drop onto the strip, the ride down). The reply is `{job, kind, goal,
then, map, nav}` (`nav` is `ready` or `loading`). A new `player.goto`
replaces a running one. It is refused while a `superbounce.verify` batch
drives `player.0`, and the batch is refused while a drive runs; without
the pad tap (the `superbounce-assist` feature off) it is `UNAVAILABLE`.

`player.goto_status {wait_ticks?}` reads it back (waiting up to 290
ticks for the end): `state` (`none`, `loading`, `running`, `facing`,
`done`, `failed`, `cancelled`), `job`, `kind`, `goal`, `then`, `steps`
(`walk`, `walk_crouched`, `prime`, `bounce`, `drop`, `fly`, `nav`),
`step`, `phase`, `primed`, `position`, `distance` (left along the walk
under way, else straight to the goal), `path` (the player, then the
waypoints ahead, at most 32), `replans`, `replanned` (`strayed`,
`stuck`, `path_lost_<check>_<leg>`, `stalled`, `pair_lost`), `ticks` and, for a failed
drive, `error` (the route's reasons as in `bots.bounce_status`, `stuck`,
`timeout`, `no_route`, `no_launch_floor`, a missing nav mesh, a changed
map). `player.goto_cancel` stops it and lets go of the pad. The player
strafes along the path: it does not turn while it walks.

```sh
h2 agent player.goto '{"to":[-10.6,9.0,2.4],"within":0.2}'
h2 agent player.goto_status '{"wait_ticks":280}'
h2 agent player.goto '{"to":{"spot":0,"kind":"crouch"},"then":"crouch_recipe"}'
h2 agent player.goto_cancel
```

## `player.bot`: a Clanker plays the player's seat

`player.bot {on: true}` hands a local human seat to a Clanker brain for
benchmarks, spectating and split-screen tests: it moves, fights and
picks up weapons on that seat's controller pad, through the pad tap
`player.goto` drives. `player` picks the seat, the controller port 0 to
3 (default 0), and each seat has its own brain, state and reply: four
calls play all four views of a split-screen game. `on: false`, or any
real press on that seat's pad (a button, a trigger, a stick past half;
on controller 0 the keyboard and mouse too), hands it back at once; a press
`input.pad` makes does not (the tap reads the pad as it was before the
agent's steps, `agent::live_pad`). The
glue is `crates/extensions/game-superbounce/src/player_bot.rs`.

| | |
|---|---|
| The brain | the phantoms' (`bots::Brain`), sampled once a game tick at the pad read, finding its player by the seat's key (`bots::guest::local_seat_key`): split screen's seats share one machine id, so while a seat is driven every local player keys as its controller port, not its machine |
| Personality | hashed from the seat's own name (past seat 0, with the seat number added, `Player (2)`: split screen's seats can share a name), as a phantom's is from its gamertag ([bots.md](../../live/bots/bots.md#personality-and-temperament)) |
| The seat | stays the player's: no sign-in, no bot account, and the game record does not mark it a bot |
| Where it plays | multiplayer games and campaign levels; elsewhere (menus, loads) the real pad goes through and the brain waits |
| In a campaign | each driven seat is played alone (`bots::coop::set_solo`, by its key): the brain reads the campaign as a co-op Clanker does, its enemies the level's AI actors on teams the engine counts hostile to the player (`bots::coop::read_enemies`), never Marines; with no people to assist it plays free, fighting, picking up weapons and ammo |
| Nav mesh | asked for as `player.goto` asks, so no phantom need be in the game, under `player_goto::nav_name`: the map's own name, a Firefight kit's alias included, which the nav worker builds under |

With `on: true`, set `difficulty` (`easy`, `normal` (default),
`heroic`, `legendary`), `style`, the Clankers page's Aggression
(`calm`, `normal` (default), `wild`), and a route (below). No params
reads the state; a new ask starts a new brain.

The reply includes `player`, `on`, `driving`, `difficulty`, `style`, `engage`, `name`,
`ticks`, `off`, `press`, `game`, `route`, `nav`, `brain` and `firefight`.

- `driving`: the brain's pad reached the game at the last read.
- `name`: the name its personality comes from.
- `ticks`: game ticks it has played.
- `off`: why it last stopped: `agent`, `pad` (a real press), `setting`,
  or a route's end (`arrived`, `stuck`, `map_changed`).
- `press`: with `off: "pad"`, the press that handed the seat back
  (`a`, `start`, `right_trigger`, `left_stick`, ...).
- `game`: `campaign` or `multiplayer`, at the last read.
- `route`: the route's progress, while one is set and after the seat is
  handed back (as it stood then).

A seat that is `driving` and stands still is read from the last three,
present while the brain has the seat:

| Field | Says |
|---|---|
| `nav` | `{map, state, why?}`: the name the map's nav mesh is kept under and `ready`, `loading` (being read or built) or `failed`. Without a ready mesh the brain cannot walk |
| `brain` | the brain's diagnostics at its last decision (`bots::stats::CombatStats`, a sim report's `combat`): `sight` (`alive`, `no_living_unit`, `no_player`, `read_fault`), `goal`, `target`, `range`, `last_decisions`, and `goal_decisions` beside `standing_decisions`, the decisions by goal and how many of them stood still |
| `firefight` | in a Firefight match, what the plan last asked (`bots::firefight::State::view`): `goal` (`hunt`, `hold`, `free`), `at`, `radius`, `actor` (the hunted actor's datum index, as `ai.actors` lists it), `hunting_since`, `quiet_since` and `returning` |

### One destination

Send `player.bot` a point, scenario trigger or flag in `to`. The Clanker
steers, turns, jumps and replans on the local player's controller. A
destination implies `on: true` and cannot be combined with `route` or
`loop: true`.

```sh
h2 agent --timeout 65 player.bot '{"to":[-2.625,-93.25,58.69],"engage":false,"wait_ticks":1500}'
h2 agent --timeout 65 player.bot '{"to":{"trigger":"pass_mouth"},"engage":true,"wait_ticks":1500}'
```

| Option | Behaviour |
|---|---|
| `engage` | Defaults to true. False keeps the Clanker on navigation, ignoring combat and pickup opportunities. Applies to `to` and `route`. |
| `within` | A single point or flag uses 3D distance, default 0.5 world units. A single trigger requires entering the volume. |
| `wait_ticks` | Wait for handback or route completion, up to this many seat ticks or 55 seconds. By default the reply is immediate. A wait alone reads the current drive. |

A single destination releases the pad on arrival (`off: "arrived"`),
when the bot gives up (`"stuck"`) or if the map changes (`"map_changed"`).
A real pad press still takes priority. A wait that expires returns the
current progress and leaves the drive running. Read `route.reached` and
`route.skipped` to distinguish success from a completed attempt.

### A route

`route: [waypoint, ...]` gives the brain waypoints to walk between
fights. The route module is
`crates/extensions/game-superbounce/src/player_bot/route.rs`; the
waypoints are found in the scenario by `agent::campaign_route::resolve`.

| Waypoint | Is |
|---|---|
| `[x, y, z]` | a point |
| `{"trigger": "tv_name"}` | a trigger volume the scripts name, by the token they spell it with |
| `{"trigger": 12}` | a trigger volume by its index in the scenario's block (`campaign.route` gives each one's) |
| `{"flag": "name"}` | a cutscene flag (`scnr+0x1e0`) |

Each tick the brain's goal is the current waypoint, given as an outside
order (`bots::brain::Order::Go`, the one a rules script's `bot_go`
gives): it walks there along the nav mesh and fights from it as from any
goal. A trigger volume's goal is the middle of its floor. For a volume
that spans a pit, give a reachable point inside it before the trigger.

Both single destinations and routes test a trigger against the unit’s
bounding centre, as campaign scripts do. Point and flag distances use
the unit’s origin. Passing near a trigger does not count as entering it.

With automatic navigation enabled, a player drive requests the active
campaign's mesh and the worker builds it if missing or stale. Until it
loads, the bot walks straight towards the goal. With automatic navigation
off, `h2 bots nav <map>` supplies a cached mesh.

```text
   step (each tick, player.0's position)
     │
     ├─ trigger contains centre, or point within XY and Z limits ──▶ reached: next waypoint
     ├─ nearer than ever by 0.5 ──▶ progress: the stall count restarts
     ├─ `stuck_seconds` of ticks not nearer (firing ticks not counted, nor cutscene ticks) ──▶ replan (`PadSource::replan`)
     └─ twice that, or 6x that counting fights ──▶ skipped, with a note
   last waypoint: loop → back to 0, else done (free play with engagement, handback without)
```

| Param | Default | |
|---|---|---|
| `route` | none | the waypoints; refused empty, or a name the scenario lacks |
| `loop` | false | start again after the last |
| `within` | 1.5 | the reach in world units |
| `stuck_seconds` | 20 | the stall window, 1 to 3600 |

`route` and its params go with `on: true`; a call with `on: true`, the
same `difficulty`, `style` and engagement mode and no route keeps the route the brain
walks (a new ask starts a new brain, with none). `route` in the reply:

| Field | |
|---|---|
| `index`, `total` | the waypoint it heads for (`total` once done), of how many |
| `reached`, `skipped`, `laps` | over the whole run |
| `stuck_ticks` | ticks without getting nearer the current one |
| `last_reached_tick` | the game tick of the last reach |
| `replans`, `deaths` | replans asked for; times `player.0` lost its unit |
| `done` | the last waypoint is behind it and `loop` is off |
| `target`, `at`, `distance` | the current waypoint (`trigger tv_x`, `flag f`, `point`), its goal, how far |
| `notes` | the last 16 replans and skips, with the tick and distance |

It is refused while a `player.goto` drive or a `superbounce.verify`
batch holds `player.0`, and `player.goto` is refused while it plays.
Without the pad tap it is `UNAVAILABLE`.

`player.bot_status {player?}` gives the same answer and needs no control: read
it to see what a bot is after while a play check or another agent holds the
game.

The `player.bot` setting does the same from the start of a run, so a
lab run can begin with it on: `h2 play --set player.bot=true`
(default difficulty and style). Turning the setting off hands the seat
back; a press does too, and the setting stays as it was.

```sh
h2 agent player.bot '{"on":true,"difficulty":"heroic","style":"wild"}'
h2 agent player.bot '{"on":true,"route":[{"trigger":"tv_bridge"},{"flag":"exit"},[10,4,2]]}'
h2 agent player.bot
h2 agent player.bot '{"on":false}'
```

### Play the campaign

`player.bot {"goal":"campaign"}` tells the Clanker to play the level to its
end and nothing more ([journey.md](../../live/bots/journey.md)). It goes
with `difficulty`, `style` and `hints` (default true; false hides where the
scripts wait), and is refused with `to`, `route` or `on: false`. The reply's
`campaign` has `aim`, `steps`, `stuck`, `by_itself`, `by_hint`,
`ground_seen`, `quiet_ticks`, `map` and `fault`.

## `campaign.route`: the level's waypoints

`campaign.route {saves?}` reads the loaded campaign level's default
route from its scripts: the trigger volumes the mission waits on, in the
order it waits on them, each with its box's centre. A read; the reader
is `crates/extensions/agent/src/campaign_route.rs`, over the compiled
script tables (`hs::Scenario::read_memory`), which retail Halo 2 levels
and converted Halo 1 levels (a10 .. d40) share.

| | |
|---|---|
| A volume on the route | the first argument of a `volume_test_object(s)` call whose other arguments name the player: `(players)`, `player0`..`player3`, a `player*` global, or a script whose body does (`(unit (list_get (players) 0))` behind a name) |
| `saves` (default true) | also a volume tested beside a `game_save*` call (in the sibling before or after it), against anything |
| Order | the startup scripts in table order, depth first in source order; a `wake` or a call of another script walked where it stands, once; then every script not reached, in table order. Each volume once, where first met |
| Names | the token the scripts spell the volume with; the atom's value bits are its block index |
| Boxes | `scnr+0x108`, stride `0x44`. A volume parented to an object, or degenerate, has no world box: named in `left_out` |

Reply: `{route: [{trigger, index, centre, corner, axes, size, script, why}], volumes,
scripts, left_out, switches}`, `why` `player` or `save`. `player.bot` takes the
entries as `{"trigger": index}` waypoints; `scripts/campaign-sweep` does
just that.

`switches` lists automatic BSP changes in scenario order, independently of
script waits. Each entry reports `volume`, `from`, `to` and `centre`. The
volume index distinguishes alternate boxes with the same name. A parented,
unresolved or cluster-only volume has a null centre.

For a cluster-qualified switch, `clusters` gives the first cluster and the
exclusive upper bound in the active structure. A vehicle transfer keeps
both `centre` and `clusters`. One player or their vehicle must enter the
box while all controlled players occupy the retained cluster range.

`sim.bsps` reports whether the runtime completed a change. Empty switch
lists are omitted.

```sh
h2 agent campaign.route
h2 agent campaign.route '{"saves":false}'
```

### `campaign.waits`

`campaign.waits {}` answers what each waiting script thread rests in, from
its stack (`crates/extensions/agent/src/campaign_route/waits.rs`). Each of
`waits` has `script`, `thread`, `wake` (the tick it looks again), `rest`
(`sleep_until`, `sleep` or `sleep_forever`), `expression` (the call as
source) and `triggers` (the trigger volumes it tests against the player,
by index).

### `campaign.checkpoint`

`campaign.checkpoint {}` reads the running campaign at a tick boundary.
The [checkpoint reader](../../../crates/extensions/agent/src/campaign_route/checkpoint.rs)
returns `UNAVAILABLE` outside campaign ticks, for unreadable state or for an
invalid slot number. Extra parameters are rejected.

| Field | Meaning |
|---|---|
| `tick` | Signed script clock. A revert can move it backwards. |
| `save_level` | Outstanding request level. 0 idle, 1 regular, 2 no timeout, 3 immediate, 4 cinematic. |
| `save_tick` | Script tick recorded when a request was accepted. This value can remain after the request clears. |
| `check_wait`, `safe_checks` | Ticks until the next save check and the consecutive passes so far. A regular request needs three. |
| `blocker` | Raw blocking datum, or `null` for the engine's none sentinel. Some checks report no object. The value can outlive a check. |
| `last_save_tick` | Tick stamped by the save policy, or `null` without an available stamp. Slot completion is checked separately. |
| `saving` | Main loop's save-in-flight flag. |
| `slot` | Selected write slot, 0 or 1, or `null` before the first save. |
| `valid` | Two boolean completion markers in slot order. A failed write can leave only the older slot valid. |
| `revert_requested` | The main loop has a request to revert now. |
| `revert_refused` | Current refusal flag for a failed slot restore. |
| `reverted_tick` | Raw tick stamp that `game_reverted` compares to the script clock. |

Read before and after a checkpoint trigger in the same map activation.
Correlate [`hs.calls`](agent-api-input.md#hscalls) with a change of slot,
`valid[slot]` true, `save_level` zero and `saving` false. A script request
alone can time out.

### `campaign.revert`

`campaign.revert {activation, slot, last_save_tick}` asks the game to
load the last checkpoint. This discards progress since that save. Use
`at.activation`, `slot` and `last_save_tick` from `campaign.checkpoint`.
They must match the running activation and the selected complete slot.

The method follows the host write rule and requires an unpaused campaign
gameplay tick. A pending save, pending revert or refusal blocks the act.

The [request](../../../crates/extensions/agent/src/campaign_route/checkpoint.rs)
returns `{requested_at, slot}` when it queues the same operation as
`game_revert`. The game loop performs the restore on a subsequent tick.

After a gameplay revert, check the changed
`reverted_tick` and the restored objectives with `hs.globals`. The flags
are instantaneous and two saves can return to the same slot between reads.
Only an actual restore exercises the read path. The
[in-session slots](../../runtime/checkpoints.md) give no assurance of
save-and-quit persistence.

### Saved places: `player.mark` and `player.recall`

`player.mark {slot?, player?}` keeps a player's position and aim under a
slot; `player.recall {slot?, player?}` puts a player back there through
[`sim.state.set`'s teleport](#the-games-own-functions-teleport-give-spawn).
Game methods in `crates/extensions/agent/src/sim/mod.rs`, wire types
`agent_proto::sim::{MarkParams, Mark}`.

- `slot`: a name of 1 to 32 characters, or a number taken as its decimal
  name; default `quick`. At most 32 slots; marking an existing slot
  replaces it.
- `player`: `player.<index>` or `sim.<n>`; default the player on local
  user 0 (for a recall with none found, the mark's own player).

`player.mark` answers at once: `{slot, player, pos, forward?, yaw?,
pitch?, map, slots}`, read at the tick boundary as `world.query` reads
the player (`forward` is the unit's aiming vector), `slots` every slot
kept. `player.recall` answers after the next tick with `sim.state.set`'s
teleport result (`{player, wrote, teleport, session}`) plus `slot` and
`mark`; the facing is the mark's aiming vector, else its yaw and pitch.

Refusals: a player with no position (between lives) or no local player
is `GONE`, as is an empty slot on recall; a bad slot name, a 33rd slot or
a `player` that is not a player is `INVALID_PARAMS`. A mark made on
another map is `INVALID_REQUEST` on recall. A recall is a host write: a
co-op or client session refuses it as `sim.state.set` does, and it needs
the `agent-calls` feature. Marks live as long as the process.

```sh
h2 agent player.mark '{"slot":"ledge"}'
h2 agent player.recall '{"slot":"ledge"}'
```

### The appearance: `player.appearance`

`player.appearance {}` reads the local player's appearance; given fields,
it sets them first. Each field is a setting (`appearance.<field>`, saved in
`settings.toml`), so `settings.set` sets the same thing. Code:
`crates/extensions/game-core/src/appearance/method.rs`; how a setting
reaches the player: [player-appearance.md](../game/player-appearance.md).

| Param | Values |
|---|---|
| `model` | `spartan`, `elite` (or 0, 1) |
| `primary`, `secondary`, `emblem_primary`, `emblem_secondary` | a colour name (`white` ... `tan`) or 0 to 17 |
| `emblem_foreground` | a foreground name (`seventh_column` ... `number_9`) or 0 to 63 |
| `emblem_background` | a background name (`solid` ... `left_and_right`) or 0 to 31 |

Names are retail's labels in snake case; `settings.list {"prefix":
"appearance."}` lists every choice with its label.

The answer:

| Key | What |
|---|---|
| `fields` | per field, in the Appearance screen's order: `{field, key, label, value, name, text, set, applies}`; `set` is whether the player chose it (else it follows the profile), `applies` is `now` or `next_spawn` (the model) |
| `setting` | the settings as `{field: name}` |
| `profile` | `{port, name, look}`: the slot of local user 0 (`name` null with no profile), or null (a level boot has none; the settings then go to the living player directly) |
| `live` | `{player, look}`: the active configuration of local user 0's player, or null outside a game; it follows the settings on the next tick, with or without a slot |
| `pending` | the slot (with no slot, the living player) does not hold the settings yet (the next tick writes them) |
| `colours` | the 18 colours `{index, name, label, rgb}`, `rgb` read from the loaded map's globals (null when none is loaded) |
| `feature` | the `appearance` feature is on; off, `note` says the settings are kept but not put on the player |
| `changed` | with fields given: the fields whose saved value changed |

The answer is made before the tick that applies a set, so it reads
`pending: true`; read again after a tick to see `profile` and `live`
follow. Colours and the emblem change on the living player at once; the
model at the next spawn.

Refusals: an unknown field or value is `INVALID_PARAMS` and sets nothing;
a key locked for the run by a flag or the environment is `UNAVAILABLE`.

```sh
h2 agent player.appearance
h2 agent player.appearance '{"primary":"red","emblem_foreground":"number_9"}'
h2 agent player.appearance '{"model":"elite"}'
```

### `profile.view`: the player overhead, for profiling

`profile.view {over?, pos?, height?, yaw?, pitch?, radius?, player?}` puts
the local player high above a whole fight or the whole map, looking down,
so a profile (`profile.gpu`, `profile.capture`, `profile.sample.*`) sees
everything at once, and nothing interrupts the run. Game method in
`crates/extensions/agent/src/sim/overhead.rs`.

It sets five cheats with `cheat.set` ([debug-menu.md](../debug-menu/debug-menu.md#cheats)):
`noclip` (the unit held where it is put, through geometry, never falling),
`fly`, `god`, `hidden` (the AI disregards the player and keeps fighting
itself) and `hide_hud`. It hides the first-person arms and weapon with the
renderer's `pass.first_person` toggle
([`render.toggle`](agent-api-edit.md#pass-toggles)), where the renderer
declares it (not headless). Then it places the player at the camera point with
[`sim.state.set`'s teleport](#the-games-own-functions-teleport-give-spawn)
with `exact: true` (the point is outside the level's rooms, where the
game's placement refuses), facing `yaw` and `pitch`.

- `over`: `fight` (default) looks down on the densest group of actors: the
  actor with the most others within `radius` (default 30 world units; a
  tie goes to the one nearest the player) and the centroid of that group.
  `map` looks down on the middle of the active structure BSP's world bounds
  (the sbsp's `+0x34`).
- `pos`: the point looked down on, in place of `over`.
- `height`: world units above that point. Default: 30 over a fight, or
  twice the group's level spread if more; over the map, from the bottom of
  the bounds to 2 under their top (inside the BSP's box).
- `yaw` (default 0) and `pitch` (default -89, straight down as near as
  `sim.state.set` takes).

It answers after the next tick with `sim.state.set`'s teleport result plus
`over`, `target` (the point looked down on), `height`, `camera`, `yaw`,
`pitch`, `cheats` (each set: the cheats true, `pass.first_person`
false), `was` (each one's value before),
`fight` (`{centroid, actors, of, spread, radius}`) or `bounds` (`{min,
max}`), and `repeat`: `{pos, height, yaw, pitch}`, the params that put a
later run in the same pose. A second `profile.view` moves the player and
keeps the first one's `was`. `{"off": true}` sets each cheat and the
toggle back to its value before and teleports the player back to where it stood and faced.

Refusals: no actors for `over: fight` is `GONE`, no active BSP with sane
bounds for `over: map` is `UNAVAILABLE`, as is a game without the cheats
feature; `pos` with `over`, a negative `height` or a non-positive `radius`
is `INVALID_PARAMS`; `off` with nothing to undo is `GONE`. It is a host
write: a co-op or client session refuses it as `sim.state.set` does.

```sh
h2 agent profile.view '{"over":"fight"}'
h2 agent profile.view '{"over":"map"}'
h2 agent profile.view '{"pos":[12.5,-40,3],"height":45,"yaw":0,"pitch":-89}'
h2 agent profile.view '{"off":true}'
```

## `sim`: simulated players and direct state

`sim.*` lets an agent test co-op, multiplayer and Live flows from one
running game: players that are not people, game state written directly,
and assertions that answer pass or fail with what was seen. It never
starts another game instance. They are game methods
(`Agent::add_game_method`, `crates/extensions/agent/src/sim/`): answered on the
game's thread with guest memory at hand, and like `world.*` at a tick
boundary while the game ticks. The wire types are `agent_proto::sim`.

| Method | Access | Params and result |
|---|---|---|
| `sim.player.add` | act | `{kind: "phantom", identity: {xuid, gamertag}, source: script\|recording\|brain, team?, steps?, recording?}` adds a phantom peer and returns its `sim.<n>` id. `kind: "local"` is `INVALID_PARAMS` |
| `sim.player.remove` | act | `{id}` or `{all: true}` |
| `sim.player.list` | read | `players` (simulated players and their game player `player.<i>`) and `clankers` (the host's brain-driven bots and their brain state) |
| `sim.player.pad` | act | `{id, steps, append?}` sets or appends pad steps for a phantom with a script source, in `input.pad`'s step format |
| `sim.state.set` | act | `{player, pos?, exact?, yaw?, pitch?, facing? (or forward?), team?, health?, shield?, grenades?, ammo?}`: host writes; `pos` and the facing go through the game's own teleport, answered after the next tick |
| `sim.give` | act | `{player, weapon, ammo?, keep?}`: the game makes a weapon from a `weap` tag (datum or name) and gives it to the player's unit; answered after the next tick |
| `sim.spawn` | act | `{tag, pos, yaw?}`: the game makes an object from its tag at `pos`; answered after the next tick |
| `sim.unit.enter` | act | `{unit, vehicle, seat?}`: the game's seat entry puts a unit in a vehicle; answered after the next tick ([below](#simunitenter-seat-a-unit-in-a-vehicle)) |
| `sim.vehicle.seats` | read | `{vehicle}`: the vehicle's seat indices, roles and entry labels ([below](#simvehicleseats)) |
| `sim.vehicle.unload` | act | `{vehicle}` requests an exit from every occupied seat |
| `sim.bsp.switch` | act | `{bsp, queue?}`: switches the structure BSP as HaloScript `switch_bsp` does; answered after the switch with `{from, to, bsp}`, or with `queue` at once with `{from, to, queued}` ([BSP switch](#the-games-own-functions-teleport-give-spawn)) |
| `sim.map_cache` | read | `{}` returns `current`, copier `state` (0 idle), `destination` and six `slots` with `slot`, `path` and numeric header `checksum`. Missing indices and an idle destination are null. An empty path prevents reuse even if the slot still holds a checksum. Compare the current slot with `edit.map` after a sandbox switch. See [cache slots](../../runtime/cache-slots.md#changed-maps). |
| `sim.bsps` | read | `{}`: `{loaded, active, count, pending}`, the loaded and active structure BSP (-1 for none), the scenario's count, and `pending` the BSP of a switch the game has not serviced yet (null for none); the debug menu's World > Switch BSP lists them |
| `sim.ai.squads` | read | the loaded scenario's AI squads: `index`, `name`, `team`, `character` (palette row, its `character_tag` and `character_name`), `starts`, live `actors` ([AI squads](#ai-squads-simaisquads-and-simaiplace)) |
| `sim.ai.place` | act | `{squad, count, pos, spread?, team?}`: the game places `count` actors of a squad (index or name) over a disc around `pos`; answered after the next tick |
| `sim.view` | read | `{roots?}`: the game as one JSON document |
| `sim.expect` | read | `{checks}`: expectations judged against `sim.view`, at one tick |
| `sim.session` | read | the session kind; the squad session as read (`host`, `peers`, `people` (the peers that are neither this machine nor bots, on a host), `players`, `protocol`, `campaign`, and the `campaign_id`, `map_id` and `difficulty` it holds); and whether writes are allowed |
| `sim.objects` | read | `{kinds?, max?}`: every live object in slot order through the simulation's typed views, `{objects, truncated}`; each object also carries `body_flags` (the body's state word `+4`: bit 22 is what the step's collision queries take an object by, bit 0 hides it) and `store`, every game store's reading of it keyed by the report's name (a Halo 1 vehicle's `h1`: `speed`, `rest_ticks`, `reconcile_kept`, `reconcile_adopted`, `reconcile_gap_x/y/z`), absent when no store holds it |
| `sim.interaction` | read | `{user?, radius?}`: what a local player can pick up or enter now: the record the retail search chose, the prompt, and the seat and weapon tests near the unit ([below](#siminteraction-what-the-player-can-pick-up-or-enter)) |
| `sim.events` | read | `{kinds?}`: the last tick's simulation events in order (`deleted`, `damage`, `kill`, `actor_killed`), `{events}` |
| `sim.ledger` | read | `{}`: the guest phases of the game tick the Rust driver still calls, `{tick, ticks, phases: [{entry, name, owner, calls, ns, last_ns}], guest_total, tick_ns, tick_last_ns, loop_ns, loop_last_ns, loops, sound}`, with nanoseconds per phase (total and last tick) and for the whole loop; answered on the connection's thread |
| `sim.parity.capture` | act | `{name, scenario?, ticks?, replace?}`: trace the machine's RAM at the entry and exit of the next `ticks` Rust ticks (default 90, at most 1800) to `sim-parity/<name>.h2pt` under the agent output root, for the parity harness ([below](#simparity-traces-for-the-parity-harness)); answers the status |
| `sim.parity.status`, `sim.parity.stop` | read, act | `{active, name, path, ticks, ticks_wanted, bytes, first_tick, error}`: the capture running or last run; `stop` ends it and keeps its whole ticks |
| `sim.render_writes` | read | `{}`: the render-writes census ([sim-render-split.md](../../engine/sim-bridge/sim-render-split.md), slice 0), process counters since the game started, `{selector_in_tick, selector_in_frame, gameplay_draws_in_frame, setup_pose_refusals, ticks_scanned, live_objects, bit30_objects, pending_objects, pending_max, pending_sum, guarded_pages_dirtied, frame_pose_builds, pose_builds_left_dirty}`. "In frame" is outside the tick driver. `pending_*` count object bodies with flag bit 30 set and bit 29 clear at tick end, before the tick's own pose build (last scan, largest, sum over scans); `frame_pose_builds` counts the poses the frame built after its import of the arena (bit 30 set again between ticks), `pose_builds_left_dirty` the `0x000bd090` calls that left bit 30 set; `guarded_pages_dirtied` is 0 until the frame guard exists. Diff two answers for a span; answered on the connection's thread |

**Brains.** For a brain-driven simulated player, `sim.player.add`,
`sim.player.list` and the `sim` root of `sim.view` include `brain` when
the backend provides it. The list's `clankers` array includes brain-driven
phantom bots added by the game, headless matches and sim; each entry has
`name`, `kind` and `brain`, and once joined `player`. Script and recording
sources have no brain state. The `brain` object has `skill`,
`profile` as described under [Bot combat](#bot-combat),
`personality` (the nine 0 to 1 traits in
[the Clankers trait table](../../live/bots/bots.md#personality-and-temperament) and
`favorite_weapon`: `spray`, `precise`, `scatter`, `sniper`, `blast` or
`blade`) and `mood` (`confidence`, `tilt`, `fear`, `streak`, and an
optional `revenge_target` `player.<i>` while a killer is remembered).

For a joined phantom, `h2 agent sim list` includes `clankers[].aim` once
the host has gathered input for its current unit. `tick` is the gather
tick. `stick` (right, up) and `trigger` are the brain's latest report;
`arrived_stick` and `arrived_trigger` are the report delivered by the
uplink for that gather. `action_deg` is the accepted slot record's
absolute [yaw, pitch] in degrees, or null if the gather was rejected.
`fire_primary` is the accepted primary fire bit and `assist_strength` the
two weapon strengths; a rejected gather reports false and zeros.
`unit_forward` is the unit's actual aiming vector at query time.
`assist_player` identifies the player controlling the selected aim-assist
target when one exists. To verify damage, read the target's shield and
health with `h2 agent sim view player`.

**`sim.objects`** reads the objects pool through `sim-state`
(`crates/engine/sim-state`, the read side of the object update rewrite,
[sim-rewrite-objects.md](../../engine/sim-objects/sim-rewrite-objects.md) section 8), so
it shows what the simulation's own views see, offsets and all. `kinds`
filters by tag group (`bipd`, `vehi`, `weap`, `eqip`, `garb`, `proj`,
`scen`, `mach`, `ctrl`, `lifi`, `ssce`, `bloc`, `crea`); `max` caps the
list (default and cap 2048) and `truncated` says more matched. Each object
has `id` (its salted handle, `0x` and eight hex digits), `kind` (`null`
outside the type table), `definition`, `flags` (the header flags set:
`active`, `awake`, `post`, `new`, `deleting`, `defer`, `attach`, `child`),
`parent`, `position`, `forward`, `up` and `scale` (parent-relative under a
parent), `velocity` (units a second), `sphere {center, radius}`,
`vitality {body, shield, depleted}`, `nodes` (node matrix count) and, for
bipeds and vehicles, `unit {player, actor, team, seat, weapons, held}`.
The wire types are `agent_proto::sim::objects`.

**`sim.ledger`** reads the tick driver's ledger
(`sim_bridge::tick::LEDGER`, `engine::sim_tick`,
[sim-rewrite.md](../../engine/sim-rewrite.md) "The tick driver"). `sound` is
the 30th phase's counters by name, the sound table's `sound.*`
([sound-instances.md](../../engine/sim-sound/sound-instances.md), "Counters"); it is
left out while nothing ran. `phases`
lists the 27 phases of `game_tick` in retail order (less the two frame services) with each phase's guest
`entry` (`0x` and eight hex digits), `name`, `owner` (`guest` while the
driver calls the lifted original, `rust` once a Rust body runs it) and
`calls`, the guest calls made since the game started. `guest_total` is the
number of phases still owned by the guest, the number
`crates/engine/sim-bridge/tick-ledger.toml` bounds per map kind; the goal
is 0. `ticks` is how many ticks the driver ran and `tick` the game tick
count after the last of them. `ns` and `last_ns` are the nanoseconds a
phase took over every tick and in the last one, on the monotonic clock;
`tick_ns` and `tick_last_ns` are the same for the tick body, and the phases'
`ns` sum to at most `tick_ns`. `loop_ns` over `loops` is the whole loop: the
span from one tick's entry to the next's, which holds what the game thread
does between ticks (sound runs outside the phases), so ms per tick is
`loop_ns / loops / 1e6`. A pause or a menu lengthens it; read it over a
window of play. The driver reads the clock once per phase and three times
per tick. It reads no guest memory, so it answers at any time, not only at a
tick boundary.

The same numbers reach `profile.counters` in `counts` as
`sim_tick_phase_<n>_ns` (phase `n`, 1 to 29, mean ns per tick since the game
started), `sim_tick_ns` and `sim_loop_ms`, and the sim report's
`tick_phases` block (`ticks`, `tick_ms_per_tick`, `loop_ms_per_tick`,
`phases: [{name, ms_per_tick}]`) over the match.

### Frame rows

`profile.counters` also splits the sim thread's whole frame, the span from
one `render_frame_and_present` entry to the next
(`engine::frame_ledger`), into mean ns per frame. `sim_frame_count` gives the
number of closed frames behind the means. For a window, multiply each mean
by its own count and divide the change in total time by the change in count.

| Row | What it times |
|---|---|
| `sim_frame_ns` | the frame, entry to entry |
| `sim_frame_tick_ns` | the tick body (the tick driver) |
| `sim_frame_buoyancy_ns`, `_tick_poses_ns`, `_tick_sound_ns` | separate work after the tick driver returns, including both pose builds around the end rows |
| `sim_frame_scene_begin_ns`, `_seal_ns` | the scene's begin (`scene_step::begin`) and seal and publish (`scene_step::seal`) |
| `sim_frame_import_ns`, `_view_records_ns`, `_begin_ns` | the sim-table import and frame poses, the view records, the pool suspend and `game_begin` |
| `sim_frame_frame_copy_ns` | the copy of the sim's objects and players the frame step reads (`frame_world::FrameWorld::copy_timed`), taken after the import |
| `sim_frame_world_live_reads` | not a per-frame mean: a running count of frame readers that found no copy installed and read the sim's tables under their locks (`frame_world::live_reads`); steady while frames run is the goal |
| `sim_frame_rows_start_ns`, `_rows_view_ns`, `_rows_view_end_ns`, `_rows_end_ns` | the features' render rows at each `At` (head-look's publish row is `rows_view`) |
| `sim_frame_texture_camera_ns`, `_environment_ns`, `_open_view_ns`, `_scene_setup_ns` | per record: the texture camera's own work, the environment, `game_record`, the scene setup |
| `sim_frame_reset_ns`, `_first_person_ns`, `_gather_ns`, `_main_effects_ns`, `_attachments_ns` | the main view's world steps |
| `sim_frame_lighting_ns`, `_draw_view_ns`, `_effects_draw_ns` | the object lighting, the view's draw, the sorted effects |
| `sim_frame_player_ns`, `_after_record_ns`, `_alternate_ns`, `_tail_ns` | the HUD and player draw, the record's close, menus and loading frames, the frame's tail |
| `sim_frame_frame_wait_ns`, `_present_ns` | the wait for the vblank (idle, not work) and the present |
| `sim_frame_loop_<item>_ns` | one main-loop item's own time (below) |
| `sim_frame_hook_<feature>_<label>_ns` | one hook link of the `RENDER_FRAME` chain: its feature and label in snake case (`flare_store_enter_the_render_s_flare_state`) |
| `sim_frame_thread_<id>_ns` | the slices of guest thread `<id>` that ran on the sim thread, the frame's own thread left out |
| `sim_frame_kernel_ns` | the frame's thread's kernel calls (`kernel::invoke`) outside any step: the guest's file, event, timer and wait calls |
| `sim_frame_other_ns` | what no row claims |

The loop items (`game::frame_items`, one observer pair each, the order of
[high-framerate.md](../game/high-framerate.md) "In the guest"):
`transition_map`, `transition_state`, `input_poll`, `input_decode`,
`frame_timing`, `network_receive`, `tick_budget`, `control_prepare`,
`network_send`, `frame_update`, `director`, `observer`, `rumble` and
`sound`. An item inside another (the director inside the frame update) is
not counted in it, and neither is a frame step, a kernel call of the
frame's thread or another thread's slice that ran inside it: each is its
own row, so an item holds only its own time. The items come with the
render stream (`game::plan::register_render_stream`), so every played game
has them.

Hook rows time each link's own call. The befores of one `RENDER_FRAME` run
before its entry, so they land in the frame before it; the afters land in
the frame itself. Thread rows read the kernel's slice clock
(`timeline::frame_rows`). A row appears once it has been charged.

Steps never nest, so the step rows, the loop, hook and thread rows and
`sim_frame_other_ns` sum to `sim_frame_ns`. The rows beyond the steps claim
after the steps, each only what the frame has left, so a thread slice that
ran while a step was timed (the frame wait, an idle step) stays in the step.
The texture camera's view counts in the game's rows. Rows appear after the
first closed frame. A step costs two clock reads and a short lock; a loop
item or hook link the same; a slice one clock read pair and an atomic add.

**`sim.events`** reads the simulation's event buffer through `sim-state`
(`sim_state::events`, [sim-rewrite-objects.md](../../engine/sim-objects/sim-rewrite-objects.md)
section 8). The game answers at a tick boundary, so the events are the
tick that just ran, in the order they happened. The buffer is emptied when
each tick starts. `kinds` filters by type. An unknown name returns
`INVALID_PARAMS`. Datums are `0x` and eight hex digits,
or `null` for none. Each event has a `type`:

- `deleted`: finalize deleted an object. `id`, `kind` (its tag group) and
  `definition`.
- `damage`: the damage report applied one damage instance. `tick`,
  `victim`, `victim_kind`, `victim_player`, `owner_player`,
  `owner_object`, `owner_team`, `code` with its halves `damage_type` (low
  6 bits) and `modifier` (high 2), `effect` (the damage effect tag),
  `flags`, `depleting` (the body was depleted), `body` and `shield`
  (damage as fractions of full vitality), `direction`, `origin` and
  `position` (the victim's).
- `kill`: the game credited a kill. `tick`, `attacker` and `victim` (player
  datums), `code`, `damage_type`, `modifier`, `victim_unit`,
  `attacker_unit`, `position` and `attacker_position`.
- `actor_killed`: a damage report depleted an actor unit's body.
  `unit` is the object datum, `character` the character tag datum,
  `killer` the credited player datum, and `weapon` the packed damage code.

Events are always recorded. The records and where they are read are in
[object-update.md](../../engine/sim-objects/object-update.md), "Slice 8 body". The wire
types are `agent_proto::sim::events`.

**`sim.view`'s roots.** `at` (the stamp), `session`, `ui` (`ui.screen`'s
answer, `null` without `H2_UI_WATCH=1`), `player` (by index: the `world`
object plus `lives` and `score`, and while the player has a unit
`health`, `shield`, `grenades {frag, plasma}` and the held weapon's
`ammo {loaded, reserve, battery?, heat?}`), `object` (every `world` object by id;
only when asked for), `count` (by kind, `team` counting players per team,
`total`), `sim` (simulated players by `<n>`, and `count`) and `input`
(`input.state`). Pointers read straight off it: `/player/1/team`,
`/object/<id>/occupied`, `/count/team/1`, `/sim/1/player`.

`ammo`'s `loaded` and `reserve` are the first magazine's rounds (weapon
`+0x22c`, `+0x22a`). An energy weapon holds none: its one magazine is
empty in the tag (the plasma rifle's, Halo 1's plasma pistol's), so both
read 0 while it fires. `battery` (1 - age, weapon `+0x184`, 0 to 1) is
there for a weapon with no magazine or a barrel that uses battery per
shot (barrel `+0xa8` above 0), the test `0x101a10` makes; `heat` (the
weapon's heat, weapon `+0x180`, 0 to 1: a shot adds its barrel's `+0xa4`
and clamps it, `0x103675..0x1036b4`) for a weapon with any barrel whose
`+0xa4` is above 0. Both are left out when the weapon's
definition is not a loaded tag (`sim::state::energy`).

`lives` is the player record's lives remaining (`+0x1ac`, an `i16` the
engine writes; `null` while unlimited, -1). `score` is the player's row
in the game engine's stat rows (`+0x308 + 0x1c * index`, its `+0x00`, the
value `SCORE_ADD` changes), `null` without a game engine (the menu, a
campaign). Both are there between lives
(`crates/extensions/agent/src/sim/state.rs`, `lives` and `score`;
[firefight.md](../../formats/firefight/firefight.md#guest-boundary)).

**Expectations** are `h2 agent run`'s: `"<pointer> <op> [JSON]"` or
`{"pointer", "op", "want"}`, ops `==` `!=` `<` `<=` `>` `>=` `contains`
`exists` `missing` and `near {"to": number or array, "within": d}` (for
positions and vitality, read from `f32`s). One implementation,
`agent_proto::expect`, serves both: `h2 agent run` judges the last answer
on the client, `sim.expect` judges `sim.view` in the game. Its answer is
the verdict's fields, `{"pass", "failed", "expects": [{expect, pass, want,
got}], "at"}`.

### `sim.interaction`: what the player can pick up or enter

The retail search `0x151110` runs each tick for a local player on foot and
keeps the one thing a held X would take in the user's interaction record
(`[0x4ed284] + user * 0x94 + 0x80`). `sim.interaction` reads that record
and the prompt the HUD shows, and works out the tests the search applies to
the vehicles and weapons within `radius` (default 6) of the unit, so a
failed boarding or pickup names the test it failed. It changes nothing
(`crates/extensions/agent/src/sim/interaction.rs`).

| Field | What it is |
|---|---|
| `unit`, `eye`, `aim` | the user's unit, its sight point (`0xcafc0`: origin raised by the biped's camera height, `bipd +0x218` to `+0x21c` by crouch) and aim (unit `+0x168`) |
| `record` | `{kind, what, detail, object}`: kind 1 or 7 `weapon` (`detail` the pickup flags: 1 add, 2 swap, 4 and 8 dual), 4 to 6 `seat` (`detail` the seat index), 8 `other`; `null` when none |
| `prompt` | the prompt's text while shown (HUD `+0x444`) |
| `vehicles[]` | `{id, distance, seats: [{index, role, rider, boards, entries}]}`, nearest first |
| `entries[]` | each entry point `0xc6fb0` resolves (the vehicle origin when the seat names no marker): `at`, `distance` against `radius` (seat `+0x98`), `aim_angle` against `aim_limit` (`+0xa0`), `approach_angle` against `cone` (`+0x9c`), `relative_speed` against `speed_limit` (`+0xa4`), and `fails`, the tests it fails (`distance`, `aim`, `cone`, `speed`) |
| `weapons[]` | weapons lying loose: `{id, distance, reach, in_reach}`, the sphere centres' distance against the unit's radius plus 0.3, plus 0.1 for a weapon with a multiplayer type (`0x151780`) |

Angles are degrees. An entry point admits the unit when `fails` is empty
(`0xc9040`); the search then keeps the nearest candidate. The entry points
come from `bots::vehicle::read::seats`, the reader the bots board with.
The wire types are `agent_proto::sim::interaction`.

```sh
h2 agent sim.interaction '{}'
```

### `sim.parity`: traces for the parity harness

`sim.parity.capture` arms a trace of the next N ticks
(`crates/engine/sim-bridge/src/parity.rs`, the format in
`crates/engine/engine/src/parity_trace.rs`). The tick driver writes the
machine's physical RAM and mappings at each tick's entry, before the sim's
rows, and at its exit, after the frame's services: the part of the Rust tick
that retail's `GAME_TICK` does. Before the exit is written, every Rust
store's dirty slots are scattered to the arena (`parity::flush_world`): a row
changes the Rust table only, and a store no later guest row reads would still
show its old state in the arena (the effects the effect walk deleted, say).

Each entry also carries the sound frame clock's offset (trace version 3,
`Tick::frame_offset`): the wall-driven ticks added to the game's tick number
for the sound tick, which no RAM holds. The oracle sets it before each tick.

Both are page deltas, so a trace of 90 ticks
is about the RAM in use plus the pages each tick and each gap writes. Each
entry and exit also carries the sound table's whole snapshot section (the
bytes the world's sound store encodes), because the sound pools are
Rust-owned and no part of RAM; the oracle runs the sound entries over it. What
the game does between ticks (the input it read, the frame, the tick rows at
the start and end, the node matrices, the sound phase) is in the next entry's
delta, so the recorded input is in the trace as the bytes it wrote.

The trace goes to `sim-parity/<name>.h2pt` under the agent output root
(`H2_AGENT_OUT`, else the cache directory), named by the input-log rules.
An existing trace is kept unless `replace` is true, and one capture runs at
a time (`BUSY`). The capture only reads RAM and the sound table, and slows the ticks it records
by two whole-RAM compares a tick.

`scripts/sim-parity-capture.sh SCENARIO` saves a machine snapshot and an
input log of the same name first, so the moment can be loaded and replayed
for a recapture, then waits for the trace. The harness that reads the traces
is rung 2b of the verification ladder
([sim-rewrite.md](../../engine/sim-rewrite.md#verification-ladder-every-phase-climbs-all-of-it)).

```sh
h2 agent sim.parity.capture '{"name":"walk-1","scenario":"walk","ticks":90}'
h2 agent sim.parity.status
scripts/sim-parity-capture.sh ceiling-crouch     # snapshot, input log and trace
```

### `h2 agent sim` and scripts

There is one script format: `h2 agent run`'s. Any line may be a `sim`
verb, and `h2 agent sim run <script>` is `h2 agent run` that also removes
the simulated players the script added (`"cleanup"` in the verdict). Run
this against a game this console hosts; replace `ROSTER_XUID` and
`ROSTER_GAMERTAG` with a bot identity issued by the local Live server.

```sh
cat > bot-team.txt <<'X'
sim session
expect /kind == "mp_host"
sim add phantom script xuid=ROSTER_XUID gamertag=ROSTER_GAMERTAG
wait {"phase":"gameplay","map_ticks":30}
sim until 600 /sim/1/player exists
sim set sim.1 team=1 health=0.5 pos=[12.0,-3.5,2.0]
expect /wrote contains "pos"
sim view sim
expect /sim/1/player exists
sim pad sim.1 [{"left":[0,1],"ticks":60}]
X
h2 agent sim run bot-team.txt
```

The verbs in `crates/apps/cmd-dev/src/agent_sim.rs`: `add phantom [source]
xuid=X gamertag=G [key=JSON...]`, `remove <sim.N|all>`, `list`, `pad
<sim.N> <steps> [append]`, `set <player.N|sim.N> key=JSON...`, `give
<player.N|sim.N> <weap tag> [loaded=N] [reserve=N] [keep]`, `spawn <tag>
pos=[x,y,z] [yaw=DEG]`, `view [root...]`, `expect <expectation>`, `until
<ticks> <expectation>` (`sim.expect` every 5 ticks until it passes; a
timeout fails with the last verdict), `session`, `lobby ...` and `run`. In
`h2 agent run`, a failed `sim until` is a failed call, so it stops the
script.

**Lobby steps** (`agent_proto::sim::menu`) press player one's pad
(`input.pad`) and check each step on `ui.screen`, with a timeout, on the
client, since a step spans many ticks:

- `lobby mode <campaign|xbox_live|split_screen|system_link>`: from the main
  menu, down to the row and A; expects the campaign screen or the players'
  screen in that mode.
- `lobby host live_coop`: from the players' screen in Xbox Live mode (or
  the Live menu): A, then down from the restored row to Co-op Campaign
  (row 4), A; expects the Live menu to go.
- `lobby invite [ROW]`: Y in a lobby, then A on friend row ROW.
- `lobby start`: A on Start Game (row 0); expects the screen to go.
- `lobby press <b[+b...]> [JSON expect]`: any presses, then wait for
  `{"screen", "main_menu", "mode", "not"}`.

Their screen ids and rows are the ones `h2 coop test --drive` uses
(`agent_proto::sim::menu`, re-exported by `coop_drive`). They assume a menu
opens on row 0; a wrong row shows as the wrong screen and the step fails
saying what it saw.

### Determinism

`sim.session` reads the simulation mode (`coop_probe::read_sim`,
[live-coop.md](../../live/coop/live-coop.md) 1.1) and the squad session
(`coop_probe::read_session`) through boot's probe
(`boot::agent_glue::session_view`):

| Mode | Kind | `sim.state.set` |
|---|---|---|
| 0 | `none` (menus) | allowed (no players to write) |
| 1 | `local` (campaign, split screen) | allowed |
| 2, 3 | `coop_host`, `coop_guest` (synchronous) | refused: a write on one machine desyncs the others and trips the sim hash |
| 4 | `mp_host` (distributed server world) | allowed: host-authoritative |
| 5 | `mp_client` (distributed client world) | refused: the host owns the state and overwrites it |
| unreadable | `unknown` | refused |

The squad session's other fields are `campaign_id` and `map_id` (Halo 2's
campaign is 1; -1 for none) and `difficulty` (0 easy, 1 normal, 2 heroic, 3
legendary; 65535 for none), with `campaign` true once the difficulty is
set. A co-op lobby advertises its level to a guest and takes Start only
while its session holds a campaign, a map and a difficulty, so
`h2 agent sim view session` says which of the three a silent lobby lacks
([live-coop-clankers.md](../../live/coop/live-coop-clankers.md)).

A refusal is `INVALID_REQUEST` with the session in `data`. In co-op, drive
players with pads instead (`sim.player.pad`, `input.pad`): pads are
inputs, which the pad schedule carries to every machine. Writes happen at
a tick boundary only (`UNAVAILABLE` between slices), and every value is
checked before the first write, so a refused set writes nothing. A `h2
lockstep` comparison run is local (mode 1) and is not detected: a write
there makes the runs differ by design.

### What `sim.state.set` writes

Teleport and facing go through the game ([below](#the-games-own-functions-teleport-give-spawn)).
The other fields are host writes at the addresses Live telemetry reads
(`live_telemetry::layout`, `engine::view`): the player record's team
(`+0xc0`); the unit's team (`+0x138`), body and shield vitality (`+0xec`,
`+0xf0`, [health.md](../../games/h1-runtime/health.md); `engine::view::objects::Body`),
grenade counts (`+0x23e`) and the held weapon's first magazine (`+0x22c`
loaded, `+0x22a` reserve). Spawning a player between lives is not a
write; it needs the game's respawn and is not provided.

### The game's own functions: teleport, give, spawn

A host write of a position cannot move a player: the biped's physics puts
the body back at the next tick. So a move goes through the game
(`crates/extensions/agent/src/sim/calls.rs`), and its physics, cluster and vehicle
seat hear of it.

A game method answers in the tick observer, after the tick, where nothing
can call into the guest. So it queues a call and defers its answer
(`GameCtx::defer`, the executor's deferred answers: polled at each tick
boundary from the next, `TIMEOUT` after 30 ticks, held while paused). The
`agent-calls` feature (a `before` on `game_tick`, first;
`H2_FEATURES=-agent-calls` turns it off) finds the queue full at the start
of the next tick, makes the calls, then runs the tick itself, as our
skulls do. The answer comes after that tick. A snapshot is refused while
calls are queued.

With simulation unmounted, the frame boundary drains queued calls and
delivers answers without advancing the simulation. This works while the
game renders the editor view. A session pause alone keeps calls queued.

- **Teleport** (`sim.state.set` with `pos`, `yaw`/`pitch` or `facing`) is
  HaloScript `object_teleport`'s body (`0x29ffb0`) for a player's unit,
  with our position in place of a cutscene flag's. The position goes to
  the co-op placement `PLAYER_PLACE_NEAR` (`0x14e970`; EBX the player, ESI
  the point, anchor -1, as `0x2a01ec` calls it), which takes the unit out
  of a vehicle (`0xe68c0` action `0x1e`) and places it through `0x14e200` a
  little above the point. The placement searches for room near the point
  (`0xc5460`) and refuses one outside the level's rooms. It also refuses a
  unit whose bound centre (`+0x30`) lands in a BSP switch volume
  (`scnr +0x130`) leaving the loaded BSP (`[0x4686c4]`; `0x14e61c` over
  `0x11c470`). On either refusal `0x14ee20` takes the unit from the player
  as a co-op player waits to respawn: player `+0x30` and players globals
  `+0xac` keep it, `0x14cad0` sets no unit, globals `+4`/`+5` are
  cleared, and the unit is deactivated (`0xb7300`) and hidden.

  | Refusal | What the teleport does (`sim::calls::place_near`) |
  |---|---|
  | point in a switch volume out of the loaded BSP | refused before the call, nothing changed: the volume tested at the bound centre the unit would have, the error names the volume (its script name when a script names it), both BSPs and `sim.bsp.switch {"bsp":<to>}` |
  | any other refusal | the unit given back as the player's spawn gives back a waiting unit (`0x14f3ab..0x14f463`): `object_set_position` (`0xb75a0`) with its own position, forward and up, `object_set_hidden(unit, 0)` (`0xb9c60`), `object_activate` (`0xb7290`, EDI the unit), then `0x14cad0`; player `+0x30` and globals `+4`, `+5`, `+0xac` written back. The error says why (`no room` or the volume) and `the unit is back where it was` |

  `exact: true` instead puts
  the unit at the point with `object_set_position` (`0xb75a0`; EAX the
  point, no orientation, the unit), no search, the unit left in a vehicle
  it rides and falling from there unless held (the `noclip` cheat). The facing: the unit's desired facing, aiming and
  looking vectors (`+0x150`, `+0x15c`, `+0x180`, as `0x2a019e..0x2a01d9`
  writes them), a local player's view (`0x1874b0`: yaw and pitch into the
  player controls, `[0x4ed284] + 0x14 + 0x94 * user`, `+0x10`, `+0x14`),
  then `object_set_position` (`0xb75a0`) with no position for the
  orientation. A seated unit's facing is left (its seat's); the answer says
  so. Other fields of the same call are written at once. The answer:
  `wrote` (with `pos`, `facing`) and `teleport` (`pos` and `body_forward`
  where the game put it, `faced`, `unit`). `yaw` is degrees about +z from
  +x and `pitch` degrees up (-89 to 89), as `world.query` reports them; or
  `facing: [x,y,z]` (also taken as `forward`, `world.query`'s name for it),
  so a check can turn the player to face what a query found.
- **`sim.give`** gives a weapon as a starting profile does (`0xcce78`) and
  as an AI's equipment does (`0x1e05c8`): `placement_data_new` (`0xb7930`,
  owner the unit), `object_new` (`0xb7b40`), then `unit_add_weapon`
  (`0xcd0c0`, stdcall `(unit, weapon, mode)`), deleting the weapon
  (`0xb8540`) if the unit refuses it. Default mode 2: the unit's weapon
  slots are emptied first (`0xccff0`) and it readies the new one. `keep:
  true` is mode 1, the starting profile's: added, held only if the unit's
  own weapon choice (`0xcdeb0`) picks it. `ammo` writes the new weapon's
  first magazine once it is made. The tag is a datum or a name with `/` or
  `\` (names come from the loaded map's name table, a store level's image
  included, as `edit.tags` lists them: `h2 agent
  edit tags weap`). A bare name is looked for among `weap` tags only, since
  a weapon shares its name with its model, render model, collision and
  animations (`hlmt mode coll jmad`); `group:name` or `name.group` gives
  the group outright. The answer: `weapon` (`tag`, `group`, `name`),
  `object`, `mode`, `held`.
- **`sim.spawn`** makes an object as the netgame equipment spawn does
  (`0x15ab94..0x15abe6`): `placement_data_new` with no owner, the position
  at placement `+0x1c`, forward and up at `+0x28`/`+0x34`, then
  `object_new`. A distributed host with the
  [creature probe](../../live/actor-net/ai-networking.md#creature-slot-probe) enrolls a
  new creature after allocation. Any object group `object_new` knows (`bipd vehi weap eqip
  garb proj scen mach ctrl lifi ssce bloc crea`). A bare name is looked for
  among those groups; if it names tags in more than one, the answer asks for
  the group (`vehi:<tag name>`). The answer: `object`, `pos` (where it was
  made), `tag`.

- **`sim.bsp.switch {bsp}`** switches the structure BSP as HaloScript
  `switch_bsp` does (`0x2a9580`), so a teleport can reach a campaign
  level's later BSP (a teleport into a BSP that is not loaded is
  refused). It is not a queued guest call: the method runs the script's
  own body (`engine::hs_runtime::request_bsp_switch`, over
  `sim_script::natives::game`'s `switch_bsp`), which stores the request
  (`0x547f78`) and the pending byte (`0x547f73`) and, in the campaign,
  sends `bsp_switch_notice`. The game loads the BSP at its own next
  switch point (`BSP_SWITCH`, `0x11c1b0`); the answer is deferred until
  the loaded BSP (`0x4686c4`) and the active one (game globals `+2`)
  are `bsp`, `TIMEOUT` after 300 ticks. The answer: `{from, to, bsp}`
  (`bsp` the index read back). An index at or past the scenario's BSP
  count (`scnr +0x210`), or not a `u16`, is `INVALID_PARAMS`. The BSP
  asked for being the loaded one answers at once with `{from, to}` equal
  (and, as the script does, cancels a pending switch). With `queue: true` the answer
  comes once the request is stored, `{from, to, queued: true}`, so a
  caller's connection is not held through the load (Studio's Rendered
  BSP, [bsp-editing.md](../../apps/studio/bsp-editing.md#the-rendered-bsp));
  `sim.bsps` reads the request as `pending` until the game services it,
  and the status's `at.bsp` reads the BSP after. The current BSP
  is already read: the stamp's `at.bsp` on every result, and `edit.map`'s
  `bsp`; there is no separate read.

All four are host writes: refused in a co-op session or on a multiplayer
client, and only at a tick boundary, as `sim.state.set`.

### `sim.unit.enter`: seat a unit in a vehicle

`sim.unit.enter {unit, vehicle, seat?}` seats a unit as the script call
`unit_enter_vehicle` does: the guest's seat entry (`UNIT_ENTER_VEHICLE`,
`0x11ade0`) with the vehicle in EBX and the unit and the seat label on the
stack (`Call::UnitEnter` in `crates/extensions/agent/src/sim/calls.rs`,
`Sim::unit_enter`). The Studio stage's `seat` and `drive` actions wait for
this method.

- **`unit`** is `player.<n>` (that player's unit) or a unit spelled as
  `world.object` spells it (`actor.12340000`). **`vehicle`** is
  `vehicle.<8 hex digits>`.
- **`seat`** is the seat's label in the vehicle tag (`warthog_d` for a
  Warthog's driver), a string ID the loaded map names. Without it the
  vehicle's first seat is used, which is the driver's.
- The routine answers nothing and seats no one when the seat is taken or
  the unit's animation graph has no mode for the label, so the call checks
  the unit's parent afterwards. The answer is `{unit, vehicle, seat,
  session}` (handles in hex), or `UNAVAILABLE` with the reason when the
  unit or vehicle is gone, the vehicle has no seats, or no one was seated.
- A host write: refused in a co-op session or on a multiplayer client
  (`INVALID_REQUEST`), as `sim.give`. A seat the map has no string ID for,
  a vehicle id that is not a vehicle, a bad id or an unknown field is
  `INVALID_PARAMS`.

```sh
h2 agent sim.objects '{"kinds":["vehi"]}'            # the vehicle's id
h2 agent sim.unit.enter '{"unit":"player.0","vehicle":"vehicle.12340000"}'
h2 agent sim.unit.enter '{"unit":"player.0","vehicle":"vehicle.12340000","seat":"warthog_p"}'
```

### `sim.vehicle.seats`

`sim.vehicle.seats {"vehicle":"vehicle.12340000"}` reads the named live
vehicle's definition at the tick boundary. It returns
`{at, vehicle, mobility, seats: [{index, role, label, players}]}`
in tag order.
The vehicle tag's drive kind supplies `mobility`: `ground` for treads or
wheels, `hover`, `flying` for planes and fliers, `water` for boats and
`stationary` for turrets. An unknown drive kind gives null. The role is
`driver`, `gunner`, `passenger` or `boarding` from the seat flags and
vehicle type; a boarding seat takes a unit only while someone sits in the
seat it boards. `players` is false for a seat the tag closes to players,
such as the four riders' places on a Scorpion.
Pass the label as `seat` to `sim.unit.enter`. A null label means the
loaded level cannot resolve a unique name for the seat's string ID.
The read works at any distance, even with no player unit.

### `sim.vehicle.unload`

`sim.vehicle.unload {"vehicle":"vehicle.12340000"}` asks the host to
unload all seats through `VEHICLE_UNLOAD`. The host checks the vehicle
handle and type again when the call executes. Co-op sessions refuse
the operation.

The reply includes `session`, the hexadecimal `vehicle`
handle and `accepted`, the number of exit requests the game accepted.

An exit animation can take several ticks. Check each occupant's
`parent` in `sim.objects` to confirm release.

### AI squads: `sim.ai.squads` and `sim.ai.place`

`sim.ai.squads` lists the loaded scenario's squads (scenario `+0x160`, `0x74`
each): `index`, `name`, `team` (`+0x24`), `character` (the palette row at
`+0x36`, -1 for none, with its `char` tag's `character_tag` datum and
`character_name` where the host names tags), `starts` (the starting
locations, `+0x48`) and `actors` (its live AI units,
`sim_state::visit_ai_units`). Code: `crates/extensions/agent/src/sim/ai.rs`.

`sim.ai.place {squad, count, pos, spread?, team?}` places actors of one
squad (its `index` or `name`) through the game's own squad placement, at
the next tick, for stress tests and for fights to look down on with
`profile.view`. `count` (1 to 64) points spread evenly over a disc of
radius `spread` (default 8 world units) around `pos`, at `pos`'s height.
For each point the squad's starting location `i % starts` is moved there,
in the world frame (reference frame -1), and `AI_SQUAD_PLACE`
(`0x201520`) places one actor at that location, forced past its
availability check, spawn flag 1, as the counted `ai_place` passes. The
starting locations are put back afterwards, so the level's own
`ai_place` of the squad places as authored. The actor has the squad's
character, zone and vehicle; a squad whose starting locations seat a
vehicle brings it. `team` then goes through `AI_SET_TEAM` (`0x275b60`)
for the whole squad. The answer: `squad`, `name`, `asked`, `placed`
(the squad's actors gained), `actors` (its live actors now), `team`.

A squad the scenario lacks is `GONE`; a count outside 1 to 64, a
non-finite `pos` or a negative `spread` is `INVALID_PARAMS`, as is a
squad with no starting location. A placement that adds no actor (the AI
off, the actor or object pool full, the character not loaded) is
`UNAVAILABLE`. It is a host write, as `sim.spawn`.

```sh
h2 agent sim.ai.squads
h2 agent sim.ai.place '{"squad":"flood_ambush","count":16,"pos":[-120,0,-188],"spread":20}'
```

```sh
h2 agent sim set player.0 'pos=[36.7,-80.8,1.7]' yaw=90 pitch=-10
h2 agent query '{"kind":["player"],"fields":["pos","forward","yaw","pitch"]}'
h2 agent sim give player.0 <weap tag name> reserve=108
h2 agent sim spawn <vehi tag name> 'pos=[40,-80,2]' yaw=180
```

### Object edits

The first authorized object edit or `map.reload` adopts the game for
editing and installs its lifecycle observers. Starting the agent,
listing methods and pairing with the game leave the ordinary hooks in
place. The host needs the agent tick and guest-call features. Film
recording and playback, or a boot configured to record or replay input,
exclude these object edits.

These methods share the tick and session checks of `sim.state.set` and
the peer-count confirmation of `edit.batch` (`confirm_peers` on a System
Link host with other machines). An unknown multiplayer peer count, a Live
matchmade game or a Live game another console hosts refuses the request
before queueing (a Live custom game this console hosts is a host like a
System Link one). Send the
`epoch` from `edit.map` to pin a request to that edit session. At dispatch
and again on the game thread before the engine call, a stale `epoch`
returns `INVALID_REQUEST` with “the map epoch changed”, as for a tag
edit. The hook also checks the cache identity, current session and peer
count. A timed-out request loses its place in the queue.
Object ids use the salted spelling from `world.object`. The hook checks
the id at execution, so a removed object or reused slot returns
`GONE`. Code: `crates/extensions/agent/src/sim/edits.rs` and
`crates/extensions/agent/src/sim/calls.rs`.

| Method | Params | Result after the tick |
|---|---|---|
| `world.object.set` | `{id, pos?, forward?, up?, epoch?, confirm_peers?}` | `{at, object}` with the moved object's id |
| `world.object.delete` | `{id, epoch?, confirm_peers?}` | `{at, deleted}` with the deleted id |
| `world.object.respawn` | `{id, epoch?, confirm_peers?}`, `{placement: {block, index}, epoch?, confirm_peers?}` or `{definition, epoch?, confirm_peers?}` | `{at, old, object, linked}` with the old id (null for an empty placement) and the new id; for a definition, `{at, definition, respawned, skipped, engine_made}` |

- **Respawn by definition.** `definition` is a tag datum handle in hex.
  Every placement of the loaded scenario whose palette entry names it and
  that a live object occupies is remade by the sequence of "Linked
  creation" below (`crates/extensions/agent/src/sim/calls/placement/definition.rs`):
  the replacement first, with the placement index written into the
  placement data, then the old object's deletion. `respawned` lists each
  as `{placement: {block, index}, old, object, linked}`. A placement the
  engine path cannot remake (held or attached occupant, a named or flagged
  record, extra creation fields) or that no live object occupies is listed
  in `skipped` with `{placement, why}` and left to its next creation. A
  live object of the definition that no placement made is listed by id in
  `engine_made` and not touched.
- **Set** passes the position pointer in EAX, forward in ECX and up in
  EDX to `OBJECT_SET_POSITION` (`0xb75a0`), with `(datum, 0, 0)` on the
  stack. The projectile step loads all three registers before its call
  to `OBJECT_SET_TRANSFORM`. [The step's call](../../../crates/engine/sim-objects/src/projectile_step.rs#L205),
  [register setup and call](../../../crates/engine/sim-bridge/src/sim_projectile/step.rs#L463).
  The orientation-only teleport uses a null position.
  A position-only move leaves the orientation pointers null. A partial
  turn reads the missing axis from the body and requires the resulting
  axes to be perpendicular unit vectors.
- **Delete** calls `OBJECT_DELETE` (`0xb8540`) with the datum, as the
  starting-profile weapon refusal does in `sim.give`.
- **Respawn** reads the entry's palette index, salted definition tag,
  position and yaw/pitch/roll. It prepares and creates the replacement
  with the ownerless `placement_data_new` and `object_new` sequence of
  `sim.spawn`. Only then does it delete the old occupant. A creation
  refusal leaves the old object in the game. The method accepts unnamed
  records with zero placement flags, default scale and no type-specific fields. The header every
  placement has (its ID, object type, source and editor folder) is no such field, and a device's
  groups are none at -1 (`placement::has_extra_fields`). Other creation fields return `REFUSED`
  before deletion. The preview has `linked: false`.
  The host keeps the preview's salted id and placement in memory. Another
  respawn replaces it, including when addressed by the returned id. A
  fresh multiplayer activation or a change of scenario clears the records.
  A campaign checkpoint can restore an older preview on the same map.
  The host keeps its placement history and refuses snapshots until the
  scenario changes.
  A held weapon or equipment item is absent from the world-object view,
  so its salted id returns `GONE`. Selecting a placement with a held
  or attached occupant returns `REFUSED`. Multiple occupants and previews
  that cannot be identified after a checkpoint also return `REFUSED`.
  Supported blocks are
  `scenery`, `vehicles`, `weapons`, `equipment`, `machines`, `controls`,
  `crates` and `creatures`. Unsupported blocks return `REFUSED` before deletion.
  The placement and palette offsets and record stride come from
  `tags::object::OBJECT_TYPES`. The entry fields and palette stride follow
  `crates/tools/scenario-core/src/layout.rs`. The guest reads are in
  `crates/extensions/agent/src/sim/calls/placement.rs`.
  The placement builder's index flow is known. Calling it with a full
  scenario record requires its register and stack conventions.
  [Placement index evidence](../../live/live-telemetry/live-telemetry.md)

### Placement edits

`world.placement.edit` is one transaction on one scenario placement block,
at one tick boundary. The editor computes it from its document diff, so an
add, a remove and their undos are the same call (design:
[realtime-edits.md](../../apps/studio/realtime-edits.md), "Placements"). It takes the
session, epoch, identity and `confirm_peers` checks of
[Object edits](#object-edits). Code:
`crates/extensions/agent/src/sim/calls/placement/edit.rs`; wire types in
`crates/extensions/agent-proto/src/sim/edits.rs`.

| Param | Meaning |
|---|---|
| `block` | A `placement::BLOCKS` name (`scenery`, `vehicles`, `weapons`, `equipment`, `machines`, `controls`, `crates`, `creatures`), or `sound_scenery`, `starting_locations`, `netgame_flags`, `netgame_equipment`, `starting_equipment` |
| `was_count`, `count` | The root count the edit started from and the count after it |
| `records` | `[{index, bytes, was?}]`: the record at `index` of the new numbering, exactly one stride in hex. `was` is the slot's current bytes in hex, or `{hash}`, their FNV-1a 64 as 16 hex digits |
| `names` | `[{name, placement}]`: point scenario object name `name` at `placement` (-1: none); object blocks only |
| `delete` | `[index]` in the old numbering: delete the live objects of these entries |
| `relink` | `[{from, to}]`: give the live objects of old entry `from` the placement index `to` |
| `create` | `[index]` in the new numbering: make an object for the entry; object blocks only |

The result is `{at, count, capacity, moved?, deleted, relinked, created}`,
where `deleted` and `relinked` are object ids and `created` is
`[{index, object?, linked, created, why?}]`. `moved` is `{address,
capacity}` when the block grew into the edit arena.

- **Order.** The host checks everything first: the block's root count
  equals `was_count`, each record's `was` equals the slot's bytes, each name
  exists and is of the block's type, and no object to delete or relink is
  held or attached. A count that disagrees or a stale record answers
  `MISMATCH` (`data.count`, or `data.records: [{index}]`) with nothing
  changed. Then it deletes the occupants of `delete`, rewrites the placement
  index of the occupants of `relink`, writes the records, the name
  repoints and the count, and creates the objects of `create`. A respawn
  preview of a deleted entry is deleted with it, and one of a relinked entry
  follows it.
- **Room.** A block holds as many records as the map loaded it with, or
  the capacity of the edit arena extent it moved to
  ([Block moves](agent-api-edit.md#block-moves)). The host records the loaded count at the
  block's first edit of a map activation. A removed entry's slot stays in
  the block, so an add after a remove reuses it. A `count` past the room
  moves the block into the arena with twice the room (at least `count`,
  at most the per-type limit): the extent is allocated before anything is
  written, the records and the dead tail are copied into it, and the root
  is repointed with the records and the count. An extent the block left
  is freed. A full arena, or a game without one, answers `REFUSED` with
  `data.need` (entries) and `data.capacity`, and from a full arena also
  `data.need_bytes` and `data.largest_free`; nothing is written.
  `count` past the block's per-type limit (`map::scenario_layout`)
  answers `REFUSED` with `data.limit`.
- **Linked creation.** An object is made by the placement-data and
  `object_new` sequence of `world.object.respawn`, with the entry's
  placement index written into the placement data at `+0x10` before the
  call, so the object carries its placement as a loaded one does.
  `linked` is read back from the made object. The honoured record is the
  one respawn honours: an unnamed entry with zero placement flags, default
  scale and no type-specific fields. Any other record is written and its
  index comes back `created: false` with the reason; it shows after a
  reload.
- **Blocks the engine walks itself.** Starting locations, netgame
  equipment, netgame flags and starting equipment take records and a count
  only; `create`, `delete`, `relink` and `names` are invalid for them.
- **Count changes with other people.** A transaction that changes the count
  is refused when the session is a System Link host with other people in
  it: a client checks the placement index of a network object creation
  against its own count. Phantom bots do not count. Each is a machine with
  one player in the session's peer count, so the people are the session's
  peers less the host and the phantoms that have joined
  (`Bots::joined_phantoms`). The refusal's `data` carries `people`, `peers`
  and `phantoms`. A transaction that leaves the count alone (a move, a
  relink) is not refused for peers. A Live custom game this console hosts
  follows the same rule. Matchmaking, a client and an unreadable Live session
  are refused before any method runs, by the Live edit check
  (`agent_glue::live_edit_refusal`, installed with `Agent::set_live_edit_probe`);
  without that probe every Live game is refused.
- **Not reverted by `edit.revert`.** Objects were made and deleted: the
  editor sends the inverse transaction.

### Placement fill

`world.placement.fill {epoch?, confirm_peers?}` makes an object for every
scenario placement and netgame equipment entry that has none, at one tick
boundary, with the session, epoch, identity and `confirm_peers` checks of
[Object edits](#object-edits). A game held at tick 0 (Studio's game at
rest, `sim.mount {mounted: false}`) has the objects the activation pass
(`0xd5560`, called by `GAME_ACTIVATE`) accepts; a multiplayer map's vehicles
and weapons come from the netgame equipment spawner on the first update,
which it never runs. Code: `crates/extensions/agent/src/sim/calls/placement/fill.rs`.

- **Placements** of `scenery`, `vehicles`, `equipment`, `weapons`,
  `machines`, `controls`, `crates` and `creatures`: an index with no live
  object (a held or attached one counts) is made by the linked creation of
  [Placement edits](#placement-edits). A record that path cannot honour
  (named, flagged, extra fields) is counted as skipped, with its reason.
- **Netgame equipment**: an entry whose state (`G+0xc9c+8*index`) names no
  live object and whose record names an item gets the engine's own spawner,
  `NETGAME_ITEM_SPAWN` (`0x15aad0 (state, index)`), which stores the handle
  in the state and the index in the object's byte `+0xaf`; the first
  mounted tick finds the entry occupied and spawns nothing more.
- **Idempotent**: an occupied entry is never touched, so a second call
  creates nothing.

The result is `{created, blocks}`, `blocks` keyed by block name (and
`netgame_equipment`), each `{count, occupied, created, skipped,
skipped_named}`, `skipped_named` the first eight `{index, why}`. Tests:
`sim::calls::tests::fill`.

### Phantom backend

`boot::sim_bots::SimBots` implements `agent::sim::bots::Bots` over the
process-wide phantom registry. It places a player through
`bots::phantom::add(identity, team, source)` using a
`bots::pad_source::PadSource`. The bots feature must be enabled; a light
host also needs `--host-bots` to accept simulated players. A script source
uses the same `input::backend::remote::Remote` step queue as `input.pad`;
phantom gather samples it once per game tick. A recording supplies
successful reads of the input log's first pad. A brain supplies its own
pad. `sim.player.remove` removes players created through
`sim.player.add`. Phantoms join multiplayer games this console hosts; in a
level-boot `h2 serve` session, drive the existing player with `input.pad`,
`sim.state.set` or `sim.give`.

### Live

Sim never talks to a Live server and never makes accounts or sessions. A
phantom needs `identity: {xuid, gamertag}`, and the only place to get one
is the local embedded server (`h2 play --live-local`,
`live_server::start_embedded`), which issues bot identities and accepts
`bot: true` only for xuids it issued. Never point a sim run at the public
Live server.
