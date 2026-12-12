# Dynamic, fully live: sky light, bounces, haze and shafts

Status: Slices 1-3 built, untested. Slice 1, Bright Dynamic ("Slice 1: Bright Dynamic"); slice 2, Atmosphere ("Slice 2: Atmosphere"); slice 3, Volumetrics ("Haze and shafts": the froxel grid, sun shafts, lamp volumes, attached lights in the solve, the VR grid, the aerial haze and cloud shadows from slice 2). Tests are written but not yet run, nothing is seen on screen and no cost is measured.
Code: `crates/formats/level-packs/src/live_bounce.rs` (the `.h2lb` version 5, `Knobs`, `Schedule`, the CPU reference: `lighting`, `terms`, `live_texel`, `converge`, `meter`), `crates/tools/light-bake/src/live.rs` (`make`: sky visibility, lamp taps, footprints, glow, fill, keys), `crates/apps/cmd-live/src/lighting/gi/lightmaps.rs` (`write_live_bounce`), `crates/engine/native-render/src/live_bounce.rs` and `live_bounce.wgsl` (the passes, the dials, `mode`), `gpu.rs` (`sun_frame`, `bounce_frame`), `sun_world.rs` (`SunBlock::exposed`), `crates/formats/shaders/src/psh/wgsl.rs` (`xps_lm_expose`), `crates/extensions/game-core/src/hot_glue.rs` (the params), `crates/apps/studio/src/play/look.rs` (the lens's controls). Tests: `level-packs/src/live_bounce/tests.rs`; `light-bake/src/tests/live_bounce.rs` (a shaft's sky visibility, lamp taps and keys; the shaded wall sky-blue, not black); the layout, params and dial tests in `native-render/src/live_bounce.rs`; `game-core/src/hot_glue/tests.rs`; `studio/src/play/look.rs`. Slice 2: `native-render/src/atmosphere.rs` and `atmosphere.wgsl` (the model on the CPU, the sky SH and `k'`, the four LUTs, the aerial seam and `offer_to_volumes`, the `sky.*`, `atmo.*` and `fog.aerial` dials), `cloud_shadow.rs` (the map, its schedule, its seam, `uv_rows` and `offer_to_volumes`), `clouds.wgsl`'s `fs_cloud_shadow`, `shaders::psh` `CLOUD_SHADOW_WGSL` and `xps_lm_sun_tint`, `live_bounce.wgsl`'s `sky_scale`, `SunBlock::tinted`, `live_bounce::{request_converged, live_ambient_at, set_lamps_live}`, `game-render/src/render_agent.rs` (`gi: "converged"`) and `level-light/src/relight.rs` (`at_live`). The `sky-light` content item beside `sky-clouds` (`crates/platform/sky-light`, `crates/engine/level-light/src/sky_light_package.rs`, `crates/tools/workspace/src/sky_light.rs`; Studio's Save in `play/look.rs`; tests `sky_light::tests`, `sky_light_package::tests`, `play::look::tests`, `api::tests::world_tests`). Slice 3: `crates/engine/native-render/src/volumes.rs` (the grid, blocks, dials, seams, status), `volumes.wgsl` (inject, integrate, apply), `volumes_gpu.rs` (textures, pipelines, encode), `frame_graph/volumes.rs` (the stage), `live_bounce/attached.rs` (attached lights' slots and cubes), `local_shadows.rs` (`cube_face_at`), `clouds.rs` and `clouds.wgsl` (`fs_composite` keeps its shafts to the sky), `game-render/src/lightmap_state.rs` (`lighting.state`'s `volumes`), `studio/src/ui/light.rs` (the Volumetrics group); tests in `volumes.rs`, `live_bounce/attached.rs`, `frame_graph/volumes.rs`, `live_bounce.rs`, `cloud_shadow.rs` (`uv_rows`), `level-packs/src/live_bounce/tests.rs` (`Schedule::stir`), `hot_glue/tests.rs` and `look.rs`. No baked page under Dynamic: `crates/engine/native-render/src/sky_visibility.rs` (`RoofField`, `SkyMap`, `ambient_at`), `shaders::psh::SKY_VISIBILITY_WGSL` and `LightmapArmBlock::with_sky_ambient`, `program.rs` (`layer_sources`, `install_sky`, `lit_batch_pick`), `live_bounce::mode_of`, `level-light/src/relight.rs` (`ObjectLight::at_dynamic`, `SkyLight`; `game-render/src/relight.rs` gives them the engine's `PageLight`), `engine::sim_lightmap::bundle` (the sample's point); tests in `sky_visibility.rs`, `program.rs` (`dynamics_arm_binds_no_baked_layer_with_or_without_the_bounce`, `dynamic_with_no_bundle_draws_the_sky_term_not_the_page`, `a_no_bundle_dynamic_batch_binds_the_live_sun_and_no_baked_layer`, `a_world_with_no_lightmap_page_takes_the_sky_groups`), `live_bounce.rs` (`dynamic_never_picks_a_baked_ambient`), `shaders/tests/lightmap_arm.rs` (`dynamic_takes_the_sky_term_in_the_ambients_place`), `level-light`'s `relight.rs` (`the_object_query_samples_the_bundles_ambient_and_sun`) and `rebake_job/tests.rs` (`dynamic_holds_no_bsp_on_retail_pages`). No bake: `crates/engine/native-render/src/nobake.rs` (`AuthoredSun`, the dials, `Fade`, `texel`), `program.rs` (`install_sky`, `sky_sun`, `sky_write`, `bundle_fade_writes`), `gpu.rs` (`sun_frame`), `shaders::psh` (`xps_lm_nobake`, `LightmapArmBlock::with_sky_gain`, `with_nobake_fade`), `native-render/src/level_world.rs` (`sky_sun`, shared by the game and Studio), `level-light/src/relight.rs` (`SkyLight`), `level-light/src/dynamic_prep.rs` (`path`); tests in `nobake.rs`, `program.rs` (above), `shaders/tests/lightmap_arm.rs` (`dynamic_fades_from_the_nobake_look`, `gpu_the_nobake_share_mixes_the_arms_light`), `relight.rs` (`the_object_query_with_no_bundle_takes_the_sky_term_and_the_live_sun`) and `dynamic_prep.rs` (`the_path_reports_nobake_blending_ready_and_failed`).
Switch: none of its own. It is what Lighting Dynamic draws ([graphics-options.md](../post/graphics-options.md), "Lighting"); the `render.param` dials are in "Dials".

Lighting Dynamic with no baked ambient: every texel's light is solved
from the live sun, the sky, every emitter and two to three bounces, and
the view gets haze and shafts from the same sun and sky. It sits between
the bake's transport ([live-gi.md](live-gi.md)) and layer 3's arm
([gpu-lightmaps.md](gpu-lightmaps.md), "What layer 3 draws"). The rule
that must hold: at the authored sun, each cluster's mean light is within
10% of Retail's, so a map keeps its palette and its brightness.

The three Lighting values draw a level's ambient three ways:

| Lighting | Ambient | Built in |
|---|---|---|
| Retail | the game's own pages | retail |
| Evolved | our bake, its first sun's bounce moved with the live sun: `max(0, baked + E_live - E_ref)` | [live-bounce.md](live-bounce.md) |
| Dynamic | our bounce only: no baked ambient | this page |

## What Dynamic draws

Dynamic draws the live sun (the cascades, soft), the atmosphere, the local
lights, the sky's light and the live bounce, and nothing from a baked
lightmap page: no layer of a bundle page, no retail page, no sun split.

| Path | Under Dynamic | Code |
|---|---|---|
| A world batch with a bundle | the arm's Dynamic group, whatever the Lightmaps row or `lightmap.source` say | `ProgramSet::lit_batch_pick` |
| Its layers | the page's live `ambient` (or the live sky term, below), zero vectors, zero baked sun, and the live normals (or zero) in the `shade` binding: never a baked layer | `program::layer_sources`, `BundleBatches::layers` |
| A world batch with no bundle | the sky group: the arm with the live sky term (at `nobake.sky`) and the sun the level's sky names, `N.L` under the cascades and the clouds ("No bake"); with no sky sun the sky term alone | `ProgramSet::install_sky`, `sky_write` |
| The live bounce's mode | `Live` (`Alone` for the bounce view); `gi.bounce` 0 brings no baked ambient back, there is no `gi.live` | `live_bounce::mode_of` |
| An object's lighting sample | the live ambient at the texel, else the live sky term at the object's centre, plus the bundle's sun on the flat normal towards the live sun, unshadowed (the record's direct share takes the cascades' shadow on the GPU); with no bundle, the sky term at `nobake.sky` plus the no-bake sun's `k` on the flat normal, unshadowed in the sample (the cascades shadow it on the GPU) | `relight::ObjectLight::at_dynamic`, `relight::SkyLight` |
| A rebake | holds no BSP on retail pages | `level_light::rebake_job::Job::holds_in` |

The arm's Dynamic sun has no baked tangent frame (the sun layer is zero),
so a bump map's sun is turned along the tangent's x: a flat normal's
facing is exact, a bumped texel's azimuth is not (`xps_lm_live_sun`'s
"no azimuth to carry" case, [live-sun-facing.md](live-sun-facing.md)).

