# One-frame view audit

Evidence for [render-loop.md](../../engine/render-loop.md), "One frame".

## 2026-11-28 - retail per-view writes against `one_frame`

Read at `d4db21e87` (origin/master) from the 1.0 XBE: `llvm-objdump -d
-M intel` over `.text`, walking the direct calls from `render_views`
`0x0002b5d0` and `render_game_view` `0x0002b790`, and listing every store
to an absolute address or through a register loaded from one. Device
render-state shadows (`0x004b82e8..0x004b8450`, `0x00467010`) and the D3D
section are left out: no D3D. Each address was then looked up in the
Rust tree (`git grep`) for a writer on the `one_frame` view path
(`crates/rewrites/render-bridge/src/one_frame.rs`, `one_frame/*`,
`scene_step::game_record`, the `native_*` stages).

Reproduce: dump `.text` with `llvm-objdump`, then for a function print
its stores and calls, recursing through the calls listed below.

Status: **ok** was already written; **ported** is written by the change
that adds this note; **guest** is a guest compute call the frame makes;
**open** is unwritten, with the reason.

### `render_views` `0x0002b5d0`, per game record

| Address | Retail writer | `one_frame` |
|---|---|---|
| `0x004ba034` frame, `0x004ba04c`, `0x004ba048`, `0x00487b18`, `0x004aeb1c`, `0x004aeb28`, `0x004c56c0[64]`, `0x004ba030`, `0x004aeb4c`, `0x0054d598` | `0x0002b5d0` prologue | ok, `upkeep::game_begin` |
| `0x004b9970[0x30]` (texture camera, -1), `0x005093fc` = 0 | `0x00025820` exit, unless `[0x00510c50]+5` | ported, `game::texture_camera`; a requested texture camera panics by name |
| `0x0055eed8..0x0055ef58`, `0x0055eff0` | `0x00025820` texture camera view | open: the view is not built (named panic) |
| `0x0051f40c` rows, `0x005233f0` masks, `0x005234c4` | `0x00020720` | ok, guest call `SELECT_FLARES` |
| `0x005234c4` = -1 | `0x0002b6ca` | ported, `game::after_record` |
| `0x00485b14..0x00485b1c` = `0x004b9dac..0x004b9db4` | `0x0002b6d0` | ported, `game::after_record` |

### `render_game_view` `0x0002b790`

| Address | Retail writer | `one_frame` |
|---|---|---|
| `0x004ba050` view index | `0x0002b7bd`, first | ported to `environment` start (was written later, in `open_view`) |
| `0x004ba054[4]`, `0x004ba064[4]` | `0x0002b81a` after `0x0002b720` | ok, `environment` |
| sky, fog locals; record `+0x50` far | `0x0014b360`, `0x0012e5e0`, `0x0002b8c6` | ok, `environment` |
| `0x004ba019` | `0x0002f970` | ok, `game::projection::update` |
| controls local | `0x00154310` | ok, `environment` |
| gate: camera `+0x28` > `[0x0045dbdc]` | `0x0002b911` | ported, `game::drawn` (skipped views drew everything) |

### `render_view_scene` `0x0002ba10`

