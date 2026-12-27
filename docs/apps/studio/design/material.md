# Material

Status: Built, in the desktop window. One material as a graph of nodes or as a
form, on the real model beside it. The game draws no graph of ours, so the
preview is Studio's own.
Code: `crates/apps/studio/src/ui/screens/material/` (`Material`), `crates/apps/studio/src/ui/kit/graph.rs` (`Canvas`), `crates/tools/shader-edit/src/graph.rs` (`Graph`), `crates/tools/shader-edit/src/instance.rs` (`ShaderTag`).
Tests: `ui::screens::material`, `ui::kit::graph`, `crates/tools/shader-edit/tests/`.
Switch: none.

```text
 add | duplicate delete group | fit sort   Starts from [Metal]      Edits apply to [..] [Graph|Form]
+--------------------------------------------------------------+  +--------------+
| [Warthog paint]--[Scratches]--[Paint]------\                  |  | Preview      |
| [Dirt]---------/                            [Surface]         |  | on the model |
| [Bumps]--[Edges]-----[Shine there]---------/                  |  +--------------+
|        \-[Sky in it]-/                                        |  | the node     |
+--------------------------------------------------------------+  +--------------+
```

**Graph** is for our own materials. A material from the disc opens as a
**Form** with its pictures, colours and numbers by name, or as nodes to read.
**Make it a graph** builds the nodes that match it and says what it can't
match. **Edits apply to** is on a disc material only: one of our own has one
place to go.

| In the form | Is |
|---|---|
| Pictures | One row each: the picture, small, with the large one in its tooltip; the tag it is; its image and its softness |
| Colours | A colour of the tag, or three of its numbers that are one |
| Numbers | A field for each number the material reads, by name. A tiling is **Across** and **Down**; where it starts shows when it is not 0, or from the row's **More** |
| What moves, Settings, Used by | The curves, the material's own settings, the objects that have it |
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
| Preview | 316 high with its title and tools |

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

**Show only this** puts one node's result on the model. **⇧A** opens the node
list at the pointer, by group with a search. Tab goes from node to node along
the lines, arrows move the picked ones, **F** fits what is picked.

## Preview

| Preview | Does |
|---|---|
| On | The model, a ball, a flat sheet, or the thing that is picked in the World |
| Drag, wheel | Turns, zooms |
| Click a part | A graph goes on that part alone; again, on all of it |
| Play | Runs the things that move. Off to start, on when a moving node is picked |

## Code

A disc material has a **Code** pane, a tab behind the Preview: each pass's vertex and pixel programs as the
renderer is given them. **Override** opens a pass's linked WGSL to edit. It is
checked, pushed to the paired game (`shader.push`) and taken away again
(`shader.revert`).

## States

| State | Shows |
|---|---|
| New | The seven starts as pictures: metal, glass, shield, hologram, water, skin, glow strip, and Empty |
| Building it | The preview keeps the last one, with a thin bar under its title |
| Something is missing | The node's edge is red with what to do beside it. The model and the game keep the last one that worked, and the facts line says how old it is |
| Two kinds that can't join | The line turns red under the pointer and the status bar says why |
| At a limit | Add is grey: "A material holds 8 pictures" |
| A disc material with a part nobody knows | **Not known**, folded, lists it by its number, and what did not read, and why |

| Limit | Most |
|---|---|
| Nodes | 256, `MAX_NODES` |
| Pictures | 8, `MAX_TEXTURES` |
| Values | 128, `MAX_VALUES` |
| Curves | 8, `MAX_FUNCTIONS` |

## Calls

`shader.code`, `shader.set`, `shader.preview`, `shader.push`, `shader.revert`,
`shader.override`, `tag.data`, `tag.set`, `function.read`, `function.set`.