### Before the bounce exists

The bounce needs the bundle's `.h2lb`, which `h2 lighting lightmaps`
writes beside a bundle that has a sun (`write_live_bounce`; a bundle of
the state already on disc but with no `.h2lb` is baked again, not kept).
The game starts that bake itself, once a BSP, when Dynamic is drawn, the
active BSP has none, and the game bakes on its own:
`lighting.background_rebuild` (off by default,
[switches.md](../../../runtime/switches.md#settings)) is the one switch
for both this bake and the launch rebuild
([gpu-lightmaps.md](gpu-lightmaps.md#rebuild-at-launch)).

With it off the BSP stays on the no-bake path below until the setting is
turned on or a `lighting.rebake` is asked for, and `lighting.state`'s
`dynamic.state` is `live_only` with the setting named in `dynamic.why`
(`dynamic.auto_bake` is false). The run can also be held to live light
only (`--editor-live-only`, `lighting.live_only`), whatever the setting.
A BSP that may bake has it started when it has none
(`level_light::dynamic_prep` decides and reports, `game_render::dynamic_prep` starts it; the rebake's child
process; `lighting.state`'s `dynamic` has its progress and, when Dynamic is
not live, why).

A file the world will not take counts as none: one that does not read in
this version, another bundle's, or one beside a bundle with no sun
(`lightmap_state::live_refused`, the BSP's `live_bounce_refused` in
`lighting.state`). The game bakes that BSP again once, and the bake keeps
a bundle only when its file reads and is its own; Dynamic then says
`unavailable` with the reason, never `loading` for ever.

Until the file loads, a page's ambient under Dynamic is
the live sky term: the open sky's light times the static world's sky
visibility at the fragment (`shaders::psh::SKY_VISIBILITY_WGSL`, the
block's `a.x`, `native_render::sky_visibility`). With a bundle the sun is
the cascades'; with none (retail pages, or a BSP whose bake has not run)
the sun is the one the level's sky names ("No bake"), and only a level
whose sky names none draws the sky term and the local lights alone.

The sky term follows the time of day and the clouds as the bounce's sky
does: its open sky is `OPEN_SKY * gi.sky / 1.5` times the atmosphere's
open floor at the live sun over the sun the world was lit for
(`sky_visibility::day_of`: `sky_scale` of `atmosphere::shape`, never under
the night's floor), noted each Dynamic frame (`GpuWorld::sun_frame`). A
world with no sun at all (no bundle and no sky sun) stands a sun in at 50
degrees up (`sky_visibility::STAND_IN_SUN`, `GpuWorld::sky_frame`): with no
time set the sky term is `OPEN_SKY`.

A time moves the live sun from it on the map's world, the sky
term, the objects' sky and the painted sky's tint with it, and at night
the world falls to the night's floor. The sky's sun casts from the start
("No bake"); the world reloads when the bake ends and the bounce fades in. The Halo 3 level bake writes the `.h2lb` through the same
making (`lightmaps::live_bounce_line`; [lighting.md](../../../games/h3/lighting.md), "Our
bake"), so Dynamic's automatic rebake gives a converted level its bounce.

```text
field     the static world from straight above, at the BSP's load (RoofField::of_world):
          1024 x 1024 cells over the world's bounds, each the highest surface's z
          (every draw's triangles: the cell centres a footprint holds, and the cells an edge crosses)
open(p)   five taps: p lifted along its normal by the bias (1.5 cells), and four on a cross 0.5 units out;
          a tap is open where nothing stands more than the bias over it
sky(p)    OPEN_SKY * gi.sky / 1.5 * (0.5 + 0.5 n.z) * open(p)     a floor all of it, a wall half, a ceiling none
```

| Part | Built |
|---|---|
| Why a height field | it is the one sky visibility there is with no bake: the cascades see along the sun alone, Contact (`contact_ao`) only around objects, and the volumes' roof map is the live solve's. An interior or an overhang under a roof keeps `OCCLUDED_SKY` (a quarter) of the open sky, not black: a height field cannot tell a sealed room from a ledge, and Retail's overhang is lit rock |
| Its limits | it sees only straight up: an overhang, a bridge or a canopy roofs the ground under it whole; a cave mouth or a window lets no sky in sideways; a wall's own cell is roofed, a dark band about a cell wide at its foot; a ceiling of sky-portal geometry would roof the whole level. No light bounces: an interior is the local lights and the sun through its openings until the bounce comes |
| Memory | 4 MB on the GPU (`R32Uint`, one a device, rewritten for each BSP) and 4 MB on the CPU for the objects |
| Cost | five `textureLoad`s a lit pixel on pages with no live ambient (**Estimate**, unmeasured); building the field is CPU work at the BSP's load |
| The sky's light | `sky_visibility::OPEN_SKY`, a **Guess** to set on the lab against the live bounce's sky term; it follows `gi.sky` (written each Dynamic frame) but not the day's turn |
| No field | a world with no extent publishes none: the sky is shut (black, never glowing) |

What to capture: an interior (03a's corridor) and an open view (05a's
field), Dynamic with no `.h2lb` and with it, at the authored sun.
Unverified on screen.

Evidence labels are those of [dynamic-lighting.md](dynamic-lighting.md)
("Evidence labels"). Every cost is an **Estimate** until the lab sheet
measures it.

```text
Evolved    ambient' = max(0, baked + E_live - E_ref)            first sun's bounce only
Dynamic    ambient' = max(floor, key * auto * (E_sky + E_bounce + E_lamps + fill * F))
           light(n) = shoulder(X * (ambient' * (1 + s * dot(vec, n - z)) + k' * max(0, dot(sun, n)) * S * cloud))
```

### No bake

The owner's goal: open a map with no lightmap, drag the sun across the
sky, and see the whole map lit live. A BSP with no bundle of ours (the
bake not run yet, running, or failed) draws the no-bake path under
Dynamic; nothing of it is baked and nothing is baked for it.

```text
sun      the level's sky: the BSP's sky (scenario structure entry +0x40), else the first sky
         with a light; its first light with parameters, turned above the horizon (level_world::sky_sun)
texel    sky * nobake.sky  +  k * max(0, n . l) * S * cloud            linear, page units
k        nobake.sun * strength * colour / luma(colour)                  strength = scale * weight * clouds' share
n        the bump normal in the arm's frame (the flat normal turned along the tangent's x: no baked frame)
S        the cascades' soft lookup (drawn every frame)
object   sky(centre) * nobake.sky + k * max(0, l.z)                     the record's direct share takes S on the GPU
```

| Part | Built |
|---|---|
| The world's groups | `ProgramSet::install_sky` with the sky's `AuthoredSun`: the arm's block live (`p.y`), its ambient the sky term (`a.x`) at `nobake.sky` (`a.z`), its sun facing known (`d.w`); every layer the one-texel black ambient or zero layer. A batch with no page (a level with no lightmap) binds a white stand-in, which the arm under Dynamic does not draw |
| The sun | `ProgramSet::has_sun` and `sun_direction` take the sky's sun last, so `attach_sun` makes the cascades and `sun_frame` fits and draws them, casters and all; the object-shadow tiles stand down |
| Each frame | `sun_frame` writes the sky groups' block (`sky_write`): `k` at the live sun's strength, the atmosphere's colour for the live sun over the sky's (`xps_lm_sun_tint`), `gi.exposure` and `gi.shoulder` (`live_bounce::exposure_dials`). Dragging the sun or a dial changes the next frame; nothing is baked |
| Objects | `relight::SkyLight { sun }` with `nobake::k_now`, the `k` the world's last frame drew with |
| The fade | a world with a bounce whose first Dynamic frame comes within a second of a no-bake frame mixes its Dynamic blocks with a falling share of the no-bake look over `nobake::FADE_SECONDS` (1 s, smoothstep): `a.y` the share, `a.w` the no-bake sun's strength, `xps_lm_nobake` the look on the same normal, shadow and exposure (`Fade`, `bundle_fade_writes`). A map loaded with its bounce draws it at once |
| A failed bake | the no-bake path stays; `lighting.state`'s `dynamic.path` says `failed` with `dynamic.why` |
| `lighting.state` `dynamic.path` | `nobake` (waiting, preparing, loading), `blending` (with `nobake_share`), `ready`, `failed`, `off` (`dynamic_prep::path`) |

| Dial | Default | Mark |
|---|---|---|
| `nobake.sun` | 0.9 page units (`nobake::SUN_STRENGTH`) | **Guess**: a sunlit floor in the open; to be set on the lab so the map's mean at the authored sun is not under Retail's |
| `nobake.sky` | 1.4 (`nobake::SKY_GAIN`) | **Guess**: with no bounce the shade is the sky alone, so it stands over the bundle path's 1 |

The 10% rule of this page holds for the full path. The no-bake path's rule
is weaker: at the authored sun its mean is not darker than Retail's. Both
dials are unmeasured.

| Limit | Why |
|---|---|
| No bounce | interiors are the sky through their openings, the sun through them and the local lights, as "Its limits" above |
| Bump azimuth | the arm has no baked tangent frame here either: a flat normal's facing is exact, a bumped texel's azimuth is not (as the bundle's Dynamic arm) |
| Transfer | the no-bake light is linear; a bundle whose fit found Gamma22 encodes its own share, so the fade mixes two encodings for its second |
| Fade | per world, at its first Dynamic frame; a bundle that arrives under Retail or Evolved and is switched to Dynamic later cuts |
| Studio | Studio's own World picture (`scenario_edit::native_view`) draws layer 3 through `FogSet` with the retail page and no arm, so it draws none of this; only the game's renderer does. Studio's sun drag writes the Environment draft, not the sky tag, so the background bake (keyed on `bake_dirty::Inputs`) never starts for a drag |

Unverified on screen; no frame of it is measured.

## Why the bounce-only sheet is dark

The lab's `coagulation-bounceonly-v13.jpg` (middle column: direct sun and
the live bounce alone) reads well on lit surfaces and black in every shadow.

| Seen | Cause | Answered by |
|---|---|---|
| Every shadow is black | the gathers leave the sky senders out, so a shaded texel gets no sky light ([live-bounce.md](live-bounce.md), "Gathers") | "Sky light" |
| Bounce is weak in the open | physics: most of an open texel's 256 rays leave the level, so its bounce share is small. Retail's shade outdoors is sky light, not bounce | "Sky light"; `gi.bounce.gain` |
| Base interiors are black | placed lights and glow reach only the baked `ambient` | "Emitters" |
| Sunlit ground is under Retail | the fit sits under Retail and leaves the rest to the fill ([note](../notes/2026-12-07-coagulation-sunlit-dark.md)) | "The fill is an emitter"; "Staying bright" |

## How it works

### Slice 1: Bright Dynamic

Slice 1 builds the "too dark" fix: no baked ambient under Dynamic, with
the sky flat (the fitted sky as a uniform dome), every emitter at its
fitted strength, three bounces and exposure. Where it differs from the
full design below:

| Part | Built | The full design ("Sky light" to "Staying bright") |
|---|---|---|
| Sky radiance | each cluster's sky as a uniform dome `C`: the fitted sky senders' values, cosine-weighted over the upper hemisphere, times the recipe's `sky_gain` (`live::flat_skies`). `E_sky = gi.sky * o * C`, `D_sky` the same at a surfel | the atmosphere's SH through the bent cone (slice 2) |
| Sky visibility | baked per texel (its gather's receivers) and per surfel from the transport's sky-sender links: bent direction and openness, 4 bytes (`live_bounce::sky_word`). The bent direction is stored, not yet read | read through `cone(o)` (slice 2) |
| Placed lights | lamp taps per texel (up to 8, `light_share` at the receiver: facing, falloff or fade, a shadow ray) and the footprints per surfel, at each definition's fitted strength times `gi.lamps` | plus the light's live colour, on or off and function (slice 2 onwards) |
| Glow | each surfel's emission times its glow group's fitted scale, times `gi.glow` | the material's live function value |
| Fill | `F` per texel, the fit's fill with its own bounce, weighted `gi.fill * mix(1, gi.sky, o)`. The surfels emit no fill: its bounce is in `F` already (the solve is linear) | `M_fill` per surfel too |
| Bounces | burst and trickle ("Bounces"), `gi.bounces`, `gi.bounce.gain`. A burst receives every page, not those in view first | pages in view first |
| Key | per cluster at the bake: the log-mean luminance of the fit's light less the sun's direct term over that of the live light at the authored state, from the CPU solve (`live::key`), held in 0.5 to 2. No low-pass across portals | low-passed across portals |
| Auto | the log-mean of `D + I` over every surfel of the BSP against the bake's (`meter_ref`), in 0.7 to 2.5, computed by the passes on the GPU each working frame (`cs_meter`); it follows the solve, so no easing | the clusters in view, eased over 45 frames |
| Exposure and shoulder | `key * auto` in the page; `gi.exposure` and the shoulder on the arm's whole light, sun included (`xps_lm_expose`, the sun block's `info[0].zw`) | as built |
| Objects | the bundle's baked `ambient` (`relight::ObjectLight`) | the live texel |
| Captures | wait for `lighting.state`'s `live_bounce.phase` `settled` | `render.capture {gi: "converged"}` |

### Slice 2: Atmosphere

Slice 2 shapes the flat sky by Hillaire's model, colours the live sun
through it, shadows the sun with the clouds and gives the view an aerial
volume to read. Shade stays sky-blue: at the authored sun every texel's
sky scale is 1 (slice 1's light), and a turned sun moves only the model's
share.

| Part | Built | The full design |
|---|---|---|
| The model | on the CPU, small tables (`atmosphere::model`: transmittance 64 x 32, multi-scattering 16 x 16, radiance by a march through both), cached per look; on the GPU the transmittance (256 x 64), multi-scattering (32 x 32) and sky-view (192 x 108) LUTs from `atmosphere.wgsl`, the first two redrawn when the look changes, the sky-view when the sun moves. Both tables put texel i at i / (n - 1) of their range; the GPU reads go through Bruneton's remap `0.5 / n + x (1 - 1 / n)` (`unit_to_uv`), the CPU's `bilinear` reads the same texels | as built; nothing reads the sky-view yet |
| Sky shape | quadratic SH (9 a channel) of `(1 - a) * M + a * M_ref * lum(mean M) / lum(mean M_ref)` over the upper hemisphere (`atmosphere::sky_shape`), `a` = `sky.authored`; `P`, the painted sky, is `M_ref` | `P` from the clouds' sky cube |
| `E_sky` through the bent cone | each texel's and surfel's sky times `cone_mean(SH, b, sqrt(1 - o)) / cone_mean(SH_ref, up, 0)` a channel (`live_bounce.wgsl` `sky_scale`; `live_bounce::sky_scale` on the CPU), dimmed and greyed by `sky.cloud * cover` | as built |
| `k'` | the live sun's colour `k * T(sun) * fade / (T(sun_ref) * fade_ref)`, in the sun block's free words (`SunBlock::tinted`, `xps_lm_sun_tint`) and the surfels' relight | as built |
| Cloud shadow map | 1024 x 1024 `R16Float` over the BSP's square, an eighth redrawn a frame by the clouds pass (`fs_cloud_shadow`, 12 steps), read while the clouds drew within 2 frames: by the arm's sun (`xps_cloud_lit`), the surfels' relight and the sky cover. While the clouds drift the solve keeps trickling | as built; the froxels read it in slice 3 |
| Aerial perspective | `atmosphere::AerialLut`: a 32 x 32 x 32 `Rgba16Float` camera volume (in-scatter, transmittance), slices linear in depth to 3000 world units, drawn every Dynamic frame | read by slice 3's apply pass at `fog.aerial`'s share (`atmosphere::offer_to_volumes`); the fog blend is not built |
| Lamps | `live_bounce::set_lamps_live` takes each placed light's live colour times its state; a change restarts a burst | a feeder from the sim's lights |
| Captures | `render.capture {gi: "converged"}` asks the solve for a burst of 8 bounce passes and waits up to 120 presents for it to end | as built |
| Objects | `relight::ObjectLight` reads the live ambient of the texel under the object (`live_ambient_at`) in place of the bundle's: the live pages are read back every 8 working frames and at a burst's end, mapped 3 frames later | as built |
| `sky-light` item and Save | built ("The `sky-light` item") | as built |
| Not built | live bump vectors and glow's live function values (both change `.h2lb`); pages in view first; the `atmo.scale` fit; the fog blend; `lighting.state`'s LUT and cloud map rows. The sky repaint and the live fog colour are the day cycle's ([day-night.md](day-night.md)) | slice 2 |

```mermaid
flowchart LR
  subgraph Bake["Bake, once a BSP (no new rays)"]
    T[(transport.h2gi)] --> LB[".h2lb v3: gathers, sky visibility, lamp taps, fill, key"]
  end
  subgraph Change["When sun, sky, clouds or a lamp change"]
    SUN[live sun] --> LUT[atmosphere LUTs]
    LUT --> SKY[sky SH, sun colour]
    CL[cloud layer] --> CSM[cloud shadow map]
    SKY --> SOLVE[relight, bounce, receive]
    CSM --> SOLVE
    LB --> SOLVE
    SOLVE --> PAGE[live ambient pages]
  end
  subgraph Frame["Every frame"]
    PAGE --> ARM[layer 3 arm, exposure, shoulder]
    LUT --> FROX[froxels: haze, shafts, lamp volumes]
    CSM --> FROX
    FROX --> COMP[composite over the scene]
  end
```

### Sky light

**The atmosphere.** Hillaire's model: a transmittance LUT (256 x 64), a
multiple-scattering LUT (32 x 32) and a sky-view LUT (192 x 108), all
`Rgba16Float`. The first two are drawn when the map's atmosphere changes,
the sky-view when the sun moves. One compute invocation projects the
sky-view's upper hemisphere onto linear SH (four coefficients a channel), as
the clouds' `cs_sky_stats` reads the sky cube ([clouds.md](../post/clouds.md), "The sky cube").

**Keeping the map's palette.** The model gives the change with the sun;
the map gives the colour.

| Term | Formula | At the authored sun |
|---|---|---|
| Sky radiance | `L(d) = tint * ((1 - a) * M(d) + a * P(d) * mean(M) / mean(M_ref))` | `a = 1`: the painted dome's light |
| `tint`, per sky and channel | the fit's sky colour over the hemisphere mean of the bracket at the authored sun ([live-gi.md](live-gi.md), "Calibration and the fill") | an open floor gathers the fitted sky exactly |
| `M`, `M_ref` | the model at the live and the authored sun | equal |
| `P` | the painted sky from the clouds' sky cube (32 texels a face) | the retail sky |
| `a` | `sky.authored`, 0.6 | |
| Sun colour | `k' = k * T(sun) / T(sun_ref)`, `T` the transmittance LUT at the sun's elevation | `k`, the fit's |
| Below the horizon | the sun's `k'` falls to 0 over 4 degrees; the sky keeps its twilight from the multiple-scattering LUT, then holds `night.floor` ("Day and night") | not reached |

A map with no sky light (22 of 91 skies, **V**, live-gi.md) and a sealed
cluster take no sky term. A map's `sky-light` item (in `content/sky`,
beside its `clds` and `wrld` tags) can set the atmosphere's Rayleigh and Mie
scale, ground albedo and `a`; with no item the defaults are Earth's from
the paper, tinted as above.

**The `sky-light` item.** One YAML document of `sky_light::SkyLight`
(`crates/platform/sky-light`), client scope, adding no tag and changing no
map. A map takes the last item whose `maps` name it; a map no item takes has
the defaults. The game reads the package once per map load, at the map's
first BSP, and hands the renderer the item (`sky_light_package::ensure`,
`native_render::atmosphere::set_look`). Each field is a `render.param`
dial; the item is what Studio's Save to scenario writes
([light-lens.md](../../../apps/studio/light-lens.md)):

| Field (YAML) | Dial | Default | Range |
|---|---|---|---|
| `authored` | `sky.authored`: the painted sky against the model | 0.6 | 0 to 1 |
| `cloud` | `sky.cloud`: how far clouds dim the sky's light | 0.5 | 0 to 1 |
| `repaint` | `sky.repaint` | 0.5 | 0 to 1 |
| `rayleigh` | `atmo.rayleigh` | 1.0 | 0 to 8 |
| `mie` | `atmo.mie` | 1.0 | 0 to 8 |
| `albedo` | `atmo.albedo`: the ground's albedo | 0.3 | 0 to 1 |
| `scale` | `atmo.scale`: km of air per world unit | 0.05 | 0.001 to 2 |
| `aerial` | `fog.aerial`: the aerial perspective | 0.5 | 0 to 1 |

`render.clouds` carries the item in force under `sky_light`
([agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)).

**Sky visibility.** Geometry is static, so what each texel sees of the sky
is baked. The transport already holds it: each receiver's and surfel's
links to the 32 sky senders. The bake (`live::SkyFold`, `.h2lb` version 3)
folds them into four bytes:

| Stored, per receiver texel and per surfel | Format | Read as |
|---|---|---|
| bent direction `b` (world frame), length the share of open rays that agree | 3 x snorm8 | where the open sky is |
| openness `o`, the cosine-weighted share of rays that leave | unorm8 | 1 on an open floor, 0 in a sealed room |

`E_sky = o * dot(SH_L(b), cone(o))`: the sky's SH read along the bent
direction through a cone as wide as the openness. This is linear SH
visibility times linear SH sky, with the data of a bent normal and cone, so
a wall under a ledge takes the horizon's colour and a floor the zenith's.
Fine contact detail is not here: it is the bundle's `contact` channel
([lighting-tiers.md](lighting-tiers.md), slice 4) and the Contact pass.

**Clouds dim it.** The sky term is scaled by `1 - sky.cloud * cover`,
`cover` the cloud shadow map's mean over the page's cluster (its 1/16 mip),
and pulled towards grey by the same share. With Clouds Off the term is 1.

**Occluded share.** A texel or surfel with sky visibility 0 takes
`SKY_OCCLUDED` (0.25) of the open sky (`level_packs::live_bounce::sky_open`,
twin `sky_open` in `live_bounce.wgsl`; a Guess), because the gathers lose
the rock's bounce where a surfel's cell sits under the surface
([note](../notes/2026-12-07-coagulation-bounce-alone.md)) and Retail's
overhang is lit rock. A cluster with no sky (black `C`) stays dark. The
no-bake path holds the same share (`sky_visibility::OCCLUDED_SKY`).

**Hue.** The key is a luminance ratio, so it cannot carry a cluster's
colour. The bake first runs `live_bounce::fit_hue`: it scales each
cluster's flat sky `C` per channel, luminance-neutral, until the solved
texels' hue at the authored sun follows the fit's (the retail page), then
takes the key. Warm red rock stays warm instead of drawing the sky's
grey-blue. The no-bake path has no page to read and keeps `OPEN_SKY`'s hue.

**It bounces.** A surfel's direct light gains `D_sky = o * SH_L(b)`, so sky
light reaches under overhangs by the links, tinted by what it hit.

### Day and night

A time of day (`sun.time`) moves the sun along the map's world (a planet,
a Halo ring or a fixed sky), hands the night to a moon, and takes the sky
light, the painted sky, the fog and the clouds with the true sun, over a
dim cool floor: [day-night.md](day-night.md).

### Emitters

`R = rho * (D_sun + D_sky + D_lamps + I) + M_glow + M_fill`, per surfel, in
page units ([gpu-lightmaps.md](gpu-lightmaps.md), "Units").

| Emitter | On pixels, direct | Into the solve | Live inputs |
|---|---|---|---|
| Sun | the arm: `k' * n.l * S * cloud`, `n` the texel's smooth shading normal and `S` the cascades' soft lookup per pixel ([live-sun-facing.md](live-sun-facing.md)) | the solve's sun map, times the cloud map at the surfel | direction, `sun.scale`, `k'` |
| Sky | `E_sky` in the page | `D_sky` | the sky SH, cloud cover |
| Placed lights, "lightmaps only" ones too (lightmap mode 2: Coagulation's `mp_sphere_blue`, [note](../notes/2026-12-07-coagulation-interiors-dark.md)) | **lamp taps** in the page: per texel up to 8 of (light, share), the share the bake's exact direct term at unit strength with its traced visibility (`light_bake::placed`) | the traced footprint ([live-gi.md](live-gi.md), "Light sources") | colour, intensity, on or off, the definition's function (flicker) |
| The same lights' highlights | Vibey's chosen lights for the 16 nearest the eye, diffuse off so nothing counts twice ([vibey-lighting-lights.md](vibey-lighting-lights.md)) | | |
| Glowing materials (`shad +0x0c`) | the gather: an emitting surfel is a sender | `M_glow`, the fitted scale times the live function value | the material's animation |
| Glowing and lit objects, attached lights (muzzle, plasma, headlights) | retail's and Vibey's per-light passes | the four strongest through a 128-texel depth cube, the rest by cluster reach (live-gi.md, G5) | the live light array |
| The fill | `fill * F` in the page | `M_fill` | `gi.fill`, see below |

A lamp tap is 4 bytes. A baked light never leaks through a wall, since its
visibility was traced, and it costs nothing per pixel.

**The fill is an emitter.** The fit's fill is the light of emitters the
disc lacks ([live-gi.md](live-gi.md), "Calibration and the fill"). Dynamic
keeps it as a static emitter, apart from `ambient`, at `F` a texel
(`Rgb9e5Ufloat`) and `M_fill` a surfel. Its weight is `gi.fill` times
`mix(1, sky_now / sky_ref, o)`: indoors it stays (unseen lamps), in the
open it follows the live sky and goes down with the sun.

### Keeping the bake current

In Studio the bounce is not made once: `level_light::bake_dirty` names what
an edit invalidates and `level_light::bake_sched` bakes it in the background
([light-bake-background.md](../../../apps/studio/light-bake-background.md)).
The bake's inputs are the recipe, each BSP's structure checksum and the light
state (`tags::bake_lights::read`); an edit is their difference. A sun, sky or
recipe edit bakes every BSP from its caches, a geometry edit bakes and traces
its BSP, and a moved light bakes the pages it reaches once the page seam
(`h2 lighting lightmaps --bsp N --pages`, `light_bake::bake_bsp_pages`) has an
area to page table. Until a piece lands the viewport draws the sky term and
the local lights, as above.

### Bounces

One pass of the links adds one bounce; the fixed point is every bounce.
Two to three is how fast a change shows, and it is the energy too: at a
mean reflectance of 0.3, three bounces hold 97% of the series.

| Phase | Each frame | Ends |
|---|---|---|
| Burst, after a change of sun, sky or a lamp over a threshold | relight every surfel; bounce every surfel `gi.bounces` times over that many frames (3), reading the newest values; receive the pages in view | 3 frames: bounce 1 shows in the frame of the change, 3 by the third |
| Trickle, while clouds drift, a lamp flickers or a glow animates | relight and bounce every surfel; receive pages `p = f (mod 8)`, every page on the frame it settles | 9 frames after the burst (12 bounce passes in all) |
| Settled | nothing | the next change |

A day cycle or a dragged sun stays in the burst's first row at one bounce
pass a frame. The schedule counts frames, never the clock, as
`live_bounce::Schedule` does, so a sun moved every frame settles where one
set there does. `render.capture {gi: "converged"}` runs the passes to the
fixed point before the frame.

`gi.bounce.gain` scales `rho` in the links (1.0; held under the value that
makes the series diverge), for the owner's "make that better" where sky
light alone leaves the open flat.

**Objects** read the same texel as the world. The live pages are read
back while the solve works (a few frames late), and
`relight::ObjectLight` takes the live ambient of the texel under the
object (`live_bounce::live_ambient_at`) in place of the bundle's, the sun
term unchanged. SH probes
stay [lighting-tiers.md](lighting-tiers.md) slice 8.

**Bump vectors** (`red`, `green`, `blue`) stay the bake's. The design
writes one live direction a texel (**Design**; it changes `.h2lb`): the bent sky direction and the
gather's mean sender direction, weighted by their light.

### Haze and shafts

One froxel grid a view carries the sun's shafts, the sky's fill and lamp
volumes, and reads the aerial haze (Wronski; Hillaire's unified
volumetrics). `volumes.rs`, `volumes.wgsl`, `volumes_gpu.rs`.

```text
grid      160 x rows x 64, rows from the view's aspect (90 at 16:9, 64..160)
          slices in Unreal's mixed spacing, 0.1 to 400 units (or the far plane):
          z(t) = (exp2(t * 64 / 14) - o) / b; first slice ends at 1 unit, 9 inside 10 units
tiles     flat views: the farthest scene depth under each column (cs_tiles)
froxels   a thread a column, front to back, to the farthest depth of its 3 x 3 tiles (cs_froxels):
          sigma = DENSITY * vol.density * exp(-(z - floor) / vol.height)
                + PLANAR_DENSITY * vol.planar * depth under the view's fog plane / its depth
          V_sun = cascades | solve's whole-level map, * cloud         } blended with last frame's
          V_sky = 4 roof-map taps (static world seen from above)     } V, reprojected, w = exp(-dt / vol.history)
          L_in  = k * vol.sun * P(theta) * V_sun                     fresh every frame
                + sky * vol.sky * V_sky / 2                          the open upper hemisphere, isotropic
                + sum of the column's lamps * window * shadow * P * vol.lamps
          P = mix((HG(g) + HG(g/2) / 2) / 1.5, 1 / 4pi, 0.1), one phase for sun and lamps
          the sample jittered over the whole froxel by 64 x 64 x 16 blue noise; 4 samples where V has no history
          integrated in place, Frostbite's energy-conserving step
apply     one full-size pass at the view's last opaque op: scene * T + L, a trilinear fetch at the
          pixel's depth, then the aerial volume over it, plus a triangular blue-noise dither of 2 LSB
```

| Part | Built |
|---|---|
| The stage | `frame_graph/volumes.rs`: one stage a game view, at its last `Opaque`, `AfterOpaque` or `AfterLights` op (the particles' anchor), before particles and transparents. It runs under Evolved and Dynamic with `vol.on` 1 (`volumes::runs`); Retail never builds it ([clouds-sun-fog.md](clouds-sun-fog.md), "One fog"). Passes: tiles and froxels (a column a thread, 8 x 8 columns a group, one compute pass), apply (a full-screen triangle, src One, dst SrcAlpha, the scene's alpha kept). No CPU work runs per froxel; the blocks, buffers and groups are kept across frames |
| Memory | 16 bytes a froxel: two `Rgba8Unorm` visibility volumes and one `Rgba16Float` integrated volume (R16Float and Rg16Float are not WebGPU storage formats). A 16:9 view's grid (160 x 90 x 64) is 14.7 MB, a two-eye cover's (160 x 150 x 64) 24.6 MB; a grid's tiles 100 KB; the blue noise 64 KB a device; the roof map 4 MB a BSP |
| Cost (**Estimate**, unmeasured) | a 1080p flat view: tiles about 0.05 ms, froxels 0.3 to 0.8 ms (a fifth to a half of it skipped indoors by the early out; up to about 1.5 ms on a cut, every froxel taking four samples), apply 0.15 to 0.25 ms. A two-eye grid: froxels 0.5 to 1.3 ms once, apply 0.3 to 0.5 ms an eye. `render.frame`'s "volumes grid" and "volumes apply" measure them |
| Sun shafts | the sun from the view's own `SunBlock` and cascades (`sun_world::registered`); past the cascades, the live solve's 2048 x 2048 whole-BSP sun map (`volumes::FarMap`, noted by `LiveBounce::plan`), so a beam through a doorway or a cloud gap keeps its shape in true depth with the sun off screen |
| Phase | one for the medium (RDR2): two Henyey-Greenstein octaves, `vol.g` (0.7) then half of it at half weight, over a tenth of even scatter (`PHASE_FLOOR`, a **Guess**), so a flashlight's cone still shows from behind |
| Sun colour and sky | the solve's `k` and the mean of the clusters' flat skies times `gi.sky / pi` (`volumes::LiveSun`); the block's own sun colour and a flat 0.2 sky when the solve has not run. The sky fill is the radiance of the open upper hemisphere scattered evenly, `L / 2`, times the froxel's sky visibility; the ground's light is left out |
| Sky visibility | the live solve's roof map (`live_bounce::ROOF_EDGE` 1024 x 1024 `Depth32Float`, the static world's depth from straight above, drawn once a BSP by its own `SunDepth` and redrawn after a world edit; `volumes::LiveSun::roof`): four compare taps `ROOF_TAPS` (2 units) out on a cross turned by the noise. Under a roof the haze takes no sky; an overhang reads as a roof. Open with no solve |
| Lamp volumes | the view's chosen lights (`light_choice::choose`, at most 16), binned once a column (a light's sphere against the column's cone, with the slices it spans), never looped per froxel. Each gives the air the irradiance the solve's relight gives a wall: its colour through the shared window (`live_bounce::attached::WINDOW_WGSL`: a sphere's `(1 - t^2)^2`, a cone's soft edge times `(1 - t)^2`), its local shadow map (`local_shadows::published`), through the phase, times `vol.lamps` alone. Two rules keep a lamp's light inside its walls: a chosen light with no local shadow record (no map drawn, or refused a layer) lights no air (`volumes::light_of`, a `native_render` warning once), since nothing else tells the air behind a wall from the air in front of it; and a lamp lights no sample past its column's own farthest scene depth (the tiles' `tile_far`), so a slice that straddles a wall does not carry the lit air inside a base onto the wall's outer face |
| Density | `DENSITY` (0.0015 a unit, a **Guess**) thinning above the level's floor (`LiveSun::floor`, the surfels' lowest z) by `exp(-h / vol.height)` (40 units; even with no solve), plus the level's planar fog: the view's fog block's plane (`c[13]`, `volumes::planar_row`; the view in a fog plane's cluster, `+0xac` not 0) as `PLANAR_DENSITY` (0.05, a **Guess**) times its depth under the plane over the fog's depth, clamped to 1. The fog quad still draws the retail fog's own colour over it |
| History | on the sun's and sky's visibility only (RDR2), never on the lit result: a flashlight, a plasma bolt or a shield flash is lit fresh every frame and leaves no trail. Two `Rgba8Unorm` visibility volumes (r sun, g sky, b held), written with a blue-noise dither of one step; last frame's read through last frame's grid camera, weight `exp(-dt / vol.history)` (`volumes::history_weight`, 0.1 s, at most 0.98), so 30, 60 and 120 Hz and VR keep one look. A cut, a new grid, a froxel off the old grid or past last frame's reach takes none and four samples instead (Unreal's `HistoryMissSupersampleCount`). `vol.history 0` makes a capture one frame ([lighting-tiers.md](lighting-tiers.md), "Dynamic" rules) |
| Jitter | each sample's offset is over the whole froxel, from a 64 x 64 x 16 spatiotemporal blue-noise mask (`volumes::NOISE`, made by `scripts/stbn.c`, Wolfe et al. 2022's energy), three reads a quarter tile apart, each slice shifted, the frame the grid's build count (never the clock) |
| Early out | a flat view's tile pass gives each column the farthest scene depth under it; the froxel pass stops one slice past the farthest of its 3 x 3 tiles (the apply's trilinear read) and marks the rest of the column's history missing. A sky pixel lets the column run to the far slice. A two-eye grid (the cover is not an eye's lens) runs every slice |
| Bands | 64 slices, the blue-noise jitter and visibility history, and a triangular-PDF blue-noise dither over two 8-bit steps on the apply's result (Gjøl 2016) |
| Sky pixels | a stored depth past `SKY_DEPTH` takes the grid's far slice's light, not its extinction: the painted sky is not darkened |
| The clouds' shafts | `fs_composite`'s screen shafts (`clouds.wgsl`) light sky pixels only where the grid drew the view (`volumes::drawn`, the cloud block's `blend.w`), and everywhere elsewhere |
| Aerial perspective | slice 2's camera volume, read through `volumes::AerialBinding` (below) in the apply pass at the pixel's view uv and depth (a sky pixel at the far slice), laid on at `fog.aerial`'s share: `scene * mix(1, T, s) + L * s` |
| Cloud shadows | slice 2's map, read through `volumes::CloudShadowBinding` (below) on the sun term; fully lit while the map is not fresh |
| VR | under `vol.vr` (0 until measured), one grid over both eyes' cover (`immersive::walk_cover_or`) a two-eye draw, built by the first eye and read by both. 160 columns; rows from the cover's aspect, so a nearly square cover has about 150 |
| Halo's fog | untouched in slice 3: the sky's atmospheric fog stays in the passes. Slice 2 scales it by `1 - fog.aerial` and gives it the live sky's colour |
| The painted sky | sky pixels times the sky tint, `M(d) / M_ref(d)` fitted at the zenith and the horizon towards and away from the sun, its colour at `sky.repaint`'s share, in a pass ahead of the apply (`fs_sky_tint`, [day-night.md](day-night.md)) |

**The seams from slice 2.** Two registries in `volumes.rs`, keyed by the
device. `gpu.rs`'s `sun_frame` feeds them each frame from slice 2's own
seams (`atmosphere::offer_to_volumes`, `cloud_shadow::offer_to_volumes`),
and withdraws them outside the live light. Unset, the grid binds a
neutral texture.

| Seam | Offered by | Texture | Neutral |
|---|---|---|---|
| `volumes::AerialBinding { view, reach, share }`, `volumes::offer_aerial(device, Some(..))` | `atmosphere::offer_to_volumes`, from `atmosphere::aerial(device)` | 3D `Rgba16Float`, slice 2's convention: rgb the in-scattered light, a the transmittance; u, v the pixel's place in the view, slice `z` view depth `(z + 1) / 32 * reach` (3000), fading in from none before the first; `share` is `fog.aerial` | no LUT bound: no haze |
| `volumes::CloudShadowBinding { view, rows, scale }`, `volumes::offer_cloud_shadow(device, Some(..))` | `cloud_shadow::offer_to_volumes`, from `cloud_shadow::registered(device)` and `block()` | 2D `R16Float` optical depth of the clouds towards the sun; `rows` (`cloud_shadow::uv_rows`) the sun's ray through a world point onto the map's plane as two affine rows, clamped at the edge; `scale` the block's strength | none offered: fully lit |

**Attached lights in the solve** (`live_bounce/attached.rs`). The first
game view's chosen dynamic lights (the frame's lights: a flashlight, a
plasma shot), the first four of the choice, light the surfels' relight with their own
shadows: a 128-texel depth cube each (`cube_face_at`), 24 layers, at most
12 faces drawn a frame, the never-drawn first, then the most moved (more
than 0.05 units). A light lights from where its cube was drawn, so a wall
lights and goes dark a few ticks behind it. The relight adds
`rho * A` to the surfel's light; the meter leaves it out, so a flashlight
does not move the exposure. A change stirs the solve into its trickle
(`Schedule::stir`), never a burst. `gi.attached` (1) scales it.

This is the god-rays lane the owner queued behind the cloud sign-off
(cloud shadow map plus volumetric shafts), and it replaces row 7 and slice
11 of [lighting-tiers.md](lighting-tiers.md) (a quarter-resolution march).
Transparents drawn after the apply pass take no haze of their own.

### Staying bright

The frame is 8-bit display values with no tone-mapping chain
(`COLOUR_FORMAT`, `Rgba8Unorm`), and a float chain would retune every glow
and screen effect ([graphics-options.md](../post/graphics-options.md),
"Considered and given no row"). So exposure lives in the light, in page
units, and the HUD, effects and sky keep retail's values.

| Step | Formula | Why |
|---|---|---|
| Key, baked per cluster | `key = logmean(retail page) / logmean(live light)` at the authored state, low-passed across cluster portals | the map is as bright as Retail where it starts, whatever the fit explained |
| Exposure | `X = gi.exposure * key * auto` | one dial for the owner |
| Auto | `auto = clamp(target / meter, 0.7, 2.5)`, `meter` the area-weighted log-mean of `D + I` over the surfels of the clusters in view, eased over 45 frames (faster when brightening) | a turned sun or a dark hall stays readable; the range is narrow so night is still night |
| Floor | `max(floor, .)`, `floor = gi.floor * tint * contact` (0.03) | no pixel is black: the lowest shade is a dim sky colour with its creases |
| Shoulder | `light` unchanged under `gi.shoulder` (0.8), rolled off to 1.5 above | the sun at `X` over 1 does not clip the base map flat (Hable's and Narkowicz's curves, on light) |
| Look terms | Vibey's `contrast`, `bounce_sat` and `shade_depth` apply after, at the identity by default | one arm, [lighting-tiers.md](lighting-tiers.md) "Vibey" |
| Post | Glamour's bloom and highlight shoulder, unchanged ([glamour.md](../post/glamour.md)) | |

## Interfaces

**The file.** `.h2lb` version 5 (`level_packs::live_bounce::VERSION`; 4 adds the water patches and each surfel's and texel's water taps, [live-bounce.md](live-bounce.md), "Water"; 5 each gather's smooth shading normal, [live-sun-facing.md](live-sun-facing.md), "The smooth normal"),
still keyed by the bundle's state hash; `BAKE_VERSION` 17
(`lightmap_recipe.rs`). Water leaves the transport's trace
(`cache::TRACE_SINCE` 13), so a bake traces every BSP once more; after that a re-bake is a fit and a fold, about a
minute a BSP. `light_bake::live::make` writes it from `Inputs::dynamic`,
which `write_live_bounce` (`cmd-live/src/lighting/gi/lightmaps.rs`) fills
from the fit's `Baseline`.

**Slice 2's seams.** Both live in native-render, one a device, with a
neutral default, so a reader needs no check. The froxel grid reads them
through its own seams ("Haze and shafts"):

| Seam | What | Bind | Neutral |
|---|---|---|---|
| `atmosphere::AerialLut` (`atmosphere::aerial(device)`) | the camera volume: `rgb` in-scatter (light units, the sun's `k'` in it), `a` transmittance; `u, v` the screen, `w` depth over 3000 world units | `AerialLut::layout_entries(first, stages)` and `entries(first)`: a 3D texture, a filtering sampler and a 16-byte block; WGSL from `aerial_wgsl(group, first)`, which defines `atmo_aerial(uv, view_depth) -> vec4f` | `(0, 0, 0, 1)`: no haze, also under Retail and Evolved |
| `cloud_shadow::CloudShadowMap` (`cloud_shadow::registered(device)`) | optical depth towards the sun over the BSP's square; its `CloudBlock` holds the square, the sun and the strength | `cloud_shadow::layout_entries(first, stages)` and `entries(first)`: an unfilterable `R16Float` texture and a 48-byte block; WGSL from `cloud_shadow::wgsl(group, first)`, which defines `xps_cloud_lit(world) -> f32` | 1, fully lit: the strength is 0 until Dynamic's clouds draw a band |
| `atmosphere::Atmosphere::sky_view` | the sky-view LUT (192 x 108, world azimuth, `(1 - cos zenith) / 2`) | a 2D `Rgba16Float` view | drawn only under Dynamic |

The arm binds the map at `shaders::psh::CLOUD_SHADOW_BINDINGS` (23, 24);
the solve's shared group at 13 and 14 (`live_bounce::CLOUD_BINDING`),
after the attached lights' 10 to 12.

| Version 3 adds | Per | Bytes | From |
|---|---|---:|---|
| Sky visibility (`b`, `o`; `sky_word`) | gather (texel), surfel | 4 | the receivers' and surfels' links to the 32 sky senders |
| Lamp taps (`lamp`: light, unorm16 share) | gather | 4 a tap, at most 8 | `light_bake::placed::light_share` at unit strength |
| Lamp strengths | placed light | 12 | each definition's fitted scale (`Baseline::lights`), one strength in its `ligh` tag's colour ([fit-tints.md](fit-tints.md)) |
| Lamp footprints | surfel | 4 a light | the transport's `footprints` |
| Fill `F` | gather | 12 | `Baseline::fill`, as irradiance |
| Smooth normal (version 5; `normal_word`) | gather | 4 | the receiver's shading normal |
| Glow `M_glow` | surfel | 12 | each surfel's emission times its group's fitted scale (`Baseline::glows`) |
| Cluster | gather, surfel | 4 | the receiver's or surfel's |
| Flat sky `C` and key | cluster | 16 | the fitted sky senders (`flat_skies`); the CPU solve against the fit's light (`live::key`) |
| `tint`, `meter_ref` | BSP | 16 | the clusters' skies; the CPU solve's meter |

### Dials

Each is a `render.param` (`game-core/src/hot_glue.rs`), so the Studio
Environment tool lists it ([light-lens.md](../../../apps/studio/light-lens.md):
"the lens lists every parameter the game lists"); `studio/src/play/look.rs`
gives `gi.exposure.auto`, `vol.on` and `vol.vr` a switch and
`gi.view` a choice, and draws the `vol.*` dials as the Volumetrics group
and the `sky.*`, `atmo.*` and `fog.aerial` dials as the Sky and
atmosphere group. The `gi.*` dials act under Dynamic; a change restarts a
burst. The `vol.*` dials act under Dynamic on the next frame's grid. The
`sky.*`, `atmo.*` and `fog.aerial` dials default to NaN, the map's
`sky-light` item (`atmosphere::FIELDS`); **Save to scenario...** writes them
into the item.

| Group | Param (default) | Does | Built |
|---|---|---|---|
| | `gi.sky` (1.5) | the sky term's strength, on texels and surfels | yes |
| | `gi.bounces` (3, at most 8), `gi.bounce.gain` (1) | bounce passes a burst; the bounce colour's scale, held under 0.95 | yes |
| | `gi.lamps` (3), `gi.glow` (2.5) | placed lights' and glowing materials' strength | yes |
| | `gi.water` (1) | the sun's glint and the sky's mirror image that water sends to its surroundings, under Evolved too ([live-bounce.md](live-bounce.md), "Water") | yes |
| | `gi.fill` (1), `gi.floor` (0.03) | the fill emitter's share; the floor, `gi.floor * tint` | yes |
| | `gi.view` (0) | one term alone: 1 sky, 2 bounce, 3 lamps, 4 fill, 5 exposure (`key * auto`) as grey | yes |
| Exposure | `gi.exposure` (1), `gi.exposure.auto` (1), `gi.shoulder` (0.8; 0 none) | "Staying bright" | yes |
| Sky | `sky.authored` (0.6), `sky.cloud` (0.5), `sky.repaint` (0.5) | painted against model; cloud dimming; how far the painted sky's colour follows the model as the sun moves | yes (`sky.repaint` in the sky tint, "Day and night") |
| Atmosphere | `atmo.rayleigh` (1), `atmo.mie` (1), `atmo.albedo` (0.3), `atmo.scale` (0.05 km a world unit) | the model's two scales; ground albedo; distance stretch | yes; `atmo.scale` not fitted |
| | `gi.attached` (1, at most 8) | the attached lights' strength in the solve | yes |
| No bake | `nobake.sun` (0.9, at most 8), `nobake.sky` (1.4, at most 8) | the no-bake path's sun strength and sky term gain ("No bake"); **Guess** | yes |
| Volumetrics | `vol.on` (1), `vol.vr` (0) | the grid under Dynamic; the grid in a two-eye draw | yes |
| | `vol.density` (1, at most 16), `vol.g` (0.7, ±0.95) | the air's density over `DENSITY`; the medium's anisotropy, sun and lamps alike | yes |
| | `vol.height` (40 units, 0 even), `vol.planar` (1, at most 16) | the haze's height scale over the level's floor; the level's planar fog over `PLANAR_DENSITY` | yes |
| | `vol.sun` (1, at most 8), `vol.lamps` (150, at most 256), `vol.sky` (1, at most 4) | the sun's and the sky's light in the air; the chosen lights' over the light they give a wall | yes |
| | `vol.history` (0.1 s, at most 1) | the sun and sky visibility history's time constant; 0 a one-frame capture | yes |
| Haze | `fog.aerial` (0.5) | the aerial haze's share in the grid's apply pass | yes; Halo's fog is not yet scaled by it |
| Day and night | `sun.time` (NaN), `sun.time.speed` (0), `sun.time.real` (0) | the clock hour on the map's world; clock hours a game second; 1 runs at the world's day length ("Day and night") | yes |
| | `moon.on` (1), `moon.strength` (NaN: a planet's 1/70, a ring's planet-shine 1/150), `moon.colour` (1: blue-white 0.62, 0.74, 1; 0 white, 2 twice as blue), `moon.offset` (0 degrees) | the moon as the night's light | yes |
| | `night.floor` (0.03) | the night sky's least light over the authored sky's open-floor luminance, tinted the moon's colour | yes |

`gi.bounce` and `gi.bounce.view` keep their meaning
([live-bounce.md](live-bounce.md), "Switches").

`lighting.state`'s `live_bounce` ([live-bounce.md](live-bounce.md),
"Interfaces") gives the mode (`live` under Dynamic), the `phase`
(`reference`, `burst`, `trickle`, `settled`), the full bounce `passes` run since
the install, the file's `lamps`, `lamp_taps` and `clusters`, and the
`attached` lights in the solve. Its `volumes` gives the last grid's
`grid` size, the `grids` built in the last walk, its `lights`, and
whether it took `history`, the `sun`'s cascades, the `far_map`, the
`aerial` volume and the `cloud_shadow` map, and was a `vr` grid
([agent-api.md](../../../extensions/agent/agent-api.md)). The LUTs' and
the cloud map's last redraw are not in it.

## Slices

Three slices, one lane each, in order. Every slice ends with a lab sheet of
close-ups in three columns: Retail, Evolved, Dynamic with
the slice, at the authored sun and turned 90 degrees, with `profile.gpu` at
4K. The sheets' pinned cameras: Coagulation under base A's ramp, the cliff
foot in shade, base A's corridor and lower floor, the field; 05a's landing
zone; a 03a street and interior.

| | Slice | Builds | Close-ups on the sheet | Passes when |
|---:|---|---|---|---|
| 1 | Bright Dynamic (built) | sky visibility in `.h2lb` v3; `E_sky` and `D_sky` from each cluster's fitted sky as a flat dome; lamp taps and footprints, lightmaps-only lights too; glow materials of the BSP as emitters at their fitted scale; the fill as an emitter; burst and trickle with `gi.bounces` and `gi.bounce.gain`; the baked key, auto exposure, the shoulder, the floor; the dials; `ambient` no longer read under Dynamic | ramp shade, cliff foot, base A's corridor, a 03a interior; the cliff under a turned sun at frames 1, 3 and settled; each camera at `sun.time` 0.1, 0.3, 0.5 | shade is sky-blue, not black; the corridor reads as Retail's and `gi.lamps 0` darkens its pools and their bounce only; frame 3 within 5% of settled; each cluster's mean within 10% of Retail at the authored sun; nothing clips flat |
| 2 | Atmosphere (built) | the three LUTs, sky SH, `tint` and `sky.authored`, `k'`; `E_sky` through the bent cone, then with quadratic sky SH; the cloud shadow map (ground shadows in `xps_sun_lit`, surfels and sky cover read it); aerial haze in the grid, `atmo.scale`'s fit, the fog blend and live fog colour; sky repaint; live bump vectors; glow's live function values and the lamps' live colour and state; pages in view first, `gi: "converged"` captures, objects on the live texel; the `sky-light` item and Save | a sun sweep strip; shade colour at noon and dusk; Coagulation's field and Delta Halo's lake from above; Coagulation end to end; Delta Halo's far shore; a bumped wall under a turned sun | at the authored sun slice 2 equals slice 1 within 2/255; cloud shadows drift with the wind and match the clouds overhead; far cliffs take the sky's colour; with `fog.aerial` 0 the fog is retail's |
| 3 | Volumetrics (built) | the froxel grid's sun shafts and apply pass; lamp volumes; attached lights into the solve (cubes); the VR grid and its numbers | 05a's forest; base A's doorway into the sun; under a cloud gap; a dark corridor with the flashlight; a plasma shot past a wall | beams in true depth with the sun off screen, no bands at 64 slices; the cone is visible in the air; the wall lights and goes dark ticks later |

Slice 1 needs no clouds and no new pass; it is the "too dark" fix. Slice
3 owns the froxel grid; slice 2 adds its aerial haze and cloud shadows
through the two seams in "Haze and shafts", fed from its own. Slice 2's cloud shadow map
and slice 3's shafts are the god-rays lane. Glowing and lit objects as
dynamic lights are [vibey-lighting-lights.md](vibey-lighting-lights.md)'s;
of those, the attached ones (at most four) light the solve too.

## Rules and limits

**Cost targets** (M1 Max, 3840 x 2160, flat; taps priced at half the base
M3's 0.09 ms a million, a **Guess**, [notes/live-gi-technique.md](../notes/live-gi-technique.md)):

| Stage | Work | Target, ms |
|---|---|---:|
| Sky light, lamps, fill on pixels | inside the page: no per-pixel work | 0 |
| Solve, burst frame | 150,000 surfels relit, 7 M links read, the pages in view received | 0.5 to 1.0 |
| Solve, trickle frame | a quarter of that | 0.15 to 0.3 |
| Solve, settled | nothing | 0 |
| Atmosphere LUTs, sky SH | the sky-view on a sun change; the other two on an atmosphere change | 0.05 to 0.1, else 0 |
| Cloud shadow map | an eighth of 1024 x 1024, 12 steps | 0.1 to 0.2 |
| Froxels: inject and integrate | 0.92 M froxels, about 6 taps each | 0.4 to 0.6 |
| Froxels: apply | 8.3 M pixels, one 3D fetch and a blend | 0.6 to 0.9 |
| Exposure meter | one reduce over the surfels | under 0.05 |
| **All, sun and clouds moving** | | **under 3.0** |
| **All, sun still, Clouds Off** | the apply pass and the grid | **under 1.6** |

**Memory**, a BSP at the caps (150,000 surfels, 500,000 receivers) on top
of version 2's `.h2lb` and pages:

| What | Bytes |
|---|---:|
| Sky visibility, fill, glow (texels and surfels) | 4.9 MB |
| Lamp taps (mean 2 a lit texel, a quarter of texels lit, **Guess**) | 1 MB |
| LUTs and sky SH | 0.5 MB |
| Froxel grid, three volumes (two in-scatter for the history, one integrated) | 22 MB a game view flat; one grid for both eyes in VR (about 37 MB at 150 rows) |
| Cloud shadow map | 2 MB |
| Four depth cubes, 128 texels, `Depth32Float` | 1.6 MB |
| Radiance readback | 0.6 MB |

- A BSP with no `.h2lb` version 5 (none, or an older one, refused) draws
  the live sky term under Dynamic ("Before the bounce exists"), named once
  in the log.
- Mirrors and the live environment probe draw the world under Retail's
  light while Dynamic is drawn: the sun's block holds the view's rows, not
  the reflection's (`native_world_glue`'s mirror stage).
- A converted Halo 3 level keeps its own (or our baked) SH bundle under
  Dynamic: its world is the Halo 3 family's (`h3_render::bundles`), which
  has no sky term yet.
- Moving geometry neither blocks nor reflects the bounce, as in live-gi.md.
- Under Retail nothing here runs. Under Evolved the solve runs in the
  `Drawn` mode, sun only ([live-bounce.md](live-bounce.md)); the sky,
  emitters, key, auto and exposure are Dynamic's alone.
- Slice 1's and 2's limits: one mip of live ambient (Evolved's too); glow
  at its fitted strength (no animation); the lamps' live colour and state
  only through `set_lamps_live`, which nothing calls yet; auto exposure
  over the whole BSP, not eased; no portal low-pass on the key; exposure on
  the world's arm only, not on objects; objects' live ambient a few frames
  late; Halo's fog not yet scaled by `1 - fog.aerial`.
- Slice 3's limits: the aerial volume is drawn for the sun frame's camera,
  so a second view or eye reads the first's; the grid's air has no local
  fog volumes beyond the view's own fog plane, no wind noise); transparents
  take no haze; the attached lights are the first game view's only;
  `DENSITY`, `PLANAR_DENSITY`, `PHASE_FLOOR` and `vol.height`'s 40 units are
  guesses for the lab sheet to tune. A lamp's volume is as bright as the
  light it gives a wall times the air's density, which is faint in the
  default haze: `vol.lamps` (up to 256) is the dial that brings beams up.
- `sim.hashes` are equal across the row: the solve reads the scene and
  writes pixels.
- The solve, the meter and the grid hold no random number and no clock:
  the grid's jitter steps with its build count.

## Risks

| Risk | Sign | Answer |
|---|---|---|
| The disc's emitters explain 60% of the lightmap (03a: 61.8%, [note](../notes/2026-12-05-gi-checkpoint-03a.md)), so interiors rest on the fill | slice 1's interiors dim with `gi.fill 0` | the fill stays an emitter; the report names each cluster's share |
| Linear SH visibility is blunt: a slot of sky reads as a dim wide cone | soft light under ledges where Retail has a gradient | the cone read with quadratic sky SH (slice 2), no re-bake |
| The palette drifts from Halo's as the model takes over | a sheet reads "generic blue" | `sky.authored`; the key; the authored sun is always retail's colours |
| The visibility history | sun shafts that smear behind a fast turn; a moving object's shaft shadow lags | history on visibility only, reprojected through last frame's grid camera, none at a cut; `vol.history` (seconds) lower, or 0 for a capture |
| Lamps lit fresh every frame | a lamp cone's edge shimmers with no TAA | blue-noise jitter over the whole froxel, four samples on a history miss |
| 8-bit targets band a faint haze | steps in a dusk sky's haze | triangular blue-noise dither in the apply pass |
| The painted sun glow stays where it was painted | a turned sun and a glow that disagree | `sky.repaint` dims it; the clouds item's sun is already the live one |
| Clouds keep the solve in trickle for ever | 0.3 ms that never ends | cloud change under a threshold skips the relight |
| Objects trail the world by the readback | a Spartan lit a few frames late at a cut | a cut waits for the readback, as the reference phase does today |
| Auto exposure pumps | brightness breathing as the view turns | the meter is per cluster set, not per pixel; narrow range; off by one dial |
| VR cost | the apply pass twice | one grid for both eyes; off until measured |

## Not verified

- Every cost and size. Each slice's lab sheet measures its own.
- That the fitted sky colour per sky is right for every cluster that
  borrows it (live-gi.md, risk 7).
- That 32 sky senders give a bent direction smooth enough across a chart.
- That the retail fog's density and opaque distance give a usable
  `atmo.scale` on every map with a sky.
- That the chosen lights can be drawn with diffuse off without a second
  program set.
- That a 2048 x 2048 solve sun map and the cascades agree at shaft edges.
- Slice 3 has not been compiled, run or seen: its WGSL is checked by
  naga in its tests only, and the auto-layout bindings, the apply blend,
  the reprojection, the tile early out, the column-a-thread froxel pass's
  occupancy (14,400 threads at 16:9), the roof map, the planar fog's sign
  and the VR grid are unchecked on a GPU.

## Sources

Read 2026-12-07, all public, nothing copied.

- Hillaire, "A Scalable and Production Ready Sky and Atmosphere Rendering
  Technique", EGSR 2020 (the three LUTs, the aerial perspective volume):
  <https://sebh.github.io/publications/egsr2020.pdf>, code
  <https://github.com/sebh/UnrealEngineSkyAtmosphere>
- Bruneton and Neyret, "Precomputed Atmospheric Scattering", EGSR 2008:
  <https://inria.hal.science/inria-00288758>,
  <https://ebruneton.github.io/precomputed_atmospheric_scattering/>
- Epic, the Sky Atmosphere component (tinting a physical sky by art
  direction): <https://dev.epicgames.com/documentation/en-us/unreal-engine/sky-atmosphere-component-in-unreal-engine>
- Wronski, "Volumetric Fog", SIGGRAPH 2014 (the froxel grid):
  <https://bartwronski.com/wp-content/uploads/2014/08/bwronski_volumetric_fog_siggraph2014.pdf>
- Hillaire, "Physically Based and Unified Volumetric Rendering in
  Frostbite", SIGGRAPH 2015 (lights and fog in one grid):
  <https://www.slideshare.net/slideshow/physically-based-and-unified-volumetric-rendering-in-frostbite/51840934>
- Hillaire, "Physically Based Sky, Atmosphere and Cloud Rendering in
  Frostbite", SIGGRAPH 2016 (cloud shadows, sky light under cloud):
  <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/s2016-pbs-frostbite-sky-clouds-new.pdf>
- Schneider, "The Real-time Volumetric Cloudscapes of Horizon Zero Dawn":
  <https://www.guerrilla-games.com/read/the-real-time-volumetric-cloudscapes-of-horizon-zero-dawn>
- Mitchell, "Volumetric Light Scattering as a Post-Process", GPU Gems 3
  (today's `fs_shafts`): <https://developer.nvidia.com/gpugems/gpugems3/part-ii-light-and-shadows/chapter-13-volumetric-light-scattering-post-process>
- Ramamoorthi and Hanrahan, "An Efficient Representation for Irradiance
  Environment Maps", 2001 (sky light as SH): <https://cseweb.ucsd.edu/~ravir/papers/envmap/>
- Sloan, "Stupid Spherical Harmonics Tricks", 2008 (SH products, cones):
  <https://www.ppsloan.org/publications/StupidSH36.pdf>
- Jimenez and others, "Practical Real-Time Strategies for Accurate
  Indirect Occlusion", 2016 (bent normals and cones):
  <https://www.activision.com/cdn/research/Practical_Real_Time_Strategies_for_Accurate_Indirect_Occlusion_NEW%20VERSION_COLOR.pdf>
- Stachowiak, "Global Illumination Based on Surfels", SIGGRAPH 2021:
  <https://www.ea.com/seed/news/siggraph21-global-illumination-surfels>
- Lagarde and de Rousiers, "Moving Frostbite to Physically Based
  Rendering" (exposure, metering):
  <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/course-notes-moving-frostbite-to-pbr-v2.pdf>
- Hable, "Filmic Tonemapping Operators":
  <http://filmicworlds.com/blog/filmic-tonemapping-operators/>; Narkowicz,
  "ACES Filmic Tone Mapping Curve":
  <https://knarkowicz.wordpress.com/2016/01/06/aces-filmic-tone-mapping-curve/>

## Related

[live-bounce.md](live-bounce.md) (the surfels, links, gathers and passes
this extends), [live-gi.md](live-gi.md) (the transport, the fit, the fill,
G2 to G5), [lighting-tiers.md](lighting-tiers.md) ("Dynamic": rows 3, 7
and 10), [gpu-lightmaps.md](gpu-lightmaps.md) ("Units"),
[dynamic-lighting.md](dynamic-lighting.md),
[clouds.md](../post/clouds.md) ("The shafts", the sky cube),
[glamour.md](../post/glamour.md),
[native-water-fog.md](../world/native-water-fog.md),
[light-lens.md](../../../apps/studio/light-lens.md).
