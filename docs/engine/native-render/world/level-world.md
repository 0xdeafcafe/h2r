# The game's world with no guest

Status: Partly built. The world's layer 3 is one path for the game and Studio; the Halo 1 and Halo 3 looks, our lightmap bundle and the live bounce, the shader levels past the first, the cutout casters and the GPU cull stay the game's alone.
Code: `crates/engine/native-render/src/level_world.rs` (`Layer3Compiler::compile`, `sky_sun`, `GameWorld::read`, `GameWorld::upload`, `GameWorldDraw::encoded`, `sun_frame`, `encoded_world`). Callers: `crates/extensions/game-render/src/native_world_glue.rs` (`material_programs`, `load_ready`, `WorldPass::record`, `WorldPass::sun_frame`), `crates/tools/scenario-edit/src/native_view.rs` (`NativeLoad::read`, `NativeWorld::new`, `NativeWorld::from_game`, `record_phase`). Tests: `crates/engine/level-frame/tests/studio_game_parity.rs`; the disc test `scenario_edit::native_view::tests::disc_ascension_draws_layer_1_and_binds_its_layer_3_consumers`.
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
                v
 GameWorld::upload          ProgramSet::with_layered, install_sky(sky_sun),
                │           RoofField published (Dynamic's sky term),
                │           GpuWorld::with_programs, attach_sun
                v
 GameWorldDraw::encoded     select_unculled, animate, prepare, selection_draws_bound
                            under the Lighting row, sun_frame, world_commands
```

| Piece | The game | Studio's World view |
|---|---|---|
| A material's program | `material_programs` calls `Layer3Compiler::compile` for each H2 material and level | `GameWorld::read` calls it at level 0 |
| The sky's sun | `level_world::sky_sun` in `load_ready` | the same, in `GameWorld::read` |
| Upload | `ProgramSet`, the families, the relight, the bundle or `install_sky`, `attach_sun` with cutouts | `GameWorld::upload`: `ProgramSet`, `install_sky`, `attach_sun` with solid casters |
| The sun each frame | `WorldPass::sun_frame` (the view's lights, the casters) around `level_world::sun_frame` | `level_world::sun_frame` with no casters or lights |
| The pass | `encoded_world` with the GPU cull's early and late packets | `world_commands` with every selected part, no cull |

Studio's `NativeWorld` in the Game mode is the upload; its later layers
(1, 5, 7, 8, 15, 20) are set on the same `GpuWorld`, as the game's layers
glue sets them. Layer 1 draws into Studio's own accumulation target, which
the world's texture-accumulating programs sample. The level frame
(`level-frame`) runs the stages in the game's slots, so the graph's sun,
clouds, volumes, shadows and post are the game's.

## Rules and limits

- One compile: a material's layer-3 program is `Layer3Compiler::compile`'s
  in both hosts. Studio has no translated layer-3 base look of its own; the
  base look (`native_view::base_set`) draws only the editor's Flat,
  Lightmap only and Collision values, and the Game value of a world none of
  whose materials compile (an invented level with no templates), named in
  `view.stats` (`base_look.fallback`).
- What a host with no game refuses, by cause, in the BSP's
  `parts_refused` (`layer 3: ...`): a material whose pass does not compile,
  a part its program does not take, a batch that cannot take the sky term.
- Not shared yet: the Halo 1 and Halo 3 families (game crates), our lightmap
  bundle and its live bounce (Studio draws the no-bake path: the sky term
  and the sky's sun), shader levels 1 to 7, the cutout casters
  (`native_objects_glue::pass_cutout`), the objects as scene instances
  (casters, receivers), the GPU cull and occlusion, the mirrors and stereo.

## Parity

`studio_game_parity.rs` draws an invented floor through the game's world
stage (`GameWorldDraw::encoded` on the graph's attachments) and through
Studio's `NativeWorld` (`record_worlds` in the level frame's world stage) at
one camera and look, and asserts that at most one pixel in a thousand
differs; a second test asserts that a sky stage ahead of the world changes
the frame (Studio's painted sky runs inside the graph). The invented program
has no lightmap stage, so the arm's light is not in this test; the disc
test checks that Ascension's world compiles its accumulation consumers and
draws.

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
