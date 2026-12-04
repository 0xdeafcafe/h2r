# Native shader gels

Status: Built. The native light stage draws a light's shader gel into target 13 before its passes sample it.
Code: `crates/extensions/game-render/src/native_gels_glue.rs`, `native_gels_scene.rs`, `crates/rewrites/native-render/src/gels.rs`. Tests: `gels::tests` in `native-render` and `native_gels_glue::tests` in `game`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

## The gel from the scene

At map load, `native_gels_scene::load` reads each light definition's gel shader, compiles supported template layer-1 passes and decodes their map bitmaps. `native_lights_glue::scene` places the gel operation before the light's layer draws. `GelPass` records the supported full-target strip into target 13 level 0; the following light passes sample that level. A shader or pass the loader cannot translate gives the light a named refusal.

The current code is in `crates/extensions/game-render/src/native_gels_scene.rs`, `native_lights_glue/scene.rs` and `crates/rewrites/native-render/src/gels.rs`.
