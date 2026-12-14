# Actors on live ground: what was read, and the probe that verifies it

Evidence for [actors-on-live-ground.md](../actors-on-live-ground.md) and
for `place_squad` at a point
([firefight.md](../../../formats/firefight/firefight.md), "A squad at a point").

## 2026-12-14: read, not run

Branch `worktree-agent-a6745374121a4f06e` from `1f5081a123`. The sector
rule is `c0f27e4443`; `place_squad` with `at` is `dcd6085b66`,
`300e166827` and `442729b1ec`. Nothing here was compiled or run by the
lane that wrote it: every claim is from reading the disassembly
(`h2 disasm ADDR COUNT`), a call graph of the retail image
(`h2 graph build`) and this repository.

### What was read

| Routine | Read | Found |
|---|---|---|
| `0x1fa3a0`, sector of a hit | whole | object (`+0x40`) first, then instance (`+0x3c`), then surface (`+0x50`); a hit with no surface and neither of the others answers none (`0x1fa516`) |
| `0xdfdb0`, a biped's place | whole, with `0xdf880`, `0xdfba0`, `0xddf60` | casts 2 world units from 0.4 back along the direction with `0x84000d` (or `0x800001` on a flagged surface), caches the sector at `+0x358`, and stores none without calling `0x1fa3a0` when the hit has no surface |
| `0xf1070`, a vehicle's place | whole | from 0.4 above, 2 down, `0x84000d`; the same skip |
| `0x26d100`, a point's place | whole, and its port `firing_positions::eval::cast_record` | from 0.5 above, 4 down, `0x84000d`; calls `0x1fa3a0` with the record's words |
| callers of `0x1fa3a0` | the call graph | `0xdff1c`, `0xf11e2`, `0x26d1bc`: no other |
| the flag word `0x84000d` | a byte search of the image's code | eleven sites in eight functions; only the three above read `+0x3c`, `+0x40`, `+0x48` or `+0x50` |
| `0x1f8780`, arrived at a destination | whole | a 3D distance from the actor (`+0x238`) to the firing position, within the destination radius plus 0.2 |
| the path and firing-position ports | a survey of `crates/engine/sim-ai/src/path` and `firing_positions`, read once | the height tests in the design page's table; `0x1f8780` alone refuses an actor above its sector |

### The rule chosen

A live hit of a cast whose flags carry bit 18 takes `+0x3c` and `+0x50`
from a second cast of the level alone, straight down from the hit for 128
world units; the position stays the live hit's. It is in the query
(`sim_collision_bridge::queries::query::beneath`) because `0xdfdb0` and
`0xf1070` are lifted and never reach `0x1fa3a0` without a surface: the
record is the one seam that covers bipeds, vehicles and points.

Not chosen: a hook on `0x1fa3a0` (two of its three callers skip it), and
writing the level's whole hit over the live one (the actor's point would
drop to the level under the patch).

### Not shown by a run

Lab job 0171, a Firefight match on Coagulation, set a plateau 1.2 world
units high under the player. It showed nothing either way: the one enemy
alive stood on behaviour `guard` at speed 0 before, during and after. An
actor that is not moving asks for no path, so the run says nothing about
sectors or paths on the patch.

A proof needs an enemy that is hunting, with the patch on its way: its
shortest path to the player must cross the raised ground.

| Claim | State |
|---|---|
| an actor walks up onto a patch and across it | not shown |
| its cached sector on the patch is the level's beneath, with the rule | not shown |
| without the rule its sector there is none | not shown (read: `0x1fa516`) |
| it reaches a player standing on the patch | not shown |
| a squad placed with `at` stands on the patch | not shown |
| the starting location's facing at `+0x14` turns the actors | not shown |
| a guest call to `0x1697c0` from the Firefight entry is answered by the native query, live ground included | not shown (read: `ExecCtx::call_guest` makes a normal call to the address) |

### The probe

On a Firefight match on Coagulation with one player, served for the agent
API (`h2 lab run ... --serve`, as job 0171 was), clang tier. Run it twice:
at `1f5081a123` (no rule) and at this branch's head. `X`, `Y` are the
player's position, `G` the ground's height under it, `U` the player's
unit id, `Z` a drop zone at least 30 world units from the player
(`firefight.kit`).

