# Retail facts for the VR hands (2026-12-03)

Question: the retail facts lane A of the VR hands design needs before the
Grunt carry and the Jackal shield are built: how a plasma grenade sticks to a
biped and keeps its fuse, how an AI throw is made, what moving a living biped
for a few seconds fights, and where a Jackal's shield lives. It supports
[vr-head-look.md](../vr-head-look.md), "The gun at the hand".

Base: `vr-camera` at 355db7819f. Sources: the retail `default.xbe` through
`h2 disasm` and `h2 graph` (a private graph built with
`h2 graph build disc/default.xbe --db /tmp/g.db --no-locations`), the typed
kernels in `crates/engine/sim-objects`, the tag definitions in
`crates/formats/tag-defs-data/defs`, and the strings of 05a's tags (`h2 tags
extract disc/halo2.iso --out /tmp/repo --maps 05a_deltaapproach`). No game
was run: every statement is **static**, and each open point names the agent
probe that settles it.

## Answers in one table

| # | Question | Answer | Confidence |
|---|---|---|---|
| 1 | What sticks a plasma | `projectile_hit` (`0xfaa60`), response word 3 of the material row, calls `0xfd560` (a1520 does the same for the network event). It makes the grenade a child of the hit object | Code (disasm and `projectile_hit/effects.rs`) |
| 1 | What it records | child `+0x14` parent, `+0x18` node, parent `+0x10` first child, child `+0x0c` sibling (`0xb93b0`); body flags `+0x12c` bit 3 set; the arming rate `+0x15c` rewritten only when the definition says so. Owner (`+0xc4`, `+0xc8`) is not touched | Code |
| 1 | Fuse | the projectile's own timers, never reset by the stick: age `+0x160`, arming `+0x158`, state `+0x130` | Code |
| 1 | Survives the parent leaving the ground | yes, nothing in the stick reads the ground; the step skips flight while a parent is set | Code; parent death or deletion **unknown** |
| 2 | AI throw | the grenade projectile is made at the throw's start and rides the unit's hand until the release; the count falls at the start | Code, but the release's exact event is **unknown** |
| 3 | Moving a living biped | no retail carry; a biped is one rigid body with an agent, parented bipeds skip their movement; four writers to beat | Code |
| 4 | Jackal shield | not a weapon: a region and damage section of the Jackal's own model with an active and an inactive permutation. `jackal_shield.weap` is a cinematic prop | Tag strings; the section's numbers **unknown** |

## 1. A plasma stuck to a biped

### The attach

| Step | Where | What it does |
|---|---|---|
| Hit | `0xfaa60` (`PROJECTILE_IMPACT`, `projectile_hit.rs`) | picks the material row's response word; `TABLE_B[word]` (`projectile_hit.rs:105`) sends word 3 to `0xfbc9e` |
| Close | `0xfbc9e` (`projectile_hit/effects.rs`, `end`) | outside network mode 4, or with no link at `+0xd4`, calls `0xfd560(object, who, node, point, row +0x1c)`. `who` is the hit object when the collision kind is 4 (an object), else none; `node` is the collision record's node word |
| Attach | `0xfd560` | `0xb75a0` places the grenade at the point (parent space), `0xb9b90`, then `0xb93b0(parent, child, node)` links it: child `+0x14` parent, `+0x18` node, parent `+0x10` and child `+0x0c` (`object_core.rs`). Then `body +0x12c \|= 8` |
| Fuse change | `0xfd6b8..0xfd718` | arming rate `+0x15c = 1 / (tick rate * t)`, with `t` the definition's `+0x150` (boarding detonation time) when body flag `0x400` is set, else `+0xd8` (the timer's upper bound) when the definition's flag bit 2 (`detonation_max_time_if_attached`) is set; no other case writes it. The arming sum `+0x158` is not cleared |
| Network | event 3, "projectile attached" (`0xa1410` encode, `sim-net/src/events.rs`); decode handler `0xa1520` calls `0xfd560` |

The material response numbers are in the tag layout: `proj.txt` line 49
(bounce 4, attach 3, overpenetrate 2, impact 0). The plasma grenade's
attach row is the one the Halo 1 converter maps to 3 (`proj.txt`, row `+0x14`).

`0xfd560` also has two other behaviours that do not apply to the plasma
grenade: a definition with bit 3 ("super combining") zeroes `+0x158` and
`+0x160` on same-definition siblings, and sets body flag `0x80` on the new one
when the count passes the definition's `+0xe6`.

### What records what

| Datum | Field | Source |
|---|---|---|
| Parent object | projectile body `+0x14` | `object_core.rs` `parent` |
| Node on the parent | `+0x18`, signed byte | `object_core.rs` `parent_node` |
| Owner (credit for the damage) | `+0xc4` player, `+0xc8` object | `object_core.rs`; written at creation, not by the stick |
| Attached state | `+0x12c` bit 3 (`ARMING_ON`), `+0x130` state, `+0x158` arming sum, `+0x15c` rate, `+0x160` age, `+0x164` age step | `projectile_part.rs` |
| Armed tick | not stored: the tick the sum `+0x158` reaches 1 (`projectile_step.rs`, `advance_timers`) raises state to 1 | Code |
| Detonation tick | state 1 and age `>= 1` (or age step 0), `projectile_step/run.rs:302` calls `detonate` (`0xfc330`) | Code |

The timers run before the flight gate, so a held or stuck grenade keeps ageing.
The flight gate (`projectile_step/run.rs:57`) is closed by body flag bit 3 or a
parent; a stuck grenade does not move on its own. On detonation `0xfc330`
leaves the parent (`0xb9a90`, plus `gather` for super-combining), takes its
world position from the parent's node (`0xb9dd0`) and does the area damage
(`0xd6c80`) with the attached damage tag when parented (`projectile_detonate.rs`,
`DAMAGE_ATTACHED +0x10c`).

### Does it survive the parent moving off the ground?

Yes while the parent lives. The link is a parent and a node, not a contact:
the grenade's transform is parent-relative, nothing in `0xfd560`,
`0xb93b0` or the step reads a ground contact, and `0xfc330` reads the
parent's node at the moment of detonation. What happens when the parent dies
or is deleted is **not** shown: `OBJECT_DELETE` (`0xb8540`) calls `0xb8b70`
and `OBJECT_ATTACHMENTS` (`0xbef30`), `0xd6800` (the depletion) walks a unit's
children, and a dead biped becomes a `body` kind. Settle it with the probe
below.

## 2. The AI grenade throw

The AI does not have a throw routine of its own: the actor asks its unit and
the unit runs the same two functions a player does.

| Function | Address | Does |
|---|---|---|
| Start | `0xe7730(unit)`, called from `0xe7fb0` and `0xe8380` | when the unit's grenade key `+0x23c` is not -1 and, for a unit whose body `+0x12c` is -1 and whose record byte `+0x0d` is 0, the count `+0x23e[key]` is above 0, decrements the count (`e77cd`; the guard is read from `e779c..e77dd`), then makes the grenade **object** from the globals' grenade row (`0xb7930`, `0xb7b40`, tag `row +0x28`, the `proj` of `matg +0x100`'s element), puts it on a hand marker (`0xb8d30`) and links it to the unit (`0xb93b0`). It stores the handle at unit-state `+0x10`, the key at `+0x14` and a state byte at `+0x0c` (2 made, 3 refused) |
| Release | `0xe7900(unit, ...)`, called from `0xe7fb0`, `0xe8380`, `0xe8420` | clears the stored handle, detaches the grenade (`0xb9a90`), sets its position at the unit's eye (`0xcafc0`) and a velocity from the aim and the support velocity (`0x109e00`, `0xfa820`), with a random spread (`[0x4e7408]`). The throw's progress is the pair of bytes at `+0xe` and `+0xf` of the unit-state record. The branch at `e79c9..e7a24` and `e7f3e` (a unit with a parent and a seat word `+0x1fc` whose seat entry has flag bit 11) is the only one that calls `0xfd560` (`e7f99`), after setting body flag `0x400` |
| Event | encode `0x9f3a0` (event 22, release, with position and direction); start `0x9f1f0` (event 14) | `sim-net/src/events.rs` |

So the **projectile exists from the throw's start**, parented to the hand at
unit `+0x346 + 0x10`, and the release only moves it, which is what the
design's "keep its own clock" needs. Whether its timers tick while it is a
child of a hand is not settled: `advance_timers` runs unconditionally, but
`0xf8de0` may not be called for a held object (that depends on the object's
wake state). The AI side that decides to throw is retail: `ai-boundary-b` keeps
behaviours retail; the character's grenade row (`char +0xdc`, `sim-ai
tags.rs:454`, `f1e5380`) picks the key.

## 3. Moving a living biped

| Fact | Where |
|---|---|
| A biped is one rigid body (type `0x17` shape over a pill) plus the `0x00412290` agent; no character proxy | `docs/engine/sim-havok/sim-rewrite-havok.md`, 7.7 |
| Movement state byte `+0x3dc`: 1 and 3 are the airborne states; `+0x348` flags bit 0 may land, bit 1 falling; `+0x399` airborne ticks; `+0x39a` fall ticks; `+0x39f` impact weight | `kinds/biped.rs`; `biped/update.rs` |
| The biped update `0xdd360` takes the carrier (first ancestor whose body flags bit 26 is clear). Under a vehicle only the seat update runs; under a biped the second word is picked by the parent's damage flags bit 2; under anything else "nothing more runs but the look" | `biped/update.rs` header |
| Unparented, it runs the facing update, movement input, the movement step, state 1 landing or the airborne move (`0xe40d0`), the fall update (`0xe45e0`) and the fall impact (`0xe4d90`, only for state byte 1) | same |
| Teleport entry used by the agent API: `OBJECT_SET_POSITION` (`0xb75a0`), the same routine `0xfd560` and the AI release use | `agent-api-sim.md`, `world.object.set` |
| Script natives that already change a unit: `object_set_velocity` (`0x10b010`), `ai_braindead` (`0x274e70`, writes the actor record's `+0x84` and `+0x08`), `unit_impervious` (`0x11a570`) | `sim-script/src/natives/guest_calls.rs` |

Writers we would fight, in tick order (`engine-map/README.md`, "inside one
tick": AI update is the fifth call, before the pool walk):

| Writer | What it overwrites | Handle |
|---|---|---|
| AI update `0x1c83c0` and the actor's control writes to the unit | throttle `+0x1b0`, desired facing, action requests | suspend the actor (`ai_braindead` is the retail switch; its reach is **unknown**), or let the carried state refuse the control words |
| Biped update `0xdd360` | velocity, facing, airborne counters, landing, fall impact | give the biped a state it does not move in (a parent: `0xb93b0` with the hand as a node of the carrier), or write the position and velocity after it |
| Havok step (`step.rs`, the biped's one rigid body) | position and velocity back into the object from the body | `0xb75a0` repositions the object; whether it also moves the Havok body of a **living** biped is **unknown** |
| Post update (`biped/post`) | contact words `+0x354..+0x364`, stuck counter `+0x3ab`, the stuck report `+0x38c` | a carried biped's contact words go stale; `post/probe.rs` fires a stuck report after a second in state 1 |
| Fall impact `0xe4d90` | damage on a landing | route the landing once (design: no bonus damage) |

The design's "airborne state" is real retail: state 1 and 3 are the airborne
movement states and `+0x399`/`+0x39a` count the air time, but nothing in retail
holds a living biped in the air for a chosen time.

## 4. The Jackal shield

| Fact | Evidence |
|---|---|
| The Jackal's shield is part of the Jackal. Its biped model has a region `shield` with permutations `active` and `inactive`; the model has markers `target_main`, `target_head` and `target_shield`; its damage effect is `effects\objects\characters\jackal\shield_depletion` and its material `energy_shield_thick_cov_jackal`; the biped has a model function `current_shield_damage` | strings of `objects\characters\jackal\jackal.hlmt`, `.coll`, `.bipd` from 05a |
| Variants: `minor`, `major`, and `shieldless` (the sniper's character picks it) | `jackal.hlmt`, `ai/jackal_sniper.char` |
| The depletion is the unit shield step: shield vitality `+0xf0`, damage flags `+0x10a` (depleted), `d6a70` starts the recharge effect and `d6800` runs the sections whose flag byte `+4` has bit 1 | `sim-objects/src/damage/shield.rs`, `deplete.rs`, `object_core.rs` |
| `objects\weapons\melee\jackal_shield\jackal_shield.weap` (and its `coll`, `hlmt`, `mode`, `phmo`, first-person model) is in 05a's weapon palette, with `jackal_shield_activate`: it is a cinematic prop of `c05_intro_02`. The Jackal characters' weapons are the plasma pistol only (`jackal.char`, `jackal_sniper.char`) | `05a_deltaapproach.scnr` strings; `.char` strings |
| So a dead Jackal drops its plasma pistol and nothing for the shield: the shield is not an item | static; **unknown** whether the death swaps the region to `inactive` and whether any weapon appears |
| `weap +0x12c` bit 23 (dual only) removes the plain pickup (`0xcd7b0`); the first-person node `gun` puts the fist at (-12, -4, -8) cm; no muzzle marker | `2026-12-03-first-person-rig-facts.md` |

The weapon is **only** reachable by us as a content object: a salvaged shield
would be a new `weap` instance made from the cinematic prop's tag, with the
energy carried by us (its `weap` has the region `shield`, a `coll` named
`shield` with material `energy_shield_thick_cov_jackal`, an `emitter`
marker). The blocking surface of a living Jackal is the biped's collision
region and damage section, not an attachment. I did not decode the section's
numbers (the tag reader `h2 tag` does not support `coll`, `hlmt` or `bipd`),
so the energy and the depletion threshold are unread.

## Unknowns and the probe that settles each

| Unknown | Probe (agent API) |
|---|---|
| A stuck plasma's fields on a biped: parent, node, flags, arming, age, owner | Place a Grunt (`sim.ai.place`), let a plasma stick (player throws, `input.pad`), then `world.raw {id: <projectile>}` each tick for 90 ticks: read `+0x12c..+0x164`, `+0x14`, `+0x18`, `+0xc4`, `+0xc8`. `world.query {kinds:["projectile"]}` gives the id |
| The definition's arming time, timer and kind | the same `world.raw` read at throw time: `+0x158..+0x164` and the proj def through `world.raw` of the definition if exposed; otherwise `sim.events` plus the detonation tick against the throw tick |
| Does it follow the parent through a fall and a death | the same stream, with the Grunt killed (`world.object.delete` and a damage kill) and then `world.object.set` moving it; look for `+0x14` returning to -1 and the detonation tick |
| Does the held grenade age in the hand | `world.raw` on an AI Grenadier (`sim.ai.place`) from throw start to release: watch `+0x160` and `+0x158`, plus the unit-state record `+0x346..+0x35a` |
| The release event | `sim.events` with `guest.watch` on `0xe7900` and `0xe7730` (`guest.watch {points}`) to get the tick of each and of `0xfd560` |
| What suspends an actor | `hs.eval` `(ai_braindead <ai> true)` on a placed squad, then `world.ai` and `world.raw` of the unit: does throttle and facing stay? |
| Does `0xb75a0` move the Havok body | `world.object.set {pos}` on a placed Grunt, then `world.raw {parts:["object","physics_component","entity"]}` before and after, and `havok.bodies` |
| Parenting a biped under another object | `world.raw` of a Brute riding or a boarding case; otherwise a probe of `0xb93b0` on a spawned biped through `sim.spawn` and `world.poke` of `+0x14` |
| The Jackal shield's section, energy, depletion and death | `world.raw` of a placed Jackal: `+0xec`, `+0xf0`, `+0x10a`, `+0x118..+0x11e` regions block, before and after plasma hits to the shield, `render.object` to see the permutation, then killed |
| A dead Jackal's drops | `sim.objects {kinds:["weapon"]}` before and after the kill |

## Reproduce

```sh
h2 graph build disc/default.xbe --db /tmp/g.db --no-locations --no-symbols
h2 graph callers 0xfd560 --direct --db /tmp/g.db      # a1520, e7900, faa60, fba2b
h2 disasm 0xfd560 90 ; h2 disasm 0xe7730 80 ; h2 disasm 0xe7900 400
h2 tags extract disc/halo2.iso --out /tmp/repo --maps 05a_deltaapproach
strings -n 3 /tmp/repo/tags/objects/characters/jackal/jackal.hlmt
```
