# bitmap-edit

The picture document and the canvas of `h2studio`. The document is layers, groups, adjustments, masks and a selection, painted with one brush engine; the Pixels bench (`workspace::pixels`) is a flat one. The Textures tool's canvas is an RGBA8 image in shared tiles, a brush and eraser, a clone stamp, fill, levels, hue and invert, channel copy, flips and quarter turns, resampling and PNG in and out, with undo and a dirty-rectangle log. The edits are `BitmapOp` values, so the window's tools and the `bitmap.*` agent methods perform the same thing.

## Where it sits

`tools` domain. Depends on no workspace crate, only `serde` and `png`: it knows nothing of Halo formats. The editor (`crates/apps/studio`) decodes a bitmap's images through `assets::decode_image` into `Canvas`es, performs ops, shows the canvas and reads `Bitmap::take_dirty` for the live preview. The save encodes the changed tiles back into the map (`assets::write`).

## Layout

- `src/tiles.rs`: the tiles of 256 pixels as `Arc`s, rectangle read and write, changed tiles by pointer.
- `src/canvas.rs`: `Canvas`, RGBA8 in those tiles.
- `src/document.rs`: `Document`, the picture made of layers (`Node`: pixels, a group or an adjustment), its composite, its layer edits and its undo steps, which share every tile an edit did not write.
- `src/mask.rs`: `Mask`, one byte a pixel in the same tiles: combining, growing by the exact distance, feathering.
- `src/selection.rs`: `Select`, what the rectangle, ellipse, lasso and wand select.
- `src/masking.rs`: the document's selection, its layers' masks, and fills, clears and adjustments through the selection.
- `src/blend.rs`: `BlendMode`, the 25 layer modes of Photoshop CS4, and the composite of a pixel.
- `src/adjustment.rs`: `Adjustment`, the adjustment layers (levels, curves, hue and saturation, brightness and contrast, colour balance, invert), and `Curve`.
- `src/bitmap.rs`: `Bitmap` (layers per image face or slice, undo, stroke in progress, dirty log), `BitmapOp`, `Applied`, `LayerId`.
- `src/engine.rs`: `PaintBrush` and `BrushStroke`, a stroke as a sheet of coverage: size, hardness, opacity, flow, spacing, roundness, angle, tip picture and pressure.
- `src/painting.rs`: the document's strokes (brush, eraser, clone, heal; on pixels or a mask), gradient, bucket, text and transform.
- `src/mesh.rs`: painting on a model: `MeshMap` (faces laid on a picture by their UVs), `MeshHit`, `Document::stroke_on`, `stroke_model` and `pad_islands`.
- `src/pad.rs`: the gutter round a model's islands and `spread_colour`, the colour under clear pixels.
- `src/develop.rs`: `Photo`, `Develop` (the settings), `Preset`, `Developing` (settings with undo), `develop_all`: a picture developed from settings, the source never written.
- `src/heal.rs`, `src/gradient.rs`, `src/text.rs` (`GlyphSource`, the font its owner passes in), `src/warp.rs`: what those use.
- `src/brush.rs`: the Textures tool's `Brush`, `stamp`, `stamp_with` (a stamp whose colour comes from a sampler: the clone stamp), `Stroke`, `paint`, and the round tip and the spacing both brushes share.
- `src/fill.rs`: `fill_rect` and `flood` by tolerance, limited to a selection.
- `src/adjust.rs`: `Adjust` (invert, levels, hsv) over a rectangle and channels.
- `src/transform.rs`: `copy_channel` (a channel or the Rec. 601 luma into other channels) and `turn` (a flip or a quarter turn of a rectangle).
- `src/color.rs`: sRGB and linear light, `Channels`, `blend`.
- `src/resample.rs`: box down, bilinear up, in premultiplied linear light.
- `src/png_io.rs`: `encode_png` and `decode_png`.

## Tests

`cargo xtask test -p bitmap-edit`. All synthetic: stamp, line, clone, fill, channel copy and turn pixels; an undo snapshot sharing the tiles a stroke did not touch; the dirty log; resampling and PNG round trips; every blend mode against its formula, groups, adjustment layers and the tiles an undo step holds; what each selection tool selects, growing, feathering and masks; strokes, healing, gradients, the bucket, text and transforms; a stroke across a seam of a model meeting itself, round a corner and not through a wall; developing: the source unchanged, highlights over white brought back, no tone turned round, copy and paste, before and after; ops through JSON.

## Docs

- [bitmap-edit/picture-document.md](../../../docs/tools/bitmap-edit/picture-document.md): the document, painting, a model's seams, the game's formats and developing.
- [editor/modeling.md](../../../docs/tools/mesh-edit/modeling.md), "Texture editing"
- [editor/realtime-edits.md](../../../docs/apps/studio/realtime-edits.md), the pixel push the dirty log feeds
