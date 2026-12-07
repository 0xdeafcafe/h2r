# First-person rig facts from the retail XBE and tags (2026-12-03)

Question: the facts the Studio "First person and rig" requirements mark as
unproven (lane L0): which point of each first-person weapon is the grip and
which axis the barrel, how the palette tables are built, how the left arm is
separated, what poses the left weapon and arm in dual wield, which animation
names first person plays, and which `weap` fields pick the biped's mode. It
supports [vr-head-look.md](../vr-head-look.md), "The gun at the hand".

Base: `vr-camera` at 1b603297f3. Sources: the retail `default.xbe` and the
`halo2.iso` maps only (27 disc maps; the Map Pack is not read). Field names
follow the repo's tag definitions (`crates/formats/tag-defs-data/defs/*.txt`). No
game was run, so nothing here is a run-time reading. Units: world units (wu);
cm is `wu x 304.8` at world scale 1.

## What changes the requirements

| Topic | Requirement assumed | Retail |
|---|---|---|
| Grip | node 0 of every first-person weapon is the grip | true for 10 of 20 models; the plasma pistol, rocket launcher, shotgun, sniper rifle, carbine, flag, sentinel beam, jackal shield and fuel rod hold their hand 12 to 52 cm from node 0 (table below) |
| Barrel | node 0's +x is the barrel | true on every model with a muzzle marker: `primary_trigger`'s forward is node 0's +x exactly (16 of 16). The bore sits 5 to 22 cm above or below the hand, parallel to +x |
| Left arm (Chief) | split by region or by node | not by region: the Chief's `left` region also holds the whole right hand. By node it is clean: no vertex and no triangle mixes `l_*` and `r_*` nodes |
| Left arm (Arbiter) | as above | by region: `l_arm` and `r_arm` are each one side only |
| Left-arm node set | names | the graph says it: node flag `0x20` (and the `jmad +0x5c` mask) marks exactly the `l_*` nodes in every first-person graph |
| Right weapon | the weapon row furthest to the camera's right (`viewmodels::right_weapon_root`) | the row after the arms: slot 0, the unit's weapon at `+0x212`. Slot 1 (`+0x213`) is the left |
| Dual: left weapon pose | not known | its own graph (slot 1), its gun node re-hung from `r_hand` onto `l_hand` with the local pose mirrored in y. Slot 1 writes only the left-arm nodes into the one arms row |
| Dual flag | not known | `weap +0x12c` bit 22 can be dual wielded, bit 23 can only be dual wielded (the jackal shield alone) |

## Grip and barrel per weapon

Each `weap`'s `first_person[0]` (the Chief) `mode` and `jmad`, idle frame 0
(`first_person:idle`). "Fist" is the mean of the right hand's five `*_low`
finger roots, in node 0's frame (x forward, y left, z up). "At node 0" is
`|x| < 3 cm` and `|z| < 9 cm`. Muzzle is the `primary_trigger` marker in
node 0's frame; its forward is node 0's +x on every row that has one. Bore is
the muzzle's z minus the fist's z. Every node 0's graph parent is `r_hand`.
The Arbiter's graphs (`first_person[1]`) agree within 1 cm.

| Weapon | Node 0 | Fist x, y, z (cm) | At node 0 | Muzzle x, y, z (cm) | Bore (cm) |
|---|---|---|---|---|---|
| battle_rifle | `gun` | +1, -4, +2 | yes | +59, +0, +14 | +12 |
| magnum | `gun` | +1, -4, -2 | yes | +17, +0, +8 | +10 |
| needler | `gun` | +1, -3, +0 | yes | +32, +0, -0 | -0 |
| plasma_pistol | `gun` | -12, -4, -8 | **no** | +18, -0, -0 | +8 |
| rocket_launcher | `gun` | +32, -5, -9 | **no** | +86, -4, +11 | +20 |
| shotgun | `gun` | -33, -4, -11 | **no** | +52, +0, -1 | +9 |
| smg | `gun` | -1, -4, -3 | yes | +31, +0, +8 | +11 |
| sniper_rifle | `gun` | -20, -5, -11 | **no** | +120, +0, +2 | +13 |
| plasma_rifle, brute_plasma_rifle | `gun` | -1, -3, +0 | yes | +32, +0, +6 | +6 |
| covenant_carbine | `gun` | -2, -5, -11 | **no** | +88, +0, -5 | +6 |
| brute_shot | `gun` | -2, +0, +8 | yes | +75, +7, -0 | -8 |
| beam_rifle | `gun` | +2, -4, +5 | yes | +139, +0, +0 | -5 |
| sentinel_aggressor_beam (`fp_sentinel_gun`) | `gun` | -42, -3, -8 | **no** | +13, -4, +13 | +21 |
| flak_cannon (fuel rod, 05b) | `gun` | +18, -5, -19 | **no** | +78, -0, +2 | +22 |
| jackal_shield (05a) | `gun` | -12, -4, -8 | **no** | none | - |
| energy_blade | `handle` | -1, -4, +0 | yes | none (blade markers along +x) | - |
| flag | `pole` | -2, -3, +52 | **no** | none (pole along +z) | - |
| ball, assault_bomb | `skull` | -1, -11, -6 | n/a | none | - |

