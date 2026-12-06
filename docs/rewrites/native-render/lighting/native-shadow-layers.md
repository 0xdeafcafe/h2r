# Native shadow layers from the scene

Status: Built. A shadowed dynamic light draws layers 10, 11 and 14 from native groups in the one frame; an object's shadow is the frame graph's object-shadow stage. Retail's object filter (`0x000222a0`) has no native pass, and pixel parity is not verified.
Code: `crates/rewrites/native-render/src/shadow_look.rs`, `shadow_gpu.rs`, `light_models.rs`, `light_gpu.rs`, `crates/rewrites/scene-extract/src/light_groups.rs`, `crates/rewrites/render-bridge/src/native_shadows.rs`, `crates/extensions/game-render/src/native_lights_glue.rs`, `native_lights_glue/host/shadow.rs`, `native_shadows_glue.rs`. Tests: `native_render::shadow_look`, `light_gpu`, `scene_extract::light_groups`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

| Layer | Role | Drawn by |
|---|---|---|
| 10 | casters (depth map on target 9) | a shadowed light's caster run (`native_lights_glue/host/shadow.rs`), `shadow_look` pass |
| 11 | receivers, sampling the frozen map | the receivers' run, `shadow_look` pass |
| 14 | receivers without shadow inputs | the same, into target 1 |
| an object's shadow (layers 10, 11 and the filter of `0x00032350`) | its caster tile and its layer-11 receivers | the object-shadow stage (`frame_graph::shadows`, [vibey-lighting-sun.md](vibey-lighting-sun.md)) |

```mermaid
flowchart LR
  L[selected light, shadow byte kept] --> C[layer 10 casters into target 9]
  C --> F[freeze the map]
  F --> R[layer 11 receivers sample it]
  R --> O[layer 14, then 12 and 13]
  S[object shadow groups in the scene] --> T[object-shadow stage: sun tiles]
```

No guest layer runs. A light's shadow layers draw from groups the game
host builds; an object's shadow groups (`FrameScene::shadow_groups_of`)
give the object-shadow stage its receivers (`sun_casters::receivers`).
`native_render::shadow_look` compiles every pass from tags.

Evidence labels as in [docs-style.md](../../../meta/docs-style.md): **E**
(`h2 disasm`), **Code**, **S**, **Design**.

## How it works

### What the guest does around the three layers

Three callers draw the layers, each through the layer begin `0x00044370`
(EDI the layer), the layer draw `0x00044550` and the layer end
`0x000445d0` (**E**).

| Caller | Order | Filter |
|---|---|---|
| The light passes `0x00031170` | projection `0x00048ee0`; begin, draw, end of 10; target, `0x000496f0`, stencil mode, draw, end of 11; `0x00030ed0`; 14; 12; 13 | none |
| An object shadow `0x00032350` | constants `0x0004a1e0`; projection; both lists' layer bits checked; begin, draw, end of 10; `0x000222a0`; target, `0x000496f0`, stencil mode, draw, end of 11; tail `0x0004a780` | `0x000222a0` |

- **The target** (**E**, `0x00044408`..`0x000444ad`). For layer 10 the
  begin binds target 10 when pass flag bit 4 is set and bit 5 clear, and
  clears its colour; otherwise target 9, and clears depth and stencil.
  [native-shadows.md](native-shadows.md) has the clear values.
- **The raster state** (**E**, `0x000495e0`, reached from the begin's
  jump table for layer 10). Four device writes: the depth clip control,
  one of two words by pass flag bit 4; a render state chosen by the byte
  at `0x0047fe84` (**S**: which state; a trace of the setter
  `0x003f5a60` names it); solid polygon offset on; and the offset's
  constant and slope from two floats of the image. Each is also stored
  in the game's state words at `0x004b8344`, `0x004b8464`,
  `0x004b8340`, `0x004b8334` and `0x004b8330`. The end's `0x000496a0`
  clears them.
