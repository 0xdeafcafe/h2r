# Pixels: the bitmap bench

Status: built; the canvas and the paired-game reach are not run on a window or a game yet. The Bench of a `B` (Bitmap) node: a simple Photoshop for a bitmap tag, over the frame in [frame.md](frame.md).
Code: `crates/tools/workspace/src/pixels.rs` (the document), `crates/apps/studio/src/app/pixels.rs` (the bench's state, send and save), `ui/pixels.rs` (the bench), `api/pixels.rs` (`pixels.*`).
Tests: `workspace::pixels::tests` (arithmetic of a stroke, fill, mips, history, the `raw` round trip), `api::tests::pixels_tests` (the same through the socket), `every_method_in_methods_has_a_test`.
Switch: none.

## What the document is

A `Doc` is layers of one size. Layer 0 is the image (the open map's image 0 of the tag, or an import); the layers above are paint. Colour is 8-bit with straight alpha, blended source-over on the bytes, so a stroke's texels are `pixels::over` and nothing else.

| Edit | Does | Step |
|---|---|---|
| brush, erase | stamps a round brush (`size` diameter, `hardness` the fully covered share of the radius) along the points at most half a pixel apart; a texel takes the greatest cover of the stamps, so a crossing never builds up | one per stroke; none when no texel changes |
| fill | floods the 4-connected texels of the layer within `tolerance` of the one at `at`, replacing | one |
| picker | reads the composite at `at` into the brush colour | none |
| layers | add, remove (not layer 0), show, hide | one each |
| import | a PNG as the image (every layer resampled to it) or as a new layer (resampled to the document) | one |
| resize, format | every layer resampled; the format is one of `argb8888 dxt1 dxt3 dxt5 a8 y8` | one each |

Undo and redo swap the pixels of a stroke, or the whole state for a structural step. `mips()` is the chain of the composite, each level the mean of the 2 x 2 above it.

## To the game

A stroke reaches a paired game on the next frame through the path every bitmap edit takes. `App::pixels_send` writes the composite into the open map's copy of the bitmap (`BitmapOp::Import` on layer 0,0,0), and `play::raw_sync` sends the changed tiles. That holds while the tag is in the open map at the document's size. A resize, a format or a tag the open map lacks is saved and reloaded: `pixels.stroke` answers `live: false` and `pixels.save` answers `effect: reload`.

## Save

`pixels.save` writes into a local package: `sources/<name>.png` (the flattened image), `sources/<name>.pixels.json` and `sources/<name>.layer<n>.png` (the layers `pixels.import` opens again), and one `raw` patch (`image` 0, `source` the PNG) in `patches.yaml`, in the edit strip's scope. The patch of the same tag and maps is updated, not repeated. The lowering is the one in [tag-workspace.md](../../tools/workspace/tag-workspace.md) (`workspace::patches`): the `bitmap` builder reads the PNG. The `bitmap` builder writes one `ARGB8888` image with no mips, so a format other than `argb8888` and a size other than the disc's are recorded in the sidecar and not yet written to the tag.

## The bench

| Part | Does |
|---|---|
| tool strip | Brush, Erase, Fill, Picker; Undo, Redo; size, hardness, colour, fill tolerance |
| canvas | the image at its zoom over a checker, one rectangle per texel (blocks past 128 across); a drag is one stroke; the mip chosen shows read-only; the UV edges of the model open in the Modeling tool's edit mode (`pixels_wires`, from `session.mesh(active)`) are drawn over it |
| Layers | visibility, the active layer, add, remove |
| Image | size, format, mips |
| Import and save | a PNG as the image or a layer; Save as raw patch |

The bench is the primary lens of a `bitm` link (`ui::frame::link_body`).
