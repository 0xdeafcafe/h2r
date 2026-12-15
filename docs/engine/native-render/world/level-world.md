# The game's world with no guest

Status: Partly built. The world's layer 3, a custom map's lightmap bundle, the no-bake path and the structure's cutout casters are one path for the game and Studio; the Halo 1 and Halo 3 looks, the shader levels past the first, the objects as scene instances and the GPU cull stay the game's alone.
Code: `crates/engine/native-render/src/level_world.rs` (`Layer3Compiler::compile`, `sky_sun`, `Baked`, `install_light`, `GameWorld::read`, `GameWorld::upload`, `GameWorldDraw::encoded`, `sun_frame`, `encoded_world`), `crates/engine/native-render/src/cutouts.rs` (`world_cutouts`, `pass_cutout`), `crates/engine/level-light/src/relight.rs` (`level_bake`, `MapOrigin`), `crates/runtime/vfs/src/lib.rs` (`Vfs::is_custom_map`). Callers: `crates/extensions/game-render/src/native_world_glue.rs` (`material_programs`, `load_ready`, `WorldPass::record`, `WorldPass::sun_frame`), `crates/tools/scenario-edit/src/native_view.rs` (`NativeLoad::read`, `NativeLoad::take_bake`, `NativeWorld::new`, `NativeWorld::from_game`, `record_phase`), `crates/tools/scenario-edit/src/session.rs` (`Session::retake_bakes`). Tests: `crates/engine/level-frame/tests/studio_game_parity.rs`; the disc test `scenario_edit::native_view::tests::disc_ascension_draws_layer_1_and_binds_its_layer_3_consumers`.
Switch: none.

