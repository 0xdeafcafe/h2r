# Halo 3 game types as rules scripts

Status: Built as scripts and scenarios, not played. Nine scripts in `content/halo3/rules/`, listed by the `halo3` package (`content/halo3/package.toml`); the checks run with `scripts/h3-rules-check.sh`. Four are scripted game types (Slayer, Juggernaut, Infection, VIP); five are settings scripts that play Halo 2's engine game under Halo 3's defaults (Capture the Flag, Assault, Oddball, King of the Hill, Territories). Forge is not a game type here: it is the sandbox editor and has its own design (`docs/extensions/forge/`).

The language, checks and scenarios are those of [rules-engine.md](rules-engine.md). Retail source for every value below is the `sily` setting tags of `maps/mainmenu.map`, read with `cargo xtask probe h3-gametype-settings` ([the table](notes/2026-12-06-h3-game-variant-settings.md)). The retail XEX was not read: the option names settle the rules below, and where a name does not, the probe's usage says so.

## The scripts

| Script | Type | Halo 3 rules it carries | Differs from Halo 2's script by |
|---|---|---|---|
| `h3_slayer.rules` | slayer | kill, death, suicide, betrayal and leader points, 15 to win, no time limit | 15 to win (Halo 2: 25); a death and a leader-kill score; no time limit (Halo 2: 8 minutes) |
| `h3_juggernaut.rules` | juggernaut | six scoring events, first and next Juggernaut selection, next delay, destination zones | scoring by event (Juggernaut kill 1, kill as Juggernaut 1, other kill 0, arrival 0); the next Juggernaut chosen by `killer`, `unchanged` or `random`; the first by `random`, first kill or first death; 10 to win (Halo 2: 15) |
| `h3_infection.rules` | slayer, 2 teams | first zombies as 25%, 50% or 1 to 15, next zombie choice, kill, infection, last man, suicide, betrayal scoring | Halo 3's scoring (a human's kill of a zombie scores) and first-zombie rules; the repo's `infection.rules` pays only the infector |
| `h3_vip.rules` | party, 2 teams | selection `random`, `next kill`, `unchanged`; single VIP; scoring takedown, arrival, VIP betrayal; round end on death; destination zones | the role stays with its player by default and passes only by `selection`; a takedown is 1 (the repo's `vip.rules`: 3); a non-VIP kill scores 0 |
| `h3_ctf.rules` | ctf, `uses` | 15 captures, no time limit, 30 s idle return | 15 to win (Halo 2: 3); no time limit (Halo 2: 8 minutes) |
| `h3_assault.rules` | assault, `uses` | 15 to win, instant arm, no time limit | arming time 0 (Halo 2: 5 s); 15 to win (Halo 2: 3) |
| `h3_oddball.rules` | oddball, `uses` | 50 points, one ball, no time limit | 50 to win (Halo 2: 120) |
| `h3_king_of_the_hill.rules` | koth, `uses` | 50 points, hill never moves, no time limit | 50 to win (Halo 2: 120); no hill move (Halo 2: each minute) |
| `h3_territories.rules` | territories, `uses` | teams, no time limit | no time limit (Halo 2: 8 minutes) |

Halo 2's values in the last column are the stock record of each type (`h2 rules settings` of a `uses` script with no settings block). Each script's header comment lists the tag, its default and the Halo 2 value, one line a setting.

## Scoring tags the scripted types read

| Type | Tag (default) | Option here |
|---|---|---|
| Slayer | `slayer_points_kill` 1, `_death` 0, `_suicide` -1, `_betrayal` -1, `_leader` 0 | `kill_points`, `death_points`, `suicide_points`, `betrayal_points`, `leader_points` (each -10 to 10) |
| Juggernaut | `juggernaut_scoring_kill` 0, `_jugg_kill` 1, `_kill_as_jugg` 1, `_arrival` 0, `_suicide` -1, `_betrayal` -1 | `kill_points`, `jugg_kill_points`, `kill_as_jugg_points`, `arrival_points`, `suicide_cost`, `betrayal_cost` (a cost is points lost, 0 to 3) |
| Juggernaut | `juggernaut_selection_initial`, `_next`, `_next_delay` 3 s | `initial`, `next`, `next_delay` |
| Infection | `infection_scoring_kill` 1, `_infection` 1, `_last_man` 0, `_suicide` -1, `_betrayal` -1; `infection_inital_count` 25%; `infection_next_zombie` winner | `kill_points`, `infection_points`, `last_man_points`, `suicide_cost`, `betrayal_cost`, `first_zombies`, `next_zombie` |
| VIP | `vip_scoring_kill` 0, `_takedown` 1, `_vip_kill` 0, `_death` 0, `_arrival` 1, `_suicide` 0, `_vip_betrayal` -1, `_betrayal` 0; `vip_selection` unchanged | the same names, `vip_betrayal_cost`, `selection` |

An option is at most 32 bits in all, so a point option is 0 to 7 where the tag allows -10 to 10, and a penalty is a cost of 0 to 3; Slayer, with fewer options, keeps the tag's -10 to 10. A tag value outside that range cannot be set in the script.

## Language gaps

Each is named at the top of the script it affects. None is faked.

| Halo 3 rule | Missing read or action | Where |
|---|---|---|
| Assist, headshot, beatdown, assassination, splatter, sticky and spree points; elimination points | `on kill` carries a victim and a killer only: no assist, damage kind, medal or spree event | Slayer |
| Team scoring `min` and `max` | a team's score is the engine's sum; no action sets a team score | Slayer, Oddball, King |
| Suicide and betrayal respawn penalty (seconds) | only `variant.respawn_time` reads; no per-player respawn time | Slayer |
| Infected team switching | `set_team` is untraced (`h2 rules check` lists it as unhostable): a host refuses Infection | Infection |
| A human infected by the world (a fall, a vehicle) | `on kill` has no cause; a death with no killer is a suicide | Infection |
| The haven, held against a clock in the last phase | no read for a zone a team holds against a time; no level places one (below) | Infection |
| Zombie, Juggernaut and VIP traits (speed, shields, damage, the aura) | `role_traits` is listed untraced and its values are in the XEX; the VIP's influence radius (3 to 16 units) has no read or action | Infection, Juggernaut, VIP |
| `killed by` next Juggernaut; `single VIP`; VIP `next kill` | the tag names do not settle the rule: `killed by` plays as `killer`, `single VIP` makes team 0's VIP the only one, `next kill` gives the role to the team's next killer | Juggernaut, VIP |
| `allied against`, `respawn` of a Juggernaut | no team rule for a role | Juggernaut |
| Zone movement `on switch`, 1 to 5 minute moves | no read says a switch happened; a move time here is at most 30 s (an option's bits) | Juggernaut, VIP |
| Kill, ball kill and carrier kill points in Oddball; outside, uncontested and kill points in King; capture time, lock, one-sided in Territories; disarm, fuse, reset times in Assault; sudden death | the Halo 2 settings and the engine games carry none of them | the settings scripts |

## Halo 3 levels

Every one of the eleven multiplayer maps on the disc places each objective kind, so each script has something to play on, once the level's objects are written as labelled zones and flags for the Halo 2 engine. Counts are placements of the kind in the map's `scnr` scenery and crate blocks (`objects\multi\<game>\...`), read with the census scripts of `scripts/`; game-engine flags are `0` (every game) except Cyberdyne's territories spawns (flags `0x20`) and one of Isolation's oddball placements (`0x4`).

| Map | Flag spawns | Bomb spawns | Ball spawns | Hills | Territories | Juggernaut destinations | VIP destinations | Infection havens |
|---|---|---|---|---|---|---|---|---|
| chill | 2 | 3 | 4 | 3 | 10 | 5 | 5 | 0 |
| construct | 2 | 3 | 3 | 4 | 6 | 5 | 4 | 0 |
| cyberdyne | 2 | 3 | 4 | 3 | 10 | 6 | 5 | 0 |
| deadlock | 2 | 3 | 5 | 4 | 10 | 6 | 6 | 0 |
| guardian | 2 | 3 | 5 | 4 | 10 | 5 | 5 | 0 |
| isolation | 2 | 3 | 3 | 3 | 5 | 4 | 4 | 0 |
| riverworld | 2 | 3 | 3 | 3 | 10 | 5 | 8 | 0 |
| salvation | 2 | 3 | 5 | 4 | 10 | 6 | 5 | 0 |
| shrine | 3 | 4 | 3 | 4 | 10 | 5 | 4 | 0 |
| snowbound | 2 | 3 | 4 | 5 | 10 | 5 | 5 | 0 |
| zanzibar | 2 | 3 | 3 | 5 | 10 | 5 | 5 | 0 |

The Infection haven crate (`infection_haven_static`) is in the palette of Guardian and no map places one. Whether the importer (`h2 import halo3`, [import.md](../../games/h3/import.md)) writes netgame flags labelled `juggernaut_destination` and `vip_destination` was not checked; the scripts declare `at most 8` zones, so on a level without them they run with no arrival score.

## Checks

`scripts/h3-rules-check.sh` runs `rules check` on each script, `rules settings` on each settings script and `rules run` of every file in `content/halo3/rules/scenarios/` against its `.expected` output (`--bless` rewrites them). A scenario takes its script's name by prefix (`h3_vip_takedown.json` runs `h3_vip.rules`). A script that draws (the first Juggernaut, the first zombie) fixes the `seed` that gives the draw its test needs; changing a script changes its draws, so a changed script's scenarios are made again, not only blessed.

| Script | Scenarios (one rule each) |
|---|---|
| Slayer | scoring (kill, teammate kill, suicide, a kill with no killer), leader and death points |
| Juggernaut | first Juggernaut, takeover after the delay, a kill as Juggernaut, another kill, suicide, arrival and the destination moving, first kill, first death, unchanged |
| Infection | first zombie (25%), half, three, infection and a human's kill, betrayal and suicide, zombies win, humans win with last man points |
| VIP | takedown, selection random, selection next kill, VIP betrayal, VIP and other kill points with death points, suicide, round end on death, score limit, single VIP, arrival |
| Settings scripts | `<script>.settings` (the values the script sets) and `plays` (the script runs over a kill) |

Not covered by a scenario: the options of Juggernaut and Infection that need a second round (`next_zombie` winner, chump and unchanged choose from the last round; the scenario has no round restart that keeps the scores), the Juggernaut `random` next selection, and the zone moves by timer. The scripts are unplayed: a host runs `h2 rules` scripts only for the entries listed `named`, and Infection needs `set_team`.
