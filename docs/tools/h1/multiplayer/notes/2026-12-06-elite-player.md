# The Elite player in the Halo 1 sandbox: graph lookups, 2026-12-06

Evidence for [multiplayer-sandbox.md](../multiplayer-sandbox.md), "The Elite".
Measured at commit `ac5e97ea8c` on the owner's store
(`/Volumes/Builds/scratch-h1import/data/tags`, Halo 2 extracted, Halo 1 imported
at asset converter 15, objects 17).

## How it was read

```sh
h2 tags build <store> 'halo1\levels\test\bloodgulch\bloodgulch' --sandbox halo1 \
  --sandboxes content/halo1/sandboxes --out bg-halo1.map
h2 tags build <store> 'halo1\levels\test\bloodgulch\bloodgulch' --sandbox halo2 \
  --sandboxes content/core/sandboxes --out bg-halo2.map
```

Each built map's `jmad` mode tree (`+0x34` modes, `0x14`; class `+4`, `0x14`;
type `+4`, `0x34`; actions `+4` and overlays `+0xc`, 8 bytes) was read and
each lookup made as `0x1db170`/`0x1dbc80` make it: the exact mode, class and
type, then `any` for each (`engine::animation_manager::graph_lookup`). The
Halo 1 sandbox build holds `objects\characters\elite\elite` (151,448 bytes),
the graph `elite_mp` names. Halo 1's AI elite graph
(`halo1\characters\elite\elite.jmad`) was read from the store's names only:
no Halo 1 campaign level built with the installed `h2` (`a30`, `b30`: "elements
of 0x64, the definition 0x22").

## Weapons (mode `combat`)

Class and type are the converted weapon's `weap +0x288`, `+0x28c`.

| Weapon | Class/type | Cyborg `idle` | `elite` `idle` | `elite` `throw_grenade` | `elite` `fire_1` overlay |
|---|---|---|---|---|---|
| assault rifle | `rifle/ar` | `combat:rifle:any` | `combat:rifle:any` | `combat:rifle:any` | `combat:rifle:any` |
| pistol | `pistol/hp` | `combat:pistol:any` | `combat:pistol:any` | `combat:pistol:any` | `combat:pistol:hp` |
| shotgun | `rifle/sg` | `combat:rifle:any` | `combat:rifle:any` | `combat:rifle:any` | `combat:rifle:sg` |
| plasma rifle | `rifle/pr` | `combat:rifle:any` | `combat:rifle:any` | `combat:rifle:any` | `combat:rifle:any` |
| rocket launcher | `missile/rl` | `combat:missile:any` | `combat:missile:any` | `combat:missile:any` | `combat:missile:any` |
| sniper rifle | `rifle/sr` | `combat:rifle:any` | `combat:rifle:any` | `combat:rifle:any` | `combat:rifle:sr` |
| plasma pistol | `pistol/pp` | `combat:pistol:any` | `combat:pistol:any` | `combat:pistol:any` | `combat:pistol:pp` |

`elite` finds no `throw_grenade` under `crouch` (the cyborg does) and no
`melee_strike_1` overlay: Halo 2's Elite melees with its `melee` action.
`combat:rifle:any` on `elite` holds `idle`, the moves, turns, `airborne`,
landings, `melee`, `throw_grenade` and the overlays `aim_still_*`,
`aim_move_*`, `fire_1`, `fire_2`, `reload_1`, `ready`, `put_away`,
`overheating`, `overheated`. The cyborg's adds `stunned_*`.

The Halo 1 AI elite graph names the classes `pistol`, `rifle`, `sword`,
`unarmed` and no `missile`.

## Seats

| Halo 1 seat (converted label) | Cyborg | `elite` |
|---|---|---|
| warthog `warthog_d` | enter, idle, exit | enter, idle, exit |
| warthog `warthog_p` | enter, exit | enter, idle, exit |
| warthog `warthog_g` | enter, exit | enter, exit |
| ghost `ghost_d` | enter, idle, exit | enter, idle, exit |
| scorpion `scorpion_d` | enter, idle, exit | enter, idle, exit |
| scorpion `scorpion_p_lf` | enter, exit | enter, idle, exit |
| scorpion `scorpionrf`, `scorpionlb`, `scorpionrb` | enter, exit | none |
| scorpion `scorpion_p_rf`, `_p_lb`, `_p_rb` | | enter, idle, exit |

The Halo 1 AI elite graph names `banshee_d`, `ghost_d`, `guntower_d`,
`warthog_d`, `warthog_g`, `wraith_driver`, `s_driver`, `s_gunner`,
`s_rider`, `w_rider` and no `warthog_p`, `scorpion_d` or `c_turret_ap_d`.

## Left-hand grips (class `+0xc`, the unit's marker then the weapon's)

| Graph | Key | Pair |
|---|---|---|
| cyborg | `combat:rifle:*` | `left hand`, `left hand cyborg` |
| `elite` | `combat:rifle:*` | `left_hand_elite`, `left_hand_elite` |
| `elite` | `crouch:rifle:*` | `left_hand_elite`, `left_hand` |
| `elite` | `combat:support:*` | `left_hand_elite`, `left_hand`; `right_hand_elite`, `right_hand` |

Markers: Halo 1's rifles carry `left hand cyborg` and `left hand marine` and
no `left_hand_elite`; the retail battle rifle carries `left_hand` and
`left_hand_elite`. The Halo 2 sandbox build's `dervish` names
`right_hand_elite` and `left_hand_elite` as its hands.

## Vitality (`hlmt +0x60` element 0: body `+0x28`, shield `+0x8c`)

| Source biped before the sandbox build | Body | Shield |
|---|---|---|
| `halo1\characters\cyborg_mp\cyborg_mp` | 75 | 75 |
| `objects\characters\masterchief\masterchief_mp` | 45 | 70 |
| `objects\characters\elite\elite_mp` | 45 | 70 |

The 90 body and 60 shield in `content/halo1/sandboxes/halo1.sandbox.yaml` are
the owner’s multiplayer balance choice, using the cyborg’s 150-point budget.

The maxima live in the model referenced by `bipd +0x34`. The workspace
build edits its loose-tag copy. The standalone converter edits its pinned
copy. The intermediate set for store import retains the retail template.

The Blood Gulch sandbox build above, with the Elite arms present in the
store, produces 5,404 tags. In Studio, read `matg.player_representations`,
follow each `unit` to its `model`, and read `block +0x60[0]` in that model.
Interpret Studio’s words at `+0x28` and `+0x8c` as little-endian floats.

| Built representation | Unit | Body | Shield | Total |
|---|---|---:|---:|---:|
| 2 | `cyborg_mp` | 75 | 75 | 150 |
| 3 | `elite_mp` | 90 | 60 | 150 |

## First-person eye height

Measured on the Elite lane at `c0aad7de93`. Studio’s `tag.read` on Ascension
and converted Blood Gulch gives these distances in world units. The same
two floats agree in all 27 extracted `elite_mp.bipd` variants.

| Source biped | Standing (`bipd +0x218`) | Crouching (`bipd +0x21c`) |
|---|---:|---:|
| Halo 2 `objects\characters\elite\elite_mp` | 0.62 | 0.45 |
| Halo 1 `halo1\characters\cyborg_mp\cyborg_mp` | 0.62 | 0.35 |

The first-person camera reaches `0xcafc0` through `0x23c110` and `0x23bd70`.
On foot the eye routine reads the spawned biped’s definition, interpolates
between these fields by the crouch fraction at object `+0x2c4`, and applies
the object scale at `+0xa0`. Representation 3 supplies the Elite’s own definition.
