# Pixels: the bitmap bench

Status: built; the canvas, the 3D preview (Mapping and Shaded) and the paired-game reach are not run on a window or a game yet. The Bench of a `B` (Bitmap) node: a simple Photoshop for a bitmap tag, with the bitmap wrapped on an object that uses it beside the image, over the frame in [frame.md](frame.md).
Code: `crates/tools/workspace/src/pixels.rs` (the document over `bitmap_edit::Document`), `crates/apps/studio/src/app/pixels.rs` (the bench's state, send and save), `app/bitmap_preview.rs` (the 3D preview), `app/bitmap_preview/shading.rs` (Shaded), `ui/pixels.rs` (the bench), `api/pixels.rs` (`pixels.*`, `bitmap.preview`), `tags::model::material_shaders` (a render model's shaders).
Tests: `workspace::pixels::tests` (arithmetic of a stroke, fill, mips, history, the `raw` round trip), `app::bitmap_preview::tests` (the reference chain, the shapes and their normals, sampling, which faces take the bitmap, which user is shown), `app::bitmap_preview::shading::tests` (the slot, normal decoding and bending, each slot's shading), `api::tests::pixels_tests` (the same through the socket, the modes), `ui::pixels::tests`, `every_method_in_methods_has_a_test`.
Switch: none.

## What the document is

A `Doc` is a `bitmap_edit::Document` kept to a flat stack: layers of pixels of one size, in tiles of 256 that undo steps share. Layer 0 is the image (the open map's image 0 of the tag, or an import); the layers above are paint. Colour is 8-bit with straight alpha, blended source-over on the encoded values (`pixels::over`), with no gamma.

| Edit | Does | Step |
|---|---|---|
| brush, erase | stamps a round brush (`size` diameter, `hardness` the fully covered share of the radius) along the points at most half a pixel apart; a texel takes the greatest cover of the stamps, so a crossing never builds up | one per stroke; none when no texel changes |
| fill | floods the 4-connected texels of the layer within `tolerance` of the one at `at`, replacing | one |
| picker | reads the composite at `at` into the brush colour | none |
| layers | add, remove (not layer 0), show, hide | one each |
| import | a PNG as the image (every layer resampled to it) or as a new layer (resampled to the document) | one |
| resize, format | every layer resampled (in linear light, a box going down and bilinear going up); the format is one of `argb8888 dxt1 dxt3 dxt5 a8 y8` | one each |

Undo and redo swap the whole state, which holds only the tiles an edit wrote. `mips()` is the chain of the composite, each level the mean of the 2 x 2 above it.

## To the game

A stroke reaches a paired game on the next frame through the path every bitmap edit takes. `App::pixels_send` writes the composite into the open map's copy of the bitmap (`BitmapOp::Import` on layer 0,0,0), and `play::raw_sync` sends the changed tiles. That holds while the tag is in the open map at the document's size. A resize, a format or a tag the open map lacks is saved and reloaded: `pixels.stroke` answers `live: false` and `pixels.save` answers `effect: reload`.

## Save

Studio keeps each unsaved bitmap in memory while you work on another.
Reopening its tag in Pixels or with `pixels.import` restores its layers,
active layer, dimensions and history. Studio resolves live bitmap handles
against the open map when you switch back.

A PNG imported as a new image has unsaved changes until its first save.
Saving preserves undo and redo. Undoing or redoing to the saved state
clears the unsaved mark. Editing a different branch keeps the mark until
the next save.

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

`App::bitmap_users` reads the chain once per map and bitmap, `users_of` orders it (objects in a palette of the open scenario first, then the other objects, each by path, then the lone render models) and keeps 64.

| Subject | Drawn |
|---|---|
| a user | its model at rest (`preview::object`, or `preview::render_model` for a lone render model); faces of a material that names the bitmap sample the document, the others keep their own base map, else grey |
| Sphere | one wrap of the bitmap round the middle, top to bottom |
| Cube | the whole bitmap on each face |
| Plane | the bitmap twice each way, lying flat, so how it repeats shows |

Which subject shows (`bitmap_preview::choose`):

| Order | Shown |
|---|---|
| 1 | the pick by hand this visit, while it still draws the bitmap |
| 2 | the user the bitmap was opened from: the frame chain's links before the bitmap, nearest first, naming the object itself, its render model or one of its shaders (`App::bitmap_preview_from`; `bitmap.preview {from}` stands in for it) |
| 3 | the window's last pick for this bitmap |
| 4 | the first user (the open scenario's first) |
| 5 | the plane |

A chain only counts while the link in front is the bitmap. The tooltip on the subject's button and the API's `why` say which rule chose it.

The picture is drawn on the CPU (`model_view::raster::Canvas::triangle_with`, perspective-correct), nearest texel, UVs wrapping, alpha ignored: in Halo 2 a bitmap's alpha is mostly a mask. It is drawn again when a pixel, the subject, the mode, the orbit, the size or the map changes, so a stroke shows on the object while it is painted. The window reads the users and the model on a worker (`App::bitmap_preview_waits`); a model that does not read is drawn as the plane, with why. A shader's own scale of the bitmap is not applied: a detail map tiles once per UV unit.

## Mapping and Shaded

| Mode | Draws | For |
|---|---|---|
| Mapping (default) | `bitmap_preview::render`: the draft's colour on every face of a material that names it, whatever its slot; other materials their base map; flat, lit from the eye | where the bitmap lands, fast |
| Shaded | `shading::render_shaded`: the draft in the slot it fills, every face lit by a key light above left of the camera plus ambient, vertex normals interpolated, two-sided | how a base, detail or bump edit reads on the mesh |
| Rendered | not offered | the game's material program (`native_render::object_program`) draws an object with the pictures the map has, not with what is being painted. While `live`, the paired game draws the edit with the real material |

A cache map keeps a shader's compiled bindings, not its template's parameter names, so the slot is read from the bitmap (`shading::role_of`): its `image_usage` (`bitm +0x4`), then its name (`native_render::load::is_base_map_name`).

| Usage, else name | Slot | Shaded |
|---|---|---|
| `height_map`, `height_map_blue_255`, `embm`; a name with `bump`, `_bmp`, `normal` | bump (RG) | the material's base map, its normal bent by the draft read as a tangent-space normal map: x from red, y from green, z rebuilt; the tangent and bitangent from the triangle's +u and +v |
| `height_map_g8b8`, `height_map_g8b8_w_alpha` | bump (GB) | as above, x from green, y from blue |
| `detail_map`; a name with `detail` | detail | base map x draft x 2 |
| a base map name | base | the draft is the colour |
| `height_map_a8l8`, `light_map`, `vector_map`; masks, change colour, self-illumination, specular, reflection | other | not applied: the base map, lit; the slot line says so |

Shaded is not the game's look: no shader program, combiner, blend, alpha, specular, environment map, self-illumination, fog or scenario lighting, and a bump's green is read as +v (the image's down) without a check against the game. A material's base map is the one the native renderer's name rule picks. Each mode's list of what it leaves out is `Mode::limits`: the slot line's tooltip and the API's `limits`.

## The bench

```
┌ Pixels ─────────────────────────────────────────────────────────────────────┐
│ (✎)(▭)(▮)(⌖) │ (↶)(↷) │ [Size ▓▓▓░░] [Hardness ▓▓▓▓░] ■                   │
│ 59 images  [▣][▣][▣][▣] … 0 · 256 x 256 · Dxt5   1 · 64 x 64 · Dxt1 …          │
│ ┌ Fit 1:1 (Colour|Alpha|Both) UV 64% ──────────┐ ┌ Drawn by 3 … in ascension┐ │
│ │                                              │ │ (Mapping|Shaded|Render…)│ │
│ │                                              │ │ Bump map: lit normals   │ │
│ │                                              │ │ [crate_a…] Next         │ │
│ │          the image, every texel              │ │        ╱▔▔▔▔▔╲          │ │
│ │          UV wires over it                    │ │       │▒▒▒▒▒▒▒│         │ │
│ │                                              │ │        ╲▁▁▁▁▁╱          │ │
│ └──────────────────────────────────────────────┘ │ 12 of 40 triangles Open │ │
│                                                  └─────────────────────────┘ │
│ ▾ Layers   (👁) layer 1   (👁) image (disc image)        (+)(🗑)             │
│ ▸ Image      ▸ Import and save                                              │
└─────────────────────────────────────────────────────────────────────────────┘
```

| Part | Does |
|---|---|
| tool strip | The four pens as drawn icons in one run (Brush, Erase, Fill, Picker; the name is the tooltip), a hairline, Undo and Redo as icon tools that grey with their reason, a hairline, then the brush as bars (`controls::value_bar` Size 1 to 128 px and Hardness 0 to 1; Fill shows `controls::count_bar` Tolerance 0 to 255 instead) and the colour as one `controls::swatch`. A bar's number sits in its own well at the right; a double-click types one |
| image strip | For a bitmap of the open map with more than one image: a thumbnail per image with its index, size and format (`StripImage::caption`, from `App::tag_media`), one decoded a frame; a click selects `images[n]` in Fields and Bytes (`NavAction::Go`). The document Pixels paints is image 0 |
| view strip | **Fit** and **1:1**, the channels as a segment (**Colour** is opaque and the default, **Alpha** shows the alpha as grey, **Both** draws the colour over a checker), UV wires, and the zoom read out. The image opens at 1:1 when it fits the room and fitted when it does not (`open_zoom`), and keeps that as the pane resizes until the wheel, **Fit** or **1:1** zooms it |
| canvas | the image as one texture at its zoom, every texel; wheel zooms; a drag is one stroke; the mip chosen shows read-only; the UV edges of the model open in the Modeling tool's edit mode (`pixels_wires`, from `session.mesh(active)`) are drawn over it |
| In use | the 3D preview. **Mapping**, **Shaded** and a greyed **Rendered** (its tooltip says why) as a segment; under it the slot the bitmap fills (its tooltip lists what the mode leaves out). A button names the subject (its tooltip says why it is shown) and opens a picker with a search over the users (**In this scenario**, **Elsewhere in the map**, each tooltip naming the render model and the shaders) and the test shapes; **Next** walks the users. Under the picture, the triangles showing the bitmap and **Open**, which opens the object beside the bitmap (that view draws the map's bitmaps, not the unsaved paint). Beside the canvas while the canvas keeps 480 points, under it otherwise, both in view (`ui::pixels::layout`). Double-click resets the view |
| Layers | one row per layer: an eye toggle, the name (faint while hidden), the active one selected; Add and Remove as icon tools (layer 0 stays) |
| Image | folded; the mip chain as thumbnails (a click shows that mip); the size as a menu of halves and doubles; the format |
| Import and save | folded; a PNG as the image or a layer; Save as raw patch |

The pen icons are drawn in `ui/pixels.rs` (`paint_pen`): the icon font has no brush, eraser, bucket or pipette.

The bench is the primary lens of a `bitm` link (`ui::frame::link_body`).

The canvas is the decoded bitmap whole (`assets::decode_image`, the bytes the Textures tool shows): no texel of a large image is skipped, and an alpha mask draws a checker only under **Both**.
