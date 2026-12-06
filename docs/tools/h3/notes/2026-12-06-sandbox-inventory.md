# Halo 3 multiplayer sandbox: inventory (2026-12-06)

What [sandbox-audit.md](../sandbox-audit.md) rests on: every `weap`, `eqip`, `vehi` and `bipd` tag of the 11 multiplayer maps on the retail disc (`disc/halo3.iso`), with how many each map's scenario places and whether its Forge palette lists it. Base: master `8f28cd45d5` and the sandbox branch.

Reproduce: `python3 -I scripts/h3-sandbox-inventory.py disc/halo3.iso > /tmp/inv.tsv` (columns: map, group, path, placed, forge, vehicle type block). A second argument lists other groups (`mode,jmad,chdt`).

Maps: chill (Narrows), construct, cyberdyne (The Pit), deadlock (High Ground), guardian, isolation, riverworld (Valhalla), salvation (Epitaph), shrine (Sandtrap), snowbound, zanzibar (Last Resort). The tag counts below sum over them: maps holding the tag, placements, maps whose Forge palette lists it.

## How the script reads a map

| Read | Where |
|---|---|
| XDVDFS root | `0x0FD90000` of the XGD2 image; `maps\*.map` |
| Multiplayer map | header map type 1 |
| Placements | the `scnr` object placement blocks at `+0xd4`, `+0xec`, `+0x104`, `+0x11c` (`0x74`, `0xa8`, `0x8c`, `0xa8` each), palette index at `+0`, through their palettes at `+0xe0`, `+0xf8`, `+0x110`, `+0x128` (`0x30` each, tag reference datum at `+12`); a placement counts for the tag its palette entry names |
| Forge palette | `scnr +0x1e8`, `+0x1f4`, `+0x200` |
| Vehicle kind | the filled `vehi` type block of `+0x310 + 12k` |

## Bipeds

| Tag | Maps | Placed |
|---|---|---|
| `objects\characters\masterchief\mp_masterchief\mp_masterchief` | 11 | 0 (globals) |
| `objects\characters\elite\mp_elite\mp_elite` | 11 | 0 (globals) |
| `objects\characters\monitor\monitor_editor` | 11 | 0 (Forge) |
| `masterchief`, `elite` (campaign) | 1 | 0 |

## Weapons

| Tag | Maps | Placed | Forge |
|---|---|---|---|
| battle_rifle | 11 | 81 | 11 |
| spike_rifle | 11 | 45 | 11 |
| smg | 11 | 29 | 11 |
| brute_shot | 11 | 27 | 11 |
| excavator (mauler) | 8 | 26 | 8 |
| assault_rifle | 11 | 17 | 11 |
| plasma_pistol | 11 | 17 | 11 |
| plasma_rifle | 8 | 16 | 8 |
| shotgun | 11 | 14 | 11 |
| needler | 11 | 13 | 11 |
| sniper_rifle | 11 | 13 | 11 |
| covenant_carbine | 8 | 13 | 6 |
| magnum | 11 | 9 | 11 |
| spartan_laser | 11 | 7 | 11 |
| rocket_launcher | 11 | 6 | 11 |
| missile_pod | 5 | 5 | 5 |
| gravity_hammer | 11 | 3 | 11 |
| energy_blade | 11 | 2 | 11 |
| beam_rifle | 11 | 1 | 11 |
| flamethrower | 7 | 1 | 7 |
| sentinel_gun | 10 | 0 | 10 |
| flak_cannon (fuel rod) | 6 | 0 | 6 |
| flag, ball, assault_bomb | 11 | 0 | 0 |
| machinegun_turret, `_integrated` | 11 | 0 | 0 |
| plasma_cannon, `_integrated` | 5 | 0 | 0 |

Vehicle weapons (no placement of their own): `banshee_gun` 5, `chopper_gun` 5, `ghost_gun` 8, `hornet_missile` 4, `mongoose_horn` 11, `warthog_horn` 6, warthog `chaingun_turret` and `gauss_turret` 6, scorpion `cannon_turret` and `anti_infantry_turret` 4, wraith `mortar_turret`, `anti_air_turret`, `wraith_anti_infantry_turret` 4, `shade_turret` 3, mauler `anti_infantry` 3; Sandtrap's `behemoth_chaingun_turret`, `behemoth_horn`, `shrine_defender_minelayer`; Snowbound's `cov_defender_integrated`; Last Resort's `security_camera`.

## Equipment

| Tag | Maps | Placed | Forge |
|---|---|---|---|
| frag_grenade | 11 | 92 | 11 |
| plasma_grenade | 11 | 58 | 11 |
| claymore_grenade (spike) | 11 | 34 | 11 |
| firebomb_grenade | 11 | 0 | 11 |
| bubbleshield_equipment | 11 | 12 | 11 |
| powerdrain_equipment | 11 | 12 | 11 |
| regenerator_equipment | 11 | 7 | 11 |
| powerup_blue | 11 | 7 | 11 |
| powerup_red | 11 | 6 | 11 |
| gravlift_equipment | 11 | 3 | 11 |
| jammer_equipment | 11 | 2 | 11 |
| superflare_equipment | 11 | 2 | 11 |
| tripmine_equipment | 11 | 2 | 11 |
| powerup_yellow | 11 | 0 | 11 |
| instantcover_equipment_mp | 10 | 0 | 10 |
| instantcover_equipment | 4 | 0 | 0 |
| invincibility_equipment | 1 | 0 | 0 |
| ammunition (`br_ammo`, `needler_ammo`, `pistol_ammo`, `rocket_launcher_ammo`, `shotgun_ammo`, `smg_ammo`, `sniper_rifle_ammo`) | 11 | 0 | 0 |

## Vehicles

| Tag | Type block | Maps | Placed | Forge |
|---|---|---|---|---|
| mongoose | human_jeep | 11 | 18 | 11 |
| warthog | human_jeep | 6 | 10 | 5 |
| warthog_gauss | human_jeep | 3 | 0 | 3 |
| machinegun_turret | turret | 11 | 9 | 11 |
| ghost | alien_scout | 8 | 5 | 8 |
| banshee | alien_fighter | 5 | 3 | 4 |
| wraith | alien_scout | 4 | 2 | 4 |
| brute_chopper | chopper | 5 | 2 | 5 |
| scorpion | human_tank | 4 | 0 | 4 |
| hornet | vtol | 4 | 0 | 3 |
| plasma_cannon | turret | 5 | 0 | 5 |
| mauler (Prowler) | alien_scout | 3 | 0 | 3 |
| shade | turret | 3 | 0 | 0 |
| shrine `behemoth` (Elephant) | human_tank | 1 | 2 | 0 |
| shrine `shrine_defender` | turret | 1 | 6 | 0 |
| snowbound `cov_defender` | turret | 1 | 9 | 0 |
| cyberdyne `security_camera` | turret | 1 | 6 | 0 |

Turrets attached by model variants (no placement): warthog `chaingun`, `gauss`, `troop` (6 maps); scorpion `cannon`, `anti_infantry` (4); wraith `mortar`, `anti_air`, `anti_infantry`, `anti_infantry_anti_air_wraith` (4); mauler `anti_infantry` (3); `behemoth_turret` (1).
