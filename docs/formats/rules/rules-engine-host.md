# Rules engine: the host runtime

Status: part of [the rules engine](rules-engine.md); see there for status, decisions and the roadmap. This page: the VM inside the game, scoring, reload, live variants.

Code and evidence labels are those of the parent page and [docs-style.md](../../meta/docs-style.md).

## The host runtime

**Code**, tests only (`crates/extensions/game-rules/src/rules/`): `runtime`
holds one game's script and implements `rules::vm::Game` over guest
memory, `guest` the reads and engine calls behind the API entries (with
`roles` and `objectives`), `scoring` the answers that keep the carrier's
own scoring from running beside the script's, and `feature` the hooks. It follows Firefight's runtime
(`crates/extensions/game-rules/src/firefight/`, [firefight.md](../firefight/firefight.md#the-host-runtime)).
Boot installs the `rules` feature (`registration::register_core`), on
by default (`H2_FEATURES=-rules` turns it off), and its hooks are on
game-thread points only.

**At the game's start**, an observer after a successful `GAME_ACTIVATE`
(`0x18f000`) reads the active record's block (`G+0x13c+0x10c`) and engine
index (`+0x44`):

| Record | What runs |
|---|---|
| mode 2 | the blob whose SHA-256 starts with the record's 8-byte prefix: a compiled-in script (a port or an example of `rules::builtin`, compiled once at first use, `runtime::compiled_in`), else the game-variant store's (source `local`); nothing is fetched by hash, as a game variant carries its script (below) |
| mode 0 | nothing on the script index (the Forge lobby's record); on any other index a named error: the start's swap moves every record of a type with a built-in onto the script index naming it (`rules::record::move_onto_script_index`), so this record could not, and the game is blocked and ends at its first tick (`Runtime::unscripted`) |
| mode 1 | nothing from the record: it is on the script index (the start's swap moves it), and the Firefight feature starts the director's VM through `Runtime::start_firefight` (`rules::firefight::FirefightHost`) |
| any other | refused: "script mode `n` is unknown to this build" |

**A blob not on this machine.** A game variant carries its script: an
imported file, a Live preset (whose file holds its game type's IR) and
a ported save each put the blob in the store with the variant
([Live game variants in the game](#live-game-variants-in-the-game)), so
the runtime never fetches one by hash. A record whose prefix names no
built-in and no blob in the store is refused by name ("no built-in
script and no game variant on this machine has hash prefix ...",
`GameScripts::fetched`), as are the load's refusals below. A Live guest
needs no blob: the host runs the script, and the guest's runtime is
dropped at the authority check.

The blob is loaded (`verify::load`) and refused, by name, when its hash
does not start with the record's prefix or it needs an unsupported
operation. The physical record matters for operations that use a retail
object, such as returning a registered Oddball through its ball-return
routine. Role traits are available on every script. Then the start
gate checks the map's labels (`Runtime::gate`, `rules/census.rs`;
[rules-start-gate.md](rules-start-gate.md)), unless the run plays a film:
a map that lacks or breaks a label or tag the script needs blocks the
game (`Status::Blocked`, below), and no rules play, the carrier's
included. Last, a script is refused when it needs what this runtime does
not do yet (`runtime::host_refusal`): an event other than `init`,
`round_start`, `kill`, `quit`, `timer`, `tick`, `bounce`, `bounced`,
`touchdown`, `launch`, `grounded`, `spawn`, `death`, `enter`, `leave`,
`arrive`, `damage`, `pickup`, `drop`, `press` and `squad_dead`; a read other than the scores,
kills, deaths, `alive`, `team_of`, `lives`, `round_time_left`,
`is_objective`, `carrier_of`, the label reads (`label_number`,
`label_of`, `zone_id`, `object_team`), `inside`, `player_of`, `object_pos`, `object_vel`, `squad_alive`, `level_squad` and
`time_of_day`; an action other than `place_squad`, `drop_squad`, `spawn_squad`, `order_squad`, `hunt`, `erase_squad`, `score`, `end_round`, `next_round`, `set_lives`, `respawn`,
`role_traits`, `spawn_objective`, `reset_objective`, `delete`, the bot orders, the messages,
`sound_to`, `sound_to_team`, `sound_to_all`, `sound_at`, `music`, `music_stop`, `set_time_of_day`, `reset_time_of_day`, `say`, `announce`, `set_loadout`, `spawn_areas`, `spawn_near`, `set_checkpoint`, `title`, `play_cinematic`, `set_body`, `show_area`, `hide_area`, `show_marker`, `hide_marker`, `teleport`, `push`, `damage`, `move_to`, `stop`, `set_open`, `set_locked` and `set_position`; a variant field other than `team_play`, `score_limit`,
`time_limit`, `lives`, `time_of_day`, `day_night` and `day_length`, whose record offsets are not traced; a
`grant`; a script that calls `set_loadout` and names a weapon off the
multiplayer weapon list (`rules::weapons`), by the weapon's path; a script
that plays a sound while the host has no lookup of a sound tag by its
path, by the sound's path.
Then the VM starts with the record's option bits and the match seed
(["The match seed"](#the-match-seed)), `on init` runs, then the
first round's `on round_start` (that round's reset ran inside
`GAME_ACTIVATE`, before the start observer), and its state becomes the
`RULES` record. **A refused script is logged
("refused, the game plays the record engine's own rules: ...") and kept
with its reason for `rules.state`, and the game plays as the record's
own engine.** Nothing runs with a call stubbed out.

**A `uses` script** ([rules-variants.md](../variants/rules-variants.md#a-script-that-keeps-its-carriers-rules))
runs the built-in script of the type it uses under the variant's own
record. It passes the same prefix and policy checks; then the
runtime takes that built-in (`runtime::used_builtin`, the
compiled-in `rules::builtin::of_type` of `header.uses`) and every
later step is the built-in's: the host checks, the start gate, the VM,
`on init` and the `RULES` record. The VM reads the record's settings as
any script does, and starts with the built-in's default options (the
script has none, so the record's option bits are not read). The
`uses` script's name, hash and source stay with the running game
(`Running::carried`, `runtime::Carried`); everything else reports the
built-in: `rules.state` (`scoring: carrier`, the wire's word for a `uses` script) and `Runtime::hash` (the Live
session's script, which every build has built in). Its `requires` still turn their modes on, since those are read
from the record's script reference
(`rules::header::script_asks_superbounce`). A built-in this host cannot
run yet (`runtime::host_refusal`) is refused before the start gate, so a
map without the built-in's labels does not end the game; the reason
names both scripts ("Sun King uses the built-in
King of the Hill script, which this host cannot run yet: ..."), and the
game plays as a refused script's does. A type with no built-in is
refused as "`<name>` uses `<type>`, which has no built-in script". The
log line is the built-in's with `, for <name>
(<hash>) from <source>, which uses it` after it. Which community
variants run and which are refused is in
[rules-variants.md](../variants/rules-variants.md#a-script-that-keeps-its-carriers-rules).

**A blocked start.** `Status::Blocked` keeps the full hash and every
problem's text, which `rules.state` lists as `blocked`. No VM is made and
no record is set; `rules: blocked, the game does not start: ...` is
logged; the first tick boundary asks `GAME_ENGINE_AUTHORITATIVE` and, on
the authority, makes one `end_round` (`firefight::guest::end_game`), so
the game ends in its first tick. A machine that is not the authority goes
idle and ends nothing. In a Forge session (the lobby's mode is Forge,
`lobby_start::Mode::Forge`) the block refuses the script and does not end
the game. The block holds until the next start, and
`feature::blocked()` reads it for the lobby's verdict. An in-place
reload (`Runtime::swap`) is checked against the census the game started
with, and refused with the problems.

**Label reads.** `rules/census.rs` reads the loaded scenario's rows
(each block's count, the netgame flags' type and team at `scnr+0x118`,
the starting locations' team at `scnr+0x100`, the object names at
`scnr+0x48`) and builds the labelled
things with `forge_doc::labelled`: each flag with its type's built-in
label, each object the scenario names with that name in lowercase
(`rules::labels::of_name`), and what the session's Forge document
labels, which wins over a name. At a game's start a
session has no document (a Forge session loads its draft at its first
tick), so the host's things are the flags' built-in labels and the
objects' names, with two
additions. Each trigger volume the scenario names (`scnr+0x108`) is a
volume with that name in lowercase, unless another thing has it
(`census::volumes`); the game holds a string ID for the name, whose text
the host has from the map's file (`world/map_tags.rs`). And
a script that has a built-in map layout reads it as the
document ("Map layouts" below). The script
holds a labelled thing by a handle of our own, `0x4000_0000` with the
placement id (the block's number times 65,536 plus the final index): a
flag has no object datum. `objects labelled` visits the things with the
label (not starting locations); `o.number` is the label's number (0 when
none); `zone.label` is the script's label of that text; `zone.id` the
placement id; `o.team` a flag's team through its designator
(`E+0x10 + 2d`), or an objective record's `+4` on CTF and Assault, with
neutral as `none`.

**A placement's object.** Every other read or call finds the live object
made from the placement (`world::objects::live`: the object type and the
placement index of each object in the world), so `gate.position` and
`teleport(gate, ..)` reach a door by its name in the scenario, and an
event hands the script the handle, not the datum (`world::objects::named`),
so `o == gate` holds. A labelled object whose place is in a zone enters
and leaves it as a unit does (`Zones::objects_in`). A vehicle or crate
with no label of the script's enters nothing. A placement whose object is
gone, or that made none on this difficulty, reads as an object that is
gone.

**Squads.** `rules/world/squads.rs` brings out two kinds of squad through
Firefight's own routines (`firefight::guest`), whose director does not run
in a script's match:

| | The kit's | The level's own |
|---|---|---|
| Named by | `squad(n)`, a slot 0 to 15 | `level_squad("hall_elites")`, its name in the scenario |
| As a value | 0 to 15 | 16 to 31, numbered as the match's scripts first name them, and the same over a reload |
| Needs | the map's Firefight kit | the squad, with a starting location |
| Comes out by | `place_squad`, `drop_squad`: a class, a count and a place | `spawn_squad`: its characters, its Normal count and its starts, as the level has them |
| Its team | the kit's, or one no player is on | the level's, or one no player is on |
| `hunt` | the kit's order, and it knows of every player | it knows of every player |
| `order_squad`, `squad_alive`, `erase_squad`, `on squad_dead` | yes | yes |

| Moment | What the host does |
|---|---|
| start, reload | a script that uses the kit's squads needs a kit, and each class it names by its text; each squad and order of the level it names must be there: a map without blocks the start, and refuses the reload, by name |
| `spawn_squad(s)` | at the next boundary, the level's squad is placed by the engine's own `ai_place` routine. A character that could not drive an actor is refused first |
| `order_squad(s, order)` | the squad gets the scenario's order of that name (`AI_SET_ORDERS`), alive or before it comes out |
| `place_squad(s, class, n, label)` | at the next boundary, `n` actors stand on the ground around the label's thing (slot `s` takes the thing `s` modulo their count), facing its way, in the kit zone nearest it, on a team no player is on. The first one switches the match's AI on |
| `squad_alive(s)`, `on squad_dead(s)` | the slot's living actors, read at the tick's end; dead is told once, before `on tick`, and not for a squad the script removed |
| a new round | the last round's squads are removed before the new round's are placed |
| a reload | the squads stay, and the new program hears of them; one with no squads in it has them removed |
| the script stops | the next boundary removes them |
| more than 32 alive | the placement is refused in `rules.state`'s errors: the actor channel sends a client 32 (`actor_net::wire::MAX_ACTORS`) |

A map with any squad initialises its AI in a multiplayer game, which retail
leaves off (`firefight::runtime::initialises_ai`); it stays idle until the
first squad comes out.

Clients run no script. Each has every actor from the actor channel, and
one that joins in the middle has the whole set in its first key
(`crate::actor_net::host`).

Not run in a game: a level's own squad brought out in a match, one that
rides a vehicle, and one with a script of its own to run as it is placed.

**Drop ships.** `drop_squad` brings a squad in the ship the map's Firefight
kit parks (`ff_ship_phantom`, `ff_ship_pelican`), with Firefight's own ship
routines (`firefight::ship`) and the script's own trip
(`rules/world/drop_ships.rs`).

```text
 drop_squad   flies in     unloads    flies out    parked again
  |---------- 8 s --------|- 2 s -|---- 8 s ----|
  the squad is aboard     the squad, and those the ship had no seat for,
                          are on the ground
```

| Moment | What the host does |
|---|---|
| start, reload | a class whose kind of ship the map's kit does not park blocks the start, and refuses the reload, by name |
| `drop_squad(s, class, n, label)` | the ship is put 8 seconds out on the line to the label's thing, held in the air, and the squad seated in it. No ground under the thing, or nobody seated, is an error in `rules.state` and the ship is parked |
| each tick | the ship is put at its place on the way (`OBJECT_SET_TRANSFORM` with notify) |
| the ship is out | a squad for the same kind waits, up to 16, first come first served. `erase_squad` forgets one that waits |
| a new round, the script stops | a ship that is out is parked, and those that wait are forgotten |
| a reload | the trip goes on when the new program places squads, else the ship is parked |
| a snapshot of the match | refused while a ship is out |

A client flies nothing. It is sent the ship by the vehicle's entity and the
riders by theirs, so one that joins in the middle has the ship where it is.
Not run in a game: a second machine seeing the ship move (R3), the ship's
physics with riders aboard (R7), and the host leaving with a ship out, which
stays where it was. A film moved to a point where a ship was out leaves the
ship there until its next trip.

**Cinematics.** A cinematic is a script of the map, and every machine has
the map. The host sends the name and each machine plays its own
(`rules/world/cinematics.rs`, in the map's script VM, `engine::hs_runtime`).

```text
 host                               client
  play_cinematic("falls")
  cue: Cinematic(n)  ------------->  the n-th text of its own blob
  check, play "falls"                check, play "falls"
  the next round, or no script
  cue: Cinematic(none)  ---------->  stop "falls", play "falls_end"
  stop "falls", play "falls_end"
```

| Moment | What happens |
|---|---|
| `play_cinematic(name)` | each machine checks its own map and plays it from the top. One that is on is ended first |
| while it plays | the match goes on. The cinematic takes the camera and the players' input, and `cinematic_start` removes every shot in the air. A player can be hurt |
| its own end | the camera and the input come back |
| the next round, the script stops, a reload to a script that plays none | it is stopped, and its end script (`<name>_end`, the name cut to 27 characters) gives the camera back |
| the host leaves | it plays to its own end on each machine |
| a player joins | one that is on is not shown to them |

A refusal is an error of the call in `rules.state`, and the match goes on:
the map has no script of the name, it is no `static` script (it starts by
itself), it has no end script, or it reaches a builtin that does more than
show (`only_shows`: the camera, fades, sounds, effects, titles and the sun).
Each machine would make or move the thing on its own, and the players' worlds
would part. A client makes the same check, whatever the host says.

Not run in a game: whether a multiplayer map's script VM takes a script the
build adds, and how far apart two machines' pictures are when the cue is
late.

**Presses.** `on press` comes from `CONTROL_PRESS` (`0x107840`), which the
host runs for its own players' presses and for the device event a client
sends, so each press is told once, with the player whose unit made it.

**Map layouts.** A built-in layout is a labels-only Forge document
(`Tier::Variant`: label ops on base entries and nothing else), one per
script and map in `crates/formats/rules/src/builtin/layouts/<script>/<map>.json`
(`rules::builtin::layout(script, map)`). `census::things_for` applies the
layout of the running script on the loaded map (`census::layout_script`
finds Siege by its `siege_site` label; the map's short name is the cache
header's), so a site gets its number and a starting location its
`siege_attack` or `siege_defend` label. The lobby's check applies the same
layout (`gate::Sources::census` takes the script), and a Forge map the lobby
picked replaces it, so the check and the match agree. A map with no layout
keeps the flags' built-in labels. A label op on an entry the map lacks is
skipped (`census::layout_doc`), so a layout never blocks a map it does
not fit. Zanzibar's layout names the map's own flags and starts: the
territory flags 17 and 15 are the phase 0 sites and 19 and 13 the phase 1
sites (the final stand is blue's flag stand, flag 3, a `siege_goal`), and the starting
locations are numbered by phase for each side, the attackers' from the
south stand northward and the defenders' from mid-map northward. Readers that
need only the flags' places (`world/walls.rs` on a client, the HUD
publisher, the Forge play forms) read `census::things`, which applies no
layout.

**Zones.** `inside`, `ticks_held`, `on enter` and `on leave` test the
host's zones (`rules/world/zones.rs`), each one a labelled netgame flag
or a named trigger volume. A trigger volume is its own box, and a player
is in it by the middle of its unit, as in the game's own test
(`0x0011c470`); one that moves with an object is no zone
(`forge_doc::VolumeRow`). The flags that share a label and a number, three or
more of them (a hill's corners, `hill_corner` 0 to 7), are one zone: the
convex hull of their positions across the floor, from 0.5 world units
under the lowest corner to 1.5 over the highest. Every other flag is an
upright cylinder of radius 1.0 world unit, from 0.5 under it to 1.5 over
it. The sizes are ours and not verified: retail's capture volumes
(Territories' marker `T+0/+0x20/+0x40`) are not traced, and the engines'
own occupancy (King's mask `K+0x1a8`, Territories' site bytes
`T+0x95+8p`) answers only on its own carrier. A body is a living
player's unit (`firefight::runtime::read_players`: the unit's position
while its body is not depleted). `inside(p, zone)` is whether p's body
is in the zone; `ticks_held`'s zone test (`Game::zone_holder`) is the
one team whose bodies alone are in it; `player_of(o)` is the roster
player whose unit `o` is, living or not.

A Live host (`variant_ext::part`) puts the running blob's full hash on
its session at every start (`Hle::set_session_rules`, none when no
script runs, so a stale hash does not linger) and logs each guest whose
presence lacks `rules/1` (`Hle::players_lacking`). `rules/1` is in this
build's presence capabilities only while the feature is on
(`live_glue::capabilities`).

**Events and calls.** Every call a handler makes is kept and made by a
`before` on the next `GAME_TICK`, which answers with an async body
(`runtime::run_work`, the mechanism of Firefight's tick hook): the calls
in the order made, then the VM's queued calls, then the tick, whose chain
lets the hook pass. It sits inside Firefight's tick hook and the hooks
Firefight sits inside.

| Handlers | Run from | Their calls |
|---|---|---|
| `on kill` | an observer before `PLAYER_KILLED` (`0x15ce70`): the attacker and victim player datums at `[esp+4]` and `[esp+8]`, as live telemetry reads them | at the next tick boundary |
| `on round_start`, each round after the first | an observer after `ENGINE_ROUND_RESET` (`0x157ae0`), the engine's round reset, which the round state machine `0x15c550` calls as a round begins | at the next tick boundary |
| `on quit` | an observer before `ENGINE_PLAYER_LEFT` (`0x157de0`): the player's salted datum in ESI, the player already off the roster (player `+2` bit 1) | at the next tick boundary |
| `on touchdown`, `on launch`, `on grounded`, then `on bounce`, `on bounced` | the superbounce mode's tick observer, after `GAME_TICK`: what its medal chain saw of each player's physics that tick, slot by slot (`Runtime::physics`, `world::physics`; [rules-world-api.md](rules-world-api-reference.md#physics)), then each bounce and Bounced the chain files (`rules::feature::bounces`, "Firefight, AI and bounces") | at the next tick boundary |
| `on death`, `on spawn`, `on leave`, `on enter`, then `on timer`, then `on tick` | an observer after `GAME_TICK`: the roster's and the zones' changes since the last tick (`runtime::tell`, `world::zones::events`), then the per-tick group | at the next tick boundary |
| `on init`, then the first `on round_start` | the start observer | at the first tick boundary |

This differs from "Order" in one way, for every handler: a call is made
at the next tick boundary, not inside the event. `PLAYER_KILLED` is
opaque, so a hook there can only observe, and the per-tick group runs
after `GAME_TICK`, not in place of `ENGINE_UPDATE`. So a score lands one
boundary after the kill and a read in the same handler does not see it.
A mode 2 script on a lifted carrier is therefore not a parity game:
running the handlers inside the carrier's callbacks is what makes one.

**The roster's and the zones' events.** After each game tick the runtime
compares the roster and the zones with what it last told the VM
(`world::zones::Seen`, kept outside guest memory) and tells it the
changes in this order: `on death` for each player still listed whose
unit no longer lives, `on spawn` for each whose unit lives again (every
living player at the first tick), `on leave` and then `on enter` for
each unit that left or entered a zone whose label the script declares.
A hill's corners are one zone, which its first corner by handle reports,
so a unit entering a hill is told once. A player that leaves the roster
has no `on death`. A zone event over the VM's 64 a tick is carried and
told again at the next tick. A script with no handler for any of these
events has none of it worked out. The changes are seen at a tick's end,
so a spawn's `set_loadout` lands at the next boundary, a tick after the
unit appears.

The calls: `score(p, n)` is `SCORE_ADD` (`0x15b7c0`) with `n` in EAX,
clamped to ±30,000, and the salted player datum; `set_lives(p, n)`
writes player `+0x1ac` and marks the player entity's lives bit through
`PLAYER_ENTITY_DIRTY` (`0xa7840`); `respawn` and `end_round` are
Firefight's bodies (`firefight::guest::respawn`, `end_game`), and the
winner is not passed, since naming one is not traced. A script error
ends the round the same way. A call the engine refuses is kept, with its
tick and entry name, in `rules.state`'s `errors`.

`set_loadout(p, primary, secondary)` (`rules/world/loadout.rs`) gives
p's living unit the weapons of the multiplayer weapon list by their tag
paths (`rules::weapons`, the starting-weapon values 3 to 19 the variant
editor offers). For each, the game's own `STARTING_WEAPON_PICK`
(`0x19eda0`) answers the value's tag from the map's multiplayer globals,
as the spawn's weapon pass asks it; the weapon is made and added as a
starting profile does (`placement_data_new` `0xb7930`, `object_new`
`0xb7b40`, `unit_add_weapon` `0xcd0c0`), and deleted (`0xb8540`) when
the unit refuses it. The primary goes in mode 2, which empties the
unit's weapon slots first and readies it, the secondary in mode 1 beside
it (mode 2 when there is no primary). The placement is built in 256
bytes of guest memory the feature allocates at install. A unit that is
gone, a value the map's list has no weapon for and a refused weapon are
refused calls. What mode 2 does with the weapons it empties is not
traced, so the listed scripts that give loadouts spawn players unarmed
(`starting_weapon = none`).

`role_traits(p, on)` sets or clears the player's bit in
`RulesExt::role_mask`. The VM clears it on quit. On a round reset it drops the prior round’s
roles before running the new round’s handler. Checkpoints and restores carry the mask with the script
state. The host answers the base and retail overrides of the trait
query (slot `+0x8c`) for a role holder. Other players and unknown trait
IDs continue through the game's query.

On a script record the default role gives extra damage. Scripts can
expose the booleans `role_active_camo`, `role_extra_damage` and
`role_damage_resistance` as ordinary variant options. Their defaults
without an option are false, true and false. No engine setter runs: a
role is the VM's mask alone, and the engine's Juggernaut role setter
(`JUGGERNAUT_ROLE_SET`) is called by nothing in the host. Distributed
viewers on the Live actor channel receive the membership and trait bits
with the selected script’s prefix. [Actor replication](../../live/actor-net/ai-networking.md).

On the authority, a live scripted spawn rule takes precedence. Without one, `rules/world/spawns.rs` pairs each starting location’s four game types at `+0x14` with its four spawn phases at `+0x1c`. Any matching pair admits the location.

The seven retail modes use the executing script’s type and the player’s first-spawn flag at `+2` bit 3. A blank row is unrestricted. Other script types, or a map with no eligible location, keep the engine’s own pick.

`spawn_areas(team, label, n)` and `spawn_near(team, zone, n)`
(`rules/world/spawns.rs`) set the team's spawn rule, which the VM keeps
in its state (`rules::vm::Spawns`, so checkpoints, snapshots and films
carry it) until the round's end; neither makes a call at the boundary.
The engine's spawn chooser `PLAYER_SPAWN_LOCATION` (`0x14ef00`) weighs
every starting location of `scnr+0x100` and keeps the heaviest that
passes its free-spot test `SPAWN_LOCATION_FREE` (`0x23bb70`), which
nothing else calls. As the chooser starts, the feature reads the
spawning player's (ECX) team rule; the free-spot test then answers AL 0
for each location outside it, so the chooser picks among the rule's
locations by its own weights and draws.

`spawn_areas` keeps the starting
locations labelled `label` and numbered `n`; `spawn_near` keeps the `n`
(at most 255) nearest the zone's middle (a flag's position, a hill's
corners' mean), the lower index first on a tie, and `none` or an `n` of
0 lifts the team's rule. With every location of a rule stood on, the chooser
finds none, and the engine retries the spawn each tick until one is
free. The host's census has no Forge document at a game's start, so a
retail map's starting locations carry no label and the start gate
refuses a script whose `spawns` label needs members; `spawn_near`
needs none. The evidence is in
[notes/2026-11-24-siege-spawns-and-bodies.md](notes/2026-11-24-siege-spawns-and-bodies.md).

`set_checkpoint()` gives each player a rule of their own: the four starting
locations nearest where they stood (`rules::vm::RulesExt::checkpoint`,
`Vm::spawn_rule_for`). A team's rule set after it stands over it.

`set_body(team, tag)` (`rules/world/body.rs`) sets the body the team's
players spawn in, the Spartan (`masterchief_mp`) or the Elite
(`elite_mp`), which the VM keeps in its state (`RulesExt::bodies`) until
the round's end; `none` lifts it, and any other tag stops the script
with a script error (`rules::bodies`; the checker names a literal one,
`body.unknown`). A multiplayer player's body is the map's player
representation that the active configuration's model byte (player
`+0x88`, 0 the Spartan, 1 the Elite) picks: `PLAYER_SPAWN` (`0x14f2e0`)
asks the representation pick `0x14f040` for the unit type, and the hand
over `0x14cad0` reads the byte again. Before `PLAYER_SPAWN` runs for a
player whose team has a body, the feature writes the body's model byte,
and after it returns it puts the player's own back, so the spawn's every
read sees the team's body and the lobby, the scoreboard and the next
game keep the player's choice. The spawn is the host's; clients get the
unit. The evidence is in the same note.

### Objectives

The objective registry `E+0xc18`/`E+0xc1c` belongs to the shared
game-engine code, not to one engine, so a script on the script index
reads and fills it as a retail engine does (`rules/objectives.rs`). The
weapon system attaches a carried objective and records its carrier;
`o.team` reads a record's team on the script index as on CTF and Assault.

| Entry or event | What the host makes | Refused |
|---|---|---|
| `for each objectives`, `o.carrier` | each record's object, and the roster slot of the player carrying it | |
| `spawn_objective(tag, at, team)` | as the CTF flag spawn (`0x2422d0`, `0x242210`) and Oddball's ball spawn (`0x2bc1f0`): `placement_data_new(tag, -1, 0)` in the placement scratch block, the place at its `+0x1c`, `object_new`, `OBJECTIVE_REGISTER` (`0x15e050`) with the team (8, neutral, for `none`), and `SIM_ENROLL_OBJECT` (`0xa7870`). The tag is the map's by path (`world::map_tags`); the place is the labelled flag's (`scnr+0x118`) or the object's root position, read when the handler runs | a path the map lacks, a place with no position, `object_new`'s refusal, a full registry (8) |
| `reset_objective(o)` | `OBJECTIVE_RETURN` (`0x15e360`, the return CTF's `0x242b41` and Oddball's `0x2bc361` end in), ESI the object, to where `spawn_objective` made it: it drops the object from its carrier and moves it there. The object keeps its datum, so the script's object variables stay with it | an object that is not registered; one this game's `spawn_objective` did not make |
| `delete(o)` | an objective's `OBJECTIVE_UNREGISTER` (`0x15e130`, EAX), then `OBJECT_DELETE` (`0xb8540`), as the CTF round respawn does (`0x2424c6`); another object's `OBJECT_DELETE` | a labelled flag's handle; an object that is gone |
| `on pickup(p, o)` | an observer before `OBJECTIVE_PICKUP` (`0x15e250`, the object and unit on the stack), the player the unit's `+0x13c` names | a unit no player drives tells nothing |
| `on drop(p, o)` | an observer before `OBJECTIVE_DROP` (`0x15e460`, EDI the object, the unit on the stack): a drop, a carrier's death, an unregistering or a return | as `pickup` |

The places `spawn_objective` made its objects at are kept on the game
thread for the game (`objectives::made_at`) and forgotten at each start:
a snapshot loaded into another process mid-game has none, and its
`reset_objective` is refused by name. A handler's calls wait for the
next tick boundary like every other: a spawned objective is in the
registry from the tick after its handler ran. The registry's routines
and the CTF and Oddball spawns are in
[notes/2026-11-22-script-scoring-and-roles.md](notes/2026-11-22-script-scoring-and-roles.md);
the retail rules the built-in scripts follow are in
[rules-engine-modes.md](rules-engine-modes.md#capture-the-flag-and-assault).

### The match seed

Both rules VMs, this runtime's and Firefight's director, start from one
match seed (`crate::match_seed`, `film::start::match_seed`): the game's
two shared random words (the struct `RANDOM_SEED_PTR`, `0x4e7408`,
points at) as one `u64`, through splitmix64's finaliser. The VM mixes it
with its script's hash (`rules::vm::seed`), so two scripts in one game
draw unrelated values.

| Run | Where the words come from |
|---|---|
| host, peers | the guest at the start, which the game's sync shares |
| a film's playback | the film's game start (`GameStart::random`, the `RAND` section), through `theater::Session::match_seed`; the playback writes them into the guest only at the first update, after the start |
| a Forge wave test | none: `firefight::runtime::TEST_SEED` (0), so a test plays the same waves each run |

A game whose words are not set refuses the script, "the match seed: the
shared random words are not set". The `RULES` record holds the generator
from then on, so a revert or a snapshot resumes its draws.

Tests: `rules/runtime/tests/seed.rs` (the same start draws the same
values, another start other values, a playback the live run's),
`crates/live/film/src/start/tests.rs`
(`the_match_seed_is_the_random_words_and_survives_the_file`).

### One scorer

A script game on the script index (`rules::SCRIPT_INDEX`, 6) runs on
the host-owned engine object (`rules/engine_object.rs`;
[game-types-without-carriers.md](game-types-without-carriers.md), "No
retail engine object"). Its kill slot `+0x78` and Slayer's other rule
slots are empty bodies, so no retail engine's scoring or role-making
runs and the script's `score` is the only source of points. The feature
hooks none of the carriers' routines (`SLAYER_KILL`, `JUGGERNAUT_KILL`,
`JUGGERNAUT_TICK`, `SCORE_ADD`); the boot registration test
`the_rules_runtime_hooks_no_retail_scoring_site` holds it to that.

At each multiplayer start every record that names a script or a
Firefight wave set, and every record with no script on a type that has a
built-in, starts on the script index (`rules::record::move_onto_script_index`, a `before` of
`GAME_ACTIVATE` on every machine; `variants::record::onto_script_index`
and `variants::portable::script_record_of_retail`). The record the game is
about to copy changes in memory only: its index becomes 6, its type area is
zeroed (a record with no script has it mapped into the built-in's options
first) and its block names the script; the stored record is not
rewritten. A record on a retail index that cannot play (a type-area
value its built-in's option lacks, a script mode this build does not know)
moves onto the script index too, with its type area dropped, and the start
blocks the game with the reason (`record::take_unplayable`,
`Runtime::unscripted`); the reason is logged once. No multiplayer game runs
a retail engine's rules, and the lift leaves their bodies out
(`rules::engine_object::RETAIL_RULE_BODIES`).

`role_traits` gives and takes the role in the VM's mask alone; no engine
call is made. A player who leaves loses the role bit in the VM (`on
quit`). The retail evidence for the role and quit paths is in
[notes/2026-11-23-round-start-and-player-quit.md](notes/2026-11-23-round-start-and-player-quit.md)
and [notes/2026-11-22-script-scoring-and-roles.md](notes/2026-11-22-script-scoring-and-roles.md).
`PLAYER_KILLED`'s kill feed, medals and statistics run on every index.

**Authority.** The first tick boundary's body also calls
`GAME_ENGINE_AUTHORITATIVE` (`0x15b2f0`). A machine it answers false for
drops the script, its calls and its record ("this machine is not the
game engine's authority"). A film's playback is not told apart: it runs
the script where the replayed engine answers true.

**State.** The `RULES` record (`sim_world::ext::RULES`) holds
`RulesExt::encode`, set at the start, written after every run that
changed it and removed after `GAME_END` and at the next start
([sim-rewrite.md](../../engine/sim-rewrite.md#2-who-owns-state)), so
checkpoints, snapshots, film keyframes and the sim hash carry it. Before
each run the record is compared with the bytes last written: a
checkpoint revert or a snapshot load that changed it resumes the VM from
it (`Vm::resume`), and a record that is gone (a full restore) stops the
script with a refusal. A snapshot is refused while calls wait for the
next tick boundary.

The tests (`crates/extensions/game-rules/src/rules/runtime/tests.rs` and
`runtime/tests/hosted.rs`) drive the runtime over invented guest memory
with fake engine callees: the
built-in Slayer starting from a record and setting the record, a kill
making a `SCORE_ADD` call at the next boundary, a suicide's negative
score, a machine that is not the authority, a refusal for an unknown
hash and for System Link, refusals by entry and by event, the
compiled-in Superbounce example found by its prefix, a launch reaching
`on launch` and scoring at the next boundary, the script's chain on the
host's launches and ends of runs with a Monster's double, and a Bounced
reaching `on bounced`, another
engine's record, a record with no mode, the record removed at the game's
end, a reverted record resuming the VM, a stored script running with no
Live client and on System Link, a Live variant's script fetched by its
full hash and run, each fetch failure refused by name, the carrier's
scoring answered only once a running script's authority is known (and
never on a guest or for a refused script), `role_traits` making the
trait-query answer for the current holder, `reset_objective` making the shared objective return to the
place its spawn kept and refusing an objective it did not make,
`spawn_objective` making, placing, registering and enrolling an
objective (and refused when the registry does not take it), `delete`
unregistering an objective first and refusing a placement, `on pickup`
and `on drop` reaching the script, and the objective set and its carriers
read from the registry; the built-in Juggernaut (`round_start_and_quit`)
running for a record with no mode, dealing the role at the start and at
each later round's reset, keeping it on another player's quit and
passing it at the next tick after the Juggernaut's own; and the start
gate (`runtime/tests/gate.rs`): a
map that lacks a label blocks the game with every problem, no VM and one
`end_round` at the first boundary, a map that has it starts, a film
skips the check, a Forge session refuses without ending, a machine that
is not the authority ends nothing, an unreadable census blocks a script
with labels, a swap the map lacks a label for is refused, and the label
reads answer from the labelled flags. Boot's registration tests check that the
feature's four scoring `before`s are in the plan only with the feature
on.

### Reloading a running script

The agent API's `rules.reload`
([agent-api.md](../../extensions/agent/agent-api-modes.md#rules-scripts)), and Studio's
script editor through it
([game-types.md](../../apps/studio/design/game-types.md)), put a
new blob into the running game. `crates/extensions/game-rules/src/rules/reload.rs`
decides, purely (`reload::decide`):

1. **Refused** in a Theater film's playback, in a matchmade Live game
   (`Hle::matchmade`, ranked or not), on a guest (System Link or Live:
   only the host runs the script), outside a multiplayer game, and for a
   blob this host cannot run (`runtime::host_refusal`).
2. **In place** when `rules::reload::compatible(old, new)` holds: the
   same carrier, teams, API version and capabilities; the same options
   in the same order with the same kind and range; the same
   enums and members; the same variables in each scope with the same
   names, types and order; the same palettes; and every label of the old
   one. New labels may join, when the map has them. Handlers,
   initial values, option defaults, labels and descriptions may change.
   An option whose default changed runs with the new one from then on,
   and every other keeps the match's value (`reload::option_bits`). Otherwise
   it gives each difference as a sentence ("the script has 1 player
   variables, not 0").
3. **Restart** otherwise, unless the caller asked for in place only, or
   the game cannot restart: a Live game (it restarts from its lobby),
   the replacement needs a different physical record layout, or guest
   calls are unavailable. A restart on index 6 accepts a replacement
   whose generated record also uses index 6.

In place, `Runtime::swap` syncs the `RULES` record, then
`Vm::swap_program` verifies the blob, checks it again, carries the
state over (`rules::reload::carry`: text, tag and label values remapped to the
new blob's tables, by value) and clears a stopped VM; the record is
written again, and a Live host puts the new hash on its session
(`Hle::set_session_rules`). The active record's script prefix still
names the old blob, so the game's next start runs the old script.

A restart saves the blob in the game-variant store, writes the new
script prefix (and the option bits the script runs with, kept when the
options read the same) into a copy of the active options block, gives a listed store
variant the same block (`game_variants::inject::retarget`, so
`apply_block` does not undo it at `GAME_ACTIVATE`), and queues the block
through the agent's guest calls (`OPTIONS_QUEUE`), as `map.reload {}`
replays it. The game starts again on the same map, players and variant,
and the start finds the blob in the store. A System Link guest's copy of
the options carries no ext block, so it shows the carrier's own
settings; its runtime is dropped at the authority check either way.

`rules.state`'s `last_reload` keeps the last outcome. The tests:
`crates/formats/rules/src/reload.rs` (each shape change, and a swap
that keeps the kills and runs the new handler),
`crates/extensions/game-rules/src/rules/reload/tests.rs` (refusals, the
decision by mode, the options block a restart writes) and
`runtime/tests.rs` (an in-place swap over the fake game).

### Watching a script

`rules.watch` says what each line of the running script last did
(`crates/formats/rules/src/trace.rs`, `runtime/watch.rs`). The caller
compiles the source it shows with `rules::lang::traced`, which gives the
line of each op and a mark for each `let` and `for each`, and asks with
those marks as places in the ops.

| Kept | What it is |
|---|---|
| The tick each op last ran at | Answered as stretches of ops, for the last ten seconds |
| A mark's value | The register of a `let`, or the turns of a loop |
| The last act of an op | The API entry and its arguments, which `trace::says` puts in words ("Blue got 3") |

The answer names the blob by its hash, so a caller with another text shows
nothing. It also has the teams, the players and their scores. The trace
starts with the first ask and is dropped ten seconds after the last. It is no
part of the script's state: a match runs the same with nobody watching. The
tests are `trace_tests.rs` and `runtime/tests/watch.rs`.

## Live game variants in the game

A game variant is a self-contained bundle: a `.h2variant` version 2 file
(`variants::portable`: name, description, author, engine, the 0x130-byte
record with its `hx` block, and the script it names: its name, full hash
and IR). The
game keeps a store of them, `<data>/game-variants`
(`crates/extensions/game-core/src/game_variants/`, **Code**, tests only):

| Path | What |
|---|---|
| `*.h2variant` | bundles the player put there |
| `live/<hash>-<position>/*.h2variant` | the presets of the signed-in player's Live game type `<hash>` (its own variant when it has none), as fetched when the list named it by `position` |
| `ported/<key>.h2variant` | saved variants ported by `h2 import` |
| `scripts/<hash>.ir` | rules blobs reloaded into a running game (`rules.reload`), by full hash |

The store keeps one entry per bundle id (`Bundle::id`, the SHA-256 of
the file's canonical form), and its scripts by full hash with an index by
the record's 8-byte prefix (`store::Store`). Every bundle must hold to the
format when read (`Bundle::integrity`); a file that fails is left out
with a line, and a Live preset must carry its game type's IR. `live/`
is the store's own: a game type's folder is written whole and put in
its old one's place (`Store::put_live`), and everything not a held game
type's folder is removed at a refresh (`Store::keep_live`).

- **In the variant list.** At each load of the main menu's tags the
  store's variants join the built-ins after the community variants
  (community-gametypes.md, "The merged block"), named "<name> U+E007".
  Each entry's pairs hold the record settings. When the loader returns,
  `inject::restore_listed` restores the bundle block and record index.
  An index-6 record uses Slayer's loader template and has an empty type
  area. The Change Rules lists resolve its type from the script prefix.
  At activation `inject::apply_block` applies the selection before
  the options reach guests.
- **From Live.** A player's Live sign-in starts a refresh on a thread of
  its own (`game_variants::on_sign_in`, run by `Hle::on_sign_in`:
  [live-client-hle.md](../../live/live-hle/live-client-hle.md#sign-in-hooks)),
  and so does each load of the variant list (`game_variants::refresh_live`).
  Halo 2 signs in from the main menu and signs out before it loads the
  menu again, so the sign-in's refresh is the one that finds the player;
  what it fetched is added to the built-in list at the next screen the
  game opens, Custom Games' Change Game Type among them
  ([community-gametypes.md](../variants/community-gametypes.md#after-sign-in)).
  The same sign-in fetches
  the player's Live map variants (`map_variants_live::refresh_from_live`).
  Both read from the Live client that signed in. The store and client a
  load's refresh uses are the ones the boot's install bound
  (`game_variants::Bound`): the image build `h2 run` does first makes
  the lift's profile plans (`boot::registration::profiles`), whose
  install brings a Live client that never signs in and no data root, so
  an install with a data root takes the place of what came before and
  one without fills only what is unset. Each screen request says once
  what the append found (`community_variants: screen request: N in the
  variant store; ...`). The refresh:

  | Step | Read (as the first signed-in account) | Store |
  |---|---|---|
  | 1 | `GET /v1/game-types?author=<xuid>` (`Hle::my_game_types`, 5 s): the player's game types, unlisted ones too, each with its `position` and presets' names | game types not listed leave (`Store::keep_live`) |
  | 2 | for each game type whose `position` is not the one its copy was fetched at, each preset's `GET /v1/game-types/{hash}/presets/{name}/h2variant`, or for a game type with no presets its own variant's `GET /v1/game-types/{hash}/h2variant` (`Hle::fetch_preset_variant`, 5 s each, the name percent-encoded) | the game type's presets put whole (`Store::put_live`) |

  A preset file (or own variant, named by its script) is a whole bundle
  carrying the game type's IR, so the script comes with it. A preset Live
  no longer has (404) or whose file does not hold to the format is left
  out; any other failure leaves the game type as the store had it, for
  the next refresh to fetch again. The next load lists the presets, and a
  later game, offline or on System Link, finds the script on disk; offline or signed out, a line says why
  and the store keeps what it had.
  In the browser the refresh is a `game_variants::Refresh` stepped by a
  `background::every` job, each read asked again at the next step until
  its answer comes or its wait has passed
  ([web-runtime.md](../../apps/web-runtime/web-runtime.md), "The
  network"); with no data root the store is in memory and nothing is
  ported.
- **Porting.** In `h2 import`'s "Finishing" step (`port::port_for_import`,
  [import.md](../../apps/cli/import.md#finishing)), never at launch, every saved variant under
  `UDATA\4D530064` (`variants::save::SaveStore`) not yet ported becomes
  a bundle under `ported/` (`variants::portable::port`), keyed by the
  SHA-256 of its record and
  signature, so an edited save ports again and the rest are skipped. The
  saves are only read. A save with a script reference keeps its named script and packed
  options. Porting resolves the IR from the compiled-in scripts or the
  local store and reports the save name if that lookup fails. Other saves
  take their retail engine's built-in script. One line per run gives the counts ported, skipped and
  refused, with each refusal's name and reason. The launch opens the store
  and reads what was ported. The retail built-ins and
  the community variants are already in the list, so they are not ported
  by the import; `port::port_builtins` ports them on request.
- **Guests** never need the script: the host runs it. A guest with the
  bundle shows its name and description from the list like any other
  built-in.

The host puts the running blob's full hash on its session
(`Hle::set_session_rules`) as for any script.

The tests (`crates/extensions/game-core/src/game_variants/tests.rs`) cover the
bundle's checks, the store's folders and prefix index, porting a fake
save directory once (and again after an edit) without touching it, the
merged block of retail, community and store entries with their ids and
the 101-built-in limit, the names and descriptions served, the block put
on a started game, and the Live refresh keeping each game type's
presets as last published (an unchanged `position` not fetched again, a
game type no longer listed removed), blocking and stepped.
