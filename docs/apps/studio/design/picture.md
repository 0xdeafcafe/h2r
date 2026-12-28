# Picture

Status: Built, in the desktop window and in the browser, where Make and the
game's own drawing are left out. Painting a picture in layers and seeing
it on the model as it is painted.
Code: `crates/apps/studio/src/ui/screens/picture/` (`Picture`, `NewPicture`), `crates/apps/studio/src/ui/kit/easel.rs` (`Easel`), `crates/apps/studio/src/ui/kit/unwrap.rs` (`Unwrapped`), `crates/apps/studio/src/app/pixels.rs` (`Pixels`), `crates/apps/studio/src/app/own_picture.rs` (`OwnPicture`), `crates/apps/studio/src/app/bitmap_preview.rs`, `crates/apps/studio/src/app/picture_material.rs` (`Material`), `crates/tools/bitmap-edit`, `crates/tools/scenario-edit/src/native_view/surface.rs` (`Surface`).
Tests: `ui::screens::picture`, `ui::kit::easel`, `ui::kit::unwrap`, `native_view::surface`, `app::own_picture`, `app::picture_files`, `app::bitmap_preview`, `app::picture_material`, `crates/tools/bitmap-edit/tests/`.
Switch: none.

```text
 Size [36] Flow [60%] Soft edge [50%] Mix [Normal] | mirror repeat    See [Colour] grid | [Flat|Both|Model] | [Paint|Wrap|Make|Form|Upscale]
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
| Paint | The picture, what wears it, or both, to paint on either |
| Wrap | How what wears it lies on it: each side with the other's faces |
| Make | Words or a picture in, four to choose from, then back to Paint as a new layer |
| Form | Every field of the tag, by its name |
| Upscale | [Compare sizes](upscale.md) flat or on a model. Drag either divider or focus it and use Left and Right. The loupe follows one spot in the original, 2× and 4× pictures. Leave out keeps this path at its original size across levels. |

The **Make** menu offers **Make a new one based on this...** and
**Update this one...** for the selected image. The Library and command
pane offer the same actions. **New picture from references...** starts
with nothing picked. These commands open [Picture AI](../asset-makers.md#picture-ai)
on the desktop. Click a model part to limit the edit, press Escape for
the whole texture or choose **Flat picture**. The browser explains why
Picture AI needs the desktop app.

**Paint on**, first in the options bar, has another picture of the same
material in front: its colour, its glow or its bumps
([The material it is in](#the-material-it-is-in)).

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
| U | Stripe | Bands round what wears the picture ([A stripe](#a-stripe)) |
| D | Decal | Puts a mark on: a number, a stripe, an emblem. Corners bend it to the panel |
| T, P | Text, line | |

`[` and `]` change the size, ⇧ with them the soft edge, 1 to 0 the flow (over
the model, 1 to 4 are [the ways it is seen](#everywhere-it-is-seen)), X swaps the two colours. The eight brushes and any picture dropped on the brush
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
name renames. The eye on a row hides one; ⌥ with it hides the rest. The tools
over the rows add, duplicate, mask, hide and delete the picked one. Right click has
duplicate, join, mask, clear and lock. **As on the disc** is at the bottom of
every disc picture and can't be painted: **Put back** shows it through.

**See** shows the colour, one of red, green, blue or the fourth channel, or
the picture over squares. When the fourth channel means something it has that
name: see-through, shine, or team colour.

## Frames

A picture of many has runs: what plays it asks for a run by its name. A run
has **parts**, each a box cut out of one of the pictures. The **Frames** pane,
beside Layers and Colour, lists them (`ui/screens/picture/frames.rs`).

| To | Do |
|---|---|
| Add to it | **New picture**, an empty one like the one in front, after the last. **New run**, of the picture in front. **New part**, in the picked part's run or else the first |
| Say what a run plays | **Name**, and **Plays**: its first picture and how many |
| Place a part | Click it: its picture comes in front with a dashed line round the box. With the Move tool drag the box or a corner, or type **From** and **To**, in pixels |
| Cut it from another picture | **Picture** |
| Say what stays put as the parts change | **Middle**, in shares of the part |
| Take a part out | **Delete** |

Each is one undo step. When the tag's records can't be moved, nothing is added
or changed, and the pane says why.

## Both sides

```text
 The picture  512 by 512         ||  The model wearing it  rocket_launcher
