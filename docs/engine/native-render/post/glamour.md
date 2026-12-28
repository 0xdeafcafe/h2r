# Glamour: bloom, sun glare, shape and a mild sharpen

Status: built; the passes are not yet measured on the lab Mac, the cost below is an estimate.
Code: `crates/engine/native-render/src/glamour.rs` (`Glamour`, `Look`, `Params`, `Lens`, `sun_uv`, `cavity`, `cavity_tap`, `cavity_shade`, `shadow_strength`, `contact_strength`), `glamour.wgsl` (`cavity`, `fs_bright`, `fs_composite`), `frame_graph.rs` (`walk_with`, `graph_stages`, `Walk::glamour`), `frame_graph/shadows.rs` (`sun_caster`), `frame_graph/contact.rs` (`plan`), `contact_ao.rs` (`ContactView::strength`), `frame_graph/targets.rs` (`Targets::glamour`), `options.rs` (`Glamour`), `gpu.rs` (`GpuWorld::sun_frame` notes the sun and boosts its block), `sun_world.rs` (`SunBlock::boosted`), `frame_graph/reflections.rs` (`plan`, `glass_march`), `frame_graph/targets.rs` (`Targets::glass_view`); `crates/formats/shaders/src/psh/wgsl.rs` (`SUN_WGSL`, `xps_sun_boost`, `xps_sun_receive`) and `psh/ssr.rs` (`March::glass`, `xps_ssr_fresnel`); `crates/extensions/game-core/src/graphics_options.rs` (`GLAMOUR`), `content/ui/settings/graphics.yaml`. Tests: `glamour::tests` (the cavity, shadow and contact maths: `a_plane_has_no_cavity_however_steep`, `a_crease_darkens_a_ridge_lifts_and_a_silhouette_is_dropped`, `the_tap_fades_out_with_distance_and_is_capped_near`, `glamour_deepens_object_shadows_within_the_cap_and_off_is_retail`), `frame_graph::shadows::tests::glamour_deepens_a_casters_strength_and_off_keeps_retails`, `options::tests`, `sun_world::tests` (`the_boost_rides_...`), `reflections::tests` (`glamour_plans_a_view_only_stage_without_the_march`), shaders `ssr`/`sun` tests, `graphics_options::tests`, `setting_defs::tests::every_graphics_row_defaults_to_retail`, `setting_feed::tests`.
Switch: `H2_GLAMOUR`; the glare and the sharpen have rows of their own, `H2_SUN_GLARE` and `H2_SHARPEN` (see [switches.md](../../../runtime/switches.md)).

Glamour is a post layer over the scene's colour that makes the game read brighter, richer and more solid in a headset, where retail's 8-bit, low-contrast frame looks dull and flat. It is an enhancement over retail: the Graphics page's Glamour row (`graphics.glamour`, Off or On) turns it on, it defaults to On, and Off draws the retail look. It reads and writes pixels only, so `render.scene`'s hash and the simulation do not move with it ([graphics-options.md](graphics-options.md)).

## Where it runs

Beside Edge anti-aliasing: after the last game view's last op and its graph stages, before the HUD and the UI (`walk_with`, `grade_after`). Edge runs first when both are on, so the bloom reads smoothed edges; the cloud layer ([clouds.md](clouds.md)) runs before both, so its bright tops bloom. A stereo draw walks the frame once per eye ([`immersive::walk_eyes`](../../../extensions/game/vr-head-look.md)); each eye has its own `Targets` and so its own copy and bloom textures, and its own camera for the sun's place on screen.

## What it draws

| Pass | Target | What it does |
|---|---|---|
| bright | 1/4 size, `Rgba16Float` | four bilinear taps over a 4 by 4 footprint, the highlight above `Look::threshold` (soft knee) kept |
| blur h, blur v | 1/4 size | nine-tap gaussian in five bilinear taps |
| down | 1/16 size | four bilinear taps of the 1/4 level |
| blur h, blur v | 1/16 size | the same gaussian: the wide glow |
| composite | the scene's colour | smoothed scene or scene copy times the cavity (the 1/4 level's alpha), plus both levels at `near_gain` and `far_gain`, the sun glare, the highlight shoulder, a blend towards a smoothstep S curve (`contrast`), saturation about luma and, when the Sharpen row is on, a luma-only sharpen held within the neighbourhood's darkest and brightest luma (`sharpen_luma`), so a rim pixel is not pushed darker |

