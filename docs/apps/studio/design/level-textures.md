# Level textures

Status: Planned. Every ground, rock, bark and leaf picture a level uses, as a
sheet, recoloured together and kept as that level's own copies.
Code: `crates/tools/bitmap-edit`, `crates/apps/studio/src/ui/screens/world/`.
Switch: none.

How a gradient, the ready-made sets and the copies behave is in
[colour.md](colour.md); this page is how the sheet looks.

```text
+-- Level ----+-- before ------|------ now ------------+-- Recolour 20 --+
| Textures 24 |          the level, split              | Ready-made      |
|             +-- Textures ----------------------------+ Dark to light   |
|             | [All|Ground|Rock|Leaves|Bark|Built]    | Move them all   |
|             | [x] Ground   [x] Rock    [ ] Built     | Copies          |
|             | cards, eight a row                     | Put back  Keep  |
+-------------+----------------------------------------+-----------------+
```

It opens from **Textures** in the level's tree, or from a material's picture.

| Size | Points |
|---|---|
| Textures pane | 252 with its title, tools and foot |
| Card | An eighth of the pane, its picture 56 high, 8 apart |
| Group heading | 24, with its own tick and count |
| Gradient strip | 270 by 22, the dark-to-light hills 52 over it |

## A card

| Part | Shows |
|---|---|
| The picture | As it is with the change. The corner behind the line is as it was |
| The tick | Changed with the rest, or left alone |
| Under it | The name, the size, and how many other levels use it |

Groups come from the material each picture is on. **Built** and **Fine
detail** start without ticks: a detail picture multiplies the one under it, so
a colour there is put on twice.

## What each part does

| Part | Does |
|---|---|
| Ready-made | Sets all four groups. The level wears it while it is hovered |
| Dark to light | One gradient a group: what the darkest dot becomes, up to the lightest. The hills over it show how much of the picture is that dark |
| How far | From as it was to all the way |
| Move them all | Hue, rich, light, contrast, and a tint over the lot |
| Pick from the level | Ticks the picture under the pointer. ⌥ takes its colour instead |
| **Keep 20 copies** | Writes the copies to the package, and points this level's materials at them |
| **Put back** | As the level was |

The see-through part of a leaf and the shine of a rock stay as they are: only
the three colours change.

| Drag | Gives |
|---|---|
| The line | More of before, or of now |
| A colour stop | Which dark or light it colours; off the strip takes it out |
| One group's row onto another | The same gradient |
| A picture from the desktop onto a card | That picture in its place, here only |
| A card onto the level | Puts it on the faces under the pointer |

| Key | Does |
|---|---|
| Space, ⌘A, ⇧⌘A | Tick, tick all, none |
| 1 to 4 | Ground, Rock, Leaves, Bark |
| Arrows | Between cards, or along the strip |
| X | Before, now, both |
| F | Look at where it is used |
| Return, Esc | Keep, put back |

## Rules

- A change is always this level's own. Other levels keep the picture they
  have, and the pane names how many there are.
- Two materials of the level that share a picture share its copy.
- The bump picture is never recoloured.
- The baked light is not recoloured. Where it has the old ground's colour in
  its bounce, **Copies** says so and offers to bake again.

## States

| State | Shows |
|---|---|
| Reading | Cards in their places without pictures, filled as they come |
| No picture in a group | The group is left out |
| A picture the game can't take | The card's name is red, and its card says which size fits |
| No package to save to | **Keep** asks which one |
| Kept before | The corner shows the disc's picture, and **Put back** goes to it |
| Narrow window | The Recolour pane folds under the sheet as its second tab |