Vehicle and turret `weap`s have null `first_person` entries: no first-person
model. Two-handed models carry a left-hand marker on the weapon (shotgun
`left_hand` on `pump`, rocket launcher `left_hand_cyborg`, flag `left_hand`).

## Palette tables (R6)

| Fact | Address | Value |
|---|---|---|
| Bind per slot | `0x167e86` | slot record = `[0x4e9bc8] + player x 0x20cc + slot x 0x1010 + 0xc` |
| Arms model | `0x167f86..0x167f97`, `0x168064` | `matg +0x13c` block (`+0x138` count), stride `0xbc`, `+0x4` the hands `mode` datum; index by the player's representation |
| Weapon model | `0x167ffd..0x16801e` | `weap +0x2ac` element `+0x4` (`mode`), `+0xc` (`jmad`); element = `0x16898b(representation)` (when `[0x4e6948] +8` is 2, representation 2 maps to 0 and 3 to 1) |
| Name match | `0x1dd4c0` (via `0x1cbdb0`) | for each `mode` node (`+0x48`, stride `0x60`): the first graph node (`jmad +0xc`, stride `0x20`) with the same string ID, else -1. Writes an i32 per node; returns false if any node is missing |
| Tables | `0x168071` arms to `+0x1fc` (count `+0xf8`), `0x1680d4` weapon to `+0xfc` (count `+0xf4`) | 64 entries each (`0x100` bytes); the row gather caps at `0x40` (`0x165ecf`) |
| Bound flags | `0x16808c`, `0x1680f4` | arms bound sets bit 2 (`4`), weapon bit 1 (`2`). The bind starts no animation unless both are set (`0x168167..0x168173`); the arms row needs bit 2 (`0x1660b3`), the weapon row bit 1 (`0x166155`) |
| Order | `0x16774f`, `0x1677ac` | the weapon model is laid first (`+0xfc`), the arms second (`+0x1fc`): arms win a shared slot |

## Arms model and the left-arm split (R27)

| Character | Hands `mode` (`matg` representation) | Nodes | Regions (permutation) | Vertex weight by side |
|---|---|---|---|---|
| Chief (rep 2) | `objects\characters\masterchief\fp\fp` | 37: `base`, `l_/r_` upperarm, forearm, hand, and 5 fingers x 3 | `left` (`arms`): section 0; `right` (`arms`): section 1 | section 0: 68% `l_*`, 32% `r_*` (r_hand and every right finger); section 1: `r_upperarm`, `r_forearm` only |
| Arbiter (rep 3) | `objects\characters\elite\fp_arms\fp_arms` | 31 (four fingers) | `l_arm` (`base`): section 0; `r_arm` (`base`): section 1 | section 0: 100% `l_*`; section 1: 100% `r_*` |

On both models no vertex is weighted to an `l_*` and an `r_*` node at once and
no strip triangle spans the two sides (Chief: 1,232 and 428 triangles;
Arbiter: 827 and 778). `base` carries no weight. So a left arm hidden by node
(its `l_*` rows collapsed) leaves the right hand whole; hidden by region it
takes the Chief's right hand with it.

First-person graph node flags (`jmad +0xc` node `+0xa`), the same on all 35
first-person graphs with arms on the six maps checked (0 mismatches):

| Flag word | Nodes | Read by |
|---|---|---|
| `0x0005` | `base` | |
| `0x0021` | every `l_*` but the hand | `0x1680be` (`test 0x20`) |
| `0x0029` | `l_hand` | `0x1dd490` (`0x8`) |
| `0x0001` | every `r_*` but the hand | |
| `0x0011` | `r_hand` | `0x1dd490` (`0x10`) |
| `0x0006` | the weapon's root (`gun`, `handle`, `pole`, `skull`) | |
| `0x0002` | other weapon nodes | |
| `0x0000` | `camera_control` | |