+--------------------------------+|+--------------------------------------+
|                                |||                                      |
|   the picture                  |||   what wears it                      |
|                                |||                                      |
+--------------------------------+|+--------------------------------------+
```

| | |
|---|---|
| **Flat**, **Both**, **Model** | The picture, both, or what wears it. Tab goes to the next while the pointer is on either. Paint starts flat and Wrap with both, and each keeps its own |
| A stroke | On either side, into the same layer. What is under the pointer has its ring on both |
| The model | Is drawn as in the game while the open level has it: its glow, its shine and its bumps, with the paint on them ([level lights](../level-lights.md)). The light and the time are over it, as on the other pages; Space stops and starts what moves by itself on it. A plain shape, a surface of the level, the copy for far away and Wrap's squares and stretch have the plain picture |
| **Both sides wear these dots** | At the foot of the model: where else the dot under the pointer is worn, and with the pointer on neither side, whether the picture is worn in more places than one. Every other place that wears the dot has a ring too. The pointer on these words outlines all that has another like it |
| The bar between | Gives either side more room. A double click halves them |
| A mark that is not put down | Is on the picture, so **Model** has both sides until it is |

## Everywhere it is seen

Under the page while an object wears the picture. A weapon has four cards;
another object has the last two, **As it stands** and **From far**.

```text
 1 weapon, 2 models, 2 pictures          [x] Only in this level   Held by [Spartan]
+------------------+ +------------------+ +------------------+ +------------------+
|                  | |                  | |                  | |                  |
+------------------+ +------------------+ +------------------+ +------------------+
| In your hands    | | Held by someone  | | On the ground    | | From far         |
| 2,390 faces, the | | 1,222 faces, the | | 1,222 faces, the | | 140 faces, its   |
| same picture     | | same picture     | | same picture     | | own picture      |
+------------------+ +------------------+ +------------------+ +------------------+
```

| Does | How |
|---|---|
| Shows what is painted | Each card is a picture of it with the paint on, a frame or two behind the brush |
| Paints on it as it is there | A press on the card, or 1 to 4 with the pointer on the model: the page has it that way, held as it is held |
| Changes who holds it | **Held by**, when more than one can: the players it has hands for, then whoever this level gives it to. The card is called by that one's name |
| Says what is missing | A yellow line: no hands, or no way of holding it |
| Has no first-person model | **Held**, **On the ground** and **In your hands** use keys 1, 2 and 3. **In your hands** shows the ground model with **No arms or pose**. **Set it up** opens the weapon's `first_person` fields for the model and animations |
| Stops a glow anywhere in its swing | While a glow that swings is painted a card after these has one swing of it side by side, on the thing as the page has it. A drag across stands the clock there, on everything that is drawn as in the game |
| Paints its small picture from far too | **Paint it too**, on **From far** while what is painted is not on that one. **Paint it again** after more paint |

`app::in_hands::seen` reads them once, on a worker: the first-person model in
its rest clip, the weapon in the hand of the player's unit, the model by
itself, and its sections for the furthest distance. What is painted is what
differs from the lowest layer. `app::bitmap_preview::far` takes it to the small
picture by its place on the thing, as the two models lie on their pictures each
in its own way, and puts it there as one step in a layer called "From" and the
picture's name. That picture is then unsaved like any other that was painted,
and Save keeps both. The game's renderer draws the cards
(`app::bitmap_preview::game`), held at the moment the clock is held at, and
one of them follows each frame while the brush is down. **From far**, and all
of them until the object is read, are `app::bitmap_preview::ways`' on the CPU.
What only the level wears has no such cards.

## Worn by

When more than one thing wears the picture they are in the same pane, beside
the cards of the one the page has: a small card for each model, and for each
surface of the level by its material. A model that a weapon has in its holder's
hands is that weapon's, and has no card beside it.

```text
 1 weapon, 2 models, 2 pictures   [x] Only in this level