1. Hold the director and clear the field, so the only enemies are the
   probe's:

   ```sh
   h2 agent firefight.command '{"director":"hold"}'
   h2 agent firefight.kit
   h2 agent firefight.command '{"command":{"erase_squad":{"slot":0}}}'   # each slot alive
   ```

2. Read the player and the ground (`probe.move` samples the biped and
   sends one idle tick):

   ```sh
   h2 agent probe.move '{"player":0,"ticks":1,"steps":[{"ticks":1}]}'
   h2 agent world.ground '{"at":[X,Y],"step":1,"size":[1,1]}'
   ```

3. Raise the ground: a patch based 1.2 under the ground, flattened to 1.2
   over it within 8 world units. The top is level near the centre, is
   over the old ground within 4, and slopes at up to 25 degrees. `I`, `J`
   are `floor(X / 32)`, `floor(Y / 32)`. Pick a player position on open,
   level ground: the patch's base shows wherever the level is more than
   1.2 below `G` in that 32 by 32 cell.

   ```sh
   h2 agent world.patch.set '{"patches":[{"id":"plateau","at":[I,J],"z0":G-1.2,"flat":0}]}'
   h2 agent world.patch.stroke '{"tool":"flatten","at":[X,Y],"radius":8,"z":G+1.2}'
   h2 agent world.ground '{"at":[X,Y],"step":1,"size":[1,1],"live":true}'   # G + 1.2
   h2 agent world.object.set '{"id":U,"pos":[X,Y,G+1.4]}'                   # the player on top
   ```

4. Send a hunting squad from the far zone (a placement is followed by its
   hunt order), then sample once a second for 30 s:

   ```sh
   h2 agent firefight.command '{"command":{"place_squad":{"slot":0,"class":"elite","count":2,"zone":Z,"weapon_tier":0}}}'
   h2 agent world.ai '{"movement":true}'        # 30 times, a second apart
   ```

   For each actor and sample keep `behavior_name`, `sector`,
   `location_cached` and `movement` (position, velocity, ground support),
   and the live ground under it (`world.ground` with `live: true` at its
   x, y).

   | Pass | Reading |
   |---|---|
   | the squad hunts | velocity above 0 and the distance to the player falling in the first samples; a squad on `guard` at speed 0 is no test (job 0171) |
   | it climbs the patch | a sample within 4 of `[X, Y]` whose z is within 0.2 of the live ground there, above `G` |
   | it has a sector there | `sector` not null in those samples at this branch; null at `1f5081a123` |
   | it arrives | a sample within 2 of the player, or the player taking damage in melee |

   An actor that stops at the foot of the slope with a sector, or circles
   the player's x, y on the ground under the patch, points at a height
   test not read (the design page's "Not verified").

5. Place a squad on the plateau, then read it:

   ```sh
   h2 agent firefight.command '{"command":{"place_squad":{"slot":1,"class":"elite","count":3,"zone":Z,"weapon_tier":0,"at":[X,Y,G+1.2],"radius":2,"facing":0}}}'
   h2 agent firefight.state
   h2 agent world.ai '{"movement":true}'
   ```

   | Pass | Reading |
   |---|---|
   | placed | the reply's `appended`, and no `errors` row with its `seq` |
   | on the patch | three actors of slot 1's squad within 2 of `[X, Y]`, each z within 0.2 of the live ground under it (between `G + 0.8` and `G + 1.2`) |
   | with a sector | `sector` not null once `location_cached` is true |
   | facing | each faces +x |

   Then the refusals, each an `errors` row and no new actor: `at` 10
   above the plateau ("no ground within 6 world units below"), and
   `"radius":0.5` with `"count":3` (`INVALID_PARAMS` at the call).

6. `h2 agent world.patch.clear '{}'`, and stop the run.

The coordinates and the angle of step 3 follow from the stroke's weight
`(1 + cos(pi d / radius)) / 2`: the patch is over the old ground where
the weight is above a half, and its steepest slope is
`2.4 * pi / (2 * 8)`, about 0.47.