The world's layer 3 as the game builds and draws it, read from the map file
alone, so a host with no game (Studio's World view) draws the game's
picture, not a look of its own. It sits between the map's shader tags and
`GpuWorld`'s material programs. The rule that must hold: for one level,
camera and look, Studio's view and the game's world stage give the same
pixels.

## How it works

```text
 map file ── load::load_world ──> World, shaders, per-vertex placements
                │
                v
 GameWorld::read            Layer3Materials::group, then each material at level 0
                │           Layer3Compiler::compile under program::bundle_scope
                │           (the lit pass with the lightmap arm), part_fit, keep_draws
                │           sky_sun: the sun the level's sky names (no-bake path)
                │           cutouts::world_cutouts: the structure's alpha-tested casters
                v
 level_bake                 a custom BSP's state hash and newest bundle of it
                │           (.h2lm) -> Baked; a retail BSP loads none
                v
 GameWorld::upload          ProgramSet::with_layered, install_light:
                │             a bundle binds (first sun), else install_sky
                │           GpuWorld::with_programs, attach_sun (cutouts only with no bundle)
                v
 GameWorldDraw::encoded     select_unculled, animate, prepare, selection_draws_bound
                            under the Lighting row, sun_frame, world_commands
```

| Piece | The game | Studio's World view |
|---|---|---|
| A material's program | `material_programs` calls `Layer3Compiler::compile` for each H2 material and level | `GameWorld::read` calls it at level 0 |
| [Cluster lighting](../lighting/dynamic-cluster-light.md) | `native_cluster_glue::install` selects the game's source and publishes the records | `GameWorld::read` uses the same `level_world::clusters::read` for bounds, sky and placed lights. Upload supplies the bound sun and installs the records |
| The sky's sun | `level_world::sky_sun` in `load_ready` | the same, in `GameWorld::read` |
| The bake | `relight::level_bake` in `load_ready` (data root, store checkout) | `NativeLoad::take_bake` with the same roots (`session::BakeRoots`); a finished background bake calls `Session::retake_bakes` and the view uploads again |
| Upload | `ProgramSet`, the families, the relight, `install_light`, `attach_sun` | `GameWorld::upload`: `ProgramSet`, `install_light`, `attach_sun`; cutout casters when no bundle binds, as the game |
| The sun each frame | `WorldPass::sun_frame` (the view's lights, the casters) around `level_world::sun_frame`; its writes join the packets' | `level_world::sun_frame` with no casters or lights; `GameWorldDraw::encoded` puts its writes with the packets' the same way |
| The pass | `encoded_world` with the GPU cull's early and late packets | `world_commands` with every selected part, no cull |

Studio's `NativeWorld` in the Game mode is the upload; its later layers
(1, 5, 7, 8, 15, 20) are set on the same `GpuWorld`, as the game's layers
glue sets them. Layer 1 draws into Studio's own accumulation target, which
the world's texture-accumulating programs sample. The level frame
(`level-frame`) runs the stages in the game's slots, so the graph's sun,
clouds, shadows and post are the game's.

## Our bake

`Vfs::is_custom_map` identifies a Studio map by its mounted slot, even
when the map includes a lightmap tag. The game and Studio both pass this
origin to `level_light::relight::level_bake`. For a custom map,
`lightmap_state::expected_state` selects the [bundle](../lighting/gpu-lightmaps.md)
through `load_bundle`. Shipped maps skip that lookup.

`install_light` binds a bundle with its first sun, or,
with none bound, the sky groups and the sky's sun. The structure's cutout
casters (`cutouts::world_cutouts`) go to the cascades only on the no-bake
path; a bundle's sun is baked with solid casters, so the game and Studio both
give solid ones with a bundle.

## Rules and limits

- One compile: a material's layer-3 program is `Layer3Compiler::compile`'s
  in both hosts. Studio has no layer-3 look of its own. Its Flat and
  Lightmap only looks are the game's debug modes `flat` and `lightmap`:
  the same upload (`level_world::upload_with_debug_maps`, which keeps the
  fixed pass's base maps beside the programs,
  `GpuWorld::with_programs_and_debug_maps`) drawn by the fixed debug pass
  (`level_world::encode_debug`, `world.wgsl`). A world none of whose
  materials compile (an invented level with no templates) draws nothing
  in the Game look; `NativeWorld::gap` (`NativeLoad::render_gap` for
  `view.stats`) names it.
- What a host with no game refuses, by cause, in the BSP's
  `parts_refused` (`layer 3: ...`): a material whose pass does not compile,
  a part its program does not take, a batch that cannot take the sky term.
- One material that cannot draw leaves out its own parts, never the
  world. `GameWorldDraw::encoded` asks `GpuWorld::unready_materials` for
  the selected materials with no program in the `ProgramSet` (why its
  upload failed: `ProgramSet::dropped`, the stage image that did not load
  or the shader module) or whose pipeline the device refuses, drops their
  parts (`GpuWorld::without_materials`), logs each once as a gap and
  draws the rest. Studio counts each as `layer 3: material M draws nothing
  (why)` with its part count. `layer 3: the game's world draws nothing
  (why)` is left for a selection nothing of which can draw (`why` names
  the material: `material M's pipeline: ...`) or a refusal past the
  pipelines (a batch's binding, the texaccum target, a part's vertex
  binding).
- One `StageDecoder` serves the cutouts and the programs, each with its own
  image map: an expansion of a palettized image made into one map is made
  again into the other (`StageDecoder::take`). `GameWorld::read` reads the
  cutouts first, so without that the programs' stage found the expansion
  recorded and no image, and the material had no program.
- A bundle that does not bind, or a BSP whose lightmap pages are unread,
  draws the no-bake path and names why in `parts_refused` (`our bake is
  refused, the no-bake path draws (...)`); `view.stats` gives each BSP's
  `bake` (`source`, `why`, `state`).
- Studio reads layer 3 at map load only into `GameWorld`; the translated
  layer-3 set (`NativeLayers::layer3`) is read when the Shader tab or a
  scene read asks for it (`read_for_scene(.., with_layer3)`).
- The view's object casters: `GameWorldDraw::casters` (the scene's, by
  `Stage::set_casters`, and their models' map epoch) go into the sun
  frame's cascades (`sun_world::caster_meshes`), in the game and in Studio
  (`NativeWorld::set_casters`, from the level frame's `LevelLayer::set_casters`).
- Not shared yet: the Halo 1 and Halo 3 families (game crates), shader
  levels 1 to 7, local lights,
  decals, decorators and water through the game's stages, the GPU cull and
  occlusion, the mirrors and stereo.

## Parity

`studio_game_parity.rs` draws an invented floor through the game's world
stage (`GameWorldDraw::encoded` on the graph's attachments) and through
Studio's `NativeWorld` (`record_worlds` in the level frame's world stage) at
one camera and look, and asserts that at most one pixel in a thousand
differs.

| Test | What it holds |
|---|---|
| `studios_view_draws_the_games_picture_of_the_level` | an unlit invented floor, game and Studio within 1/1000 |
| `a_lightmapped_floor_is_the_games_under_retail_and_our_bake` | a floor whose program has the lightmap stage: under Retail the page's colour; under Dynamic at the authored daylight the page's share (`dynamic.detail`, [dynamic-cluster-light.md](../lighting/dynamic-cluster-light.md)), and with that share at 0 the sky light, each the same with two different baked ambient colours. Game and Studio agree within 1/1000 |
| `dynamic_follows_the_sun_with_the_cascades_shadow` | Dynamic on the no-bake path (a sky sun, no bundle) with a roof over the floor and `dynamic.detail` at 0 (the invented page carries no shade of the roof): a high sun shadows the floor under the roof, a low one from the side does not; game and Studio within 1/1000 at both |
| `the_3d_sky_draws_its_planet_and_the_planet_hides_the_sun` | the 3D sky's bodies in force (`day_cycle::set_sky_3d`, `sky_bodies::set_bodies`): the sky stage draws them over the sky, and a sun behind the planet lights the floor less than the same sun under the original sky |
| `the_sky_models_pixels_survive_dynamic` | Studio's sky stage (`Pass::Sky`, after lights) with an invented red box sky under Dynamic: the top of the frame stays the sky's, the floor stays the floor |

Not covered: an object casting a shadow, since objects are not scene
instances in Studio. The disc test checks that Ascension's world compiles
its accumulation consumers and draws.

The sun frame's writes (`SunFrame::writes`: the sun block the programs
read, the cascades' rows, the no-bake sky gain, the sky term, the cluster
constants and the atmosphere) go with the world's packets' writes, ahead of
the pass, in both hosts. `SunFrame::record` draws the cascades and does
not write them: a draw that drops them leaves the block as made, with no
sun, no shadow and one picture at every hour.

The tests share the renderer's process state (`sun_live`, the sky choice
and its bodies), so each takes `one_look` and they draw one at a time.

## Not verified

The tests were written in a lane that could not run them. Not shown by a
run: Studio's picture of a retail map beside the game's at one camera (the
agent calls are in [frame.md](../../../apps/studio/frame.md), "One World"),
the cost of the game's world in Studio's frame, and the sky on coagulation.

## Related

[native-world.md](native-world.md), [native-world-materials.md](native-world-materials.md),
[dynamic-live-gi.md](../lighting/dynamic-live-gi.md) ("No bake"),
[frame.md](../../../apps/studio/frame.md) ("One World"),
[the level frame spike](../notes/2026-12-07-level-frame-spike.md).
