# Picture

Status: Built, in the desktop window. Painting a picture in layers and seeing
it on the model as it is painted.
Code: `crates/apps/studio/src/ui/screens/picture/` (`Picture`, `NewPicture`), `crates/apps/studio/src/ui/kit/easel.rs` (`Easel`), `crates/apps/studio/src/ui/kit/unwrap.rs` (`Unwrapped`), `crates/apps/studio/src/app/pixels.rs` (`Pixels`), `crates/apps/studio/src/app/own_picture.rs` (`OwnPicture`), `crates/apps/studio/src/app/bitmap_preview.rs`, `crates/tools/bitmap-edit`, `crates/tools/scenario-edit/src/native_view/surface.rs` (`Surface`).
Tests: `ui::screens::picture`, `ui::kit::easel`, `ui::kit::unwrap`, `native_view::surface`, `app::own_picture`, `app::picture_files`, `app::bitmap_preview`, `crates/tools/bitmap-edit/tests/`.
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
| Wrap | What wears it beside the picture, each with the other's faces; a stroke on either is on both |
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
are in its list. A pen on a tablet paints as a mouse does, at the flow that is
set: the window library (winit 0.30) says how hard a trackpad is pressed and
nothing of a pen.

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

## Wrap

```text
 outline faces | squares stretch | pick piece      look at it
+-------------------------------+  +--------------------------+
|                               |  |  the picture, with the   |
|     what wears it             |  |  lines of its faces      |
|                               |  |                          |
+-------------------------------+  |                          |
| Models   2                    |  |                          |
|  warthog                Placed|  |                          |
| The level   1                 |  |                          |
|  floor                 canyon |  |                          |
+-------------------------------+  +--------------------------+
```

| Does | How |
|---|---|
| Says where the pointer is | The face under it is lit on the other side |
| Picks a face | **Pick faces**, then a press on either. Again on the picture goes to the next face there: many can share a place. A press on nothing lets go |
| Paints | The brush, eraser, smooth and copy brush along a drag, the line and the fill. ⇧ goes straight, as it looks from here: only on what is seen, over a gap and not in it |
| Copies | ⌥ press says where from, on either side. It goes on along the surface: over the seams of the picture, turned as the thing turns, and stops where the thing ends. A second ring says where it reads |
| Takes the whole piece | **The whole piece**: all that hangs together with the face |
| Goes there | **Look at it** brings what is picked near on both sides, and back |
| Shows how it lies | **Squares** in the picture's place; **Stretch** colours a face red where pixels are wider than usual and blue where narrower. Neither is painted on |
| Changes what wears it | A press in the list: every model, and every surface of the level by its material. Its icon opens it |

A surface of the level stands alone, without the level round it, in every
place it has. A face over more than 1024 repeats of the picture takes no
paint.

## States

| State | Shows |
|---|---|
| New | Paint it, start from one in the game, bring one in, have one made |
| Loading | The smallest copy at once, sharper as it comes |
| Many in one | A row of small pictures under the options bar: one for each frame, side or slice |
| A smaller copy on show | "This is a smaller copy. Paint on the full size." The tools are grey |
| Not a size the game takes | The size is red: "The game needs 256, 512 or 1024" and **Fit it** |
| The model can't be drawn, or nothing wears it | It is on a flat sheet, repeated |
| Making | Each of the four has its own bar, and Stop. What failed says why and **Try again** |

## Calls

| For | Uses |
|---|---|
| Painting | `bitmap.paint`, `bitmap.fill`, `bitmap.move`, `bitmap.turn`, `bitmap.adjust` |
| Its size and kind | `bitmap.image.resize`, `bitmap.reshape`, `bitmap.read` |
| In and out | `bitmap.import`, `bitmap.export`, `clipboard.copy`, `clipboard.paste` |
| On the model | `bitmap.preview`, `mesh.uv.get` |
| Make | `image.generate`, `image.result`, `image.stop`, `image.accept` |
| A new one | `asset.new.open`, `import.bitmap`, `pixels.rename` |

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

**Name**, in the Picture band, calls it something else. Its files move with
it, and every place its own package names it follows: a shader's slot, an
edit, a patch. What is painted and not saved stays so. When another package
still uses the old name, Studio says which.
