# Day and night under Lighting Dynamic

Status: Built. A whole day has been captured under Dynamic lighting on Coagulation; the sweep in "Not verified" is not done.
Code: `crates/engine/native-render/src/day_cycle.rs` (the world model, the sun's and moon's paths, the disc fade, the hand-over, the `moon.*` and `night.*` dials, `night_light`), `sun_live.rs` (`sun.time`, the clock, `light`), `sky-light/src/night.rs` (the night's dial table and preset), `environment.rs` (`EnvDoc::night`), `atmosphere.rs` (`SkyTint`, `sky_tint`, `tint`, `glow_lobe`, `sun_ratio`, `sun_at_height`, `cloud_light`, `cloud_sun`, the floor in `sky_shape`), `sky_draw.wgsl` `fs_sky_tint`, `fs_sky_air`, `sky_compose.rs`, `gpu.rs` (`note_light`, `sun_frame`'s light), `sun_world.rs` (`live_arm_strength`, `SunBlock::live_strength`), `shaders::psh` `xps_lm_live_strength`, `frame_graph.rs` (`lit_clouds`, the clouds' twilight sun, the glare's gate), `game-render/src/native_fog_glue.rs` (`fog_of`), the `wrld` tag (`crates/platform/sky-light/src/world.rs`, `world/tag.rs`, `crates/formats/tag-defs-data/defs/wrld.txt`, `game-core/src/sky_tag_store.rs` and `level-light/src/sky_tag_store.rs` (`install`, `world_of`) with `hot_glue::tag_written`, `game-render/src/sky_tags.rs`, `content/sky/tags/*.wrld.yaml`). Tests: `day_cycle::tests` (`the_night_curve_is_continuous_through_dusk_and_dawn`), `sky_light::night::tests`, `sky_light::environment::tests`, `sun_world::tests::a_darker_environment_darkens_the_live_arms_sun`, `shaders/tests/lightmap_arm.rs` (`dynamic_scales_the_fitted_sun_by_the_lights_strength`), `sun_live::tests`, `atmosphere::tests` (`the_night_keeps_its_floor`, `the_sky_tint_follows_the_suns_elevation`, `the_suns_light_reddens_and_dims_to_the_horizon`, `ozone_makes_the_blue_hour`, `the_twilight_band_falls_off`, `a_cloud_base_is_underlit_only_after_the_grounds_sunset`), `frame_graph::tests::the_clouds_keep_the_sun_under_their_base_after_sunset`, `sky_light::world::tests`, `sky_light_package::tests`, `hot_glue/tests.rs`, `studio` `play::sun::tests`, `world_tests`, `env_tests` and `app::world_tag::tests`.
Switch: none. The `sun.time`, `sun.time.speed`, `sun.time.real`, `moon.*`, `night.*` and `ring.shine` render params ([dynamic-live-gi.md](dynamic-live-gi.md), "Dials").

A time of day (`sun.time`, clock hours, noon 12) puts the sun where the
map's world has it at that hour, the moon on its far side, and the sky,
the fog and the clouds after them. With no time set (NaN, the default)
the tag supplies the sun. The 3D sky follows the clock under every
Lighting setting. Dynamic uses the same direction for cluster lighting.

```text
sun.time ──> World::sun_at / moon_at ──> light_of: sun (disc fade) or moon (crossfade)
                 (the map's wrld tag)         │
                                              ├─> shadow maps, sun block, cluster light
true sun ──> atmosphere: shape (sky, floor), SkyTint ──> painted sky, fog, clouds
```

## Map and match defaults

Choose **Video → Graphics → Lighting → Dynamic** to see the light change
on the level as well as in the sky. In [Studio](../../../apps/studio/light-lens.md),
take the World's **Sky** tool, set the hour under **The day**, then press **Save**
to keep that time on each load. A clock that **Runs** saves the start hour and the
number of game minutes a day takes. The cycle type **Scripted** leaves the clock to Halo Script.
The saved file is local to the map in the player's data folder.

