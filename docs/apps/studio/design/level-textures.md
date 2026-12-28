# Level textures

**Level → Textures** opens the pictures used by the level. Desktop Studio
reads the pictures and applies their recipes. In the browser the row
explains why this requires desktop Studio. The browser can still edit
ordinary colours together.

Code in `crates/apps/studio/src/` uses `ui/screens/world/colours.rs` for the
panes, `ui/kit/colour/many/` for the [shared controls](colour.md) and
`app/colours/together.rs` for the edit. The socket calls
`shell.open {"page":"textures"}` and `world.tool {"textures":"both"}` open
it, the second on the comparison. Use `colour.pictures {}`
for the reading state, pictures, sharing and edit restrictions.

```text
+-- Level ----+-- Before ------|------ Now ------------+-- Recolour -----+
| Textures    |          the level, split              | Ready-made      |
|             +-- Textures ----------------------------+ Dark to light   |
|             | Tick all    None    Close to    Search | Move them all   |
|             | All 24   Ground  Rock  Built  Detail   | Copies          |
|             | pictures grouped by use                | Leave alone     |
|             |                                        | Put back   Keep |
+-------------+----------------------------------------+-----------------+
```

## A card

The corner shows the starting picture. The rest previews the change.
Below it are the name, size and number of other levels that share it.
Click a card to highlight where it appears in the level. Its tick includes
it in the edit. Ground, rock, leaves and bark start ticked where editable.
Built objects and fine detail start unticked, and a weapon, vehicle or powerup
is a built object whatever its name says. A picture is fine detail when
its name says "detail". Resting on a card lights the faces that wear it, and
resting on its corner shows it as it was. A double click opens it in
[Picture](picture.md). Search and **Close to** filter the sheet.
**Tick all** and **None** affect matching pictures only.

## What each part does

| Part | Effect |
|---|---|
| Ready-made | Six to pick from, the others under More. Hover to preview. Click to set gradients for all groups |
| Dark to light | Each ticked group has its own source and destination gradients. Select the source strip to see the lightness histogram for that group. Drag a stop along the strip, or off it to take it out. Click one to pick its colour. + adds one. Drag a gradient to another group |
| How far | Blend the selected group’s gradient with the original |
| Move them all | Change hue, richness, lightness and contrast, and pull colours towards one tint. **Keep brightness** is in its settings |
| Leave alone | Exclude greys or team colours |
| Copies | Show how many edited pictures other levels share, when known |
| Colour wheel | Turn and enrich the ticked colours together |
| Keep | Store level-specific [recolour recipes](../../../tools/workspace/level-colours.md) in the package as one undo step |
| Put back | Discard the current draft |

| Key | Effect |
|---|---|
| Arrows | Go from card to card |
| Space | Tick the picked picture |
| 1, 2, 3, 4 | Show ground, rock, leaves or bark alone. The same key again shows all |
| F | Look at the largest face that wears the picked picture |
| + | Add a stop to the gradient |
| Command+A, Shift+Command+A | Tick or untick the matching pictures |
| X | Cycle Before, Now and Both |
| Return, Esc | Keep or put back the draft |

## Rules

Other levels keep their pictures. Materials in this level using the same
picture share the recipe. A recolour changes the colour channels and
preserves alpha. It leaves bump maps and baked lighting alone.

## States

The sheet reports reading progress or a read failure. Empty groups stay
out of the list. An unavailable picture explains why it cannot be edited.
The comparison needs Studio’s level picture. Drag the divider or use its
arrow keys to move it.
