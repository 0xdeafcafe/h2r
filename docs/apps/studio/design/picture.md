# Picture

Status: Built, in the desktop window. Painting a picture in layers and seeing
it on the model as it is painted.
Code: `crates/apps/studio/src/ui/screens/picture/` (`Picture`, `NewPicture`), `crates/apps/studio/src/ui/kit/easel.rs` (`Easel`), `crates/apps/studio/src/app/pixels.rs` (`Pixels`), `crates/apps/studio/src/app/own_picture.rs` (`OwnPicture`), `crates/apps/studio/src/app/bitmap_preview.rs`, `crates/tools/bitmap-edit`.
Tests: `ui::screens::picture`, `ui::kit::easel`, `app::own_picture`, `app::picture_files`, `app::bitmap_preview`, `crates/tools/bitmap-edit/tests/`.
Switch: none.

```text
 Size [36] Flow [60%] Soft edge [50%] Mix [Normal] | mirror repeat    See [Colour] grid | [Paint|Wrap|Make|Form]
+--+------------------------------------------------------------+  +---------------+
|  |                                                            |  | Preview       |
|to|                 the picture                                |  | on the model  |
|ol|                                                            |  +---------------+
|s |                                                            |  | Layers, Colour|
|##| 143, 376   86 99 74   125%                                 |  | Picture       |
+--+------------------------------------------------------------+  +---------------+
```

| View | For |
|---|---|
| Paint | The picture flat |
| Wrap | The model with its skin's outline over the picture; a stroke on the model lands in the picture |
| Make | Words or a picture in, four to choose from, then back to Paint as a new layer |
| Form | Every field of the tag, by its name |

| Size | Points |
|---|---|
| Layer row | 40, its picture 32 |
| Preview | 252 with its title and tools |
| Colours in the strip | 24 by 28, under the tools |
| Zoom | 25% to 6400%; pixel lines from 800% |

## Tools

| Key | Tool | Drag |
|---|---|---|
| V | Move | The layer or what is selected |
| M, L | Box, loop | A selection. ⇧ adds, ⌥ takes away |
| I | Pick a colour | Shows it large beside the pointer |
| B, E | Brush, eraser | A stroke. ⇧ keeps it straight, ⌥ picks a colour |
| S | Copy brush | ⌥ click says where from |
| G | Fill | Tolerance is in the options bar. ⇧ drags a blend of two colours |
| R | Smooth | Softens |
| D | Decal | Puts a mark on: a number, a stripe, an emblem. Corners bend it to the panel |
| T, P | Text, line | |

`[` and `]` change the size, ⇧ with them the soft edge, 1 to 0 the flow, X
swaps the two colours. The eight brushes and any picture dropped on the brush
are in its list. A tablet's pressure sets the flow.

| Gesture | Does |
|---|---|
| Wheel, Space drag | Zooms on the pointer, pans |
| Right click | The brush list at the pointer |
| Drop a picture | A new layer, with its corners to fit |
| ⌘C, ⌘V | Pixels, between pictures and other apps |

## Layers

Click selects, ⇧ and ⌘ select more, a drag orders them, a double click on the
name renames. The eye hides one; ⌥ with it hides the rest. Right click has
duplicate, join, mask, clear and lock. **As on the disc** is at the bottom of
every disc picture and can't be painted: **Put back** shows it through.

**See** shows the colour, one of red, green, blue or the fourth channel, or
the picture over squares. When the fourth channel means something it has that
name: see-through, shine, or team colour.

## States

| State | Shows |
|---|---|
| New | Paint it, start from one in the game, bring one in, have one made |
| Loading | The smallest copy at once, sharper as it comes |
| Many in one | A row of small pictures under the options bar: one for each frame, side or slice |
| A smaller copy on show | "Copy 3 of 9. Paint on the full size." The tools are grey |
| Not a size the game takes | The size is red: "The game needs 256, 512 or 1024" and **Fit it** |
| The model can't be drawn | The preview is a flat sheet, repeated |
| Making | Each of the four has its own bar, and Stop. What failed says why and **Try again** |

## Calls

| For | Uses |
|---|---|
| Painting | `bitmap.paint`, `bitmap.fill`, `bitmap.move`, `bitmap.turn`, `bitmap.adjust` |
| Its size and kind | `bitmap.image.resize`, `bitmap.reshape`, `bitmap.read` |
| In and out | `bitmap.import`, `bitmap.export`, `clipboard.copy`, `clipboard.paste` |
| On the model | `bitmap.preview`, `mesh.uv.get` |
| Make | `image.generate`, `image.result`, `image.stop`, `image.accept` |
| A new one | `asset.new.open`, `import.bitmap` |

## A picture of a package

| | One of the level's | One a package adds |
|---|---|---|
| Opened from | A tag, a list, the World | The package's list, the New page. No level has to be open |
| Kept | A layer over the disc's own | Whole, as `sources/<name>.png` and its layers |
| Its size | One the game takes, resampled at Save | Any, up to what the game takes |
| Smaller copies, kind | The kind it has | None: one plain picture of 32 bits a pixel |
| In the game | As it is painted, when it runs beside Studio | Once a level is built with the package |

The New page makes the second kind. **Start from one in the game** takes that
picture's size and use, never its pixels, so nothing of the disc goes into a
package.