A host can choose **Game Setup → Quick Options → Day-night cycle → On**.
A [game type](../../../formats/variants/rules-variants.md#quick-options-in-the-lobby)
can set `day_night = true` in its `settings` block. **Map default**
clears the match override. A host or a game type can also name the hour
itself, still or moving, and a script can change it as the match runs
([match-time-of-day.md](../../../extensions/game/match-time-of-day.md));
that stands over every row below until the match ends. Neither choice writes the map or changes a
player's graphics settings.

| Map environment | Map default | On |
|---|---|---|
| None | Original sun | Start at 06:00, one day in 24 game minutes |
| Static | Saved hour, direction or original sun | Start at the saved hour or the cycle's start hour, using the saved period |
| Cycle | Saved start and period | Same |
| Scripted | Script controls the sun | Same |

Private Incursion uses a shorter day when **Day-night cycle** is **On**
and the map has no saved hour, sun direction or schedule. It starts at
14:00, reaches 18:00 after two game minutes, midnight after five and
06:00 after eight. A full day takes twelve game minutes.

Solo Split Screen reads the lobby's Day-night choice from
`game_core::incursion_menu::local_day_night` when the first Incursion
BSP loads, before the player roster is ready. The private loopback host
reads the active variant. The lobby choice has no effect on other maps.

In private Incursion the Warthog's front lamps and projected beam follow
driver power once the sky reaches 55% night. Below 35% night, or when
the clock stops controlling the sun, the original flashlight setting
applies again. The gap keeps the lights steady through twilight.
The host changes only the Warthog's headlight function in
`crates/extensions/game/src/agent_methods/incursion/headlights.rs`.

Pausing holds the clock. Each new destination shares the same clock.
**Map default** keeps the original sun or the saved environment. A saved fixed hour,
dragged sun, cycle or script takes precedence in Incursion even with
the option on.

The first BSP load passes the match clock choice from
`game_render::sky_light_package::ensure` to
`level_light::sky_light_package::ensure_for_level`. Its `match_start`
sets the clock once per map load and preserves sky bodies, sun strength
and clouds. Crossing a BSP boundary keeps the same clock. Worlds with
a fixed sun keep their direction.

## The convention

Every sun and sky light is a unit vector **towards the sun**, never the way
its light travels; a shadow falls along its negative. Halo's world is
right-handed with x forward, y left and z up; a yaw runs counter-clockwise
about z seen from above, 0 at +x, and a pitch up from the horizontal. One
function makes it (`sky_light::sun::to_sun`, `[cos p cos y, cos p sin y,
sin p]`; `yaw_pitch` is its inverse): retail builds the same vector from a
sky light's `+0x0c` and `+0x10` (`0x0003eec0`, the lens flare's place), and
this sign agrees with the sun in the shipped pages
([the Coagulation note](../notes/2026-12-07-coagulation-sunlit-dark.md)).
Delta Approach's light, yaw -50 and pitch 35 degrees, is
(0.527, -0.628, 0.574).

| Consumer | Takes | Through |
|---|---|---|
| The sky light's tag direction, the bake's sun, the solver's rays | the tag's yaw and pitch | `scenario_edit::scene::to_sun` (the solver's `receiver_to_sky`), `scene::sun_direction` (turned above the horizon for the viewport) |
| Studio's sun handle and time bar, the Sun section's angles, `env.sun` | a direction | `environment::dir_of` and `angles_of` over `sun_live::sun_direction` and `day_cycle::angles` |
| The time of day | the world's sun at an hour | `World::sun_at(tag, hours)` |
| Studio's daylight shading | `to_light` | `scenario_edit::render::day_ratio` (a facing term, no shadows) |
| The sky's lens flares (`one_frame/lights.rs`: the sky lights that are the tag's sun hold the live sun's angles for `0x0003eec0`; where the world stage has noted no sun, that step notes the sky tag's through `world_sun::note_from_tag`), the cloud shafts and light (every Lighting value) | `Light::to_sun` | `sun_live::noted_light`, `world_sun::sun` |
| The live sun, shadow maps, sun block, atmosphere, clouds | `Light::to_light` and `to_sun` | `sun_live::light`; the cascades' depth axis is the negative (`sun_world::light_axes`) |
| The block-out kit's sun (`azimuth`, `elevation` degrees) | degrees | `scenario_edit::scene::to_sun` |

Tests: `sky_light::sun`, `sun_live` (`the_live_sun_is_the_shared_conversion_and_its_clock_the_worlds_sun`),
`sun_world` (`a_vertical_post_casts_its_shadow_away_from_the_sun_at_every_hour`) and
Studio's `environment` (`the_icon_the_bar_the_preview_the_game_and_the_cascades_share_one_sun`).

## How it works

**The world.** Each map's `wrld` tag (`sky_light::world::SkyWorld`,
`day_cycle::World`) says what it stands on: its kind, and each value its
`own_` flag bit sets ([clouds.md](../post/clouds.md), "The cloud tag",
has the layout). The game takes the map's first `wrld` tag at the map's
first BSP (`game_core::sky_tag_store::find`). A map with none takes its
store level's `world.yaml` when it is a converted level ("Other games"),
else is a planet whose noon sun is the sky tag's. `content/sky` writes one
at `sky\world` from `tags/<name>.wrld.yaml` for every Halo 2 level
([clouds.md](../post/clouds.md), "Every level's world and sky light").

