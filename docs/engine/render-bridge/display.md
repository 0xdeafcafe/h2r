# Retiring D3D: movies, frames outside a game view and the display (R8)

Status: Partly built. The frame step, the movie's picture and the present (in the frame step and the three frame loops outside it, made in Rust with no guest present) are native, the frame wait calls no D3D entry, and every render target and depth surface is the frame graph's, by role. The guest's view entries are Rust ([render-loop.md](../engine/render-loop.md#one-frame)), so the view setup, the view end, the frame tail and the frame's finish under them do not run.
Code: `crates/engine/render-bridge/src/render_frame.rs` (the frame step), `render_frame/publish.rs` (the present), `crates/platform/bink-hle/src/display.rs` and `crates/engine/render-bridge/src/native_movie.rs` (the movie), `crates/extensions/game-render/src/movie_display_glue.rs` and `hud_overlay::place_movie` (the glue), `render_frame::loop_present` (the frame loops' present), `one_frame.rs` (the view entries), `frame_tail.rs` with `hud_overlay::place_tail` and `frame_scene::OverlayKind::Hold` (the freeze frame), `view_setup.rs` (the view arithmetic), `native-render/src/frame_graph/targets.rs`, `native_targets::role`, `d3d::Device::make_target` and `d3d::threaded::owner::TargetStore` (the graph's targets), `residual_census::REGISTRY` (the rows). Tests: in each, `a_frame_with_a_screen_effect_makes_no_d3d_entry` and `uncovered_tails_are_refused_by_name` (`frame_tail.rs`), `the_transform_is_the_bodys_arithmetic` and `the_viewport_scales_the_window` (`view_setup/tests.rs`), `the_graph_owns_its_targets_across_frames` (`frame_graph/targets.rs`), `a_held_texture_survives_into_the_next_frame` (`native-render/src/ui_gpu.rs`), `the_frame_wait_is_outside_the_render` and `the_frames_own_calls_are_named_rows_inside_and_outside_the_frame_step` (`residual_census.rs`), `the_present_is_made_in_rust_not_called` (`render_frame.rs`), `a_changed_display_is_latched_as_the_guest_latches_it` (`render_frame/publish.rs`) and `a_native_display_takes_the_picture_and_leaves_the_guest_texture_alone` (`crates/platform/bink-hle/tests/synthetic.rs`).
Switch: `impl.render.native` (on), listed in [switches.md](../../runtime/switches.md). Off, the frame is the guest's and the movie fills and draws the guest's texture.

Slice R8 of [retire-d3d.md](../../graphics/retire-d3d.md). `render_frame_and_present` `0x00223240` is Rust: the frame step calls each part of the guest's frame in its order, so each part goes native in place. The exit: from boot to gameplay and back to the menu, `render.residual`'s `d3d_entries` grow only under `outside_render`. R7 owns the menus, R6 the HUD; R8 takes the frame itself, the movie, and what neither draws.

```mermaid
flowchart LR
  F[0x00223240 frame step] -->|world| V[0x002234e0 views]
  F -->|otherwise| O[0x002232a0 outside a view]
  O --> M[0x00156040 movie tick]
  M --> D[native movie draw]
  D --> OV[overlay pass]
  F --> W[0x0012b2e0 frame wait]
  W -->|caches idle| P[present in Rust: blit, latch, counter]
  P --> S[scene seal: the swap]
```

## The frame step

`render_bridge::render_frame::RenderFrame` implements `RENDER_FRAME` (**Code**, the guest's body at `0x00223240..0x0022329f`):

| Step | Guest call | When |
|---|---|---|
| 1 | `0x00068290`, the UI's world skip | engine globals active: `[0x004e6948]` set, its `+0x1120` byte set, its `+2` word not `0xffff` |
| 2 | `0x002234e0`, the views | the skip returned 0 |
| 2 | `0x002232a0`, the frame outside a view | otherwise |
| 3 | `0x0012b2e0`, the frame wait | always |
| 4 | none: `0x00013f10(0, 0)`'s writes in Rust ([below](#the-final-display)) | both cache countdowns (`0x004e6470`, `0x004e64a0`), read after step 2, at or below 0 |

`render_frame::next` is the table as data (`Action::Call`, `Action::Present`, `Action::Return`), tested against the guest's order; `render_frame::after_call` is the step each call returns to. Steps 1 to 3 are `call_guest_named` from the frame's own stack; step 4 is `render_frame::publish::present`, so the frame never enters the guest's present and its `Swap`. The frame returns to its caller after the last step with the present's EAX.

Every other feature's hooks on `RENDER_FRAME` (render timing, the bots' pads, the map slots) still run around it. The render-private stores enter and leave inside it, as the render rows `At::FrameStart` (before step 1) and `At::FrameEnd` (after step 4, before the return). A light host's `sim-frame` owns the point, so the frame step is not added there (`crates/apps/boot/src/lib.rs`).

The frame wait is outside the render: the wait (`render_bridge::frame_wait`, a Rust override) calls no D3D entry, and the vblank callback `0x00014280` it delivers only counts. What other threads call while it yields is theirs, not the frame's.

Besides the present, the step replaces no callee by itself. What makes a frame native is the step's callees: the views' stages ([retire-d3d.md](../../graphics/retire-d3d.md), R1 to R5), the overlay's producers (R6, R7) and the movie (below).

## Movies

Playback mode adds two overrides to the Bink API's ten ([bink-hle.md](../../platform/bink-hle/bink-hle.md)), so the screen-quad batch the draw would begin never runs ([native-ui-producers.md](../native-render/ui/native-ui-producers.md)):

| Guest | Guest body | Native body |
|---|---|---|
| `0x001568d0` decode and blit | `BinkDoFrame`, `BinkNextFrame`, lock the texture (`0x003fad50`, `0x003fdbc0`), `BinkCopyToBuffer` | `BinkDoFrame`'s and `BinkNextFrame`'s bodies on `[0x004e9194]`; EAX 0 |
| `0x00156960` draw | one screen quad (`0x00035b90` with the record at `0x004e91c4`, `0x000363a0`), then `0x0001e930(1)` when `0x004c1a18` is set | the quad and the decoded picture to the host (`bink_hle::MovieDisplay`) |

