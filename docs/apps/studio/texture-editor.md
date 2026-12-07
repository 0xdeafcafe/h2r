# The texture editor (the Bitmaps tab)

Status: Partly built. The canvas, its views, the tools, the live preview and the saves are built and tested off screen; the drawn canvas, the PNG drop and the paired game's refresh are not run on a window or a game yet.
Code: `crates/apps/studio/src/ui/textures.rs` (`canvas`, `inspector`), `ui/level_assets.rs` (`level_bitmaps`), `app/textures.rs` (`BitmapAction`), `app/texture_editor.rs` (clipboard, recent colours, preview, drop, save cost, package save), `api/bitmaps.rs` (`bitmap.*`), `crates/tools/bitmap-edit` (the pixels). Tests: `crates/tools/bitmap-edit/tests/editor.rs`, `api::tests::texture_editor_tests`, `api::tests::bitmaps_tests`.
Switch: none.

The level's **Bitmaps** tab picks a bitmap of the open map and edits its images in place. Every edit is a `bitmap_edit::BitmapOp` performed through `BitmapAction::Apply`, the step the `bitmap.*` methods take, so the window and an agent make the same edit and the same undo step. An edit shows on the canvas as it is made, in the level view (`viewport/paint.rs`) and on a paired game (`play::raw_sync`), as a stroke does.

## Layout

```
+-- Bitmaps tab ---------------------------------------------------------+
| bitmap list (filter, hover preview)          [Open full editor]        |
+-- tools column (300) --+-- canvas -------------------------------------+
| Tool: size, hardness,  | name  kind format  [Image] [Face] [Slice]     |
|  opacity, spacing,     | (o)Brush (o)Eraser (o)Clone (o)Fill ...  Zoom |
|  colour, other colour, | [RGB v] [Mip 0 256x256 v] [ ]Tile 3x3 [x]Grid |
|  recent swatches,      | +-------+-------+-------+                     |
|  channels              | |       |       |       |  tiled: 3 x 3,     |
| Selection: copy, cut,  | +-------+=======+-------+  centre outlined    |
|  paste                 | |       | layer |       |                     |
| Adjust: kind, fields,  | +-------+=======+-------+                     |
|  Preview, Apply, Reset |                          Seams: ...           |
| Image: size, format,   |                                               |
|  cost, add image,      |                                               |
|  sequences             |                                               |
| PNG: import, generate, |                                               |
|  export, save to pkg   |                                               |
| Undo Redo Revert       |                                               |
+------------------------+-----------------------------------------------+
```

Under 640 points wide the tools fold above the canvas (**Tools and image**).

## The canvas

| Part | Does |
|---|---|
| Zoom and pan | the zoom slider (0.25 to 64), Cmd or Ctrl and the wheel, a middle drag to pan |
| Pixel grid | lines between pixels (of the mip on show) once one is 8 points across; **Grid** turns it off |
| Channel view | `bitmap_edit::View`: **RGB** (colour, opaque), **R**, **G**, **B**, **A** (one channel as grey), **Alpha over checker** (the colour blended by its alpha over an 8 point checker) |
| Mip | the chain a box filter makes from the layer, in linear light with colour weighted by alpha (`bitmap_edit::mip`), each level drawn at the layer's size so it lines up; read only, the tools paint mip 0 |
| Tile 3x3 | the layer drawn 3 x 3 with the centre outlined; the readout wraps (`bitmap_edit::wrap`, `tiled_pixel`); a tool acts in the tile its press began in; **Seams** prints `bitmap_edit::seams`: the mean step across each wrapped edge beside the mean step between neighbours inside |
| Preview | an adjustment being set shows here (`Bitmap::preview`), the layer unchanged |

The canvas texture follows the bitmap's dirty rectangles for mip 0 with no preview (`take_view_dirty`, each rectangle through the channel view). A mip or a preview is made whole again when the bitmap's revision, the view, the mip or the previewed op changes (`ui/textures.rs`, `Shown`).

## Tools

| Tool | Key | Does |
|---|---|---|
| Brush | B | round stamp, size, hardness (the fully covered share of the radius, then a smoothstep to the rim), opacity, spacing, in linear light; Shift+click is a line from the last point |
| Eraser | E | the brush taking alpha away |
| Clone | S | Alt+click sets the source; a stroke copies from it at the offset to its first stamp, reading the layer as the stroke began |
| Fill | G | flood by tolerance, within the selection when there is one |
| Eyedropper | I | the pixel under the pointer becomes the colour |
| Select | M | a drag makes a rectangle; a drag inside it moves its pixels (Alt copies them), one `BitmapOp::Move` when let go, transparent black left behind |

