# Colour

Status: Planned. One way to pick a colour, shape a gradient and recolour many
things at once, the same behind every colour field in ick.
Code: `crates/apps/studio/src/ui/kit/`.
Switch: none.

```text
 field ->  +-- Colour ------------------ star pin x +
           |  wheel (square inside)   |bar| before  |
           |  hue, rich, light, strength    now     |
           |  # code   [linear | shown]             |
           |  This level   Yours   Last used        |
           +----------------------------------------+
```

| Form | Opens from | For |
|---|---|---|
| Colour | Any colour field | One colour. It floats beside its field, clear of what it changes |
| Pinned | **Pin**, or its title dragged onto a pane | The same in a pane. It follows the field that is picked |
| Gradient | A field with stops: sky, fog, a particle's life | Stops on a bar over the same wheel |
| Change many | **Sky and air**, a level's textures, several picked things | Ticked colours turned or pulled together |

## One colour

| Do | Gives |
|---|---|
| Drag in the wheel | Hue and how rich. ⇧ only how rich, ⌥ only the hue |
| Drag the upright bar | How strong. A white line marks white; past it is brighter than white |
| Click a swatch | Uses it. Drag one onto any colour field |
| Click **Before** | Goes back. Held, it shows the level as it was |
| The dropper (E) | Takes a colour from anywhere in ick, with a glass of 13 by 13 dots |
| Return, or a click outside | Closes and keeps. Esc puts it back |
| Arrows, `[` and `]` | Move in the wheel, weaker and stronger. ⇧ is ten times as far |

A swatch over a light colour has dark words, over a dark one light words. The
whole visit is one step of Undo.

## A gradient

| Do | Gives |
|---|---|
| Click the bar | A stop there, in the colour there |
| Drag a stop | Moves it; past its neighbour they change places; off the bar takes it out; ⌥ copies it |
| Drag a small diamond | Where halfway falls between two stops |
| Tab, ⇧Tab | Next stop, the one before |
| A, Delete, M | Add halfway to the next, take out, turn round. The last two stops stay |

## Change many

| Part | Does |
|---|---|
| Wheel | Every ticked colour as a line from what it was to what it is |
| Pull together | Towards one colour, by a share. **Keep brightness** leaves light and dark as they were |
| Move them all | Hue, rich, light, strength |
| Leave alone | Greys; team colours, on at first |
| Ready-made | Sets the parts above, shown in the level while it is hovered |

## States

| State | Shows |
|---|---|
| Several picked that differ | The field says "3 colours" and opens Change many |
| A value of the game's that can't be brighter than white | The bar stops at the white line and says why on hover |
| Changed for this level | The white square; a click puts the package's or the disc's back |
| Nothing ticked | The numbers are off, and **Keep** is grey |
