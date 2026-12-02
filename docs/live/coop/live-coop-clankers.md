# Co-op Clankers: a squad of them in the campaign (design; the brain slice built on tests)

A co-op campaign hosted by one person, filled out with Clankers: up to
15 of them (the owner's ask, 2026-12-02), who **assist** — fight
alongside, have a personality, do not clear the level for the player,
do not crowd them, and do not take the good pickups — and each coop
player is a **slightly unique character**: the two heroes and the
Sangheili armours, as Halo 3's Chief / Arbiter / Elites were.

This page is the design. Built on tests: the Clanker brain's co-op mode
([section 4](#4-the-assist-brain-built-on-tests)), the roster module
([section 3](#3-characters-the-roster-design-decided)) and the session
seating lift ([section 2](#2-seating-fifteen-phantoms-in-a-synchronous-session)).
Everything else is staged ([section 6](#6-staged-plan)). Evidence labels
as [live-coop.md](live-coop.md) and [bots.md](../bots/bots.md) use them.

## 1. What exists already

- **Co-op over Live works** on the retail synchronous path, and more
  than two players is built: `coop.max_players` (2 to 16) lifts the
  session, lobby and join limits ([live-coop-join.md](live-coop-join.md)
  section 13), and the `coop-players` feature gives players 3 to 16
  spawn spots, gathers, respawn anchors and checkpoint votes — on every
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
the synchronous path — options mode 1, world mode 2, protocol 1, no
class gate, this console the host — `session::coop_lobby` the campaign's
pregame lobby before the start, `Phantoms::tick` tries them before the
multiplayer pair, and `owned_session` keeps phantoms in a synchronous
session only while it is a co-op one. `MACHINE_IN_GAME` is already
answered for phantoms unconditionally, and `session::unwait_phantoms`
already covers world mode 2, so the spawn pass and the server's start
wait needed no change.

### The pad in a synchronous world (traced)

A phantom's action in multiplayer is sampled when the **distributed**
server gathers its slot (`0x84990`); only slot mode 4 is answered. On
the synchronous server that gather is not the path — the slots
themselves say so:

- `0x694c0` (the slot maker), game mode 3 (synchronous server): a
  player with a local user gets slot mode 0, a remote player slot mode
  **3** — the mode whose slots `0x6a81c` fills with arriving client
  actions. [traced, 2026-12-03]
- `0x847d0` (the action store): slot mode 1 or 2 stores direct
  (`0x848a7`, the authoritative path); any other mode — 3 and 4 — takes
  the remote path, the quantize-and-store through the builder at
  `0x86f90`. A phantom's mode-3 slot takes the same path a remote
  client's arriving action does. [traced, 2026-12-03]
- So the supply is a **push**, not a gather answer: per tick the host
  runs the pair it runs for its own local users on the synchronous
  server — `0x6a3b0(world, machine id, user)` then `0x847d0(slot,
  action)`, the §5.1 write-up's pair — with the phantom's machine id.
  The distributed gather and today's `Phantoms::slot_action` hook are
  simply not involved in world 2.

Still a game run: that the pushed action reaches the synchronous update
every console applies (the build at `0x138db0` walks the world's
players by mask), and that nothing else polls a phantom's slot
expecting a live view.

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

The owner's pick (2026-12-02): **heroes and armours only** — the two
heroes and the Sangheili armour variants, not the wider cast (no
Grunts, Jackals or named humans in the squad).

- **Player 1** keeps the level's own character — the person plays the
  level's hero.
- **Player 2** is the other hero beside them: the Arbiter on a Chief
  level, the Chief on an Arbiter's. The Chief's biped is on every map;
  the Arbiter's on all but 00a, 01a, 03a, 03b, 05a, 05b and 07b, where
  the ladder takes the armour variant instead.
- **Players 3 and up** cycle the Sangheili armours the map carries:
  the Elite (`elite`), the Ranger (`elite_ranger`), and the Heretic
  (`heretic`, on 04a and 04b) — each seat the next armour, around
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
   `coop-players` does.
3. A player on a non-stock body gets that species' first-person hands
   where the map has them, so a guest human on such a body keeps a
   correct view; a Clanker has no first-person view at all.
4. Every seat takes the roster — a second human is the Arbiter beside
   the Chief, not a second Chief.
5. Names to datums: the loaded game's tag index carries no tag names
   (retail drops them; `guest_layout::tags` reads group, datum,
   address, size), so the table holds each retail map's biped **datums**
   as the census read them — stable across every disc — and a map the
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
| formation | holds in a fan around the nearest human — its own seed's angle and distance from [`SCREEN`] (the Oddball escorts' fan, `zones::ball`) — not on top of them; an aggressive name ranges wider within the leash |
| the leash | outside `Traits::hold` of the anchor it walks back, so the engine's own gather (`coop-players`, teleport, gates) almost never has to fetch it |
| hurt | under its vitality floor it falls back toward the anchor, not away |
| free | inside formation it is free: it fights what it sees, takes ordinary working guns, roams within the leash |
| defers the human's kill | an enemy that is a human's nearest and within [`CLAIM`] of them, and not within [`MINE`] of the bot, is left to the human: no shot, throw or melee at it this tick — the margin widens with a peaceful name (`Traits::defer`), so a bot never finishes a fight the player is winning |
| leaves the cool shit | a **power** pickup (rating 4 and up) more than [`COURTESY`] nearer a human than the bot is theirs; working guns are always free to take — a bot that cannot shoot assists nobody |

Personality is the name's, unchanged: the nine traits seed from the
gamertag, temperament swings with events, and the co-op rules only
scale with them (hold radius and deference margin by aggression and
retreat, as Firefight's `Traits` do). Campaign AI is read through the
Firefight actor path (`read_actors`, all hostile); ally actors in a
co-op squad's level are dropped as Firefight drops its own.

Tests (`cargo xtask test -p bots`, `coop::tests`): the formation's fan
points and their distinctness per seed; the leash return and its hold;
the hurt fallback toward the anchor; defers a human's nearest within
CLAIM, not the bot's own within MINE, with the name's margin; leaves a
power pickup nearer a human, takes an ordinary one wherever it lies;
no context, no humans or no weights change nothing.

## 5. Not in this design

- **Vehicles in co-op**: the brain's vehicle layer
  ([bots-vehicles-firefight.md](../bots/bots-vehicles-firefight.md))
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
| 0 | **The assist brain** (section 4) — built | yes |
| 1 | **The roster module** (`coop_roster`, on the co-op arm beside `coop-players`): the per-level datum table, the seat ladder, the spawn window around `PLAYER_SPAWN` — built | yes, as `coop_players` is |
| 2 | **Seating**: the session lift (`coop_session`, `coop_lobby`, the tick phases) — built; the per-tick action push (§2's pair) and the glue that reads campaign AI into perception and sets the co-op context remain | the session lift is; the push needs the game run below |
| 3 | **The first game run**: three consoles or instances, one human and two Clankers through 01a and 05a; then the roster's bodies through one level each | no |
| 4 | Pace and upstream at 16, script handling for players 3+ (the stage-2 items of [live-coop-join.md](live-coop-join.md) 13.4), vehicle seat choice | partly |

## 7. What needs a game run

- The pushed action: a phantom seated in a campaign, its pad pushed
  per tick through the §2 pair — does it move? `h2 agent bots.stats`
  shows the pad sampled; a standing Clanker means the store or the
  update build refuses it, and the line to look for is the store's
  return at `0x847d0`.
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
