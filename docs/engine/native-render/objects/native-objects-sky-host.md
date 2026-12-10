# The sky model with no guest

Status: Built. Halo 3 skies' family parts are not drawn with no game.
Code: `crates/extensions/game-render/src/native_objects_glue/host.rs` (`HostSky`), `crates/engine/scene-extract/src/layout/sky_rows.rs` (`TagPose`, `SkyConstants`), `crates/engine/level-frame/src/lib.rs` (`SceneLayer`). Tests: `sky_rows::tests`, `level_frame::tests`, `crates/apps/studio/src/viewport/level.rs` (`tests`).
Switch: none.

A host with no game (Studio's own drawing) draws the sky model with the walk's
own code: `native_objects_glue::host::HostSky` loads the scenario's first
`sky `'s render model through the walk's loader (`sky::load`), and plans it
through the walk's planner (`sky::plan`) into the objects' late run
(`ObjectsPass`, `ViewSlot::Late`). Only the rows change source: the guest's
sky (`sky_rows::rows_of`) or the tags (`sky_rows::TagPose::rows`).

```text
 game walk:   guest sky, rest pose, globals --rows_of--+
                                                        +--> sky::plan --> ObjectsPass (late)
 host:        sky tag, mode nodes, executable --TagPose-+
```

| Input | Guest (`rows_of`) | Tags and executable (`TagPose`, `SkyConstants`) |
|---|---|---|
| sky's scale, camera share, turn | `sky +0x14`, `+0x18`, `+0x80` | the same words of the `sky ` tag |
| elevation, up, node offset | `0x0045dbe0`, `[0x004687b0]`, `[0x004687a4]` | the same addresses in `default.xbe` (`SkyConstants::read`) |
| inputs' defaults | `[0x004686d4] + 4`, `[0x00468710]` in memory | the same reads over `default.xbe` (`object_lighting::defaults_from_image`) |
| rest pose | `0x0003ea60`'s matrices at `0x004c5040` | the inverse of each node's inverse bind (`mode` node `+0x28`): the pose it undoes |
| blend rows | the level-4 group (`mode +0x34`, `+0x3c`) | `RenderModelGeometry::blend_group(4)` |
| rigid node, node map | `section +0x2c`, the loaded section's map | `ModeSection::rigid_node`, the section's raw block |
| stream formats | `0x0043f408` in memory | the same table in `default.xbe` |

The planner keeps the parts the 3D sky's bodies were read from out of the
frame and for the bodies' paint, which the frame graph draws them into
through their own shaders, the load reads each part's body, and the planner
fades the painted cloud
layers, as in the game. A Halo 3 sky's family parts are a named gap there
(`HostSky::gaps`). `level_frame::SceneLayer` is the seam: it fills the
frame's scene before it is sealed and returns the stage, so the frame graph
hands it the sealed rows (`Stage::set_model_rows`) as it does the game's.
The sky's pipelines are visible from the frame after they compile
(`gfx::compile::Pending::previous_frame`), on the frame clock the game's
Swap ticks; with no game, `LevelFrame::build` ticks it once a sealed frame
(`timeline::frame`). `HostSky::stage` answers `HostStage::Warming` until
then: Studio keeps drawing until they have, and `view.snapshot` draws up to
`viewport::level::WARM_FRAMES` frames first.

The layer pass carries the inputs' defaults as the walk's does
(`layer_inputs::read` reads them from memory): the host's come from the
executable (`object_lighting::defaults_from_image`, Studio's
`Session::object_defaults`). Without them every pass refuses
(`LayerPlanRefusal::Defaults`).

Tests: `sky_rows::tests::the_tag_sky_makes_the_guests_rows`, `level_frame::tests::a_scene_layers_stage_draws_after_its_slots_layers_with_its_rows_sealed`,
Studio's `viewport::level::tests::the_coagulation_sky_model_draws_over_the_frames_sky`
(ignored; needs the disc).

## Not verified

- That the rest pose `0x0003ea60` makes equals the inverse of every node's inverse bind on every retail sky (it holds for a model at its own default pose).