`jmad +0x5c..+0x7b` is a node bit mask equal to flag `0x20`; `+0x7c..+0x9b`
is its complement less `camera_control`. The animation manager picks one by
its flags (`0x1c7146`: bit `0x800` of `+0x12` reads `+0x5c`, `0x1c715e`: bit
`0x400` reads `+0x7c`).

## Dual wield (R15, R16)

| Fact | Address | Value |
|---|---|---|
| Flags | `0xcd8a8..0xcd8d7`, `0xcdaee..0xcdb26` (`0xcd7b0`, the pickup choice) | `weap +0x12c` bit 22 or 23 offers the dual pickup; bit 23 also clears the plain pickup. Bit 22: magnum, needler, plasma pistol, SMG, plasma rifle, brute plasma rifle (and three `*_handheld` turrets with no first-person model); bit 23: `jackal_shield` only |
| Dual test | `0xcd660` | unit `+0x212` and `+0x213` (weapon indices into `+0x218`) both not -1 |
| Slots | `0x167fb4` | slot `s` holds the unit's weapon at byte `+0x212 + s`: slot 0 the right (`+0x212`), slot 1 the left (`+0x213`) |
| Slot 1 arms | `0x16808f..0x1680d2` | slot 1's arms table keeps only graph nodes with flag `0x20` (the left arm); every other entry is set to -1 |
| Slot 1 gun | `0x16810b..0x168160`, `0x1dd290` | slot 1 re-hangs the weapon root: graph parent `r_hand` (flag `0x10`) is replaced by the node with flag `0x8` (`l_hand`); the root's local pose is mirrored in y (y of forward, up and position negated, left rebuilt from them, scale 1) |
| Rows | `0x165f16` | row 0 the arms (object the unit): slot 0 writes every arms node, then slot 1 writes over the left-arm nodes only (`0x168395` skips -1). Row 1 slot 0's weapon, row 2 slot 1's (object the weapon), stride `0xd0c` |
| Graph | `0x166561` | each slot plays its own weapon's graph, class `dual` when the unit is dual wielding, else `any` |

So the left weapon and the left arm are posed by the left weapon's own graph
(its `dual` actions), the right weapon and the rest of the arms by the right
weapon's.

## First-person animations (R7)

Every retail first-person graph has one mode `any`, classes `any` and (dual
weapons) `dual`, type `any`. The state to action name is the jump table of
`0x1665c2` (`[0x1666aa + state x 4]`):

| State | Action | State | Action |
|---|---|---|---|
| 0 | `idle` | 20, 21 | `ready` |
| 1, 2 | `fire_1`, `fire_2` | 22, 23 | `ready_overheated` |
| 3, 4 | `misfire_1`, `misfire_2` | 26 | `throw_grenade` |
| 5, 6 | `light_on`, `light_off` | 27 | `throw_overheated` |
| 7, 8 | `reload_empty`, `reload_full` | 28 to 32 | `melee_1sthit`, `melee_1sthit2idle`, `melee_2ndhit`, `melee_2ndhit2idle`, `melee_3rdhit` |
| 9 to 12 | `reload_enter`, `reload_continue_empty`, `reload_continue_full`, `reload_exit` | 33 to 36 | `melee_strike_1` to `melee_strike_4` |
| 13, 14, 15 | `overcharged`, `overheating`, `o_h_exit` | 37 to 40 | `melee_dash`, `melee_lunge`, `melee_dash_airborne`, `melee_lunge_airborne` |
| 17 | `melee` | 18, 19 | `put_away` |
| 16, 24, 25 | none | | |

| Other names | Address |
|---|---|
| class `dual` or `any` | `0x166561` (`0x0400054b`, `0x030000d9`) |
| after an action ends: `idle` for most; after `fire_*` `idle` unless `weap +0x12c` bit 17 is set and the slot's word `+0xf2` is above 0; after the plasma pistol's (`weapon_type` 3) `fire_2`, `overheated`; `overheating` to `overheated`; `melee_1sthit` and `melee_2ndhit` to their `*2idle`; `reload_enter` to `reload_exit` | `0x16674e` |
| overlays bound at set-up: `overcharged_jitter`, `overlays`, `ammunition`, `pitch_and_turn` | `0x16821f`, `0x168230`, `0x168250`, `0x168270` |
| movement overlay `sprint` or `moving` | `0x1672c4`, `0x1672d6` |
| `posing`: from idle when a random draw passes the float at `+0x9c` of the player globals block (`first_person_skip_fraction` by offset in `matg.txt`); back to `idle` when it ends | `0x167544..0x167566`, `0x16683a` |

Disc names have variants (`first_person:fire_1:var1`) and the dual set
(`first_person:dual:idle:var1` ...); the magnum's graph binds `any:any:any`
to 9 actions and 3 overlays and `any:dual:any` to 7 actions and 3 overlays.

