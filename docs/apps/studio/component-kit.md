# Studio component kit

Status: Planned. Every control in Studio comes from one kit, and this page is
what each part does under the pointer, the keyboard and a drag.
Code: `crates/apps/studio/src/ui/controls.rs`, `crates/apps/studio/src/theme.rs`.
Switch: none.

| Guide | Covers |
|---|---|
| [Interaction](design-interaction.md) | Menus, popups, words and motion |
| [Design standards](design-standards.md) | Pane layout and colour |
| [Tag fields](tag-fields.md) | What each field type edits |

## Rules for every part

- A screen never draws a control itself. It asks the kit for one. Only the
  3D picture's own overlays draw outside it.
- Every part has the same eight states: rest, hover, pressed, focused,
  selected, changed, disabled and busy. The Kit page shows them all.
- Every part answers the pointer and the keyboard, and does the same thing
  for both.
- Every part has a tooltip. The kit refuses one without a name, so a missing
  tooltip fails a test.
- One gesture is one undo step: a whole drag, a whole stroke, one typed value.

## Sizes

| Part | Points |
|---|---|
| Text | 12 |
| List and tree row | 18 high, 15 indent a level |
| Property row | 23, with an 18 high field |
| Tag form row | 26, with a 22 high field |
| Flag row | 20, and the whole row takes the click |
| Tag reference | 42, with a 52 wide picture |
| Pane title, document tab | 21, 20 |
| Tool button | 22 square, 16 icon |
| Smallest click target | 18 high and as wide as its row or column |
| Gap between panes | 6 |

## Pointer

| Gesture | Does |
|---|---|
| Hover | Shows the hover face at once and the tooltip after 400 ms. The next tooltip in the same group shows at once |
| Click | Selects, and gives that pane the keyboard |
| Double click | Opens the thing: a tag in a tab, a name for renaming, a group for editing inside it |
| Right click | Selects what is under the pointer if it was not selected, then opens its menu |
| Shift click, ⌘ click | Extends the selection, adds or removes one |
| Drag on empty space | Draws a selection box in lists, tables, timelines and the World |
| Drag past 3 points | Starts a drag. Less than that is still a click |
| Middle drag, wheel | Pans, zooms on the pointer. The wheel never changes a value |
| Escape during a drag | Puts everything back |

The pointer's shape says what a press would do: arrow, hand, text, move,
resize, scrub, brush or not allowed.

## Drag and drop

Anything with a name can be dragged from any list, tree, picker, tab or tag
reference. What is dragged follows the pointer as a small card: picture, name
and, for several things, a count.

| While dragging | What shows |
|---|---|
| Over a place that takes it | That place gets a blue outline, and one line beside the card says what a drop does, such as `Place here` or `Use as model` |
| Over a place that can't | The not-allowed pointer and the reason |
| Between rows | A 2 point line where it lands |
| Near an edge of a list | The list scrolls |
| Held 600 ms over a closed group or a tab | It opens |
| ⌥ held | Copies instead of moving, and the card gets a plus |

| Dragged | Onto the World | Onto a field | Onto a tree or list | Onto the timeline |
|---|---|---|---|---|
| Object tag | Shows the real model under the pointer, resting on the surface, then places it | Fills a reference that takes its kind | Moves it into the group | Adds an actor |
| Material or bitmap | Paints the surface under the pointer, shown before the drop | Fills the reference | Moves it | Nothing, and says so |
| Picture file from the Mac | A decal on that surface | A new bitmap, then the reference | Imports it | A title card |
| Sound | A sound that plays from there | Fills the reference | Moves it | A clip at that time |
| Animation | Plays on the character under the pointer | Fills the reference | Moves it | A clip on that actor |
| Effect | Placed there and played once | Fills the reference | Moves it | A clip at that time |
| Squad or character | Places it, facing the camera | Fills the reference | Joins that squad | Adds an actor |
| Light | Placed there and lit during the drag | Nothing, and says so | Joins that group | A light track |
| Document tab | Splits the view at the side it is dropped on | Nothing, and says so | Nothing, and says so | Nothing, and says so |

## Keyboard

- One pane has the keyboard. Its title is blue, and one part inside it has a
  2 point ring.
- **Tab** and **⇧Tab** move between parts. Arrows move inside one: rows, tabs,
  a grid, the choices of a combo.
- **⌃Tab** moves between open documents. **⌥1** to **⌥9** go to a pane.
- **Space** switches or selects. **Return** opens or commits. **Escape** backs
  out one step: the drag, the edit, the popup, the selection.
- Typing in a list jumps to the name. **F2** renames.
- **The menu key**, or **⇧F10**, opens the right-click menu.
- In the World, a keyboard cursor moves over surfaces with the arrows, and
  Space presses the tool at it, so brushes and placing need no mouse.

### Hold ⌥ for shortcuts

Holding **⌥** alone for 300 ms puts a small label on every control in view that
has a shortcut. Letting go, or pressing anything else, hides them. The labels
come from the shortcut table, so they are right after a key is changed.

## Tooltips

| Line | Holds |
|---|---|
| 1 | The name, in semibold |
| 2 | What it does, in one plain sentence |
| 3 | Its shortcut, its limits and unit, or why it is off |

