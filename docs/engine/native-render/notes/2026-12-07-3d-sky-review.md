# 3D sky survey and renderer review

The section numbers continue the [3D sky design](2026-12-07-3d-sky.md).
The survey identifies the painted parts each level supplies. The review
pairs rendering issues with the tests that cover them.

## 5. Levels

The starting bodies are what each level's sky model paints; nothing is listed per level in code. Read from the tag names (`h2 tags coagulation`, 2026-12-07):

| Level | Sky parts the survey reads | Starting bodies |
|---|---|---|
| Coagulation (`scenarios\skies\multi\halo\coagulation`) | `coag_ring`, `coag_moon`, `coag_moon2` (and cloud cover, fog band, stars, glow, sun volume, which are left) | the ring, the larger of the two moon parts as the planet, the other as the moon |
| Delta Halo campaign, Alpha Halo (Halo 1) | their sky models' parts named ring, planet, moon, gas giant | the same rule |
| Zanzibar, Waterworks, Foundation, Cyclotron (`moon`) | one sphere, named moon (Zanzibar's is Earth's moon) | the moon alone |
| Gas Giant, Floodlab, Colossus (`alphagasgiant`) | `moon`, with `storm_*`, `sky_floor`, `sky_haze_top`, `lightning_*`, `structure_*`: Threshold is the air the level stands in, painted as no sphere | the moon alone; no planet is made for Threshold |
| H3 Narrows (`chill`), Isolation, Valhalla (`riverworld`), Construct (`sun_ring`) | the sun's halo, a ring round the sun | none from it (Construct keeps its `planetoid`) |
| High Charity (00a, 07a, 07b), Old and New Mombasa, Headlong | no ring, planet or moon part in the level's sky (High Charity's `sky_high_*`, `sky_panels*`; Mombasa's `ec_*`, `nm_*`, `tether*`, `lightning_*`). 00a and 07a also hold the space station's `space` sky (`earth_matte`, `moon_matte`), a second sky the survey does not read | none: the 3D sky is refused with the level's parts named, the original stays |

The refusal names the parts the level's sky holds (`app::sky3d::survey`), so a level read as having no body can be checked against its model.

The survey's numbers for each level (direction, size, colour) are not recorded here: they come from the level on opening it in Studio (`env.sky {}` answers them under `survey`).

## 6. Cost and memory

| Item | Cost |
|---|---|
| Sun disc | one full-screen additive pass on sky pixels, about 20 ALU and one depth load a pixel; under 0.05 ms at 1080p |
| Bodies pass (phase 3) | one pass, closed-form ray tests for a ring and two spheres, then one shadow ray against the three, about 90 ALU a sky pixel; under 0.2 ms at 1080p; sky pixels only |
| Paint | each worn part's picture (built when a body wears it, dropped from the GPU when the Original sky is chosen or the map changes) upscaled (at most 2048 on the long side, RGBA8 with mips: at most 22 MB a part; a 256 square picture 5.6 MB), and triangles (64 bytes each), on the GPU and once on the CPU, made at the sky's load and uploaded under the 3D sky; the upscale is a few tens of ms a part at the load |
| CPU | the sun's share per frame: a few dozen flops; the skyline 36 floats |
| Painted bodies | a body pixel: three ray reaches, then (inside a part's reach) a ray-triangle test and a picture sample for each of the part's triangles it meets, in a loop over the part's triangles (a planet's card: a few; a ring's strip: its quads), and a second shadow ray (the paint light's "then"); leaving out the painted parts is up to three draws fewer |

## 7. Phases

