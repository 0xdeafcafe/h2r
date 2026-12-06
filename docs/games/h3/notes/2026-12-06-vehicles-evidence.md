# Halo 3 vehicles: evidence (2026-12-06)

What [vehicles.md](../vehicles.md) rests on, read from retail Riverworld (`disc/halo3.iso`, `maps/riverworld.map`) and Guardian through the typed definitions, and from the Halo 2 store's retail vehicles. Base: master `95800240be` and the vehicles branch.

Reproduce: `H3_ISO=disc/halo3.iso cargo xtask test -p h3-map --disc` (the `vehi` round trip), `H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso cargo xtask test -p h3-convert --disc` (the conversion; it prints each vehicle's losses).

## The vehicles on the maps

| Map | `vehi` tags |
|---|---|
| Riverworld | warthog and its `chaingun`, `gauss`, `troop` turrets; banshee; mongoose; wraith and its `mortar`, `anti_infantry`, `anti_air`, `anti_infantry_anti_air_wraith` turrets; `machinegun_turret`; scorpion and its `cannon`, `anti_infantry` turrets; hornet; ghost; brute_chopper |
| Guardian | `plasma_cannon`, shade, mongoose, `machinegun_turret` |

Each vehicle fills one type block: the warthog and Mongoose `human_jeep_type`, the ghost and wraith `alien_scout_type`, the banshee `alien_fighter_type`, the scorpion `human_tank_type`, every turret `turret_type`, the hornet `human_plane_type`, the chopper `chopper_type`.

## Units

| Field | Halo 3 | Halo 2 | Reading |
|---|---|---|---|
| banshee turn rate | 9.4248 | 540 | radians against degrees (3π = 540°) |
| ghost speeds (forward, reverse, side) | equal to Halo 2's | | same unit |
| warthog seats, friction points | names, markers, radii | the same names | layouts agree by name |

## Model variants

| | Halo 3 `hlmt` | Halo 2 `hlmt` |
|---|---|---|
| variants | `+0x64`, `0x38` each | `0x38` each: name, region map `i8[16]` |
| regions | `+0x14`, `0x18` each; permutations at `+8`, `0x24` each, probability `+8` | `0x14` each: region, model region `u8`, `+6` = `0xffff`; permutations `0x20` each, index at `+4` |
| objects | `+0x20`, `0x1c` each: parent marker `+0`, child marker `+4`, child variant `+8`, reference `+0xc` (datum `+0x18`) | `0x10` each: parent marker, child marker, object reference |

Riverworld's warthog lists `default`, `gauss`, `wrecked`, `troop`, `no_turret`, `wrecked_turret`, each turret on marker `turret`. Halo 2's retail warthog attaches its turrets the same way.

## Physics mass

The Halo 3 `phmo` root mass is not the vehicle's: the warthog's root holds 28.7 and its rigid bodies 28.7 and 3293.4; the ghost's root holds 0.1. The conversion sums the rigid bodies' (`rigid_bodies +0x5c`).

## Correction (2026-12-06)

The Hornet fills `vtol_type` (`vehi +0x364`), not `human_plane_type`; no Riverworld or Guardian vehicle fills `human_plane_type`. Read from the same map: [2026-12-06-hornet-chopper-research.md](2026-12-06-hornet-chopper-research.md).
