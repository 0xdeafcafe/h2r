# Material

Status: Built, in the desktop window. One material as a graph of nodes or as a
form, on the real model beside it. The game draws no graph of ours, so the
preview is Studio's own.
Code: `crates/apps/studio/src/ui/screens/material/` (`Material`), `crates/apps/studio/src/ui/kit/graph.rs` (`Canvas`), `crates/tools/shader-edit/src/graph.rs` (`Graph`), `crates/tools/shader-edit/src/instance.rs` (`ShaderTag`), `crates/apps/studio/src/app/object_picture.rs` (`ObjectPicture`).
Tests: `ui::screens::material`, `ui::kit::graph`, `app::object_picture`, `crates/tools/shader-edit/tests/`.
Switch: none.

```text
 Library      | material tools                      | Preview
              | graph                               | subject and lighting
 Nodes tab    |                                     |----------------------
              |                                     | Properties
              | Problems, when there are findings   | values, Pulse, limits
```

A disc material opens as a **Form** with tag Changes, Used by and History.
**Graph** opens an editable copy alongside it and returns to that copy while
it stays open in the same level. The copy starts on an object that wears
the original. It saves as a separate material. **Edits apply to** belongs
to the original tag. Right-click its preview for **Fields**, **Bytes**,
**Show dependencies** (the disc passes and slots) or **Make it a graph**
(a fresh copy). The copy lists what the conversion leaves out.

