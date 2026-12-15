# Halo 3 weapons and equipment as Halo 2 items

Status: Partly built (slice 13 of [import.md](import.md)). Weapons, grenades and the red and blue powerups convert with their projectiles, damage effects, world models, and Halo 3's own effects and sounds (the parts Halo 2 plays: sounds and damage), tuned from the Halo 3 tags, and name the Spartan's or the Elite's first-person graphs and their HUDs at the keys the biped and HUD steps store. Decals, particles and lights of an effect convert close to Halo 3's; its other parts are left out by name. The Halo 3 kinds Halo 2 lacks (the Spartan laser's weapon type and charge trigger, the sword charge, lock-on times, the empty and clang melee, the spike and firebomb projectile blocks, the four-slot grenade table) are written into the engine extension of the converted tags, in Halo 3's format ([Halo 3 fields](#halo-3-fields)). Halo 2's weapon update fires them from their Halo 2 fields; a Halo 3 step adds only the rules Halo 2 has no field for ([Triggers](#triggers)). The `halo3` sandbox is not offered until the store holds its player bipeds. Disc tier not run. What every multiplayer map holds and what becomes of it: [sandbox-audit.md](sandbox-audit.md).
Code: `crates/games/h3-convert/src/arsenal.rs` (`convert_item`, `convert_item_with`, `trigger_behavior`), `crates/games/h3-convert/src/glyphs/` (the pickup glyphs), `crates/games/h3-tags/src/weapons/` (their slots), `crates/tools/weapon-glyph/`, `crates/games/h3-sim/src/weapon/` (`heat`, `charge`, the step), `crates/engine/sim-objects/src/weapon_steps.rs`, `src/weapon/registered.rs`, `crates/games/h3-convert/src/effects.rs` (`convert`), `crates/games/h3-import/src/h3_store_level.rs` (`item_step`, `item_kind`, `exported_sound`), `crates/tools/workspace/src/sandbox.rs` (`resolve`), `content/halo3/sandboxes/halo3.sandbox.yaml`, `content/halo3/package.toml`. Tests: `h3-convert/src/arsenal_tests.rs`, `h3-sim/src/weapon/tests.rs`, `sim-objects/src/weapon/tests/registered.rs`, `h3-convert/src/effects_tests.rs`, `workspace/src/sandbox_tests.rs`, `h3-map/src/tag_tests.rs`, `h3-import/src/h3_store_import_tests.rs`.
Switch: none. A level takes the `halo3` sandbox through the `game.sandbox` setting ([asset-store.md](../h1/asset-store.md)).

The level step of `h2 import halo3` converts each weapon and equipment row of `halo3.sandbox.yaml` that the map holds into Halo 2 tags under `halo3\`, at the row's path. A Halo 3 level still places Halo 2's items (its native sandbox is `halo2`, [scenario.md](scenario.md)); a build for the `halo3` sandbox swaps each placed item by role to the converted Halo 3 tag. Every value is copied from the Halo 3 tag's field of the same meaning, named in our typed definitions; what has no Halo 2 home is a named loss.

```mermaid
flowchart LR
  rows[halo3.sandbox.yaml rows] --> step[h3_store_level::item_step]
  step --> conv[arsenal::convert_item]
  conv --> weap[weap or eqip]
  conv --> proj[proj per barrel]
  conv --> jpt[jpt! per damage slot]
  conv --> model[hlmt, mode, coll]
  conv --> effe[effe per effect slot]
  effe --> snd[snd! by exported key]
  weap --> store[store: halo3 keys]
  proj --> store
  jpt --> store
  model --> store
  effe --> store
  snd --> store
  store --> build[build for the halo3 sandbox: placed items swapped by role]
```

## How it works

`item_step` walks the Halo 3 file's `roles`. For each `weap` or `eqip` row it picks the kind (`item_kind`), finds the tag in the map by its path less `halo3\`, and calls `arsenal::convert_item`. A row the map lacks is counted as absent; a row whose kind Halo 2 has no counterpart for, or whose chain fails, is an error under the row's key, so the sandbox drops the row and names it. The tags are put once each, sharing the object step's written keys; the render models' material keys join the level's shaders: a stored Halo 3 shader where a native family covers the render method, a placeholder otherwise ([materials.md](materials.md), "Object materials").

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `weap` | `weap` | type 2, bounding sphere, `hlmt`, the render model as its predicted resource; the item layer (flags 0 to 2, message index, sort order, ground scales); the weapon fields of `WEAPON_FIELDS` (heat, zoom, autoaim, deviation, the magnetism as the aim pull `aim_magnetism_*`, movement penalties, age, power and movement rates, first-person offset and scope); `weapon_flags` bits both games share (the whole word goes in the extension); secondary trigger mode; class and name; weapon type (0 to 5) and multiplayer weapon type; the melee damage slots of `MELEE_DAMAGE` (the three combo hits and the lunge are Halo 2's slots); the extension ([Halo 3 fields](#halo-3-fields)); `first_person` ([First person and HUD](#first-person-and-hud)); `hud` |
| `weap` magazines | magazines | flags, rounds recharged, initial, maximum, loaded, inventory, reload and chamber times, rounds reloaded |
| `weap` `new_triggers` | triggers | flags, input, behaviour (`trigger_behavior`, [Triggers](#triggers)), barrel indices, prediction, autofire, actions, charging times (charging, charged, overcharged action, cancelled throw), illumination, spew time; the sidecar `h3_triggers` element ([Halo 3 fields](#halo-3-fields)) |
| `weap` barrels | barrels | flags 0 to 13, rate of fire, spin, shots per fire, recovery, magazine, rounds per shot, tracers, marker, prediction, noise; error and the second (dual wield) error profile ([Barrel slots](#barrel-slots)); dual wield damage scale; distribution; projectile, damage effect; ejection, illumination, heat, age, overload, angle change; the rates Halo 2 caches; firing effects' shot counts and damages; the sidecar `h3_barrels` element |
| `eqip` | `eqip` | type 3, the same header and item layer; powerup type, grenade type and time ([Equipment](#equipment)) |
| `proj` | `proj` | type 5, its model when it has one; flags 0 to 9; the flight of `PROJECTILE_FIELDS` (radii, arming, timer, velocities, guidance, gravity and damage ranges); velocity change distance and its inverse; every damage slot; material responses mapped to Halo 2's global materials; the `brute_grenade`, `fire_bomb_grenade` and `conical_spread` blocks in the extension |
| `jpt!` | `jpt!` | the player responses' vibration and effect-scale functions (Halo 3 mapping functions as Halo 2 blobs, `vehicle_functions::blob`: identity, constant, transition, periodic and a one-piece linear multi-spline; another kind is a named loss and the field stays empty), the damage response (`drdf`) the effect names ([Damage responses](#damage-responses)), radius, cutoff, side effect, category, effect flags 0 to 1, damage flags but bit 11, area core, damage bounds, cone angles, stun time, acceleration, rider scales, damage labels, AI stun, shake and EMP radii, camera impulse and shake (`DAMAGE_FIELDS`), player responses' scalars |
| `hlmt`, `mode`, `coll` | the same | as [objects.md](objects.md): the world model; the collision with a BSP physics slot per BSP, as a Halo 2 item has no `phmo`. A weapon or equipment whose `hlmt` names a `phmo` and no `coll` gets a `coll` built from the `phmo`'s solid shapes ([objects.md](objects.md), "Collision from the physics model"); a projectile does not (Halo 2 flies it as a point) |
| `jmad` | `jmad` | the world model's graph (reload, fire and ammunition counters on the world model), as a vehicle's (`characters::graph_out`, [animation.md](animation.md)); the `hlmt` names it |
| `effe`, `snd!` | the same | each effect or sound slot below ([Effects and sounds](#effects-and-sounds)) |

### Effects and sounds

Every slot that names an effect or a sound takes Halo 3's own: an `effe` is converted (`effects::convert`) and written once at its Halo 3 path under `halo3\`; a `snd!` references the corresponding [exported sound](sound.md). A slot whose effect has no part Halo 2 plays stays empty, named; an effect authored with no part and no particle system (the submerged impacts of the material effects, the shotgun's misfire) plays nothing in Halo 3 either, and says so as a by-design loss (`arsenal::EMPTY_BY_DESIGN`). An effect's particle systems become Halo 2's ([Particles](#particles)). Keeping Halo 3's own particle runtime and decals is designed in [h3-particles.md](../../engine/native-render/h3-particles.md).

| Slots (Halo 2, from Halo 3's of the same name) | Table |
|---|---|
| weapon: creation, collision sound, detonating, detonation, ready, overheated (`overheated`), detonation (`detonation`), pickup, zoom in, zoom out | `WEAPON_EFFECTS` |
| weapon damage: item detonation, ready, overheated, detonation (`detonation_damage_effect_230`) | `WEAPON_EFFECT_DAMAGE` |
| magazine: reloading, chambering | `MAGAZINE_EFFECTS` |
| trigger: charging; its charging damage effect | `TRIGGER_EFFECTS` |
| barrel firing effect: firing, misfire, empty; their damages | `FIRING_EFFECTS` |
| projectile: creation, detonation started, airborne and ground detonation, super detonation, detonation sound, flyby sound, impact (`object_impact_effect`) | `PROJECTILE_EFFECTS` |
| damage effect: its sound | `damage` |
| an effect part naming a `bloc` (debris) | type `obje` with a concrete `bloc` reference. `objects::convert_debris` uses the level object converter for one freely moving body with positive mass and solid collision. Repeated launches share the crate, model, collision, physics and materials but keep their own markers and velocity bounds. |
| an effect part naming a `proj` (a firebomb's sibling projectiles) | a part of type `obje` naming the converted `proj` (`effects::type_group`); the projectile converts with its own effects (`Cx::projectile`, a projectile that spawns itself names the tag being written) |
| projectile material effects (`foot`, first element's `effects`: an effect per global material) | the `effect` of the `proj` material response of that material; a material with no response gets an impact response (chance 1, any angle and speed), `Cx::material_effects`. Halo 2 plays a projectile's impact effect only from the `foot` at `obje +0x54`, kind `15 +` the response word (words 0 to 5), one element per material, and does not read the response's `effect` on an impact; so the same effects are also written as a `foot` at `<projectile path>_impact`, named in `object.material_effects`, under the kind of the response's first word and of its potential word (`arsenal::impact_foot`; [rebuild-effects.md](../h1/objects/rebuild-effects.md), "Projectile impact effects") |
| a weapon's own material effects (`foot`) | the `item.obje.material_effects` of the `weap`, a Halo 2 `foot` by `Cx::foot` (the weapon's impacts as an object; `aged_material_effects` stays a named loss) |
| a part naming a `rwrd` (water ripple), offered with the beams (`effects::convert_in`) | a part of type `deca` naming Halo 2's retail `effects\decals\ripples\water_ripples` (`effects::RIPPLE_DECAL`): the engine's water starts its ripple where an effect makes a decal at the surface (`water::ripple::note_contact`). A by-design loss (`effects::RIPPLE_STAND_IN`): Halo 2 has no ripple definition, so the size, rate and sweeteners are the retail decal's |
| a biped's or vehicle's material effects (`foot`, every kind) | a Halo 2 `foot` at the Halo 3 path, by `Cx::foot` ([bipeds.md](bipeds.md), "Footsteps and landings"; [vehicles.md](vehicles.md)) |

| Halo 3 `effe` | Halo 2 `effe` |
|---|---|
| loop start event, locations (marker names) | the same |
| events: skip fraction, delay and duration bounds | the same |
| a part naming a `ligh` | a part of type `ligh` naming the converted light (`effects::light`, `Cx::light`): `type` sphere or frustum (Halo 2's projected cone), `maximum_distance` as radius, specular radius and a frustum's cutoff, the colour function's first colour word as the diffuse and specular colours (a warm white when unreadable), `destroy_light_after` as the duration, brightness 1; the intensity function's values at its input 0 and 1 are the `ligh`'s `intensity_bounds` (upper, lower; Halo 2 blends them by the light's weight, which fades 1 to 0 over its duration, and the renderers scale the light's colours by the result), a constant one losing nothing and a curve naming its shape; a periodic, transition or linear one is a named loss; the lens flare is the converted Halo 2 `lens` in the `ligh`'s `lens_flare` ([Lens flares](#lens-flares); one that does not convert is a named loss); the gel is a named loss |
| a part naming a `snd!` or `jpt!` | a part of that type naming the stored sound or converted damage effect, with its environment, location, velocity, cone, angular velocity, radius modifier and scale bits |
| a part naming a `decs` | a part of type `deca` naming the converted decal chain (`effects::decal`, `Cx::decal`): one `deca` per `decal_system` element with a bitmap, chained by `next_decal`, with radius, lifespan, decay, overlap, the blend pick as `layer`, the tint as the colour bounds; what a `deca` has no field for is a named loss ([decals.md](decals.md), "Effect decals") |
| a part naming a `beam` (the Spartan laser's tracer and beam, the sentinel beam) | a part of type `obje` naming a projectile that carries the beam's contrails ([Beams](#beams)); a beam for the first person alone is left out, its third-person twin drawing it |
| a `bloc` with a separate velocity orientation, relative offset or rotation | left out and named. The [Halo 2 object part](../../formats/tags/effects.md#part-0x38) launches from the marker and cannot encode these transforms. The converter also rejects unusable locations, unsupported part conditions, scale bits and flags, and crates that would become fixed bodies or scenery. |
| a part naming a `cntl` (a projectile's trail) | none in the effect: the projectile that attaches the effect carries the contrail ([Contrails](#contrails)) |
| `looping_sound` (an `lsnd`) | the effect's `looping_sound`, converted through the same sound store as a material's loop (`effects::convert_in` offers the `lsnd` to the part closure, `Cx::sound`); one that does not store is named. An effect that is only a looping sound is written |
| a part naming a `lens` | a part of type `lens` naming the converted lens flare ([Lens flares](#lens-flares)) |
| a part naming a `sefc` (area screen effect) | not written, named ([Area screen effects](#area-screen-effects)) |
| parts of other kinds (light volumes, shield impacts, ripples), accelerations, conical distribution | not written, named |
| `particle_systems` (one emitter each) | a Halo 2 particle system with one emitter, its `prt3` converted ([Particles](#particles)); one that does not convert is named |

### Lens flares

A part naming a `lens`, and a `ligh`'s `lens_flare`, name the Halo 2 `lens` at the Halo 3 path (`effects::lens`, `Cx::lens`, written once however many name it); a part is of type `lens`, a light carries it in its `lens_flare` (`effects::light`, `Cx::light`; one that does not convert is a named loss on the light). Halo 2 draws no flare for a `lens` effect part (`native_render::part_scene`), so the light's flare is the one that shows. The flare's `bitmap` is the stored `halo3\<path>.bitm`. The layout is `h3_map` `defs/lens.txt`, read from the 55 lens flares of Riverworld (root to `+0x4c`; the function blocks after it are not read):

| Halo 3 `lens` | Halo 2 `lens` |
|---|---|
| `+0`, `+4` angles (radians; both 0 is "no angle test") | `falloff_angle`, `cutoff_angle` and their cosines; both 0 is written as pi, Halo 2's omni |
| `+8` occlusion radius, `+0xc` offset direction (0, 2) | `occlusion_radius`, `occlusion_offset_direction` |
| `+0x18`, `+0x1c` near and far fade distance | the same |
| `+0x20` bitmap | `bitmap` |
| reflection `+0` flags, `+4` bitmap index, `+8` rotation offset (degrees), `+0xc` radius bounds, `+0x14` brightness bounds, `+0x20` tint | the same fields; flag bits 0 to 3 only; position 0 (at the light); scales 1 |
| root flags `+0x30`, `+0x32`; reflection flag bits above 3, `+0x1c` (modulation, 0 to 1) and `+0x2c` (0 to 12) | not written, named |

**Not verified:** a converted flare's reflection can name an image its `bitm` does not hold or decode (`flare reflection bitmap <name> ...: bitmap_decode` in the log, a skipped reflection, not a stop); whether Halo 3's `bitmap_index` counts images the way Halo 2's does is not traced (`Image::read` refuses an index past the image count). The reflection's `+0x1c` and `+0x2c` and the root's `+0xe` and flags have no retail reader traced; the first two are left out rather than guessed as Halo 2's position. Halo 2's lens flags are zero because bits 2 and 3 drop the flare by the caller's kind ([effects.md](../../formats/tags/effects.md), "lens").

Tests: `h3-convert/src/effects_tests.rs` (`a_lens_flare_becomes_a_halo_2_lens`, `a_lens_with_no_angles_is_omni_and_its_flags_are_named`, `a_lens_part_is_kept`, `a_lights_lens_flare_becomes_the_halo_2_lens`).

### Beams

Halo 2's effect parts play no contrail: the part switch handles damage, object, sound, decal, light, lens flare and character parts, and any other group only sets a warning byte ([effects.md](../../formats/tags/effects.md), "Part"; `sim_effects_parts.rs`). Retail contrails are attached to objects, so a `beam` part becomes an `obje` part naming a projectile with no model that attaches the beam's contrails (`effects::beam_projectile`, `Cx::beam_tag`), keyed `<beam path>_carrier_<event milliseconds>ms`; each beam system is a `cont` (`effects::contrail`) at `<beam path>_<milliseconds>ms` (`_<n>_` before it for the second system on), and one `pphy` (`halo3\fx\beam_point_physics`, mass and density 1) is every point's physics.

```
effe part (type obje, location = the weapon's marker)
  `-- proj `..._carrier_450ms`   no model, no damage; flies length / (1/15 s), range = length, timer 2/15 s
        `-- attachment cont `..._450ms`   marker none (the origin); one per beam system
              points: state 0 (width, colour, alpha) holds half the event's duration, state 1 (alpha 0) fades over the rest
```

| Halo 3 `beam` system (`h3_map` `defs/beam.txt`) | Halo 2 |
|---|---|
| `length` function (its greater output; 120 on all six on Guardian) | the carrier's range, and its speed (length over `BEAM_FLIGHT`, two ticks) |
| the event's duration bounds (their middle, at least one tick) | the points' hold and fade (`PartCx::lifetime`) |
| `profile_thickness` function's greater output | the contrail's point width |
| `profile_alpha` function's greater output; the colour | the point colour's alpha; red, green, blue |
| colour: the palette gradient's tint (`particles::palette_tint`) when the render method's albedo is palettized, else the colour function's first colour word, else white | the point colours |
| render method `base_map` (else `alpha_map`) | the contrail's bitmap, the stored `halo3\<path>.bitm`; no sequence |
| `blend_mode` option: additive, add_src_times_srcalpha (alpha-multiply add), alpha_blend, multiply, double_multiply, maximum, opaque | `framebuffer_blend_function` 3, 7, 0, 1, 2, 6, 10; the others are named as approximations (`effects::contrail_blend`) |
| `uv_tiling`, `uv_scrolling` | the contrail's texture repeats and animation, both a rate in texture repeats a second (read as the same unit, not traced in either game's code) |
| `profile_shape` cross and n-gon | a viewer-facing ribbon, which shows the same from every side; named, by design |

Named losses (`effects::BEAM_LOSS`, under the beam's key): the beam's offset, rotation, profile density and offset, intensity, black point and every function of its age or position; a curve of thickness or alpha is drawn at its maximum (by design: a contrail point's width and alpha follow its age, not its place along the beam); the beam ends where its projectile hits (or at its length), not at the effect's second location (`secondary_location_beams_index`; by design: Halo 2's effect part names one location and a projectile to trail, and its contrail has none of those profile fields); a projectile that hits the shooter or a wall at the muzzle ends the beam there.
The beam is drawn a tick later than Halo 3's and trails behind a flying object, where Halo 3's is a ribbon between two locations. Evidence for the layout: [the note](notes/2026-12-11-beam-effect-scenery-evidence.md). Not run in the game.

### Contrails

A contrail system (`cntl`, `defs/cntl.txt`) is a trail a projectile leaves, and Halo 2's effect parts play none, so it converts the way a beam does: the converted `proj` that attaches an effect with a `cntl` part (the battle rifle's bullet, the plasma bolts) gets an `object` attachment of type `cont` at the part's marker, one per system (`arsenal::projectile_contrails`; the system's `contrail_system` elements are read by `effects::read_contrail_system`). The look is a beam's (`arsenal::contrail_picture`, the same `effects::contrail` writer), with the differences below. The effect names the `cntl` part left out, as the beam's does.

A projectile trail inherits the source attachment's `primary_scale`. Halo 2 reads the named object function when it creates and updates a `cont` (`0x17bb50`, `0x17bba0`, `0x17bce6`). `arsenal::check_trail_scale` requires a single direct export driven by the projectile handler (`0xfbe70`) and a curve that `vehicle_functions` can write exactly.

The Needler shard's `attached` maps `projectile_attach` to `1 - x`. The missile pod's `exhaust_trail` maps `acceleration_range` to `x` with the always-active flag. Unsupported or missing functions and secondary scales leave the affected attachment out with a named loss.

The owner attachment and the standalone `effe` are separate exports. An effect containing only a trail still has no playable Halo 2 part. An additional unsupported light volume (`ltvl`) has its own loss. A vehicle or an explosion needs its own moving attachment and activation rules.

| Halo 3 `contrail_system` | Halo 2 `cont` |
|---|---|
| `emission_rate` function's greater output (profiles a second; 30 when unreadable) | the contrail's point generation rate |
| `profile_lifespan` function's greater output | the points' hold and fade, as a beam's duration |
| `profile_size` function's greater output | the point width |
| `profile_alpha`, `profile_color`, the render method's bitmap and blend mode, `uv_tiling`, `uv_scrolling`, `profile_shape` | as a beam's ("Beams") |

Named losses (`effects::CONTRAIL_LOSS`, under the contrail system's key): the profiles' self acceleration, offset, rotation and rotation rate, the secondary alpha, the black point, the palette gradient over a profile's age, the intensity, the origin and edge fades, the level of detail and every function of a profile's age, speed or the effect's scales (by design: Halo 2's `cont` has no such fields). A blend Halo 2's contrail lacks (`add_src_times_dstalpha`, `inv_alpha_blend`, `pre_multiplied_alpha`) is drawn as the nearest it has, a by-design loss (`effects::BLEND_BY_DESIGN`). The contrail follows the projectile as a Halo 2 contrail does.

[The layout evidence](notes/2026-12-11-terrain-env-contrail-colourfn-evidence.md) still needs a game check.

### Particles

A Halo 3 particle system (`effe` `particle_systems`, `prt3`) is converted by `particles::convert_prt3` and `particles::spec` (`crates/games/h3-convert/src/particles.rs`) into the values the Halo 1 conversion's builders take (`h1_objects::particles`: `particle`, `particle_system`), so a muzzle flash, an impact or an explosion plays through Halo 2's particle renderer. The conversion is close to Halo 3's, not exact.

| Halo 3 | Halo 2 |
|---|---|
| `prt3` render method `alpha_map` (else `base_map`) | the `prt3` bitmap parameter: the `halo3\<path>.bitm` the bitmap step stored; its size sets `lod_offset` |
| render method `blend_mode` | the stem: `additive`, `add_src_times_srcalpha`, `add_src_times_dstalpha`, `multiply_add`, `maximum` on `particle_additive`; every other option on `particle_alpha_blend` (the two exported Halo 2 shader templates) |
| `prt3` `palette` texture (a gradient bitmap) | the colour over the particle's age: the `prt3` `color` property (input 0), a Halo 2 colour function of four stops, the gradient's colour at 0, 1/3, 2/3 and 1 of its longer axis (`particles::gradient_stops`, `colour_function`, `with_colour`; Halo 2's `Function::output_colour` blends them); the emitter tint stays white. A gradient that does not read stays the old one tint, the average of its far half (`palette_tint`), and its colour over the age is a loss |
| `prt3` `frames`, a sheet of several, whose bitmap has a sprite sequence of two or more | the bitmap's sprites (the converted `bitm` carries them), the `frame` property a ramp 0 to 1 over the particle's life, `prt3` flag `0x8` (the last sprite is the end), so the sprites play in order |
| `prt3` `frames`, a sheet whose bitmap has no sprites | the first frame as the static `uv_window` |
| `emission_shape` 0 to 9 (sprayer, disc, globe, implode, tube, halo, impact contour, impact area, debris, line) | the emitter's `emission_shape`, the same ten in the same order (`sim_effects::particle::shape`, the shape stage `0x249170`); the emitter's distance (`ending_interpolant_function`, the middle) is the `shape_input` radius: a disc and a tube are rings of it, a globe, implode and halo are a sphere of it, a line is a stretch of the y axis, impact contour and area are the effect's two basis floats (**S**: the emitter's distance is the radius, from the weapons' tube, halo and line values) |
| emitter angles (`ending_interpolant_function_2`, `_3`, degrees; the larger maximum) | the emission cone, the emitter's `velocity_input` in degrees (the polar angle of a tube, halo, line and impact area); a globe with no angle is 180 |
| `particle_initial_rotation_rate_..._function` (turns a second, the middle, else the maximum) | the emitter's spin rate, `spin_rate`, in degrees a second (times 360), and the `prt3` copy's `rotation` property the particle's phase (input 11, turns): the sprite turns as the spin adds to its phase |
| emitter `particle_movement_flags` and `movements` of type 0 (physics), 1 (collider), 2 (swarm), 3 (wind) | a `pmov` of the same kinds (Halo 3's flags are `pmov`'s: physics, structure, media, scenery, vehicles, bipeds, swarm, wind), each stage with Halo 2's two words for its kind (7 0, 3 0, 0x1ff 0, 5 8) and its parameters with Halo 2's ids (kind 0 `0..2`, kind 1 `0..1`, kind 2 `0..8`, kind 3 `0..2`) as constants at their range's middle. The physics alone is `halo3\particle_physics\g<0>_d<1>_t<2>` (hundredths, `n` for minus; a value that is not a whole number of hundredths is `x` and its bits in hex, so one name is one tag); any other is `halo3\particle_movement\f<flags>_k<kind>_p<id>v<value>...` (`particles::movement`, `movement_tag_of`) |
| emitter starting count (`ending_interpolant_function_4`), emission rate (`_6`) | count: `starting + rate x event duration`, the event given one tick at least |
| emitter lifespan (`_7`), initial velocity, alpha | lifespan, initial speed, emitter alpha |
| emitter size times its two scale multiples (maximum) | the size (half the sprite's width) |
| scale multiples and alpha that are curves (type 8 functions of lines, cubics and spline 2 pieces; a spline 2 piece is its cubic of the piece's own age raised to the piece's exponent, `particles::piece_value`) | the size and alpha over the curve's input: the `prt3` copy's `size` and `alpha` properties, a linear key function through the curve at 0, 1/3, 2/3 and 1 of the input, as a fraction of the largest value (`particles::age_samples`, `with_look`). The property's `input` is Halo 3's `input_variable` as Halo 2's particle input (`particles::h2_input`: age 0, system age 4, random 2, the correlations 3, 14, 15, the system phases 5, 6, location emission 7, game clock 8, effect scales 9, 10, particle phase 11, location byte 16; **S**, by name), and its `output_modifier` (plus 1, times 2) and `modifier_input` are Halo 3's. The copy's key adds the samples in 255ths (`look_key`; a feed that is not the age and `_r` for a rotation follow), and the copy's samples are rounded to them, so one key is one tag |
| `location_index` | the system's location |

`particles::with_look` retains the base `prt3` input mask at `+0x98` and adds each size and alpha feed, its modifier input and the phase (bit 11) for a spinning sprite. The shared particle callback uses this mask to supply the inputs the variant reads.

What a system does not carry is named per effect, only for the emitters that have it (`particles::not_carried`, `PALETTE_LOSS`, `losses_of`): a stage's flags without the stage, a size or alpha curve with a piece of type `0xa` (a loss), and, in a line of their own that says "by design" (`design_losses_of`, counted as Halo 2's design): the `breakable_surface` shape (Halo 2's shapes end at the line, ten), the particle's starting angle (Halo 2 starts every particle at a random phase of its spin), a movement parameter past the ids Halo 2's stage of its kind has, a curve of an input Halo 2's particle does not have (system random, the fourth correlation, emission time, distance, explosion) and two size curves of two inputs (Halo 2's size is one function; the range's middle stands). The impact contour and area shapes read the effect's two basis floats (`+0x74`, `+0x78` of the effect datum), which a Halo 3 effect does not set: those shapes place their particles at the emitter until a caller does (**S**, not run in the game).

Each function's output range is the two big-endian floats at `+4` and `+8` of its bytes (the emission rate's, when those are zero, at `+0x10` and `+0x14`); a range is taken at its middle, a scale or alpha curve at its maximum. Physics parameter 0 reads as the gravity scale (1 on sparks and casings, 0 on a plain particle, -0.1 to -0.4 on smoke and fire, which rise), 1 as the drag (1 to 10, most 3 and 4) and 2 as a third value (0 to 5, most 0) (Halo 3 weapon effects, [note](notes/2026-12-07-h3-particles-emitter-mapping.md#second-reading)); the values are written as they are, on the reading that Halo 2's kind 0 stage has the same ids and stage words (**S**, until a game run shows sparks fall and smoke rise).

The importer reports omitted curve pieces of type `0xa`, curve shapes finer than four keys, the `prt3` attachments and its collision and death effects. A `prt3` or a system that does not convert (no stem, no bitmap in the map, no particles, no size) is named under its key and leaves that system out; the rest of the effect converts. A caller with no Halo 2 stems (`arsenal::convert_item_with`) leaves every system out, counted.

Every path that converts an effect takes the Halo 2 particle stems from the tag store (`h3_store_import::halo2_particle_shaders`) and converts its particle systems on them: the placed items (`convert_item_with_particles`), the sweeteners and the other material effects (`convert_refs`), the grenade table (`convert_grenades`), the player globals (`convert_globals_with`, given the item sound store too: the grenade throwing effects play their sounds), the Spartan's and the Elite's bipeds (`convert_player_with`), the placed objects' devices (`convert_object_with`) and a vehicle and its unit weapons (`convert_vehicle_with`), all given the level's `LevelInputs::particles`. The un-suffixed entry points pass none, so their effects name the systems as "particle systems left out: no Halo 2 particle stems were given"; the import never uses them.

A unit weapon (`ItemKind::UnitWeapon`) may have no world model, as retail Halo 2's `ghost_gun` names none ([vehicles.md](vehicles.md)). Vehicles, campaign starting profiles and AI squads can hold such items. For campaign exports, `arsenal::campaign_unit_weapons` combines both slots of every profile with eligible squad gear and excludes world placements. The level's `item_step` keeps sandbox roles and aliases on the pickup path.

The Ark's `gs_profile` names `monitor_welder` directly. Its exported `weap` keeps the original path and null model reference. If a unit weapon names a model, the exporter converts the model chain as usual.

Halo's control room requires three separate weapon tags. The Monitor's `monitor_beam` has no world model. Johnson's `spartan_laser_overloaded` and the `johnson_swap` profile's standard `spartan_laser` share their source model and retain separate weapon records.

### Damage responses

A `jpt!` names a damage response (`damage_response`, a `drdf` tag) of classes, each for the shielded, unshielded or any target. `arsenal::damage_response_classes` (`Cx::damage`) puts them into the Halo 2 `jpt!`:

| `drdf` class | Halo 2 `jpt!` |
|---|---|
| a class with a screen flash or a rumble | one more `player_responses` element, before the effect's own (`arsenal::responses_with_classes`): response type, flash blend mode (`flash_type`), priority, duration, fade function, maximum intensity, flash colour, the two vibration durations and functions (`vehicle_functions::blob`) |
| screen flash blend add, multiply, alpha blend, max | lighten, darken, tint, max |
| double multiply, multiply add, inverse alpha blend | darken, lighten, invert, Halo 2's nearest (named) |
| camera impulse and shake of one class (all, then unshielded, then shielded) | the effect's `duration`, `rotation`, `pushback`, `jitter` and the shake fields, when the effect has no impulse or shake of its own; a second class's numbers and a response's when the effect has its own are named |
| directional flash (duration, fade, size, inner and outer scale, colour) | the effect's Halo 3 extension, the shielded and unshielded slots (`arsenal::directional_flash`; an `all` class fills both); the HUD's damage glow reads it ([hud.md](hud.md), "Damage glow"); a second class's different shape is named |
| motion blur, flag `ignore_on_no_damage` | none: named |
| the effect's own player responses, when it names a damage response | after the classes, their screen flash cleared (type none, duration and intensity 0) and their rumble kept, named (`arsenal::OWN_FLASH_SUPERSEDED`): Halo 2 takes the first response of a hit's class ([damage-flash.md](../../engine/sim-objects/damage-flash.md)), so the damage response's, whose full-screen intensity is 0 on the disc's maps, is the one shown, and no Halo 2 preset flash fires |

A weapon's `firing_damage`, `misfire_damage` and `empty_damage` name a `drdf` directly (the shake, rumble and flash of the shot; Halo 3 has no damage there). `Cx::damage_slot` converts such a slot to a Halo 2 `jpt!` of the `drdf`'s path through `arsenal::damage_response_effect`: a damage effect of no damage (radius and bounds zero) whose `player_responses` and camera impulse and shake are the classes' (same table as above, the camera of the first class landing in the effect's own fields), referenced from the firing effect's slot. Test: `a_damage_response_is_a_damage_effect_of_no_damage` (`arsenal_tests.rs`).

The layout is Assembly's retail Halo 3 plugin (`h3-map` `defs/drdf.txt`), not yet proven on a retail tag beyond the group round trip in `tag_tests`; the blend mode mapping is by the meaning of the modes, not read from a Halo 2 consumer. Tests: `a_damage_response_becomes_player_responses_and_the_effects_camera`, `a_damage_response_s_directional_flash_is_carried_per_slot`, `a_damage_responses_classes_come_before_the_effects_own_flashless_responses` and `a_flash_blend_maps_to_halo_2_s_nearest_type` (`arsenal_tests.rs`).

### Area screen effects

An effect part naming a `sefc` (area screen effect: Halo 3's distance-faded grade of the whole frame, as a grenade's flash or a plasma burst's tint) is not converted. The loss line is `part sefc left out: area screen effect: Halo 2 has no screen effect with a distance falloff` (`effects::lost_kind`; `sefc` is not in `effects::KEPT_GROUPS`).

An `egor` is a pair of function-driven scalars and a shader chain: the scenario's screen effect entries start it, gated by function values (`engine::screen_effects::gated`, `drawn`), its pass is a shader's layer-15 template pass (`native_render::screen_look`), and the call supplies two scalars, engine inputs 41 and 42 (`SCREEN_SCALARS`). It has no field for exposure, hue, saturation, contrast, gamma or a colour filter: the grade would have to be authored as Xbox pixel shader bytecode per effect, which the converter does not write. Nothing in an effect part starts an `egor`, and no input of it is the viewer's distance from a world point, so there is no way to fade it by distance. Adding one would be a second grading path beside the first, so the area screen effect is left a named loss until Halo 2's own path can express it.

The Halo 3 layout is not read by `h3-map` any more (no `defs/sefc.txt`); the part's `effe` enum value `sefc_area_screen_effect` stays in `defs/effe.txt`.


## Halo 3 fields

A `weap` and a `proj` are written in Halo 3's format (`built` in `arsenal.rs`: the `h2ex` signature and the whole root, the `·h3` marker, [tag-definitions.md](../../formats/tags/tag-definitions.md), "Engine extensions"). A Halo 3 field with a Halo 2 field of the same meaning is in Halo 2's field and nowhere else; the rest is in the extension, with the layouts and the reading side in [h3-weapons.md](weapon-sim.md), "The extension bytes".

| Halo 3 | Where | Written by |
|---|---|---|
| weapon flags (whole word), secondary flags, weapon type (0 to 9; 7 the Spartan laser), melee damage reporting type | `weap` `h3_weapon_flags`, `h3_secondary_flags`, `h3_weapon_type`, `h3_melee_damage_reporting_type`; Halo 2's `weapon_flags` and `weapon_type` keep the shared bits and 0 to 5 | `weapon_extension` |
| empty and clang melee damage and response, the clang effect | `weap` `empty_melee_*`, `clang_melee_*`, `clang_effect`, each converted as any damage or effect slot | `Cx::weapon` |
| a trigger's behaviour (0 to 7), charged drain rate, lock-on hold, acquire and grace times; charging continuous damage response, discharge effect and damage effect | `h3_triggers`, one element per trigger; the charging, charged, overcharged and spew fields are Halo 2's | `trigger_extension` |
| a barrel's flag word, look-pitch error rates and power, damage reporting type | `h3_barrels`, one element per barrel; heat and age per round are Halo 2's | `barrel_extension` |
| `brute_grenade` (the spike's spin, drag and attach numbers), `fire_bomb_grenade` (projection offset), `conical_spread` (counts, exponent, angle) | `proj` `brute_grenade_*`, `fire_bomb_projection_offset`, `conical_spread_*`; `h3_blocks` says which blocks the source had | `projectile_extension` |
| the `matg` grenade table: four slots (fragmentation, plasma, spike, firebomb) of maximum count, throwing effect, pickup `eqip` and projectile | slots 0 and 1 fill Halo 2's `grenades` block (count, throwing effect, pickup, projectile); `matg` `h3_grenades` holds only slots 2 and 3 | `player_globals::sheet_record` |

`arsenal::convert_grenades` converts what the four slots name, as dependencies of the globals sheet: the throwing effect as an effect, the pickup as an `eqip` of grenade type 0 to 3 (the same value in `grenade_type`; powerup type 6), the projectile as a `proj` with its chain. The sheet's tags and losses carry them into the store ([player_globals.rs](../../../crates/games/h3-convert/src/player_globals.rs)). The sheet converts without a sound store, as its falling damage effects do, so the effects of the spike and firebomb play no sound until it is given one (a named loss per sound).

### Barrel slots

Halo 2's barrel is Halo 3's less the look-pitch error, the campaign age and the secondary and crate projectiles; the look-pitch error is in the sidecar, the age per round is Halo 2's `+0xa8`.

| Halo 2 | Halo 3 |
|---|---|
| `+0x38`, `+0x3c` | error acceleration and deceleration time (`+0x38`, `+0x3c`) |
| `+0x48`, `+0x4c` | the second error profile's times (`+0x54`, `+0x58`) |
| `+0x50`, `+0x54` | their inverses |
| `+0x58`, `+0x5c` | minimum error, error angle (`+0x64`, `+0x68`) |
| `+0x70`, `+0x74`, `+0x78` | the second minimum error and error angle (`+0x7c`, `+0x80`) |
| `+0xc4` to `+0xe0` | the inverse of each time (`BARREL_RATES`); a zero time is 1000 per second |

### Triggers

Halo 2's weapon update fires every converted Halo 3 weapon: its trigger loop (`sim-objects` `weapon/triggers.rs`), barrels (`barrels.rs`) and heat (`state.rs`) read the trigger, barrel and heat fields the converter writes ([the table above](#how-it-works)). There is no second trigger loop. Trigger behaviours 0 to 5 are both games' and keep their value; the two Halo 3 adds run on Halo 2's charge arm (`trigger_behavior`):

| Halo 3 behaviour | Halo 2 behaviour | Multiplayer weapons (retail census, [the note](notes/2026-12-06-h3-weapons-research.md#retail-weapon-data)) |
|---|---|---|
| 0 spew, 1 latch, 2 latch-autofire, 4 latch-zoom | the same | rifles; the missile pod (latch); the plasma pistol (latch-autofire, charging 0.8 s); battle rifle, carbine (latch-zoom) |
| 3 charge, 5 latch-rocketlauncher | the same | none |
| 6 spew-charge | 3 charge, with the step's `ChargeRule` | the Spartan laser |
| 7 sword-charge | 3 charge; the strike at the discharge is a named loss | none |

The Spartan laser on Halo 2's charge arm, by the retail numbers (one trigger, charging 2.5 s, charged 0, overcharged action 2, barrel 0 the tracer at 20 a second, barrel 1 the beam at 30 a second with heat 1.0 a round; overheated at 1.0, recovered at 0.1, cooling 1.0 a second):

```text
 press (fresh) --> idle arm 3: 103ce0 begins the charge, state 1, countdown 2.5 s
 held, state 1 --> barrel 0 (tracer) requested each tick          [ChargeRule]
 let go early  --> barrel 0 fires once, reset; a fresh press is owed [ChargeRule]
 countdown 0   --> 102d60: state 2, charged time 0
 state 2       --> 102f10: overcharged action 2, discharge: barrel 1 (beam)
 beam round    --> heat 1.0 >= 1.0: overheat, deferred while the beam's burst runs [HeatRule]
 cooling 1.0/s --> under 0.1 the laser may charge again; still held: no new charge [ChargeRule]
```

A number that differs by game and not by weapon is the match's model's: the step's rules are asked only when the match's movement model is `halo3` (`WeaponSteps::route`, `Route::Registered`); under another model the same converted tag takes Halo 2's arm and heat rule, and the gap is named once per definition (`weapon/registered.rs` `model_of`). Both games tick at 30 Hz. The charge countdown is Halo 2's callees' ([Not verified](#not-verified)).

### What Halo 2's update does not do

Each rule below is a step only because Halo 2 has no field or behaviour for it. `h3_sim::weapon::Halo3Weapon` answers it through the weapon seam (`sim_objects::weapon_steps`); the engine asks at one place each and names no game.

| Rule | Halo 3 (XEX) | Why Halo 2 cannot | Step | Asked in |
|---|---|---|---|---|
| The overheat and the cooling wait while a heat-generating barrel is in its burst (type 7) | `0x820fe428`, the heat block | Halo 2's `weapon_type` has no 7 (`h3_weapon_type` carries it); Halo 2 overheats at the limit mid-burst | `heat::rule`, `HeatRule::latched` | `weapon/state.rs` `heat`, at the limit |
| The hold bit is cleared at the overheat for type 7 | same | Halo 2 clears it for its type 3 only | `HeatRule::clears_hold` | same |
| A charge needs a fresh press (spew-charge) | idle arm 6, bit 0 | Halo 2's charge arm charges again while the trigger is held | `charge::rule`, `ChargeRule::fresh_press` | `weapon/triggers.rs` `idle_three`, `state_one` |
| The first barrel fires every held tick of the charge (spew-charge) | state 1, `0x820fe428` | Halo 2's state 1 fires no barrel while held | `ChargeRule::spew_while_charging` | `weapon/triggers.rs` `state_one` |
| The melee blow, the clang and the lunge's dash | [weapon-sim.md](weapon-sim.md#melee) | Halo 2's melee has one blow and no clang | `melee`, `dash::lunge` | the melee hook |

Carried in the extension and not run, each named here:

| Halo 3 | Set on a multiplayer weapon | Why it is not run |
|---|---|---|
| `charged_drain_rate` | the plasma pistol, 0.03 a second | Halo 3 ramps a charge amount by it and discharges a pistol held charged once it is full, about 33 s; Halo 2's charged state holds until the release. Halo 2's charge, release and overcharge run the pistol |
| lock-on hold, acquire and grace times | the missile pod (3.0, 0, 1.0 s), the Hornet missile (hold 1.5 s) | Halo 2's latch arm fires them and the shot tracks by Halo 2's `tracking_type` (copied, `WEAPON_FIELDS`) and aim; Halo 2 has no field for the timers |
| sword-charge's strike | none | named loss (`trigger_behavior`) |
| the charge amount on the HUD (`hud_aux::publish_charge`) | the laser's meter | no step keeps a charge amount: the HUD's charge input (`0x2a`) reads 0 |

### First person and HUD

| Halo 2 | From |
|---|---|
| `first_person` elements (two slots) | Halo 2 picks the element by the player representation (`weapon_model_index`: 0 the Spartan, 1 the Elite) and ends the first person when the index is past the block, so `arsenal::character_slots` fills both: Halo 3's two elements keep their places, and a weapon naming one (the rifles, magnum: the Arbiter's folder holds graphs they do not name) gives it to the Elite too, a named loss (the Elite's arms bind by node name, and theirs are among the Spartan graph's). Tests: `a_weapon_with_one_first_person_element_serves_the_elite_too`, `a_weapon_with_both_first_person_elements_keeps_each_in_its_slot`, `a_first_person_element_with_no_graph_does_not_shift_the_slots`, `a_weapon_with_no_first_person_graph_has_no_slots` |
| `first_person` element `animations` | each Halo 3 `first_person` element whose graph is under `objects\characters\masterchief\fp\weapons\` (`FIRST_PERSON_GRAPHS`, the Spartan's) or `objects\characters\dervish\fp\weapons\` (`ELITE_FIRST_PERSON_GRAPHS`, the Elite's): the graph's own key, `halo3\<path>.jmad`, which the biped step stores (`characters::first_person_graph`) |
| `first_person` element `model` | the element's first-person weapon model, converted here as a `mode`, skinned or rigid (`model::to_halo1_skinned`, [animation.md](animation.md)) |
| `hud` (`+0x2b0`) | `halo3\<chdt path>_h3_hud.nhdt`, the HUD step's `nhdt` for the weapon's `hud_interface` (`hud_key`) |

The keys are named, not checked: a build for `halo3` that reaches one the store lacks fails naming it. The import stores them in its biped and HUD steps.

### Equipment

| Role | Halo 2 |
|---|---|
| `equipment.grenade.frag` | powerup type 6, grenade type 0 |
| `equipment.grenade.plasma` | powerup type 6, grenade type 1 |
| a red powerup (`multiplayer_powerup` flavour 0) | over shield: type 2, 60 seconds |
| a blue powerup (flavour 1) | active camouflage: type 3, 45 seconds |

| the deployables (bubble shield, power drain, regenerator, trip mine, grav lift, flare, jammer, instant cover) | powerup type 6, grenade type 0 and the Halo 3 extension: the kind and the tag's numbers ([equipment.md](equipment.md)) |
| `equipment.custom.powerup` | over shield (type 2, 60 seconds) with kind 9; the variant's traits are not read |

A Halo 3 `eqip` has no grenade field (Halo 3's globals list its grenades), so the role decides the grenade type; the globals' table converts its four pickups by their slot (0 to 3). Halo 3 keeps a powerup's time in the game variant, so the time is retail Halo 2's. A deployable's rules run in `h3_sim::equipment` ([equipment.md](equipment.md)).

## Pickup glyphs and the other pictures

Halo 2's pickup and swap rows end in a picture of the weapon (a glyph in the conduit fonts, U+E112..U+E12B). Halo 3 has no such font glyphs, so `h2 import halo3` draws one per converted weapon from its own render model and markers, and the four grenades in code, with the drawer Halo 1 uses (`weapon_glyph`, [button-icons.md](../../platform/input/button-icons.md), "Halo 3 weapon glyphs").

The slots are U+E780..U+E799 (`h3_tags::weapons`, 22 weapons and 4 grenades, in `halo3.sandbox.yaml`'s order, disjoint from Halo 1's U+E700..U+E70D), the file `<data>/h3/weapon-glyphs.h3wg` (`content::store::h3_weapon_glyphs`), written by the import (`h3-import/src/h3_store_glyphs.rs`), read at boot, and added to every font by the `glyphs` kit. A weapon whose model has no muzzle marker and no hand or ground marker is named in the import's output and keeps no glyph. The pickup and swap rows that would name the glyph (`h3_tags::weapons::prompt_argument`) have no converted text to sit in yet (see button-icons.md for the missing pieces).

Which pictures Halo 3's data gives a Halo 2 screen:

| Picture | Source | State |
|---|---|---|
| Weapon pickup and swap glyph | the weapon's render model and markers | drawn at import (above); the rows are not built |
| Grenade glyph | none (a grenade has no good model for a side view) | drawn in code |
| HUD weapon icon, ammo icon and tick meter, crosshair, stowed-weapon icon | the `chdt` weapon collections' bitmaps | converted as Halo 3 bitmaps and ramps ([hud.md](hud.md)); the panels are "planned" there |
| Level picture for the Open level card and the map list | `maps/images/m_<map>.blf` | stored as `halo3\level_pictures\<stem>` ([level-info.md](level-info.md)) |
| Red and blue powerup, deployable equipment | none | not drawn: a powerup is picked up with no prompt and a deployable has no use prompt |

## Interfaces

- `h3_convert::arsenal::convert_item(set, id, prefix, halo2_globals, kind)` returns an `objects::Object`: the item first, its chain, the material keys and the losses. `convert_item_with(.., sounds)` takes the sound store (`Sounds`: a Halo 3 `snd!` to its stored key, or why not); without one every sound slot is empty, named.
- `h3_store_level::item_step` reads `Rows::halo3`, writes `LevelStep::items`, `items_converted`, `items_failed`, `items_absent`, and returns each loss under its original tag key for `losses.txt`. Failed row exports enter `errors.txt`.
- `workspace::sandbox::resolve` offers `halo3` when the store has `halo3\` tags and both player bipeds; `checkout_dirs` reads `content/halo3/sandboxes`. The `halo3` package (`content/halo3/package.toml`) carries the sandbox item.

## Rules and limits

- The tables are `(Halo 2 path, Halo 3 name)` pairs of the two typed definitions (`tags::defs` `item.txt`, `proj.txt`, `jpt_.txt`; `h3-map` `defs/weap.txt`, `eqip.txt`, `proj.txt`, `jpt!.txt`). `put` writes a value in the kind the Halo 2 field holds; an unknown span takes its little-endian bytes.
- A weapon (other than a unit weapon) or equipment with no model, a barrel projectile that does not convert, a grenade type other than 0 to 3, and a powerup of another flavour refuse the item, named. A damage slot that does not convert is left null, named.
- Named losses, each under the tag's key: an effect's decals and other parts Halo 2 does not play, and what a converted particle does not carry ([Particles](#particles)) ([Effects and sounds](#effects-and-sounds)); the projectile's material effects beyond the first `foot` element and for materials Halo 2 has no name for, and flyby damage response; a magazine's reloading and chambering damage effects (no Halo 2 slot); a barrel's optional secondary firing effect; the power-on, power-off and age effects, the deployed vehicle, the tossed and aged weapons and the weapon's material effects (a weapon has none in the multiplayer set); a first-person weapon model that does not read as rigid (the hands animate with no weapon drawn); a first-person element of a character other than the Spartan and the Elite; a world model graph that does not convert ([animation.md](animation.md), "Rules and limits"), the physics model of an item that has a collision model (Halo 2 items have none), a projectile's physics model; damage flag bits and enum values Halo 2 has none for (turn-physical responses); the secondary and crate projectiles; a player response's effect name (Halo 2 has no field for it); a damage response's (`drdf`) motion blur and `ignore_on_no_damage` flag, a screen flash blend mode with no Halo 2 twin (taken at its nearest) and the camera numbers of a second class ([Damage responses](#damage-responses)); the `drdf` a weapon's charging slot or a projectile's flyby slot names (Halo 2 has no reference for it); a magazine's ammunition equipment. Halo 3's weapon and barrel flag bits, weapon types, trigger behaviours, melee kinds, lock-on times and projectile blocks are not losses: they ride in the extension ([Halo 3 fields](#halo-3-fields)); Halo 2's update fires the weapon from its Halo 2 fields and reads the extension only for the rules in [What Halo 2's update does not do](#what-halo-2s-update-does-not-do). Halo 3's sword charge (trigger behaviour 7) is named: its strike at the discharge has no Halo 2 counterpart.
- Thrown grenades are Halo 3's table: the globals sheet names each slot's projectile, pickup and throwing effect; a build that reads the sheet throws them, and a converted frag grenade picks up as slot 0.
- Weapon class and name are Halo 3's: a unit holds a weapon only when its graph has the pair, so Halo 2's bipeds hold them only once the biped slice gives a graph with Halo 3's classes.
- The custom powerup and the deployable equipment (bubble shield, trip mine, power drain, regenerator, radar jammer, instant cover, grav lift, flare) convert by their role ([equipment.md](equipment.md)); each deployable's phantom volumes and effects are named on its tag (the instant cover's spawned object converts with it), and the custom powerup's variant traits. Their halo2 and halo1 rows are `none`: a `halo2` or `halo1` build drops the placement.
- Halo 3 has its own beam rifle, fuel rod (`flak_cannon`) and sentinel beam (`sentinel_gun`), each a row. Roles Halo 2 or Halo 1 have and Halo 3 lacks are aliases or `none` in `halo3.sandbox.yaml`: Halo 1's plasma cannon is the fuel rod, the brute plasma rifle the plasma rifle; the SMG is `weapon.smg`, its own weapon (Halo 2 and Halo 1 alias it to their automatic rifle), and the detached machine-gun turret and plasma cannon are `weapon.turret.machinegun` and `.plasma` (heavy weapons by Halo 3's own flags and movement penalty; `none` under Halo 2 and Halo 1; [vehicles.md](vehicles.md), "Detaching a turret"); ammunition, health, speed and vision are dropped. Vehicles have rows of their own ([vehicles.md](vehicles.md)). The Characters axis selects eight converted Halo 3 bodies. The six `keep` rows in `halo3.sandbox.yaml` retain the mission's cast.
- Halo 3's own roles are aliases in `halo2.sandbox.yaml` and `halo1.sandbox.yaml`, the nearest of their own: the mauler the shotgun, the gravity hammer the energy sword, the Spartan laser the rocket launcher, the spike and firebomb grenades the plasma grenade (the converter's own table, in the extension, has four slots), the custom powerup the overshield, the missile pod the rocket launcher; the deployable equipment is `none`, placed under `halo3` through its own collection ([equipment.md](equipment.md), [scenario.md](scenario.md)).
- A dedicated [Spiker collection](scenario.md#items-the-sandbox-rows) retains the Halo 3 weapon key for multiplayer pickups and starting equipment. Halo 2 maps the role to the plasma rifle. Halo 1 prefers the Halo 3 weapon and falls back to the Needler when resolving the role.

## Evidence

- Field names, offsets and enum values: Assembly's retail Halo 3 plugins `weap.xml`, `eqip.xml`, `proj.xml`, `jpt!.xml`, carried into `h3-map/src/defs/`; the four layouts round-trip byte for byte on every Guardian tag of their group (`h3-map` `tag_tests`, disc tier).
- Shared bits and values (plugin names, both games): barrel flags 0 to 13; projectile flags 0 to 9; magazine flags 0 to 1; weapon types 0 to 5; material responses 0 to 6; detonation timer starts; damage flags 0 to 15 but 11; damage categories 0 to 12; trigger behaviours 0 to 5; weapon flags 0 to 12, 14 to 17, 19, 22 to 27 (dual wield 22, 23), 29.
- Halo 2's powerup and grenade values: retail `frag_grenade` (6, 0), `over_shield` (2, 60 s), `active_camouflage` (3, 45 s), read from the extracted store.
- Halo 2's barrel `+0x38..+0x54` and `+0x70..+0x78` as error times, rates and the second error: the Halo 1 conversion's barrel words (`h1_objects::arsenal`, [objects-build-weapons.md](../h1/objects/objects-build-weapons.md)).

## Not verified

- The player responses' functions: that Halo 3's transition shape bytes and periodic wave bytes name Halo 2's shape and wave tables in the same order (both lists are the engine's own, 6 shapes and 12 waves; a byte past the table is refused), that the header's flag nibble `3` of the retail responses means the raw output as Halo 2's does (the converter keeps the flags, and clears the nibble of a constant so its header range maps), and the 8 bytes at `+0x14` of the header (0.49 and 0.5 in every `jpt!` function) are not read. The layout is read off `jpt!` tags of Guardian and Chill by script (`python3 -I`, the disc reader of `scripts/h3-water-ripple-dump.py`); a response with a multi-piece multi-spline, a spline or a linear key is a named loss.
- The light colour: Halo 3's colour function bytes are read as a colour word at `+4` (alpha, red, green, blue), not checked against a retail light; that Halo 2 plays a converted light and a material effect (the muzzle flash, the plasma impact on metal), that `foot` element 0 is the one a projectile uses, and the new impact response's defaults: a game run. The `ligh` and `foot` round trip (`h3-map` `tag_tests`, disc tier).
- The disc tier: `disc_the_spartan_laser_carries_its_halo_3_kinds`, `disc_the_plasma_pistol_charges_in_halo_2_s_fields`, `disc_the_missile_pod_carries_its_lock_on_times`, `disc_the_rocket_launcher_tracks_by_halo_2_s_fields`, `disc_the_grenade_table_converts_on_guardian_and_valhalla`, `disc_guardian_s_rifles_and_magnum_convert_with_halo_3_tuning`, `disc_guardian_s_frag_grenade_converts_as_a_halo_2_grenade`, `disc_guardian_s_assault_rifle_fires_halo_3_s_effects_and_sounds` and `disc_guardian_s_new_rows_and_a_unit_weapon_convert` (`H3_ISO=... H2_DISC=... cargo xtask test -p h3-convert --disc`); the `effe` round trip (`h3-map` `tag_tests`).
- That Halo 2 plays a converted effect's sounds at Halo 3's markers and timings: a game run.
- That Halo 2 fires a converted weapon with Halo 3's rate, spread and projectile, and the laser's charge, tracer, beam and overheat as [Triggers](#triggers) walks them: a game run under the `halo3` sandbox, once the biped is in the store.
- That Halo 2's charge countdown (computed by its callees `103ce0`, `102d60`) rounds as Halo 3's `seconds × rate + 0.5` truncated does: at most one tick apart if not.
- That the missile pod's and the Hornet missile's shots track the target Halo 2's aim holds at the shot, with no Halo 3 lock timer.
- Whether Halo 3's angle and gravity units match Halo 2's in every copied field (both plugins name them alike).
- The particle mapping: that the emitter's `ending_interpolant_function_4`, `_6` and `_7` are the starting count, emission rate and lifespan (read off Guardian's assault rifle `fx\firing`: 1, 14.7 to 15, 0.1 to 0.115 s on the flash; 2 to 1, 0.5 to 0.35 s on the smoke), the size and the scale of a Halo 3 particle against Halo 2's, and how the flash, impact and explosion look in a game run. The `prt3` layout (`h3-map` `defs/prt3.txt`) is read off the same tags; the disc tier round trip (`tag_tests`) covers it.

## Related

- [import.md](import.md) (slice 13), [sandbox-audit.md](sandbox-audit.md), [objects.md](objects.md), [scenario.md](scenario.md), [tags.md](tags.md)
- [asset-store.md](../h1/asset-store.md), "The sandbox table"
- [objects-build-weapons.md](../h1/objects/objects-build-weapons.md): the Halo 1 precedent
