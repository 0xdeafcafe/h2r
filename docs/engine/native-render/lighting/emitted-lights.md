# Emitted lights: plasma bolts and shield flashes

Status: Built; the live check is pending (see "Not verified").
Code: `crates/engine/render-bridge/src/native_lights/emitters.rs` (which objects, colours, the shield tracker, the cap), `crates/extensions/game-render/src/native_glow_lights.rs` (`emitted`, the frame step's source), `crates/engine/native-render/src/glow_lights.rs` (the switch). Tests: `render_bridge::native_lights::emitters::tests`, `game_render::lights_agent::tests::an_emitted_light_lists_with_its_kind_as_source`, `game_core::hot_glue::tests::the_emitted_light_and_spot_params_switch_them`.
Switch: `render.param emitted.lights` (1), in [inspect.md](../../../apps/studio/inspect.md) "Values"; no environment variable.

Under Lighting Evolved and Dynamic every plasma projectile in flight casts
a coloured sphere light, and a Spartan's or Elite's shield flashes a short
light when it is hit and when it pops. Retail draws none of them. They are
host lights drawn as the glow lights are
([glow-lights.md](glow-lights.md), "How it works", the "Draw" and "Which
frames" rows): layer 12 through the materials' own passes, no colour B, no
shadow.

## What retail carries

`h2 lights <map>` lists each `ligh` and its source (**V**, 03a, 05a, 05b,
07a, 08b, zanzibar and the shared caches):

| Retail light on a projectile or shield | Source |
|---|---|
| `effects\generic_lights\charged_bolt` | the plasma pistol's charged bolt |
| `effects\objects\vehicles\wraith\turrets\mortar\wraith_mortar` | the Wraith's and the guntower's mortar |
| `effects\objects\vehicles\banshee\banshee_bomb` | the Banshee's bomb |
| `objects\vehicles\phantom\plasma_turret\weapons\effects\phantom_bolt` | the Covenant turret's bolt; radius 0, so its lens flare alone (`shape` in `sim.lights`) |
| grenades, the rocket, the Brute Shot's grenade | their own lights |
| `effects\objects\characters\masterchief\shield_flash` (1.00 0.82 0.42, radius 2, 0.15 s) | a part of `masterchief_shield_depletion`: the Spartan's pop |

The plain plasma pistol and plasma rifle bolts, the needler shard, the
carbine slug, the Ghost's, Banshee's and Wraith's bolts, the sentinels'
beams and the fuel rod carry none; nor does an Elite's shield, or any
shield hit. Those are what this page adds. The lights retail has are
drawn by the game's own path ([native-lights.md](native-lights.md)).

## How it works

```mermaid
flowchart LR
  O[objects array] --> W[walk: bipeds and projectiles]
  W --> B[bolts by tag path]
  W --> S[shielded units by tag path]
  S --> T[shield tracker: hits, pops, once a tick]
  B --> N[nearest 8 bolts, 4 flashes within 60]
  T --> N
  N --> H[host lights, Evolved and Dynamic frames]
```

| Step | Rule | Code |
|---|---|---|
| Walk | the objects array (`[0x004e0300]`): type byte `+3`, body `+8`; the body's definition `+0`, bounding sphere `+0x30` / `+0x3c`, shield vitality `+0xf0` ([guest-layout object.rs](../../../../crates/hooking/guest-layout/src/object.rs)); bipeds and projectiles only | `emitters::walk` |
| Class | the definition's tag path (`sim_bridge::tag_names::path_of`), once a definition a map | `native_glow_lights::class_of` |
| Bolt | a projectile whose path's last part is in `BOLTS`; the colour is a retail light the same weapon fires with (table below); left out when it owns or carries a lit light (`glow::lit_owners`) | `emitters::bolt_of`, `bolts` |
| Shield | a biped whose path has a `masterchief` part (Spartan) or `elite` or `dervish` (Elite) | `emitters::shield_of` |
| Hit | the vitality falls by more than 0.005 between ticks and stays above 0: `HIT_TICKS` 5, reach the unit's radius plus 1.5, brightness 0.6 | `Shields::step` |
| Pop | the vitality falls from above 0 to 0: `POP_TICKS` 10, reach radius plus 3, brightness 1. A pop replaces a running hit; a hit does not cut a pop | `Shields::step` |
| Fade | linear over the flash's life, by game tick (`[0x00510c54] + 8`); the light follows the unit's sphere. A tick that goes back forgets every flash | `Flash::weight`, `Shields::lights` |
| Cap | per view the 8 nearest bolts (`BOLT_CAP`) and the 4 nearest flashes (`FLASH_CAP`) within 60 world units (`MAX_DISTANCE`) | `emitters::nearest` |
| Draw | a host light of the colour times its weight, beside the view's glow lights | `Emitted::light`, `native_glow_lights::source` |
| Which frames | Evolved and Dynamic; none is made while the last walk drew Retail (`glow_lights::emitted_active`) | `glow_lights` |

| Projectile (path's last part) | Colour | Reach | Retail light the colour is from |
|---|---|---|---|
| `plasma_pistol_bolt` | 0.08 1.00 0.06 | 1.5 | `effects\objects\weapons\pistol\plasma_pistol\muzzle_flash` |
| `plasma_pistol_charged_bolt` | 0.27 0.83 0.28 | 2.5 | `effects\generic_lights\charged_bolt` (left out where retail's is lit) |
| `plasma_rifle_bolt` | 0.48 0.69 0.94 | 1.5 | `objects\weapons\rifle\plasma_rifle\plasma_rifle_muzzle_flash` |
| `brute_plasma_rifle_bolt` | 0.95 0.48 0.48 | 1.5 | `brute_plasma_rifle_muzzle_flash` |
| `needler_shard` | 0.97 0.53 1.00 | 1.0 | `objects\weapons\rifle\plasma_rifle\muzzle_flash` (the needler's) |
| `carbine_slug` | 0.62 0.93 0.21 | 1.2 | `effects\objects\weapons\rifle\covenant_carbine\firing` |
| `beam_rifle_beam`, `plasma_cannon_bolt`, `plasma_turret_beam`, `ghost_bolt`, `banshee_bolt`, `wraith_minigun_bolt` | 0.00 1.00 1.00 | 1.5 to 2 | `effects\objects\weapons\fixed\plasma_cannon\plasma_cannon_fire` |
| `plasma_turret_bolt`, `phantom_turret` | 1.00 0.40 0.88 | 2 to 2.5 | `phantom_bolt` |
| `sentinel_aggressor_beam`, `sentinel_aggressor_welder` | 0.06 1.00 0.88 | 1.5 | `sentinel_charged_bolt_charge` |
| `flak_bolt`, `particle_cannon_component` | 0.44 0.98 0.51 | 2.5 | `flak_cannon_explosion` |

The shield colours: Spartan 1.00 0.82 0.42 (retail's `shield_flash`),
Elite 0.42 0.62 1.00 (`ghost_plasma_vent`, the Covenant blue).

## Checks

| Check | How |
|---|---|
| Which emitted lights drew | `sim.lights`' `glow` rows with `source` `plasma`, `shield_hit` or `shield_pop` ([agent-api-checks.md](../../../extensions/agent/agent-api-checks.md), "sim.lights") |
| Which lit a pixel | `render.pick {lights: true}`: an emitted light's row has `source` `glow` (it draws as a glow light) |
| A/B | `render.param emitted.lights 0` |

## Rules and limits

- A shield flash sits at the unit's sphere centre, not the hit's point:
  the damage's position is not read.
- The Spartan's pop also has retail's `shield_flash` where the game's
  ranking draws it; both light then.
- Classes are by tag path: a mod's projectile with another name has no
  light. Brutes, Jackals' shields and sentinels' shields do not flash.
- At most 12 lights a view, each one host light's layer-12 pass over the
  parts its sphere meets; the walk reads every object header once a view.

## Not verified

- Firing the plasma pistol and rifle down a dark corridor under Evolved:
  `sim.lights` lists `plasma` rows while the bolts fly and the walls take
  their colour.
- A shield hit and pop on an Elite (blue) and on the Chief (gold) in a
  firefight, `shield_hit` and `shield_pop` rows for a few ticks.
- That every listed path matches a disc projectile's on the maps not
  surveyed (the campaign maps beyond those above).

## Related

[glow-lights.md](glow-lights.md), [flashlight-spot.md](flashlight-spot.md),
[native-lights.md](native-lights.md), [vibey-lighting-lights.md](vibey-lighting-lights.md).
