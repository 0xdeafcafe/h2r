# Halo 3 bipeds: research (2026-12-06)

Research for [h3-bipeds.md](../h3-bipeds.md). Base commit `6cc9ef3e90`.

Sources: Halo 3's `default.xex` in the `h3` Ghidra project (no symbols,
addresses as Ghidra loads them); Assembly's retail Halo 3 plugins `bipd`,
`hlmt`, `matg` and `weap`, turned into definition text with
`scripts/h3-plugin-to-def.py` in a scratch folder (not committed); this
repository's Halo 2 definitions (`crates/formats/tags/src/defs/unit.txt`,
`hlmt.txt`, `matg.txt`) and converter (`crates/tools/h3convert/src/characters.rs`,
`objects.rs`).

Reproduce: copy `disc/ghidra/h3` to a folder whose path has no
dot-prefixed part, open the copy with `analyzeHeadless ... h3 -process
default.xex -readOnly -noanalysis` and a script that clears the no-return
flag on the register save and restore helpers (`0x8258dc00..0x8258e800`)
and disassembles past every call whose fall-through was left undefined (as
[the Hornet note](../../tools/h3/notes/2026-12-06-hornet-chopper-research.md)
describes), then decompiles. Memory reads (`memory read`, `find bytes`) go
through `ghidra-cli` on the resident `h3` bridge, which they do not change.
The shared project was not written.

## Type definitions

Each object type is a record whose first word names it and whose second is
its group tag. Bipeds have four parents (**E**, memory at each address):

| Record | Name | Group |
|---|---|---|
| `0x8273d030` | `object` | `obje` |
| `0x8273d220` | `motor` | none |
| `0x8273d128` | `unit` | `unit` |
| `0x8273d318` | `biped` | `bipd` |
| `0x8273d410` | `vehicle` | `vehi` |

The `biped` record lists its parents at `+0xac..+0xb8` (object, motor,
unit, biped); the vehicle's at the same offsets. Function slots of the
`biped` record that are not the shared no-op `0x825bec98`:

| Slot | Function | Seen doing | Role |
|---|---|---|---|
| `+0x30` | `0x82345180` | | **S** |
| `+0x34` | `0x823451d8` | | **S** |
| `+0x38` | `0x82345248` | clears biped `+0x6ac..+0x6b3`, calls `0x823454e0` | new (**S**) |
| `+0x3c` | `0x823451d0` | `addi r4, r4, 0x6c` then branch to `0x82321558` | **S** |
| `+0x4c` | `0x820e5950` | per tick: parent and seat test, timers, counter `+0x491` held at `0x7f`, the mixing board, `0x820e6100`, root offset `0x82345300` | update (**S**: the walk that calls it) |
| `+0x50` | `0x820e6238` | calls `0x820e6260` | **S** |
| `+0x5c` | `0x820ea3a0` | function values; export `0x23a` is \|velocity (`+0x78`)\| over `bipd +0x420` | function export (**E**) |
| `+0x74` | `0x82110ee8` | clears a held object at `+0x44a..+0x460` | **S** |
| `+0x88` | `0x82345e80` | resets aim and look vectors unless `bipd +0x38c` bit 3 | **S** |
| `+0x9c` | `0x8210dff8` | | **S** |
| `+0xa0` | `0x823454e0` | called by `+0x38` | **S** |

`0x820a1fd8` initialises a unit's runtime fields and reads the unit
definition's grenade type and count (`+0x284`, `+0x286`): unit creation
(**S**).

Biped object fields read on the way (**E**): the motor mode byte `+0x4c2`
(values 1 to 6 seen), the velocity `+0x78`, the throttle `+0x1f0..+0x1f8`
(`0x820e6100`), the mode word at `object + [object + 0x166]`.

## The motor system

Halo 3 runs a biped through a motor: a mode (ground, airborne, dead, and
so on) and the tasks that mode allows. `0x8236d448` reads the mode word
and indexes the pointer array at `0x8273cac8` (**E**).

Each task is a `0x20`-byte record: an index, its name, then its functions.
Each mode's functions sit in the table at `0x8279dd18..0x8279e0f8`, right
before the mode's task list and count (**E** for the layout; which slot
is the per-tick update is **S**, by the vehicle mode, whose slot after the
shared `0x8236d448` is `0x82390550`, the function that calls the vehicle
physics dispatcher `0x820f1b88`).

