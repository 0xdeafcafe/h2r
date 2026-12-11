# Terrain environment, contrail system and colour function evidence

Evidence for [materials.md](../materials.md) ("The terrain family", "Colour functions") and [weapons.md](../weapons.md) ("Contrails"). Nothing here states what the code does; the design pages do.

## 2026-12-11

Method: reads of `guardian.map`, `chill.map` and `zanzibar.map` on the owner's `halo3.iso` by script (read-only, `python3 -I`, scripts outside the repo, built on `scripts/h3-water-ripple-dump.py`'s `Disc` and `Map`); field names from Assembly's Halo 3 `cntl.xml` plugin, each offset checked against the retail bytes. Nothing was compiled or run in the game. Reproduce the colour function blobs by listing every `rmsh`, `rmhg`, `rmcs`, `rmtr`, `rmfl`, `rmd ` and `rmw ` `parameters[].animated_parameters` of type 1 and printing the function bytes with `input_name`; the contrail projectile by the `#[ignore]` disc test `disc_guardian_s_battle_rifle_projectile_attaches_its_contrail` (`$H3_ISO`).

### Contrail system (`defs/cntl.txt`)

| Fact | Label | Source |
|---|---|---|
| A `cntl` root is `0xc` bytes (a header and the `contrail_system` block); each element is `0x26c` bytes | V | 15 Guardian `cntl` tags |
| The emission rate, profile lifespan, self acceleration, size, offset, rotation and rotation rate are function groups of `0x20` bytes at `+0x24`, `+0x44`, `+0x64`, `+0x9c`, `+0xbc`, `+0xec`, `+0x10c`; profile colour, alpha, secondary alpha, black point, palette and intensity at `+0x180` to `+0x220` | V | function bytes decode (type, flags, size, range floats) on every Guardian tag |
| The render method starts at `+0x12c` and is a beam's render method shifted (`definition` at `+0x130`, `prediction_atom_index` at `+0x16c`) | V | `shaders\contrail` read as a `decs`-style method on all 15 |
| The battle rifle's bullet attaches an effect with one `cntl` part: 150 profiles a second | V | `disc_guardian_s_battle_rifle_projectile_attaches_its_contrail` |

### Terrain environment (`rmtr`, `environment_map` per_pixel and dynamic)

| Fact | Label | Source |
|---|---|---|
| 49 level `rmtr` materials pick an environment map other than none | V | the level `rmtr` option sets |
| The parameters are `environment_map` (a cube), `env_tint_color`, and per material `environment_specular_contribution_m_<i>`, `fresnel_curve_steepness_m_<i>` (5.0 where unset), `specular_tint_m_<i>` | V | the `rmtr` templates' parameter lists |
| The static_per_pixel shader samples the cube along the reflection of the eye vector, multiplies the SH irradiance along it over pi by `cube.rgb`, `env_tint_color` and the cube's alpha, weights by the layers' contribution and a Schlick Fresnel of the weighted steepness from the weighted specular tint | V | `$H3_RMTR_UCODE_OUT` disassembly |
| The cube's level is picked by roughness; the dynamic option's cube is made at run time | S | not reproduced: the top level and the authored bitmap are drawn |

### Colour functions

| Fact | Label | Source |
|---|---|---|
| Colour functions in Chill, Guardian and Zanzibar are of types 1 (constant), 2 (transition), 3 (periodic) and 8 (multi-spline); none is a linear key or a spline | V | every animated colour parameter of those maps |
| A transition's `+0x20` byte is its shape, `+0x24` and `+0x28` its ends (0.0 and 1.0 on every one seen) | V | `mongoose_glass`, `plasma_pistol_display`, `carbine_switch` |
| A multi-spline's `+0x20` is a piece count (1 to 3 seen), then 16 bytes a piece: a byte 4 and padding, the end of x, slope, intercept | V | continuity: `ghost_metal` `occupied_boost` (0.475, slope 0 then 1.9047, -0.9063: 0 then 0.998), `mongoose_speedo` `engine_power` (0.8, 0.801; slope 1000, -800: 0 then 0.97) |
| A one-piece multi-spline is slope 1, intercept 0 (the identity) with FLT_MAX as its end | V | `tripmine_metal`, `energy_blade` and the other one-piece blobs |
| Object functions the colours follow: `random_glow`, `driver_seat_power`, `occupied_boost`, `ammo`, `heat`, `shield_vitality`, `body_vitality`, `talking`, `audio_move`, `health`, `dash_meter`, `primary_charged`, `engine_power`, `blade_activate`, `stowed`, `variant`, `teleporter_active` | V | `input_name` of those parameters |
| The renderer had object function values for `heat`, `ammo`, `primary_ammunition_ones` and `primary_ammunition_tens` on a weapon only (at this date; `body_vitality` and `shield_vitality` followed, see materials.md) | V | `setup/view.rs` `weapon_functions` |
| A multi-spline over the clock runs x over `fract(t / period)`; no sampled map has one with a period above 0 | S | `carbine_display`'s has `time_period` 0 |
