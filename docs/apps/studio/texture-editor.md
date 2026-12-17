# The texture editor (a bitmap tag's editor)

Status: Partly built. The canvas, its views, the tools, the live preview and the saves are built and tested off screen; the drawn canvas, the PNG drop and the paired game's refresh are not run on a window or a game yet.
Code: `crates/apps/studio/src/ui/textures.rs` (`canvas`, `strip`, `inspector`, `size_box`, `sequences_tab`, the page's drawn icons `Pix`), `app/textures.rs` (`BitmapAction`), `app/texture_editor.rs` (clipboard, recent colours, preview, drop, save cost, package save), `api/bitmaps.rs` (`bitmap.*`), `crates/tools/bitmap-edit` (the pixels). Tests: `crates/tools/bitmap-edit/tests/editor.rs`, `api::tests::texture_editor_tests`, `api::tests::bitmaps_tests`, `ui::textures::tests`.
Switch: none.

A bitmap tag of the open map opens in the texture editor on the Bench (from Scenario tags, the tag library or any reference to it) and its images are edited in place. Every edit is a `bitmap_edit::BitmapOp` performed through `BitmapAction::Apply`, the step the `bitmap.*` methods take, so the window and an agent make the same edit and the same undo step. An edit shows on the canvas as it is made, in the level view (`viewport/paint.rs`) and on a paired game (`play::raw_sync`), as a stroke does.

## Layout

**Open editor: Textures** opens the `textures` tab. It lists the open
scenario's bitmaps beside the canvas and inspector. With no scenario
open, the canvas offers to open one. Closing the tab leaves the
scenario and its edits open.

The canvas is the middle of the page. Every value is a bar, a dial, a
swatch or a picture dragged in place
([design-standards.md](design-standards.md#visual-tools)); nothing is a
number box.

```
+-- bitmaps ---+-- canvas ------------------------------------------+-- inspector -------------------+
| [Filter    ] | floor_metal  D2 DXT1  [Image ▓▓░░] [0|1|2] [Slice ▓░] | [◐ Tool](⚙)(▣)(≣)(⎙) icon tabs |
| floor_metal• | [B|E|S|G|I|M] | [■][□] | [r g b a] | [▤ R G B A ▦]   | -----------                    |
| wall_panel   |   | (⊞)(#) [Mip ▓░░] [Read only] | (-)(1:1)(⛶)(+)    | ✎ Brush                        |
| glass        |   | (↶)(↷)(⏮)                                       | [ o o o o o o o o o o ]  stroke |
|              | +-----------+-----------+-----------+               | [Size ▓▓░░░] [Hardness ▓▓▓░]   |
|              | |           |           |           |               | [Opacity ▓▓▓▓] [Spacing ▓░░░]  |
|              | +-----------+===========+-----------+  tiled 3 x 3  | ■ ■ ■ ■ ■  recent colours       |
|              | |           |  layer    |  [sprite] |  centre       | (⧉)(✂)(▤) │ (●)(○)  selection |
|              | +-----------+===========+-----------+  outlined     |                                |
|              | [! Seam shows]                                      |                                |
+--------------+-----------------------------------------------------+--------------------------------+
```

The **bitmaps** list is the map's bitmaps under a filter; an accent dot at
the end of a row marks one with edits, and its tooltip names the whole
tag. Under 640 points wide the inspector folds above the canvas
(**Tools and image**).

The **strip** over the canvas is one row of icon groups with a hairline
between them, wrapping when the window is narrow:

| Group | Controls | Does |
|---|---|---|
| Tools | Brush (B), Eraser (E), Clone (S), Fill (G), Eyedropper (I), Select (M), in one well | the tool in use, raised |
| Colours | the colour and the other colour, each a swatch with its alpha over a checker | a click opens its picker; X swaps them |
| Channels | a dot each for red, green, blue and alpha (alpha half filled) | the channels every tool writes, lit when on; the last one left on is alpha |
| View | RGB, R, G, B, A, checker, in one well | the channel view (`bitmap_edit::View`) |
| Tile, grid, mip | the 3 x 3 tile toggle, the grid toggle, the **Mip** bar (only when the image has mips) and a **Read only** badge above mip 0 | as [the canvas](#the-canvas) says |
| Zoom | out, actual size, fit the window, in | zoom from 0.25 to 64; Cmd or Ctrl and the wheel too |
| Document | Undo, Redo, Revert | the bitmap's document: one step per stroke, fill, adjustment, move, paste, cut, import, reshape or sprite edit. Revert asks for confirmation by bitmap name and clears paint and shape history. The reloaded bitmap stays selected. |

Above the strip, the bitmap's name, its kind and format, and where there
is more than one: an **Image** bar, the cube faces as segments, a
**Slice** bar.

The **inspector** shows one section at a time under icon tabs:

| Tab | Shows |
|---|---|
| Tool | the tool in use and only its options: a brush's stroke as it would paint (stamps at its spacing, each ring as its hardness covers it, at its opacity) over **Size** (1 to 256 px, or the size when it is more), **Hardness**, **Opacity** and **Spacing** (0.05 to 2) bars; Fill's **Tolerance**; one line for the clone source, the eyedropper and Select. The recent colours for a tool that paints one. Copy, Cut, Paste, Select all and Select none once the tool is Select or there is a selection or a copy |
| Adjust | [Adjustments](#adjustments) |
| Image | [Image, PNG and saves](#image-png-and-saves): where the pixels are, the size picture, the format, the save cost, adding an image |
| Sequences | [Sequences and sprites](#sequences-and-sprites) |
| File | Import a PNG, Generate, Export a PNG, Save to package; a PNG dropped on the canvas |

## The canvas

| Part | Does |
|---|---|
| Zoom and pan | the zoom tools (0.25 to 64; **Fit** fills the window, 3 x 3 when tiled), Cmd or Ctrl and the wheel, a middle drag to pan |
| Pixel grid | lines between pixels (of the mip on show) once one is 8 points across; the grid toggle turns it off |
| Channel view | `bitmap_edit::View`: **RGB** (colour, opaque), **R**, **G**, **B**, **A** (one channel as grey), the checker (the colour blended by its alpha over an 8 point checker) |
| Mip | the chain a box filter makes from the layer, in linear light with colour weighted by alpha (`bitmap_edit::mip`), each level drawn at the layer's size so it lines up; read only, the tools paint mip 0. The bar's tooltip gives the level's size |
| Tile 3x3 | the layer drawn 3 x 3 with the centre outlined; the pointer's hint wraps (`bitmap_edit::wrap`, `tiled_pixel`); a tool acts in the tile its press began in. A badge under the canvas reads **Seam shows** when the mean step across a wrapped edge is over twice the mean step between neighbours inside plus 4 (`bitmap_edit::seams`, `seam_shows`), **Tiles cleanly** otherwise; its tooltip has the four numbers |
| Sprites | every sprite cut from the image on show is outlined; the sprite picked in the **Sequences** tab is drawn in the accent with its corners, and while that tab is on show its box is dragged here |
| Preview | an adjustment being set shows here (`Bitmap::preview`), the layer unchanged |
| Hint | under the pointer, the pixel's position and its R, G, B and A |

The canvas texture follows the bitmap's dirty rectangles for mip 0 with no preview (`take_view_dirty`, each rectangle through the channel view). A mip or a preview is made whole again when the bitmap's revision, the view, the mip or the previewed op changes (`ui/textures.rs`, `Shown`).

## Tools

| Tool | Key | Does |
|---|---|---|
| Brush | B | round stamp, size, hardness (the fully covered share of the radius, then a smoothstep to the rim), opacity, spacing, in linear light; Shift+click is a line from the last point |
| Eraser | E | the brush taking alpha away |
| Clone | S | a click (or Alt+click) sets the source; a stroke copies from it at the offset to its first stamp, reading the layer as the stroke began |
| Fill | G | flood by tolerance, within the selection when there is one |
| Eyedropper | I | the pixel under the pointer becomes the colour |
| Select | M | a drag makes a rectangle; a drag inside it moves its pixels (Alt copies them), one `BitmapOp::Move` when let go, transparent black left behind |

Over the canvas: X swaps the colours, `[` and `]` size the brush (1 to 512), Cmd (Ctrl) C, X and V copy, cut and paste the selection, Cmd A and D select all and none, Delete clears the selection to transparent black, Esc drops it. The channels written (R, G, B, A in the strip) limit every tool.

The recent colours: twelve swatches, newest first, each colour painted, filled with or picked once (`Textures::remember`). A click makes one the colour.

### The selection's clipboard

**Copy** keeps the selection's pixels (the whole layer without one) in the tool (`Textures::clipboard`). **Paste** writes them at the selection's top left (else the layer's), unresampled: what hangs off the layer is cropped (`bitmap_edit::paste`), the write is a `BitmapOp::Import` of the part that lands, and the selection becomes that part. Its tooltip gives the copy's size. **Cut** copies, then fills the copied pixels with transparent black. Paste works across images and bitmaps. Each edit is one undo step.

## Adjustments

The **Adjust** tab picks one adjustment from six tiles, each a small
picture of what it does (Levels, Hue, Light, Tint, Blur, Sharpen), sets
it with its controls, and **Apply** (the tab's primary verb) makes it,
over the selection (the whole layer without one) on the written
channels. With the **Preview** switch on the canvas shows it as the
controls move (`BitmapAction::Preview`); nothing is edited and there is
no undo step until **Apply**. A preview goes when it is applied, another
image is shown, or another tab is. The reset icon puts the controls back
to doing nothing.

```
[Levels][ Hue ][Light][ Tint][ Blur][Sharp]   tiles
 Black to white, then gamma
 [|▓▓▓▓▓▓▓▓|      ] [Gamma ▓▓▓░░░]            range bar, value bar
 (o ) Preview   [ Apply levels ]  (x)
 (◧) │ (⇆)(⇅)(↷)(↻)(↶)
 [R|G|B|A|Luma] (●→○)                         copy channel
```

| Adjustment | Controls | Does (`bitmap_edit::Adjust`) |
|---|---|---|
| Levels | one range bar for black and white (0 to 1, white at least 0.01 above black), a **Gamma** bar (0.1 to 5) | `((v - black) / (white - black)) ^ (1 / gamma)` on the encoded value |
| Hue and saturation | a **Hue** compass dial (-180 to 180 degrees), **Saturation** and **Value** bars (0 to 2) | HSV turn and multipliers; alpha stays |
| Brightness and contrast | **Brightness** (-1 to 1) and **Contrast** (-1 to 0.95) bars | `(v - 0.5) * tan((contrast + 1) * pi / 4) + 0.5 + brightness` |
| Tint | one swatch, an **Amount** bar (0 to 1) | the Rec. 601 grey times the colour, mixed in by the amount; alpha stays |
| Blur | a **Radius** bar (1 to 16; `bitmap.adjust` takes up to 64), the **Wrap edges** switch | the box mean of the `2r + 1` square, colour weighted by alpha; past the layer's edge the edge repeats, or with **Wrap edges** the opposite side does (for tiling textures); pixels outside the selection are read, not written |
| Sharpen | **Amount** (0 to 5; the API takes up to 10) and **Radius** bars, the **Wrap edges** switch | unsharp mask, `v + amount * (v - blur(v))` |

Under them, one icon each: invert, the two flips and the three turns (a
quarter turn is greyed, saying why, unless the selection or the image is
square), and **Copy channel**: the source channel as segments, then the
icon that writes it into the written channels. Each is one undo step, as
in [modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit).

## Image, PNG and saves

The **Image** tab:

```
[≡ local]  [! Resized]               where the pixels are; a pending reshape
+------------+  DXT1 ▾
|▓▓▓▓▓▓▓░    |  (✦)(✓)               Auto, Resize
|▓▓▓▓▓▓▓░    |  ════════ stored
|▓▓▓▓▓▓▓■    |  ══════   asked        save cost
|┄┄┄┄┄┄┄┘    |
+------------+
(+)(⚡)                               add an image, generate one
```

| Control | Does |
|---|---|
| Badge | where the image's pixels are (`local`, `shared`...; the tooltip has the mips stored), or **Added** for an image added in Studio; **Resized** while a reshape waits for the save, the size and format in its tooltip |
| Size picture | each side's power of two across the box (1 to 4096), the stored size outlined, the size asked for filled with a handle at its corner. Drag to set both sides in powers of two; the sizes show under the pointer; a double-click types exact ones (`size_box`) |
| Format, Auto, Resize | the format as a menu; **Auto** picks the one that suits the picture at the size asked for (`App::suggest_bitmap_format`); **Resize** is `BitmapAction::Reshape` (`bitmap.reshape`), one undo step, greyed while the size and format are the image's own |
| Save cost | two thin bars: what is stored over what the size and format asked for would take, warm when it grows; the tooltip has both (`App::bitmap_save_cost`, `image_bytes`: texels or 4 x 4 DXT blocks over the mip chain `assets::write::reshaped` gives, times faces and slices, without the chain's padding). A size or format the save refuses shows its reason |
| Add image, generate | `bitmap.image.add` and `image.generate` with a new slot; greyed with the reason when the bitmap cannot move or the image is not 2D |

The **File** tab, one icon each:

| Control | Does |
|---|---|
| Import, a PNG dropped on the canvas | replaces the image, or the selection, resampled (box down, bilinear up). A drop goes to the canvas drawn in the frame before (`Textures::png_drop`, `canvas_frame`); with no canvas on show the window's drop takes it |
| Generate | a new picture for this image from a prompt and references (`ImageAction::Open`) |
| Export | the layer as a PNG, never into a Git checkout |
| Save to package | `App::save_bitmap_to_package`: the image (face 0, slice 0, a 2D image) as `sources/<name>.png` (`sources/<name>.image<n>.png` for image n) in the edit target (else `scratch`, named in the tooltip), and one `raw` patch for the tag in the edit strip's scope; a second save rewrites the PNG and keeps the patch. The package's `bitmap` builder writes it as one ARGB8888 image without mips, as [pixels.md](pixels.md#save) says |

The map's own save (`doc.save` on `bitmaps`) writes the edits into the map as [modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit) describes; **Save to package** is apart from it.

## Sequences and sprites

The **Sequences** tab folds each sequence (the tag's own, then the added
ones) under its label; the fold's tooltip gives its images and sprites.

| Part | Does |
|---|---|
| Label, **First**, **Count** | the sequence's label and its images, as bars over the bitmap's images |
| Sprite tiles | each a square of the image with the sprite's box in it; a click picks the sprite, again drops it |
| The canvas | the picked sprite's box in the accent; while the tab is on show a drag inside it moves it and a drag on a corner sizes it, on whole pixels (`drag_bounds`, `snap_bounds`) |
| Sprite card | the picked sprite's **Image** bar, **Reg x** and **Reg y** bars (either side of 0 to twice the stored point) and Remove |
| Plus icons | add a sprite (a copy of the last, or the whole first image); under the sequences, add one for the image on show. With none the tab says so, with **Add a sequence** |

Each change is one undo step when it is let go (`SetSequence`,
`SetSprite`, `RemoveSprite`).

```
v walk                                  (tooltip: images 0 to 3, 4 sprites)
  [Label      ]
  [First ▓░░░] [Count ▓▓▓░]
  [▣][▣][▣][▣] (+)                       sprite tiles, add a sprite
  ⬚ Sprite 2
  Drag its box or a corner on the canvas.
  [Image ▓▓░] [Reg x ▓▓░] [Reg y ▓░░] (🗑)
(+)                                     add a sequence
```

## Agent API

`api/bitmaps.rs`. The methods the tab adds; the rest are in [agent-api-extensions.md](agent-api/agent-api-extensions.md).

| Method | Params | Answers |
|---|---|---|
| `bitmap.adjust` | `bitmap`, `image?`, `face?`, `slice?`, one of `invert`, `levels`, `hsv`, `brightness_contrast {brightness?, contrast?}`, `tint {color, amount?}`, `blur {radius, wrap?}`, `sharpen {amount?, radius?, wrap?}`, `rect?`, `channels?` | `dirty`, `tiles`, `edited` |
| `bitmap.adjust.preview` | `bitmap.adjust`'s, or `clear: true` | `showing`, `kind`, `rect`, `before` and `after` (each channel's mean over `rect`) |
| `bitmap.move` | `bitmap`, `rect`, `by: [dx, dy]` or `to: [x, y]`, `copy?`, `fill?` | `dirty`, `tiles`, `edited`, `moved_to` |
| `bitmap.save` | `bitmap`, `image?`, `package?` | `package`, `patch`, `source`, `width`, `height` |

```sh
h2 studio bitmap.adjust.preview '{"bitmap":"floor","blur":{"radius":2,"wrap":true}}'
h2 studio bitmap.adjust '{"bitmap":"floor","blur":{"radius":2,"wrap":true}}'
h2 studio bitmap.move '{"bitmap":"floor","rect":{"x":0,"y":0,"w":16,"h":16},"by":[32,0],"copy":true}'
h2 studio bitmap.save '{"bitmap":"floor"}'
```

## Rules and limits

- A mip above 0 is read only, and so is an image `bitmap.read` marks locked.
- In the tiled view a tool acts on the tile its press began in; a stroke across an edge stops at the edge rather than wrapping onto the other side.
- The clipboard's keys act only while the pointer is over the canvas, so the window's own copy and paste keep theirs elsewhere.
- The preview is the canvas's alone: the level view and a paired game change at **Apply**.
- **Save to package** holds one 2D picture per image; a cube map or a volume saves with the map.

## Not verified

- The drawn canvas (views, grid, checker, tiled preview, selection drag, the sprite box drag), the strip's drawn icons and the PNG drop on a window.
- The level view and a paired game following an applied adjustment, a move and a paste, which take the path a stroke takes.

## Related

- [modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit): the canvas, the encoder and the map's save.
- [pixels.md](pixels.md): the Pixels bench and its `raw` patch.
- [realtime-edits.md](realtime-edits.md): the live push to a paired game.
