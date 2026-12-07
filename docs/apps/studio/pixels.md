# Pixels: the bitmap bench

Status: built; the canvas, the 3D preview and the paired-game reach are not run on a window or a game yet. The Bench of a `B` (Bitmap) node: a simple Photoshop for a bitmap tag, with the bitmap wrapped on an object that uses it beside the image, over the frame in [frame.md](frame.md).
Code: `crates/tools/workspace/src/pixels.rs` (the document), `crates/apps/studio/src/app/pixels.rs` (the bench's state, send and save), `app/bitmap_preview.rs` (the 3D preview), `ui/pixels.rs` (the bench), `api/pixels.rs` (`pixels.*`, `bitmap.preview`), `tags::model::material_shaders` (a render model's shaders).
Tests: `workspace::pixels::tests` (arithmetic of a stroke, fill, mips, history, the `raw` round trip), `app::bitmap_preview::tests` (the reference chain, the shapes, sampling, which faces take the bitmap), `api::tests::pixels_tests` (the same through the socket), `every_method_in_methods_has_a_test`.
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

## On an object

The bitmap drawn on something in 3D, so a stroke is judged where the game shows it.

```
bitm ──named by──▶ shad ──material of──▶ mode ──drawn by──▶ object
                (shader_bitmaps)    (material_shaders)   (obje.model's render model)
```

| Step | Read from the shown map |
|---|---|
| shaders | every `shad` whose bitmap parameters name the bitmap (`native_render::load::shader_bitmaps`) |
| render models | every `mode` with a material whose shader is one of those (`tags::model::material_shaders`: the header and the materials block, no section decoded) |
| users | every object (`obje` and its children) whose model draws one of those render models; a render model no object draws (a first-person model) is a user of its own |

`App::bitmap_users` reads the chain once per map and bitmap, `users_of` orders it (objects by path, then the lone render models) and keeps 64.

| Subject | Drawn |
|---|---|
| a user | its model at rest (`preview::object`, or `preview::render_model` for a lone render model); faces of a material that names the bitmap sample the document, the others keep their own base map, else grey |
| Sphere | one wrap of the bitmap round the middle, top to bottom |
| Cube | the whole bitmap on each face |
| Plane | the bitmap once, lying flat |

The first user is shown; with none, the sphere. The picture is drawn on the CPU (`bitmap_preview::render`, `model_view::raster::Canvas::triangle_with`, perspective-correct), nearest texel, UVs wrapping, lit from the eye, alpha ignored: in Halo 2 a bitmap's alpha is mostly a mask. It is drawn again when the document's revision, the subject, the orbit, the size or the map changes, so a stroke shows on the object the frame it lands. A shader's own scale of the bitmap is not applied: a detail map tiles once per UV unit.

## The bench

```
┌ Pixels ─────────────────────────────────────────────────────────────────────┐
│ (✎)(▭)(▮)(⌖) │ (↶)(↷) │ [Size ▓▓▓░░ 24 px] [Hardness ▓▓▓▓░] ■               │
│ (⤢)(🔍) │ (🎨|👁|▤) │ (▦ UV wires)       ┌ On an object ───────────────────┐ │
│ ┌──────────────────────────────────────┐ │ crate_a                         │ │
│ │                                      │ │         ╱▔▔▔▔▔╲                 │ │
│ │         the image, every texel       │ │        │▒▒▒▒▒▒▒│  drag: turn    │ │
│ │         UV wires over it             │ │         ╲▁▁▁▁▁╱   wheel: zoom   │ │
│ │                                      │ │ Used by 3                       │ │
│ └──────────────────────────────────────┘ │ (crate_a)(crate_b)(crate)       │ │
│                                          │ [◯ Sphere] [▣ Cube] [▬ Plane]   │ │
│                                          └─────────────────────────────────┘ │
│ ▾ Layers   (👁) layer 1   (👁) image (disc image)        (+)(🗑)             │
│ ▸ Image      ▸ Import and save                                              │
└─────────────────────────────────────────────────────────────────────────────┘
```

| Part | Does |
|---|---|
| tool strip | The four pens as drawn icons in one run (Brush, Erase, Fill, Picker; the name is the tooltip), a hairline, Undo and Redo as icon tools that grey with their reason, a hairline, then the brush as bars (`controls::value_bar` Size 1 to 128 px and Hardness 0 to 1; Fill shows `controls::count_bar` Tolerance 0 to 255 instead) and the colour as one `controls::swatch`. A bar's number shows only on hover or while dragged; a double-click types one |
| view strip | Fit and 1:1 as icon tools, the channels as an icon segment (**Colour** is opaque and the default, **Alpha** shows the alpha as grey, **Both** draws the colour over a checker), and UV wires as an icon toggle |
| canvas | the image as one texture at its zoom, every texel; wheel zooms; a drag is one stroke; the mip chosen shows read-only; the UV edges of the model open in the Modeling tool's edit mode (`pixels_wires`, from `session.mesh(active)`) are drawn over it |
| On an object | the 3D preview; a chip per user (its tooltip names the shaders), then the three shapes as tiles that paint themselves (sphere, cube, plane; `controls::thumbnail_grid`). Beside the canvas in a window 760 points wide or more, under it otherwise. Double-click resets the view |
| Layers | one row per layer: an eye toggle, the name (faint while hidden), the active one selected; Add and Remove as icon tools (layer 0 stays) |
| Image | folded; the mip chain as thumbnails (a click shows that mip); the size as a menu of halves and doubles; the format |
| Import and save | folded; a PNG as the image or a layer; Save as raw patch |

The pen icons are drawn in `ui/pixels.rs` (`paint_pen`): the icon font has no brush, eraser, bucket or pipette.

The bench is the primary lens of a `bitm` link (`ui::frame::link_body`).

The canvas is the decoded bitmap whole (`assets::decode_image`, the bytes the Textures tool shows): no texel of a large image is skipped, and an alpha mask draws a checker only under **Both**.