Over the canvas: X swaps the colours, `[` and `]` size the brush, Cmd (Ctrl) C, X and V copy, cut and paste the selection, Cmd A and D select all and none, Delete clears the selection to transparent black, Esc drops it. The ticked channels (R, G, B, A) limit every tool.

The colour, the other colour and the recent colours: twelve swatches, newest first, each colour painted, filled with or picked once (`Textures::remember`). A click makes one the colour.

### The selection's clipboard

**Copy** keeps the selection's pixels (the whole layer without one) in the tool (`Textures::clipboard`). **Paste** writes them at the selection's top left (else the layer's), unresampled: what hangs off the layer is cropped (`bitmap_edit::paste`), the write is a `BitmapOp::Import` of the part that lands, and the selection becomes that part. **Cut** copies, then fills the copied pixels with transparent black. Paste works across images and bitmaps. Each edit is one undo step.

## Adjustments

The **Adjust** section takes one adjustment, its fields, and **Apply**, over the selection (the whole layer without one) on the ticked channels. With **Preview** ticked the canvas shows it as the fields move (`BitmapAction::Preview`); nothing is edited and there is no undo step until **Apply**. A preview goes when it is applied, another image is shown, or the section closes.

| Adjustment | Fields | Does (`bitmap_edit::Adjust`) |
|---|---|---|
| Levels | black, white, gamma | `((v - black) / (white - black)) ^ (1 / gamma)` on the encoded value |
| Hue and saturation | hue (degrees), saturation, value | HSV turn and multipliers; alpha stays |
| Brightness and contrast | brightness -1 to 1, contrast -1 to under 1 | `(v - 0.5) * tan((contrast + 1) * pi / 4) + 0.5 + brightness` |
| Tint | colour, amount | the Rec. 601 grey times the colour, mixed in by the amount; alpha stays |
| Blur | radius 1 to 64, wrap | the box mean of the `2r + 1` square, colour weighted by alpha; past the layer's edge the edge repeats, or with **Wrap** the opposite side does (for tiling textures); pixels outside the selection are read, not written |
| Sharpen | amount 0 to 10, radius, wrap | unsharp mask, `v + amount * (v - blur(v))` |

Invert, **Copy channel** and the flips and quarter turns are one click each, as in [modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit).

## Image, PNG and saves

| Control | Does |
|---|---|
| W, H, Format, Auto, Resize | `BitmapAction::Reshape` (`bitmap.reshape`); under the fields, the cost of the size and format as typed beside the stored one (`App::bitmap_save_cost`, `image_bytes`: texels or 4 x 4 DXT blocks over the mip chain `assets::write::reshaped` gives, times faces and slices, without the chain's padding); a size or format the save refuses shows its reason |
| Import..., a PNG dropped on the canvas | replaces the image, or the selection, resampled (box down, bilinear up). A drop goes to the canvas drawn in the frame before (`Textures::png_drop`, `canvas_frame`); with no canvas on show the window's drop takes it |
| Export... | the layer as a PNG, never into a Git checkout |
| Save to package | `App::save_bitmap_to_package`: the image (face 0, slice 0, a 2D image) as `sources/<name>.png` (`sources/<name>.image<n>.png` for image n) in the edit target (else `scratch`), and one `raw` patch for the tag in the edit strip's scope; a second save rewrites the PNG and keeps the patch. The package's `bitmap` builder writes it as one ARGB8888 image without mips, as [pixels.md](pixels.md#save) says |
| Undo, Redo, Revert | the bitmap's document: one step per stroke, fill, adjustment, move, paste, cut, import or reshape |

The map's own save (`doc.save` on `bitmaps`) writes the edits into the map as [modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit) describes; **Save to package** is apart from it.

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

- The drawn canvas (views, grid, checker, tiled preview, selection drag) and the PNG drop on a window.
- The level view and a paired game following an applied adjustment, a move and a paste, which take the path a stroke takes.

## Related

- [modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit): the canvas, the encoder and the map's save.
- [pixels.md](pixels.md): the Pixels bench and its `raw` patch.
- [realtime-edits.md](realtime-edits.md): the live push to a paired game.
