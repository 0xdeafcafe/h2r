# Wrap

Status: Partly built. How a flat picture lies on a model, seen and changed from
either side. A model's **Wrap** shows it and changes how it lies
([model.md](model.md#wrap)). Weapons with two models let you switch between
**In your hands** and **Held**. A picture’s **Paint** can show both sides.
Code: `crates/apps/studio/src/ui/screens/model/lay.rs`, `crates/apps/studio/src/ui/screens/picture/wrap.rs`, `crates/apps/studio/src/ui/uv.rs`, `crates/apps/studio/src/app/bitmap_preview/skin.rs`.
Switch: none.

```text
 [Looks|Damage|Shape|Wrap|Bumps]  Model [In your hands|Held]  Wearing [Its picture|Squares|Stretch]
+--+----------------------+-+------------------------------+  +-------------+
|to|  the model           | |                              |  | Piece 1     |
|ol|                      |=|  its picture, flat, 628 wide |  | Place       |
|s +----------------------+ |  with the faces over it      |  | This piece  |
|  |  Stretch | Squares   | |                              |  | Check       |
|  |                      | |  [Brighter 2.0x]             |  | Pieces      |
+--+----------------------+-+------------------------------+  +-------------+
```

A **piece** is a run of faces joined on the picture. The two sides are one
thing: what is picked, hovered or painted on either shows on both. **Link**
turns that off for the view only.

| Opened from | The left | The right |
|---|---|---|
| A model, **Wrap** | The model | The picture its material wears, with the faces over it |
| A picture, **Paint** with **Both** | The picture | A model that wears it, picked from **Worn by** below |

The Library folds away while **Wrap** is on. A weapon's sheet starts at 628
points wide, with the model and its comparison stacked beside it when tall
enough. Other models share the width equally with the sheet. **Pieces** gets
168 points below them when it fits. **Pick** can compare stretch and squares
across the model. If the two columns cannot each have 160 points, the sheet
goes below the model. The divider moves in either arrangement.

The **Pieces of the wrap** footer fits up to ten cards in a row with an
8-point gap. Each card has a 68-point picture, the piece name and coverage,
then its face count and sharpness. Weapon cards sit in **Properties** with up
to five in a row and a 6-point gap. Their 46-point pictures have a sharpness
caption. If the footer cannot fit, other models show their cards in
**Properties** as well. **Only what is wrong** filters either grid.

## How it is drawn

| Part | Look |
|---|---|
| Lines of the faces | One dot of the screen at any zoom, pale, 30%. The picture always reads through |
| The picked piece | 18% blue over the picture, a white edge 2 wide |
| The face under the pointer | 45% gold, a gold edge, in every view |
| Pieces on the same place | 9% blue, a dashed edge |
| **Brighter** | 1 to 4 times, on screen only and never saved. It starts half way to where the middle of the picture is mid grey |

The sheet shows **Colour**, **Bumps** or **Glow** when the material has them.
**Compare** shows two at once with a line between to drag. One wrap serves
them all.

## On a model

| Drag | Gives |
|---|---|
| A piece on the picture | Moves it. ⇧ keeps it straight, and edges snap to dots |
| ⇧ and drag across the model | Adds visible faces of the current material that fit inside the box |
| A corner of its box | Its size. ⌥ lets it stretch |
| Outside a corner | Turns it. ⇧ by 15° |
| The bar between | More room for either side |

| Press | Does |
|---|---|
| A face | Picks it on both sides. Double-click the model for its whole piece |
| A piece card | Picks the piece and frames it on the model. Shift adds it to the selection or takes it out |
| **Cut here** (C) | A seam along the picked edges. ⇧C joins them again |
| **Lay flat** (U) | Flattens the picked faces, cut at the seams and where they bend further than **Bends over** |
| **Pack** (P) | Fits every piece in the picture with the gap between them |
| **Straighten** | Lines the nearest edge up with the picture |
| 1, 2, 3, 4 | Point, edge, face, piece. Weapons use ⇧1 through ⇧4 |
| Q | Picture, squares, stretch |
| Tab, F | Next piece, fill both sides with it |
| ⌘↓ | Opens the picture. ⌘↑ comes back |

The model counts all of its faces and the faces that wear the current
material. Squares and Stretch are preview views.

## Pieces that share a place

Two pieces share a place when they lie on the same part of the picture: the two
sides of a vehicle, the two tubes of a launcher. Their card says ×2.

| Press | Does |
|---|---|
| **Pick both** | Every piece that wears the place |
| **Give this its own** | Moves this one to free room, so it can be painted alone. It says how much room it needs and how much is free |

A move carries what is under the piece, on all of its pictures, so the model
looks the same after it. **Your paint** can be set to stay instead.

## A weapon's two models

A weapon can have one model in the player's hands and another for everyone else,
both wearing one picture, each with a wrap of its own. **In your hands** and
**Held** change between them. A piece moved on one is not moved on the other;
**Match the held one** lays the other's pieces the same way.

## Sharpness

Sharpness is how many dots of the picture lie on a length of the model,
against the usual for that material. 1.0× is the usual. The usual is the mean of the
logarithm of picture area over model area, weighted by model area; faces with
no place are left out of it.

| Colour | Is |
|---|---|
| `d8442e` | A third of the usual or less: coarse |
| `e4e4e0` | The usual |
| `2e6cd0` | Three times the usual or more: sharp |

**Squares** puts a checker pattern on the model. Neither view is
saved. **Even out** gives a piece, or all of them, the usual sharpness and
packs them again; the new sizes show as outlines first.

## Check

| Finding | Press |
|---|---|
| Stretched far off: over 2×, or under 0.5× | Picks those faces |
| Faces on the same spot | Says which. Both sides of a vehicle sharing one half is not a fault |
| Over the edge by half a dot or more, after whole pictures are taken off | Picks them. A piece that goes round on purpose is a note |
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