| # | What | State |
|---|---|---|
| 1 | Sunset: sun disc that sinks, skyline occlusion, `sun.horizon` | built |
| 1b | `sky.drama` dial, refraction flattening, horizon shafts | not built |
| 0 | The per-map choice in the environment doc and `day_cycle::sky_3d`; the Studio segmented control; `env.sky` | built |
| 2 | Survey the sky model (`SceneSky::parts`, `sky3d::bodies_from_survey`); bodies in the environment doc; Studio body rows; CPU sun share | built |
| 3 | Bodies pass: ring, planet, moon, terminator, limb, the others' shadow; the painted parts left out, each body wearing its part's picture (section 3b) | built |
| 4 | Eclipse light (the sun's weight follows the uncovered share) | built; red limb light round an occluder with air not built |
| 4b | To scale (section 3a): Delta Halo's figures, derived distances, the ring's day carries the sun 3 degrees off the plane, the planet still, the moon's orbit, light above the air, the ring's self-shadow, the planet's shine at night | built |
| 5 | Skyline bake from the level, moon disc at night, stars | not built |
| P | Presets (section 4a): `sky-preset` items, the resolver, the environment pick, `env.sky {preset, seed}`, every preset of "All presets"; the picker | the data, the resolver and the hand-over of the air, eye, cloud and cards built; the renderer draws the cards and reads the eye altitude not yet; the picker not built |

## 8. Decisions, with the defaults taken

Each is the owner's to change; the default is what the code does now.

| Question | Default taken |
|---|---|
| How far from retail | the 3D sky is the retail sky's own bodies in 3D; the original sky stays the default; Retail and Evolved never change |
| Which bodies | the level's own ring, one planet, one moon, read from its sky model; none invented, extras left |
| Disc size (`DISC_SCALE`) and peak (`DISC_PEAK`) | 2 and 1.6 (**Guess**): judge in a lab capture |
| True scale or compressed distance for parallax | true, to scale (section 3a): no parallax from walking |
| Do the bodies turn with a ring's day | no (owner, 2026-12-07: "have the big planet basically still ... it's basically us rotating that would cause night"): the spin carries the sun only; the ring and the planet stand where the retail sky paints them; the moon goes round the planet, tidally locked |
| The sun's orbit | 3 degrees off the ring's plane (owner, 2026-12-07: "have the sun go behind the ring"), so it passes behind the arch's legs every morning and evening |
| Body distances | from the true radius and the painted size: Substance 41,374.5 km (Visual Guide), the moon 2,634 km (**Stand-in**: Ganymede's), the ring 5,000 km and 318 km wide (Installation 05) |
| The bodies' look | the retail sky's own art on the 3D bodies, the painted parts left out (owner, 2026-12-10: "the 3D skybox ... needs to replace the skybox, not overlay it"); as painted at the authored hour (owner: "looking like it did before, nice") |
| The bodies' light | the sun above the air, the authored sun's strength, by day and night: the arch overhead is lit at night |
| The night's light under the 3D sky | the planet's shine from where the planet stands; none while it is below the horizon |
| The painted parts | every body in force's left out of the sky draw by its shader's whole name; the body wears its picture. Studio previews with the game's renderer and its sky load (`HostSky`), so it shows the same |
| Where the bodies are saved | the map's environment file with the choice, not the `wrld` tag (section 4) |
| The ring's own `ring_shadow` and the arch body both on | the less of the two shares counts, never both (`sky_bodies::eclipse`); under the 3D sky with a ring the sun's path is the ring body's, so the arch body alone counts |
| Where the skyline comes from | `sun.horizon` by hand until a bake |
| The sun's disc through the ring | cut per pixel: a disc half behind the arch shows half |

## Not verified

Renders of Coagulation (2026-12-10, Original against 3D) show the bodies wearing their parts' own pictures, sharp, moved bodies included. In a later render (2026-12-10, `coag4`) the 3D bodies are still deeper and more solid than the original's, which every body pixel matches as 0.54 of the 3D one plus (65, 58, 48): the overlay of a fog over the sky at alpha about 0.46. The bodies drawing before the fog (section 3b) is not yet seen in a render; the log lines say which stages lie over them. A sphere's reach to its card's corner left the moon's top-right edge as the painted limb meets its terminator, as in the original.

In the first 3D render the sun, its glow and glare were gone at yaw -155, with no time set (`render.sun`'s `time` null); in `coag4` they drew. The code explains it as the sun hidden behind a solid body with no clock: `sky_bodies::eclipse` gave the light, glare and flare the share of the disc a solid planet leaves, and `fs_sun_disc` cut the drawn disc by the same body, though Coagulation's painted planet is see-through over its sun. That is now one rule, `sky_bodies::bodies_cut_sun`: the bodies hide the sun only while a clock turns them (`sun_live::day_hours` is some).

With none the light, the glare and the drawn disc (header row 1's w of `sky_bodies::rows`, read by `fs_sun_disc`) take the sun as the original sky shows it (`with_no_clock_the_bodies_hide_no_sun`). The sun of a frame is also never left without its bodies by an early stage with nothing noted yet: the air's stage draws them when the sky-only stage drew none (`frame_graph::sky_stage`, `early_drew`). This is read from the code, not seen in a render; the first render's cause is not confirmed.

The parts' tints (`c1` of stage 0) are read from the resolved material and logged at the load (`3D sky: <part> wears its picture stage's bitmap through tint ...`); they are not yet checked against Coagulation's draw. The art all over a turned body (the ring's repeated run, a sphere's mirrored back and solid fill) is tested on invented parts only.

Whether Coagulation's sun ever goes behind its planet depends on the retail layout: the planet is still, so it does at the same hours every day if it lies within its angular radius of the sun's path, else never (section 3a). The hours the sun is behind the arch on Coagulation follow from its tag sun's bearing; for a sun overhead at noon they are 6:00 to 7:16 and 16:44 to 18:00 (`render.sun` `time` sweep, `live.light.seen`, confirms them in a running game). No capture of Coagulation under the 3D sky (`view.snapshot` at `sun.time` 12, 18.5, 0 and an eclipse hour) has been taken. Coordinates with `lane/sun-side` (the sun's direction convention), `lane/viewport-level-frame` and `lane/clouds-live`.

## Renderer review fixes

What the renderer review's findings (render.md, 12 December) changed in the code, with what stays open.

| Finding | The code | Test |
|---|---|---|
| Debug cut-outs changed ordinary shadow masks and filtered the binary outcome | The combiner outcome is read for the debug layer-3 pass only; the shadow pass takes its raw test. A one-step outcome becomes a comparison on the raw alpha (`cutouts::step_test`), so the filtered alpha decides | `cutouts::step_tests`, `cutouts_disc` (needs the disc) |
| A body that cannot draw eclipses the level | The rows of a body read from a painted part that wears no paint stand nowhere (`sky_bodies::inert_unworn`): no disc cover, shadow or cast. A body with no source, placed by hand, keeps its rows | `a_body_with_no_paint_to_wear_stands_nowhere` |
| Reflections replay painted parts that are cold | The painted parts a reflection wears are asked for with the sky's own pipelines and never hold the view (`sky::plan`) | none (GPU) |
| Ring edge counted its fill twice | Art over the opaque fill, then the edge coverage once (`sky_draw.wgsl` `paint_layer`; `sky_ring::edge_composite`) | `the_edges_coverage_is_applied_once_to_the_art_over_its_fill` |
| Shared edges differed on the CPU strip | One rule per primitive: a hit near an edge is skipped only after a triangle that shares an edge with the last edge hit (`sky_compose::edge_blends_with`, `shares_edge`; the shader's `paint_shares_edge`; `sky_ring::paint_at`) | `two_unrelated_layers_on_an_edge_both_blend`, `the_strip_blends_a_shared_diagonal_once` |
| The tint bound missed the glow | `sky_compose::tint_floor` includes the glow row | `a_bright_body_is_composed_after_any_tint_that_would_clip_it` |
| A later material level lost its debug alpha test | A level slot takes its base material's cut-out (`GpuWorld::upload_with`) | none (GPU) |
| A debug flag cut layers before the world was published | Layers follow the world that draws (`debug_mode::note_world_drawn`, from `GpuWorld::draws_debug_view`), and a layer stage restores the runs it dropped for the frame (`LayerViewPass::record`) | `a_debug_view_wants_the_maps_and_asks_one_reload_until_the_world_has_them` |
| The part-order log repeated for alternating skies | Said once per model and map load (`sky::layout_changed`) | `alternating_skies_and_loads_log_each_layout_once` |
| The fog ramp's key was coarser than its bytes | The transform sees the values the key rounds (`native_fog_quad_glue::quantized`) | `the_ramps_view_is_keyed_by_its_hue_and_haze_too` |
| Tests passed with no adapter | A GPU test without an adapter says it was skipped, and fails under `H2_REQUIRE_GPU` (`studio_game_parity::adapter`) | |
| Reflections drew the authored hour's painted sky | Mirror, lake and live probe replay the sky-only stages under rays from the reflected view's clip rows | `a_views_rays_come_from_its_clip_rows_and_a_mirror_turns_them_over`, `the_reflection_scope_nests_and_ends`, `a_replay_has_the_views_stages_with_the_tint_once_and_the_disc_last`, `the_oceans_reflection_lays_the_bodies_after_its_runs`, `the_viewport_is_read_back_from_its_registers` |
| An RGB-only cloud left the bodies' visibility alone; the night decision was read twice | A part that writes colour alone gains the alpha write at night (`sky_compose::survive_state`); the glue freezes the decision at the plan and the encoding reads it (`note_night_planned`, `night_planned`) | `a_colour_only_cloud_takes_the_bodies_visibility_too`, `a_cloud_between_two_bodies_stages_hides_the_earlier_and_not_the_later`, `the_night_decision_is_frozen_with_the_plan` |
| An edited ring width moved the band edges, not the painted triangles; the profile reached the sun late | Row 4 y carries the ratio of the edited to the measured half-width, and `paint_art` maps the ray across the band by it (`sky_ring::painted_across`, `ring_across`); the profile is published on the CPU before the sun's light (`sky_bodies::publish_ring_profile`) | `the_painted_art_is_carried_across_with_an_edited_width`, `an_edited_ring_width_is_carried_to_the_painted_triangles`, `a_rings_profile_is_its_tables_ratios_or_zeros` |
| Twilight was two partial air operations | The compose is the linear mix of two complete endpoints; the dead aerial-share mirror is removed | `twilight_is_the_mix_of_the_two_complete_endpoints`, `no_direction_takes_a_tint_under_the_bound_that_decides_the_path` |

Still open: one destination alpha cannot carry the survival of two bodies behind a cloud (the overlap of two bodies' discs with a cloud between their stages shares one scalar; an aux float target or a per-body snapshot would fix it); the stars' gain and twinkle modulate the whole dome (a stars boundary with its own pass is designed, not built); a ring with no solid run (flag 64) has no visible-only coverage fallback; the rim and foot are not derived from the air model; the sky's resident allocations are not in the byte counter; no pass here has run on a GPU, so the replays are unchecked by a render; a grid view with no sky stage has no sky-only partner in a two-eye walk without `vol.vr`.
