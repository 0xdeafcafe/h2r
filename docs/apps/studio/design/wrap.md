# Wrap

Status: Planned. How a flat picture lies on a model, seen and changed from
either side.
Code: `crates/apps/studio/src/ui/screens/model/shape/wrap.rs`, `crates/apps/studio/src/ui/screens/picture/wrap.rs`, `crates/apps/studio/src/ui/uv.rs`, `crates/apps/studio/src/app/bitmap_preview/skin.rs`.
Switch: none.

```text
 [Looks|Damage|Shape|Wrap|Bumps]  Material [metal]  Wearing [Its picture|Squares|Stretch]
+--+---------------------------+-+---------------------------+  +-------------+
|to|                           | |                           |  | Piece 1     |
|ol|  the model                |=|  its picture, flat, with  |  | Place       |
|s |                           | |  the faces over it        |  | Cut, lay    |
|  |                           | |                           |  | Check       |
+--+-- Pieces of the wrap -----+-+---------------------------+  | Picture     |
|   cards: the piece's shape, its share, its faces, its x    |  |             |
+------------------------------------------------------------+  +-------------+
```

A **piece** is a run of faces joined on the picture. The two sides are one
thing: what is picked, hovered or painted on either shows on both. **Link**
turns that off for the view only.

| Opened from | The left | The right |
|---|---|---|
| A model, **Wrap** | The model | The picture its material wears, with the faces over it |
| A picture, **Paint** with **Both** | The picture | A model that wears it, picked from **Worn by** below |

The Library folds away while **Wrap** is on, so both sides have at least 420
points; under that they stand one over the other.

## On a model

| Drag | Gives |
|---|---|
| A piece on the picture | Moves it. ⇧ keeps it straight, and edges snap to dots |
| A corner of its box | Its size. ⌥ lets it stretch |
| Outside a corner | Turns it. ⇧ by 15° |
| The bar between | More room for either side |

| Press | Does |
|---|---|
| A face | Picks it on both sides. Twice: its whole piece |
| **Cut here** (C) | A seam along the picked edges. ⇧C joins them again |
| **Lay flat** (U) | Flattens the picked faces, cut at the seams and where they bend further than **Bends over** |
| **Pack** (P) | Fits every piece in the picture with the gap between them |
| **Straighten** | Lines the nearest edge up with the picture |
| 1, 2, 3, 4 | Point, edge, face, piece |
| Q | Picture, squares, stretch |
| Tab, F | Next piece, fill both sides with it |
| ⌘↓ | Opens the picture. ⌘↑ comes back |

## Sharpness

Sharpness is how many dots of the picture lie on a length of the model,
against the usual for that material. 1.0× is the usual.

| Colour | Is |
|---|---|
| `d8442e` | A third of the usual or less: coarse |
| `e4e4e0` | The usual |
| `2e6cd0` | Three times the usual or more: sharp |

**Squares** puts squares of 8, 16, 32 or 64 dots on the model. Neither view is
saved. **Even out** gives a piece, or all of them, the usual sharpness and
packs them again; the new sizes show as outlines first.

## Check

| Finding | Press |
|---|---|
| Stretched far off | Picks those faces |
| Faces on the same spot | Says which. Both sides of a vehicle sharing one half is not a fault |
| Outside the picture | Picks them. A picture that repeats is not a fault |
| A face with no place on the picture | Picks them, and offers **Lay flat** |

## On a picture

A stroke on either side lands in the picked layer. The brush shows on both,
bent on the model as its surface bends it. **The piece** keeps a stroke inside
the piece it began in.

**Worn by** lists every model that wears the picture, drawn with the paint as
it is. A card shows that model on the right; its faces light on the picture
while it is hovered. **Only in this level** leaves the rest out.

| **Changes** | Writes |
|---|---|
| This level only | A copy, and this level's materials point at it. The line under it counts the levels that keep the game's |
| Every level that has it | The picture itself, in the package |

## States

| State | Shows |
|---|---|
| Nothing wears the picture | The flat side alone, and "Nothing wears this" with **Put it on a model** |
| A model without a wrap | "This has no wrap yet" with **Lay flat** |
| Several materials on one model | The Material list. A click on a face of another one changes to it |
| Reading | The model first, the picture's smallest copy next |
