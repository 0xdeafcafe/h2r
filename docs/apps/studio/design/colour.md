# Colour

Status: Built. Not looked at in a running window yet.
Code: `crates/apps/studio/src/ui/kit/colour/` (the look, no files or tags), `crates/apps/studio/src/app/colours/` (sets, files, many together), `crates/apps/studio/src/ui/screens/{colour.rs,world/colours.rs}` (the panes), `crates/apps/studio/src/api/colour_sets.rs` (`colour.*`). Tests: beside each, and `crates/apps/studio/src/api/tests/colour_tests.rs`.
Switch: none.

Every colour in Studio is changed with the same parts:

| Part | What it is | In the kit |
|---|---|---|
| Field | A swatch, its code to type, and how strong or how much where it can be | `ColourField` |
| Gradient | A bar in its colours, along a distance, a height, a day or a share | `Gradient`, `Along` |
| Picker | The window either opens beside itself | `picker`, `face`, `strip` |
| Eyedropper | Takes a colour from anything in the window | `dropper` |
| Swatches | Sets of colours, and gradients that are kept | `swatches` |
| Change many | Many colours, or a level's pictures, changed together | `many` |

Tags, lights, sky, water, clouds, materials, effects, the HUD and the paint
tools use them. No screen has a colour part of its own.

## How a colour is kept

A person picks what the screen shows and how much stronger than white it is
(`Colour`). What is stored is one of two (`Kept`), and the field says which:

| `Kept` | The numbers are | Over 1 | Who has them |
|---|---|---|---|
| `Screen` | what the display is sent (sRGB) | the colour, that many times | the game's tags: it blends the stored numbers and writes them to the frame |
| `Light` | shares of light, before the display's curve | light stronger than white | a level's own sky, water and fog, and baked light |

- `Kept::read` and `Kept::write` are the only place in Studio that goes
  between the two.
- A colour nobody changed keeps its bits: `Kept::put` leaves each number that
  comes out the same as it was. Opening the picker and closing it writes nothing.
- A tag's packed forms are in [rich-editors.md](../rich-editors.md#colours).

## The picker