Unless contact runs early, the bright pass writes the cavity ("Depth and contact") into the 1/4 level's alpha, and the level's two blurs smooth it with the bloom. The grade uses seven passes. Early contact adds four passes on the same targets. The grade writes one full-size composite.

When Edge runs immediately before Glamour, its full-resolution output
feeds both the bright pass and the composite directly. Otherwise Glamour
copies the scene once to keep its input separate from its render target.

| Part | Behaviour | Code |
|---|---|---|
| Bloom | highlights (sky, glass glints, bright lamps and the sun's disc) bleed a soft glow; mid tones add nothing | `glamour.wgsl`, `bright`, `fs_composite` |
| Sun glare | a warm halo and core at the sun's screen position, only when the on-screen centre passes the sky depth test. Wide bloom scales its brightness. Missing depth disables the halo. Its own Graphics row (Sun Glare, `graphics.sun_glare`): off sets the gain to 0 (`Look::with`) | `fs_composite`, `glamour::sun_uv` |
| Shoulder | colour is unchanged below `Look::shoulder` and rolled off above it, so the added light never clips to flat white | `fs_composite` |
| Grade | contrast 0 and saturation 1.0: the colours stay retail's; `glamour::grade` is the shoulder, contrast and saturation on the CPU, tested to leave a grey ramp under the shoulder unchanged | `Look::GLAMOUR`, `glamour::tests::the_grade_is_retails_below_the_shoulder` |
| Sharpen | the pixel's luma less its four neighbours' mean, clamped to 0.12 and times `Look::SHARPEN` (0.35), added to every channel, so chroma is untouched. Its own Graphics row (Sharpen, `graphics.sharpen`) | `fs_composite`, `Params::lens` (`w`) |

The sun's direction is the world's own, the sky tag's through the live override (`sun_live`), noted by `GpuWorld::note_sun` (`world_sun::note_world_sun`, which `glamour` re-exports) when the world stage records its frame under every Lighting value (`GpuWorld::sun_frame` under Dynamic) and cleared at the start of each walk; `sun_uv` projects it through the view's clip rows (`c[0]`, `c[1]`, `c[3]`, as `SunBlock::new` reads them), so each eye places it from its own camera. With no sun bake there is no glare, only bloom, shoulder and grade; the Lighting row does not matter.

## Depth and contact

Why retail reads flat, term by term, and what the row does about each:

| Term | Retail, in our renderer | Code path | Glamour On |
|---|---|---|---|
| Ambient occlusion | none at run time: the lightmap holds the level's own, soft and at lightmap density; objects get nothing (Contact is a separate row, Off by default, about 2.5 ms at 4K) | `frame_graph::contact`, `contact_ao.wgsl` | the cavity, everywhere; Contact, when chosen, at `Look::contact` times its strength |
| Contact between objects and the world | none: a body's feet meet the floor with no darkening | (none) | the cavity's crease where a body meets the floor or stands near a wall |
| Object shadows from the sun | the sun tiles, Sharp edge, at the caster's retail strength (the lighting sample's scalar times its fades, often 0.2 to 0.5), so they read faint | `frame_graph::shadows::sun_caster`, `sun_tiles_gpu` (`fs_receive`: `1 - gate * strength * (1 - lit)`) | strength deepened (`shadow_strength`) |
| Object self-shadow, shadows on objects | none: retail projects object shadows on the environment only (native-shadows.md) | `frame_graph::shadows::receiver_parts` | not changed: receiving bodies drew streaks and black bodies; the cavity gives bodies their creases instead |
| Shape: edges and creases of the level and the bodies | only what the base maps and lightmap paint | (none) | the cavity: creases darken, ridges lift |
| Light wrap, specular | the materials' own passes (layers 12, 13), untouched | translated programs | not changed |

