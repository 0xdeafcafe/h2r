# The HUD on the overlay

Status: Partly built. Every HUD and menu shader quad (a HUD widget's, a training frame's, a navpoint's, and a menu shader bitmap's) is drawn from its shader's Rust material at `HUD_QUAD_SETUP` with no guest shader setup, and a HUD bitmap or text widget's Rust layout draws with no guest draw, from its first draw: nothing waits on a guest draw to prove it, and a quad or widget Rust cannot draw panics by name (`hud: ...`). A screen-effect widget's body is left out; its effect's draw is the post's. Rust walks the definitions a HUD record names in the guest's order, and a string draw's site's strings are laid out and drawn by Rust as text runs. The motion sensor's place and draw calls are worked out in Rust, and its call is Rust's: the host draws them, and the guest's body never runs (the host's target and composite are not built, and the call panics by name). The HUD draw itself (`0x001917eb` and the render `0x0013954b`) is `one_frame`'s Rust, with no layer begin or end, and the black overlay's rectangles are fills ([the HUD draw in Rust](#the-hud-draw-in-rust)). The HUD's overlay items are tagged `ViewSlot::Hud`, a menu shader bitmap's `ViewSlot::Ui`. What the overlay keeps is counted by kind and cause. Pixel parity needs a live check.
Code: `crates/engine/render-bridge/src/one_frame/hud.rs`, `crates/engine/render-bridge/src/native_hud/hud_overlay.rs`, `screen_draw.rs`, `hud_inputs.rs`, `kept.rs`, `walk.rs`, `strings.rs`, `definitions.rs`, `sensor.rs`, `crates/engine/hud-kit-core/src/walk.rs`, `crates/engine/scene-extract/src/hud.rs`, `crates/engine/engine/src/hud_effects.rs`, `hud_sensor.rs`, `crates/extensions/game-render/src/hud_overlay.rs`, `hud_native.rs`, `crates/engine/native-render/src/hud_material.rs`, `ui_gpu.rs`, `overlay.rs`, `layer_pass/animation.rs`. Tests: `crates/engine/render-bridge/tests/native_hud.rs`, `tests/one_frame_overlay.rs`, `one_frame/hud.rs`'s, the unit tests of `hud_material.rs`, `hud_inputs.rs`, `kept.rs`, `hud_native.rs`, `hud_effects.rs`, `hud_sensor.rs`, `scene-extract`'s `hud.rs`, `native_hud/walk.rs`, `native_hud/strings.rs`, `native_hud/definitions.rs` and `native_hud/sensor.rs`, and `hud-kit-core/src/walk_tests.rs`.
Switch: `impl.render.native` (on). The material, the walk and the strings are not switchable. See [switches.md](../../../runtime/switches.md).

The guest gates each HUD bitmap or text widget; the overlay draws its quad at the shader quad, before the guest's shader setup, in place of the guest's draw. The producers are in [native-ui-producers.md](native-ui-producers.md).

```mermaid
flowchart LR
  G[guest widget draw] --> Q[shader quad 0x0022a664 / text 0x0022aca8]
  Q --> C[capture: shader definition, constants, textures, corners]
  C --> I[overlay item]
  I --> W[OverlayGpu: combiner to WGSL, pipeline per shader state]
  C -. refused .-> F[guest quads]
```

## Bitmap widgets

A bitmap enters the overlay at `0x0022a7f6`, after the shader setup and before Begin. The bitmap helper's ordinary draw calls `0x0022a664` at `0x0022b690`. Special type 5 calls it in a loop at `0x0022b55c`, setting the inputs for each shield layer.

Capturing one quad per invocation preserves layer order, animation and the engine's choice of sprite. Each item carries the shader datum and the four `hud_input` values at `0x004e6980`.

Every HUD caller of the shader quad is drawn from its Rust material as a widget is (`native_hud::hud_overlay::tag_quad`, by the call's return, `native_hud::kept::quad_kind`):

| Kind | Draw | Quad returns (Code) |
|---|---|---|
| `widget`, `crosshair` | bitmap widgets `0x0022aff1`, `0x0022bbca`; the crosshair is a widget held at anchor 4, the centre (its anchor call at `0x0022b055` gives the id in EAX) | `0x0022b39c` .. `0x0022b7d3`, `0x0022bca9` |
| `training` | the training box's frame `0x001e9140` | `0x001e936f` .. `0x001e95bb` |
| `navpoint` | the arrow `0x0024e9c7`, the outline `0x0024f0fc` | `0x0024eca5`, `0x0024f35c` .. `0x0024f55b` |
| `waypoint` | the marker `0x0024ef29` (from `0x0024ecae`) | `0x0024f0bb` |
| `indicator` | the indicator group `0x00200462` | `0x00200784` |

Another caller is the generic fan path (`Host::draw_quad`). The `hud_input` slot of a non-widget quad holds what `0x004e6980` holds at its draw, which is also what its shader reads.

Each placement takes the UI fit the guest's draw carries at that point in the frame (`d3d::backend::UiFit`), set per HUD group by the anchor rule (`canvas_fit::anchor_fit`, [high-resolution.md](../post/high-resolution.md)); a pass placed from Rust takes the device's fit at its placement (`hud_overlay::place`). No item is placed on its own.

Converted bitmap and text widgets can specify a group pivot in the high byte of the `nhdt` flags at `+0x1e` (`tags::hud_fit`). Values `0xa1` and `0xa2` on the top-left layout corner hold the top midpoint and view centre respectively. Value `0xa3` on the bottom-left corner holds the bottom midpoint.


The walk leaves the low byte and the 4:3 offsets intact. Other combinations follow the native anchor, including the tracked reticle.

A menu shader bitmap (type 9) is drawn the same way. Its draw `0x002b11c9` copies the widget's four shader inputs (`+0x74`) through `0x001392f8` to `+0x1c0` of the UI globals `[0x00510c4c]`, then calls `0x0022a664` at `0x002b12ae` with the definition's bitmap (`+0x10`), image (`+0x0a`) and shader (`+0x18`). At the shader quad, `native_hud::hud_overlay::menu_shader_quad` reads those arguments and the UI's inputs into the item's `hud_input` slot.

The quad is drawn at `HUD_QUAD_SETUP` as a HUD widget's is, from its shader's Rust material (`native_hud::setup_quad`, `game::hud_native::draw` with `HudTagQuad::widget` false, placed by `hud_overlay::place_ui`), so the list's shader bitmap draws no guest setup (`0x0001bbf0`). The list's entry stays the game's draw (`ui_overlay::Item::Game`) only for this widget and for entries outside the sort window, which the game culls itself (`menu_shader_quads`).

## Text widgets

The text widget binds its shader before the string draw at `0x0022aca8`. The glyph callback retains that shader and samples the live glyph cache, and the selected combiner computes the glyph's colour. Capturing the glyph after layout preserves spacing and per-corner diffuse colour.

A text widget the list walk draws (`hud_edit::overlay::draw_list` under `Shading::Engine`) is one `TextRun` over its font's glyph pages, laid out by `font::layout`. Its colour is what the shader's captured state gives a fully covered glyph texel under white diffuse (`native_render::ui_gpu::glyph_colour`: the reference combiner interpreter over the definition and its evaluated constants).

The string is the game's. For a widget without the number or name flags, `0x22a97b` calls `0x13925f` with the string ID at `+0x28`, which finds the ID among the language's range of the HUD's `unic` (`engine::locale::LocaleTable::find`, language at `0x0047ff38`, range pairs from `unic` `+0x10`) and decodes the UTF-8 (`0x140440`). The string draw `0x22d2b7` then swaps button glyphs and replacement patterns (`0x22d2ee`).

`render_bridge::native_hud::hud_overlay::localized` reads the text the same way. With no string owner, no `unic` (`0x13925f` returns with its buffer cleared) or the ID 0, the string is empty and the widget draws nothing. The draw's token bodies are the menus' (`ui_overlay::text::tokens`), except the controls and stick, which read the HUD view's player ([the changes](#strings)).

A text widget with no shader capture, no resolved string or no fonts stays inexact (`Inexact::Text`), so a HUD that has one is drawn by the guest's glyph quads.

## Shader state

`game::hud_overlay` takes the selected pixel shader definition and its evaluated constants from the draw snapshot. This covers full shader binds and constants-only updates, including successive instances of the same meter template at different fill values. The vertex program supplies screen positions, texture coordinates and diffuse colour.

A bitmap whose image flag `0x10` is set (a linear Xbox texture) gives the guest's quad texel-unit coordinates; the overlay samples normalised ones, so a widget's quad takes its sprite's bounds as they are (`hud_kit_core::walk::overlay_vertices`) and a guest-built quad's coordinates are divided by the image's size (`native_hud::normalise_uv`). Left in texels, every texel past the first lands on the image's edge and the quad draws one flat colour.

`native_render::ui_gpu::OverlayGpu` translates the decoded register combiners to WGSL, caches the pipeline by shader state and uploads the current constants for the draw. The pass uses the bound texture, blend, colour write mask and clip ([shader setup trace](../notes/2026-11-24-hud-shader-setup.md)).

The overlay's vertex, index, constant and blur-step buffers and its bind groups come from `ui_gpu::reuse::Reuse`. Its commands run in a later submission than the prepare that made them, so a persistent buffer rewritten by the next prepare would show those bytes in an earlier draw; each distinct byte string therefore has one buffer that is never written after creation, and each distinct set of bindings (layout, views, samplers, buffers) one group. A frame that repeats the last (a HUD that has not changed, or the other eye's identical quads) creates nothing, and entries unused for eight prepares are dropped with the textures they bind. Tests: `ui_gpu::reuse` `the_same_bytes_and_bindings_make_nothing_the_second_time`, `an_entry_unused_for_keep_frames_is_dropped`.

Admission handles affine fans and projected 2D texture stages. Each stage uses its own bound texture, sampler and vertex-program coordinates, and the waypoint emblem combines separate foreground and background images. A draw outside the supported material, raster or texture state continues through the UI fan path.

A reserved draw keeps its resolved packet for replay if the worker cannot record the overlay. A kept scene carries the widget's pass with its packet and records it again (`WidgetPass::replays_scene`), so its `Bound` textures are the recording's own stage views. The `native_ui_overlay_hud_*` counters distinguish bitmap and glyph reservations and refusals, display recordings and failed recordings.

## The material in Rust

A shader quad, the HUD's or a menu's, draws with no guest shader setup: its material is read from the map, not from the device after `0x0001bbf0` has run. No guest draw proves it first; what it cannot predict panics by name.

```mermaid
flowchart LR
  S[HUD_QUAD_SETUP 0x0022a7b3] --> R[Rust item: words, state, stages, corners]
  R --> P[place_hud: overlay pass]
  P --> T[resume 0x0022a854: setup and draw left out]
```

Every quad returns at the setup site (`native_hud::setup_quad`): a caller with no Rust material, a quad whose vertices do not read, no host or a refused draw is a gap, logged once by name (`gap: hud: a shader quad ...`, [native-menus-overlay.md](native-menus-overlay.md#gaps)) and drawn as nothing. None continues into `0x0001bbf0` > `0x00016b90`, whose helpers read the D3D device `[0x00407488]`, which is never made (the push reservation `0x00018d70`, `0x00017b60`, `0x0001a170`, `0x0001b050`, `0x00018ee0`, and the target select `0x00019530`; [2026-11-29-d3d-only-state.md](../../../graphics/notes/2026-11-29-d3d-only-state.md)). The guest's draw after the setup never runs, so the native UI has no hook there.

| Step | Symbol | What |
|---|---|---|
| Material | `native_render::hud_material::HudShader::resolve` | the shader's one pass implementation across its template's layers; its stages, samplers, alpha kill and entry render states |
| Inputs | `render_bridge::native_hud::hud_inputs::function_input` | the HUD's function inputs, the callback `0x0022ace7` in Rust |
| Engine inputs | `HudShader::draw_inputs`, `layer_pass::give`, `HudShader::resolve_with` | a shader whose pass reads an engine input per draw (`per_draw_inputs`) is resolved again with the draw's inputs, as the layer planner resolves an item's; `hud_native::for_draw` keeps each resolution by `HudShader::input_key` in a `layer_pass::DrawnCache`, as the structure's layer parts keep theirs ([framescene.md](../../frame-scene/frame-scene.md), slice 4) |
| Constants | `HudShader::sample`, `layer_pass::sample_with_inputs_and_frames` | the definition's words with animated constants at the render clock `0x004858a0`; each property's `x` from its `input`, the range input `y` from `input_a` (`0x0001b230` with a provider); an animated bitmap frame's image per stage |
| Prediction | `game::hud_native::predict` | the item but for its target and clip; corners from the quad's own vertices |
| Compare | `game::hud_native::compare` | words, then blend and write state, then stages and sampler, then corners and coordinates, for tests of a prediction against an item |
| Draw | `game::hud_native::draw`, `hud_overlay::place_hud` | the shader's quad as one overlay pass at the setup site, on the UI's 640 by 480 frame and its whole clip (`hud_native::FRAME`) |

The callback's names (string IDs) and values (Code, `h2 disasm 0x22ace7 100`):

| Name | Value |
|---|---|
| `0x0a0005cf`..`0x0a0005d2` | `hud_input1`..`4`, `[0x004e6980]`.. (the widget helper writes them, `0x0022b380`) |
| `0x0d0005ca`, `0x0c0005cb`, `0x0c0005cc`, `0x0e0005cd` | `[0x004e6968]`, `[0x004e696c]`, `[0x004e6970]`, `[0x004e6974]` |
| `0x11000600` | the short at `[0x00510c4c] + 0x1d0` times `[0x0045de4c]` |
| `0x090005ce`; `0x0d0005ff`, `0x170005fa`, `0x170005fb`, `0x180005fc`, `0x1d0005fd`, `0x1d0005fe` | a call (the user's unit state `0x0022acb4`; the UI's `0x0014cca0`, `0x0014ccf0`): not read, the shader stays on the guest's setup |
| any other | 1.0 (`[0x0045dbc0]`) |

The engine inputs a retail HUD or menu pass reads (`shared.map`, `mainmenu.map`; spas `+0x104..+0x114` and its engine constants):

| Inputs | Passes (`shaders\shader_passes\hud\`) | Value at the quad |
|---|---|---|
| scalar 40 | `widget_simple_flash`, `widget_gradient_flash`, `widget_legacy_meter`, `widget_meter_custom`, `widget_simple_custom`, `shield_test`, `text_flash`, `player_training` | the view's: `[0x004e69c0 + 4 * [0x004b9ed8]]`, 1.0 outside users 0..3 (`layer_inputs::scalar`) |
| vectors 33, 34, 36..38 | `waypoint_arrow`, `waypoint_arrow_meter`, `waypoint_icon_meter`, `shield_test`, `widget_meter_custom`, `widget_simple_custom` | `[0x004e6950]` from `+0` (33, 34) and `+0x40` (36..39) (`layer_inputs::vector`) |
| vectors 3, 4, 21, 22 | `waypoint_emblem` (`ui_small_emblem`, `ui_med_emblem`, `ui_emblem`) | colour slots 0..3 of the lighting `0x005021d0` (`hud_material::HUD_LIGHTING`), which the quad makes current (`0x0001bd50`); `0x001392f8` packs the emblem's four colours there and sets the count byte `+0x74` to 4 (`object_lighting::vector_input`) |

The render context's light definition `[0x004858c4]` is null where no light has drawn (the menus). The inputs that read it (integers 2, 3 and 7, `layer_inputs::integer`) are then not given, so no read lands near address 0; a pass that reads one refuses.

The emblem's bitmaps are instance bitmaps whose frame (component 0) its animated properties set through the provider: a stage binds `frame_image(frame, images)` of its bitmap (`HudSample::stages`).

An emblem widget (types 1 and 2) draws its own sprite (`0x0022ae21`) as any widget does. Its shader's emblem stages take their frames from the provider's UI values (`0x170005fa`, `0x170005fb`: appearance bytes 5 and 6, the foreground and background), read from the UI's player's appearance while `+0x1b4` names one (`hud_inputs::ui_value`), and their colours from the lighting's slots. The widget's globals (`walk::bitmap_widget`) are all the emblem needs.

The widget's bitmap is engine texture 16 (`0x00019530`'s entry `0x00019817` binds `[0x004e6978]`, `[0x004e697c]`).

| Rule | Why |
|---|---|
| A quad is drawn on its first draw, with no proof against a guest draw | the guest's setup is a device draw, which is deleted |
| A shader or quad Rust cannot draw is a gap: logged once by name (`hud: a shader quad ...`), drawn as nothing | no draw falls back to the guest's setup |
| Refused: more than one pass implementation, an engine input the draw does not give (`engine_inputs`), engine-driven render or stage states, animated render or stage states, a stage that is not the widget's bitmap, the text stage, an instance bitmap or none, an animated frame that binds no image of its stage's bitmap, a blend the implementation does not set | each is something the guest's setup reads that the material does not |
| An emblem's vertex constant animations (`waypoint_emblem`'s `c[18]`, `c[19]`, its stencil program's coordinate rows) are not sampled | the overlay draws each stage at the quad's own coordinates (`stage_uv`) |
| A text shader's stage 0 is engine texture 15 (`hud_material::TEXT_STAGE_SOURCE`; `text_flash`, `dim_text_flash`): `StageTexture::Glyphs`. A text material takes it as the glyphs (`hud_native::predict_text`); a widget quad has no texture for it (`texture`) | the string draw's batch binds the glyph cache to stage 0 in its place and keeps the shader's combiner (`0x00035b90`, `+0x97`) |

Skipping the setup leaves the shader cache at `0x00485b48` as the last guest setup left it, which is what the device holds, so the next guest setup compares against the right state.

Counters (`render.stats`, `native_ui_overlay_hud_rust_*`): `drawn`, `refused`; a menu shader bitmap's quad counts in `native_ui_overlay_menu_shader_quads`. `render.scene` splits `refused` by cause (`refused_<cause>`: `HudRefusal::name`, or `inputs` for a quad, provider or clock that does not read; `hud_native::refusal_counters`).

## The HUD draw in Rust

`one_frame` draws a local user's HUD itself (`render_bridge::one_frame::hud::draw`, from `alternate::player`): the work of `0x001917eb` and of the HUD render it jumps to, `0x0013954b`. Neither guest body runs, and neither does the HUD's layer begin `0x00044370` or end `0x000445d0`, whose restore-stipple branch calls `SetStipple`.

```mermaid
flowchart TD
  P[alternate::player, user not -1] --> S[HUD scope, row Hud]
  S --> N[navpoints 0x0019188c, messages 0x0024cf66]
  N --> G{HUD_SHOWN}
  G -->|no| X[0x0013ac42]
  G -->|yes| F[fade scale into 0x004e69c0]
  F --> D{"engine runs 0x0015dea0, view faded: 0x00161b60 zero?"}
  D -->|no| R[fill the current record 0x0013992a]
  R --> W[walk_definitions]
  W --> M[sensor: anchor, row HudSensor, HUD_SENSOR_DRAW, row HudSensorEnd]
  M --> T[0x0015ea50, indicators 0x00200462, training 0x001e6fe0]
  T --> B[HUD_BLACK_OVERLAY]
  D -->|yes| B
  B --> E[record slot cleared, scope closed, row HudEnd]
```

| Guest call kept | What it does | Its draws |
|---|---|---|
| `0x0014de70`, `0x00159170`, `0x00155760`, `HUD_SHOWN`, `0x0013ac42`, `0x001591e0`, `0x0015dea0`, `0x00161b60`, `0x0013992a`, `0x0015fef0`, `0x0013a690`, `0x001396c7` | the player, the gates, the fade scale, the record and the sensor's anchor | none |

The widgets' gate (`0x00139596`..`0x001395a9`, `one_frame::hud::widgets_shown`):

| `0x0015dea0` (an engine runs) | `0x00161b60` (the HUD shows through the engine's fade) | Widgets |
|---|---|---|
| 0 (a campaign) | not called | drawn |
| 1 (multiplayer) | 1: no player, or its spawn fade under 1.0 | drawn |
| 1 | 0: the view faded to black | left out; the black overlay draws |
| navpoints `0x0019188c`, `0x0024da7d`; messages `0x0024cf66`; the engine's HUD `0x0015ea50`; indicators `0x00200462`; training `0x001e6fe0` | their state and layout | shader quads (`HUD_QUAD_SETUP`), strings (`STRING_DRAW`), the UI's inline rectangle (`0x0004b252`) |
| `HUD_SENSOR_DRAW` | Rust's call ([the motion sensor in Rust](#the-motion-sensor-in-rust)), behind the Halo 1 HUD's hook | Rust's |
| the teammates' markers `0x00192129` (not called) | `one_frame::hud::markers`: in a campaign (`[[0x004e6948] + 8]` 1) and out of a cinematic, each teammate with a unit other than the user's player: its head marker (`0x000caf60`) into the view (`0x00142570`) and the window (`0x00030710`), the HUD globals' bitmap 9 (`0x0013e615`, `0x00137610`) when resident (`0x00012360`) | one quad of `0x0013e703`'s corners (blend mode 7, `native_hud::ui_overlay::bitmaps::screen_image`) through `native_hud::place_part`; `0x00191fd8`, `0x0013e703` and its `0x00052040` do not run |
| `HUD_BLACK_OVERLAY` and its respawn text `0x00161420` | the spawn fade's state | screen rectangles: `SCREEN_RECTS_BEGIN` `0x00036580` is a `ret`, `SCREEN_RECT` `0x00036880` one fill in the view's window (`native_hud::screen_rect`); a fill over the whole window is `whole_view` and draws over the whole view at any UI fit |

`native_hud::walk_definitions` walks the current record ([the
definitions in Rust](#the-definitions-in-rust)). The overlay decodes
bitmaps and shapes text from the loaded map. The guest's
`0x001393f3` validation probes its texture and font caches, so the
native walk reads the current record directly.

While the local player
flies a Forge body, the host supplies the parked biped's unit HUD
definition for record word zero. See [the monitor HUD](../../../extensions/forge/forge-firefight-ui-session.md#the-monitor-hud).

Render rows (`hooks::render_rows::At`), run by `one_frame` as its other rows are (`FrameStart` and `FrameEnd` by `render_frame`, which wraps it):

| Row | When | `Records` | Who |
|---|---|---|---|
| `FrameStart` | the frame step's entry, before the views | empty | the render-private stores enter (`render_rng`, `render_scratch`, `flare_store`, Theater's camera) |
| `FrameEnd` | the frame step's exit, after the present | empty | the same stores leave |
| `Hud` | before the HUD | the view record, the user | `render_aspect` sets the HUD's fit; the Theater hides the HUD |
| `HudSensor` | after the sensor's anchor | the anchor's two floats, the anchor id (2) | `render_aspect` holds the sensor at its anchor |
| `HudSensorEnd` | after the sensor | as `HudSensor` | `render_aspect` restores the HUD's fit |
| `HudEnd` | after the HUD | as `Hud` | `render_aspect` clears the fit; the Theater restores the HUD flag |

| Rule | Why |
|---|---|
| The calls keep their frames under `0x300` bytes of the entry's stack, where the record (`0x27c` bytes) and the sensor's anchor and point live | the guest kept them in its frame |
| The HUD scope (`native_hud::hud_scope`, `kept::in_hud`) opens before the navpoints and closes after the black overlay | the guest's scope ran from `0x001917eb` to the render's returns |
| The sensor's point is the slot's offset (`0x0047ff40`) plus the anchor, less the window's corner, truncated as `cvttss2si` (`hud::sensor_point`) | `0x00139630`..`0x0013967a` |

`render.scene` counts the HUD's steps, `hud_<step>` (`one_frame::hud_counters`): `frames`, `no_unit` and `unit_not_shown` (the navpoints stop), `hidden_camera_<kind>` (`HUD_SHOWN` false, with the user's camera kind), `widgets_faded`, `widgets`, `record_fresh` and `sensor`.

Tests: `one_frame::hud`'s (the call order, no layer call, the record slot, the sensor's point), `screen_draw`'s `a_screen_rectangle_is_one_fill_in_its_window`, `tests/one_frame_overlay.rs` (the menu's, the HUD's and the fade's items reach the sealed frame), `tests/native_hud.rs`'s `the_hud_definitions_and_walk_have_no_hook`.

## The walk in Rust

The guest's walk of a HUD definition (`0x0013a532`) is ported to `hud_kit_core::walk`, with no guest types; `scene_extract::hud` reads what it needs. A bitmap widget (`0x0022aff1`) or text widget (`0x0022aa16`) is laid out and drawn by Rust; the guest's walk and its widget draws never run.

Every walk is Rust's: the HUD draw walks every definition the record names ([the definitions in Rust](#the-definitions-in-rust)), laying out and drawing the widgets shown in order. What Rust does not lay out is a named panic.

```mermaid
flowchart LR
  W[walk::enter, guest 0x0013a532] --> S[Rust: state words, gate, inputs = shown list]
  Q[override seam] -.->|gate, inputs| S
  S --> O[Rust loop: lay out, draw, next]
  Q -.->|string, sprite, scale| L
  O --> L[Rust layout: sprite, anchor, effects, quads, globals]
  L --> H[rust_hud_widget: Rust material, one pass, the anchor's fit]
```

| Part | Guest | Rust |
|---|---|---|
| State words | `0x0013a050` | `walk::state_words` |
| Gate | `0x0013ac87` | `walk::gate` |
| Inputs | `0x0013ad48` | `walk::inputs` |
| Order | `0x0013a532`: screen effects, bitmaps, texts, each in the definition's | `walk::shown` |
| Anchor | `0x001396c7`, the aim point `0x00139799` | `walk::anchor_point`, `scene_extract::hud::aim` |
| Sprite | `0x0022ae21` | `walk::bitmap_tag` reads the reference shared by bitmap and screen-effect widgets. `hud::GuestBitmap::from_tag` resolves it once for `walk::sprite`. |
| Effects | `0x0022bcaf` | `engine::hud_effects::apply`, on the SSE and x87 models |
| Bitmap widget | `0x0022aff1`: mirrors, the meter, list and colour types, its globals at `0x004e6978`..`0x004e69b0` | `walk::bitmap_widget` |
| Emblem types 1 and 2 | `0x0022b5af`, `0x0022b599`: the record's player (`+0x188`, `+0x1d4`) to `0x001392c5`, then the record's colour (`+0x18c`, `+0x1d8`) to `0x004e6990` alone. `0x001392c5` sets the UI's player (`[0x00510c4c] + 0x1b4`); for a player, `0x001392f8` packs its four profile colours (`0x0007f790` with no team: `0x001a06a0` on appearance bytes 0..3) into the lighting's slots `0x00502234`, sets the count byte `0x00502244` to 4 and copies the appearance (`+0x84`) to `+0x1c0` | `walk::emblem_player`, `hud::emblem`, `walk::bitmap_widget` |
| Quad vertices | `0x0022a664` to its setup | `walk::vertices` |
| Screen-effect widget | `0x0022b8e2` to its call of `0x0002d140` | `walk::screen_widget`; `native_hud::walk::call_frame` writes the call's frame, and `native_post::screen_effect` makes the call |
| Text place | `0x0022aa16` to its string | `walk::text_widget` |
| String | `0x0022a871`: the table's string; the named input through `_ftol` as `%d`, `0%d`, `00%d`; or the name of the record's player (`+0x228` while `+0x224` is set, through `0x0016bae0`), else nothing | `hud_overlay::localized`, `walk::number_text`, `hud::player_name` |
| Measure | `0x0013e9c0` in 0, 0, 1000, 1000; its callback `0x0013e8e0` | `UiText::shape`, `walk::text_bounds` |
| Rectangle | `0x0022ac08`: starts, centres or ends at the origin, less the window's corner | `walk::text_rect` |
| Glyph quads | `0x0001fb10`, `0x0001f490`: each glyph's shadow one pixel right and down, then the glyph | `UiText::shape` in the rectangle, `walk::text_quads`; a string a seam gives is shaped on one line, in the measure's room across and down at the rectangle's place ([the override seam](#the-override-seam)) |
| Colours | `0x0013f4ab`: `[0x004686cc]`'s block times 255 through `_ftol`; the shadow `[0x004686d4]`'s at the lesser alpha | `walk::text_colours` |

| Rule | Why |
|---|---|
| Rust draws what `walk::enter` selected, with the inputs it worked out; a feature's gate and inputs are the override seam's ([the override seam](#the-override-seam)) | the HUD kit and a converted Halo 1 HUD change what a widget shows |
| The widget's shader must predict ([the material in Rust](#the-material-in-rust)); its quads are one overlay pass or none, and one that is not drawn is a gap, logged once by name and drawn as nothing (`hud walk: the host did not draw a bitmap widget`) | a half-drawn widget is never shown |
| The pass draws under `render_aspect::hud_group_fit` at the widget's anchor and its point, then the enclosing fit is set back | the placement rule is the guest group's (`canvas_fit`) |
| Rust writes the globals the guest's draw would leave | the next quad's shader reads them |
| A widget with no bitmap, shader or image draws nothing (`empty`); the guest's texture cache is not asked whether the image is resident (`0x0003bcb0`), because the overlay decodes the image from the map | the guest's draw makes no quad; a bitmap only the held weapon's HUD uses is never fetched by the guest |
| Gaps, logged once by name and drawn as nothing: an emblem type whose player's emblem is not given (`emblem`), an anchor past the centre (`anchor`), an effect input that is not read (`effect`), vertices outside the capture's check (`vertices`), a failed read (`read`), a host that does not draw the widget | each is something the layout does not do |

A text widget takes the bitmap widget's rules:

| Widget | Drawn |
|---|---|
| Text | `Host::rust_hud_text`: runs over the host's glyph pages (`OverlayTexture::Glyphs`) by the shader's words, the quad's colour as diffuse (`hud_native::build_text`, `hud_overlay::place_text`). The shader is proven on the guest's glyph captures (`hud_native::check_text`: words, state, stages). The string draw is Rust's ([strings](#strings)) |
| Screen effect | `native_hud::screen_call`: the globals the body writes (`walk::screen_globals`), the values, the 3 by 3 grid and the call's words on free stack below the hook's (`walk::call_frame`), then `native_post::screen_effect` with no guest call. The post draws the effect ([native-post-hud.md](../post/native-post-hud.md)) |

Text gaps, logged once by name and drawn as nothing: a name that is not read (`name`), a number whose input is not read or is past an `i32` (`number`), a string the lookup cannot read (`string: language not read`, `tables`, `utf8`, `plane`) or with a token whose body is not ported or whose reads fault (`string: token network_quality (0xe417) not read`, named by the glyph table: the map, network and title tokens), each with the widget's address, flags and string ID, one the fonts do not shape (`shape`: `menu_text::shape`'s characters and the button glyphs), a font byte past 1 (`font`), a colour outside 0..1 (`colour`), no host fonts (`text_fonts`). The font renderer's own state (`0x004e73a0`..) is not written by a Rust-drawn string (**S**: every string draw sets it first).

The string draw's changes (`0x0022d2ee`) are `hud_overlay::substituted`:

| Character | Guest | Rust |
|---|---|---|
| A replacement pattern (`0x0044a3f0`, 18: `:)` and the like) | the last pattern that starts at a unit becomes its character, when the result fits 0x100 units | the same |
| A glyph-table character (`0x00470204`, 131) with no handler: the buttons `0xe100`..`0xe12b` | stays, and the scanner lays it out as any character (`0x0013f5a0`: type 4) | stays; `UiText::shape_buttons` lays it out, and its page keeps the glyph's own colours ([Glyphs](#glyphs)) |
| Its colour | `0x0013f660` at `0x0013f9c2`: white at the string's alpha for `0xe100`..`0xe105` (the coloured buttons) and the rest of `0xe000`..`0xe3ff` but `0xe000`..`0xe002`, `0xe004`, `0xe008` and `0xe106`..`0xe131`; the shadow keeps its colour | `walk::untinted`, `walk::text_quads` by `UiText::glyph` |
| Its line breaks | `0x0013fd20`: a break only after white space (`0x004536cc`) or beside a CJK character, never before closing or after opening punctuation; a button is neither | as a letter |
| A bound control (`0xe446`..`0xe455`, `0xe45e`: handler `0x0022dcbc`) | the button the view's player's controller binds to the action (`0x0051ea18`, 0x1c bytes a controller, the 16 actions from `+8`): `0xe100` + button to 13, a stick's frame for 14 and 15, `?` past 15 or with no player, nothing with no controller | `hud_overlay::bound_control` |
| A stick (`0xe459`, `0xe45a`: handler `0x0022e1ed`) | one of its three frames (`0xe12c`.., `0xe12f`..) by the clock `[0x0054d5b8]` in 500 | `hud_overlay::stick_frame` |
| `ge_round_time_left` (`0xe423`, handler `0x0022da75`: a game timer) | while `[0x004e6948] + 8` is 2, the seconds left (`i16` at `[0x004e9ae8] + 0xe0`, below 0 as 0) as `%s:%s` of the minutes (`%d`, a space at 0) and the seconds (`%02d`) through `0x00161be0`; else nothing | `tokens::round_clock` |
| The scoreboard (`0xe42d`..`0xe430`), gamertags (own, target), variant, game type, clock fields, `countdown`, `matchmaking_countdown` (`0x0022d775`: the target session's seconds as `:SS`, `:--` with none), the squad hopper's title and description (`0x0022d52e`, `0x0022d566`; the last hopper is kept as retail keeps it), `leader`, the last delayer's name, `game_player_count`, the Live driver's and the target's clan names, and the other bodies `ui_overlay::text::tokens` lists | the handler writes its text; the session's tokens read the squad and target sessions (`[0x00527364]`, `[0x0052736c]`) in guest memory | `tokens::try_write`, through `hud_overlay::handled` |
| A handler that writes nothing for the string's last unit (a scoreboard line with no record) | the draw steps over the unit that moved into the token's place, which for the last unit is the terminator the move leaves behind: the string ends | the string, shorter |
| Any other glyph-table character with a handler, or one whose body reads memory that is not there | the handler writes its text | not read: panics naming the token (`NoString::Unported`) |

Menus shape through `UiText::shape`, which takes no button glyph: only a caller that checks the glyph quads against the guest's uses `shape_buttons`.

The loop (`walk::enter`, `native_hud::own_walk`):

| Rule | Why |
|---|---|
| A walk is Rust's: no guest loop runs | no guest draw is left to prove it |
| A definition or record that does not read, a text with no host fonts, a screen effect worked out wrongly or a widget the host does not draw is a gap, logged once by name and drawn as nothing (`hud walk: ...`); a definition or record that does not read still panics | a mismatch is never drawn from the guest |
| A screen effect is a widget of the walk: its call is made in the walk's order, and a mode with no effect calls nothing | the guest's widget does the same |
| Each widget is laid out after the widgets before it are drawn and their globals written | a layout reads what the earlier draws leave |

No hook sits at `HUD_WALK`: its one caller, `HUD_DEFINITIONS`, never runs. The quad hooks run inside `native_hud_rust_quad` at `HUD_QUAD_SETUP`.

Counters (`render.scene`, `native_ui_overlay_hud_walk_*`): `loop_owned`, `drawn`, `host`, `text_drawn`, `text_host`, `empty`, `text_empty`, `screen_called`.

### The override seam

A feature that changes what a widget shows answers at `native_hud::seam` instead of hooking the guest's helpers (`HUD_WIDGET_GATE`, `_INPUTS`, `_STRING`, `_SPRITE`, `_EFFECTS`), which a Rust walk never calls. A seam is registered under a name and a rank (`seam::register`); the first answer by rank wins and the walk's own is the fallback.

| Question | Asked | The walk's own answer | Features |
|---|---|---|---|
| `gate` | each bitmap and text widget in the definition, with the walk's player, weapon record and word D | `walk::gate` | the HUD kit (its widgets, and the monitor mode's hiding of retail ones), Halo 1's weapon widgets and scripted widget visibility |
| `inputs` | each widget shown | `walk::inputs`, which answers `0x2b` with `Session::zoom` (the camera's magnification for the player, `hud_aux::zoom_of`) | the kit (the fill), Halo 1's weapon inputs, grenade slots 2 and 3, the weapon's charge |
| `string` | a text widget laid out, with its inputs | the string table, the number or the name | the kit (the value's text, the element's font), Halo 1's range and elevation readouts, the zoom label (`native_hud::zoom`: a text widget on input `0x2b` draws the magnification and "x" in its own font) |
| `sprite` | a bitmap widget laid out; the answer replaces the bitmap's pick through `walk::Art::sprite` | `walk::sprite` | the kit's crop, Halo 1's warning and aim frames |
| `scale` | a bitmap widget laid out; factors on the basis' axes before its effects | none | the kit's motion scale, Halo 1's split-screen crosshair |
| `colour` | a bitmap widget laid out; an ARGB for the shader's combiner constants (`WalkWidget::colour`) | none: the shader's own | Halo 1's panel tint and flash colours (`h1_hud_text::tint`) |

Rank 0 is Halo 1's (`h1_hud_text`), rank 1 the kit's: their widgets never overlap, and the kit's monitor-mode gate hides any other widget, so Halo 1's answer comes first. A read a seam makes that faults panics, named for the seam. `hud_native::draw_widget` writes a seam's colour over both endpoints of the predicted material's stages 1, 2 and 4 (`dwPSConstant0` and `dwPSConstant1`, words 10 and 18 on), where Halo 2's gradient and solid widgets take theirs.

A seam's string is a feature's own, and the walk lays it out on one line: shaped from the rectangle's left edge in a room as wide as the measure's (1000). In the rectangle itself, which is the string's measured width, the line measure (`text_layout` in `crates/extensions/game-core/src/ui_kit/preview/`) ends the line at its last space when the pen's travel through the last glyph reaches the rectangle's right edge, and the last word goes to a row the rectangle's height does not draw: the HUD kit's `Time left 0:59` drew `Time left`. The room is the measure's down as well (1000 from the rectangle's top). The line draw skips a row whose baseline the rectangle's bottom is not below (`0x0013f331`), and the rectangle is as high as the string's measure: a letter's glyph is a cell of the whole line, past the baseline, but a picture a kit adds to the font (`font::skulls`, `font::ring`) hangs from the line's top and can end above it, so a HUD kit gauge, whose string is one picture, measured a rectangle that drew nothing ([the note](../../../formats/firefight/notes/2026-12-14-score-plate.md)). The walk's own strings (the table's, a number, a name) are shaped in the rectangle, as the guest's draw does. Tests: `a_seams_string_keeps_its_last_word_on_one_line`, `a_seams_picture_that_ends_above_the_baseline_is_drawn`.

### Text scale

A text widget holds a scale per screen mode (`+0x34`, `+0x38`, `+0x3c`) that the guest's draw does not read. `walk::text_widget` gives it as `TextPlace::scale` when it is positive, and `native_hud::walk::lay_out_text` applies it only to a converted definition's widget: one whose tag is not in Halo 2's format (`sim_tags::formats::of(walk.definition)`). A Halo 2 definition's text, and a converted one with no scale (0), lay out exactly as the guest's.

| Step | At scale `s` |
|---|---|
| Measure | the string at the font's own size, as unscaled |
| Rectangle | the measure's bounds times `s` about its origin, then justified and placed as the guest's (`walk::text_rect`) |
| Glyphs | shaped at the font's size from the rectangle's top left in the measure's extent (the same lines), then each glyph's place and size scaled by `s` about that corner: advance and height both `s` times the font's |
| Shadow | one pixel right and down, unscaled |

A converted Halo 3 text carries its font's size there ([hud.md](../../../games/h3/hud.md#text-size)). Tests: `a_converted_texts_scale_sizes_its_glyphs_and_their_advance`, `a_text_without_a_scale_or_in_a_halo_2_definition_lays_out_as_before`.

### Empty shield warning

A player HUD with a legacy shield meter gets bitmap special type
`0x0800` (`walk::DEPLETION_METER`, clear of the digit bits and the dual
reticle halves `0x0400` and `0x0401`) from
`workspace::sandbox_health::shield_warning`: the shield on input 1, the HUD
clock on input 2. An idle bitmap widget laid on that meter (the same
anchor, flags, registrations, offsets and effects: its frame) gets
`0x0806` (`walk::DEPLETION_FRAME`) and the same two inputs. The native
layered shield keeps its own draw: Halo 2's `shield_mask` pulses its frame
red through its own shader, `widget_flash_red_pulse`, on input `0x16`
(the HUD clock while the shield is under 0.2), 2.5 times a second
([health.md](../../../games/h1-runtime/health.md), "HUD").

While the shield reads zero they flash as Halo 3's shield does
([the note](../../../games/h3/notes/2026-12-15-shield-empty-evidence.md)):

| Piece | Rest | Peak | Where |
|---|---|---|---|
| the meter, drawn whole | `WARNING_REST`, `#032037` | `WARNING_PEAK`, `#f02525` | `walk::bitmap_widget` gives its shader a fill of 1; `walk::depletion_colour`, applied by `hud_native::tint_meter` |
| the frame | its own colours | `#f02525` | `walk::frame_warning`, applied by `hud_native::blend` |
| a glow, special type `0x0810` (`walk::DEPLETION_GLOW`), its own inputs | a tenth of its texels' alpha (`GLOW_REST`) in `GLOW_COLOUR`, `#ff1111` | all of it | shown only while empty (`walk::target_shown`); `walk::glow_colour` by way of `target_colour`, applied by `hud_native::tint` through `widget_gradient_flash`; its shader is given no inputs |

The Halo 3 converter writes the glow itself (`h3_convert::hud::GLOW_SPECIAL`:
the shield on input 16, the HUD clock on input 2), not the build.

`walk::warning_strength` is the flash: rest to peak in `WARNING_RISE`
(0.15 seconds) and as long back, on the HUD clock. A frame's shader is
given zeros for the two inputs it reads the warning from, since
`widget_gradient_flash` would take the first as a flash amount of its own.
An explicit seam colour takes priority over both. `tint_meter` changes only
the RGB endpoints selected by `widget_legacy_meter` in stages 2 and 3 and
`blend` only the RGB of the tinted stages' endpoints, so shape and opacity
stay the material's.

Tests: `a_depleted_meter_flashes_red_until_the_first_recharge`,
`the_warning_flash_rises_and_falls_in_equal_time`,
`an_empty_depletion_meter_is_drawn_whole`,
`a_depletion_frame_moves_to_the_flash_colour_and_gives_its_shader_no_inputs`,
`a_warning_moves_the_tinted_endpoints_and_keeps_their_alpha`,
`a_depletion_glow_shows_only_while_its_meter_is_empty_and_pulses_its_alpha`.

### Health meter colours

The health meter a `health: halo1` build adds to a player HUD
([health.md](../../../games/h1-runtime/health.md), "The health meter in the HUD")
is a legacy meter: the body on input 1, the HUD clock on input 2. Its
bitmap special type says which shield meter it wraps, and
`walk::vitality_colour` gives its colour by its fill:

| Fill | `0x0805` (`walk::VITALITY_METER`), beside a legacy shield | `0x0807` (`walk::LAYERED_VITALITY_METER`), beside the layered shield |
|---|---|---|
| above `VITALITY_CAUTION` (0.5) | the shader's own, as the shield meter's | the layered meter's first layer for the user's state (`walk::shield_layer_colours`): `#0078f0`, the Elite's `#9c46c1` |
| down to `VITALITY_DANGER` (0.25) | `CAUTION_COLOUR`, `#fee181` (Halo 2's `ui\hud\shaders\dashlight_yellow`, colour 3), steady | the same |
| at or under it | `DANGER_REST` to `WARNING_PEAK`: `#602525` to `#f02525` | `LAYERED_DANGER`: `#910000` to `#ff0000` (Halo 2's `widget_gradient_flash` pair) |

The low colours flash on `walk::warning_strength`, as the empty shield
does. `render_bridge::native_hud::walk` takes the colour where
`depletion_colour` gives none, and `hud_native::tint_meter` applies it the
same way, so a lit segment and an unlit one share the colour and differ in
opacity. Test:
`a_vitality_meter_is_yellow_at_half_and_flashes_red_at_a_quarter`.

### Target reticles

Halo 2's own crosshairs turn red on HUD input `0x12` (the unit's
"autoaimed", record `+0x20` at 1 or more). The Halo 1 and Halo 3
converters write their crosshairs with no inputs, so the build marks them
in every HUD it reads (`workspace::sandbox_reticle`, from the store as it
is) and the walk answers the marks:

| Mark (bitmap widget) | Walk (`hud_kit_core::walk`) |
|---|---|
| input 4 `0x12` and special `0x0803` (`FOLLOW_RETICLE`) or a dual half (`0x0400`, `0x0401`) | drawn always; on a target its colour is `TARGET_COLOUR` (`#f60606`, Halo 3's enemy crosshair red) in place of any seam colour (`target_colour`) |
| input 4 `0x12` and special `0x0802` (`REST_RETICLE`) | drawn only off a target (`target_shown`) |
| input 4 `0x12` and special `0x0801` (`TARGET_RETICLE`) | drawn only on a target, in `TARGET_COLOUR` |

Both marks are needed: a stock widget that reads `0x12` with any other
special type keeps its own colour. The colour goes on the combiner
constants of stages 1, 2 and 4 (`hud_native::tint`), which
`widget_gradient_flash` colours from; a Halo 3 crosshair baked through
`player_training` (which passes its texel through) therefore rests on
`0x0802` and has a `0x0801` copy through `widget_gradient_flash`.

| Source | Widgets the build marks |
|---|---|
| Halo 1 | `h1_crosshair`, `h1_scope`: centred, `widget_gradient_flash`, no inputs |
| Halo 3, baked | `_h3_hud` HUD, centred, `player_training`, no inputs, special 0: `0x0802` plus a `0x0801` copy |
| Halo 3, not baked | centred, `widget_gradient_flash`, no inputs, special 0, in a `_h3_hud` HUD |

Only Halo 3 widgets named for a crosshair follow the target. The
`scope` and `scope_mask` sprites use `0x0804`. The walk extends their
outermost texels to the view edges, preserving the size of the opening
and the seams between mirrored quadrants.

Tests: `a_stock_widget_on_the_autoaimed_input_keeps_its_own_colour`,
`a_reticle_on_the_autoaimed_input_turns_red_only_on_a_target`,
`the_target_copy_and_the_rest_sprite_take_turns`,
`our_special_types_stay_clear_of_the_digits_and_the_reticle_halves`,
`a_left_reticle_half_with_no_inputs_is_no_depleted_meter`
(`walk_tests.rs`); `sandbox_reticle_tests.rs` for the marks.

### Digit widgets

A bitmap widget can draw one decimal digit of its first input as a sprite of its own sequence, so a number takes a sprite sheet's digits rather than a font. Halo 2 has no such widget; this one is ours (`tags::hud_digit`, `walk::digit_sprite`). Its special type (`+0x60`) names it:

| Bits of `+0x60` | Meaning |
|---|---|
| `0x0100` | a digit widget |
| `0x00ff` | its place: 0 the ones, up to 9 |
| `0x0200` | pad: drawn as 0 when the value has nothing at this place or above |
| `0xf000` | number of digit cells (1–10) for a centred run, or zero for independent offsets |

`walk::bitmap_widget` takes the digit's sprite in place of the sequence's first: the value is `hud_input1` truncated towards zero, without its sign, and digit `d` at the place is sprite `d`. A place the value does not reach draws nothing unless the pad bit is set, so 0 draws nothing unpadded. A seam's sprite still comes first.

A sequence with no sprite for the digit is the refusal `digit`, a gap logged once. Everything else is any widget's: gate, inputs, anchor, offset, registration, shader.

A number uses one widget per place. Independent places have their own offsets. Centred places share an offset and move by half the highest visible place minus their own place, in sprite widths along the transformed x axis. Halo 2's own special types are below 8, so none is read as a digit.

Converted Halo 3 ammo and grenade counts use centred places. Converted Halo 1 numbers use independent offsets, drawn in Halo 1's slanted digits ([hud.md](../../../games/h1-runtime/hud.md), "The count"). Tests: `a_digit_widget_draws_its_places_digit_as_that_sprite` (`walk_tests.rs`) and the `tags::hud_digit` tests.

### The definitions in Rust

The HUD render (`0x0013954b`) fills the player's HUD record and calls `0x001394b9` (`points::HUD_DEFINITIONS`, ESI the record, EDI the user), which writes the record to `[0x00510c4c] + 0x1bc` and walks each definition the record names through `HUD_WALK` (Code, `h2 disasm 0x001394b9`). The HUD draw in Rust does that work itself (`native_hud::walk_definitions`): `hud_kit_core::walk::definitions` gives the same walks in the same order, and `native_hud::definitions` reads them.

| Step | Record word | Slot |
|---|---|---|
| 0 | 5 | 3 |
| 1 | 2 | 4 |
| 2 | 3 | 1 |
| 3 | 4 | 2 |
| 4 | 5 | 3 |
| 5 | 6 | 0 |
| 6 | 0 | 0 |
| 7 | 1 | 0 |

A word of -1 names no definition and is skipped.

A kit can use a weapon HUD already in the map. After the game fills the
view record, `Host::weapon_hud` supplies a pair of definition datums and
the local user's battery fraction. The walk selects the native definition
only for a full source datum match in the held or backpack slot.

The [Pogo Stick](../../../live/superbounce/pogo-stick.md) uses the map's
energy HUD for its held and backpack widgets. Only a held match sets
weapon age to one minus the battery fraction. The standard walk reads
age for the percentage (`0x32`), fill (`0x38`) and empty state.

The multiplayer sword has unlimited uses and hides its meter.
`definitions::WeaponHud::prepare` selects its finite-energy widgets in
the held weapon’s private copy of the view state. Other definitions
still see the original multiplayer state.

The bitmap walk carries the original definition to
`game-render/src/hud_overlay/pogo_icon.rs`. The renderer caches the
stick’s artwork under that definition in the current map’s overlay.
It replaces the symbol in the charged, unlimited and empty Halo 2
panel images and the backpack icon. Each image supplies its own opacity
range.

`game-render/src/hud_native.rs` skips the borrowed centre-anchor
crosshair. The Superbounce readout supplies the player’s approach cue.

The native text path admits the installed HUD arrows (U+E2B0–E2B7)
and nine seven-frame gauges (U+E2C0–E2FE) alongside the medals
(`scene_extract::ui::is_icon`). An unsupported private cell rejects
the row before the font can draw any of its text.

A converted, tinted weapon schematic uses its own colour.
The source textures remain available for a sword in the same frame.

| Rule | Why |
|---|---|
| Rust writes the record to `[0x00510c4c] + 0x1bc` (`definitions::bind`) and walks each definition with its own walk (`walk::enter`, `own_walk`) | the walks read nothing else the body sets |
| A record or the UI globals that do not read panic by name | no guest body runs to walk them |

No hook sits at `HUD_DEFINITIONS`: its one caller is the HUD render, which never runs.

### The motion sensor in Rust

After the definitions the HUD draw calls `0x001a2823` (`points::HUD_SENSOR_DRAW`, EAX its point, ECX the user) when `0x0015fef0` allows it and the record's word at `+0x3c` is -1 (`0x001395fa`..`0x00139685`). The call is Rust's: `native_hud::sensor::plan` works out the draws it asks for from `engine::hud_sensor` and hands them to the host (`Host::motion_sensor`); the guest's body, its blip draws `0x00254490` and its composite `0x002548f0` never run (Code, `h2 disasm 0x0013954b 120`, `h2 disasm 0x001a2823 100`, `h2 disasm 0x001a2197 40`).

```mermaid
flowchart LR
  R[HUD draw: anchor 2 + centre table - window corner] --> D[HUD_SENSOR_DRAW 0x001a2823]
  D -->|camera mode 2 or 3| N[nothing]
  D --> P[sensor::plan]
  P --> B[10 frames of the ring: each blip as its draw 0x00254490's quad]
  P --> C[composite: centre and value]
  B --> H[Host::motion_sensor]
  C --> H
  H --> L[sensor::overlay: target 0x1d offscreen + composite quad]
  L --> O[HUD list, place_hud]
```

| Part | Guest | Rust |
|---|---|---|
| Screen mode | `0x0013a690(4)`: 0 with the window 640 by 480 or more, 2 with both less, else 1 | `hud_sensor::screen_mode` |
| Point | `0x00139614`: the safe rectangle's left and bottom (anchor 2), plus the mode's entry of the centre table `0x0047ff40`, less the window's corner, each truncated to `i16` | the call's EAX, two `i16` (`hud_sensor::point` gives the render's) |
| Camera mode | `0x00155760`: the user's camera update function (`0x004e8c44 + 0x140 * user`, `+0xc`); first person with no blend 0, following 1, dead or flying with `[0x0051ec10]` 2, else 3. 2 and 3 draw nothing | `hud_sensor::camera_mode` |
| Centre | the point plus the window's corner, as floats | `Draw::centre` |
| Ring | `[0x0051e994] + 0x2f0 * user`: ten frames of `0x44` bytes, sixteen 4-byte blips (x, y, type, size index) and the count at `+0x40`; step `i` reads frame `([[0x0051e994] + 0xbc0] + i) % 10` | `hud_sensor::draw` |
| Step values | `a = (10 - i) * 0.1`; shade `a * a`; swell `pow(1 - a, 3.5) * 7 + 1` on the x87 | the SSE and x87 models, `function_eval::pow` |
| Blip | type 0 is none; size `base * swell + [0x0047ff9c + 4 * index]`, `base` 1 or, for type 6, `(sin(ticks * seconds a tick * pi) + 1) / 30 + 1`; colour `0x00445320 + 12 * type` | `hud_sensor::Blip` |
| Blip quad | the draw `0x00254490` takes the HUD interface's bitmap (`[[0x004e034c] + 0x114]` when `+0x110` is set: the first bitmap of the tags at `+0x64` and `+0x6c`, the second for a pulsing blip; the texture cache's residency check is not made, the overlay decodes the tag's image from the map) and pushes one quad: colour (register 5) the blip's colour times its shade, alpha `[0x0045dbc0]`; corners at the position plus and minus half the size (`[0x0045dc0c]`), y up first; coordinates 0 and 1 (register 1); depth `[0x0045dd40]`; SSE in the body's order | `hud_sensor::blip_draw` over a call frame `sensor::plan` writes on free stack below the hook's: one `BlipDraw` for each blip |
| Composite | the centre and `[0x0051e98c]` | `Draw::centre`, `Draw::value` |

| Rule | Why |
|---|---|
| The call is Rust's wherever it comes from; the Halo 1 HUD's hook (`h1-hud-text`) sits outside it and hides the sensor first | a hidden sensor draws nothing |
| What does not read, or an interface bitmap tag with no bitmap, is a gap: logged once by name (`hud: the motion sensor does not work out (...)`, `hud: the motion sensor's draw has no host`), nothing drawn | no guest draw is left to fall back to |
| Each blip's SSE runs under the MXCSR the one before it leaves | the body's operations are the guest's, in order |
| A user whose unit an equipment step has jammed (`sim_objects::equipment_steps::jammed`, read through the user's player at `[[0x004e8c20] + 0xc + 4 * user]` and its record's unit at `+0x2c`, against the game tick `[[0x00510c54] + 8]`) draws the frame and the composite with no blip (`sensor::jammed`) | a jammer blanks the tracker ([Halo 3 equipment](../../../games/h3/equipment.md)); no step jams in Halo 2 |

The host draws the call as one HUD list (`sensor::overlay` builds `native_render::hud_sensor::Sensor`, `hud_sensor::list` makes the items, `place_hud` places them): the guest's target `0x1d` is an offscreen of the list (`OverlayKind::Offscreen`, 64 texels square, cleared to zero at its position in the list), and the final pass samples it (`OverlayTexture::Offscreen`). Every pass is one stage over one bitmap's first image, its PSDEF as `0x00015180` is given translated as every HUD shader's, colour channels written (`0x10101`), the target's alpha never.

An overlay can return to the same offscreen target with a load operation and sample another target drawn earlier in the list. The GPU runs these passes between the surrounding batches. A sealed frame retains the starting pixels for each target it loads. A second rendering of the frame uses scratch targets so it can reproduce the same feedback without writing into the next frame's history.

| Pass | Guest | Into | Blend | Combiner (PSDEF words) | Corners |
|---|---|---|---|---|---|
| Blips | `0x00254200` setup, `0x00254490` | target `0x1d` | ONE, ONE | `t0 * v0` (`[8]` `0x08040000`) | each `BlipDraw` |
| Filter | `0x002549a3`..`0x00254dbb` | target `0x1d` | ONE, SRCALPHA | `r0 = t0 * v0`, alpha `t0.a * v0.a` (`0x18140000`) | `ui_backdrop::wash`: the HUD user's colour (`0x0013927e`, Elite by `0x0022acb4`), uv `0.5 +- 0.5 * value`, x flipped |
| Mask | `0x00254dc0`..`0x00254edb` | target `0x1d` | ZERO, SRCALPHA | `t0` | `ui_backdrop::tint`, uv x flipped |
| Composite | `0x00254ee0`..`0x0025518c` | the HUD | ONE, INVSRCALPHA | `t0 * c0` (`0x18110000`), `c0` the HUD value's byte (`0x001392a9` times `[0x0045dc38]`, truncated) in all four channels | `ui_backdrop::composite`: the centre plus and minus `[0x0045e42c]` with more than one local player (`[0x004ba04c]`), else `[0x0045e3b0]` |

The target's alpha is the clear's zero, so the composite adds the target scaled by the HUD value. The filter pass's stage addresses the border (colour `0x46000000`); its corners stay inside the bitmap for a value up to 1 and the mask clears the target's edge, so the overlay samples it clamped.

Hook (`native_hud::place_sensor`): `HUD_SENSOR_DRAW` before, optional, sitting inside `h1-hud-text`'s hook. Tests: `native_hud::sensor`'s (the call frame, reads, causes), `hud_sensor`'s `a_blips_quad_*`, `a_pulsing_blip_*` and `a_bitmap_not_in_the_texture_cache_*`, `native_render::hud_sensor`'s (the words, the list, its plan) and `ui_gpu`'s `the_motion_sensor_draws_its_target_then_composites_it_by_the_hud_value` (the passes on known bitmaps, read back).

The rest of the HUD draw is in [the HUD draw in Rust](#the-hud-draw-in-rust). A screen effect's draw from the scene is the post's transaction over `0x0002d140`.

### The damage glow

A HUD whose definitions hold a bitmap widget of special type `0x0811`
(`hud_kit_core::damage_glow::SPECIAL`, the Halo 3 converter's
`DAMAGE_GLOW_SPECIAL`) draws a glow on the view's edge for each recent
hit to the user's unit. The walk never lays the marker out
(`walk::target_shown`); the HUD draw finds it (`damage_glow::marked`) and
draws the glow before the definitions' widgets, so it lies under them.

```mermaid
flowchart LR
  D[damage report d9640] --> E[SimEvent::Damage]
  E --> R[sim_objects::recent_hits: tick, player, jpt!, side, shielded]
  W[walk_definitions] -->|marker in a walked definition| G[native_hud::damage_glow::overlay]
  R --> G
  J[jpt! Halo 3 extension: h3_directional_flash_*] --> G
  F[DefaultGlow the HUD's game registered] -->|effect has none| G
  G --> M[damage_glow::mesh: 32 x 24 flat cells over the window]
  M --> H[Host::hud_piece]
  H --> O[HUD list, place_hud]
  G --> K[damage_glow::drawn: the agent read hud.damage]
```

| Input | Read |
|---|---|
| The user's player | `[[0x004e8c20] + 0xc + 4 * user]`, its slot index against each hit's player |
| The game tick and the seconds a tick | `[[0x00510c54] + 8]`, `+4` |
| A hit's flash | its `jpt!`'s `h3_directional_flash_*` for the shielded or unshielded slot (`sim_bridge::tag_store`); with a duration of 0 there, the default the HUD's game registered (below) |
| The fade | the game's transition table for the flash's fade function, `0x0046bd48 + 1024 * function`, linear between bytes (`engine::sim_objects::damage_flash::shape`) |
| The hit's side | the report's direction reversed, in the render camera's axes (`0x004b9da0`: forward `+0xc`, up `+0x18`; right is forward cross up) |
| The view | the render window (`0x004b9dd0`), on the HUD's 640 by 480 frame |

Each live hit, newest first and at most four, is a slot of Halo 3's
`chud_directional_damage` (`hud_kit_core::damage_glow`): centre on the
view's edge in the hit's direction, radius `size` view heights, alpha
`colour.a * inner_scale` at the centre and `colour.a * outer_scale`
outside the radius, both times the fade's transition of the part of the
duration left (`fade(1 - age / duration)`, as Halo 2 fades its screen
flash at `0x00154481`), the raised cosine between. The slots add up and
the sum is scaled to at most 0.3 alpha. Each cell corner takes that sum
as a straight-alpha colour; the cells are flat quads (`Combiner::Flat`),
alpha blended. The mapping from `size`, `inner_scale` and `outer_scale`
is Design, not verified ([hud.md](../../../games/h3/hud.md), "Damage
glow").

#### The default response

A hit whose damage effect carries no directional flash (a weapon of
another game, or a Halo 3 effect that names no damage response) takes
the default of the game whose HUD drew the marker:
`hud_kit_core::damage_glow::DefaultGlow`, registered at startup with
`register_default` and claimed by the marker's special type
(`default_for`). `h3_render::register` registers Halo 3's
(`h3_render::damage_glow::Halo3Glow`: `impact_bullet_slow`'s flash per
class). A HUD whose marker no default claims draws nothing for such a
hit, and `hud.damage` names it (`source: none: ...`).

| Rule | Why |
|---|---|
| A HUD without the marker draws no glow | the engine names no game; the converter adds the marker to a Halo 3 unit's HUD only |
| The default comes from the HUD's game, never from a pair of games | a Halo 1 or Halo 2 weapon under Halo 3's HUD glows as Halo 3's own bullets do; the weapon's tags are not touched |
| `recent_hits` is fed at the damage report, kept 16 deep, and never read by the simulation | output only, as `sim_objects::hud_aux` |
| A hit from straight ahead, behind, above or below sits at the view's centre | it has no side on the screen |
| A glow with no host is a gap, logged once (`hud: the damage glow has no host`) | no guest draw to fall back to |
| Each frame's glow is kept per user (`damage_glow::drawn`: marker, window, slots, cells, placed) | the agent read `hud.damage` ([agent-api-host.md](../../../extensions/agent/agent-api-host.md), "Damage feedback: `hud.damage`") |

Tests: `sim_objects::recent_hits`'s
`a_players_hits_are_kept_with_their_side_and_shield_and_age_out`;
`hud_kit_core::damage_glow`'s `a_flash_fades_by_its_transition_and_ends_at_its_duration`,
`a_hit_with_no_flash_of_its_own_takes_the_default_its_huds_marker_claims`,
`a_glow_sits_on_the_view_edge_on_the_hits_side`,
`the_slots_sum_as_the_shader_and_cap_at_three_tenths`,
`the_mesh_covers_the_view_with_the_shaders_corners`;
`native_hud::damage_glow`'s
`a_hit_from_the_right_is_on_the_right_and_one_from_below_at_the_bottom`,
`the_transition_reads_the_games_table_and_function_zero_is_linear`,
`a_glow_from_the_right_at_1280_by_720_is_a_square_on_the_right_edge`;
`h3_render::damage_glow`'s `halo_3s_hud_marker_takes_the_slow_bullets_flash_by_class`.

## Strings

The string draw `0x0001f070` (`points::STRING_DRAW`; from `0x0001fa50`, 22 call sites, and the HUD's `0x0001fb10`) lays a string out through `0x0013f0e0` and pushes one screen quad a glyph (`0x0001f490`, `0x0001f3a0`, `0x000363a0`). The draw is Rust's (an `implement` hook, `native_hud::string_call`): `render_bridge::native_hud::strings::enter` takes the guest's early returns, lays the string out and the host draws it as text runs over its own glyph pages. The guest's body, its batch and its glyph quads never run; a string the layout does not read panics by name with its site.

A chapter title (`0x0013c780`) asks `0x0013ee20` for its letters before it draws, in the font last drawn with. That cache is the guest's, which nothing here draws from, so the call at `0x0013c8b2` is answered yes (`strings::title_waits`).

```mermaid
flowchart LR
  E[STRING_DRAW 0x0001f070] --> O{text or quads off}
  O -->|yes| X[ret 0x1c]
  O -->|no| C[0x004670c0 moved]
  C -->|cache not made, or no units| X
  C --> L[strings::lay_out: font state, rectangle, UiText::shape]
  L -->|refused| P[panic: strings, cause, site]
  L --> R[Host::rust_string: hud_native::draw_string, place_text]
  R --> X
```

| Part | Guest | Rust |
|---|---|---|
| Call | EAX clip or 0, ECX rectangle or 0, stack `(&end, leading, &units, scale, record +0x58, +0x5c, keep)` | `StringCall::read` |
| Early returns | text off (`[0x0051080c]`), the quads off (`[0x00485602]`); then `0x004670c0` counts the draw, and the glyph cache not ready (`[0x004b62a0]`) or not made (`[0x004b62ac]`), or the units empty, return (`0x0001f07f`..`0x0001f0c4`) | `strings::enter` |
| Site | `0x0001fa50`'s return (`[esp + 0x2034]` when the draw returns to `0x0001faf7`), else the draw's | `StringCall::site`, named in a refusal's panic |
| Font state | `0x004e73a0` font, `a4` wrap bit, `a8` limit, `ac` justification (0 left, 1 right, 2 centre), `b0` colour, `c0` and `c4` shadow, `dc` tabs, `fe` and `0x004e7400` indents (`0x0013edb0`, `0x0013f470`) | `strings::lay_out` |
| Rectangle | ECX's, or the frame less the window's corner (`0x0001f0da`) | the same |
| Glyphs | `0x0013ef40`, `0x0013f700` | `UiText::shape_buttons`; with the wrap bit clear, `UiText::shape_unwrapped` (the line never breaks: a glyph past the right edge is drawn where it falls and stays out of the width a right or centred string is placed by, `0x0013f061` to `0x0013f089`) |
| Units | the scanner `0x0013f5a0`: 0 ends, 10 is skipped, 13 a new line, 9 a tab, `0xe405`..`0xe407` the alignment; every other unit is a character, its glyph the font's character map's (record 0, the font's stand-in, for one it lacks) | `menu_text::MenuText::shape_buttons` and `shape_unwrapped` take every unit (`unlaid_before_metrics` with `scanner`); a menu label keeps refusing the units it does not lay out (`text_unit`) |
| Cut | EAX 0: the window, `(0, 0)` to its height and width; else EAX's rectangle with its top and left at least 0 and its bottom and right at most the window's (`0x0001f0ca`..`0x0001f1ce`). `0x0013f700` cuts each glyph to it, its texels with it, and leaves out a glyph with nothing left; the shadow is the cut glyph one pixel right and down | `strings::cut`; a glyph with nothing left is left out with its shadow (`strings::survives`); the rest keep their quads and each run is scissored to the cut in the frame, a shadow's run to the cut one pixel right and down (`StringRun::cut_of`, `hud_native::build_string`): the same pixels |
| Quads, colours | shadow one pixel right and down, then the glyph (`0x0013f9c2`) | `walk::text_colours`, `walk::text_quads` |
| Material | the batch over the glyph cache with blend mode 0 (`0x000142f0`'s tables) | `OverlayMaterial::text` with that blend (`hud_native::build_string`): the pages' coverage times each run's colour |
| Placement | the bound target and the draw's clip area | `Device::target_extent`, `Device::clip_area` (one rectangle), the fit the guest's draws carry; slot `Hud` in the HUD's scope, else `Ui` |

| Rule | Why |
|---|---|
| Runs keep the quads' order, one run per stretch of one colour | a glyph's shadow under the next glyph stays under it |
| The draw counter `0x004670c0` moves as the guest's draw moves it (`0x0001f0a2`): past the first two returns | a reader of it sees the guest's count |
| A string with no glyph draws nothing and returns | the guest pushes no quad |

Tests: `strings::tests::the_cut_is_the_window_or_the_clip_inside_it`, `a_glyph_past_the_cut_is_cut_and_one_wholly_out_is_left_out`, `hud_native::tests::a_cut_strings_runs_are_scissored_to_the_cut_its_shadows_one_pixel_on`, `menu_text::tests::the_string_scanner_lays_out_every_unit_but_its_controls`.

Not yet ported, each a gap logged once as `strings: <cause> (from <site>)` that draws nothing: the HUD's text widget (`hud`, which the walk draws itself), an end point (`end`), leading (`leading`), a scale past 1 (`scale`), the record's extra words (`extra`), a font past 16 bits (`font`), tab stops (`tabs`), an indent (`indent`), a character limit (`limit`), a unit past 16 bits (`string`), a tab (`tab`), a private-use glyph that is neither a button nor one of the fonts' pictures (`icon`: the alignment tokens; a button, `0xe100`..`0xe131`, and a picture, `0xe000`..`0xe099` (the colour swatches that start the colour picker's rows, the medals), are laid out by the host's `shape_buttons` and an untinted one is white, as the text widget's are, and a font that does not lay one out gives `shape`), a string the fonts do not shape (`shape`: no such engine font, a glyph record past the font's, or a lone surrogate), a colour outside 0..1 (`colour`), a unit or state that does not read (`read`), no host fonts (`no fonts`), and a string the host does not draw. `native_ui_overlay_string_drawn` counts the strings laid out.

## What is kept

A HUD item the overlay does not draw keeps its guest draw and is counted `scene_kept_overlay_<kind>_<cause>` (`native_hud::kept`; kinds and causes in [retire-d3d.md](../../../graphics/retire-d3d.md#r6s-remainder)). A producer counts the item it refuses under the cause its refusal names (`kept::count`, from `hud_overlay::Widget::plan`). Text, the motion sensor's fans and the HUD's screen-effect calls (`0x0022bbc0`) are counted the same way.

## Glyphs

The overlay's text runs sample glyph pages (`native_render::overlay::GlyphPages`, one per engine font). The host fills them from the served fonts and the loaded map's inline pictures.

HUD strings can contain a private character beyond the scanner's U+E4xx controls when the served font supplies its own glyph or the map supplies a sprite. `game_render::hud_overlay::map_glyphs::Source` reads the latter once per map load. Wrapped and unwrapped HUD lines use the same advance, signed offsets and size. `fill_with_map` takes the decoded ARGB4444 pixels from that snapshot for indices with bit 31 set and uses the ordinary font decoder for the rest. A map reload replaces the snapshot and glyph pages together. See [converted HUD messages](../../../games/h1/campaign/text.md#multiplayer-pickup-text).

Menu text path: `render_bridge::native_hud::ui_overlay` reads the widget, `scene_extract::ui` shapes it (`UiText`, `game::hud_overlay::menu_text`) and pushes each glyph's shadow then its face as text runs (`OverlayMaterial::text`). The shadow is the face in black at the run's alpha, moved by the layout scale in canvas pixels (1 at scale 1, `scene_extract::ui::shadow_lift`), so it grows with the window like the face and is drawn once per glyph. The pages are rasterised at the whole scale above the window's (`hud_overlay::atlas_for`: 4x for a 3.5x window), so the text material samples them linearly (`Sampler { point: false }`); a plain glyph's page border is transparent white, so a filtered edge keeps the run colour.

| Symbol | Role |
|---|---|
| `game::hud_overlay::fonts` | reads `font_table.txt` and each font file it names once, through the VFS (the game's font rewrites applied), and shares them: engine font N is line N of the table. It reads the Latin table, not the `font_table_{cht,jpn,kor}.txt` of a CJK language |
| `UiText::unlaid` (`game::hud_overlay::menu_text`) | why a label did not lay out, named in the `menus: unlisted font <cause>` gap: `no_font` (the engine font index is not a line of the table, which the guest indexes as `[id*4 + 0x004e28f4]`, `0x0013ed90`, or the file did not parse), `font_header`, `text_unit` (a code unit the scanner does not lay out, such as the `\|` markup of `0x0013fbd0`), `rect` or `metrics` |
| `game::hud_overlay::assets` | the loaded map's `OverlayAssets`: the glyph pages every list drawn from the overlay shares, new at each map |
| `game::hud_overlay::fill_glyphs` | takes a list and puts every glyph of its text runs into the pages (below) |
| `ui_gpu::OverlayResidency` | writes a page whole when it first appears and, as it grows, only the rectangles of the glyphs added since the version it holds (`GlyphPages::added_since`): each glyph is decoded once and its texels uploaded once |
| `game::hud_overlay::place_menu` | fills a menu's list from these fonts and pages before it places the pass, which draws through `game::hud_overlay::OverlayPass` |

`fill_glyphs` decodes, for each engine font and glyph index not in its page, the glyph from the font (`font::Font::glyph_by_index`) and writes its ARGB4444 alpha times 17 as coverage, under white (`GlyphPages::insert`) or, for a glyph with a pixel that is not white (a button, a medal), under each pixel's colour, each nibble times 17 (`GlyphPages::insert_rgba`). A glyph already in a page is not decoded again, so a list filled again adds nothing and `Ok(())` says the list can draw. The first glyph the fonts do not give is the error (no such font, a bad record, no room in the page). A run whose glyph is missing at plan time is dropped and counted `native_ui_overlay_refused_glyph`; the rest of the list draws.

A text run's combiner (`Combiner::Texture`) multiplies the page texel by the run's colour: a plain glyph's texels are white, so it draws in the run's colour with its coverage, and a coloured glyph (a button, a medal) keeps its own colours. A HUD string drawn through its shader samples the page's colours.

## Not verified

- That any retail HUD shader proves: the corners are predicted from the quad's own vertices with no vertex program, the sampler from the tag's stage states as D3D values, the blend from the implementation's states over `gfx`'s defaults. `mismatch_*` names the first part that differs.
- That an overlay pass (`OverlayPass`) places a quad on the same pixels as the widget pass: it does not snap positions to sixteenths (`raster_position`).

- That every retail widget's Rust layout is the one the game shows: no `hud walk:` panic on retail definitions, and the HUD kit's and a converted Halo 1 HUD's widgets show what their seam answers.
- That the HUD's guest calls reach no D3D call beyond the seams above (**S**: the direct call graph reaches none; the engine's HUD `0x0015ea50` is a virtual call it does not follow), and that the black overlay's fill in the view's window lands where the guest's viewport put its rectangle.
- That the walk's caller reads nothing the walk leaves in a register (**S**: `0x001394b9` loads EAX after each call), and that a widget drawing nothing writes no global (the loop gives such a widget back to the guest).
- That a button glyph proves: a coloured glyph magnified in its page takes each pixel's colour unfiltered, and `text_layout::lines` breaks where `0x0013fd20` does for the characters `shape` takes.
- That the clock `[0x0054d5b8]` does not move between the walk's entry and a widget's draw (a stick's frame is read at the layout).
- That a name the fonts shape lands as the guest's `%s` does, and the UI values' layout (`hud_inputs::ui_value`: bytes 5 to 7 of the player's values at `+0x84`).
- That a text shader resolves and proves (`predict_text` takes one whose only sampled stage is stage 0 with the widget's bitmap, **S**: the glyph cache is bound in its place), and that a run over the host's glyph pages lands on the pixels the guest's glyph cache gives: the pages are rasterised at the display's density and hold coverage alone.
- That a string's quads, the window's pixels plus its corner (`WalkText::origin`), are the frame's pixels the overlay draws in (**S**).
- That the shape's lines are `0x0013ef40`'s for a string that does not wrap, and that a string draws on the pixels the guest's glyph quads covered: the pass takes the target and clip at the draw's entry, and inside a menu canvas `render_aspect` picks a fit per guest quad (**S**: text quads take the canvas's).
- That the string draw's callers read nothing it leaves in EAX, and that skipping its batch leaves no device state a later guest draw reads (**S**: each batch begins with its own state).
- That the plain-text batch's combiner is the glyph's texture times the vertex colour: a run samples the pages' coverage alone (a private-use glyph, the only coloured ones, is the guest's).
- That the 12 widget quads a frame `refused` counted in a 16-bot game were not `texture` too; `refused_<cause>` names them.
- That the measure's callback sees the glyphs `shape` gives and no others (a space has none), and that `_ftol` at `0x00322b0c` truncates.
- That `0x00016a90` changes no state when `0x0013a690` is given 4 (**S**: its result is read only for an argument of 3).
- That the navpoint, waypoint, training and indicator shaders prove: each is checked as a widget's is, and `mismatch_*` names what differs.
- That the outline `0x0024f0fc`'s six quad calls are all the outline's (**S**).
- HUD pixel parity on the lab. From the same saved camera and tick, capture `render.frame` with `impl.render.native` off and on. Compare empty, partial and full ammo and shield meters, a flashing ammo count and a two-colour waypoint emblem, including a split-screen view and a scaled display copy. Compare RGBA in each widget rectangle and check `render.stats` for bitmap and text reservations, display recordings and zero fallback or failed recordings for the exercised widgets.

## Related

[native-post-hud.md](../post/native-post-hud.md), [native-ui-producers.md](native-ui-producers.md), [native-menus-overlay.md](native-menus-overlay.md), [hud-kit.md](../../../tools/hud-kit/hud-kit.md), [hud-editor.md](../../../tools/hud-edit/hud-editor.md).
