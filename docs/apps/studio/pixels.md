# The picture document and its preview

Status: Built; the preview's Mapping and Shaded and the paired game's reach are not run on a window or a game yet. The document the [Picture](design/picture.md) screen paints, how it reaches the game and a package, and the picture on what wears it.
Code: `crates/tools/workspace/src/pixels.rs` (the document over `bitmap_edit::Document`), `crates/apps/studio/src/app/pixels.rs` (its state, send and save), `app/bitmap_preview.rs` (the 3D preview), `app/bitmap_preview/shading.rs` (Shaded), `api/pixels.rs` (`pixels.*`, `bitmap.preview`), `tags::model::material_shaders` (a render model's shaders).
Tests: `workspace::pixels::tests` (arithmetic of a stroke, fill, mips, history, the `raw` round trip), `app::bitmap_preview::tests` (the reference chain, the shapes and their normals, sampling, which faces take the bitmap, which user is shown), `app::bitmap_preview::shading::tests` (the slot, normal decoding and bending, each slot's shading), `api::tests::pixels_tests` (the same through the socket, the modes), `every_method_in_methods_has_a_test`.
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
Opening its tag again on the Picture screen or with `pixels.import` restores its layers,
active layer, dimensions and history. Studio resolves live bitmap handles
against the open map when you switch back.

A PNG imported as a new image has unsaved changes until its first save.
Saving preserves undo and redo. Undoing or redoing to the saved state
clears the unsaved mark. Editing a different branch keeps the mark until
the next save.

`pixels.save` writes into a local package: `sources/<name>.png` (the flattened image), `sources/<name>.pixels.json` and `sources/<name>.layer<n>.png` (the layers `pixels.import` opens again), and one `raw` patch (`image` 0, `source` the PNG) in `patches.yaml`, in the edit strip's scope. The patch of the same tag and maps is updated, not repeated. The lowering is the one in [tag-workspace.md](../../tools/workspace/tag-workspace.md) (`workspace::patches`): the `bitmap` builder paints the PNG over the tag's image.

`<name>` is `workspace::picture_names`'s: the last part of the tag's path, and for another picture of the package that would have the same, `<name>-2`, `<name>-3` and on.

| Two pictures of one name | Which files are whose |
|---|---|
| Bitmaps in two folders of tags | The patch names its PNG, an item the PNG it adds, and `tag` in `pixels.json` says whose the layers are |
| One bitmap changed another way in two levels | Each patch, by its `maps`, has files of its own. The open level's opens |
| Layers with no `tag` in their list | The only picture of that name has them; of more, the one whose PNG they make. The others open their PNG |
| Two patches that name one PNG | Both show it, and the one that is saved gets a name of its own |

A picture whose PNG another tool saved (`bitmap.save`) opens as that PNG. Where the package has layers of it, `bitmap.save` puts what is new over them as a layer.

What the builder makes of it:

| | A level's picture (`raw` patch) | A picture the package adds |
|---|---|---|
| format | the tag's own when it holds the picture's alpha, the one asked for in Studio when one was | `<stem>.stored.toml`, else `Stored::usual` |
| mips | as many as the tag has | every one its size allows, or none |
| bumps | numbers into the game's list of directions where the tag's are, or whole when that was asked for; whole with no disc open (`workspace::bumps`) | numbers when they are called bumps, or whole; whole with no disc open |
| a painted mip | `sources/<name>.copy<n>.png`, in the patch's `inputs` | `<stem>.copy<n>.png`, in the item's `inputs` |
| the document's `format` (`pixels.mips`) | kept in the sidecar, not built | the same |

A painted mip is a document of its own (`app::picture_copies`, [picture.md](design/picture.md#how-it-is-kept)): `Pixels::copy` says which is in front. Its layer 0 is `picture_output::smaller` of the full size, made again under the paint, in the undo steps too, when either is opened or saved (`Document::put_under`). `play::raw_sync` sends its paint to a paired game as the bytes of that mip (`App::painted_copies`, `assets::encode::encode_painted`). Its layers are `sources/<name>.copy<n>.pixels.json` and the PNGs that names.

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
| surfaces | every BSP of the scenario with a material whose shader is one of those (`native_view::surface::shaders`), one user for each such shader |

`App::bitmap_users` reads the chain once per map and bitmap, `users_of` orders it (vehicles, characters, weapons and equipment first, then other things, then projectiles; of each the open level's own first, then by path; then the lone render models, then the level's surfaces). `bitmap.preview` names the first 64.

| Subject | Drawn |
|---|---|
| a user | its model at rest (`preview::object`, or `preview::render_model` for a lone render model); faces of a material that names the bitmap sample the document, the others keep their own base map, else grey |
| a surface | the BSP's faces that wear that shader and nothing else, an instanced piece in each of its places (`native_view::surface::read`) |
| Sphere | one wrap of the bitmap round the middle, top to bottom |
| Cube | the whole bitmap on each face |
| Plane | the bitmap twice each way, lying flat, so how it repeats shows |

Which subject shows (`bitmap_preview::choose`):

| Order | Shown |
|---|---|
| 1 | the pick by hand this visit, while it still draws the bitmap |
| 2 | the user the bitmap was opened from: the frame chain's links before the bitmap, nearest first, naming the object itself, its render model or one of its shaders (`App::bitmap_preview_from`; `bitmap.preview {from}` stands in for it) |
| 3 | the window's last pick for this bitmap |
| 4 | the first user: the Warthog before its bumper |
| 5 | the plane |

A chain only counts while the link in front is the bitmap. The tooltip on the subject's button and the API's `why` say which rule chose it.

The picture is drawn on the CPU (`model_view::raster::Canvas::triangle_with`, perspective-correct), nearest texel, UVs wrapping, alpha ignored: in Halo 2 a bitmap's alpha is mostly a mask. It is drawn again when a pixel, the subject, the mode, the orbit, the size or the map changes, so a stroke shows on the object while it is painted. The window reads the users and the model on a worker (`App::bitmap_preview_waits`); a model that does not read is drawn as the plane, with why. A shader's own scale of the bitmap is not applied: a detail map tiles once per UV unit.

`App::bitmap_preview_as` draws it with a `Look`: squares in the bitmap's place, or each face in the colour of its stretch, both unlit. `App::bitmap_skin` lays the same subject on the bitmap (`bitmap_preview::Skin`) for strokes on it, for picking a face, and for the lines the [Picture screen](design/picture.md#wrap) draws.

## Mapping and Shaded

| Mode | Draws | For |
|---|---|---|
| Mapping (default) | `bitmap_preview::render`: the draft's colour on every face of a material that names it, whatever its slot; other materials their base map; flat, lit from the eye | where the bitmap lands, fast |
| Shaded | `shading::render_shaded`: the draft in the slot it fills, every face lit by a key light above left of the camera plus ambient, vertex normals interpolated, two-sided | how a base, detail or bump edit reads on the mesh |
| Game | `App::bitmap_in_game`, by the game's own material program (`native_render::object_program`) with what is painted on it, saved or not ([level lights](level-lights.md)) | the glow, the shine and the bumps as they are in the game, on the clock of what moves by itself. Only on the open level's objects: a plain shape, a level surface, a copy for far away or a picture the level does not have keeps the two above, and `rendered.why` says which |

A cache map keeps a shader's compiled bindings, not its template's parameter names, so the slot is read from the bitmap (`shading::role_of`): its `image_usage` (`bitm +0x4`), then its name (`native_render::load::is_base_map_name`).

| Usage, else name | Slot | Shaded |
|---|---|---|
| `height_map`, `height_map_blue_255`, `embm`; a name with `bump`, `_bmp`, `normal` | bump (RG) | the material's base map, its normal bent by the draft read as a tangent-space normal map: x from red, y from green, z rebuilt; the tangent and bitangent from the triangle's +u and +v |
| `height_map_g8b8`, `height_map_g8b8_w_alpha` | bump (GB) | as above, x from green, y from blue |
| `detail_map`; a name with `detail` | detail | base map x draft x 2 |
| a base map name | base | the draft is the colour |
| `height_map_a8l8`, `light_map`, `vector_map`; masks, change colour, self-illumination, specular, reflection | other | not applied: the base map, lit; the slot line says so |

Shaded is not the game's look: no shader program, combiner, blend, alpha, specular, environment map, self-illumination, fog or scenario lighting, and a bump's green is read as +v (the image's down) without a check against the game. A material's base map is the one the native renderer's name rule picks. Each mode's list of what it leaves out is `Mode::limits`: the slot line's tooltip and the API's `limits`.