The guest's texture is never locked or written. The quad (`bink_hle::display::movie_quad`, **Code** `0x00156960..0x00156a79`) is the guest's integer arithmetic over the rectangle at `0x00485a8a` (top, left, bottom, right): with start flag bit 4 the rectangle's edges, otherwise the movie at its own size, centred, `(span - size) / 2` to `(span + size) / 2` from 0, halved toward zero. Every movie the game starts (intro `0x1c6`, attract `0xe`, credits `0x40c`) is centred. Corner 0 is the top left, then clockwise; coordinates run from 0 to the movie's size in texels; each corner is white.

`render_bridge::native_movie::overlay` reads the record as the begin reads it (`native_render::hud::Record`) and makes one `MovieFrame` item over the 640 x 480 canvas: corners through the begin's screen transform and the full-screen viewport (`native_render::hud::text_quad`), coordinates as the texels of the guest's texture over the picture's size, the record's blend, filter and address mode, `Combiner::Texture`, red, green and blue writes. `hud_overlay::place_movie` places it as an overlay pass at the guest's point in the frame, with the UI fit the guest's draws carry there; the pass uploads the picture first (`OverlayResidency::sync_movie`: a `Bgra8Unorm` texture of the picture's size, written when the frame number moves, kept across a map change).

A draw the overlay refuses (the record or its bitmap does not read, keeps the caller's state, binds another stage, has a second constant block or a pixel offset, or the screen quads' viewport `0x00485648` is not the full screen) or the device does not place is `unimplemented!("movie ...")` in `movie_display_glue`. A frame the bink HLE never hands over shows nothing, since no guest texture is behind it, and is counted in `render.stats`:

| Counter | Cause |
|---|---|
| `native_ui_movie_placed` | placed |
| `native_ui_movie_refused_picture` | no frame decoded for showing (logged once) |
| `native_ui_movie_refused_host` | no display installed (logged once) |
| `native_ui_overlay_movie_frames`, `native_ui_overlay_refused_movie` | items the overlay drew, and those with no upload |
| `native_ui_movie_decoded`, `native_ui_movie_converted`, `native_ui_movie_pictures` | the `.bik` player's frames decoded (shown or dropped), converted to BGRA, and handed to the display as new pictures ([bink-hle.md](../../platform/bink-hle/bink-hle.md#behaviour), "What is decoded") |

The tick `0x00156040` is the movie's: the service's stop path (`0x001565a0`, `0x001565e0`) releases the guest's texture, and the start `0x00156090` creates it.

## Frames outside a game view

`one_frame::menu` builds a full-screen view for the menus, loading screen and movie. The scene graph clears to the view colour and draws the overlay stages. The loop view seals at its own present. [One frame](../engine/render-loop.md#one-frame)

The view setup `0x000132d0(view)` and the view end `0x00013c20()` are called only under the four view entries (callers `0x0002c990` in `0x0002c8a0`, `0x0002cafd` in `0x0002ca00`, `0x00013c60` in the view end, and `0x0002bc1b`, `0x0002c755`, `0x0002c863` in the game views), so they do not run.

## The view setup and view end

Both are cut with the frame ([render-loop.md](../engine/render-loop.md#one-frame)): the frame graph binds and clears the frame's targets. `render_bridge::view_setup` keeps the setup's view arithmetic, read from guest memory, which the ocean reflection and the target bind use:

| Guest | Rust |
|---|---|
| `0x00012fa0`: the view-projection rows (`0x00012d50`, BL 0), the view's words from `+0xc4` and `+0x18`, the window's screen mapping, 48 words to `c[-96]` | `view_setup::transform` |
| `0x00014bc0`'s viewport: 128 square for view kind 2; 640 x 480 on the screen target with `+7`; else the window times the scale (1.0 on the screen target), each `_ftol`'d | `view_setup::viewport` |
| the screen target `0x00025960` (`0x14`, `0x12` or -1) | `view_setup::screen_target` |
| the cache's surface `0x0001dcf0(n)` (`0x004b4b58 + 0x98 * n`, its `+0x18` when `+0x88` is set, `+0x95` clear and `+0x78` above 0, else null) | `view_setup::cached` |
| the clear colour `0x00131ed0`: red, green and blue times `[0x0045dc38]`, each `fistp`'d to a byte | `view_setup::pack` |

**S**: that the FPU's precision makes the product of two floats exact in `0x00131ed0`'s `fistp` (it is in 53 or 64 bits).

Three frame loops run outside `0x00223240` (**Code**):

| Loop | View | Then |
|---|---|---|
| `0x0012b6f0` (`ret 4`) | `0x0002ca00` with the callback `0x002233a0` | the frame wait, the present at `0x0012b784` |
| the map load, movie playing (`[0x004e9194]` and `[0x004e9188]` set) | `0x002232a0` at `0x00163a1a` | the frame wait, the present at `0x00163a28` |
| the map load, after it | `0x002232a0` at `0x00163acd` | the frame wait, the present at `0x00163adb` |

Their presents are the only guest calls of `0x00013f10`. `render_frame::loop_present` implements `points::RENDER_PRESENT`: the present's writes as in the frame step, the swap counted for the next vertical blank (`frame_wait::swapped`; no scene is open outside the frame step), then the guest's `ret 8` with the counter's high dword in EAX. `render_frame::Stats::loop_presents` counts them.

The frame's own calls:

| Row | Entry | Status | What it still holds |
|---|---|---|---|
| `views` | `render_game_views` `0x002234e0` | Rust | nothing: `one_frame`, a named gap past the records |
| `outside_view` | `0x002232a0` | Rust | nothing: `one_frame`, a named gap |
| `frame_loop` | `0x0012b6f0` | `kept` | nothing below its view `0x0002ca00`: `one_frame`, a named gap |
| `present` | `0x00013f10` | `kept` | nothing: the present is made in Rust ([below](#the-final-display)) |

## The final display

`render_frame::publish::present` is the present `0x00013f10` with first argument 0, which asks no readback and runs from `0x000140e6` (**Code**):

| Guest | What | In Rust |
|---|---|---|
| `0x00013d80` | with an image `[0x005093c8]` set, its CPU blit into the rectangle at `0x005093c0` of the back buffer ([below](#the-back-buffers-blit)) | one overlay picture over the frame |
| `0x003f9df0(1, 1)`, `Swap(0)`, `0x003f9df0(1, 1)` | the back buffer scale and the swap | the scene's seal (`scene_step::seal`, after `RENDER_FRAME`), which counts the swap (`frame_wait::swapped`) |
| `0x00014110..0x0001412a` | `[0x00485acc]` against `[0x00467008]`, byte `[0x00485ad0]` against `[0x0046700c]` | the same test |
| `0x0001412c..0x00014163` | the encoder latch `[0x00408640]` clear or `[0x00408638]` not the option: `AvSendTVEncoderOption(miniport, 0xb, option, 0)`, then the latch 1 and the option | the latch written; the host display has no TV encoder |
| `0x00014169..0x0001418d` | the flicker filter `0x003f8c70`, then `[0x0046700c]` and `[0x00467008]` latched | the latches written; the host display has no flicker filter |
| `0x00014196..0x000141b7` | the present counter `0x00485aa0`, 64-bit, +1; EAX its high dword; `ret 8` | `engine::render_loop::tick_writes::present_counter`, EAX the same |

- **The vblank.** The swap's count (`frame_wait::swapped`) gives the next vertical blank's record its swap count and `D3DVBLANK_SWAPDONE`, which `0x00014280` records. The same call ticks the frame clock (`timeline::frame`).
- **The gamma ramp.** The view begin's brightness update (`0x00012bb6..0x00012d0d`) builds the ramp from the game's brightness setting (`display::ramp`) and makes it the display's (`frame_types::display`); the present applies it when it copies a frame to the window (`gfx::display_gamma`). The present reads no device.
- **The frame wait** is step 3 and runs before the present.
- **Readbacks.** The present's four callers (`0x00223296`, `0x0012b784`, `0x00163a28`, `0x00163adb`, **Code**) all push `(0, 0)`, so its surface lock and copy (`0x00013f21..0x000140e4`) never run. A call with one (`publish::readback`) is `unimplemented!`.

### The back buffer's blit

`0x00013d50` (the disc-error screen's three calls, `0x002134ef..0x0021359d`) sets an image of one byte a pixel `[0x005093c8]`, its rectangle `0x005093c0` (top, left, bottom, right, 16 bits each) and a scale `[0x005093cc]` (`0x55`). The present's `0x00013d80` (**Code** `0x00013d80..0x00013f0e`) then locks the back buffer and writes each byte times the scale, clamped to 0..255, into all four bytes of its pixel, when the rectangle is inside 640 x 480.

`render_frame::blit::read` makes the same pixels as a BGRA picture; `blit::overlay` draws it as one `MovieFrame` item over the 640 x 480 canvas, point-sampled, no blend (picture id `0x00013d80`, its frame a hash of the texels so the upload moves only with the picture). The present places it through the host's `publish::PlaceBlit` (`hud_overlay::place_blit`, registered by `render_glue` with the GPU overlay), unfitted over the bound target. No host, or a host that refuses it, is `unimplemented!` by cause. The guest's `0x00013d80` is declared replaced in every profile (`render_unreached::LIST_BUILDERS`, `RENDER_PRESENT_BLIT`) and so is the present that alone calls it, so the lift leaves both bodies out ([lift-pruning.md](../../recompiler/emit/lift-pruning.md)).

**S**: that the guest's own checks on the back buffer (its size against `width * height * 4`, the lock) always pass, since the device's back buffer is the linear guest-size one.

## Rules and limits

- No guest fallback for a movie frame: the native draw skips the copy, so a refusal is a named panic, and a missing picture or display a counted blank frame.
- The combiner is `Combiner::Texture` with white corners. **S**: that the begin's combiner reduces to the texture for this record (the text path makes the same assumption).
- `0x004c1a18` is left as it is: the native draw sets no state, so it has none to restore.
- The frame step holds a named continuation across each guest call of the frame, as `sim-frame` does.
- The present skips `0x003f9df0(1, 1)`. **S**: that nothing sets another back buffer scale for the next frame to inherit.
- The frame tail `0x00013b90` is called inside `render_views` before the present, so it is cut with the frame. Its freeze frame does nothing unless `0x0001fd20` returns a record with `+0xa4` above `[0x0045dbd8]` ([below](#the-frame-tail)).

## The frame tail

`0x00013b90` (`ret`, **Code**) is a freeze-frame cross-fade: the frame is copied once into target `0x12` and then blended over the frames after it while the fade lasts.

| Guest | What | D3D entries |
|---|---|---|
| `0x0001fd20` | the record `[0x005093e0]` (`+0xac` live), its fade `+0xa4` from the clock `[0x004858a0]` and `+0xb8`, `+0xbc`; no calls | none |
| `+0xa4` at or below `[0x0045dbd8]` | return | none |
| `+0xa0` set, `[0x004b5690]` 0 | `0x0001dc40(640, 480)`, EBX `0x12`: the cache's allocation `0x0012d400` (evicts with `0x0012c600`; when full, within the budget `0x00223bb0`, `CDevice_KickOff` `0x003fac30` and `SwitchToThread`), a fill `0x002d15da`, the header `0x0001df20` | `KickOff` when the cache is full |
| `+0xa0` set, target `0x12` live (`0x0001de20`) | the copy `0x000351a0([0x004858b8], 0x12)`, then `0x0001fd00` (`+0xa0` = 0); refused: `0x0001fcd0` (the record zeroed, `[0x004b569d]` = 1 when `[0x004b5690]` is set) | the target switch `0x00014bc0` (through the native select `0x0001cd30`, then `0x003fdb20` and `SetViewport` `0x003f8100`), `SetTexture` through `0x00014f60`, render states `0x000222d0` (`0x3b`, `0x3c`, `0x90`), `0x003f59b0(0)`, `0x003f53d0(0)`, the combiner `0x0001ccf0`, the vertex program `0x0001c590`, then `0x00034a90`'s states and fan |
| always, after | the composite `0x00022070(+0xa4, +0xa8)`: an alpha from both through `0x00372d48` (`pow`), packed `<< 24` into the PSDEF constant `0x00485014`; target `0x12` over `[0x004858b8]` with blend mode 7 | `SetTexture`, the combiner, `0x00034a90`'s states and fan |

The Rust frame calls `one_frame::tail::finish` after its final view. It updates the fade record and submits the active freeze frame through the overlay stage ([render-loop.md](../engine/render-loop.md#one-frame)).

| Guest | Rust |
|---|---|
| `0x0001fd20` | `fade_record::update`, EAX 0: every write and register as the guest's body makes them, the stack slots and x87 marks included. The x87 blends run on the x87 crate's model under the caller's control word, the SSE under its MXCSR with x86's NaN rules and sticky flags; an operand either cannot make exactly panics (`x87`, `simd`) |
| no record, or `+0xa4` at or below `[0x0045dbd8]` | return |
| `0x0001dc40`, `0x0001de20`: target `0x12` | never allocated; the cache's drain does not run |
| the copy `0x000351a0` | an `OverlayKind::Hold` of texture `0x12`: the bound target copied whole into a texture of its size and format, kept across frames in the overlay's residency (`ui_gpu::OverlayResidency::hold`), one per target copy |
| `0x0001fd00`, `0x0001fcd0` | the same writes: a placed pass is the copy's success, a pass the host did not place its refusal |
| the composite `0x00022070` | a quad over the display rectangle sampling `OverlayTexture::Held`, each corner its own pixel; the guest's combiner block (`frame_tail::composite_words`, alpha from `frame_tail::composite_alpha`), blend mode 7, all four channels written |

`hud_overlay::place_tail` binds the frame graph’s scene targets and places the list as one unfitted overlay pass. A frame with no copy samples the texture an earlier frame kept.

`frame_tail::setup` reads the display rectangle used to divide the views and the blend-mode tables. An empty rectangle, an unsupported blend or an unreadable word names the missing input.

`frame_tail_refused_pass` counts a pass the host did not place (a pending copy is then refused as `0x0001fcd0` refuses it); `frame_tail_refused_hold` a copy with no texture or over a target that cannot be copied, `frame_tail_refused_held` a composite whose held texture or combiner the GPU did not take.

**S**: that nothing else reads target `0x12`; that the state the guest's copy and composite leave (texture stage 0, the stage caches, the viewport) is not read before the next frame sets its own.

## The frame's finish

`0x00013cd0` (`ret`) has three callers, all under the four view entries: `render_views` `0x0002b6f7` after the tail, `0x0002c9e9` in `0x0002c8a0` and `0x0002cb14` in `0x0002ca00`. It is cut with the frame and does not run: its stage, index-buffer and pixel-shader resets only fed the guest device.

## The water end

`0x0003c3c0` (two stack arguments, `ret 8`, AL 1), the late passes' call after layer 6 (`0x0002c132`), is Rust with the native renderer (`render_bridge::water_end`, placed by `native-water`, `points::WATER_TEARDOWN`). The late passes pass `(1, al)`, AL the setup wrapper `0x0003ba90`'s, when bit 4 of `0x004b9fe0` is clear, and `(0, 0)` when it is set. No guest body runs.

| Guest (Code, `0x0003c3c0..0x0003c3f6`) | Rust |
|---|---|
| the active BSP `[0x004e0348]`'s water definition count `+0x214` at or below 0 | `End::NoWater`: return |
| the first definition `[bsp + 0x218]`'s `+0x7c` equal (`ucomiss`) to `[0x0045dbd8]`, 0.0 | `End::Still`: return |
| the first argument's byte 0 | `End::NotDrawn`: return |
| otherwise the ocean | `End::Ocean`: the ocean's steps |

A gate's return leaves EAX the BSP pointer under AL 1 and ECX the count, as the guest's does.

Where a person gave the level's open sea another game's water, the world has it in its water pack and the ocean is not drawn: `OceanHost::is_replaced` says so, the call returns as at a gate, and `ocean_replaced` counts it ([water.md](../native-render/water.md#the-open-sea)). With no style, or with `original`, the host says no and every step below runs.

The ocean (Code, `0x0003c3ff..0x0003c632`) is `render_bridge::water_end::ocean::run`, called inline by the water end, which then returns as the body does (`mov al, 1`, `ret 8`, the caller's EBX, ESI, EDI and EBP). It makes no guest call: the body's draw-state helpers, its shader begin `0x0001bbf0` and its quad call are replaced by one native draw of the ocean's pass compiled from the map.

| Step | Guest | Made by |
|---|---|---|
| grid | `0x0003ca90(eax = definition)` with `0x0003c9a0` and `0x00030bf0`: a zero `+0x7c` returns; else the camera's basis (`0x004c1b68`), the grid's model rows (`0x004c1b38`) and visibility quad (`0x004c1b08`) from the raster's aspect ([high-resolution-widescreen.md](../native-render/post/high-resolution-widescreen.md)) | Rust (`engine::ocean_grid::grid`, SSE and x87 models under the caller's MXCSR and control word), the aspect widened by `ocean::grid_lens` (render-aspect's view lens) |
| occlusion gate | `0x0003c270(definition)`: the water's entry (class 5) in the flare visibility array (`0x000209b0`), closed when its test two frames back saw at most `[0x0045dbd8]` of it; then this frame's test, the walker `0x00020bb0(view, 0x20, &entry, 1, 1, 0x0003bf20)` over the grid's four corners at `0x004c1b08` | Rust (`ocean::gate`, `Device::visible`) over the native flare query: `native_flare_query::register`, the byte and the read set's bit, `walk_listed` with the corners' screen rectangle at the nearest corner's depth in tiles of 256 pixels (never fewer samples than the corners' quad passes; a corner behind the eye is all seen with no pass); the reader `0x00020770` carries the count as for a flare |
| residency gate | `0x0012de70(ecx = definition + 0x10, eax = 3)`: a loaded block (`+0x1e`) stamps its cache entry, an empty one (`+8` at most 0, `+0xc` below 0) is not resident (`0x0012dea8`, `0x0012deb3`); one with data not loaded asks its cache (`0x0012dfba`: `0x0012e3a0`) and, EAX's bit 0 set, waits for it (`0x0012e038..0x0012e047`) and runs the fixup `0x00223c70`, which fills the definition's section block `+8` (count 1, `+0xc` the section) | Rust (`ocean::cache::resident`, `cache::Block`): an empty block closes the gate; a cold one draws, as the native draw takes its pass, bitmaps and section from the map at the load and nothing asks the guest's cache for the block |
| shader | `[definition + 4]` (−1 skips the draw) to the implementation flags at `+0x118` | `ocean::shader` walks the live tag views. `ocean::template_block` follows the group object for `MTRP` and `3trp` (`0x00137bd0`). |
| copy | bit 20, `0x0003bea0`: the frame's first call (`[0x00509430]` clear) writes the open shader's restore list and clears the shader cache (`0x00016b10`), copies the bound colour into target `0x16` (`0x000352e0(0x16, 1)`; the BSP's water count above 0, always so in the ocean) and sets `[0x00509430]` and the draw byte `[0x004670bc]`; later calls return | Rust (`ocean::first_copy`): the restore list through `Host::restore`, the copy a one-slot `Stage::Water` pass on `Game(0x16)` (`snapshot_gpu::Snapshots::into_target`, as the layers' structure copy) ordered ahead of the quads through `Host::copy_view`, the flags and `clear_cache` written as `FirstCopy::finish` does |
| pass | bit 19, `0x0003bd00([definition + 0x84], 0x00131ed0(definition + 0x58))`: the draw state reset (`0x00016b10`); target `0x15` bound with no depth (`0x00014bc0`, case `0x00014d25`) on its whole surface and cleared to the colour; the context's camera mirrored (its third axis negated, its point's height `h × [0x0045dc0c] − z`, its inverse made again by `0x00141590`) with a 512 by 256 window, uploaded by `0x00012fa0`; the sky `0x0003ede0`; the view's target bound again and its constants made again | Rust (`ocean::reflection::pass`): the bind and clear through `native_targets::Host` (`surface_size` for the viewport), the constants from `view_setup::transform`, the inverse `engine::light_frusta::inverse_words`, the sky the selected sky's stage on the bound target under the mirrored constants (`native_objects::frame_mirrored_sky`, `Device::sky`) |
| alpha clear | the second argument's byte set: `0x00014b60(eax = 0x10, 0x00ffffff, 0, 0)`, the bound target's alpha to 0 | `native_targets::cut_clear` |
| draw | the vertex type, the grid rows to `c[0x32]`, the stream (`0x0001cbb0`, `0x000151c0`, `0x0001cda0`, `0x0001c710`), the state block, the shader begin `0x0001bbf0(0, 3, 0, 0, 100000.0)`, the viewport and structure upload (`0x00012d50`, `0x0003bf00`), and the quads `0x0001c8a0(8, [geometry + 0x24], [geometry + 0x20])`, which calls `0x003fafa0(8, [geometry + 0x20], [geometry + 0x24])`: a quad list of `[geometry + 0x20]` u16 indices at `[geometry + 0x24]`; geometry `[definition + 0xc]`, the section the block's fixup fills (indices block `+0x20`, stream descriptors `+0x38`, 0x20 bytes each) | Rust: `ocean::draw_of` reads the frame's words (`scene_extract::late::ocean`: the rows at `0x004c1b38`, the definition's parameter block, the flags); the quads and the first stream come from the section in the map's raw block, read at the world's load (`native_render::load::ocean_geometry`; the stream starts at descriptor `+8` less `+4` into its data, as the fixup's `0x00223d01..0x00223d30` makes it); `OceanHost::quads` hands them over, `scene_step::set_ocean` files `frame_scene::late::Ocean` and the quads in the keyed view and `OceanHost::draw` (`native_ocean_glue`) draws them |
| stamps | `0x0003bcb0(eax = image)` skips current images with a texture, otherwise it runs the cache lookup `0x0012ccf0(edx = 0xe)` and request `0x0012ce00` | `ocean::stamp_images` skips absent bitmaps and calls `ocean::cache::stamp` for each non-null image. An unloaded image stays unstamped. |

The shader lookup and GPU draw share `tags::shader::OCEAN_LAYER`.
The lookup uses a signed slot for the group and an unsigned slot for the
data. The particle object receives its index before the data load, so a
fault can leave its old data pointer beside the new index.

The stamp loop rereads image and bitmap counts after cache calls
(`0x3c60c`, `0x3c61f`). EAX holds the completed bitmap iterations with
AL set to 1. ECX holds the final signed bitmap count.
`water_end/ocean/tests/retail.rs` compares the two walks with the lifted
instructions, including the registers and particle object writes.

The draw is `native_render::ocean_gpu`:

| Piece | Made from |
|---|---|
| pass | the water definition's shader (`native_render::load::ocean_shader`, the BSP's `+0x214`/`+0x218`), layer 3 pass 0, implementation 0, compiled by `object_program::object_layer_pass` at the world's load (`native_ocean_glue::load`) and for the stream's format (`object_streams::StreamFormats`, the record's type byte) at the first draw |
| vertex program | the pass's `vrtx`, rigid classification |
| `c[0..18]`, W clip | the view's, from the device |
| animated registers | the pass's animated properties at the render clock with the ocean's lighting: retail zeroes the 30 words at `0x004c1a90` and makes them the current lighting `[0x00485a58]` (`0x0003c545..0x0003c558`, `0x0001bd50`) before the shader begin; the record's callback `+4` is 0, so `0x0001b230` makes neither provider call (`0x0001b24e..0x0001b257`) and every function input reads 0, a game-time one's `x` the clock (`ocean_gpu::OCEAN_LIGHTING`, `object_program::animated_blocks_with`) |
| an animated bitmap frame | the load decodes every image of the stage's bitmap (`ocean_gpu::stage_bitmaps`, at most `object_program_gpu::MAX_FRAME_IMAGES`); each draw binds the image its frame selects: the slot's frame `0x0001b230` samples under the same lighting, copied to the stage (`0x00018afb`) and wrapped by the bitmap's image count (`0x0001b0a0`, `layer_pass::frame_image`; `ocean_gpu::uniforms`, `ocean_gpu::bound_image`) |
| `c[50..53]` | the grid's rows (`0x000151c0` over `0x004c1b38`) |
| `c[21..25]`, bump matrices of stages 1 to 3, fog colour | the definition's parameter block (`frame_scene::StructureParameters`; `0x0003bf00`: `0x0003c650`, `0x0003d000`) |
| stages | map bitmaps; engine textures 14 and 15 the rasterizer's; 19 and 20 targets `0x15` and `0x16`, sampled in place at their guest size (`ocean_gpu::sampled_target`) |
| Reflections Planar and Full | the same pass compiled again with its reflection stage read at the pixel plus the bump, weighed and fogged by the retail combiners ([graphics-options.md](../native-render/post/graphics-options.md#the-oceans-mirror)) |
| geometry | the stream's vertices (the buffer's `+4` in the contiguous alias, plus the record's `+0x10`) and the quads as triangles on the Xbox diagonal (`ocean_gpu::quad_triangles`) |

It is a `Stage::Water` scene stage on the bound target (`Device::external_stage_now`), its pass and grid kept for a replay.

A step the stage cannot make is a gap, logged once and the ocean left undrawn (`water ocean: <cause>`; the call returns as a skipped ocean does); the copies' causes read `water ocean copy: <cause>`: `cache` (the open shader's list does not read), `restore` (a state the device does not take), `target` (target `0x16` has no live header, or the device refused the copy pass), `reflection` (target `0x15` has no live surface or size), `bind`, `viewport`, `clear`, `constants` (the device refused the reflection's call), `sky` (the native sky drew nothing: no complete guest pass kept, or the device refused it; the log names why), `view_target` (the view's target is not 0 or `0x12`).

Other ocean failures include `unread`, `unwritable`, `host` (no native targets host, or no ocean host), `clear` (the device refused it), `structure` (the parameter block does not read), `view` (no keyed view to file the ocean and its quads in), `world` (no loaded world), `program` (the pass or the section's geometry did not load, or the pass did not compile or upload; the log names why), `stream` (the stream's format does not read, or its stride or vertices do not match the pass), `palette` (a bitmap stage's palette changed since the load), `target` (target `0x15` or `0x16` has no live header or size, or aliases an attachment), `view`, `pipeline`, `textures`, `grid` (the recording could not make them), `uniforms: <why>` (the pass's registers did not sample: the animation's refusal, or a frame selecting another image), `device`, `draw` (the device refused the stage), `flare_host` (no native flare query host), `placed` (the occlusion gate's count pass not placed).

Each gap and each closed gate is counted in `render.stats`' `water` ([native-water-fog.md](../native-render/world/native-water-fog.md#water-counts)). The grid's panic `water ocean grid: <cause>`: `unread`, `unwritable`, `simd` (an unmasked SSE exception), `x87` (an unmasked x87 exception, or an operation the model stops on). A gate word that does not read is `water end: unread`.

`render.scene` counts `water_end_calls` and `water_ocean_calls`, and each built grid as `scene_guest_lens_ocean_widened` or `scene_guest_lens_ocean_retail`.

Tests: `the_gates_end_with_no_work`, `a_gate_that_ends_the_call_is_counted`, `a_drawn_definition_is_the_ocean`, `the_return_leaves_the_guests_registers`, `an_unported_ocean_step_is_named`, `an_unported_copy_is_named`, `an_unread_bsp_panics` (`water_end.rs`); `the_ocean_makes_no_shader_begin`, `the_ocean_draws_from_its_record`, `the_grid_is_built_before_the_gates`, `an_unmasked_grid_exception_is_unimplemented`, `the_shader_flags_pick_the_copy`, `the_copies_name_what_they_cannot_make`, `a_closed_gate_goes_to_the_stamps`, `the_stamps_skip_what_the_guest_skips`, `unmade_steps_are_named` (`water_end/ocean/tests.rs`); `the_reflection_camera_mirrors_about_the_height`, `the_reflection_draws_the_sky_into_0x15_then_binds_the_view_again`, `the_reflection_names_what_it_cannot_make` (`water_end/ocean/tests/reflection.rs`); `the_first_call_opens_and_places_the_test`, `the_byte_read_two_frames_back_closes_the_gate`, `an_unbounded_or_empty_rectangle_needs_no_pass`, `no_entry_closes_the_gate` (`water_end/ocean/gate/tests.rs`); `a_block_is_resident_empty_or_cold`, `a_stamp_takes_the_cached_texture_or_names_the_request`, `an_uncached_image_is_its_texture` (`water_end/ocean/cache/tests.rs`); `register_finds_the_key_or_takes_a_free_entry`, `a_listed_test_sums_its_quads` (`native_flare_query.rs`); `the_ocean_extract_reads_rows_structure_and_flags`, `an_unread_definition_is_no_ocean` (`scene-extract/src/late.rs`); `the_ocean_record_belongs_to_its_view`, `the_ocean_record_changes_the_view_hash` (`frame-scene/src/late.rs`); `engine_textures_19_and_20_are_targets_0x15_and_0x16`, `the_grid_quads_keep_corners_and_diagonal`, `a_stream_stride_counts_attributes_and_skips`, `the_grid_gathers_the_declared_registers_per_vertex`, `an_unsupplied_stage_is_named`, `the_reflection_and_refraction_stages_keep_their_targets`, `a_material_without_layer_three_is_named`, `an_animated_frame_selects_its_image_per_draw`, `a_stage_binds_its_compiled_image_or_its_frame`, `the_load_decodes_every_image_of_a_frame_stage`, `reflections_full_compiles_the_mirror_weighed_and_retail_stays_as_it_was`, `the_reflection_stages_are_engine_texture_19s`, `the_fresnel_rows_take_a_pixel_back_to_its_eye_ray` (`native-render/src/ocean_gpu.rs`); `the_ocean_shader_is_the_first_water_definitions` (`native-render/src/load.rs`); `guest_bytes_reads_a_tail_shorter_than_a_word`, `a_grid_key_follows_the_stream_and_the_quads` (`native_ocean_glue.rs`); the grid's unit tests (`engine/src/ocean_grid/tests.rs`) and `the_grid_matches_the_lifted_original` (`engine/tests/ocean_grid_differential.rs`: `0x0003ca90` lifted on the IR interpreter, every word and register equal).

## The graph's targets

Every render target the game binds is the frame graph's, keyed by what it is to the game, not by the guest header. A `TargetRole` is the same in every frame, and its frame target (`TargetRole::target`: `TargetRef::Game`, `GameLevel`, `Slot`) is too; the device's own buffers are the scene's (`SceneColour`, `SceneDepth`).

Texture selector 0 at `0x00014fa7` samples the current back buffer: `0x12b82` rebuilds the buffer textures on an odd present count with `0x509354` over the back buffer, so the back buffer at count `n` is `[0x509354 + 4 * ((n - 1) % 2)]`, and selector `0x14fd4` (`n % 2`) is the display. The loading overlay keeps the back buffer in a hold at the head of its list (`OverlayTexture::Held`, `loading::BACK_BUFFER`) and uses the rasterizer's full canvas. The graph rotates its two colour attachments on each game present and keeps them in place for interpolated redraws; `OverlayTexture::PreviousDisplay` samples the prior one. A private capture samples the display's prior colour and writes to its own target.

| Role | What | Made at |
|---|---|---|
| `Display(n)` | swap-chain buffer `n` (the back buffers, then the display surface) | `Direct3D_CreateDevice` |
| `DisplayDepth` | the device's depth buffer | `Direct3D_CreateDevice` |
| `Game(n)` | entry `n` of Halo's target table `0x004b4b58` (stride `0x98`): its first surface header `+0x18` (`0x0001dcf0`) | the first bind of the header |
| `GameLevel { target, level }` | surface `level` (1 to 3) of entry `target`, `+0x18 + 0x18 * level` (`0x0001dd20`): its mip level, half the last on each side (target `0xd`'s) | the first bind of the header |
| `Slot(global)` | the target whose header the game keeps at `global` (`native_targets::TARGET_SLOTS`, below) | the first bind of the header |

The game binds every target through its select `0x00014bc0(index)` (Code; the case bytes at `0x00014f30`, the jumps at `0x00014ed0`); the other `SetRenderTarget` callers are the XDK's own, on the device's buffers. By index:

| Index | Colour | Role |
|---|---|---|
| 0, 4 | `[0x0050935c]`, `[0x00509360]`: the device's back buffer and display surface | `Display(n)` |
| 1, 5 to 8, `0xa` to `0xc`, `0xf`, `0x12` to `0x16`, `0x19` to `0x1b` | the table entry's first surface | `Game(n)` |
| `0xd` | the table entry's surface of the call's second argument | `Game(0xd)`, `GameLevel` |
| 3 | `[0x00509370]`: a colour surface over the depth buffer's memory (`0x00014600`) | `Slot(0x00509370)` |
| `0x10`, `0x1d`; `0x11` | `[0x00509378]`, `[0x00509380]`: level 0 of the 64 x 64 textures `[0x00509374]`, `[0x0050937c]` (`0x00014850` through `0x000158f0` and `0x003fb7a0`, on the heap) | `Slot(..)`; the native frame graph homes `Slot(0x00509378)` as target `0x10` (`frame_graph::targets::WEAPON_SCREEN_SLOT`) |
| 9 | `[0x00509384]`: the static surface `0x00484f50`, entry 9's memory as linear A8R8G8B8 | `Slot(0x00509384)` |
| `0x21` to `0x26` | `[0x00509390]` to `[0x005093a4]`, depth `[0x005093a8]`; no code names them as written | `Slot(..)` |
| 2, `0xe`, `0x17`, `0x18`, `0x1c`, `0x1e` to `0x20` | none | |

The depth is `[0x00509364]` (`DisplayDepth`) for indices 0, 1, 3, 5 to 8, `0xf` and `0x12`, entry 9's surface for 9 (whose data and size words index 9 copies into `0x00484f50` first), else none; AL 0 drops it. The viewport follows the bind: 128 square for context kind 2, the context's window (`view_setup::viewport`) for 0, 1, 2, `0x12` and the screen target, else the colour's whole level-0 surface (`GetDesc`, `0x003fd9c0`).

`render_bridge::target_bind` is this select in Rust (`bind`: `surfaces`, `native_targets::cut_select`, `viewport`, `Host::viewport`). An index the tables send nowhere is `index`; a viewport with no colour to size it by is `colour`. Tests: `each_index_binds_its_tables_surfaces`, `index_9_points_the_static_surface_at_target_9`, `the_viewport_is_the_window_for_the_view_and_the_surface_for_others`, `a_swizzled_surface_is_sized_by_its_format`.

```mermaid
flowchart LR
  G[guest bind or clear, header] --> R[native_targets::role]
  R -->|TargetRole::target| F[TargetRef: Game, GameLevel, Slot]
  R -->|no role| S[SceneColour, SceneDepth]
  F --> T[frame_graph::targets::Targets::get]
  S --> T
  T --> O[one texture per entry or slot, at the render scale]
```

- **The role table.** `render_bridge::native_targets::role(header, word)` names the table's surfaces (`TARGET_COUNT` entries, `TARGET_LEVELS` surfaces each) by address, and a header one of the select's globals holds (`word` reads it) as that global's `Slot`. `game::native_targets_glue::target_ref` turns a bound header into its frame target: no role is the scene's colour or depth, a role its `TargetRole::target`. The lights bind by select index (`native_lights_glue::game_target`, the select's colour and depth for the index).
- **The targets.** `native_render::frame_graph::targets::Targets` makes each game target at its first use, one texture per table entry (all its levels) and per slot, at the guest's size times the render scale (`RenderScale::size`); a new scale makes them again. `GameLevel` is a view of the entry's mip. Colour is `Rgba8Unorm`; entry 9 (the shadow map) is `Depth32FloatStencil8`, since the light freeze reads its depth as float bits. An entry the game never makes, a level past its count, a slot other than the static surface, or an `Aux` is logged once by name, `targets: <cause>`, and the stage that binds it draws nothing.

The game's table, as `0x0001d770` makes it at boot (through `0x0001db10` on the heap and `0x0001df20` in entry 1's or entry 9's memory) and `0x0001dc40` makes `0x12` when a screen effect first wants it. The format byte is `0x0001d6f0`'s: linear and depth pick it. Size is the guest's; the frame graph's is that times the render scale.

| Entry | Size | Guest format | Levels | Memory | Use |
|---|---|---|---|---|---|
| 1 | 640 x 480 | `LIN_A8R8G8B8` (`0x12`) | 1 | heap | texture accumulation (engine texture 3) |
| 5, 6 | 320 x 240 | `LIN_A8R8G8B8` | 1 | entry 1, `+0`, `+0x4b000` | |
| 7, 8 | 160 x 120 | `LIN_A8R8G8B8` | 1 | entry 9, `+0`, `+0x16800` | |
| 9 | 512 x 512 | `LIN_D24S8` (`0x2e`) | 1 | heap | shadow map depth |
| `0xa` to `0xc` | 128 x 128 | `LIN_A8R8G8B8` | 1 | entry 9, `+0`, `+0x10000`, `+0x20000` | `0xa`: the shadow colour mask |
| `0xd` | 256 x 256 | `A8R8G8B8` (`0x06`, swizzled) | 3 | entry 9, `+0` | the gel |
| `0xf` | 64 x 64 | `LIN_A8R8G8B8` | 1 | heap | |
| `0x12` | 640 x 480 | `LIN_A8R8G8B8` | 1 | heap, on demand | view kind 1's target |
| `0x13` | 320 x 240 | `LIN_A8R8G8B8` | 1 | entry 9, `+0x2d000` | |
| `0x15`, `0x16` | 512 x 256 | `A8R8G8B8` | 1 | entry 9, `+0`, `+0x80000` | ocean reflection, refraction |
| `0x17` | 320 x 240 | `LIN_A8R8G8B8` | 1 | entry 1, `+0` | |
| `0x19` to `0x1b` | 320 x 240 | `LIN_A8R8G8B8` | 1 | entry 9, `+0`, `+0x4b000`, `+0x96000` | screen effect stand-ins |
| 0, 2 to 4, `0xe`, `0x10`, `0x11`, `0x14`, `0x18`, `0x1c` up | none: no code makes them | | | | |
| slot `0x00509384` | entry 9's size | `LIN_A8R8G8B8` | 1 | entry 9 | index 9's colour |

On the Xbox the entries share memory as the table shows; each frame target is its own texture.

- **The post and the screen effects.** The colour pass `0x000214f0` and the screen effects `0x0002d140` are still guest work. Their binds, clears and external slots (target 1, the stand-ins `0x19` to `0x1b`, the bound colour) reach the device through `surface_for`, so each is drawn on its role's graph surface. The water end's ocean clears the bound target's alpha with `native_targets::cut_clear`, copies the bound colour into `Game(0x16)` and draws its pass natively ("The water end").

- **The water.** The water teardown `0x0003c3c0` with its alpha clear `0x0003c515` is still guest work. Its binds and clears reach the device through `surface_for`, so each is drawn on its role's graph surface.
- **The post.** The colour pass and the screen effects name their slots by role ([below](#the-post-and-the-screen-effects)).

Tests: `a_game_target_is_named_by_its_table_entry_or_its_global` (`native_targets.rs`), `a_game_role_is_its_frame_target_and_the_devices_are_the_scenes` (`carried.rs`), `the_table_is_what_the_boot_makes`, `a_ref_names_its_entry_level_or_slot`, `game_targets_take_the_scale` and the named panics (`frame_graph/targets.rs`), `the_shadow_gel_and_mask_targets_bind_as_the_select_does` (`native_lights_glue.rs`).

## The post and the screen effects

The colour pass `0x000214f0` and the screen effect `0x0002d140` are Rust bodies (`render_bridge::native_post`): no guest body runs, so none of their binds, clears or draws reach the device. Each drawn call is one native pass of `Stage::Post` (`Device::prepare_external_pass`), its slots named by role and resolved through `surface_for` and the role table:

| Pass | View (target 0's colour) | Roles |
|---|---|---|
| Glow | the view's target, bound by its index (`0x00014bc0`), read and written | `Game(7)`, `Game(8)` |
| Screen call | read; written by a pass into it | `Game(1)`, `Game(0x19)` to `Game(0x1b)` (the stand-ins) |

The bodies make the guest's writes the rest of the game reads: target 1 and the stand-ins' sizes in the table and both headers (`0x0001ddd0`), the saved sizes back at the end, the template cache reset, the results and the end flag. Raster state is the plan's, not a guest draw's. A call the bodies or the passes do not cover panics, `post: <cause>`. The page: [native-post.md](../native-render/post/native-post.md).

Tests: `a_resize_writes_the_table_and_both_headers`, `the_end_writes_the_saved_sizes_back_in_the_originals_order` (`render-bridge/tests/native_post.rs`), `post_slots_name_the_view_and_table_roles` (`native_post_glue.rs`).

## Not verified

- A movie on screen with the native display: its placement against the guest's draw at 1x and at render scale.
- That `d3d_entries` grow only under `outside_render` from boot to gameplay and back (the R8 exit); it needs R1 to R7.
- The graph's targets in a game: which headers panic `d3d targets: <header> has no role`, and whether two levels of one entry's texture are ever bound at once.
- The freeze frame: on screen against the guest's, at 1x and at render scale.
- What a frame loop shows over a map load: no scene is sealed outside the frame step.
- The water end's ocean in a game (Delta Towers' bay is one): its pass on screen against the guest's, its copy on `Game(0x16)`, and which steps panic `water ocean: <cause>` (bit 19's reflection: the sky in `Game(0x15)` mirrored, and whether the native sky's replay draws with no depth bound).
- The brightness: a changed brightness setting changes the window's gamma (`display::ramp`, `gfx::display_gamma`).
- Snapshot quiescence with the frame step's continuations.

## Related

- [retire-d3d.md](../../graphics/retire-d3d.md): the plan, the census and the other slices.
- [bink-hle.md](../../platform/bink-hle/bink-hle.md): the movie wrapper and the Bink overrides.
- [native-renderer.md](../native-render/native-renderer.md): the overlay stage.
- [render-loop.md](../engine/render-loop.md): the frame's call tree.