+-----------+ +-----------+ +-----------+ +-----------+ | Worn by 6  and in 11 other levels
| In your   | | Held by   | | On the    | | From far  | | +------+ +------+ +------+
| hands     | |           | | ground    | |           | | |      | |      | |      |
+-----------+ +-----------+ +-----------+ +-----------+ | +------+ +------+ +------+
```

| Does | How |
|---|---|
| Changes what the page paints on | A press on a card, or ← and →. The four cards are then of that one |
| Shows where it lies on the picture | The pointer on a card outlines every piece of it there |
| Opens it | A card pressed twice: the model's tag, or the surface's material |
| Goes along the row | The wheel. The cards of the one the page has stay where they are |
| Finds one | With more than eight there is a search |

A picture that only surfaces wear has the whole row for them, and one worn by a
single thing has no such row. **Only in this level** leaves the other levels
out of what is said; they are never read. The cards are the game renderer's
where that draws the thing, and Studio's own for a surface of the level
(`app::bitmap_preview::worn_by`). Only those in sight are read, on workers.

## Who sees it

**Changes** says which levels have what is painted, in the side bar and as
**Only in this level** over the cards.

| | Does |
|---|---|
| This level only | The open level gets its own copy. Every other level keeps the game's |
| Every level | Every level that has the picture changes |

It holds for the saves after it. What the package has of the picture already
goes with the choice at once, and so does the small picture from far that was
painted too. Until something is chosen it is what the package's change is for,
else where edits of the tag go. It is the `maps` of the picture's patch
(`app::picture_levels`). A picture that a package adds has no such choice.

## The material it is in

A thing wears a material, and a material is made of several pictures. The page
reads the one the picture is in (`app/picture_material.rs`): the material it
was opened from, or the one of what is shown with the most to paint beside it.

| | |
|---|---|
| Paint on | When more than one picture is available, C selects **Colour**, L selects **Glow** and U selects **Bumps**. Shift+L and Shift+U select Loop and Stripe. On Glow, **Strength** sets how much each stroke lays down. Switching pictures keeps the same tab, subject and view. Each picture keeps its own paint and undo history |
| Over the colour | A glow picture is only grey: white glows, black does not. **See** starts on it in the glow's own colour at its brightest, over the colour picture, dimmed. The colour that is picked up and painted is the grey one |
| Into the bumps | Paint on a picture of bumps is how far a place stands out: white stands out, black sinks in, and grey and even paint leave the bumps as they are. Its layers say **Pressed in**, and a layer's menu turns that off for one that holds directions of its own. What the copy brush and Smooth put down is always that. It is the same with the bumps opened alone |
| Press into Bumps too | In the brush's options while its colour or glow is painted. What a stroke covers sinks in on a layer **Pressed in** of the bumps when it ends, as deep as the stroke is strong (`app/picture_press.rs`). Undo takes both off, unless more was done to the bumps since. Bumps that repeat another number of times over the thing can't take it, and it says so. On a page with no room for its words it is a tool beside **Size**, as **The piece** is |
| The colours in hand | White and black for a glow and for bumps, and the two that were chosen for what has colour |
| In the status bar | "1 layer of yours on Glow, 3 on Colour" |

Two bands under the layers have the rest of it (`glows.rs`).

**How it glows**, while the glow is painted:

| | |
|---|---|
| Dark, Bright | The two colours a glow that swings goes between, whichever comes first. One that stays has one, **Colour**. Pointed at, the clock stands at that moment of the swing, and goes on after |
| Swings | It stays; Gently, slower at the ends; Evenly; There, then at once back. A curve drawn in the material is "By a curve of its own", until another is chosen |
| There and back | How long one swing takes. A glow that a value of the object moves has none, and says which value it is |
| One swing | The colours from its start to its end, and where the clock is. A drag stops it there, on everything that is drawn as in the game |

These are the material's own, a step each in its Undo, and everything with the
material has them. A glow whose material has no colour for it glows in the
picture's own colours, and says so.

The square at the end of a row here and in **Under it** is filled when the
value is not what it was: as the material is saved, or as the disc has it where
a package changes it (`App::shader_before`). It is gold for a value the open
level alone has. A press on it puts that one value back, as a step, and it can
be dragged to another row. **Swings** put back to another wave keeps the
colours and the time there are now; a glow that was stopped gets its whole
curve back (`ShaderTag::glow_back`).

**Under it** has the material's other pictures, by what each is to it:
Colour, Glow, Bumps, Detail, Shine. Open has one that can be painted in front
here and any other in a tab of its own; Pick, a drop and Clear change what the
material reads there. What the game puts in for a picture a material lacks,
and the tables its programs read, are not among them.

## A stripe

Bands of one colour across what wears the picture, as wide on it wherever they
go. Each is cut and turned to fit every piece of the picture it meets
([picture-document.md](../../../tools/bitmap-edit/picture-document.md)). One
that is thinner than a pixel is as faint as the part of the pixel it covers.

```text
 Lay it [Flat|Round it|Straight through]  Wide [4.0 cm]  Edge [0%]  Along [Barrel]