## Third person (R11)

| Fact | Address | Value |
|---|---|---|
| Mode | not traced | the biped graph's modes are postures and seats (`combat`, `crouch`, `warthog_p` ...) |
| Class | `0x11b7fe`, `0x11b87f` | `weap +0x288` (`weapon_class`: `rifle`, `pistol`, `missile`, `support`, `sword`, `ball`, `flag`, `fixed`), or `dual` when the unit holds a second weapon (`0x11b878`) |
| Type | `0x11b804`, `0x11b885` | `weap +0x28c` (`weapon_name`: `br`, `hp`, `ne`, `pp`, `smg`, `pr`, `sg`, `sr`, `cb`, `csr`, `rl`, `bs`, `ds`, `f`, `b`, `bomb`, `eb`); lookup `0x10fd40` then `0x1cd070`, with `any` types in the graph as the fallback |
| Aim limits | `0x112b19..0x112b96` | from the clip's blend screen (`0x1daf30`): yaw `-right_frames x right_yaw_step` to `left_frames x left_yaw_step`, pitch `-down_frames x down_pitch_step` to `up_frames x up_pitch_step` |
| Grid blend | `0x279e40` | `col = right_frames + clamp(yaw / step)` (step by sign; 0 below 1e-4), `row = down_frames + clamp(pitch / step)`; `W = right + left + 1`; frames `floor(row) x W + col` and `ceil(row) x W + col`, the column fractional (sampled between neighbouring frames), the two rows blended by `row - floor(row)`; one row when within 1e-4 of either |

The Chief's `base` screen is 3 x 3 cells of 90 degrees (`1.5708` x 1 each
way); `combat:look` uses `70_45` (70 and 45 degrees).

## Near plane and the toggle scale

The auxiliary state toggle `0x12d50` multiplies the depth range's low end
(`[0x485adc]`, written by `0x12a50` as `clamp(near / far x 16777215)`) by
`[0x4407b8] = 0.15` when on (1.0 off) and stores it with the high end at the
device's `+0x1c10`, `+0x1c14`. The near and far values themselves
(`[0x485ad4]`, `[0x485ad8]`) are set at run time and were not read here.

## The right weapon's `weap`

The first-person slot's `+4` is the weapon object (`0x167630`); the draw row's
`+4` is the same object (`0x165e9f`). The unit's weapon objects are at
`+0x218 + i x 4` (`0xcbd50`), `i` the byte at `+0x212` (slot 0) or `+0x213`
(slot 1). The object's first word is its tag datum, a `weap`
(`0x167fd8..0x167fe9`).

## Not proven here

| Item | Why |
|---|---|
| A `vr.rig {bones: true}` read while dual wielding | no game runs in this lane |
| The near and far plane values | run time only |
| Bits `0x1`, `0x2`, `0x4` of the graph node flags | read from the disc only; no XBE reader traced |
| The Map Pack's weapons | not read |
| `sim.give {hand: "left"}` through `0xcce78` | not in L0's list |

## Reproduce

XBE facts: `H2_DISC=disc/default.xbe h2 disasm <address> <count>`. Tag facts:
the read-only scripts in `scripts/fp-rig/` (Python 3, no dependencies; they
read `disc/halo2.iso` and `disc/default.xbe`, or `H2_ISO` and `H2_XBE`).

| Fact | Command |
|---|---|
| Grip and barrel table | `python3 scripts/fp-rig/grip.py ascension 05a_deltaapproach 05b_deltatowers` (`CHAR=1` for the Arbiter) |
| Weapon flags, class, name, first-person tags | `python3 scripts/fp-rig/fp_dump.py <map>` |
| Arms regions, weights, spanning triangles | `python3 scripts/fp-rig/fp_dump.py ascension - armregions` |
| A weapon's model nodes and markers; its graph nodes, modes, animations | `python3 scripts/fp-rig/fp_dump.py ascension 'magnum\magnum' model` (or `graph`) |
| Graph node flags and masks | `python3 scripts/fp-rig/gflags.py ascension 05a_deltaapproach 05b_deltatowers 03a_oldmombasa 06a_sentinelwalls 08b_deltacontrol` |
| State to action table | `python3 scripts/fp-rig/jumptab.py` |
| Biped modes and blend screens | `python3 scripts/fp-rig/modes.py ascension 'objects\characters\masterchief\masterchief'` |
| String IDs | `python3 scripts/fp-rig/sids.py ascension dual 0x0400054b` |
| Image constants | `python3 scripts/fp-rig/f32at.py 0x4407b8` |
