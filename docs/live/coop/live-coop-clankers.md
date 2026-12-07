# Co-op Clankers: a squad of them in the campaign (design; the brain slice built on tests)

A co-op campaign hosted by one person, filled out with Clankers: up to
15 of them (the owner's ask, 2026-12-02) who **assist**. They fight
alongside, have a personality, do not clear the level for the player,
do not crowd them, and do not take the good pickups. Each co-op player
is a **slightly unique character**: the two heroes and the Sangheili
armours, as Halo 3's Chief / Arbiter / Elites were.

This page is the design. Built on tests: the Clanker brain's co-op mode
([section 4](#4-the-assist-brain-built-on-tests)), the roster module
([section 3](#3-characters-the-roster-design-decided)), and the seating,
the pad's push and the campaign as the brains hold it
([section 2](#2-seating-fifteen-phantoms-in-a-synchronous-session)).
Nothing of it has run in a game: [section 7](#7-what-needs-a-game-run)
is what the first run answers. Evidence labels as
[live-coop.md](live-coop.md) and [bots.md](../bots/bots.md) use them.

## 1. What exists already

- **Co-op over Live works** on the retail synchronous path, and more
  than two players is built: `coop.max_players` (2 to 16) lifts the
  session, lobby and join limits ([live-coop-join.md](live-coop-join.md)
  section 13), and the `coop-players` feature gives players 3 to 16
  spawn spots, gathers, respawn anchors and checkpoint votes, on every
  console alike, reading only the game.
- **Clankers are phantom peers** ([bots.md](../bots/bots.md)): the host
  writes a machine, a session player and a configuration into the
  session from its own game thread; nothing goes on the wire. The brain
  is a pure per-tick function whose pad becomes a retail action in a
  private executor. A phantom peer's simulation slot is answered by the
  host (`Phantoms::slot_action`).
- **Firefight already fights AI**: the actor pool is read into
  perception, every actor is an enemy, ally actors are dropped
  (`firefight::read_actors`, `normalise`, `hostile`). Campaign AI goes
  through the same path.
- **A player's body is one byte**: player `+0x88` indexes the map
  globals' player representations (`matg+0x138`, four elements of
  `0xbc`; `0x14f040` reads it for the spawn, clamped to the last
  element). The rules engine already writes it around `PLAYER_SPAWN`
  for a team's body (`set_body`, `rules/world/body.rs`).

## 2. Seating: fifteen phantoms in a synchronous session

The phantom path seats in distributed multiplayer through four gates in
`crates/live/bots/src/phantom/session.rs`, each refusing a campaign:
the multiplayer options mode, world mode 4, protocol 2, session class 4.
None of the made-up peer, player or configuration writes are
distributed-specific; they are plain session memory writes. **Built**
(the session lift): `session::coop_session` takes a running campaign on
the synchronous path (options mode 1, world mode 2, protocol 1, no
class gate, this console the host), `session::coop_lobby` the campaign's
pregame lobby before the start, `Phantoms::tick` tries them before the
multiplayer pair, and `owned_session` keeps phantoms in a synchronous
session only while it is a co-op one. `MACHINE_IN_GAME` is already
answered for phantoms unconditionally, and `session::unwait_phantoms`
already covers world mode 2, so the spawn pass and the server's start
wait needed no change.

### The pad in a synchronous world (traced; the push built)

A phantom's action in multiplayer is sampled when the **distributed**
server gathers its slot (`0x84990`); only slot mode 4 is answered. On
the synchronous server nobody gathers: the slots themselves say so.
Read at `h2 disasm` on the owner's disc (2026-12-03; the jump table
through a dword read of the XBE, `disasm` not showing a table's
targets):

- **The slot maker `0x694c0`**, by its jump table at `0x69560` (game
  mode less one): a local game (mode 1) gives every slot 0; the
  synchronous client and server (2, 3) give a player with a local user
  slot 0 and a remote player slot **3**; the distributed client (4)
  gives 1 and 5; the distributed server (5) gives 0 and 4. So on both
  synchronous consoles a remote player's slot is mode 3.
- **The player-control preparation `0x1870a0(dt, ticks)`**, before a
  frame's ticks ([sim-rig.md](../../apps/boot/sim-rig.md)): each local
  user's control update writes a `0x5c` action, then
  `0x69040(mask, actions)` stores them, unless `[0x4cf772]` is set or
  there is no world.
- **`0x69040`**: on the synchronous client it sends the actions
  (message `0x28` through `0x85fc0`); otherwise, for each user in the
  mask, `0x6a3b0(world, &world.machine_id, user)` finds the slot and
  `0x847d0(slot, &actions[user])` stores in it.
- **`0x6a3b0`** takes any machine: it finds the machine's index by its
  6-byte id among the sixteen at `players_globals+0x30` (the mask at
  `+0x2c`), then the slot whose player has that machine index (`+0x1a`)
  and user (`+0x1c`). A phantom's peer is in that set.
- **`0x847d0`**: a slot of mode 1 or 2 is stored direct (`0x848a7`);
  any other is packed by the bit packer `0x86f90`, unpacked into
  `slot+0x2c` and stamped `slot+0x28` with `[0x510c54]+8`: the path a
  server's own players' actions take.
- **The receive landing `0x6a7f0(world, machine, mask, actions)`**,
  which the `0x28` handler `0x85f50` calls with the view's own machine:
  for each user in the mask, the slot by `0x6a3b0`; **a slot of mode 3
  only** takes its `0x5c` action raw at `+0x2c`, stamped `+0x28` with
  the game tick. That is how a real client's action reaches the
  synchronous server's world.
- The builder **does not wait** for a late action
  ([live-coop-live.md](live-coop-live.md) 15.2, hop 7), so a peer that
  never sends is only a slot to fill.

A phantom is a remote client that never sends: its action is landed as
`0x6a7f0` lands a client's, at the moment the people's own have been
stored. **Built**, `Phantoms::push_coop` (`phantom/action.rs`) behind
a hook on `PLAYER_CONTROL_PREPARE` (`bot_glue`): a `before` that runs
the original through the chain (a re-entry flag, as `coop-players`'
spawn does), then pushes.

The push takes every made phantom whose slot is mode 3, in slot order,
through `supply`, the one the distributed gather's `slot_action`
answers from. `supply` samples the pad (serial, or the batched
thinker's batch, which holds slots of the caller's mode), builds the
action with the retail builder, puts it through retail's check
`0x14d0a0`, stores it at `slot+0x2c` with the tick stamped at
`slot+0x28`, and notes it in the `bots.stats` `gather` view. The retail
check writes in a scratch block of the hook's own (`ACTION_SIZE`
bytes), where the gather has its `out` argument. A frame that runs no
tick asks again at the same tick and keeps what is there, and the
gather's gate still refuses a mode-3 slot.

### The campaign as the brains hold it (built)

- **The context.** The bots' frame hook (`bot_glue::coop_context`) sets
  `coop::set_context` every frame: a hosted co-op campaign gives
  `Context { humans, leash }`, the players whose machine is no
  phantom's and `coop_players::LEASH`; anything else clears it.
- **What a Clanker sees** (`Brain::observe_in_map`, beside Firefight's
  block): with a context the campaign's actors join the others through
  `firefight::read_actors`, the ones on a team the engine counts
  friendly to the players left out (`coop::read_enemies`: a squad of
  Marines beside the people is never a target), and every player is a
  teammate (`coop::normalise`). The actors are enemies whatever their
  team byte (`firefight::hostile`); the rest of the mind plays as in
  Slayer under the co-op plan (section 4).
- **The sight gate.** `guest::perception_into` reads a multiplayer game
  only: elsewhere the brain sees nothing and stands. A co-op campaign
  while the brains hold the context reads as one (the test
  `a_co_op_campaign_reads_like_a_multiplayer_game`: the same players,
  seen alike), and so does the same-tick reuse check `same_live_unit`.
  So does a campaign seat a brain plays alone (`coop::set_solo`,
  `player.bot` on `player.0`: [agent-api-sim.md](../../extensions/agent/agent-api-sim.md#playerbot-a-clanker-plays-the-players-seat)):
  that brain alone holds an empty context (`coop::context_for`), no
  people to assist, so it fights the actors and plays free.
  A Clanker in a campaign sees no vehicle
  (`vehicle::read::sight_in_game_into` reads multiplayer only), so it
  takes no seat until section 5's slice.
- **The engine's team relations.** `[0x4f55ec]` points at a block whose
  `+0xc4` is a bitset of 16 rows of 16 bits; `0xbfe60` tests one index
  of it. The AI asks `team * 16 + 1` (`0xd9cfe`; 190-odd references
  read the block, most of that shape) and the Assassins skull `0x10 +
  team` (`0xc6873`): team 1 is the players'. `coop::friendly` counts two
  teams friendly when either way round is set, and always a team with
  itself.

### Capacity and pace

Sixteen peer slots, `MAX_PHANTOMS` 15, `coop.max_players` up to 16 and
`clankers.count` 1 to 15 already line up: a host and fifteen Clankers.
The synchronous update carries all sixteen players whatever they are; a
game measures what that costs the host's upstream
([live-coop-join.md](live-coop-join.md) 13.5's ~44 KB/s guess).

## 3. Characters: the roster (design; decided)

Every campaign map's globals carry **four** player representation
slots, and only one is filled: element 0 the Master Chief on his
levels, element 1 the Arbiter (dervish) on his (04a, 04b, 06a, 06b,
08a, 08b); 2 and 3 are empty everywhere. The census, and each map's
bipeds, are in
[notes/2026-12-02-coop-roster-census.md](notes/2026-12-02-coop-roster-census.md).

The owner's pick (2026-12-02): **heroes and armours only**, the two
heroes and the Sangheili armour variants, not the wider cast (no
Grunts, Jackals or named humans in the squad).

- **Player 1** keeps the level's own character: the person plays the
  level's hero.
- **Player 2** is the other hero beside them: the Arbiter on a Chief
  level, the Chief on an Arbiter's. The Chief's biped is on every map;
  the Arbiter's on all but 00a, 01a, 03a, 03b, 05a, 05b and 07b, where
  the ladder takes the armour variant instead.
- **Players 3 and up** cycle the Sangheili armours the map carries:
  the Elite (`elite`), the Ranger (`elite_ranger`), and the Heretic
  (`heretic`, on 04a and 04b): each seat the next armour, around
  again, so a full squad of fifteen reads as a shield wall of
  helmets. On 01a, whose cast is the Chief and three Marines, every
  seat past the hero falls back to the Chief's own body.

Mechanism (no new engine code paths; all of it the `set_body` trick
with a scratch element):

1. A per-level roster table names, for seat order 0..15, a biped tag
   path present on that map ([the census](notes/2026-12-02-coop-roster-census.md)).
2. Before `PLAYER_SPAWN` for a player whose roster entry is not the
   level's stock one, the feature writes that biped's unit tagref into
   representation element 2 (empty on every map) and the player's
   `+0x88` to 2; after the spawn both go back, as `set_body` does. The
   spawn runs per player, so each player can use the same scratch
   element; every console does the same write on the same tick, as
   `coop-players` does. The window nests inside the rules' own
   `set_body` window on the same point, both inside `coop-players`'
   spawn (which answers and re-enters it): `coop-roster`'s `before` is
   ordered after `rules`' and its `after` before it, each putting back
   what it found, the inner first
   (`coop_roster::tests::the_window_sits_inside_the_rules_body_window`;
   a plan with the two unordered is refused).
3. A player on a non-stock body gets that species' first-person hands
   where the map has them, so a guest human on such a body keeps a
   correct view; a Clanker has no first-person view at all.
4. Every seat takes the roster: a second human is the Arbiter beside
   the Chief, not a second Chief.
5. Names to datums: the loaded game's tag index carries no tag names
   (retail drops them; `guest_layout::tags` reads group, datum,
   address, size), so the table holds each retail map's biped **datums**
   as the census read them, stable across every disc, and a map the
   table does not know (a conversion, a mod) falls back to the stock
   bodies. The general path, resolving the roster's handful of names
   when the map loads, is a later slice on the same interface.

What must be true for a body to be in a roster table, and is a game-run
question: the biped holds every weapon a player can carry, enters every
vehicle seat, and the campaign AI targets it as a player (the engine
targets by team, not species, as multiplayer's Spartan and Elite
bodies already prove inside `set_body`).

## 4. The assist brain (built on tests)

A new mode beside Firefight's in the Clankers' mind
(`crates/live/bots/src/coop.rs`; `Mind::set_coop`), outranked only by
an outside order, as Firefight's is. Its rule, from the owner's words:
assist me, don't do it for me, don't stand on me, don't steal the cool
shit.

The co-op [`Context`] carries the player slots that are people and the
gather leash (`coop_players::LEASH`, 8 units). From it:

| rule | what the bot does |
|---|---|
| formation | holds in a fan around the nearest human, at its own seed's angle and distance from [`SCREEN`] (the Oddball escorts' fan, `zones::ball`), not on top of them; an aggressive name ranges wider within the leash |
| the leash | outside `Traits::hold` of the person it walks back (the leash at its widest, from 0.75 aggression up; 5.6 units to a wholly peaceful name), so the engine's own gather (`coop-players`, teleport, gates) almost never has to fetch it |
| hurt | under its vitality floor it falls back toward the anchor, not away |
| free | inside formation it is free: it fights what it sees, takes ordinary working guns, roams within the leash |
| defers the human's kill | an enemy that is a human's nearest and within [`CLAIM`] of them, and not within [`MINE`] of the bot, is left to the human while the bot is farther from it than they are by [`Traits::defer`]: no shot, throw or melee at it that tick, so a bot never finishes a fight the player is winning; that distance grows with the name's aggression, a peaceful Clanker standing down from near and an aggressive one only from far |
| leaves the cool shit | a **power** pickup (rating 4 and up) more than [`COURTESY`] nearer a human than the bot is theirs; working guns are always free to take: a bot that cannot shoot assists nobody |

Personality is the name's, unchanged: the nine traits seed from the
gamertag, temperament swings with events, and the co-op rules only
scale with them (hold radius and deference margin by aggression and
retreat, as Firefight's `Traits` do). The campaign's AI reaches the
brain as section 2 says: every actor an enemy but the players' friends.

Tests (`cargo xtask test -p bots`, `coop::tests`): the formation's fan
points and their distinctness per seed; the leash return and its hold;
the hurt fallback toward the anchor; defers a human's nearest within
CLAIM, not the bot's own within MINE, with the name's margin; leaves a
power pickup nearer a human, takes an ordinary one wherever it lies;
no context, no humans or no weights change nothing; the engine's team
relations either way round and a team with itself; the actors read with
the players' friends left out; every player a teammate; the context as
the game side set it. The push (`phantom::session::tests::buttons`): a
co-op host's push stores the action in the mode-3 slot stamped with the
tick, keeps it on a repeated call and builds again next tick, with the
gather's gate refusing that slot; a distributed game's slots are not
pushed.

## 5. Not in this design

- **Vehicles in co-op**: a Clanker in a campaign sees no vehicle at all
  (section 2, the sight gate), so it takes none. The brain's vehicle
  layer ([bots-vehicles-firefight.md](../bots/bots-vehicles-firefight.md))
  seats and drives already; co-op seat choice (gunner beside the
  human, never the wheel) is a later slice on top of the same context.
- **Scripted co-op orders**: a rules script's `bot_goal_hold` and
  friends already outrank the co-op plan, so a custom campaign can
  stage its Clankers without new code; nothing here competes with it.
- **Difficulty**: a Clanker never multiplies damage
  ([bots.md](../bots/bots.md) section 1); the campaign's own
  difficulty scaling does the enemy side.

## 6. Staged plan

| # | what | testable without a game |
|---|---|---|
| 0 | **The assist brain** (section 4), built | yes |
| 1 | **The roster module**, built (`coop_roster`, on the co-op arm beside `coop-players`): the per-level datum table, the seat ladder, the spawn window around `PLAYER_SPAWN` nested inside the rules' `set_body` window | yes, as `coop_players` is |
| 2 | **Seating and supply**, built: the session lift (`coop_session`, `coop_lobby`, the tick phases), the push after the player-control preparation, the campaign as the brains hold it (section 2), and `bots.add` admitted in a co-op campaign's lobby or game | yes: the phantom and the plan tests; whether a pushed action moves a Clanker is the game run below |
| 3 | **The first game run**: three consoles or instances, one human and two Clankers through 01a and 05a; then the roster's bodies through one level each | no |
| 4 | Pace and upstream at 16, script handling for players 3+ (the stage-2 items of [live-coop-join.md](live-coop-join.md) 13.4), vehicle seat choice | partly |

## 7. What needs a game run

- **Does a seated Clanker move?** `h2 agent bots.stats` names what
  stopped it if not: no `player` (not seated: the lobby lines say
  which gate), a `gather` whose `tick` stays put (the push is not
  called: the hook gate or the slot's mode is not 3), the outcome
  `round_closed` outside a cinematic (the engine state is not 1 in a
  campaign as the round gate reads it), `no_action` (the builder gave
  nothing: the `phantoms` log says why), `rejected` (retail's check
  `0x14d0a0` refused it).
- **The lobby.** `bots.add` in a co-op lobby this console hosts: do the
  Clankers appear as consoles of one player each, does Start Game then
  pass `coop_live`'s lifted check with `coop.max_players` at one plus
  the Clankers, and does the session-start window carry them through
  (`coop-probe: session start: campaign with N peers: showing the start
  1 peer until OPTIONS_NEW`)?
- **The team relations.** Do Clankers leave Marines alone and fight the
  Covenant? An actor's `Seen` team comes from its datum and the friends
  from the relations block; a Clanker shooting allies means the block
  or the players' team is not where the Assassins skull reads it in a
  campaign.
- **A friend's console in the same campaign** (join in progress,
  [live-coop-join.md](live-coop-join.md) 14): the Clankers' players on
  the client, their units moving with the host's, and no stall.
- **Vehicles.** A Clanker in a campaign sees none (section 5).
- **No nav data.** A campaign map's is read only when built by hand
  (`h2 bots nav <map>`; `autonav::map_use` gives a campaign
  `MapUse::LoadOnly`), so a first run's Clankers steer straight at their
  places and their enemies, around nothing. `h2 bots nav 01a_tutorial`
  before a run gives them the map.
- Fifteen Clankers' host-thread cost at 30 Hz (batched brains;
  [bots-phantom-runtime.md](../bots/phantoms/bots-phantom-runtime.md)
  5.3's under-0.1 ms per bot per tick says it fits) and the synchronous
  update's upstream at 16 players.
- The roster bodies: every weapon in a player's hands, every vehicle
  seat, AI targeting, the HUD's name over each; 05a and 05b with no
  dervish biped; 01a with the smallest cast.
- Whether a campaign biped takes a player's colours as the
  multiplayer ones do: with armours only, a full squad cycles three
  helmets, and per-player colours would keep repeats distinct.
- A Clanker's respawn (the co-op respawn anchors around the squad's
  middle), and the checkpoint rule with fifteen near players (up to 15
  `SAVE_SAFE` runs, [live-coop-join.md](live-coop-join.md) 13.5).