A tag reference's tooltip adds a picture and the full path. A list row cut
short shows its whole name.

## The parts

| Part | Click | Drag | Keys |
|---|---|---|---|
| Button | Runs on release, if still over it | Off it cancels | Space, Return |
| Tool button with more | Runs. Held 300 ms opens its others | Down into them picks one | Down opens |
| Checkbox and flag row | Anywhere on the row switches it | Down a flag list switches each row passed to the same value | Space; arrows move |
| Combo | Opens with the current choice under the pointer | Straight into the list picks on release | Arrows change, typing jumps |
| Number | Selects the value, ready to type sums such as `12*3` | Sideways scrubs. Shift is ten times, ⌥ a tenth | Up and Down step |
| Vector | As a number | On one axis, or on the label for all | Tab goes x, y, z |
| Colour | Opens the picker beside it | Onto another colour copies it | Return opens; arrows move in it |
| Slider | Jumps there | Follows; double click resets | Arrows, Home, End |
| Tag reference | The picture or name opens the picker; the open icon opens the tag | Out of it carries the tag; onto it sets it | Return opens the picker, ⌘Return opens the tag, Delete clears |
| Property row | On the name selects the row | The changed mark onto another row copies the value | Return edits |
| Section | Anywhere on its bar folds it | Reorders list entries | Left and Right fold |
| Tree and list row | Selects. The triangle only folds | Moves or carries | Arrows, Space, Return, F2 |
| Table | Selects a row; a heading sorts | A heading's edge sizes it; a heading moves it | Arrows by cell |
| Document tab | Shows it; middle click closes | Reorders, or splits the view | ⌃Tab |
| Pane title | Focuses. Double click fills the window and puts it back | Docks at any edge, with the new place shown first | ⌥ and its number |
| Splitter | Double click gives both sides their usual size | Sizes, and catches at usual sizes | Arrows when focused |
| Timeline clip | Selects and moves the playhead's snap to it | The middle moves it, an end trims, the top corner fades | Arrows move a frame, Shift ten |
| Timeline ruler | Moves the playhead | Scrubs the picture and the sound | Space plays, I and O set the range |
| Key or curve point | Selects | Moves; Shift holds one axis | Arrows; K adds a key |
| Brush in the World | One dab | One stroke | `[` and `]` size, ⇧ with them strength |
| Gizmo | Selects its axis | Moves on it; ⌘ snaps | G, R, S, then X, Y, Z and a number |

## Tag forms

- One value column. Every field starts and ends at the same place, 450 wide:
  numbers, choices, references, flags and colours. Units sit after it, in
  grey. Several numbers in one field share its width equally.
- Flags are a bordered list with one flag a row, as Guerilla draws them, with
  the whole row to click. Unnamed bits stay folded at the end.
- A reference shows a picture of the model, bitmap, effect or material, its
  name, its kind and its path.
- A changed field has a blue bar at its left and its old value after it. A
  click on the old value puts it back.

### Picking a tag

The picker opens beside its field and starts in the search box.

- Results show as pictures or as a list, whichever was used last. Models turn
  slowly while pointed at. Sounds play while pointed at. Effects run.
- The kind menu lists only the kinds the field takes. A field that takes
  several starts on the kind it holds.
- **Matches**, **In this level**, **Recent** and **Favourites** are tabs. A tag
  from another map or game says so, and **Use** brings it in with all it needs.
- Pointing at a result shows it in the World at once. Escape puts back what
  was there.
- **None** clears the field. **Open** opens the tag and changes nothing.


### Everywhere, or only in this map

A tag belongs to every map that uses it. With a level open, an edit can also
belong to that level alone.

- The tag's header says which: **Everywhere** or **Only <level>**. It opens on
  the last choice for that level, and the choice is a menu, never a dialog.
- A value set for one level has a gold bar and says what it is everywhere else.
  A blue bar is a change everywhere. Clicking the grey value takes the level's
  own value away again.
- The Tag Explorer has **All tags**, the open level's own tags, and
  **Changed**. A tag with values for this level has a gold dot in all three.
- The row's menu moves one value from the level to everywhere, or back.

## Live previews

A tag's preview is the running game on a small test ground, not a picture. It
follows each edit as it is typed. The preview's tabs depend on the tag.

| Tag | Preview |
|---|---|
| Vehicle | **Drive**: click the picture and you are in it, with the real physics and readouts for speed, gear and wheels. E gets out, Escape gives the keyboard back |
| Biped | **Walk** as it, with its own weapons and speed |
| Weapon | **Fire** at targets at set distances, with damage and spread shown |
| Render model | **Materials**: the model with its textures; point at a part to find its shader. Region and detail choices |
| Model | **Damage**: shoot it, or slide its health down, and watch each part go through its states. Variants side by side |
| Collision and physics models | The shapes over the model, and a drop test |
| Effect, particle | Plays in a loop, at a chosen size and surface |
| Sound | Plays, near and far |
| Animation graph | The creature moves through the graph, the live state lit |


## Checks

- A test counts raw drawing calls outside the kit in each file. The count is
  checked in and may only fall.
- A test walks the Kit page by keyboard and fails on a part that can't be
  reached.
- The Kit page's picture is taken for every state after each change to a part.