| Change | What it does | Value (`Look::GLAMOUR`) | Code |
|---|---|---|---|
| Cavity | in the bright pass, per 1/4 texel: four pairs of depth taps a world radius apart on the screen (`cavity_radius`, through the view's `Lens`: far plane and pixels per world unit). A plane's `1/w` is linear across the screen, so the plane through a pair lies at the harmonic mean of its depths; the surface's gap from it, in tap radii, is the bend. Farther than the plane is a crease (darken by `crease`), nearer a ridge (lift by `ridge`), a dead band of 0.05 radii is flat. A pair that steps more than `cavity_reach` radii in depth, or whose two taps differ by more than `CAVITY_PAIR_STEP` (2) radii, crosses a silhouette and is dropped, so nothing haloes round a body in front of a far wall or the first-person weapon. The tap fades out under 1.5 pixels (far surfaces) and is capped at 64 (near ones); sky is left alone. The level's blurs smooth it, taking a tap only from the centre's own surface (`depth_weight`: stored depth within `EDGE_TOLERANCE`, 3 percent), and the composite upsamples it the same way from the four nearest texels before multiplying the scene's colour by it, before bloom | crease 0.45, ridge 0.12, radius 0.12 world units, reach 1.5 | `glamour::cavity`, `cavity_tap`, `cavity_shade`, `depth_weight`; `glamour.wgsl` `cavity`, `blur`, `cavity_at` |
| Object shadows | a caster's strength `s` becomes `1 - (1 - s)^(1 + shadow)`, at most `shadow_cap`, never under `s`: 0.3 reads as 0.47, 0.5 as 0.71. The edge is already Sharp, so the shadows read crisp and dark, like the stencil look ([pstencil.md](pstencil.md)) | shadow 0.8, cap 0.85 | `glamour::shadow_strength`, `frame_graph::shadows::sun_caster` |
| Contact | the Contact row's strength times `contact` | 1.5 (strength 2.25) | `glamour::contact_strength`, `frame_graph::contact::plan` |

Each quarter texel samples scene depth at its integer centre, four times the texel coordinate plus two, clamped to the last pixel. Both blur directions keep the centre tap unconditionally. Depth rejection applies to neighbours alone, so an isolated surface retains its own shading even when every other tap fails.

Each eye draws the cavity from its own depth and camera, and the shadow tiles are shared by both eyes (one plan per two-eye draw), so both eyes and a flat screen draw the same. Off draws none of it: the strengths are retail's and the cavity is not worked out.

In a full view with blended smoke, `frame_graph::particles::contact_view` schedules contact immediately before the particle stage. Smoke writes colour and keeps the background depth. Applying contact to the finished picture would put the background crease on the smoke even at full opacity. `Glamour::contact` shades the background first, then the normal blend attenuates its contribution as smoke thickens.

The early pass reads the same quarter-resolution depth samples, runs the two depth-aware blurs and multiplies the scene RGB in place. `fs_apply_contact` splits a factor above one between source colour and alpha so the unorm target retains ridge highlights. The RGB-only write preserves scene alpha. The late grade skips contact after this pass and keeps bloom, glare and sharpening after Edge.

Other views keep contact in the final grade. That path shades through glass or other non-depth-writing effects. Split screen uses the last view's lens for every view.

## Cost

Estimate, **S** (verify with `profile.gpu` on the lab Mac: the stage is named `glamour`): about 0.5 ms a frame at 4x, per eye in a headset; most of it is the scene copy and the composite. The cavity adds nine depth loads per 1/4 texel (about 0.6 loads a pixel) and one alpha read in the composite, under 0.1 ms at 4K; the shadow and contact strengths cost nothing. Textures are made at the first frame of a size and reused.

## The sun and the glass

Both boosts are parameters of the translated programs, set by the same row (`graphics.glamour`); Off writes zero and is retail's block and view, bit for bit.

| Boost | Where | Behaviour | Value |
|---|---|---|---|
| Dynamic sun | `SunBlock::light.w` (`SunBlock::boosted`, from `glamour::sun_boost`, noted per walk by `note_enabled`) | `xps_sun_boost`: the world's direct lightmap page `D` in `I + D * S` is scaled by `1 + g` and warmed (green by `1 - 0.1g`, blue by `1 - 0.3g`), so a sun-lit surface is stronger and warmer against its shade. An object's lit pass gets `xps_sun_receive`'s direct share scaled by `1 + g` where lit (`(1 - share) + share * lit * (1 + g) * k`; brightness only, no warmth). The live sun's strength (`sun.scale`, `render.sun` `scale`) is not part of `g`: it rides `SunBlock::split.w` as its own factor on the same terms (`k * (1 + g)`), so it changes the sun's strength and not its warmth. Only where Dynamic lighting runs: no sun bake, no block, no boost | `Look::sun` 0.35 |
| Glass | `March::glass` in the reflection view's `reach.z` | `xps_ssr_fetch` scales the fetched reflection by `1 + glass * F`, `F = 0.25 + 0.75 (1 - cos)^5` (Schlick). `cos` is the surface's angle to the eye from the view ray `i` and the reflection `R` alone, `sqrt((1 - R.i) / 2)`, so no normal is needed | `Look::glass` 1.2 |

The glass class is the passes the Reflections march already marks: a cube reflection fetch (`CUBEMAP`, `DOT_RFLCT_SPEC`, `DOT_RFLCT_SPEC_CONST`, `DOT_STR_CUBE`, projective with a cube bound) compiled in the env-map layer (layer 8, `reflections::LAYER`; `PixelOptions::ssr`, `psh::ssr::reflection_stages`). Glass and visors are drawn there; other env-mapped surfaces of the layer (shiny armour) are the same class, as the translated programs do not name a material.

The boost is on the fetch only, so the pass's own tint, mask and Fresnel combiners still weigh it, and a surface with no cube reflection is untouched.

The view uniform is written by the `reflection_copy` stage.

With Reflections Full it also copies the scene and marches as before; with Glamour On and Reflections below Full the stage is still planned, copies nothing, writes the view with no march steps (`glass_march`) and the frame binds one-texel copies (`Targets::glass_view`). A program in a frame with no view uniform binds the all-zero view, whose boost is 0. Cost: the sun boost is a few multiplies per sun-lit fragment; the glass boost is one Fresnel (a normalise, a square root, a few multiplies) per marked cube fetch, and no extra pass or texture copy. Both run per eye with the eye's own camera.

## What it does not change

The translated programs' other terms (the lightmap's indirect page, fog, local lights) and the materials themselves are untouched; glass glints also bloom because they are bright.