**Make a new one based on this...** and **Update this one...** open the
[Make page](../asset-makers.md#the-make-page) for the material. The disc preview's
menu and the model's **Made of** rows have these actions, as do the Library
and command pane. In a material's form, a picture row's **Make** menu acts
on that bitmap image.

The Properties heading follows the single selected node. F2 edits the
material name or the picked node's name.
Return keeps it and Escape restores the saved name. A refused name stays
in the field with the reason beside it. Reset gives a node its kind's name.

| In the form | Is |
|---|---|
| Pictures | One row each: the picture, small, with the large one in its tooltip; the tag it is; its image; and how many sizes smaller a copy of it the Xbox loads from the same distance (`lod_offset`), which the preview does not show as it has every size |
| Colours | A colour of the tag, or three of its numbers that are one |
| Numbers | A field for each number the material reads, by name. A tiling is **Across** and **Down**; where it starts shows when it is not 0, or from the row's **More** |
| What moves, Settings, Used by | The curves, the material's own settings, the objects that have it. A changed setting that only counts when a level's light is worked out says under its field that the picture does not change, and where what is drawn is set (`shader_edit::instance::not_seen`) |
| Not known | Folded. The slots nobody knows the use of, by number, and what did not read |

The names come from the passes that read each slot
([shader-documents.md](../../../tools/shader-edit/shader-documents.md#what-a-slot-is-called)).

| Size | Points |
|---|---|
| Node | 148 wide, title 24, a line 20 |
| Picture in a node | 64 high |
| Dot | 10, with 20 by 20 to hit |
| Dot grid | 16; nodes snap to 8 |
| Between columns when sorted | 60 |
| Docked preview | 316 high in the reference layout, including its title and tools |
| Preview strip above the graph | Up to 292 high, with a ball view up to 352 wide beside the object |
| Properties below a docked preview | Fills the rest of the right column |
| Preview tools | Subject 132, Retail 68, Room 84 |
| Edit scope | 104 wide |
| Node picker | 260 wide |
| Pictures in use | 96 by 64, with a caption beneath |
| Picture repair card | Up to 232 wide |
| Problems pane | Starts at 156 high, with 330 for the finding and 190 for its location at the reference width |

## Joining

A dot's colour is its kind, and an empty dot has nothing joined to it.

| Kind | Colour |
|---|---|
| Colour | `d99a4e` |
| Number | `8fb6d9` |
| Direction | `b98ae0` |
| Place on a picture | `7cc36e` |

| Gesture | Does |
|---|---|
| Drag from a dot | A line follows. Dots it can join stay bright, the rest dim |
| Drop on a dot | Joins. A number into a colour is a grey of it |
| Drop on nothing | The node list opens there with only what fits |
| Drag a joined dot away | Takes the line off, or moves it |
| Drop a node on a line | Goes into the middle of it |
| Double click a line | Adds a bend |
| Drop a picture from the Library | A Picture node |

## Nodes

| Gesture | Does |
|---|---|
| Click, box, ⇧ click | Selects. The right pane has its values |
| Double click its title | Renames it |
| Double click its picture | Opens the picture |
| Right click | Duplicate, delete and join up, turn off, show only this, group, replace with |
| Drag a number on it | Changes it there |
| Middle drag, wheel | Pans, zooms on the pointer |
| Hover | What it does. On a dot, its value now |

**Show only this** puts one node's result on the model. **⇧A** focuses
Search nodes. In Graph, the Nodes pane lists the kinds to add, grouped by
purpose. A click adds one clear of the existing nodes and selects it. In
Form the list picks existing nodes. The Nodes pane also offers Add,
Duplicate, Delete, Group and Put in order. Tab goes from node to node
along the lines, arrows move the picked ones, **F** fits what is picked.

With a Pulse selected, **Surface** keeps Cover and Both sides within reach.
**Cost** (**Limits** on Metal) lists the occupied nodes, values, pictures and object inputs,
the surface and glow passes, and which edits recompile the program.

## Preview

A graph of ours fills the document, with **Library** on the left and
**Preview** above **Properties** on the right. **Preview above graph**
moves the preview into the document and docks Graph at the foot beside
Problems and Output. The Graph pane has the standard pane menu, pin and
close controls. Selecting Graph in the toolbar brings it back. **Changes**
compares the graph with its last saved or opened state. **History** lists
the steps available to undo or redo. For a graph made from a level, **Used
by** previews it on objects that wear the source material.
**Properties** shows the selected node's values, the selected Pulse and
the graph's **Limits**. Pick a texture to reveal its extra output channels.
**Feeds** lists connections to other nodes. **Used by** names the parts
wearing the graph in the preview. Limits count all nodes, value slots including wired defaults, reached
picture and sampling mode pairs, and named object functions.

In the Preview menu, **Drawing cost** shows the passes and what needs to
compile again after edits. **Ball beside the subject** shows the comparison
in the docked preview. The wide preview above the graph always shows
the comparison with an object or sheet. The two share the program, clock,
light and values. Drag and F turn and frame each separately. Choose a part
on the object or in Goes on. A selected Pulse shows a filled trace, 96
points high, around the preview time. Pick a point on it to pause both pictures
at that time. The reading below the trace gives the time and output value.
Start displays the phase as a percentage of one cycle. A wired input may
vary by pixel and has no single reading.
The part list selects which parts wear the graph in Studio. In the game
and Changed by stay off because applying a graph in the game needs the
[game binding](../engine-needs.md). Hover **Preview in Studio** in the status
bar for the reason. **Last change** reads **Not sent**.

The pane lines up its setting names and fields in two columns.

| Preview | Does |
|---|---|
| Shown on | A disc material starts on the first object that has it, one of this level if there is one, and stays on it for the next material it also has. One that is on no object, and a graph of ours, starts on a ball. Or a flat sheet, or any object of the level |
| Fit | The shape or object fits the pane's aspect ratio |
| Backdrop | A graph starts on an even dark background and offers a grid. Disc materials share the Tag and Model backdrop, including the open level behind a whole object |
| Light, a disc material | **Lit from** and **Brightness** share the light of the Tag and Model previews. See [the object's light](../level-lights.md#the-light-of-an-objects-picture) |
| Light, a graph | **Room**, **Sun** or **Night**. The bulb switches to even lighting |
| Drag, wheel | Turns, zooms |
| Click a part | A graph goes on that part alone; again, on all of it |
| Play, a graph | Runs the things that move. Off to start, on when a moving node is picked |
| Play, a disc material | Runs the clock of every object's picture. Drag **Time** to see it at a different point. Play is off when nothing in it moves. See [what moves in it](../level-lights.md#what-moves-in-it) |

| A disc material on | Drawn by |
|---|---|
| An object | The game's own renderer, the whole object at rest (`app::object_picture`). An edit reads it again, and the last picture stays until the new one is complete. Until its first, the model in its base maps, under "A first look". The last three objects are kept, so one gone back to is there at once |
| An object that renderer refuses | Its parts that have the material, alone. **Not known** in the form says why |
| A ball or a sheet | The material's pass for a level's lit surface, over a lightmap made of the same light (`native_view::preview::ShapeLight`). One with no such pass is drawn unlit |

## Code

A disc material has a **Code** pane, a tab behind the Preview: each pass's
vertex and pixel programs as the renderer is given them. **Override** opens a pass's linked WGSL to edit. It is
checked, pushed to the paired game (`shader.push`) and taken away again
(`shader.revert`).

## States

| State | Shows |
|---|---|
| New | The seven starts as pictures: metal, glass, shield, hologram, water, skin, glow strip, and Empty |
| Building it | The preview keeps the last one, with a thin bar under its title |
| Something is missing | Problems checks the open level first. With a complete disc index covering that level it can also say when no level has the picture. The repair card shows the missing path, offers the nearest picture when there is one, and opens the picture picker for this level. Studio keeps the last working preview and shows its age. If a series of edits arrived before the first frame, the preview uses the latest valid graph from the undo history |
| Two kinds that can't join | The line turns red under the pointer and the status bar says why |
| A mask has no overlay | Problems offers to take the mask out, joining its base colour through. A chosen solid overlay counts as a value |
| Colour and Reflection are both full white | Problems points to Surface when both values are known constants. It makes no claim about unknown picture samples |
| At a limit | Problems identifies the excess node. Both previews retain the last valid graph |
| A disc material with a part nobody knows | **Not known**, folded, lists it by its number, and what did not read, and why |

Problems shows **What is wrong**, **Where** and **Put it right**. On a
wide pane the icon, message and location columns take 32, 330 and 190
points. Select a row to bring its node into view, or select its repair to
act on it.

| Limit | Most |
|---|---|
| Nodes | 256, `MAX_NODES` |
| Pictures | 8, `MAX_TEXTURES` |
| Values | 128, `MAX_VALUES` |
| Curves | 8, `MAX_FUNCTIONS` |

## Calls

`shader.code`, `shader.set`, `shader.preview`, `shader.push`, `shader.revert`,
`shader.override`, `tag.data`, `tag.set`, `function.read`, `function.set`.