```

| Does | How |
|---|---|
| Puts a band on | A press on the picture or on the model. With a stripe picked it is one more of that stripe's bands, else a new layer |
| Slides it | A drag of the band, on either side. It stays under the pointer |
| Makes it wider | A drag of its edge, or `[` and `]`. The band that was touched last has a grip on each edge |
| Moves it a centimetre | ← and →, ten with ⇧ |
| Takes it off | Delete. The last band goes with the layer |
| Leaves a part alone | **Skips**, by the name of the model's bones, or ⌥ and a press on a piece |

The tool's options and the picked stripe are the same, and **This stripe**
under the layers has the rest: how many bands, and how much of the old wear
shows. The layer stays a stripe until something else paints on it. Its outline
is on both sides, on the model only where it can be seen. At the foot of the
picture is how many pieces it met: **One stripe, 57 pieces**. The pointer on
that outlines every one of them whole, on both sides.

## Wrap

```text
                                    outline faces | squares stretch | pick piece      look at it
+--------------------------+  +-------------------------------+
|  the picture, with the   |  |                               |
|  lines of its faces      |  |     what wears it             |
|                          |  |                               |
+--------------------------+  +-------------------------------+
```

| Does | How |
|---|---|
| Says where the pointer is | The face under it is lit on the other side |
| Picks a face | **Pick faces**, then a press on either. Again on the picture goes to the next face there: many can share a place. A press on nothing lets go |
| Paints | The brush, eraser, smooth and copy brush along a drag, the line and the fill. ⇧ goes straight, as it looks from here: only on what is seen, over a gap and not in it |
| Keeps to the piece | **The piece**, in the brush's options in every view: a stroke stays inside the piece it began in, and the padding round it. On the picture that is every piece that lies there, and with Mirror those on the other side too. One that begins beside every piece goes anywhere. The fill is not held |
| Copies | ⌥ press says where from, on either side. It goes on along the surface: over the seams of the picture, turned as the thing turns, and stops where the thing ends. A second ring says where it reads |
| Takes the whole piece | **The whole piece**: all that hangs together with the face |
| Goes there | **Look at it** brings what is picked near on both sides, and back |
| Shows how it lies | **Squares** in the picture's place; **Stretch** colours a face red where pixels are wider than usual and blue where narrower. Neither is painted on |
| Changes what wears it | A press on a card of [Worn by](#worn-by) |

A surface of the level stands alone, without the level round it, in every
place it has. A face over more than 1024 repeats of the picture takes no
paint.

## States

| State | Shows |
|---|---|
| New | Paint it, start from one in the game, bring one in, have one made |
| File preview | Fit, zoom and compare Colour with Alpha. Check the name, use and package in Properties. **Keep and open** writes the previewed pixels. **Back** leaves them out |
| Loading | The smallest copy at once, sharper as it comes |
| Many in one | A row of small pictures under the options bar: one for each frame, side or slice |
| Paint on its way to a paired game | "Sending 300 KB to the game" in the status bar, in the place of how the game takes edits |
| A smaller copy in front | "Copy 3 of 10" in the status bar. Its lowest layer is **As it is made**, and paint goes over it |
| A smaller copy of a cube, or of a picture that was added | "The smaller copies of a cube of six sides are made from it. Paint on the full size". The tools are grey |
| A smaller copy of a compressed picture, under 4 by 4 pixels | Grey in the list: "A compressed picture has no copies under one block of 4 by 4 pixels in the game" |
| Paint on such a copy | Said when the picture opens and under **Smaller copies**. It stays in the package, and is in the game again when the picture is kept whole |
| Not a size the game takes | The size is red: "The game needs 256, 512 or 1024" and **Fit it** |
| The model can't be drawn, or nothing wears it | It is on a flat sheet, repeated |
| Making | Each of the four has its own bar, and Stop. What failed says why and **Try again** |

## Calls

| For | Uses |
|---|---|
| A stripe | `pixels.stripe` |
| Everywhere it is seen | `pixels.seen`, and `way` of `pixels.view` and `bitmap.preview` |
| Worn by | `worn_by` and `thing` of `pixels.seen` |
| Paint it too | `paint_far` of `pixels.seen` |
| Who sees it | `pixels.levels` |
| Paint on, How it glows, Under it | `pixels.material` |
| Painting | `bitmap.paint`, `bitmap.fill`, `bitmap.move`, `bitmap.turn`, `bitmap.adjust` |
| The piece | `piece` of `pixels.stroke` |
| Its size | `size` of `pixels.mips` |
| Its size when it is saved alone, and its kind | `bitmap.image.resize`, `bitmap.reshape`, `bitmap.read` |
| In and out | `bitmap.import`, `bitmap.export`, `clipboard.copy`, `clipboard.paste` |
| On the model | `bitmap.preview`, `mesh.uv.get` |
| Which view and which sides are in front, and how what wears it is turned | `pixels.view`, then `shell.capture` |
| Make | `image.generate`, `image.result`, `image.stop`, `image.accept` |
| A new one | `asset.new.open`, `import.bitmap`, `pixels.rename`, `pixels.keep` |
| A smaller copy | `copy` of `pixels.import`, `pixels.stroke` and `pixels.layer` |

## A picture of a package

| | One of the level's | One a package adds |
|---|---|---|
| Opened from | A tag, a list, the World | The package's list, the New page. No level has to be open |
| Kept | A layer over the disc's own | Whole, as `sources/<name>.png` and its layers |
| Its size | One the game takes. **Size** makes every layer that large as one step, and what is painted from then on is as fine. The open map and the running game show it at the size it had until the level is built | Any, up to what the game takes |
| Smaller copies, kind | The kind it has, or the one asked for | What suits it (bumps: in 256 ways), and every smaller copy its size allows ([How it is kept](#how-it-is-kept)) |
| In the game | As it is painted, when it runs beside Studio | Once a level is built with the package |

The New page makes the second kind. **Start from one in the game** takes that
picture's size and use, never its pixels, so nothing of the disc goes into a
package.

## How it is kept

The game draws a picture from a smaller copy the farther away it is: each
copy is half as large as the one before. **See**, then **A smaller copy**, has
one in front.

```
full size  ── made ──▶  copy 2  ── what is painted on it goes over ──▶  the game's copy 2
           ── made ──▶  copy 3  ── nothing is painted on it ─────────▶  the game's copy 3