- **The compare** (**E**, `0x000496f0`). Before layer 11's draw: the
  shadow function `GREATER` (state word `0x004b846c`), the depth clip
  control, and one state from `0x005093b4`. The end's `0x00049740`
  sets the function back.
- **Stencil** (**E**). `0x00015370` takes a mode in BX and stores it at
  `0x00467010`; mode 0 is one write that turns the stencil test off.
  The begin passes mode 0 for every layer but 1 and 3, and the callers
  pass 0 before layers 11 and 14. The geometry handler `0x0004d0b0`
  calls `0x00015370` twice, both under a test that the layer is 1 or 3.
  So nothing the layer machinery runs gives a shadow layer's draw a
  stencil test. **S**: no template pass of layers 10, 11 or 14 sets a
  stencil state through its own state block (slice 2's tag census
  answers it).
- **The filter** (**E**). `0x000222a0` is one call of the blur
  `0x000211a0`: EAX the mask target 10 as the source, target 11 as the
  first destination, the "other" word unset (so the source), and target
  10 as where the result is copied when the last quad wrote elsewhere
  (`0x000351a0`). Its combiner byte is set with strength and `y` zero,
  the combiner `engine::glow::blur_combiner` makes. Its eighth stack
  word is set, and `0x000211a0` passes that word to the quad draw
  `0x00034a90` as its tenth argument (`0x000212af`..`0x000212e7`).
  `0x00032350` calls `0x000222a0` after the end of layer 10 whether or
  not the begin drew.
- **Who reads the targets.** The filter's quads read 10 and 11. Layer
  11's receivers read target 9's depth through engine texture 13 or the
  filtered target 10 through engine texture 8. Nothing else reads them
  (**S**: a `render.frame` of the gate corpus with `draws` shows every
  draw that binds either header).

### The compiler

`native_render::shadow_look` compiles layers 10, 11 and 14 by
implementation, vertex shader and vertex classification, the way
`native_render::light_look::compile_light` does for layers 12 and 13: the
template pass's vertex microcode over the stream's declaration, its
pixel side through `shaders::psh`, and its state block.

| Layer | Geometry | Implementations | Inputs beyond the material |
|---|---|---|---|
| 10 | structure | 2 | the projection block in `c[40..48]` |
| 10 | models | 0 (the colour mask), 1 (depth) | the same, node rows at `c[50..]`, the section's decompression rows |
| 11 | both | 0 to 6 | the projection block; engine texture 13 as a D24 shadow stage, 10 the gel, 8 the filtered mask |
| 14 | both | 0 | none of the shadow's |

- **The projection** comes from `LightGroup::projection`, read at the
  layer's build after `0x00048ee0` wrote it. The compiler never reads
  the block from the guest.
