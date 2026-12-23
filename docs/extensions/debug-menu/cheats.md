# Cheats

Status: Built. Checked with unit tests and a local headless game through h2 agent.
Code: `crates/extensions/game-core/src/cheats.rs` (with `cheats/policy.rs`, `cheats/flight.rs`, `cheats/powers.rs`, `cheats/drops.rs`), the ports that read `sim_game::cheats::active`, the menu's page in `crates/extensions/debug-menu/src/sources/cheat_menu.rs`.
Switch: none of its own; the menu is `H2_DEBUG_MENU` ([debug-menu.md](debug-menu.md)).

The retail game has no usable cheat commands, so these are ours. Each is a
`cheat.list` row, set with `cheat.set`, and shown on the debug menu's Cheats
page ([Sections](debug-menu.md#sections)).

| Cheat | Menu row | Kind | Reach | What it does |
|---|---|---|---|---|
| `god` | deathless player | switch | simulation | sets the body's cannot-take-damage flag; off clears it only on the units we set it on |
| `infinite_ammo` | infinite ammo | switch | simulation | each magazine's reserve to its maximum, an energy weapon's charge to full, both grenade counts topped; reloads still happen |
| `bottomless_clip` | bottomless clip | switch | simulation | each magazine's loaded rounds to its maximum, so no reloads (plasma heat still builds) |
| `game_speed` | Time page | choice | clock | 0.1x, 0.25x, 0.5x, 1x, 1.5x, 2x or 4x game time, set the way the game's own set-speed helper sets it; a new map puts it back to 1 |
| `fly` | Player page | switch | simulation | flight through the game's own physics, walls still stop you ([Fly and noclip](#fly-and-noclip)) |
| `noclip` | Player page | switch | simulation | the same flight through walls; the body takes no damage while it is on |
| `hide_hud` | Player page | switch | local | the HUD hidden through the game's own HUD switch; the game's last value goes back when off |
| `ai_off` | Player page | switch | simulation | the actors stand still: the AI globals' on byte held at 0; the game's last value goes back when off |
| `hidden` | Player page | switch | simulation | the AI disregards the local players while the actors keep fighting each other: the unit flag HaloScript's `ai_disregard` sets, held while on; off clears it only on the units we set it on |
| `bump_possession` | bump possession | switch | simulation | a player's biped that bumps a biped or vehicle no player holds takes it over: the contact goes to the bumper's player, at the contact threshold in `contact_update` (a biped so taken has its contact counter set back as the bumper's is, so it does not bump at once) |
| `jetpack` | jetpack | switch | simulation | on foot, hold fire and grenade (LT and RT by default, B and RT on the Boxer layout) and aim to steer: the biped flies and takes no fall damage; crouch in the air damps its velocity. It does nothing while dual wielding, and only Halo 2's own movement carries it |
| `medusa` | medusa | switch | simulation | an actor that acknowledges an enemy player dies (the AI's perception) |
| `reflexive_damage_effects` | reflexive damage | switch | simulation | damage to a unit no local user holds plays its damage effect for the first local user, so the hit shows |
| `super_jump` | `cheat_super_jump` | switch | simulation | a player's jump launches four times as fast; anyone else's is unchanged |
| `valhalla` | `cheat_valhalla` | switch | simulation | a biped or vehicle that takes damage gets its full vitality back, except from damage whose definition has flag bit `0x800` |
| `chevy` | `cheat_chevy` | switch | simulation | damage to a vehicle is scaled to zero, after the damage definition's own scaling |
| `omnipotent` | `cheat_omnipotent` | switch | simulation | damage a player deals depletes its target outright, unless the target cannot die; damage with no player behind it is left alone |
| `teleport_to_camera` | teleport to camera | action | command | moves the first local user's unit, or the vehicle it sits in, to where that user's camera is |
| `active_camouflage` | active camouflage, active camouflage off | action | command | puts the first local user's unit in active camouflage (`true`) or takes it off (`false`) |
| `all_weapons`, `all_vehicles`, `all_powerups` | `cheat_all_weapons`, `cheat_all_vehicles`, `cheat_all_powerups` | action | command | drops every weapon, vehicle or powerup the map lists in a ring around the first player; a map that lists no powerups says so |

A switch is `cheat.set {name, value: true | false}`, applied while it is on.
A cheat switched on at the main menu is kept and takes hold when a game
starts; until then `cheat.list` gives it a `pending` reason. `cheat.list`
rows also carry `reach`, `refused` and, for an action, `last`.

## How a cheat acts

| Part | Where | Rule |
|---|---|---|
| Switches on units | after each game tick | the helpers our custom skulls use: `god`, `infinite_ammo`, `bottomless_clip`, `fly`, `noclip` and `hidden` on the local players' units; `ai_off`, `hide_hud` and `game_speed` on the game's globals |
| The eight classic switches | the tick's guest call | `sim_game::cheats::TickScope` carries them for that one tick; ports read `sim_game::cheats::active` |
| Actions | before the next tick | `cheats::powers` (teleport, camouflage) or `cheats::drops` (the three drops) |

The eight classic switches are the fields of `sim_game::cheats::Cheats`
(`bump_possession`, `jetpack`, `medusa`, `reflexive_damage_effects`,
`super_jump`, `valhalla`, `chevy`, `omnipotent`). The scope is entered only
while one is on and dropped right after the tick. A refusal, the main menu
and a map change enter none, so every port runs as retail and no cheat state
is left behind to undo.

An action is `cheat.set {name, value: true}`: queued once (asking again
before the tick changes nothing), run once before the next tick, never
replayed. `active_camouflage` also takes `false`, which queues the
command's off; asking on and then off before the tick runs only the later.
It keeps no state to read back, so `cheat.list` gives `value: true` only
while an action waits.

Actions run inside the before-tick row, after the noclip moves, with no lock
held. A memory fault in one is logged and the tick still runs.

A command that finds nothing to do (no powerups on this map, no local
player) says so: `cheat.list` gives the action a `last`, `{done: true}` or
`{done: false, why}`, and the menu row's help line shows the reason. It is
cleared when the command is asked again and on a map change. The answer to
`cheat.set` itself says only that the action was queued.

An action asked at the main menu is refused as `UNAVAILABLE` ("no game is
running") instead of being kept. A map change drops a queued action; a
switch keeps its setting.

## Fly and noclip

Both read the player's own controls from the unit after the tick: the
control flags (crouch, jump), the move stick (throttle) and the aiming
vector. With either on:

| Control | Effect |
|---|---|
| Move stick | fly where you look: forward follows the view, up and down included; sideways stays level |
| Jump, crouch | climb, sink |
| Stick held fully for half a second | speed ramps from 5 to 20 world units a second over the next second; letting go drops it back |
| Crouch on the ground (fly only) | takes off, with a lift of 0.1 and a climb; no jump is needed |
| Sink onto a floor with crouch held (fly only) | lands; crouch still held does not take off again, a fresh press does |
| Fly off in the air | you drop, shielded from damage for three seconds |

With fly on, crouching on the ground always takes off: switch fly off to
crouch-walk.

Fly sets the body's velocity, the way our Acrophobia skull does. Noclip
flies from the moment it is on, with no take-off.

Noclip holds a position of its own and, before each tick, moves the unit
there with the game's own object move (its position alone). The body, its
physics, its pose and its place in the world go there, not only the view. A
write of the body's position alone is undone by the physics at the next tick
and moves only the view.

A body something else moves between ticks (`sim.state.set`'s teleport,
`profile.view`) is held where it lands.

Turning noclip off hands the body back to the physics where it is. For three
seconds after, the body is shielded and watched. If it does not move for half
a second while airborne or while you push the stick (stuck in a wall), or
falls 20 units, it is put back on the last floor the physics stood it on
(where noclip began, if none since), with the same move before the next
tick. With fly on too, turning noclip off leaves you flying, with walls
again.

Both act only on a biped on foot: in a vehicle, the vehicle moves you. The
research points are in the module doc of `cheats.rs`; `cheats/flight.rs` has the controls.

## Who may cheat

| Session | Refused | Allowed |
|---|---|---|
| off Xbox Live (offline, split screen, System Link) | nothing for being off Live; the rows below still apply | every cheat they allow |
| on Live | every cheat, unless every signed-in Live player on this machine is on `cheats::policy::LIVE_ALLOWED` (today `afr`, matched case-insensitively and trimmed): "cheats are off on Xbox Live" | every cheat the rows below allow, for those gamertags |
| lockstep run (`H2_LOCKSTEP`, input record or replay) | every cheat | none |
| synchronous co-op (simulation world modes 2, 3) | all but `hide_hud`: only this machine's simulation would change and the players would desync | `hide_hud` |
| a networked game's guest (world mode 5) | all but `hide_hud`: the host's simulation decides | `hide_hud` |
| a networked game's host (world mode 4) | `game_speed` (the guests' clocks would not follow) and the five commands (nothing here replicates what they make, give or move to the guests) | god, ammo, clip, fly, noclip and hidden (on the host's local players), `ai_off` and the classic switches (in the host's own simulation), and `hide_hud` |

Live and the session both apply; a cheat runs only when neither refuses it. A cheat's `reach` is what decides it: `simulation` is refused where the
simulation would change for one machine, `clock` where the clock would,
`command` wherever `simulation` is and on a networked host, and `local` only where every cheat is.

The gamertags come from the Live client's signed-in xuids, named from this
machine's accounts file; a xuid it can't name refuses. Cheats act only in a
campaign or multiplayer game; on the main menu each row says so.

When every cheat is refused, the menu shows "Cheats are off" with the reason
and greys every row. A cheat refused on its own greys only its row, with its
own reason. `cheat.set` answers `UNAVAILABLE` with the reason. If the
session turns into one that refuses a cheat while it is on (someone else
signs in to Live, a co-op session starts), it is switched off and undone;
for the classic switches that is no scope on the next tick.

```sh
h2 agent cheat.set '{"name":"noclip","value":true}'
```

does the same as the menu.

## Differences from the debug build's Cheats menu

The debug build of Halo 2 that shipped to the studio has its own Cheats
menu, the model for the classic cheats. Its menus are numbered bars on a blue
panel with the menu's name on a bar on top and Back to leave. A command is an
orange row you press once; a global is a grey row you press to flip. We keep
the names, the order and that look ([Layout](debug-menu.md#layout)).

| Difference | Ours |
|---|---|
| Drop Objects | the Cheats page's Drop Objects submenu (Human Weapons, Covenant Weapons, Sentinel Weapons, Human Vehicles, Covenant Vehicles, Bipeds, Misc) drops one object by tag name in front of the local player only, with `sim.spawn`, when the loaded map has the tag |
| Globals on none of its menus | `valhalla`, `chevy`, `omnipotent` and `super_jump` are listed because a port carries each one's branch; a switch whose port is missing is removed from the list, not left as a row that does nothing. The Cheats page shows them under Other cheats once `cheat.list` lists them, and no row before |
| Active camouflage | the original command takes a boolean; the menu has "active camouflage" among the original rows and "active camouflage off" under the Other cheats divider |
| `controller` | not offered: it made the player's pad run arbitrary HaloScript read from a `cheats.txt` on the developer's drive, which a retail game does not have, and retail has no HaloScript compiler to turn such text into script. It stays out until a script runtime could host it |
| The other classic menus | Game, Missions, Multiplayer and Switch BSP, and the per-level teleports, are covered by Game, Load level, World > Switch BSP and Player > Teleport, not repeated as cheats |
| Help text | each row's `about` says what it does in short; the debug build has none, so none was copied |

A drop makes an object on this machine, which nothing here replicates to a
networked game's guests, so Drop Objects follows the commands' policy, not
the switches': refused wherever the simulation cheats are, and on a networked
host as well. The Cheats row, the Drop Objects page, each submenu and each
item (the last three are what search and favourites open directly) are
greyed unless all three hold:

- `sim.session` allows host writes;
- `cheat.list` does not refuse the commands: its own `refused`, or the
  `refused` of a cheat whose `reach` is `command`. A list with no such
  cheat, or one that gives no `reach`, refuses; no cheat is taken for a
  command by its name;
- `session.status` shows a running game.

A query that fails or has not answered counts as a refusal.

## Not built

- infinite plasma heat: the heat fields are not researched;
- teleport to the crosshair: it needs calls into the game (ray casts) that these cheats do not make yet;
- kill all enemies: the only delete, `world.object.delete`, is an editor
  edit that frees the object without telling the AI that owns it, so it is
  not offered for an actor;
- low gravity: our Low Gravity skull already owns the gravity constant, and
  two writers would fight over it.

## Verification

On a local headless game through `h2 agent`, `cheat.list` gave the 22
cheats, each of the eight classic switches turned on and off, a networked
host refused its commands, and `super_jump` multiplied a player's jump
velocity by four against the reference. The other cheats' effects have not
each been checked in play, and the menu's overlay has not been checked in a
window.

The tick scope is thread-local and held across the game tick's guest call,
so it relies on that call running on the polling thread.
