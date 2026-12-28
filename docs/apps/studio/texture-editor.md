# What `bitmap.*` does to a level's pictures

Status: Built and tested off screen; a paired game following an adjustment, a move and a paste is not run yet.
Code: `crates/apps/studio/src/app/textures.rs` (`BitmapAction`), `app/texture_editor.rs` (clipboard, recent colours, preview, save cost, package save), `api/bitmaps.rs` (`bitmap.*`), `crates/tools/bitmap-edit` (the pixels). Tests: `crates/tools/bitmap-edit/tests/editor.rs`, `api::tests::texture_editor_tests`, `api::tests::bitmaps_tests`.
Switch: none.

The window's page for a picture is the [Picture](design/picture.md) screen. Under it, every edit of a level's bitmap is a `bitmap_edit::BitmapOp` performed through `BitmapAction::Apply`, the step the `bitmap.*` methods take, so the window and an agent make the same edit and the same undo step. An edit shows on the page, in the level view (`viewport/paint.rs`) and on a paired game (`play::raw_sync`), as a stroke does.

## Adjustments

Over the selection (the whole layer without one), on the written channels.
`bitmap.adjust.preview` shows one without making it: no edit and no undo
step. A preview goes when it is applied or another image is chosen.

| Adjustment | Takes | Does (`bitmap_edit::Adjust`) |
|---|---|---|
| Levels | black and white (0 to 1, white at least 0.01 above black), gamma (0.1 to 5) | `((v - black) / (white - black)) ^ (1 / gamma)` on the encoded value |
| Hue and saturation | hue (-180 to 180 degrees), saturation and value (0 to 2) | HSV turn and multipliers; alpha stays |
| Brightness and contrast | brightness (-1 to 1) and contrast (-1 to 0.95) | `(v - 0.5) * tan((contrast + 1) * pi / 4) + 0.5 + brightness` |
| Tint | a colour, an amount (0 to 1) | the Rec. 601 grey times the colour, mixed in by the amount; alpha stays |
| Blur | a radius (1 to 64), whether it wraps | the box mean of the `2r + 1` square, colour weighted by alpha; past the layer's edge the edge repeats, or wrapped the opposite side does (for tiling textures); pixels outside the selection are read, not written |
| Sharpen | an amount (0 to 10) and a radius, whether it wraps | unsharp mask, `v + amount * (v - blur(v))` |

Invert, the two flips, the three turns (a quarter turn needs a square) and
copying one channel into others are one undo step each, as in
[modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit).

## Copies, sizes and saves

| Part | Does |
|---|---|
| Copy, cut, paste | `Textures::clipboard` keeps the selection's pixels (the whole layer without one). A paste is not resampled: what hangs off the layer is cropped (`bitmap_edit::paste`), and the selection becomes the part that landed. A cut leaves transparent black. One undo step each |
| A new size or format | `BitmapAction::Reshape` (`bitmap.reshape`), one undo step, written by the save. `App::suggest_bitmap_format` picks the format that suits the picture |
| What it costs | `App::bitmap_save_cost`, `image_bytes`: texels or 4 x 4 blocks over the smaller copies `assets::write::reshaped` gives, times faces and slices. A size or format the save refuses says why |
| Into a package | `App::save_bitmap_to_package`: one 2D image as `sources/<name>.png` (`sources/<name>.image<n>.png` for image n) in the edit target, else `scratch`, and one `raw` patch in the edit strip's scope. A second save writes the PNG again and keeps the patch. The `bitmap` builder writes it as [pixels.md](pixels.md#save) says |
| With the map | `doc.save` on `bitmaps`, as [modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit) describes. A cube map or a volume is saved only this way |

An image `bitmap.read` marks locked is read only.

## Agent API

`api/bitmaps.rs`. The methods for the above; the rest are in [agent-api-extensions.md](agent-api/agent-api-extensions.md).

| Method | Params | Answers |
|---|---|---|
| `bitmap.adjust` | `bitmap`, `image?`, `face?`, `slice?`, one of `invert`, `levels`, `hsv`, `brightness_contrast {brightness?, contrast?}`, `tint {color, amount?}`, `blur {radius, wrap?}`, `sharpen {amount?, radius?, wrap?}`, `rect?`, `channels?` | `dirty`, `tiles`, `edited` |
| `bitmap.adjust.preview` | `bitmap.adjust`'s, or `clear: true` | `showing`, `kind`, `rect`, `before` and `after` (each channel's mean over `rect`) |
| `bitmap.move` | `bitmap`, `rect`, `by: [dx, dy]` or `to: [x, y]`, `copy?`, `fill?` | `dirty`, `tiles`, `edited`, `moved_to` |
| `bitmap.save` | `bitmap`, `image?`, `package?` | `package`, `patch`, `source`, `width`, `height` |
| `bitmap.recolour` | `set?`: a list of `{bitmap, hue?, richness?, light?, contrast?, tint?, gradient?}` ([level-colours.md](../../tools/workspace/level-colours.md)) | `said`, `pictures`: every recipe the open level's package keeps. One step of Undo. `colour.pictures` lists the pictures there are ([colour.md](design/colour.md#for-agents)) |

```sh
h2 studio bitmap.adjust.preview '{"bitmap":"floor","blur":{"radius":2,"wrap":true}}'
h2 studio bitmap.adjust '{"bitmap":"floor","blur":{"radius":2,"wrap":true}}'
h2 studio bitmap.move '{"bitmap":"floor","rect":{"x":0,"y":0,"w":16,"h":16},"by":[32,0],"copy":true}'
h2 studio bitmap.save '{"bitmap":"floor"}'
h2 studio bitmap.recolour '{"set":[{"bitmap":"floor","light":-0.3,"hue":-20}]}'
```

## Related

- [modeling.md](../../tools/mesh-edit/modeling.md#texture-editing-bitmap-edit): the canvas, the encoder and the map's save.
- [pixels.md](pixels.md): the picture document and its `raw` patch.
- [realtime-edits.md](realtime-edits.md): the live push to a paired game.