- **Casters.** The geometry chooser `0x00030cd0` picks the
  implementation ([native-shadows.md](native-shadows.md), "Caster
  enumeration and projection"); the entry carries it
  (`LightBinding::implementation`). The pixel side is the pass's own,
  so a material's alpha kill cuts the silhouette as retail's does.
- **Receivers.** Each stage that binds engine texture 13 becomes
  `shaders::psh::shadow::Shadow` with `DepthFormat::D24` and the
  function `GREATER`, with the stage's own filter and addressing. Engine texture 10 binds the light's gel
  ([native-gels.md](../objects/native-gels.md)) and 8 the frozen colour mask. The
  blend, alpha test, depth test and channel writes are the pass's
  state block; [native-shadows.md](native-shadows.md), "Application
  and layer 14", lists what each implementation leaves. Implementation
  5 is not in that list (**S**: slice 2's tag census shows whether any
  material selects it; unselected, it compiles from its template like
  the rest).
- **Layer 14** compiles as a receiver without shadow inputs, into the
  colour surface of target 1 with the view's shared depth surface. Its
  geometry carries no shadow projection, so `shadow_look` refuses a
  shader that reads `c[40..48]` there.
- **Geometry.** Structure entries draw from the world's parts
  (`native_lights_glue`'s `Held`). Model entries draw from the per-map
  model parts the light passes build (`native_render::light_models`);
  the map worker adds the vertex shaders that layers 10, 11 and 14 of
  each part's material name, so each has a vertex buffer for its
  classification.
- **Refusals** are named (`light_look::LightRefusal`): a program that does not translate, any engine
  texture in a caster, a state the pipeline does not model, or a
  classification with no buffer.

### A dynamic light's layers in the one frame

In the one frame no guest layer runs. A selected light with its shadow
byte draws layers 10, 11 and 14 from groups the game host builds
(`native_lights_glue/host/shadow.rs`; the byte, the groups and the
choosers are in [native-lights.md](native-lights.md), "Dynamic shadows
from a light"), through the same `shadow_look` programs and light stage:

| Step | Target | Frame graph |
|---|---|---|
| clear depth 1, stencil 0 | target 9 (512x512) | `Bind(Slot(STATIC), Game(9))`, `Clear` (`MAP_CLEAR`) |
| layer 10 casters, `c[40..48]` | target 9, the map's viewport | the casters' run (`caster_view`) |
| freeze the region as depth bits | per copy | `Freeze` stage (`frozen_size`) |
| layer 11 receivers | the view's targets | the receivers' run, `shadow_map` the frozen map |
| layer 14 | target 1 | `Bind(Game(1), SceneDepth)` |
| layers 12 and 13 | the view's targets | the lit run, shadowed constants |

A light with no layer-10 caster draws unshadowed, as `0x0003119b` drops
the byte.

## Interfaces

- **In.** The light's caster and receiver groups
  (`native_lights_glue/host/shadow.rs`), the world's parts and
  `native_render::light_models`; for an object, `FrameScene::shadow_groups_of`
  and `entries_of`.
- **Out.** The light's frame-graph steps (the table above); the
  object-shadow stage's tiles.
- **Agent API.** No method of its own. `render.capture {pass}`,
  `render.compare` and `render.sun_tiles` read the result
  ([agent-api.md](../../../extensions/agent/agent-api.md)).

## Rules and limits

- A light with no layer-10 caster draws unshadowed.
- Model casters need `native_render::light_models`; an entry with no
  resident part does not draw.
- Retail's object filter (`0x000222a0`) is not drawn: the object-shadow
  stage gives an object's shadow its own edge.
- No value read from the image is written into the repository: the
  offset's floats, the clip words and the clear values are read from the
  running game.

## Evidence

- **E** `0x00044370`: the layer-10 target choice and clears, the jump
  to `0x000495e0` and `0x000496f0`, the stencil mode at its end.
- **E** `0x000495e0`, `0x000496a0`, `0x000496f0`, `0x00049740`: the
  writes listed under "What the guest does".
- **E** `0x00015370`: mode 0 turns the test off; the mode is stored at
  `0x00467010`. `0x0004d0b0` calls it at two places, each after a
  compare of the layer with 1 or 3.
- **E** `0x00032350` (`0x00032949`..`0x000329de`): the object chain's
  order, and that `0x000222a0` is called outside the begin's branch.
- **E** `0x00031170` and `0x00030ed0` do not call `0x000222a0`.
- **E** `0x000222a0`: a single call of `0x000211a0`; `0x000211a0`
  hands its eighth stack word to `0x00034a90`.

## Not verified

- Whether a dynamic light ever sets pass flag bit 4 without bit 5, and
  so draws a colour mask.
- Which render state `0x000495e0` sets from the byte at `0x0047fe84`,
  and whether `gfx::state` models it.
- That no template pass of the three layers sets a stencil state, and
  which receiver implementations the disc's materials select.
- Pixel parity and timing.

## Related

[native-shadows.md](native-shadows.md), [native-lights.md](native-lights.md), [vibey-lighting-sun.md](vibey-lighting-sun.md), [framescene.md](../../frame-scene/frame-scene.md), [native-gels.md](../objects/native-gels.md), [shaders.md](../../../formats/shaders/shaders.md), [agent-api.md](../../../extensions/agent/agent-api.md).