| Mode (by its tasks) | Task list, count | Functions in order (update **S**) |
|---|---|---|
| ground | `0x8273c5e0`, 29 | `0x82382e48`, `0x82382f48`, `0x8236d448`, update `0x82384920`, `0x82385508` |
| airborne | `0x8273c440`, 12 | `0x82385640`, `0x82385780`, `0x8236d448`, update `0x82385fa0`, `0x823864b8` |
| dead | `0x8273c3e8`, 6 | `0x82386f90`, `0x82388628`, `0x82387060`, `0x8236d448`, update `0x82388e48`, `0x82389220`, `0x82389ea0`, `0x82389f48`, `0x82389f80` |
| seated | `0x8273c320`, 10 | `0x8238a2c8`, `0x8236d448`, update `0x8238a308`, `0x8238a458` |
| flying | `0x8273c290`, 12 | `0x8238a708`, `0x8236d448`, update `0x8238aa60`, `0x8238ac08` |
| perch | `0x8273c248`, 10 | `0x8238b498`, `0x8236d448`, update `0x8238b928`, `0x8238ba88` |
| bunker | `0x8273c184`, 9 | `0x8238bdf8`, `0x8236d448`, update `0x8238be48`, `0x8238c038` |
| climbing | `0x8273c114`, 12 | `0x8238c148`, `0x8236d448`, update `0x8238c6f8`, `0x8238c998`, `0x8236f290`, `0x8236f448` |
| leap | `0x8273c0c8`, 3 | `0x8238d610`, `0x8236d448`, update `0x8238df10`, `0x8238e2e0`, `0x8238e660`, `0x8238e760`, `0x8238e860` |
| posture | `0x8273c058`, 8 | `0x8238ea98`, `0x820e0e80`, `0x8236d448`, update `0x8238eb08`, `0x8238eca8` |
| vehicle | `0x8273c008`, 12 | `0x8238f6d0`, `0x8236d448`, update `0x82390550`, `0x821c1258` |
| custom animation | `0x8273befc`, 5 | `0x82391540`, `0x823915b0`, `0x8236d448`, update `0x82391e00`, `0x82391ee0` |

The ground and airborne updates share three callees (**E**, decompiled):
`0x820e6800`, `0x820e6c18` (answers whether the biped moved; **S**: the
movement build) and `0x820e8c70` (**S**: the movement commit). The ground
update adds `0x820e6440`, `0x82383248` and `0x82384050`; the airborne
update `0x82386188`, `0x823857a8` and `0x82385bc0`. Both end in
`0x820dc840` and `0x82358270` (**S**: the animation side).

Tasks the multiplayer bipeds use, with their first function (**E**, from
the records):

| Task | Record | Functions |
|---|---|---|
| `biped_ground_default` | `0x8273c480` | `0x82382128`, `0x82382198` |
| `biped_ground_jump` | `0x8273c4a0` | `0x82382248`, `0x82382348`, `0x820e63c0` |
| `biped_ground_dash`, `biped_airborne_dash` | `0x8273c4c0`, `0x8273c420` | `0x82385610` |
| `biped_airborne_default` | `0x8273c400` | `0x8242d298` |
| `melee` | `0x8273bbe8` | `0x82396a78` |
| `biped_stun` | `0x8273bc28` | `0x82395740` |
| `biped_accelerate` | `0x8273bc48` | `0x82396160` |
| `unit_die` | `0x8273bb68` | `0x82395508` |

`dash` is the melee lunge (**S**: `weap +0x1b0` bit 2 is named
`non_lunge_melee_dash_disabled`).

## Not located

| Routine | How to find it |
|---|---|
| The character physics: move and collide | the callees of `0x820e6c18` and `0x820e8c70` |
| Jump launch | the functions of `biped_ground_jump` |
| Landing (soft, hard, death by speed) | readers of `bipd +0x31c..+0x330` reached from the airborne mode |
| Damage apply and shield recharge | readers of the `hlmt` damage information (`+0x88`, its `+0x28..+0x38`, `+0x7c..+0x90`, `+0xe0`, `+0xe4`) |
| The world gravity the biped's `gravity_scale` scales | the airborne update's callees |

