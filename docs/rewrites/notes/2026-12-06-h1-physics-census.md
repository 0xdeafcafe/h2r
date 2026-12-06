# Halo 1 physics: disc census and type routines (2026-12-06)

Evidence for [h1-physics](../h1-physics.md), slice 2. Commit 27b869a933.
The Halo 1 disc (`disc/halo1.iso`, 24 maps, `ui` included), its
`default.xbe` read with `h2 disasm`.

Reproduce:

```sh
H1_ISO=disc/halo1.iso cargo xtask test -p sim-h1 --disc -E 'test(h1_census)'
H1_ISO=disc/halo1.iso cargo xtask test -p sim-h1 --disc -E 'test(h1_oracle_control)'
h2 extract-xbe disc/halo1.iso <out>; h2 disasm <out> 0x39450 400
```

The tables below were read from the disc with a read-only script over the
same offsets as `tests/h1_census.rs`, before the test first ran.

## Type word against vehicle

The jump table at `0x39cf8` (**E**) holds `0x399aa`, `0x399c5`, `0x399e0`,
`0x39b20`, `0x39b3f`, `0x39b63`, `0x39b7f` for types 0 to 6; each case calls
the routine below. 25 distinct `vehi` names.

| Type | Routine | Vehicles (`vehi +0x2f4`) | Name |
|---|---|---|---|
| 0 | `0x392e0` | scorpion, scorpion_mp, scorpion_cinematic | tank: confirmed |
| 1 | `0x391c0` | warthog, `cinematics\props\b30_falling_box` (the warthog's `phys`) | jeep: confirmed |
| 2 | `0x38e90` | none | boat: no vehicle, slice 12 skips it |
| 3 | `0x38ac0` | pelican (and `_astral`, `_crashing`), c_dropship, fighterbomber | plane: confirmed (the dropships) |
| 4 | `0x37ff0` | ghost, ghost_mp, wraith | scout (hover): confirmed |
| 5 | `0x37f80` | banshee (and `_cinematic`, `_oldplayback`), lifepod, lifepod_entry, `lifepod_atmosphere_entry` | fighter: confirmed |
| 6 | none (`0x84d40` direct, `0x39b92`) | c gun turret; a10's chair pilot, chair pod, cryotube; `scenery\halo\halo`; lifepod_docked | turret: confirmed |

Vehicle flags (`vehi +0x2f0`): tank `0x8d1`, jeep `0xcd1`, scout `0x28c5`
(wraith) and `0x29c5` (ghost), fighter `0x1984` (banshee) and `0x1804` or
`0x4` (lifepods), plane `0x4`, turret `0xc0` or `0`. A name holds one row on
every map it is on.

## The `phys` tags

| `phys` | Vehicles | Radius (`+0x00`) | Powered (`+0x68`), flags | Mass points (`+0x74`) |
|---|---|---|---|---|
| warthog | warthog, b30_falling_box | -1 | 2, `0x1` `0x1` | 15 |
| scorpion | scorpion (3 tags) | -1 | 2, `0x1` `0x1` | 18 |
| ghost | ghost, ghost_mp | -1 | 2, `0x40` `0x40` | 5 |
| wraith | wraith | -1 | 2, `0x40` `0x40` | 15 |
| banshee | banshee, banshee_cinematic | -1 | 2, `0x40` `0x40` | 22 |
| c gun turret | c gun turret | -1 | 2, `0x1` `0x1` | 4 |
| pelican | pelican (4 tags) | **4** | 0 | 19 |
| fighterbomber | fighterbomber | **4** | 0 | 18 |
| c_dropship | c_dropship | **4** | 0 | 11 |
| lifepod | lifepod | **1** | 0 | 4 |
| banshee_oldplayback | banshee_oldplayback, lifepod_entry | **1** | 2, `0x40` `0x40` | 11 |
| none | the six type 6 props, lifepod_atmosphere_entry | - | - | - |

Every powered mass point count is 0 or 2, and every point's powered index
(`+0x20`) is -1, 0 or 1. Friction types (`+0x5c`) seen: 0 to 3. Every
powered flags word is `0x1` (ground friction: wheels, treads, the turret's
legs) or `0x40` (antigravity: ghost, wraith, banshee).

**Positive radius.** Seven vehicles take the single-routine path
(`0x824b0`, the branch of `0x84d40` on `phys +0x00`, **E**): every type 3
vehicle, and three type 5 (lifepod, lifepod_entry, banshee_oldplayback).
`0x37f80` also branches on the same word (`fcomp` against `0x1f0a68`, then
`0x37760` or `0x37ab0`, **E**). The design's "refused by name until the
census finds one" no longer holds: the pelican and the Covenant dropship
need `0x824b0` (or the converter refuses them).

**No `phys`.** Eight `vehi` name none (`+0x8c` is -1): the type 6 props and
`lifepod_atmosphere_entry` (type 5). `0x39450` tests `vehi +0x8c` against
-1 at `0x398df` and `0x3996a` and skips the type switch and the physics
(**E**), so they never move by physics.

## Bipeds

43 distinct `bipd` names; none names a `phys` (`+0x8c` is -1 on all).
Flags (`bipd +0x2f4`):

| Flags | Bipeds |
|---|---|
| `0x202` | cyborg, cyborg_mp, cyborg_unarmed |
| `0x2` | cyborg_cinematic |
| `0x200` | marine, marine_armored (3 tags), elite (3 tags), grunt (2), jackal (2), hunter, flood combat (2), floodcarrier, crewman, johnson |
| `0x0` | captain (4 tags), cortana (2), pilot, the wounded marines (3), marine_plasma_rifle, marine unarmed, marine_suicidal, flood_captain, invisible damage detector |
| `0x1c` | sentinel |
| `0x3c` | monitor, monitor_no_light |
| `0x1d` | engineer |
| `0x18` | `vehicles\c_dropship\cd_gun\cd_gun` |
| `0x5f9`, `0xdf9` | flood_infection, flood_infection nopop |

Bit 1 is the player's (the cyborgs) and bit 9 most AI combatants'; bits 2
to 5 are on the flying bipeds (sentinel, monitor, engineer) and the
dropship's gun. Bit names are **S** until the biped slices read them in
`0x4c980`'s callees.

## Materials

`matg +0x194` holds 32 rows on every map but `ui` (0). The block that
follows (`+0x1a0`) starts `0x6f00` bytes later: 32 rows of `0x374` and
`0x80` bytes more (**S**: the stride; the `0x80` is the rows' own blocks).

## The vehicle update on the rig

`0x39450` takes the handle in `ecx` and reserves `0x3280` bytes of stack
(`0x1d130`). What it reads (**E**, `0x39450` to `0x39c64`):

| Object | Read for |
|---|---|
| `+0x04` | bit 5 cleared when any input moves; bit 24 skips the ceiling |
| `+0x0c` to `+0x44` | pose, velocity, forward, up, angular |
| `+0xcc` | a parent: not -1 zeroes the velocities and skips the update |
| `+0xc8` | a handle chain walked below the game globals' height (`vehi +0x2f0` flag `0x40`) |
| `+0x1b8` | unit control flags (bit 0, bit 1) |
| `+0x1d4` to `+0x1dc` | the aim vector, to the heading by `fpatan` |
| `+0x228`, `+0x22c` | forward and left throttle |
| `+0x2e8`, `+0x2ec` | two more control words (flags 4 and 8 of `vehi +0x2f0`) |
| `+0x424` to `+0x42a` | vehicle flags, a timer, the flip state and ticks |
| `+0x42c`, `+0x430`, `+0x434` | speed, slide, turn: approached from the throttle by `0x80e10` and `0x80e80` |

| `vehi` | Read for |
|---|---|
| `+0x2f0`, `+0x2f4` | flags, type |
| `+0x2f8` to `+0x330` | speeds, accelerations, turn limits (times `0x1f0b40`) |
| `+0x340`, `+0x344` | the flipping angular velocity bounds |

Callees beyond the type routines: `0x11270`, `0x11180` (vector maths),
`0x80e10`, `0x80e80`, then the tail `0x37330`, `0x369f0`, `0x37520`,
`0x35630` (`0x36870` and `0x369f0` when `+0x426` is positive). Globals: the
scenario cell `0x39be58` (`+0x10`, `+0x14`, the ceiling for types 3 and 5:
`1 << type & 0x28`) and the game globals `0x39be4c` (`+0x18c`).

The cases (`tests/h1_oracle_control.rs`) run each type routine as `0x39450`
calls it and script `+0x42c`, `+0x434` and `+0x228` in place of the head:

| Type | Call (**E**, the switch case) | Case |
|---|---|---|
| 0, 1 | stack (handle, points), `edi` inputs; `ret 8` | scorpion, warthog (b40) |
| 3 | stack (handle, inputs, points); `ret 0xc` | pelican, c_dropship (b40) |
| 4 | stack (handle, heading, inputs, points); `ret 0x10` | ghost, wraith (b40) |
| 5 | `esi` handle, `ecx` points, `edx` inputs | banshee (b40), lifepod (a30) |
| 6 | `0x84d40` (handle, 0, points, 0, 0) | c gun turret (b40) |

Each runs 60 ticks twice and checks the runs are bit-identical. Routines
answered: the rig's set (`0x171f10`, `0x86720`, `0x1721b0`, `0x17a8b0`,
`0x8ddf0`, `0x8e970`, `0x8d320`). The hover routine calls the water depth
`0x58020` on the object's location (`+0x48`) before anything else; the
plane calls `0x37080` after `0x84d40`. Whether each runs through on the
rig is unrecorded until the cases first run on the disc.

## The S roles

| Role (reference note) | State | Why |
|---|---|---|
| Type names (tank, jeep, boat, plane, scout, fighter, turret) | confirmed | the census table above |
| Type 2 exists | refuted | no `vehi` of type 2 |
| The converter refuses a positive radius | refuted as a plan | seven vehicles have one |
| `0x37f80`'s helpers `0x37760`, `0x37ab0` | split confirmed | `0x37f80` picks one by the radius sign |
| Type routines fill the powered inputs, `0x60` each | confirmed for 0, 1 | `0x391c0`, `0x392e0` write `+0`, `+0x1c` to `+0x28` and `+0x60`, `+0x7c` to `+0x88`, only when `phys +0x68` is 2 |
| Flight ceiling for types 3 and 5 | confirmed | the `0x28` mask at `0x39a71` |
| Tail roles (`0x37330`, `0x369f0`, `0x37520`, `0x35630`) | unverified | not run; call order only |
| Staged path roles (`0x81900` ... `0x846e0`) | unverified | needs level 1 cases |
| Feature routine roles (`0x171f10`, `0x86720`, `0x864c0`) | unverified | the rig answers them; no case tells them apart |
| Biped stage roles (`0x4b580`, `0x428f0`, `0x478d0`, `0x48090`, `0x4a9f0`, `0x4b000` ...) | unverified | no biped run in this slice |
| Biped flag names | unverified | census values only |
| x87 control word `0x027f` | unverified | the game thread is not observed |