It opens beside its field, 336 wide and centred vertically on the field as
far as the screen allows. Drag the title to move it. A press outside keeps
the colour and closes it. [Docked](#docked), it stays open.

| Part | Does |
|---|---|
| Wheel or square | Hue and richness round the wheel, or richness and light in the square. How strong it is stands upright beside it. In the wheel, Shift keeps the hue and Option keeps how rich it is |
| Before, Now | Side by side. While Before is held, all that has the colour wears the one it was. A press goes back to it |
| Bars | Hue, Rich and Light, or red, green and blue as 0 to 255 or 0 to 1 |
| Strength | How many times as strong as white, for a light. The field says how far it goes |
| Amount | How much there is of a colour that can be seen through |
| Warmth | 1,700 to 20,000 K, a candle to a clear sky |
| Code | `#RRGGBB`, or three numbers |
| Swatches | At the foot |

| Key | Does |
|---|---|
| Arrows on a part | Step it. With Shift, ten steps |
| `[` `]` | Less and more strong |
| E | Eyedropper |
| X | Before and Now change places |
| S | Keeps the colour in the first set of yours |
| ⌘C ⌘V | Copies and pastes the code, or the whole gradient |
| P | Docks it, or lets it go |
| Return, Escape | Keeps it and closes, or puts it back and closes |

A drag is one step of Undo, sealed when the button is let go (`Hit::done`).

While it is open the status bar says how to use it and what it is on: the
field's name, or `Stop 4 of 5` (`colour::says`).

## Docked

The pin docks the picker at the page's side, as a pane of its own under the
one its field is in (`ui::screens::colour`, `Pane::floats`).

- It follows the field that is picked next. Tab and Shift+Tab go through the
  colours of the page.
- The pin or P lets it go again, to stand beside its field.
- On a page with no side to dock at it floats over the window.
- What is picked while the field is out of sight goes to it the next time it
  is drawn (`picker::follow`).

## A gradient

The field is a thin bar. Pressing it opens the picker with the stops over the
colour of the one in hand (`strip`).

| Do | With |
|---|---|
| Add a stop | A press on the bar, or A. It has the colour that is there |
| Move it | A drag, or Left and Right. Tab goes to the next |
| Copy it | A drag with Option |
| Take it out | A drag off the bar, or Backspace. The last two stay |
| Say where it is | A double press on it, then type: a time for a day, a length for a distance, a percentage for a share. The bar's tooltip says the colour under the pointer and how far along it is |
| Say how it goes on | **Between**: Step, Linear, Smooth and the eases. The small diamond is where half way falls, and it can be dragged |
| Turn it round | M |
| Space evenly, One colour all along, Take one from a picture | Its menu |
| Copy it to another | ⌘C and ⌘V. It is stretched to the other's length |

A new kind of gradient needs its `Along` (name, ends, unit, step) and its
`Kept`. The value is a `Keyed` colour of `key_curves`, as the files have it. A
gradient whose number of stops the game fixes says `fixed`.

## The eyedropper

E in the picker, or Shift+I in the World while many are changed. A loupe
beside the pointer shows the points under it, their code and what they are
part of (`#8AB4D0, pale blue, from World`). It reads the window as it was
drawn, so the level's picture, a tag's picture and Studio's own parts are all
read alike. A drag takes the middle colour of the
square it goes over. With no picker open the colour goes to Recent and the clipboard.

The frame loop draws that one frame into a picture it can read back
(`dropper::wants`, `dropper::give`).

## Swatches

```text
 the tag in front ──┐
 the level ─────────┤
 recent ────────────┼─> sets, in the picker's foot ─> drag on to any colour
 yours ─────────────┤
 the disc ──────────┘
```

| Set | Where from | Kept |
|---|---|---|
| Recent | The last 24 picked | `RecentColour=` in the layout file |
| This tag, This level | Read from what is open | no |
| Yours | Made by hand, or from a picture (up to 12 colours) | `sources/colours.json` in the package that edits go to |
| The game's | UNSC, Covenant, Forerunner, Flood, and each level's sky, read from the tags on the player's own disc | Studio's cache only |

- A right click on a swatch copies its code, keeps it, and with **Find where
  it is used** shows only what of the level, or of the tag, has that colour.
- When Studio shows swatches with a disc attached, it reads the game's sets
  automatically in the background. The swatch menu can read them again.
  The sets stay in Studio's cache (`app::colours::game`).
- **Gradients kept** are in the same `sources/colours.json`: the stops along 0
  to 1, the numbers as they were kept, and which way that is.
- A file that does not read is left alone and said so, never written over.

## Change many

**Level > Change colours together** (⌥⌘R) opens the level's, and **Change
these together...** in a set's menu opens a tag's. In the World, the Colours
drawer opens at 240 points and Change many sits to the right of the level.
While Change many is in front, the eyedropper and **Shows** lead the World
toolbar. Selecting the Sky or Lighting pane gives its tool the bar again.
**Both** compares the level as it was with the level as it is to be. The
Colours drawer has its own eyedropper beside the colour filter. A tag has
one floating window.

```text
 +-- the level ---- Shows [Before|Now|Both] --+  +-- Change many ---------+
 |                    |                       |  | wheel, a dot for each  |
 |  before            |<> now                 |  | Pull together          |
 |                    |                       |  | Move them all          |
 +-- Colours ---------------------------------+  | Leave alone            |
 | [What is picked | This level] near  find   |  | Ready-made             |
 | v Sky     [x] was|now  name                |  | Copies                 |
 | v Rock    cards of its pictures            |  |                        |
 +--------------------------------------------+  | [Put back] [Keep 12]   |
                                                 +------------------------+
```

| Band | Does |
|---|---|
| The wheel | A drag turns them all. A drag of one dot moves that colour alone, and it gets a gold mark. With Shift they are pulled towards that place |
| Ready-made | Dusk, Cold morning, Covenant, Forerunner and Washed out. The remaining looks are in the band's menu. A look sets a gradient for every group. The level wears it while the pointer is there |
| Dark to light | In the Ready-made menu for colours, or a band for pictures. One gradient for each group of pictures and one for the colours, with what they are beside what they are to be. The one last used has hills under it. A drag of one bar onto another row gives it the same gradient |
| Move them all | Hue, Rich, Light and Strength. Warmth is in the band's menu |
| Pull together | Towards one colour, and how far. **Keep brightness** keeps each as light as it was |
| Left and Right, Up and Down | Turn the hue, and go lighter or darker, wherever in the pane the keyboard is. With Shift a tenth as far |
| Leave alone | Greys, and what has red or blue in its name. The second is on from the start |
| Copies | How many of the changed pictures other levels have too. They stay as they are there |

- Every change is from what each was when the panes opened, so a bar put back
  in its middle puts the colours back (`many::shift`).
- Colours are written as they move, pictures are a draft. **Keep** makes all
  of it one step of Undo, across the histories it is in
  ([click-to-edit.md](../click-to-edit.md#undo-save-and-live-apply)).
- The World puts **Put back** and **Keep** beneath the colour controls. A
  floating window and the Recolour pane keep them at the foot while scrolling.
- Colours start ticked and pictures do not. The **Textures** row of the Level
  pane opens it the other way round: the pictures of what grows and of the
  ground are ticked, and what was built is not. The **Recolour** heading
  shows the number of pictures changed, as in the status bar. The tab
  keeps the short name.
- Before is a still, true for one place of the camera. While the colours
  match the original, Studio caches the settled view. It takes another when
  the camera rests in a new place (`app::colours::compare`).

## The level's pictures

```text
 the level's map ── read ──> what it wears, how much each covers, how light it is
 the other maps' tag names ──> which other levels have the same picture
 the bars ── draft ──> painted on a thread ──> the World's picture
 Keep ──> a recipe for each in the package ──> the build makes the pixels
```

| On a card | |
|---|---|
| Its picture | As it is to be. The corner behind the thin line is as it was |
| The tick | Whether it changes with the others |
| Name, size, `+5` | In five other levels too: the names are in its tooltip |
| A press | Shows where it is in the level for a moment |
| Its menu | Takes up its recolour into the bars, or puts it back as the disc has it |

- What a picture is of (ground, rock, bark, leaves, buildings, props) is read
  from its name, and else from what is under foot there (`Kind::of`).
- A picture covers all of every material that has it, so the shares come to
  more than the whole level.
- What is kept is a recipe, never pixels
  ([level-colours.md](../../../tools/workspace/level-colours.md)). Normal maps
  and the alpha are left alone. This level gets its own copy, and every other
  level keeps the disc's.
- One that has no colour to change, or whose channels each mean something else
  to the shader (a detail picture), is on the sheet with the reason and no
  tick.
- A level that is a file of its own is recoloured from the disc's pictures, so
  one that was built with its recipe is not done twice (`Origin`).

## For agents

| Method | Does |
|---|---|
| `colour.sets {from?}` | Every set there is |
| `colour.make {name?, colours? \| picture?}` | A set of yours |
| `colour.change {set, put? \| take? \| name? \| remove?}` | Changes one of yours |
| `colour.read_game` | Reads the disc for the game's sets |
| `colour.found {tag?}` | The colours of a tag, or of the level, numbered |
| `colour.shift {tag?, which?, hue?, richness?, brightness?, contrast?, warmth?, strength?, recipe?}` | Changes many together, one step of Undo |
| `colour.together {shows, hue?, richness?, brightness?, contrast?, warmth?, strength?, recipe?}` | Opens Colours and Change many for the level. `shows` is `before`, `now` or `both`. Optional adjustment fields preview a shift in the same units as `colour.shift`. With no adjustment fields, the pending shift stays. Answers `shows`, `changed` and `total`. Keep in Studio saves the changes as one undo step |
| `colour.pictures` | The level's pictures: what each is of, how much it covers, which other levels have it, its recipe, and why not |

One colour of a tag is `tag.set`, one of the level's sky or water is
`level_sky.do` or `level_water.do`, and a picture is `bitmap.recolour`.

## Limits

- Only lights go stronger than white. A painted colour stops there.
- Warmth and Strength do not work on pictures. **Pull together** does.
- The eyedropper and Change many of a level are not in the browser.
- Whether the picker is docked is forgotten when Studio closes.
- A map that was built with a recipe that was later taken away keeps those
  colours until it is built again. With no disc at hand it would be recoloured
  a second time.
- A picture dropped on a card does not replace it. Replacing one is the
  [Picture screen's](picture.md), and changes it for every level that has it.
- What is found on a placed thing's picture may not flash in the level.

## Not verified

- How any of it looks and feels in the window, at any size.
- Whether the sets read from the disc look like the factions they are named
  for.
- How long the search of the other levels takes on a disc image.