```

| | |
|---|---|
| As it is made | The lowest layer of a copy. Nothing paints it, and it is made again when the full size changes |
| Undo | A copy's steps are its own, and stay when the full size changes: each is what was painted, over the picture as it is made now |
| Save | Writes the picture and every copy that has paint, whichever is in front. Into another package, the ones that were never opened go along |
| In the game | The running game has a copy's paint as it has the full size's, where the level's picture has that copy. The level in Studio shows the full size alone |
| The smallest ones | The game keeps a compressed picture down to the first copy that fits one block of 4 by 4 pixels (`assets::bitmap::stored_dxt_levels`). The ones after that it only counts, so nothing is painted on them |
| Open a level | Every picture its packages have for it is on it, as what is saved: not a change, and not a step to undo (`App::lay_saved_pictures`) |
| Far away | The game draws a smaller one yet, until the picture itself is read. It is made again of what is painted, at the end of a stroke, in a saved level and in a package's build ([the build's low-detail region](../../../formats/tags/low-detail-region.md)) |
| Written out | What is in front, a copy as it is painted |

A picture that a package adds says how it is kept, in the Picture band:

| Row | Is |
|---|---|
| Kept as | **What suits it**, the smallest kind that holds all it has, or one that is picked |
| Smaller copies | On or off. What was painted on them is there when they are on again |
| Takes | What all of it takes of a level's memory |

Bumps have two ways, for blocks of four colours show on them:

| Kept as | Each pixel | Suits |
|---|---|---|
| **Bumps, in 256 ways** | One byte: the nearest way in the game's list of 256 directions, as the game's own are | Nearly all. Usual |
| **Bumps, whole** | Four bytes: just as it is painted | A smooth slope that shows steps |

What is painted stays whole in the package either way. **Show both** puts the
two on balls beside each other in the Preview, in the same light and with a
shine, where steps show first (`app::bitmap_preview::both`). It goes when the
picture is put on something else.

The list is in the game's program, so on the player's disc. Whoever opens the
disc lends it to the builders (`workspace::bumps::lend`), and it is written
nowhere. A level built with no disc open keeps bumps whole and says so, on the
page and in what the build prints. The id of a level whose packages may have
such a picture has the list's hash: every process that hosts or joins a game
lends it.

It is said at once, with no Save. Usually that is **What suits it** with its
smaller copies; the interface's (`ui`, `hud`, `font`) and a picture with a side
that is no power of two are kept whole, at one size. The files are
`workspace::stored_picture`'s: `<stem>.stored.toml` for what is not usual and
`<stem>.copy<n>.png` for each painted copy, both in the item's `inputs`.

Make can record the source slot's exact smaller-copy count and bitmap
usage in `<stem>.stored.toml`. Its receipt is `<stem>.provenance.json`.
The Picture band shows **Made from a Halo picture** when the receipt
records sent Halo pixels.

**Name**, in the Picture band, calls it something else. Its files move with
it, and every place its own package names it follows: a shader's slot, an
edit, a patch. What is painted and not saved stays so. When another package
still uses the old name, Studio says which.
