# The menus, the fade and the blur on the overlay

Status: Partly built. Containers, plain and scrolling bitmap widgets, meters, supported text, lists and buttons, the fade, the bars, the loading screen and the blur under a dialog draw from the overlay; unsupported widget states keep the guest's draws.
Code: `crates/engine/render-bridge/src/native_hud/ui_overlay.rs`, `ui_overlay/bitmaps.rs`, `fade.rs`, `modal_blur.rs`, `crates/extensions/game-render/src/hud_overlay.rs`, `modal_blur_glue.rs`, `crates/engine/scene-extract/src/ui` (`collect`, `compare`, `sort_widgets`, `read_widget`, `draw_list`), `crates/engine/native-render/src/ui_gpu.rs`, `glow.rs`. Tests: `crates/engine/render-bridge/tests/native_hud.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

| Draw | Taken at | Section |
|---|---|---|
| Containers, plain bitmap widgets, text, lists, buttons, idle model scenes | the sorted list (`0x00235428` to `0x0023545c`) | [The menus on the overlay](#the-menus-on-the-overlay) |
| Shader bitmaps | the shader quad `0x0022a664` | [native-hud-overlay.md](native-hud-overlay.md#bitmap-widgets) |
| Fade | its entry `0x00040890`, in Rust | [The fade in Rust](#the-fade-in-rust) |
| Bars, loading screen | their producers | [The fade, the bars and the loading screen](#the-fade-the-bars-and-the-loading-screen) |
| Backdrop blur under a dialog | `0x00235756` | [The blur under a dialog](#the-blur-under-a-dialog) |

## The menus on the overlay

The overlay stage draws a menu widget in place of its draw when the widget lists exactly. One list is one call of `0x002353a5` on one screen (Code, `h2 disasm`):

```mermaid
flowchart TD
  A[0x0023566a: collect the screen's widgets, max 256] --> B[qsort with 0x002356d8]
  B --> C[screen +0x58 slot, then the depth window]
  C --> D[each entry in the window: draw +0x10 at 0x00235445]
  D --> E[screen +0x5c slot]
```

1. `0x0023566a` collects the screen's widgets from the root. A widget whose vtable's `+0x40` slot answers false is skipped with its children; each shown widget is added after its children (first child `+0x14`, next sibling `+0x18`) as an entry of `0xc` bytes (the widget, its depth from `+0x60` by `0x0022e9aa`, its bias from `+0x6a`), at most 256.
2. The C runtime's `qsort` (`0x00321460`: median of three, an explicit stack, partitions of at most 8 by a selection sort) sorts them with `0x002356d8`. Depths more than 0.001 (`[0x0045dc70]`) apart put the deeper first; tied depths put the smaller bias first, then the larger widget type. The sort is not stable.
3. The screen's `+0x58` slot runs, then the window: the near depth `[0x0054d5ac] - [0x0054d5b0]` at `[ebp-8]`, the far `[0x0054d5b4] - [0x0054d5b0]` at `[ebp-0xc]`.
4. Each entry whose depth is inside the window has its draw (`+0x10`) called at `0x00235445` with the user argument, then the screen's `+0x5c` slot.

`scene_extract::ui` ports the collection (`collect`), the comparator (`compare`) and the window (`in_window`). Its `sort_widgets` passes that comparator to `sim_core::crt_qsort`, the same routine AI uses for clump and target selection. The hooks read the guest's own sorted list.

### Reading and placing a list

At `0x00235428` (`points::ui_render::LIST_READY`, after the window is taken), `render_bridge::native_hud::ui_overlay` asks whether the host draws menus and checks the viewport and screen before it reads the list. The host checks the UI scope's order (`Host::ui_overlay`). The screen quads' viewport (`0x00485648`, top, left, bottom, right) must cover the full canvas, both floating-point units must round to nearest, and the screen must have no earlier mismatch on this map.

Each drawn widget is read (`scene_extract::ui::read_widget`) and listed on its own (`draw_list`). Consecutive drawn entries that list form a run. An entry outside the window leaves the run open and a refused entry ends it.

After a guest draw, each run refreshes only its own entries at placement so changes to focus, colours or resource state reach the pass. List planning and run refresh time count toward `native_ui_extract_ns`.

At the sorted call of a run's first entry, the host places one overlay pass with the run's items (`Host::ui_pass`, `game::hud_overlay::place_menu`, over the map's overlay assets) and the items join `FrameScene::overlay`. A run with no items needs no pass. Each entry of a placed run resumes at `0x00235448` with its draw skipped, as a host-drawn widget's is.

Map-independent runs use the boot glyph pages before a map loads. A bitmap run needs the loaded map's art, including images referenced by shader stages.

At `0x0023545c` (`LIST_DONE`) the claim closes. One whose left-out draws are not its claimed ones counts `menu_mismatch`, and its screen is the game's until the next map. A list drawn inside another's draw has its own frame and closes inside out.

### What the list reads

The overlay lists containers and plain bitmap widgets. A widget whose draw is the base's `ret 4` (`0x00333105`: the screen's, list item's, page selector's and table's) has no pixels. A bitmap widget's draw is read by `ui_overlay::bitmaps` ([Bitmap widgets](#bitmap-widgets)).

A shader bitmap's draw (`0x002b11c9`) sets its combiner and constants at its quad, not in memory the list can read. The list leaves it to the game: it ends a run and is not refused, and its quad is drawn from the overlay at the shader quad ([native-hud-overlay.md](native-hud-overlay.md#bitmap-widgets)).

Every other draw is the game's, counted by what is not read (`render.stats`, `native_ui_overlay_menu_*`), except these, which the class readers in `render_bridge::native_hud::ui_overlay` list:

- Text and button labels use the live UTF-16 interface, font, justification, colour, clipping rectangle, shadow and flash. The shaper uses the game font's advances and kerning to wrap and justify each line. The glyph scanner's colour rule (`0x0013f660`) gives coloured button faces such as X white RGB at the label's alpha, preserving the glyph's colours and the separate shadow. Each pass fills the same glyph pages as the HUD before the guest draw is skipped ([text draw and interface reads](../notes/2026-11-24-menu-text.md)).
- The substitution pass `0x0022d2ee` runs in Rust over a copy of the string (`text::substitute`): each named sequence of `0x0044a3f0` becomes its unit, the last match at a position winning, and the scan moves one unit on. A private-use unit with no handler in `0x00470204` stays and is laid out as a character (`UiText::shape_buttons`, the scanner's type 4 at `0x0013f5a0`).
- The list emits scroll arrows using the bound first and last rows, live row occupancy and the active skin. The sorted children carry the row layout and animated highlight. A button's bitmap uses its focus state and precedes its label in the same claim. Button and arrow art resolve the selected tag image from the mounted map. The quad submit's disable word (`0x00485602`) suppresses the art ([list and button draws](../notes/2026-11-24-menu-list-button.md)).
- An idle model scene or a selection without objects or lights can produce an empty claim. At the nested camera call an active scene records its viewport, camera and ordered object handles as a `ModelView`, and its geometry still draws through the model material hooks ([model selection and camera](../notes/2026-11-24-menu-model-selection.md)).

The lobby token handlers in `ui_overlay::text::tokens` read the active session; the two that resolve by a remembered value keep it in the guest's original static storage when the draw is skipped.

| Token | Resolution |
|---|---|
| `mapname` (`0x0022d5a7`) | The current language's UTF-16 name in the active session's campaign or multiplayer UI level list. A missing session map or level record falls through to the menu's campaign selection, then to the last name. |
| `active_multiplayer_protocol` (`0x0022d93b`) | The squad's protocol, the active session's campaign map or multiplayer variant, and the squad's Live mode select a string ID. An unrecognized combination retains the previous ID. The UI globals' `unic` supplies the string in the current language. |
| `coop_level_name` (`0x0022db96`), `coop_level_description` (`0x0022dbe0`) | The current language's UTF-16 name or description of the campaign level the active session's map names, from the UI level list's campaign rows. The co-op pregame panel shows them; a session holding a multiplayer map, or a map with no row, writes nothing, as the panel has no multiplayer row of its own. |
| `coop_difficulty` (`0x0022dc2a`) | The active session's difficulty (`+0x5dd0`) as a UI string of the UI globals' `unic`: Easy, Normal, Heroic or Legendary for 0 to 3, Normal for any other value, the -1 of no session included. |

### Gaps

No guest draw runs: the device is never made. A drawn widget the overlay does not make is a gap, and a gap never stops the game. Its guest draw is left out like a claimed one, nothing is drawn in its place, the gap is logged once a run by name at error level (`gap: menus: <draw> <cause>`, one helper, `render_bridge::gap`) and the reason below counts each time in `render.stats`. 

The virtual keyboard screen's draw (`0x00237c04`) is read by `ui_overlay::list::keyboard`. Its keys are buttons and its name box a text widget, each their own list entry; the draw's own output is two quads over the typed text. Its first step is not drawing: `0x00238cba` copies the typed buffer (`screen +0x818`) into the screen's third text widget, which is the name box. A left-out keyboard draw writes that copy (`ui_overlay::text::keyboard_left_out`): the units up to one short of the field's capacity, zero padded, the length at interface `+0x3e`, and the reveal cursor to 0 unless it is off. The field shows the typed text a frame later, as the list's text is read before its draws are left out.

The quads (`0x00237c59` to `0x00237dfa`) need the name box shown (`+0x50` not past the tick `[0x0054d5b8]`, flag byte `+0x42` bit 1 clear), a typed buffer and the quad enable word on. Both stretch a whole image over the typed text's bounds in the name box: a highlight first, when the screen's byte `+0x828` is set and the buffer is not empty (image 1 of the bitmap the globals' first element at `+0x10c`, `+0x64` names, white, alpha 1), then a bar (the first image of sequence 0 of the bitmap `wigl +0x114` names, white) whose alpha byte is `(cos(tick * [0x0045e508]) + 1) * 0.5` times the screen's alpha at `+0x64` and 255, rounded to nearest even and cut to 8 bits by the shift into the colour's top byte. The bar spans the first `(+0x81c - +0x818) / 2` characters. The overlay takes the bounds from the laid-out glyphs (`UiText::shape_layout`), not from the guest's measure (`0x0022d13d`, `0x0013e9c0`), and an empty name box makes no quads.

A refused entry is a run of its own with an empty part (`Claim::leave_out`); a list the host will not place, or whose viewport is not the full screen, is one empty run (`claim_nothing`); a list too long to read is logged and its guest draws run as the game has them.

A run with no renderer (`h2 run`, `h2 serve`) has no host. Each list it reads is one empty run (`claim_nothing`) and not a gap, since nothing draws there (`native_hud::menu_list`). The disc test `boot/tests/headless_menu.rs` runs to the main menu with no host.

Without that claim the guest's draws would run. A bitmap widget's draw (`0x00235e5e` > `0x0023675a`) reaches the D3D screen quad `0x00052040` once the texture cache has its bitmap (`0x00012360`), and stops at `D3D_MakeRequestedSpace`. A text token whose body is not ported writes nothing and is logged once (`ui text: token <name> is not ported`). Sim and memory-corruption stops stay panics.

The gaps count by reason in `render.stats`:

| Reason | Draw | What keeps it on the guest |
|---|---|---|
| `bitmap_state` | `0x002b0565`, `0x00235f31`, `0x002b07e2` | a draw the overlay does not make as the game does: the debug labels on, an image set at `+0x8c` that no loaded bitmap tag holds, a meter's rasterizer bitmap with no second image |
| `text` | text or button label | by its gap, below |
| `model` | model scene | by its gap, below |
| `draw` | list, button or custom draw | by its gap, below |
| `unlisted` | any listed class | layout preparation fails, named by its cause in the gap (`menus: unlisted <cause>`): `clip`, `material`, `geometry`, `no_target` (the overlay refused the item), `font` (the fonts do not lay the text out, including unavailable pages), `widgets` (past the 256 the guest collects) |

Each text and class refusal is a `ui_overlay::Gap`: the draw and the first check that refused it, kept as `scene_kept_ui_widget_<cause>` ([retire-d3d-menus.md](../../../graphics/retire-d3d-menus.md#what-is-kept)):

| Cause | Kept because |
|---|---|
| `text_viewport` | the draw's viewport is not the full canvas |
| `text_debug` | the widget index display or the rectangle outlines are on (a button's art draws the same; only its label changes) |
| `text_interface` | the text accessor, the string slot or the buffer setter is not retail's |
| `text_glyphs` | glyph output is off, or no glyph ring or bitmap is active |
| `text_style` | interface flags past bit 2, or its wrap word (`+0x16`) or character limit (`+0x18`) not the constructor's (1, -1; `0x0022ccc9`, `0x0022ccad`); no retail builder writes them |
| `text_tabs`, `text_reveal` | explicit tab stops (`+0x38`); the reveal cursor (`+0x3c`), which writes guest state |
| `text_token` | a private-use unit whose handler writes text at the draw (a name, a clock) |
| `text_scale`, `text_offset` | a projection scale not 1; an animated offset out of range |
| `text_justify`, `text_case`, `text_colour`, `text_font` | an unknown justification; upper case of a non-ASCII unit; a channel outside 0 to 1; a font id past 16 bits |
| `list_number`, `list_tree` | the arrows' or the art's lookups: a depth, alpha or offset not finite; a parent or sibling chain past 65536 links (a cycle, which hangs the guest) |
| `button_focus`, `button_class` | a focus accessor not retail's (the button's `+0x2c`, `+0x30`, the screen's `+0x50`, `+0x54`); an image slot (`+0x44`) that is neither the button's `0x00254173` nor the keyboard key's `0x002377f6` |
| `art_image`, `art_scale` | an out-of-range or empty image, an alpha outside 0 to 1, or a non-finite or non-positive projection |
| `keyboard_art`, `keyboard_span` | the keyboard draw's art: a globals block of count 0 (the guest reads through null) or a sequence with no images; a typed span outside 0 to 1024 characters |
| `draw_class`, `draw_runtime_class`, `draw_custom` | a draw no reader knows; a vtable outside the image's UI tables; a host-drawn picture (`Host::ui_custom_widget`) |

`ui_overlay::screen_collection` reads the `matg` interface reference for
the current scenario type. A null scenario returns before the globals
pointer is read (`0x001482f2`). A screen search needs only this collection
(`wgtz`).

`ui_overlay::shared_globals` follows the collection's `wigl` reference for
list skins, keyboard art, meters, the reveal cursor, localized tokens and
the menu music fade. Missing references let each caller use its own
default. An unreadable word or an address overflow reports a read failure.

The lookups that find nothing draw nothing, as the guest's do: no screen collection (`0x001482e8`), no UI globals (`0x00148350`), no skin, a none datum, a screen id no `wgit` has. A screen lookup that misses writes the id to `0x0047ff54` (`0x001480ff`); a left-out button or list draw writes it too (`ui_overlay::left_out`).

A text block with flag bit 3 (`0x00253765`: font 1, no shadow, the reveal cursor at 0) also writes `wigl +0x4c` to the interface's `+0x20` (`0x0025385b`). The draw multiplies the projected advance scale by it before dividing by the rectangle's width (`0x0022d04c`), so the overlay's `TextLayout.scale` is the projection's times `+0x20` and the rectangle is unchanged (`text::projected`). A text whose rectangle is wholly off the canvas draws nothing, as the guest clips each glyph to the window (`0x0013f700`); a shadow pushed past the canvas's edge is clipped away and the face still draws (`scene_extract::ui::widget`). Neither is a gap.

The art is centred in its view's extent (`0x002360c3`: half the view's width and height), so an inset view moves it; an animated offset converts as `cvttss2si` does, out of range adding 0.

## Bitmap widgets

The bitmap widget's draw `0x002b0540` (Code, `h2 disasm`) draws nothing without a definition (`+0x70`), and draws a meter (`0x002b0a68`: the definition's flags bit 2) through `0x002b07e2`. Otherwise `0x002b0565` runs:

1. The view's offset (`0x002363d4`) from the draw's argument, the view's rectangle (top, left, bottom, right): 20 in a half-width view, left or right by its side, and 16 in a half-height one, up or down. With the debug labels on (`[0x0054d59f]`) a label follows the quad. A definition with no bitmap (`+0x1c` -1) draws no quad.
2. The tint: the alpha at `+0x64` and the colour at `+0x28` to `+0x30`, each times `[0x0045dc38]` and rounded by `fistp` (nearest, ties to even), packed ARGB by shifting left 8 and or-ing the next, with no masks, so a channel past 255 runs into the one above it.
3. The image (`0x002b0b19`): the pointer at `+0x8c` when set, else the bitmap tag's image at `+0x88` when in range (the tag's count at `+0x44`, its images from `+0x48`, `0x74` bytes each), the first otherwise. The pointer's setters (`0x002b0a7b`) take it from a tag's images through `0x00137550` (datum, index) and keep only the image, so the overlay names it by the bitmap tag that holds it (`bitmaps::named_image`): the definition's own bitmap first, then each `bitm` entry of the tag index (`[0x00547f00]` `+0x18` slots at `[0x004e3b44]`), the answer kept per map (index entries and scenario) and checked again on each use. An image no loaded bitmap holds is `bitmap_state`.
4. The rectangle (`0x0022ea81`): the header's, plus the animated offset's X and Y, both corners projected at the offset's Z (`0x0023618e`, `0x002360c3`). The projection depth is the depth plus the camera's distance `[0x0054d5b0]` (1 when under `[0x0045dbdc]` in magnitude), kept at least 1 when not below `[0x0045dbd8]` and at most `[0x0045dbcc]` when below. X is times one over the depth over the distance, plus half the view's width; Y is half the view's height less Y times that. Then the view's offset is added (Y negated).
5. A definition that scrolls (`+0x10` or `+0x14` not 0, or either unordered) draws through `0x00235f31` ([Scrolling bitmaps](#scrolling-bitmaps)). Otherwise `0x00235e5e` (`bitmaps::coordinates`) takes coordinates from 0 to the rectangle's width and height over the image's (each at least 1), at most 1, in texels for a linear image. A rectangle smaller than its image shows the image's top left at a texel a pixel, so a strip shorter than its image shows its top rows; a larger one stretches the whole image. `0x0023675a` makes the four corners (the far ones as the near plus the extent) and a screen-quad record of the image (clamped, linear filtering), with blend mode 1 when the definition's `+0x08` is 1, else 0. It draws through `0x00052040`. The overlay loads the bitmap by tag, so the guest's residency (`0x00012360`) does not gate it. Quads off (`0x00052040`) or an empty image draws nothing, and the widget is read as drawn with no quad.

For a record of one image and no colour pointers, `0x00052040` writes a two-stage combiner: stage 0 multiplies the image by its first constant, stage 1 multiplies that by the vertex colour, and the final combiner outputs it. The constant is the colour `[0x00468710]` points at with alpha 1. The combiner is `Combiner::Texture` with that constant multiplied into the quad's colour (`bitmaps::default_tint`, `tinted`). The begin's screen transform with its half pixel puts a guest pixel coordinate on the overlay's pixel edge of the same number.

### Scrolling bitmaps

`0x00235f31` (`ui_overlay::bitmaps::scrolled`) cuts the step 4 rectangle (`x0`, `x1`, `y0`, `y1`) at the widget's scroll state (`+0x7c`: two fractions `su`, `sv`, read as they are): `xm = (x1 - x0) * su + x0`, `ym = (y1 - y0) * sv + y0`. It draws up to four quads, in this order, through `0x0023675a` with the plain quad's tint, image and blend; the image wraps by the fractions (`cu = 1 - su`, `cv = 1 - sv`):

| Piece | X | Y | U | V |
|---|---|---|---|---|
| 0 | `x0` to `xm` | `y0` to `ym` | `cu` to 1 | `cv` to 1 |
| 1 | `xm` to `x1` | `y0` to `ym` | 0 to `cu` | `cv` to 1 |
| 2 | `x0` to `xm` | `ym` to `y1` | `cu` to 1 | 0 to `cv` |
| 3 | `xm` to `x1` | `ym` to `y1` | 0 to `cu` | 0 to `cv` |

- A piece under one pixel wide or high (`comiss; jb`, so an unordered one too) is not drawn.
- A linear image's coordinates are times its size. There is no clamp and no size floor, as `0x00235e5e` has.
- The overlay lists the drawn pieces as one `UiDraw::Bitmap` each, in that order, under the widget's one draw. With none drawn the widget draws nothing.
- The quads-off and empty-image checks of step 5 hold for every piece: either draws nothing. The tint constant multiplies each piece's colour.

### Meters

A meter's draw `0x002b07e2` is one filled rectangle (`ui_overlay::bitmaps::meter`):

| Step | Code | What it does |
|---|---|---|
| Colour | `0x00148350`, `0x001482e8` | the shared UI globals' meter colour (`wigl` `+0x50`: alpha, red, green, blue), the `wigl` named by the interface's `wgtz` for the scenario's type (`scnr` `+0x10`: `matg` interface `+0x8c`, `+0x94`, `+0x84`); each times `[0x0045dc38]`, truncated by `_ftol2` `0x00322b0c` (not rounded, as the bitmap's tint is) and packed the same way; each channel `[0x0045dc38]` alone with no globals. The widget's alpha and tint do not enter it |
| Rectangle | `0x0022ea81` | as step 4, then each edge truncated (`cvttss2si`) and the view's offset added in 16 bits, Y as it is (not negated) |
| Draw | `0x00147cbc`, `0x0013c050` | nothing with no scenario; else four corners from (left, top) clockwise, texture coordinate 0, the colour on each, and `0x0023675a`'s screen-quad record with blend mode 0 and image 1 of the bitmap the rasterizer globals name (`matg` `+0x108`, its first element's reference at `+0x60`); `0x00052040` draws it with no residency check and no image count check |

The overlay draws it as a `UiContent::Bitmap` of that image at texel 0. A bitmap with one image, or the debug labels on, is `bitmap_state`. Quads off draws nothing.

`ui_overlay::bitmaps::read` reads all of this at the sorted list into a `UiContent::Bitmap` (the quad's rectangle and colour as the draw makes them), or a scrolling bitmap's quads (`bitmaps::Drawn::Quads`), or refuses the widget: any state above it does not draw as the game does. The image is named by its tag datum and index (`OverlayTexture::Bitmap`), and the menu's pass decodes it from the map before it is placed (`game::hud_overlay::place_menu`, which reads the loaded map off the game thread once a map). While the map loads or when the image does not decode, the pass panics (see above).

## The fade, the bars and the loading screen

Each of these draws is taken at its producer ([native-ui-producers.md](native-ui-producers.md#native-ui)) and drawn from the overlay with the guest's own state at the draw (`game::hud_overlay::draw_screen`). That state is the pixel shader definition and its constants from the draw snapshot, the blend and its constant colour, the bound textures, and the vertex program's positions, coordinates and colour, as a HUD widget's quad is. The item names no tag (`Program::Shader` with datum 0) and samples its bound stages. A draw the capture does not take (a raster, texture or combiner state outside it) keeps the UI fan path (`screen_fallback`), counted `scene_kept_ui_<kind>_<cause>` with the capture's cause ([retire-d3d-menus.md](../../../graphics/retire-d3d-menus.md#what-is-kept)).

| Draw | Detail (Code, `h2 disasm`) |
|---|---|
| Fade `0x00040890` | Its mode `[0x00485870]` (0 draws nothing) picks one of six cases through the table at `0x00040dc0`. The colour at `0x00485878` and its complement, each times the fraction at `0x00485874`, are packed (`0x00131e50`). Mode 1 blends one with one minus source alpha, added. Mode 2 is one with one, reverse-subtracted. Modes 3 to 5 are one minus the destination colour with one minus the constant colour, by maximum, minimum and addition, the packed colour as `BLENDCOLOR`. Mode 6 is one with one minus the constant colour, added, the packed complement as `BLENDCOLOR`. Each case writes its combiner words into the PSDEF at `0x00484f68` before the fan at `0x00040d86`. The overlay item carries the constant (`OverlayItem::blend_constant`), which the pass sets per batch (`fade_quads`). A proven mode is made in Rust instead ([The fade in Rust](#the-fade-in-rust)) |
| Bars `0x00052ce7`, in `0x00052040` | Menu fade rectangles, cinematic and progress bars and split-screen dividers. A record with no image writes no combiner (`0x00052857` skips to the upload), so the PSDEF at `0x00484f68` is the one the last record with an image wrote; the snapshot at the draw holds that definition, so the bar inherits it as the game's does (`bar_quads`). A fan, quad list or polygon is taken as drawn, a strip with its corners put round the quad (`hud_overlay::corner_order`, [retire-d3d-menus.md](../../../graphics/retire-d3d-menus.md#bars)) |
| Loading screen `0x000289e0` | Made in Rust ([The loading screen in Rust](#the-loading-screen-in-rust)); the guest body never runs. The retail draw is 2D only: its callees (`0x00029b00`, `0x0002a2f0`, `0x0002a8d0`, `0x00034420`) draw bitmap and render-target fans, and it reads no BSP, camera path or world state, so there is no level flythrough to draw |

The typed `UiDraw::Fade`, `Rect` and `Bitmap` of `scene_extract::ui` are not filled from these draws: a fade's combiner is not one of the overlay's fixed ones.

### The fade in Rust

A proven fade's body does not run (`native_hud::fade`). At its entry Rust reads the mode, the fraction, the colour and the view's rectangle (`[0x00485648]`: top, left, bottom, right as `i16`), packs the colour and its complement as `0x00131e50` does (`fade::pack`: each channel times 255.0, rounded to nearest with ties to even, alpha in the top byte), writes the PSDEF words of the mode's case to `0x00484f68` (`fade::psdef`) and returns. The overlay gets one `Fill` in slot `Fade`, between the HUD's items and the UI's (`fade::plan`). Mode 0 draws nothing and returns at once.

The fade, screen rectangle fills and widget outlines append their items to the scene and enqueue their overlay stage at the draw.

| Mode | Blend (source, dest, op) | Constant | Stage 0 inputs (alpha, colour) |
|---|---|---|---|
| 1 | one, one minus source alpha, add | none | `0x11200000`, `0x01200000` |
| 2 | one, one, reverse subtract | none | `0x11200000`, `0x01200000` |
| 3 | one minus destination colour, one minus constant colour, max | colour | 0, `0x01201140` |
| 4 | the same, min | colour | 0, `0x01201120` |
| 5 | the same, add | colour | 0, `0x01411120` |
| 6 | one, one minus constant colour, add | complement | 0, `0x11200000` |

The cut makes no render-state, texture, program or draw call. The device and the game's state cache (`0x004b81fc`, and D3D's mirror `0x00407498`) keep their values, so they still agree. The PSDEF is game memory, and a bar with no image draws with it, so the cut writes it.

The fill covers the view clipped to the target. A view that is empty, flipped or off the target covers no pixel: the PSDEF is still written and no item is drawn.

A fade the plan cannot make is a gap (`fade: <cause>`, logged once, no fill drawn); one whose inputs do not read still panics. The causes: `mode` past 6 (the body's jump through `0x00040dc0` has no bound, so the game would run the padding after the table), `no scene being built`, `target 0's size`, `unread`, `return`, `PSDEF unwritable`, `append`.

### The loading screen in Rust

The campaign loading widget (screen `0xd1`) builds its pane, then closes
and frees its children at `0x22e335` and `0x22e34b`. At `0x2c529c` it
passes its progress float to `0x28980`. The scene pass calls `0x289e0`
at `0x2bd0f` on the game thread.

Every boot that installs the render frame
also installs the `campaign-loading` feature. Its widget, scene draw and
cache progress callback stay active with the HUD switched off. The light
host skips these views. A game a tool holds (`h2 play --editor`) draws
neither the scene draw nor the cache progress line:
`render_bridge::loading_share::quiet` is on there
([game-view.md](../../../apps/studio/game-view.md#no-loading-screens)).

The screen is package data, `content/ui/primitives/loading.yaml`, laid
out through the UI primitives: its one part is the `loading.composite`
effect, whose `params` give the wordmark offset and the bands' table
below (`loading::screen`, [ui-primitives.md](../../ui-prim/ui-primitives.md),
"The loading screen").

Rust advances the widget's animation and submits the
following draws through the native overlay stage. An active widget consumes
the world pass. The HUD and widget walk follow.

| Order | Destination | Source and operation |
|---|---|---|
| 1 | Target 1 | Background, image 0 at rasterizer record `+0x1c`, tinted by `[[0x4686cc] + 4]`. The first frame clears target 1. |
| 2–4 | Target 1 | Three spinner rows from `+0x2c`. Each fan samples images 0 and 1 with separately rotated UVs. |
| 5 | Target 1 | Multiply by the horizontal sweep, image 0 at `+0x24`. Its source window starts at `640 (1 − f)` texels. |
| 6 | Target 1 | Add the back buffer, as the frame left it before the loading draw, to target 1 at 0.7 (`0x29080`): texture selector 0 (`0x14fa7`), kept by a hold at the head of the list (`loading::BACK_BUFFER`). |
| 7 | Back buffer | Copy target 1 (`0x296c0`). |
| 8 | Back buffer | Wordmark, image 0 at `+0x3c`, centred at y = 226 on the 640 × 480 canvas. Its alpha shader uses `1 − f²`. At zero alpha the helper skips this fan. |
| 9–13 | Back buffer | Five scrolling bands, images 0 through 4 at `+0x44`, with the offsets and speeds of `0x2a2f0`. |
| 14 | Target 3 | Zoomed copy of target 1 (`0x296c0`). |
| 15 | Target 1 | Four offset samples of target 3 feed the blur combiner (`0x29370`). Target 1 carries the result into the next frame. |

The four composite draws use the fan and vertex callbacks at `0x34420`
and `0x298f0`. The scene pass retrieves five bitmap handles. It makes no
string lookup and submits no glyphs. The scenario path read at `0x148d73`
identifies the map for the widget's cache request.

The widget tick (`0x2c542b`) updates the child widgets before checking
for a close or a conflicting dialog. It resolves the selected scenario,
requests cache priority while the map is pending, and opens error
`0x22` once if the selection is missing or the cache reports failure.
A ready map starts the campaign when the menu music fade has finished and the
progress float is within the retail epsilon of 1. The tick then advances
progress with a direct Rust call to the progress step (`loading_progress::advance`,
the body of `0x2c52e7`; no guest call) and moves bitmap child 1 across the
width of the screen (a list the open emptied, so the lookup finds none).

The close reads the slot and window at `+0x78` and `+0x74` in Rust, after
checking the vtable holds the getters `0x230130` and `0x23012c`. The widget bodies still call the common screen, window,
dialog and session services through `GuestCall` (`UPDATE_CHILDREN 0x22e391`,
`0x22e957`, `0x22e9c6`, `ITEM_TEXT`, `0x14800c`, `0x19b527`, `0x1901fc`, the
cache queue and the map-status reads); these are shared engine code, not
loading-screen code, and are not yet Rust.

The loading music callback (`0x235c4a`) keeps menu music on for an absent
or failed selection and starts the fade when the map is ready. During a
copy it starts the fade when the estimated time remaining falls within the
selected scenario's `wigl` music fade duration.

The progress callback (`0x2c52e7`) measures cache progress from its starting
fraction and mixes it with the menu music timer at weights of 70% and 30%.
The published progress can only increase. Elapsed kernel ticks and the
selected scenario's loading duration limit each increase.

### The menu music fade

Retail paces the whole widget by one length, the shared UI tag's music
fade (`wigl +0x1c0`, read by `0x235ca9`; 5,500 ms in the main menu's
`ui\ui_shared_globals`). The music controller (`0x54e7e0`: `+8` wanted,
`+0x10` the loop, `+0x14` its stop time) stops the music loop
(`0x235b82`, `0x18a5e0`) once the callback clears `+8`, at most once in
6 s (`0x235b9c`'s change guard). The loop's stop has no fade of its own,
so its track fades out over the tag's fade-out
(`sound\ui\main_menu_music\main_menu_music`: 5 s).

| Reader of the length | Call site | Retail effect |
|---|---|---|
| Progress step limit | `0x2c530c` | the bar needs at least the length to fill |
| Music share | `0x235ce6` (from `0x2c53e1`) | 30% of the target grows over the length after the stop |
| Copy-time fade start | `0x235c8e` (in `0x235c4a`) | the stop starts once the copy left is within the length |
| Fade complete | `0x235cbf` (`0x14a217`, from `0x2c54f8`) | the campaign start waits until the length has passed since the stop |
| Attract lead | `0x2239e9` | the music stops the length before the attract movie |

`load.fast-fade` (on by default, [switches](../../../runtime/switches.md))
reads `loading_progress::paced` in the first four: the shorter of the
scenario's length and `FAST_FADE_MS` (500 ms). The fade-complete check runs
as Rust (`loading_progress::fade_complete`) instead of the guest call. A
ready map's widget ends about half a second after the stop, and the first
progress tick of a load logs one `loading` INFO line naming both lengths.

When the callback asks for the stop, it arms the sound table
(`sim_bridge::sim_sound::entries::hasten_loop_stop`): the next stop of the
music loop's tag (`wigl +0x1bc`) with no fade of its own fades every sound
of the loop over 500 ms (`Sounds::loop_fade_out`) instead of the track's
fade-out. An arm lasts 15 ticks and is renewed each widget frame, so a stop
held by the change guard still takes it, and a later stop (the attract
lead) does not. The attract lead and the change guard stay retail's.

The animation clock is the game's tick count times its tick scale
(`0x146630`). The share is the clamped progress float, or elapsed game
time divided by the timed fade length when the widget has released the
pointer. `0x288e0` smooths the share each draw and sets the fade factor
`f` to 1 at a share of 0.999. The first `f` above 0.15 stamps the sweep
start.

The end of a load fades out through `f` alone; retail has no separate
fade-out timer.

| Factor | Drives | At `f = 1` |
|---|---|---|
| `1 - f²` | wordmark, band and spinner alpha | 0 |
| `1 - (f³ - 0.25)`, clamped | background scale (final combiner) | 0.25 |
| `(1 - f) * 640` | sweep window | 0 |

The widget starts the campaign once the progress float is within the
retail epsilon of 1 (`0x2c5501`), the same share that sets `f` to 1, and
its close (`0x2c52e2`) clears the state through `0x28950`. The timed
length `0x4670e0` is written only by `0x28980` and `0x28950`, both as 0,
so the timed path never runs in retail. Test:
`the_end_of_a_load_fades_the_screen_out_over_the_share`.

Each row accelerates quadratically for its own delay, then turns
linearly. Completing a timed fade clears the loading state and releases
the world pass on that same draw.

The blocking cache-copy loop has its own view. Its callback (`0x2233a0`)
draws a localized loading label and an integer percentage. The campaign
loading widget draws only on the game thread's scene pass.
See [level boot](../../../apps/app/level-boot.md) and [native map load](../world/native-map-load.md).

`render.scene` counts widget frames, submitted quads, outside-view calls
and cache-loop calls. A missing screen record, bitmap or render resource
produces a named gap.

## Model views

A model scene (type 7) is read at the sorted list (`ui_overlay::model::read`) and drawn by the overlay; the game's draw of the widget does not run. Its `ModelView` item carries the camera its view call `0x0002c560` would take and its viewport as the clip. The overlay plan turns it into the render camera record that call fills, and keeps it between the batches in list order, as a blur (`native_render::model_view::PlanModelView`, `OverlayPlan::model_views`). The batch after it does not merge back across it.

| Part | Read | Code |
|---|---|---|
| Objects | each non-empty name's first equal row of the scenario's object names (rows below `object_names::limit`), that row's handle when not the absent datum, in name order | `ui_overlay::model::objects` |
| Lights | each non-empty light name's scenario row, then the first live light whose scenario light names it (`0x000c38e0`), in name order: the list `0x00165bc0` installs as the widget scene's visible lights (`V+0x10`); each read whole, pose and constants, as the main view's candidates | `ui_overlay::model::lights`, `scene_extract::lights::listed`, `OverlayModelView::lights` |
| Camera | centre, viewport about the parent view (the sorted draw's argument) and field of view | `engine::ui_model::camera` |
| Lens | `0x0002fb70`'s scales and offsets for the FOV and the record's viewport, as `0x0002fd90` stores them at `0x004b9e14` | `scene_extract::ui::UiModel::with_lens` |

| Record field | From |
|---|---|
| position, forward, up | the widget's centre and axes (`scene_extract::ui::MODEL_FORWARD`, `MODEL_UP`) |
| vertical FOV | the clamped FOV the draw passes |
| viewport (top, left, bottom, right) | the call's left, top, right, bottom: the item's clip |
| near, far | `0x00467014`, `0x00467018` (`engine::ui_model::VIEW_NEAR`, `VIEW_FAR`), not the game view's |

`0x0002c560` copies the record whole to the render camera `0x004b9da0` and builds its projection at `0x004b9e14`. That projection is the camera's lens (`OverlayCamera::projection`, the record's `projection_xy`): with the widescreen byte set, its x scale differs from `RenderCamera::projection`'s from the FOV and viewport alone. `model_view::view_inputs` gives the objects' vertex programs the camera's view-projection rows and clip range, with `c[10]`, `c[11]` mapping clip space to the viewport rather than the canvas. The scissor is the viewport in the target's pixels.

The record's viewport edges are the low halves of the call's arguments (`model_view::record_viewport`): an edge past `i16` wraps as the 16-bit stores leave it. A viewport with no pixel, in the record or in the target, draws nothing and leaves no view in the plan.

`OverlayGpu::prepare_with_objects` draws each planned view in a pass of its own, in its place among the batches, holds and blurs: the target loaded, the overlay's depth target (`OverlayGpu::depth_target`, `OVERLAY_DEPTH`, D24 with stencil, one for each copy's size) cleared to the far plane, and the object stage's packets (`ModelViewObjects`) each scissored to the view. The overlay's own items draw with no depth. `OverlayGpu::prepare_packets`, which appends to a pass already open with no depth, refuses a plan with a model view.

Before the hook, the sorted widget's hook (`native_hud::menu_item`) takes each of the run's views' objects' light samples natively (`native_hud::sample_model_views`: `native_scene_lists::sample_roots` over `native_hud::model_view_objects`, the frame below the hook's stack), as the game view does for the objects it draws (`one_frame::game::sample_lighting`). The object setup then finds the pass's result for the frame, so a root whose sample is due is not refused as `LightingRefusal::SampleDue`. No guest call runs and no draw falls back to the game's. The sample is the object's own lighting record's; the view's dynamic lights (`OverlayModelView::lights`) are layers 12 and 13, not part of it.

The object stage is layer 3's object programs (`game::native_objects_glue::model_view`). At the overlay's hook (`hud_overlay::place`) each view's objects plan as the display path plans an object outside the gather: `native_scene_lists::display_model` at the highest detail, then `LitObjects::plan_scene` for each section's parts with the fog their passes take, over the layer-3 entry states.

The view call runs `render_scene_passes` (`0x0002bcd0`) as view kind 2 with the transparents byte set (`0x0002c75d`..`0x0002c769`): the base layers 1, 3, 5, 8 and 20, then layer 7, the dynamic lights, layer 2, and layer 15 with the transparents ([render-loop.md](../../engine/render-loop.md), `render_scene_passes`). The object stage draws layers 3, 5, 8, 20, 7, 2 and 15 in that order (`model_view::VIEW_LAYERS`), each layer for every object of the view before the next, in the widget's order within a layer (`model_view::layer_major`). Layer 1 is left out: its passes fill the accumulation target that only layer 3's `_combined` passes sample, and a model view refuses those.

Each drawn part of a section draws in every layer it has, as a record walk makes an item of each bit of its layer word (`ModelCoverage::view_sections`, `ViewSection`): a part with a layer-3 program through `LitObjects::plan_scene`; a part with passes in layer 5, 8, 20, 7 or 2 (a self-illuminated screen in layer 7, an emblem in layer 2), found by its shader (`ModelCoverage::part_shaders`, `LitObjects::layer_pass_count`, `model_view::item_layer_parts`), and a part with a layer-15 pass (the main menu's plasma screen and polygons, a visor), each pass through `LitObjects::plan_layer_record` as an item of its layer (`model_view::layer_draws`), strip or list as the coverage lists the part (`ModelCoverage::triangle_lists`). A section may mix them (a helmet's opaque parts and its transparent visor).

A layer-5, 8, 20, 7 or 2 pass that does not plan leaves that part out of that layer alone, logged once; the rest of the object draws. A drawn part in no layer the view draws is left out and named once with why (`ModelCoverage::unlayered`; `parts [..]: they are in no layer a model view draws`); a section with no part in any is the object's gap.

The draws take the same entry states and fog. A pass reading `c[18]` undeclared takes the material bank's row read at the view (`entry_states`), as the game's layers do ([native-objects-programs.md](../objects/native-objects-programs.md#layer-inputs)); the view draws neither layer 1 nor 17, which bind it for every pass. The passes carry the view's layer inputs (`render_bridge::native_layers::layer_inputs`: the defaults the lighting inputs fall back on, the render time, the vectors); without their defaults every pass refuses (`LayerPlanRefusal::Defaults`).

The entry states are the guest's render-state shadow with the layer setup put over it (`model_view::after_layer_setup`): the view call `0x0002c560` sets the setup byte `0x004670bc` (`0x000132d0`) before its scene passes, so the first shader draw begin `0x0001bbf0` runs the setup, which sets `ZENABLE` W (`0x0001bc11`), `CULLMODE` and `FRONTFACE` clockwise (`0x0001bc5b`, `0x0001bc6b`: `0x900` to `0x003f53d0` and `0x003f5450`). The native pipeline never runs it, so the shadow's words for them are stale and `FRONTFACE` may not decode.

The shadow's `FILLMODE` and `BACKFILLMODE` words (slots 139 and 140, `0x004076c4` and `0x004076c8`) are stored only by `SetRenderState_FillMode` (`0x003f5ba0`) and `SetRenderState_BackFillMode` (`0x003f5bf0`), which only a pass's render-state list calls (`0x00017b60`, `0x00018ee0`, `0x0001a170`, `0x000222d0`). Neither `Direct3D_CreateDevice` (`0x003f5240`) nor its device set-up writes them, and the shadow is not in the image's file, so it is zero at load. A word still 0 was never pushed and the hardware fills solid, so the entry reads it as `D3DFILL_SOLID` (`native_objects_glue::device_fill_mode`, in `LayerEntry::read`). A pass that sets no fill mode resolves over it; a stored word stands as it is.

At record, `model_view::Objects` draws them with the view's constants (`LitObjects::draws` on `OVERLAY_DEPTH`, no display factor: the lens is the widget's own), in the widget's order. An object whose pipelines are still compiling waits a frame; a map whose models are still loading draws no object yet.

What the native code cannot take is a gap, logged once by name, and the object or view draws as nothing; nothing falls back to the game's draw and nothing stops.:

| Message | When |
|---|---|
| `overlay model view: model_view_camera` | a record that is not a camera (the widget's reader never gives one) |
| `overlay model view: no object stage` | a pass with no object stage (`NoObjects`): the view draws nothing (`OverlayGpu::prepare_with_objects`) |
| `ui model: object … has no display records`, `… is not the mounted map's`, `… has no native programs`, `… section … has no native parts` | an object the display planner or the mounted map's programs do not take (a section with no part in any layer the view draws) |
| `ui model: object …: section … is drawn without parts [..]: they are in no layer a model view draws` | drawn parts with no pass in layers 3, 5, 8, 20, 7, 2 or 15 (each named with why), left out while the rest of the section draws |
| `ui model: object … is left out: only part … pass … (layer …): …` | a part's pass in layer 5, 8, 20, 7 or 2 that does not plan: that part is left out of that layer, the object still draws |
| `ui model: object … part …: …`, `… its fog does not resolve`, `… samples the accumulation target` | a part `plan_scene` refuses, whose fog does not resolve, or that samples the accumulation target |
| `objects: render state from the device`, `objects: W-buffer control from the device`, `objects: fog words from the device` | the layer-3 entry states and fog the objects plan over, which have no native owner yet |
| `model_lights_array`, `model_camera`, `model_lens`, `model_light_names`, `model_object_names`, `model_name_unterminated`, `model_scenario_rows` | a gap of the `model` reason (`ui_overlay::model`): the lights array a live named light is read from (`scene_extract::lights::listed`), a camera or lens that does not read, more than 8 light names or 32 object names, a name with no terminator, a scenario past an `i16` rows |
| `a model view's dynamic lights (layers 12 and 13) have no light stage …` | a gap, logged once (`gap::once`): a view with a live light (`OverlayModelView::lights`, `PlanModelView::lights`). Its objects still draw under their own light sample; the lights add nothing |
| `ui model: object light samples: …` | `sample_roots` cannot read a run's model-view object (a handle that does not read) |
| `ui model: … light names, past the draw's 8` | more than 8 light names |
| `ui model: … object names, past the draw's 32` | more than 32 names |
| `ui model: a name of 32 bytes with no terminator` | a name that fills its 32 bytes |
| `ui model: … scenario object names, past an i16` | a scenario with more rows than an `i16` |
| `ui model: a model widget the overlay did not take` | a model widget the sorted list leaves to the game |

Tests: `native_render::model_view::tests::a_widgets_camera_is_the_record_the_guest_fills`, `a_widgets_lens_is_the_projection_its_call_builds`, `the_scissor_is_the_records_viewport_in_the_targets_pixels`, `the_view_constants_put_the_axis_on_the_viewports_centre`, `a_view_that_is_not_a_camera_is_refused_by_name`, `the_records_edges_are_the_arguments_low_halves`, `a_viewport_with_no_pixel_draws_nothing`, `native_render::overlay::tests::a_model_view_with_no_target_pixel_draws_nothing`, `native_render::overlay::tests::a_blur_splits_the_batches_and_carries_its_steps_as_fractions`, `native_render::ui_gpu::tests::the_depth_target_is_kept_for_each_copys_size`, `a_model_view_hands_its_objects_its_view_and_draws_over_the_depth`, `scene_extract::ui::tests::a_model_views_lens_is_the_projection_its_call_builds`, `ui_overlay::model::tests::a_live_selection_is_its_view_and_none_is_nothing`, `render_bridge::native_hud::model_view_tests::a_runs_model_view_objects_are_sampled_in_order_once`, `render_bridge::native_scene_lists::setup::tests::a_model_view_object_whose_sample_was_taken_is_not_refused_as_due`.

## The blur under a dialog

The menu and its backdrop share `native_hud::menu_host`. A headless
session or a compact Forge panel leaves both out. The list still
handles input, and the blur wrapper returns without scheduling a pass.

Under a dialog the window stack's render fills the screen with the backdrop colour and calls `0x00235756` (`points::UI_MODAL_BLUR`, from `0x00235128`) with the screen's transition fraction in XMM0 (Code, `h2 disasm`). It multiplies the fraction by `[0x0045de14]` and calls the Kawase blur `0x000211a0` with EAX 0 and the words: those steps, scale 1.0, growth 1.0, dest 1, other -1, last 0, combine 1, 0, the strength `[0x0045dc20]` and `y` 0.0. That call returns to `0x00235794`, and the wrapper then returns with a bare RET.

```mermaid
flowchart LR
  A[target 0] --> B[step 1 into target 1]
  B --> C[step 2 into target 0]
  C --> D[... ping-pong]
  D --> E{odd draw count?}
  E -- yes --> F[copy target 1 to 0: one quad of 0x00034a90]
  E -- no --> G[done]
```

The blur reads target 0 and ping-pongs between targets 1 and 0 (`engine::glow::blur`). Each step's spread is its fraction times the scale, and each scale is the last times `1 - growth + growth * [0x0045dc0c]`, the whole spread factor since the growth is 1. An odd count of draws ends in target 1, which `0x000351a0` copies back to 0 with one more quad of `0x00034a90` (one tap, the texture's colour). Each draw is a full-target quad of four bilinear taps, tap `k` moved by the spread times `[0x0045dbbc]` for `k & 1` in x and `k & 2` in y, else `[0x0045dbc4]`, its negative (`native_render::glow::quad`).

The strength selects `0x00020f30`'s eight-stage combiner (`engine::glow::blur_combiner`). Its colour is not the taps' mean. Stage 0 makes `clamp(4 * (t0 - t1))`, stage 1 the weight `(d * c + 1) / 2` with `c` the strength packed to a byte in each stage's first constant, and stage 2 `w * t0 + (1 - w) * t1`.

Stages 3 to 5 do the same for `t2` and `t3`; stages 6 and 7 and the final combiner do the same for the two results. Each pair leans to its brighter tap: its weight moves from a half by up to half of `c`. The alpha is the mean of the four. A strength of 0 gives the three-stage plain mean.

### How the overlay takes it

`render_bridge::native_hud::modal_blur` implements `0x00235756` (`points::UI_MODAL_BLUR`): the guest's wrapper and the Kawase blur `0x000211a0` under it (its combiner `0x00020f30`, the block `0x0001ccf0`, the quad draws `0x00034a90` and `0x00034420`, the copy `0x000351a0`) never run. `wrapper` takes the fraction from XMM0, multiplies it by `[0x0045de14]` and builds the ten words the wrapper pushes (scale and growth 1.0, dest 1, other -1, last 0, combine 1, 0, the strength `[0x0045dc20]`, `y` 0.0), then computes the draws and the combiner as the guest would. The overlay's `Blur` item carries the steps' spreads, the tap and the combiner's constant over 255 (`OverlayBlur::pick`, 0 for the plain form).

The host places the pass (`Host::modal_blur`, `game::modal_blur_glue`): slot 0 is the target bound at the call, the UI's, slot 1 target 1. `OverlayGpu` draws the blur into target 0: the copy, the steps in scratch targets, the result written back into every channel. The item joins `FrameScene::overlay`. The renderer reuses the scratch pair for each of the two most recent target sizes and formats.

A call the plan cannot take stops by name (`dialog blur: <reason>`): a word not the one the wrapper pushes (`Arguments`), steps past `engine::glow::MAX_BLUR_STEPS` (`Steps`), the `y` form or another stage count (`Combiner`), a draw outside targets 0 and 1 (`Targets`), or a pass the device does not take.

## Widescreen menus

A menu list is placed in the menu fit (`ui_layout::menu_fit`, [high-resolution.md](../post/high-resolution.md), "HUD and UI"): the 640x480 canvas scaled uniformly by `min(w/640, h/480)`, so its size follows the window's height and text and art are never stretched, centred in the window. The frame of a screen touches the canvas edge, so the fitted bars would stop short of the window. `place_menu` therefore widens the list (`hud_overlay::widen`), from geometry alone:

| Piece | Result |
|---|---|
| a quad or fill, axis-aligned, with an edge within 1 of x = 0 or 640 (y = 0 or 480) on a shrunk axis, or within 8 when it is longer than 96 on that axis (a panel's inset) | a strip from its fitted edge to the window's edge, drawn after it, holding the piece's edge column (UVs and colours of the edge held constant); on both axes the eight cells of a nine-slice ring |
| the same piece with a wrapping sampler and coordinates outside 0 to 1 (a repeating tick row, text band or grid) | its strips continue the repeat at the piece's density (coordinates past its own, which the wrapping sampler repeats), so the art tiles and does not smear |
| a bar: at least 384 wide, at most 96 tall, starting or ending within 24 of a side of the canvas (the title rule, the title and button bars) | strips to both window edges; the strip starts at the bar's own fitted end when that is within 24 of the canvas edge, and at the canvas edge when the art stops further short, so it never covers a button or prompt beyond the art. The strips continue the art's repeat at the bar's own density (the strip's sampler wraps). Vertically, a wide shallow piece within 24 of the top or bottom edge reaches that edge |
| a mark: no larger than 96 either way, not repeating, 1 to 16 units inside a canvas edge (a corner bracket) | not stretched; moved so it keeps its distance from the window's edge, scaled like the art |
| background art (below) | keeps the full view on the fitted axis: nothing to extend |
| any other piece (text, model view, a piece away from the edges, a rotated quad) | fitted as it is |

A strip's clip is the piece's, with an edge within 24 of a canvas edge taken as that edge, so a scissor a few units short of the edge does not cut the strip off at the canvas. A strip is drawn after its piece, unless text or art that is not a frame piece was drawn earlier on the strip's ground: it then goes under the earliest such piece, so a strip never covers text.

A window taller than the canvas (narrower than 4:3) fits by width; the same rules widen the canvas vertically.

Background art is classified before the fit (`native_render::ui_fit::background`, per axis, from the piece's four corners and texture coordinates alone), the same cases as the guest path ([high-resolution-widescreen.md](../post/high-resolution-widescreen.md), "Menus and the UI fit"):

| Case | Rule | Example |
|---|---|---|
| Edge to edge | an axis-aligned quad or fill reaching both canvas edges on a shrunk axis | the title backdrop, a full-view fade, the dialog dim |
| Long bitmap | a quad reaching one canvas edge whose whole bitmap at its drawn scale (piece length over the share of the texture it shows) is at least the canvas length | the main menu's scrolling strips |
| Whole view | an item marked `OverlayItem::whole_view`, on both axes: the HUD's screen rectangle when it covers its whole window (`native_hud::screen_rect`) and the fade (`native_hud::fade`) | the black overlay at a round's start, over each split-screen view |
| Bar, panel, tab, text, model view | keeps the fit (a bar and an edge panel grow strips as above) | the title bar, a list's panel |

`ui_fit::fit_overlay` places the list: every item is mapped in its own fit (`item_fit`: the shrunk axes a background piece keeps are the identity, so it spans the window on that axis and still fits the other), its clip likewise; glyphs and the rest take the menu fit. The fit's maths are `canvas_fit` (`window_fit`, `map_point`, `map_rect`; `render_bridge::ui_layout` re-exports them).

The classification takes the canvas as the view, so a menu inside a split-screen viewport fits about that viewport's centre with the canvas's edges as its edge test. A fill over a split-screen view reaches no canvas edge on the inner side, so it is marked whole-view where it is made (`ui_fit::kept`), and the widen makes no strips for it. Test: `ui_fit::hud_place_tests::a_split_views_whole_view_fill_keeps_its_whole_view_under_a_fit`.

```
 wide window (16:10)                      tall window (9:16)
+------------------------------------------+   +--------------------+
|######## header bar (SETTINGS) ###########|   |####### strip ######|
|######+--------------------------+########|   |####### header ####|
|      |  4:3 canvas, centred     |        |   |+------------------+|
|######+--------------------------+########|   ||  4:3 canvas,     ||
|######## footer bar ######################|   ||  fitted by width ||
+------------------------------------------+   |+------------------+|
   strips: edge column held; a mark (corner    |####### footer #####|
   bracket) sits at the window's corner        |####### strip ######|
                                               +--------------------+
```

The strips copy the piece's item (material, blend, clip mapped like the piece's), so they draw as it does; one whose coordinates continue past the bitmap's own 0 to 1 carries a wrapping sampler, so the repeat renders. HUD lists are not widened: their groups hold their own anchors. Tests: `hud_overlay::widen::tests`. The strips: `a_repeating_piece_tiles_its_strips`, `only_a_repeat_tiles`, `a_bar_tiles_its_strips_without_a_repeat_of_its_own`, `a_bar_runs_to_the_window_edge`. Menu lists (settings, video settings, main menu, lobby) at twelve window shapes, 4:3 to 32:9, portrait, small and 6K: `menu_frames_reach_the_window_edge_at_every_aspect`, `menu_strips_never_cover_content_and_stay_in_the_window`, `menu_text_and_marks_scale_uniformly_at_every_aspect`, `a_tall_window_widens_vertically`. Menu background: `ui_gpu::tests::a_16_9_menu_keeps_widgets_4_3_and_spans_background_art`.

### Quick Options on the matchmaking pane

The matchmaking pane's six option rows call the Quick Options formatter
`0x25092c` (returns `0x251ee4`..`0x251f6b`), which picks its page from the
variant's engine index. A script record has none, so its page was empty.
`MATCH_QUICK_OPTIONS_ENGINE` (`0x25094e`, `lobby_options.rs`) gives the
formatter the filed retail type's index for those calls only; the values
come from the session's own variant.

## Related

[native-post-hud.md](../post/native-post-hud.md), [native-ui-producers.md](native-ui-producers.md), [native-hud-overlay.md](native-hud-overlay.md), [native-post.md](../post/native-post.md), [retire-d3d.md](../../../graphics/retire-d3d.md), [formats/ui.md](../../../formats/tags/ui.md).
