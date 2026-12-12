# VR Grunt carry

Status: Partly built. The machine, the authority wiring and the guest writes are in; the Grunt's harness anchor, the carry pose and every guest write still need the live checks below.
Code: `crates/engine/sim-objects/src/biped/carry.rs` (`Carries`), `crates/extensions/game-vr/src/grunt_carry_glue.rs` (`GruntCarryGlue`), the release fit in `crates/platform/input-hands/src/hand_command.rs`. Tests: `sim-objects` `biped::carry::tests`, `game` `grunt_carry_glue::tests`, `input` `hand_command::tests`, `frame-types` `vr_tuning::tests`, `input` `backend::headset::tests`.
Switch: feature `grunt-carry` (on), listed in [switches.md](../../runtime/switches.md).

In campaign and co-op the free right hand catches a living hostile Grunt by
its harness, carries it and throws it. The Grunt stays one live biped
throughout: its health, scripts, damage and any plasma stuck to it are
retail's, and a stuck plasma goes off on its own fuse in the hand or in
the air. Who holds what comes only from the admitted hand commands
([Hand interactions](vr-head-look.md#hand-interactions)). A right
grip squeeze that starts with the harness in reach is a grab, not fire
(`Headset::set_near(Source::Grunt, Hand::Right, ..)`,
[Grips](../../platform/input/input.md#grips-grab-or-trigger)): it reads released to the
game until it is let go, and the carry reads it. A squeeze that starts away is fire and
never takes the Grunt, even if the hand reaches one.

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
| `Airborne { velocity, ticks }` | gravity, the swept move; a wall removes the velocity's part into it; a thrown body with spin turns by `spin / 30` (`Effect::Tumble`) | ground contact (normal z at least 0.7): `Effect::Land`, once, then `Effect::Upright` after a tumble; or `MAX_AIR_TICKS` (10 s) |
| `Settling { ticks }` | counts grounded ticks (movement state not 1 or 3) | `SETTLE_TICKS` (3): `Effect::Resume` |

Before the phase, a dead biped (damage flags bit 2, or no health) is
`Effect::Corpse` and a deleted one `Effect::Gone`: the machine forgets it
and the corpse path owns the body.

## Throw

```text
hand poses (rig frame, 1 cm, packed quaternion)   last HISTORY (5) accepted ticks
  └─ input_hands::hand_command  velocity()  weighted least-squares slope   m/s, capped 12
                          spin()      weighted mean of per-tick q1*conj(q0)   rad/s, capped 40
  └─ grunt_carry_glue::tick_once   to_world(rig), then Carries::release_with(hand, spin, carrier, Throw, hostiles)
       └─ carry::throw_with   gain, cap, assist, / METRES_PER_UNIT, + carrier
       └─ carry::throw_spin   gain, cap
```

| Release | Rule |
|---|---|
| Velocity | the authority's fit of the last `HISTORY` (5, 133 ms) accepted poses, rig frame: the slope of each axis against its tick, a least-squares line weighted 1 to 5 by recency, so a flick's last strokes decide it and a lob's steady motion reads exactly; the 1 cm quantisation averages out. Capped at `MAX_RELEASE_SPEED` (12 m/s). Plain `f64` arithmetic in a fixed order: the same poses give the same bits. Turned to the world by the rig heading (`hand_aim::to_world`) |
| Throw | `carry::throw_with`: the hand's speed times `grunt_throw.gain`, capped at `cap_mps` (10 m/s, an overarm throw), turned by the assist, divided by the gameplay scale (3.048 m a world unit), added once to the carrier's velocity |
| Assist | `carry::assist`: the hostile (alive, an actor, not seated, another team than the player's, within `assist_range_m` of the harness, aimed at its chest 0.2 wu above its origin) whose direction is within `assist_cone_deg` (12) of the throw and nearest to it; the direction bends toward it by `assist_strength` (0.5) of that angle, at most `assist_max_deg` (6): never past the target, never more than the maximum; the speed is kept. Ties go to the lower datum. A zero cone, strength or maximum turns it off |
| Spin | `carry::throw_spin`: the hand's turning (rotation vector a second, rig frame, turned to the world) times `spin_gain`, capped at `spin_cap` (14 rad/s). The body's forward and up vectors (object `+0x70`, `+0x7c`) turn by `spin / 30` each flight tick; at the landing up is world up and forward is its heading flattened. A drop does not spin |
| Landing | the carry's own: `Effect::Land` (the biped's fall impact), `SETTLE_TICKS` grounded ticks, `Effect::Resume`; the actor is retail's again |
| Plasma | untouched: a stuck plasma keeps its parent link, owner and fuse (see Rules) |
| Pulse | the right hand's motor is raised by `pulse_grab` (0.4) at an accepted grab and `pulse_release` (0.9) at a release, for `pulse_ticks` (3), through `Headset::pulse_right`, merged into the `x-h2-rumble` answer (`vr.hands` `rumble`). The clock times it, not the sim: it reaches no sim state |
| Drop | under `DROP_UNDER` (0.6 m/s), or gentle (tracking lost past `FREEZE_TICKS`, the carrier dead or off foot): from the last clear pose at rest |

The numbers are `grunt_throw` in the VR tuning item (`vr_tuning::GruntThrow`,
`content/vr/tuning.vr.yaml`; `grunt_carry_glue::throw_of` makes the machine's `Throw`).
`vr.tuning.set` changes them in a solo game. Unlike the rest of that item they decide
where a body goes in the sim, so a match shares one package. The glue reads hostiles
within `assist_range_m` of the camera each tick (`candidates`), not only the 2 m the
grab needs.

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
| `sim_collision_bridge::queries::query::trace` | the swept body (two rays, feet and chest, led by `BODY_RADIUS`) and the eye-to-harness check, ignoring the biped and the player |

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

Each needs a run; the probe is the agent API's. `checks/vr-grunt-carry.txt`
(`h2 agent run docs/extensions/game/checks/vr-grunt-carry.txt`) runs the
grab, carry, throw, landing and assist rows against a campaign map with
Grunts, and notes the plasma row it cannot script; it has not been run, and
its header lists the setup values to correct on a first failure.

| Question | Probe |
|---|---|
| The Grunt's harness anchor (provisional `[-0.06, 0, 0.32]`) | `sim.ai.place` a Grunt, `render.object` and `world.raw {parts:["object"]}`: its origin and the back marker's node position |
| `object_set_position` moves a living biped's Havok body and the biped update does not undo it | `world.raw {parts:["object","physics_component","entity"]}` and `havok.bodies` each tick while `grunt_carry_glue::carried()` names it |
| Throttle and weapon bits written after the AI row reach the biped update | `world.raw {id:<grunt>}` of `+0x1b0` and `+0x148` each tick of a carry, and `world.ai` (the actor stays alive, its target held) |
| A committed AI grenade throw survives the hold | `guest.watch {points:[0xe7730,0xe7900]}` with a Grenadier caught mid-wind-up; `sim.events` for event 22 |
| A stuck plasma rides and detonates on its fuse | `world.raw {id:<projectile>}` each tick: `+0x14`, `+0x18`, `+0xc4`, `+0xc8`, `+0x130`, `+0x158..+0x164`; detonation tick against an uncarried control |
| The landing runs the fall impact once | `world.raw` of `+0x3dc`, `+0x399`, `+0x39a` and health across the landing |
| Gravity's unit at `[0x51e9c4]` (world units a second squared) | `world.raw` of the constants; compare a drop's fall time |
| A tumble's forward and up writes (`+0x70`, `+0x7c`) survive the biped update and the object's node update, and the Grunt is upright after `Upright` | `world.raw {parts:["object"]}` each tick of a spinning throw; `render.object` of the Grunt in flight |
| Throw feel: a flick and a lob read right, the cap and assist feel light | the check script's rows 3 to 5, then `vr.tuning.set {grunt_throw: ...}` and a throw by hand |
| The right motor is the right controller's on the headset | `vr.hands` `rumble` and the controller on a grab |

## Related

- [vr-head-look.md](vr-head-look.md), "Hand interactions" and "Hand aim".
- [2026-12-03-vr-hands-retail-facts.md](notes/2026-12-03-vr-hands-retail-facts.md): the stick, the AI throw and the biped writers.
