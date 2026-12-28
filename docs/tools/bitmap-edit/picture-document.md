# The picture document, painting and developing

Status: Partly built. Studio's [Picture](../../apps/studio/design/picture.md) screen paints it, flat and on the model; developing and the format output have no tool yet.
Code: `crates/tools/bitmap-edit/src/document.rs` (`Document`), `painting.rs`, `mesh.rs`, `mesh/{stripe,over}.rs`, `develop.rs`; `crates/tools/workspace/src/picture_output.rs` (the game's formats).
Tests: `crates/tools/bitmap-edit/tests/{document,selection,painting}.rs`, `src/{mesh,pad,develop}_tests.rs`, `src/mesh/stripe_tests.rs`; `workspace::picture_output::tests`.
Switch: none.

| You have | Use | It changes |
|---|---|---|
| a texture, a decal, a mask | `Document` | the document's layers, one undo step an edit |
| a model that shows it | `MeshMap` and `Document::stroke_on` | the same layers, through the UVs |
| a screenshot | `Photo` and `Develop` | nothing: the settings are kept beside the picture |
| a document for the game | `workspace::picture_output` | nothing: it answers the bytes to store |

`bitmap-edit` holds no Halo format, file, thread or clock, and builds for
wasm32. The same edits make the same pixels in every run.

## The document

```mermaid
flowchart LR
  P[Pointer] --> S[BrushStroke: coverage]
  H[MeshHit] --> S
  S --> C{Selection}
  C --> L[Layer or mask]
  L --> B[Blend modes, masks, groups, adjustments]
  B --> O[composite]
  O --> G[picture_output: format and mips]
```

| Part | What it is |
|---|---|
| Layer (`Node`) | pixels, a group or an adjustment, with an opacity, a `BlendMode`, a mask, and a lock on its alpha |
| Group | drawn alone and then blended, or passing through to what is under it |
| Adjustment | levels, curves, hue and saturation, brightness and contrast, colour balance, invert; holds no pixels and can be changed again |
| Selection (`Select`) | rectangle, ellipse, lasso, wand; added, taken away or met; grown, feathered, inverted |
| Text | drawn from glyphs its owner passes in (`GlyphSource`); it stays text until it is painted |

Layers blend in the encoded values, as Photoshop CS4 does. The Textures
tool's own `Brush` blends in linear light
([modeling.md](../mesh-edit/modeling.md)).

A texture's alpha is often not how clear a pixel is: it holds the shine, or
where the player's colour goes. `Document::set_apart` keeps such an alpha
out of the blending. Paint over the image leaves it as it was, and only a
layer marked `fourth` changes it, by how light its paint is.

### Relief

The pixels of a picture of bumps are directions: red along the picture, green
down it, blue out of it. `Document::set_reliefs` says a picture is one, and
then a layer added to it is `relief`: its paint is how far a place stands out,
and it leans the directions under it (`relief.rs`).

| Paint | Does |
|---|---|
| white | stands out by two pixels |
| black | sinks in as far |
| mid grey, clear | nothing |

Only an edge leans anything, so what is evenly painted has the bumps that were
there. Opacity and the mask change how far it stands out. A layer of coloured
pixels put in from elsewhere holds directions of its own and lies over the
rest, and `Change::Relief` makes either of the other. Two layers of relief
merge into one; a layer of directions does not merge into one of relief.

An undo step is the state before the edit. Pixels are in tiles of 256 that
states share, so a step costs only the tiles its edit wrote
(`Document::history_bytes`). `Document::as_one` makes the steps of several
edits one. `Document::take_in` puts in what another tool
wrote to the same picture, and is no step.

## A stroke

`begin_stroke`, `stroke_to` or `stroke_on` as the pointer moves, then
`end_stroke` or `cancel_stroke`. Until it ends, every other edit is refused
with `Error::Busy`. After `keep_cover`, `take_cover` has what the stroke
covered, and `put_through` puts a colour on another picture as far as that.
`hold_stroke` has the next stroke stay inside a mask as well as the
selection; `MeshMap::cover_of` makes the one of some of a model's faces.

| Setting | Means |
|---|---|
| `opacity` | the most the whole stroke covers, however often it crosses itself |
| `flow` | how much of the way there one stamp goes |
| `build` | `flow`, or `greatest` for a stroke that never builds up |
| `spacing` | between stamps, as a share of the size |
| `pressure` | what pressing harder changes: size, opacity, flow |
| `tip` | a picture in place of the round tip |
| `across` | where else it paints: the other side of the middle (`mirror`), and in at the opposite edge (`repeat`) |

The stroke is a sheet of coverage over the pixels as they were when it
began. The ink is put through that sheet: a colour, the eraser, a clone, a
heal, which tones its copy to the pixels round the stroke when it ends, or
the pixels made softer. A clone, a heal and a softening read the layer, another
one, or what the picture shows (`CopyFrom`).

## On a model

The caller casts the ray. It gives the faces (`MeshFace`: corners and UVs)
and the place that was hit (`MeshHit`: a face and its barycentrics). The
other way round, `MeshMap::hits_at` has every place that wears a pixel, and
`MeshMap::worn` how many wear the middle of each face: two on a mirrored
model.

```
   model                         picture
   ______ ______                 .------.
  |      |      |   the seam     |    ##|::   :: padding, painted as if
  |    ( brush )|   is one       |    ##|::      the face went on
  |______|______|   place        '------'   .------.
                                          ::|##    |
                                          ::|##    |
                                            '------'
```

| Rule | Why |
|---|---|
| A pixel is covered by how far its place on the model is from the brush | both sides of a seam get the same coverage, whatever the islands' sizes and turns |
| Padding pixels are painted as if the face went on flat past its edge | the game reads between pixels, so they show at the seam |
| A stamp reaches faces turned up to 100 degrees from the one under it | it goes round a corner and not through a thin wall |
| The brush's size is in units of the model | it is as large wherever it goes; `MeshMap::pixels_per_unit` converts |
| Faces that share pixels are painted together | the picture has one place for both |

`Document::pad_islands` fills the padding from inside each island, for a
picture that came without it.

### A stripe

`Stripe` is bands of one colour across a model, as wide on every piece they
meet. `Document::add_stripe` gives it a layer that keeps what it is, so
`set_stripe` moves, widens or colours it until the layer is painted on;
resizing the picture leaves it a stripe.

| Field | Is |
|---|---|
| `along`, `bands`, `wide` | the way the bands follow one another, the middle of each on it, and their width, in units of the model |
| `around` | `flat`: the faces that look the way `facing` does. `round`: all of them. `through`: that side and the far side |
| `edge` | how much of a band fades out |
| `wear` | how much of the light and dark of the lowest layer shows in the colour, without that layer's own colours |
| `skips` | names of parts it leaves alone. The caller turns them into faces |

`MeshMap::stripe` answers the pixels and the faces, and
`MeshMap::stripe_lines` the lines round the bands, each on the picture and on
the model. `MeshMap::way_on` is how far along a way a pixel goes on one face,
which is how a band is dragged on the picture.

### Onto another model of the same thing

`MeshMap::taken_to` takes paint to the picture of another model that stands in
the same place, such as the small one a thing has from far away. Each pixel
there has the mean of what is painted on the nearest part of this model that
looks its way.

## Its size

`Document::resize` makes every layer another size as one step. When the alpha
is a channel of its own, the lowest layer's colour is not weighed by it, so a
part with no shine keeps its colour. `resample_part` does the same to a part of
a picture: the open map's copy of a larger one follows a stroke with it.

## How it lies on a model

`unwrap::Unwrap` is the same faces to look at: the caller gives each a name
(`FaceName`: a section and a face), so a face with more than one triangle is
one face.

| Call | Answers |
|---|---|
| `at`, `all_at` | the face at a place of the picture, on any copy of one that repeats |
| `next_at` | the same, and the next one there each time it is asked with the last |
| `cut` | the same faces with sides that hold nothing together, though they lie in one place |
| `index_of`, `piece_of`, `piece` | a face by its name, and the piece it hangs together with |
| `outline`, `face_outline`, `piece_outline` | the lines to draw, round every face or round each piece, on the picture (`Lay::OnPicture`) or where the corners say (`Lay::AsItIs`) |
| `on_picture`, `on_model` | one face's corners on the picture, and the lines round some faces on the model |
| `ends` | which sides of each face its piece ends at |
| `in_pixels` | those lines of a picture of one size |
| `stretches`, `stretch_colour` | how much wider or narrower each face's pixels are than the usual, and a colour for it |
| `checker` | squares to lay in the picture's place |
| `Look` | which of the three is drawn: its own pixels, squares, or the stretch |

Faces hang together where they share an edge on the model and that edge has
one place on the picture.

## Taking pixels along

`carry::carry` paints what faces showed at their old places at their new
ones, so a model whose wrap was moved looks as it did. The caller gives each
triangle its corners before and after (`Moved`), and the other faces that show
the picture.

| Of the picture | Gets |
|---|---|
| where a moved face lies | what it showed, copied after a move by whole pixels, a quarter turn or a mirror, else read between the pixels |
| up to `room` pixels round it | its nearest pixel |
| where another face lies, and the pixel beside that | nothing: `Carried::kept` counts those a moved face wanted |
| the old place | nothing |

`Holds` says what the numbers are. `Bumps` turn with the face.

| The picture | Goes along by |
|---|---|
| pixels alone | `Bitmap::repaint` puts the result in as one step, in a layer that can't be painted too |
| a document | `Document::carry` takes each layer and mask along by itself, as one step, at the size it is painted. What a clear pixel would give of its colour is left out |

A text or a stripe that goes along is pixels from then on. Relief and the
layers that paint the alpha do not turn. `Document::become_as` makes a changed
copy of a document one step of it: the change is worked out, and refused if it
must be, before anything else is done.

## Recolouring

`Recolour` changes colours and nothing else. Each colour goes to one other
wherever it is, so a stored picture is recoloured block by block in every
size of it, and how see-through a pixel is never changes.

| Order | Field | Does |
|---|---|---|
| 1 | `hue` | turns round the wheel, in degrees |
| 1 | `richness` | -1 is grey; 1 is as rich as it goes, a weak colour four times as rich |
| 2 | `light` | -1 is a quarter as light; 1 lifts the darks four times and leaves white white |
| 3 | `contrast` | -1 is all one middle grey; 1 is four times as far from the middle |
| 4 | `tint` | pulls towards a colour, as through glass or with each pixel's brightness kept |
| 5 | `gradient` | lays colours by how bright a pixel is, from the dark to the light |

The default changes no byte. `check` says what is wrong with a recipe.

## To the game's formats

`picture_output` flattens documents (one, a cube's six faces, or a volume's
slices) and hands them to `assets::encode`.

| Call | Answers |
|---|---|
| `write` | the image's record and every mip chain it stores |
| `changed` | the byte spans a stroke changed, to write in place or send |
| `shown` | the stored image decoded, with the format's losses and its mips |
| `suggested` | the image's own format when it holds the alpha, or the smallest that does |

`Clear::Keep` stores the colour under clear pixels, for a texture whose
alpha is a mask for its shader. `Clear::Spread` gives clear pixels the
colour beside them, for a cut-out whose mips would darken at the edge.

## Developing

`Photo::develop` reads the source and the settings each time and answers a
new picture. No call takes a `Photo` mutably.

| Order | On | Settings |
|---|---|---|
| 1 | the frame | `crop`, `straighten` |
| 2 | linear light, values over white still whole | `temperature`, `tint`, `exposure`, `highlights`, `shadows`, `whites`, `blacks`, `contrast`, `vignette` |
| 3 | the values a screen has | `curves`, `mixer`, `vibrance`, `saturation`, `split_tone`, `sharpen`, `grain` |

`Photo::from_linear` takes a renderer's own light, so `highlights` brings
back what is over white. From an 8-bit picture there is nothing over white
to bring back.

| To | Use |
|---|---|
| copy the look to another picture | `Develop::paste` with `Part::LOOK` (all but the crop), or the parts you name |
| keep a look | `Preset`: a name, its parts and settings |
| do many pictures | `develop_all`, one at a time |
| see before and after | `Photo::compare`: one picture, both sides cropped alike |
| step back | `Developing` |

## Rules and limits

- A picture is at most `MAX_SIZE` pixels on a side.
- Alpha is coverage unless the document keeps it apart: an opaque stroke on
  a layer then makes the pixel opaque.
- A clear pixel keeps the colour the image had under it in the PNG a save
  writes and in `Document::kept_rect`.
- On a model the brush is round, and the clone stamp and the healing brush
  are refused.
- A face with no size on the picture, or that lies over more than 16
  repeats of it, takes no paint (`MeshMap::left_out`).
- An island thinner than a pixel may have no pixel to paint.
- Sharpening and grain are in pixels, so a smaller preview shows them
  larger than the whole picture does.

## Not verified

- A developed screenshot in Studio: no tool calls `Develop`.
- An image from `picture_output` in the running game.

## Related

[Pixels](../../apps/studio/pixels.md),
[Texture editor](../../apps/studio/texture-editor.md),
[Texture editing](../mesh-edit/modeling.md),
[Bitmaps](../../platform/assets/bitmaps.md).