**Live edits.** An edit of the `wrld` tag on a running game (Studio's
Sky tool's What it stands on, or `env.set {world}`, or `edit.set` or
`edit.batch` on `wrld:sky\world`; [light-lens.md](../../../apps/studio/light-lens.md),
"Clouds and the world as tags") is in force at the next
frame, with no restart and no map reload: the write's `TagWrite` reaches
`hot_glue::tag_written`, `sky_tags::written` reads the root again and
`day_cycle::set_world` takes it. The kind, the latitude, the tilt, the day,
the day length, the axis and the ring's width all go this way. A root
that fails `SkyWorld::check` leaves the last good world in force and
`render.clouds` names the problem under `problems`.

| Kind | Path | Defaults | Maps |
|---|---|---|---|
| `planet` | the standard solar position: declination `-tilt cos(2 pi (day + 10) / 365.25)`, hour angle `2 pi (h / 24 - 1/2)`, elevation and azimuth by `latitude`; north at `axis` | tilt 23.44, day 79 (the equinox), 24 h a day; no latitude: the one whose noon sun stands at the tag's pitch; no axis: north turned so the noon sun keeps the tag's heading | Mombasa (-4), Zanzibar (-6.2), Headlong, Terminal, Turf; the planets the game does not name (Ascension, Burial Mounds, Ivory Tower, Relic, Foundation, Waterworks, Warlock, Tombstone); Halo 3's levels but the Ark's (Valhalla 40, The Pit -3.4, Last Resort -6.2) |
| `ring` | a Halo installation's spin about its axis `A` (level): `S = cos b (cos h U - sin h E) + sin b A`, `b` the star's angle off the spin plane, so the sun stays on one circle; it rises and sets at the floor. `ring_shadow` adds the far arch's eclipse, `atan(w / 4 sin e)` wide either side of the spin plane (`w` the width over the radius, 0.064) | `b` 90 less the tag's pitch and `A` the tag's yaw, so the noon sun is the tag's; 1.25 h a day (one turn for 1 g at 5,000 km); no eclipse | Delta Halo (Coagulation, Beaver Creek, Containment, Sanctuary, Backwash, Desolation, 05a, 05b, 06a, 06b, 08a, 08b); Alpha Halo (Halo 1's outdoor levels) |
| `fixed` | none: the tag's sun at every hour; a time set is said once in the log | | Cairo, space, Midship, the gas mine (04a, 04b, Colossus), High Charity (07a, 07b, Gemini), Lockout (its tag's sun stands under the horizon), Halo 1's ships, interiors and the Library, Halo 3's Ark (Narrows, Sandtrap) |

**Below the horizon.** The pitch runs from -90 to 90 (`sun_live::sun_direction`).
The direct sun fades out over its disc's width (`disc_fade`, a smoothstep
from +0.27 to -0.27 degrees) and its shadows, shafts and glare go with it.
Once the sun is a disc below, the moon comes up from nothing over 6
degrees (`MOON_RISE_DEGREES`): sun and moon never cast together and both
weigh 0 where they hand over, so there is no pop.

With neither casting no sun
map is drawn and the planner forgets its static map (`SunPlan::night`,
`SunPass::sun_off`); the local lights' faces are drawn. The sun's return
draws the static map whole. Between, the sun moves a little each frame:
the static map is drawn again only past `sun_world::REDRAW_ANGLE_DEG`,
over several frames behind the old map ([dynamic-lighting.md](dynamic-lighting.md),
"The frame").

**The moon.** A second directional light, the sun's opposite turned
`moon.offset` degrees about the world's spin axis (a planet's full moon at
0; a ring's lit planet on the spin's far side). It uses the same shadow maps as the sun.
A fixed world has no moon. Sun Glare stays off for the moon.

**Strength.** `sun_world::live_arm_strength` multiplies the light's weight
by `sun.scale`. The weight follows the sun's disc fade or the moon's
share of sunlight. `SunBlock::tinted` carries the light's colour.
`day_cycle::night_light` supplies the night hemisphere and moonlight
to [cluster lighting](dynamic-cluster-light.md).
Built ground (the live terrain patches and instances) takes the same
strength, tint and exposure from the sun block where it reads the live sun
(`model_gpu::receive_source`), and bakes its sun shares again when the
light that casts has moved 2 degrees (`game-render` `built_light`,
[terrain-patches.md](../../sim-collision/terrain-patches.md), "Draw").