## A map's own contrast and colour

A map may have a contrast and a strength of colour of its own (`sky_light::grade::Grade`: contrast 0 to 0.5, colour 0.5 to 1.3), which take the place of `Look::contrast` and `Look::saturation` (`Look::graded`). A mood sets them ([level-mood.md](../../../apps/studio/level-mood.md)).

| | |
|---|---|
| Saved | `grade` in the map's environment file (`EnvDoc::grade`), put in force at the map load by `sky_light_package`; a map with none goes back to 0 and 1 |
| Live | the `grade.contrast` and `grade.colour` params, in force once both are set and in range |
| Where | Dynamic lighting with Glamour on. Retail lighting is drawn without, and so is an original Xbox |

The defaults are the look's own, so a map that sets none is drawn the same (`a_map_that_sets_no_grade_is_drawn_as_it_was`).

## Tuning

`Look::GLAMOUR` holds every constant (threshold, knee, gains, shoulder, contrast, saturation, glare strength, tint and radius, the sharpen's strength (0 until [`Look::with`] turns it on), the sun and glass boosts, the cavity's crease, ridge, radius and reach, the shadow depth and cap, the contact scale); `glamour::tests::the_look_is_a_mild_grade` bounds them. A look with `crease` and `ridge` at 0 draws no cavity.