| Address | Retail writer | `one_frame` |
|---|---|---|
| `0x004b9ed4..0x004b9eec`, `0x004b9ef0[0x120]`, `0x004ba038` | `0x0002ba44..0x0002bab6` | ok, `environment` |
| `0x004ba010` = 0 | `0x0002baba` | ported, `open_view` |
| `0x004b9da0[0x74]`, `0x004b9e14` projection | `0x0002bacb`, `0x0002fd90` | ok, `publish_camera` |
| `0x004c1bd0`, `0x004c1bd4` | `0x0003d2c0` | ok, guest call in `native_first_person::frame_prepare` (now after the first-person reset) |
| `0x004c5038`, `0x004c503c`, `0x004c5040` rest matrices | `0x0003ea60` | guest, `game::scene_setup` (`environment::SKY_REST_POSE`); `native_objects::frame_sky` drew only once these were set |
| light `+0xf8`, `+0xfc`, `+0x100`, `+0x104`, `+0x108` | `0x000c15a0` / `0x000c12d0` / `0x000c0a50` | ported, `view_scene::light_fields` |
| context `0x00485600`: `+0`, `+2`, `+4`, `+6`, `+7`, `+8`, `+0xc`, `+0x18`, `+0x14c`, `+0x26c`, `+0x270..+0x288`, `+0x294` | `0x0002bb21..0x0002bbe1`, `0x000132d0` | ok, `environment` and `open_view` |
| context `+0x290` = record `+0xf4` | `0x0002bbe1` | ported, `game::push_context` |
| `0x0046701c` depth, `0x004850d0` slot | `0x0002bbee` | ported, `game::push_context` |
| `0x004858b8` target | `0x000132ef` | ported, 0 for a game view |
| `0x004670bc` draw byte, `0x00485b48` shader cache | `0x0001340e`, `0x00016b10` | ported, `game::push_context` (`frame_step::layer::clear_cache`) |
| `0x005093b4`, `0x005093b8`, `0x004b8428`, `0x00407738` | `0x000132d0`, `0x00012fa0` | device state: not written |
| `0x004b9a00`, `0x004b9d8c..0x004b9d9c`, `0x004b9cb4..` fog layers | `0x00025a10` / `0x00027aa0` from `0x000132d0` | ported, `engine::fog_layers::update` from `game::scene_setup`; the state is the Rust-owned `FogLayers`, which `engine::fog_fans` reads, and the guest words are not written; the draws are the render stream's |
| `0x00485b28..0x00485b40` pixel scales | `0x0001beb0` | ported, `view_scene::pixel_scales`; the section LOD and decorator size read them |
| movie: `0x004e918a` | `0x00156040` when `[0x004e9194]` | ported, `game::scene_setup` calls `MOVIE_TICK` and skips the scene |
| `0x004e64a8` = 0, `0x004e92e0` = 0, `0x004e9268` light, `0x004e926c` = `0x00156b30` | `0x0002bc48..0x0002bc5c`, `0x0002c3b0` | ported, `view_scene::reset_scene_lists` |
| `0x004c8740[16]`, `0x0050943c`, `0x004c6b00 + 0x408 n` (8), `0x00509440` | `0x0003fd70` | ported, `view_scene::reset_first_person` (the light gather's slot count grew every frame) |
| `0x0046701c` pop, restore of `0x004b9ed4`, `0x004b9ef0`, `0x004b9da0` | `0x00013c20` | ported, `game::pop_context`; a game view is the outermost context, so nothing restores |

### The scene `0x0002b990` and after

| Address | Retail writer | `one_frame` |
|---|---|---|
| visibility `0x00547f88`, `0x004c0b80`, `0x004e7c18`, `0x004e7c1c`, `0x004de2f8`, `0x004e0304` | `0x001320f0` | ok, Rust flood in `scene_step::game_record`; `ACTIVE_VIS` set |
| visible list append of the player's unit | `0x0003f33c` | ok, the Rust gather |
| `0x004e64a8`, `0x004e64b0`, `0x004e647a` | `0x0003d600` residency | ok, `native_scene_lists::setup::residency` |
| `0x004c0b78`, `0x004c0b7c`, `0x004c1528`, `0x004c152c`, `0x004c19ac` | `0x0002cb30` | ok, staged per object by `native_scene_lists` |
| structure and object records | `0x00133390`, `0x00133520`, `0x00133720`, `0x00044720` | ok, native world and object stages |
| `0x004c56c0` bits of the visible clusters | `0x0003f3f0` | ported, `view_scene::mark_visible_clusters`; the tick reads them (`0x0003f500`, `0x00174a30`, `0x00176210`) |
| `0x004c5700` cells, `0x00509438` count | `0x0003f830` when `[0x004ba025]` | open: `cells::build` needs the main view's frustum at `[0x00547f88]`, which the Rust flood does not write |
| late layers, `0x00467130..`, `0x00485040`, `0x004858b4`, `0x00485a76`, `0x00485b78`, `0x00509430` | `0x00013680` | ok, `one_frame::late` and the native late stages |
| `0x004b843c..`, `0x004b8348`, `0x004b8474` | `0x00015370`, `0x00015680` | device state: not written |
| HUD, fade, UI (`0x0054d598`) | `0x001917eb`, `0x00040890`, `0x00147af1` | ok, `alternate::player` |