Scanning for absolute `bipd` offsets found few readers: the character
physics fields (`bipd +0x38c..+0x43c`) are read relative to their own
struct, so a scan has to use offsets from `+0x38c` or `+0x3d0`.
`0x8240cb38` encodes a unit's network state, body and shield vitality
among it (it names `body-vitality-exists`, `shield-vitality-exists`).

## Halo 3 tag fields

From Assembly's retail plugins, not yet proven by a round trip on retail
data (**S** until `h3map` reads them byte for byte).

`bipd` (`object` to `+0xf8`, `unit` to `+0x30c`, the biped part after):

| Bytes | Fields |
|---|---|
| `+0x30c..+0x37c` | turning, `biped_flags`, jump velocity, landing times and velocities, stun duration, camera heights, crouch transition, autoaim and lock-on, node indices, headshot scale, area damage effect |
| `+0x38c..+0x3ac` | `biped_flags_2` (centred at origin, spherical, player physics, climb any surface, flying, not physical, dead collision group, suppress ground planes on bipeds), heights, radius, mass, living and dead materials |
| `+0x3ac..+0x3c4` | dead sphere, pill and sphere shapes (`0x70`, `0x60`, `0x70` each) |
| `+0x3d0..+0x3fc` | slope angles and scales, their cosines and sines |
| `+0x400..+0x40c` | `climb_inflection_angle`, `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` |
| `+0x410..+0x41c` | bank angle, apply and decay times, pitch ratio |
| `+0x420..+0x438` | maximum and sidestep velocity, acceleration, deceleration, angular velocity and acceleration, crouch velocity modifier |
| `+0x43c` | `flying_flags` |
| `+0x440..+0x47c` | contact points, reanimation, death spawn |
| `+0x480..+0x4ac` | leap: flags, damping, roll delay, cannonball scales and bounds, anticipation, reaction force, lobbing desire |
| `+0x4b0..+0x4dc` | ground normal damping, root offset and leaning, foot roll and pitch, pivot |

`hlmt +0x88` `new_damage_info` (`0x100` each): flags, indirect material
and section, reporting types, `maximum_vitality` `+0x28`,
`minimum_stun_damage` `+0x2c`, `stun_time` `+0x30`, `recharge_time`
`+0x34`, `recharge_fraction` `+0x38`, `maximum_shield_vitality` `+0x7c`,
shield material `+0x80`, shield minimum stun damage, stun time, recharge
time, damaged threshold `+0x84..+0x90`, three shield effects, damage
sections (`0x44`), nodes, `shield_recharge_velocity` `+0xe0` and
`health_recharge_velocity` `+0xe4` (runtime), damage seats.

`matg`: `player_information` `+0x158` (`0xc0` each: walking, run and sneak
speeds and acceleration, airborne acceleration, stun movement, turning and
jumping penalties, stun time bounds); `damage_table` `+0xd4` (damage
groups, armour modifiers); `falling_damage` `+0x170`.

`weap`: `magnetism_angle` `+0x354`, `magnetism_range` `+0x358`,
`magnetism_falloff_range` `+0x35c`; melee damage references per hit,
lunge, empty and clang `+0x26c..+0x31c`.

## Halo 2 counterparts

Halo 2's `bipd` root is `0x314` bytes. Fields of the same name and meaning
sit at `bipd +0x1ec..+0x312` in the order Halo 3 keeps them, less the
fields below, which Halo 2 has no byte for (`defs/unit.txt`, `group bipd`):

| Halo 3 field | Halo 2 |
|---|---|
| `biped_flags_2` | `+0x264`, unnamed, the start of the character physics `0x001d6d00` reads (**S** that the bits agree) |
| `climb_inflection_angle`, `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` | none |
| `flying_flags` | none |
| `reanimation_morph_muffins` | none |
| the leap block, the ground and foot fields `+0x480..+0x4dc` | none |

Halo 2 keeps a model's damage information in `hlmt +0x60` (`0xf8` each,
most fields unnamed in `defs/hlmt.txt`); the converted Halo 3 `hlmt`
(`h3convert::objects::hlmt_root_variants`) writes none.
