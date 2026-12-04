# VR Grunt carry

Status: Partly built. The machine, the authority wiring and the guest writes are in; the Grunt's harness anchor, the carry pose and every guest write still need the live checks below.
Code: `crates/rewrites/sim-objects/src/biped/carry.rs` (`Carries`), `crates/extensions/game-vr/src/grunt_carry_glue.rs` (`GruntCarryGlue`). Tests: `sim-objects` `biped::carry::tests`, `game` `grunt_carry_glue::tests`.
Switch: feature `grunt-carry` (on), listed in [switches.md](../../runtime/switches.md).

In campaign and co-op the free right hand catches a living hostile Grunt by
its harness, carries it and throws it. The Grunt stays one live biped
throughout: its health, scripts, damage and any plasma stuck to it are
retail's, and a stuck plasma goes off on its own fuse in the hand or in
the air. Who holds what comes only from the admitted hand commands
([Hand interactions](vr-head-look.md#hand-interactions)). The game
reserves the right grip while the harness is in reach. A grip squeeze
claimed by the Grunt stays consumed until release. While carrying it,
the right trigger reads released.

## How it works

```text
tick N end   hand_aim_glue: admit seat 0 (gestures masked for an owned hand)
             └─ grunt_carry_glue::admit {tick, Admitted, rig, camera}
tick N+1     before row "carry a grunt: the hand's moves"
             ├─ candidates: bipeds within 2 m of the camera (plus the carried)
             ├─ propose: nearest eligible harness within 18 cm of the right grip
             ├─ Commands::make_side(Right, …) → Authority::resolve_for(&[Biped], &SimWorld)
             │    Accepted(Biped) → Carries::grab     Released → Carries::release
             │    Frozen → the hand holds              Cleared → Carries::drop_seat
             ├─ Carries::step(&SimSpace, hand) → effects
             └─ answer the tick: object_set_position (0xb75a0) + velocity, then GAME_TICK
             after row (after the "ai" SYSTEMS row) "hold the carried actors"
             └─ suspended units: throttle 0, weapon request bits cleared
```

| Phase (`carry::Phase`) | Each tick | Ends |
|---|---|---|
| `Held { seat }` | the body closes `FOLLOW` (half) of the gap to grip minus anchor, at most `MAX_STEP` (0.6 m), swept: the floor keeps the feet down until the hand rises, a wall stops it at contact. A frozen hand holds it | the hand's release |
| `Airborne { velocity, ticks }` | gravity, the swept move; a wall removes the velocity's part into it | ground contact (normal z at least 0.7): `Effect::Land`, once; or `MAX_AIR_TICKS` (10 s) |
| `Settling { ticks }` | counts grounded ticks (movement state not 1 or 3) | `SETTLE_TICKS` (3): `Effect::Resume` |

Before the phase, a dead biped (damage flags bit 2, or no health) is
`Effect::Corpse` and a deleted one `Effect::Gone`: the machine forgets it
and the corpse path owns the body.

| Release | Rule |
|---|---|
| Velocity | the authority's, from the last three accepted poses (rig frame, m/s), turned to the world by the rig heading (`hand_aim::to_world`) |
| Throw | `carry::throw_velocity`: capped at `THROW_CAP` (4 m/s), divided by the gameplay scale (3.048 m a world unit), added once to the carrier's velocity |
| Drop | under `DROP_UNDER` (0.6 m/s), or gentle (tracking lost past `FREEZE_TICKS`, the carrier dead or off foot): from the last clear pose at rest |

| Eligible (`Candidate::eligible`) | Rule |
|---|---|
| Model | its definition's tag path has an anchor in `ANCHORS`; no anchor, no grab |
| Life | alive, not parented (seated), driven by an actor |
| Side | a team other than the player's, 0 or more |
| Session | campaign (`coop_players::is_campaign`), right hand only (`SimWorld::legal`) |
| Reach | grip within `GRAB_RADIUS` (18 cm) of the harness, and the eye-to-harness ray clear |

## Interfaces

| Point | Use |
|---|---|
| `0x000b75a0` `object_set_position` | each `Place` and `Land`, before the tick, as the noclip hold makes it |
| object `+0x88` velocity | written after the move (world units a second) |
| unit `+0x1b0` throttle, `+0x148` control flags | zeroed and bits 16 to 25, 30, 31 cleared after the AI row for a suspended unit |
| biped `+0x3dc` movement state | 1 and 3 are airborne; anything else is grounded |
| `[0x51e9c4]` | the physics constants; the first is gravity |
| `sim_collision::queries::abi::query::trace` | the swept body (two rays, feet and chest, led by `BODY_RADIUS`) and the eye-to-harness check, ignoring the biped and the player |

## Rules and limits

- The machine has no way to name a projectile. A plasma stuck to the
  Grunt stays its child (`+0x14`, `+0x18`), keeps its owner (`+0xc4`,
  `+0xc8`) and runs its own timers (`projectile_step`); nothing here mints,
  arms or restarts a fuse. A grenade the unit already holds is its unit's
  to release.
- One hand holds one body; a carried body cannot be grabbed again.
- A death in the hand leaves the authority's hold until the grip opens (the
  release then names a body the machine has forgotten and does nothing).
- The snapshot section holds the suspended set and `Carries::save`
  together (the command source and the authority are the shared pair's
  section, `hand_authority`); a tick that goes back clears
  them all and the next grab needs a fresh press.
- The Grunt carry shares one `Authority` and `Commands` with the weapon
  pickup and the shield (`game::hand_authority`, see vr-head-look.md "Hand
  interactions"): it takes a hand only while it is free or its own
  (`Owner::Biped`), and its tick runs inside `hand_authority::lend`.

## Not verified

Each needs a run; the probe is the agent API's.

| Question | Probe |
|---|---|
| The Grunt's harness anchor (provisional `[-0.06, 0, 0.32]`) | `sim.ai.place` a Grunt, `render.object` and `world.raw {parts:["object"]}`: its origin and the back marker's node position |
| `object_set_position` moves a living biped's Havok body and the biped update does not undo it | `world.raw {parts:["object","physics_component","entity"]}` and `havok.bodies` each tick while `grunt_carry_glue::carried()` names it |
| Throttle and weapon bits written after the AI row reach the biped update | `world.raw {id:<grunt>}` of `+0x1b0` and `+0x148` each tick of a carry, and `world.ai` (the actor stays alive, its target held) |
| A committed AI grenade throw survives the hold | `guest.watch {points:[0xe7730,0xe7900]}` with a Grenadier caught mid-wind-up; `sim.events` for event 22 |
| A stuck plasma rides and detonates on its fuse | `world.raw {id:<projectile>}` each tick: `+0x14`, `+0x18`, `+0xc4`, `+0xc8`, `+0x130`, `+0x158..+0x164`; detonation tick against an uncarried control |
| The landing runs the fall impact once | `world.raw` of `+0x3dc`, `+0x399`, `+0x39a` and health across the landing |
| Gravity's unit at `[0x51e9c4]` (world units a second squared) | `world.raw` of the constants; compare a drop's fall time |

## Related

- [vr-head-look.md](vr-head-look.md), "Hand interactions" and "Hand aim".
- [2026-12-03-vr-hands-retail-facts.md](notes/2026-12-03-vr-hands-retail-facts.md): the stick, the AI throw and the biped writers.