| Time on Coagulation (ring) | Strength on the arm |
|---|---|
| noon, the tag's sun | 1 |
| after sunset, the moon rising | 0 to the moon's share |
| night | the moon's share (a ring's planet-shine, 1/150) |

**The sky follows the true sun.** The atmosphere always reads the sun, not
the moon.

| Term | Under the live sun | Where |
|---|---|---|
| Sky light | the model at the live sun (Hillaire, "Sky light"), with the night's floor added to its even term: the open sky never falls under `night.floor` times the authored sky's luminance, tinted the moon's colour | `atmosphere::sky_shape` |
| Painted sky | sky pixels times `SkyTint::at(d)`: the model's radiance at the live sun over the authored one at the zenith, at three rows (1.5, 6 and 16 degrees up) towards and away from the sun and round the sun ("Sunrise and sunset"), blended by direction; brightness whole, colour at `sky.repaint`'s share by day and whole through the blue hour (`SkyTint::colour_share`: the larger of the repaint and `twilight_blue_share`, so a map's own dusk paint gives way to the blue sky from -2 to -12 degrees), at most 2 (the glow 3; scaled whole, keeping the hue), never under the floor. A ratio under 0.3 is lifted by the eye's adaptation (`twilight_lift`, `0.3 (r / 0.3)^p`, `p` 0.3 from -10 degrees up, 1 under -18), so the sky stays blue and dims smoothly through civil and nautical twilight and keeps the model's own ratio, and the night's floor, at full night. The zenith's tint, and the top row's away from the sun, take a blue hour's hue at the same luminance (`blue_zenith`, `TWILIGHT_BLUE`, whole from -2 degrees down, none from 4 up): the tint multiplies the painted dome, and the model's per-channel ratio of the live zenith over the noon one stays red-heavy (0.13, 0.10, 0.09 at -4), which over a grey-mauve painted zenith (Coagulation's) shows as mauve. One full-screen sky pass (`fs_sky_tint`, blend `dst * src`); none at the authored sun. Under the 3D sky the tint is the dome's share `SkyTint::dome` (1 by day, 0.90 at -4 degrees, 0.10 at -10, 0 from -12: `sky_compose::twilight_dome`, or the model's zenith share if larger): as the sun goes under, the dome's own texels at a gain through the air, the air's in-scatter added (`fs_sky_air`) and the night's floor take over ([notes/2026-12-07-3d-sky.md](../notes/2026-12-07-3d-sky.md), "3e. The air") | `atmosphere::sky_tint`, `sky_draw.wgsl` |
| Stars (3D sky, night) | the sky's `stars` part alone, its texels under the star cut (`STAR_CUT` 0.35, live as `sky.star_cut`) taken to black so only the bright points stay, at `STAR_GAIN / (1 - cut)` (a full star keeps `STAR_GAIN`) through `T_view`, scintillating (a sky with no `stars` part, Zanzibar's, keeps its dome at `DOME_GAIN` with no twinkle; `sky_bodies::stars`, `sky_compose::night_gain`): each star (keyed on its sky-direction lattice cell, the eight cells round a direction blended smoothly so no cell edge shows) varies by up to `TWINKLE_AMP` times the air's optical depth along the view (none in space, mild overhead, more at the horizon), two sines of 0.4 s and 0.6 s on the game clock, a slight colour shimmer, mean the steady brightness | `sky_compose::twinkle`, `twinkle_smooth`, `night_gain`, `star_cut`, `sky_draw.wgsl` `star_twinkle`, `sky_k`, `fs_sky_star_cut` (a reverse-subtract pass of `(1 - w) * cut` right before the tint, on sky pixels only, alpha kept; `sky_draw.rs` `SkyPass::StarCut`, `star_cut_laid`; the cut and the stars flag ride in `block.sky_toward[1].w` and `[0].w`) |
| Painted stars (either sky) | by day a sky's stars part (its shader's leaf names `star`, outside `\space\` and a level's own `\sky\own\`) draws its picture with the stars taken out, so the ground they are painted on (Coagulation's blue) stays: none with the sun above -4 degrees, all from -12, between them both pictures by their share. Dynamic only: Retail draws the sky as it is painted. A world that is `Fixed` keeps its stars | `level_objects::sky::stars` (`share`, `without_stars`, `split`), `ObjectsPass::dynamic` |
| The night sky's floor (original sky) | The paint is in display space. From sunset to 6 degrees below the horizon, the minimum tint eases toward the square root of the linear moon-coloured floor. The horizon uses three times the light and the zenith half to approximate the longer path through glowing air near the horizon. A smoothstep in the view's elevation sine blends the two multipliers. Dark features of the painting stay dark. Fog and world lighting keep their linear floor. | `sky_draw::painted_floor`, `sky_draw.wgsl` `sky_tint` |
| The night sky's floor (3D sky) | after the air, a max with the night's floor colour (`Night::floor_colour`'s hue) at `NIGHT_FLOOR` (about 12 of 255) by the share the dome gave up: a night that shows only the air's floor (Sanctuary's) reads blue-black, a brighter sky (stars, ringshine, a lit dome) is left as it is | `sky_compose::night_floor`, `floored`, `sky_draw.wgsl` `fs_sky_floor`, `sky_draw` `SkyPass::Floor` |
| Fog colour | times the low sky's tint (`SkyTint::haze`: `at` over 16 headings at 1.5 and 6 degrees, so the glow's in-scattering towards the sun is in it); under the 3D sky it takes the model's low-sky hue at that brightness as the dome gives way, never the day's brown | `atmosphere::fog_colour`, `SkyTint::fog`, `native_fog_glue::fog_of` |
| Screen fog (original sky) | Between sunset and 6 degrees below the horizon, the added colour fades to the square root of the low sky's relative brightness. The depth ramp and opacity keep the map's values. | `atmosphere::screen_fog_gain`, `fog_quad::faded_constant` |
| Aerial haze | the LUTs at the true sun; the moon lights no haze | `AtmoBlock` |
| Clouds | the layer's sun times its light through the air at the layer's base (`cloud_sun`), from under the base after the ground's sunset, then the moon's; its ambient times the tint's mean, its sky light times the mean's luminance | `frame_graph::lit_clouds` |

At the authored sun every ratio is 1: a map's palette and brightness stay.
A low sun warms the horizon on its side (the glow is the model's forward
scattering, reddened by the long path); dusk falls with the model's
twilight; night holds the floor, dark but readable.

## The night look

One table holds every value that makes the night, with its preset, its range and the reference it comes from (`sky_light::night::DIALS`; numbers and how to read them again: [notes/2026-12-12-halo-night-reference.md](../notes/2026-12-12-halo-night-reference.md)). The preset is Halo's own: a cool blue-teal moon, a dark but readable sky and ground, a fog that keeps its blue, the lamps and self-illumination carrying the interiors. `day_cycle::Night` is built from the table (`Night::default`, `Night::from_set`), every dial is a `render.param` of the same name (`hot_params`), and a map's saved environment holds only the dials it sets over the preset (`EnvDoc::night`).

| Dial | Preset | Range | Reference |
|---|---|---|---|
| `moon.on` | 1 | 0 to 1 | the moon lights the night |
| `moon.strength` | NaN | 0 to 1 | NaN is the world's own: a planet's 1/25, a ring's planet-shine 1/150. 1/25 is the geometric mean of the night over day of Halo 1 a50 (0.135), c10 (0.093), Halo 3 Floodgate (0.12) and Sierra 117's opening moon (1/650) |
| `moon.colour` | 1 | 0 to 2 | 0 white to 1 blue-teal 0.40, 0.52, 1.0 (measured mean 0.38, 0.42, 1.0 over a50, c10 and Sierra 117's moon, green lifted towards teal) |
| `moon.offset` | 0 | -180 to 180 | degrees past the sun's opposite |
| `ring.shine` | 1 | 0 to 4 | the 3D sky's ring (Ringshine, below) |
| `night.floor` | 0.03 | 0 to 0.2 | the night sky's least light over the authored sky's |
| `night.sky.up.r` | 0.036 | 0 to 1 | sky light from above at night, luminance 0.046: a tenth of a day fallback's 0.45; the geometric mean of Halo 1 a50's zenith fill (15% of its day's), c10's (26%) and Sierra 117's moon (1.2%) is 7.9%, lifted 1.3x for silhouettes; in the moon's hue |
| `night.sky.up.g` | 0.045 | 0 to 1 | as above |
| `night.sky.up.b` | 0.085 | 0 to 1 | as above |
| `night.sky.down.r` | 0.016 | 0 to 1 | the ground's bounce, 0.47 of the sky's luminance: the mean of Halo 1 a50's ambient 2 over 1 (0.32) and c10's (0.63) |
| `night.sky.down.g` | 0.022 | 0 to 1 | as above |
| `night.sky.down.b` | 0.034 | 0 to 1 | as above |
| `night.fog.r` | 0.095 | 0 to 1 | fog colour at night, luminance 0.119: the mean of Halo 1 a50's fog A (0.091), c10's (0.179) and Halo 2 High Charity's (0.133); blue-normalised 0.54, 0.69, 1.0 |
| `night.fog.g` | 0.120 | 0 to 1 | as above |
| `night.fog.b` | 0.180 | 0 to 1 | as above |
| `night.dusk.day` | 8 | -20 to 30 | the sun's elevation, degrees, where the evening's night begins (the golden hour) |
| `night.dusk.night` | -8 | -30 to 20 | where it is full (two degrees past civil twilight's end at -6) |
| `night.dawn.night` | -10 | -30 to 20 | where the morning's night begins to go: dawn starts a little later and ends sooner |
| `night.dawn.day` | 6 | -20 to 30 | where it is gone |

`sky_light::night::tests::the_preset_is_this_table` holds the table to this page.

**The curve.** `Night::weight_at(elevation, rate)` is 1 minus a smoothstep between a blend's two elevations: the dusk's while the sun falls, the dawn's while it rises, mixed by how fast it climbs over its mean angular speed (`TURN_RATE`, a quarter of it) so that where the sun turns inside a blend (a polar summer's, at midnight) the two curves meet with no step. At noon it is 0 and at midnight 1 on a planet.

**What Dynamic reads.** `day_cycle::night_light(hour, world)` (live dials, a noon sun 45 degrees up) and `Night::light(hour, world, tag)` (the level's own sun) give a `NightLight`:

| Field | Meaning |
|---|---|
| `night` | the share of night, 0 to 1 |
| `moon` | the moonlight's radiance over the sun's (colour times strength) times `night`; zero with `moon.on` 0 |
| `sky_hemi` | `[up, down]` the night's hemisphere colours at full night, in the sky tag's fallback colour units: `mix(day, target, night)` (`NightLight::mix`) |
| `fog_tint` | the fog's colour at full night, a target the same way |

**A map's night.** A map's saved environment (`environment/<map>.json`, `sky_light::environment::EnvDoc::night`) holds `{dial: value}` for the dials it changes; the map load puts them over the preset and every other dial is the preset's again (`sky_light_package::put_start`). `render.sun`'s answer lists every dial under `night.dials`.

## Ringshine

Under the 3D sky the ring's sunlit arc lights the level (`sky_bodies::ringshine`, `Light::ringshine`): a ring-coloured fill added to the night's floor in `atmosphere::shape` and `tint` (`floor_with`), strongest where the sky is dark: the ring's shadow, dusk and night. A lit day's sky is above the floor and hides it. `ring.shine` scales it (1; 0 off); none under the original sky. The sun's disc cut by the band, the light, the glare take the uncovered share of the disc ([notes/2026-12-07-3d-sky.md](../notes/2026-12-07-3d-sky.md), "Ringshine").

## Sunrise and sunset

Every term is the model's (Hillaire's, Earth's Rayleigh, Mie and ozone
from the `sky-light` item's air) at the live sun over the same at the
authored sun, so at the authored sun each is 1.

| Effect | Physics | Where |
|---|---|---|
| The sun's colour | transmittance from the eye along the sun (40 steps, the planet's curve): Rayleigh takes blue first, so direct sunlight goes orange then red and dims to nothing at the horizon | `sun_ratio` (`SkyShape::sun`, `SkyTint::light`) |
| The blue hour | ozone's Chappuis band takes red and green from the twilight zenith; the zenith's tint keeps the painted sky blue to -12 degrees (`blue_zenith`: the ratio's luminance, the blue hour's hue, 0 from 4 degrees up, whole from -2 to -12). The composed zenith pixel (`sky_compose::dome_pixel`) is blue and dims from 6 to -12 | `model::Air::at`, `atmosphere::blue_zenith` |
| Glow round the sun | the model read 3 degrees over the sun (over the horizon at its heading once set), spread by the Mie phase's shape `((1-g)^2 / (1+g^2-2g cos))^1.5`, `g` 0.8: a half 10 degrees off, a sixth at 20 | `SkyTint::glow`, `glow_lobe` |
| Twilight band | the row on the horizon towards the sun (1.5 degrees), warm and bright, falling to the 6 and 16 degree rows and the zenith | `SkyTint::toward` |
| Earth's shadow, Belt of Venus | the same rows away from the sun: the model's sunlit points stop under the planet's shadow, so the lowest row greys and the one over it keeps the reddened back-scatter | `SkyTint::away` |
| Haze | the fog takes the low sky's tint with the glow at its share | `SkyTint::haze` |
| Clouds | the sun at the layer's base height `h` (`cloud_height_km`, true world-unit size) sets later than the ground's, `acos(R / (R + h))` under level (1.7 degrees at 3 km), and reaches it through ever lower air: red undersides lit from below, then the moon | `sun_at_height`, `cloud_light`, `lit_clouds` |

```text
sun elevation   +10      +2        0     -1      -2      -6
direct light    warm     orange    off   -       -       moon
painted sky     glow     glow+band band  shadow  blue    floor
cloud base      warm     orange    red   red (from below) moon
```

Costs: the tint is ten model reads (live and authored, 24 steps each)
and 32 `at` evaluations on the CPU only when the sun moves, well under a
millisecond; `fs_sky_tint` adds a few dozen ALU and one `pow` a sky
pixel to its full-screen pass; the clouds get two 40-step
transmittances a view on the CPU and no GPU work (no extra march).

**Other games.** A converted level goes through the same seams; nothing
in the engine names its game. Its image is built without the content
packages, so its world is a file the import writes beside the level's
entry, `<data>/tags/<game>/levels/<stem>/world.yaml` (`h1_store::WORLD_FILE`,
`SkyWorld` as YAML): Halo 1's from the level's lore
(`h1_convert::sky_world::WORLDS`: the outdoor levels `ring`, the ships,
interiors and the Library `fixed`), Halo 3's from the level's `[world]` in
`content/halo3/levels/<stem>.toml`. The map load takes it when the map has
no `wrld` tag that reads (`game_core::sandbox::level_world`,
`game_render::sky_tags::level_world`); `render.clouds` reports it as
`world.source` `level`. A level with none is the default planet.

| Level | Its tag sun | What follows the day |
|---|---|---|
| Halo 1 (Blood Gulch) | the sky tag | shadow maps, cluster light, sky tint, fog and clouds |
| Halo 3 (Valhalla, Guardian) | the sky's sun (`ShaderFamily::to_sun`, `h3_render::lights::sky_sun`) | the cascades and the clouds (`GpuWorld::note_light`); the painted sky, the fog and the clouds' tint from the tag's sun (`gpu.rs` `sun_frame`); the texels and the atmosphere through the family's day words (`h3_render::day`, [dynamic-lighting.md](../../../games/h3/dynamic-lighting.md), "Day and night") |

The sky tint's pass (`fs_sky_tint`) runs after every sky of the view,
Halo 1's unfogged one and Halo 3's `SkyStage` among them (all in the
view's slots before its transparents, at the far plane).

When a shader family supplies the active sun, `gpu::direct_tint` takes `SkyTint::light`
for its direct light even without sky batches. The mean sky tint drives
the ambient light separately.

The moon's colour rides the sun block's tint words with or without the bundle's
atmosphere. The live light and the tint are noted again each walk
(`frame_graph` clears them), so a walk under Retail reads neither.

**The clock.** `sun.time.speed` runs the clock in clock hours a game
second (0 holds it; a pause holds it, a replay runs it the same);
`sun.time.real` 1 runs it at the world's own day length. Setting `sun.yaw`
or `sun.pitch` stops the time; setting a time drops the angles. A map's
script drives the same clock with the host builtins `time_of_day_set`,
`time_of_day_speed`, `time_of_day_fade` (a glide forward through the day to an
hour, then held) and `time_of_day_get`
([haloscript.md](../../../formats/hs/haloscript.md#host-builtins)).

## Interfaces

| Interface | Does |
|---|---|
| `render.sun` `time`, `speed`, `real`, `moon`, `night` | [agent-api-render-passes.md](../../../extensions/agent/agent-api-render-passes.md#the-live-sun) |
| `render.param` `sun.time`, `sun.time.speed`, `sun.time.real`, `moon.on`, `moon.strength`, `moon.colour`, `moon.offset`, `night.floor` | [dynamic-live-gi.md](dynamic-live-gi.md), "Dials" |
| A map's saved time of day | `<data root>/environment/<map>.json` (`sky_light::environment::EnvDoc`), put in force at every map load by `level_light::sky_light_package::start_environment`: `sun.time`, `sun.time.speed`, a dragged sun's angles and the strength; Studio's time-of-day bar writes it ([light-lens.md](../../../apps/studio/light-lens.md), "Time of day") |
| Studio's Sun strip, Time | [game-view.md](../../../apps/studio/game-view.md), "Sun"; [light-lens.md](../../../apps/studio/light-lens.md) |
| The `wrld` tag | `kind` (`planet`, `ring`, `fixed`), `flags` (`ring_shadow`, `own_<field>`), `latitude`, `tilt`, `day`, `day_length_hours`, `axis`, `ring_width` (`sky_light::world::SkyWorld`; layout in [clouds.md](../post/clouds.md), "The cloud tag"); sources `content/sky/tags/*.wrld.yaml` |
| The sky choice | `EnvDoc::sky` (`original`, `3d`) and `EnvDoc::preset` (`"sky": {"preset": "delta_halo"}`) in the map's environment file; `day_cycle::sky_3d`; the 3D sky is an option, drawn from a `sky-preset` item of `content/sky` (`sky_light::preset`; a map with none picked takes its own sky's) ([notes/2026-12-07-3d-sky.md](../notes/2026-12-07-3d-sky.md), "Presets") |
| The 3D sky's bodies | the preset's ring, planet and moon, by default the level's own read from its sky model (`EnvDoc::bodies`, `sky_light::sky3d`); `sky_bodies` places them to scale and turns them with the ring's day, whose spin then carries the sun (`sky_bodies::sun_at`, `moon_at`), `fs_sky_bodies` draws them, `sky_bodies::eclipse` dims the sun behind them, only under the 3D sky |
| A body's light | the sun reaches a body through space: white, `soft_lit(n·sun)`, then `T_view` of the body's own direction; a sphere whose art is a painted phase takes its mirrored lit half (`sky_phase`, one albedo per body at bindings 28, 31, 32), its dark side never below `sky_bodies::earthshine(n·v)`, `EARTHSHINE` (0.06 of lit) at the disc's centre falling off as `(n·v)^0.75` to nothing at the limb, so the dark half shades as a sphere and the moon still shows at new moon; the reddened terminator glow lies in a thin band on the lit side (`terminator_band`, whole from `n·sun` 0.08) and never along the night-side limb |
| A body at night | by day each body draws at its run in the sky's own order, divided by the dome's tint; once the tint takes anything off a body (its darkest channel under 0.995, or `SkyTint::dome` under 1: `sky_compose::bodies_after_tint`) that overflows the target, so the body's stage cuts a hole (`fs_sky_hole`: colour times 1 - cover, alpha = cover), the sky parts after it keep that alpha (`survive_blend`), and the last stage adds the bodies weighted by it (`fs_sky_bodies_night`): a painted cloud after a body lies over it ([notes/2026-12-07-3d-sky.md](../notes/2026-12-07-3d-sky.md), "The night's bodies") | `SkyDraw::encode_sky`, `sky_compose::night_body` |
| `render.clouds` `world` | the `wrld` tag in force (`tag`, `in_force`) ([agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)) |
| `edit.set`, `edit.batch` on `wrld:sky\world` | a live edit of the world, in force at the next frame |

## Rules and limits

| Rule | |
|---|---|
| No time, no change | with `sun.time` NaN every frame is the tag's sun, bit for bit (`light_of`'s weight is exactly 1 above the disc) |
| Never both | the sun casts while any of its disc is up, the moon only once the sun is a disc below; both weigh 0 at the hand-over |
| The sky is the sun's | the atmosphere, the painted sky's tint and the fog read the true sun; the moon lights no haze and gets no glare |
| Retail | the 3D sky takes the live sun, dome and night from the clock. The sky stage draws the disc once (`SkyDraw::encode_sky`) |

## Not verified

Everything on screen. The lab capture: Coagulation under Dynamic, one
camera behind base A looking down the field, `sun.time` from 0 to 24 in
steps of 2 (`render.sun {"time": h}` then a capture each), checked for: no
pop at sunset or sunrise, the moon's soft shadows at 0 and 2, a warm
horizon at 6 and 18, the sunrise and sunset sweeps of [Sunrise and sunset](#sunrise-and-sunset) (`sun.time` 5.5 to 7 and 18 to 20 in steps of 0.25: the glow and the twilight band towards the sun, the grey Earth's shadow and pink band opposite, red cloud undersides lit from below for a few minutes after the ground's sunset, the fog warming towards the sun), the sky dark but readable at night. The same sweep on
Blood Gulch and on Valhalla: Valhalla's sun rising in the
north-east-ish morning and setting at 40 degrees north's equinox hours,
its texels losing the baked sun as the shadows turn, its haze dimming.

## Related

[dynamic-live-gi.md](dynamic-live-gi.md) (sky and atmosphere), [dynamic-lighting.md](dynamic-lighting.md) (the live sun),
[clouds.md](../post/clouds.md).
