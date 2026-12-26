# Tags

Status: Partly built. The preview has no **Drive**, **Fire** or **Damage**:
they need a place in the running game to try a tag in. The tag document: a
form with one value column, its search, its bytes, and the panes beside it.
Code: `crates/apps/studio/src/ui/screens/tag/`, `crates/apps/studio/src/ui/screens/library.rs`, `crates/apps/studio/src/ui/tags.rs`, `crates/apps/studio/src/ui/controls/sheet.rs`, `crates/apps/studio/src/app/tag_view.rs`.
Switch: none.

```text
 Vehicle > warthog > Seats > 0 warthog_d     Edits apply to [Only coagulation] [Find a field] [Form|Bytes]
 | Object
 |  Bounding radius      [2.40                    units]
 |  Acceleration scale   [1.20                         ]  was 1.00
 |  Model                [warthog             open find x]
 | Seats 8                                      add insert copy paste duplicate delete
 |  0 warthog_d                                           Driver, third person
 |  1 warthog_p                                       Passenger, allows weapons
 |  Show all 8                                         [Find in list] [Go to]
 || Camera tracks 1                              add insert copy paste duplicate delete
```

The fields and lists are the kit's [tag forms](../component-kit.md#tag-forms).
What each field type edits is in [tag-fields.md](../tag-fields.md).

## The bar

| Part | Click | Else |
|---|---|---|
| A step of the path | Goes there | Right click: its siblings |
| Edits apply to | **Every level** or **Only** the open one | Gold edge while it is one level |
| Find a field | Results at the left of the form | ⌘F. Up and Down walk them and the form follows |
| Form, Bytes | The same field in the other view | ⌘⇧B |
| Vehicle, Biped, Weapon | Its model and how it is put together, under the same bar | A tag opens on its form. A material, an effect or a sky opens on this view |

With no level open there is no choice and the bar says **Every level**.

## A field

| Gesture | Does |
|---|---|
| Click its name | Selects the row |
| Hover its name | What it does, its name in the files, its range, and what it is on the disc |
| Right click | Put back, copy, paste, copy to other tags, make it every level's, show its bytes, find who else sets it |
| Drag a number | Changes it; ⇧ finer, ⌥ coarser. The game shows it as it moves |
| Click the old value | Puts it back |
| Drop a tag on a reference | Sets it, if the field takes that kind |
| ⌘C, ⌘V on rows | Copies fields by name, so they paste into another tag |

The value column never moves. A deeper level takes its rail from the label's
side. A number with two ends, a vector or an angle pair shares the column.

A blue bar is a change for every level. A gold bar is a change for this level
alone, and the grey words after the field say what it is everywhere else.

## Library

| Part | Does |
|---|---|
| Pieces, Tags | Things to place, or every tag by folder |
| All levels | All levels, this level, changed, favourites. Changed is your own: edits not saved and what your packages change. A tag changed by a package that ships with the game has the package's name on its row |
| Click, double click | Selects and shows its card, opens it |
| Drag | To the World, a field, a folder, a package |
| Right click | Open, open in a new tab, what uses it, make a copy, bring into the open level, take out as a file, favourite, copy its path. What needs a level that has the tag is off and says so |
| Search | Names and paths; `h1` and `h3` bring those games' tags |

## Beside the form

| Pane | Holds |
|---|---|
| Preview | A model turned by a drag, a sound, a picture, an effect. Its tabs depend on the kind: **Look**, **Materials**, **Play**, and **Drive**, **Fire**, **Damage** in the running game. **Show in the game** sends the tag there |
| Changes | What differs, with the old and the new value, blue for every level and gold for the open one. Click goes to the field, the arrow puts it back. Right click: the same, and **On in** the package that holds it |
| Used by, Uses | Tags and levels, grouped, with a count on the tab. Double click opens at the field |
| History | Kept points; a click compares, **Put back** restores. Under them the saved changes that touched the tag |

**Turret** and the like stand over the preview when the model takes parts. A
click in the picture drives or fires. Escape gives the pointer back.

## Bytes

Fields at the left, bytes in the middle, what they mean at the right. A click
in either picks the same field in both. Typing overwrites; Tab goes to the
next field. A changed byte has a blue ground, as a number's digits are blue.
**Compare with** takes the disc, the saved tag, a kept point or another tag,
and **Next difference** walks them. Padding is grey. A pointer or a count can
be read and not typed over. How it works: [bytes-lens.md](../bytes-lens.md).

## States

| State | Shows |
|---|---|
| Loading | The tab and the bar at once, then the form. The preview says which part it is loading |
| No preview for this kind | No Preview pane. Changes takes its room |
| A value out of range | A red edge, the range in the tooltip and the status bar. ⌥Return keeps it anyway |
| A tag that is gone | The reference is red with its old path. Its search opens on near names |
| A tag from another level | A line over the form: "From zanzibar. Not in coagulation." **Bring it in** |
| A list that is full | Add is grey, and its tooltip gives the most the game holds |
| Empty list | "No seats" and **Add** |
| Search finds nothing | "No field with that word", and the same search over every tag |

## Calls

| For | Uses |
|---|---|
| The form | `tag.form`, `tag.data`, `tag.elements`, `tag.set`, `tag.reset`, `tag.choices` |
| Lists | `tag.block.add`, `tag.block.insert`, `tag.block.duplicate`, `tag.block.move`, `tag.block.remove`, `tag.take` |
| One level | `tag.level.choose`, `tag.level.list`, `tag.level.move`, `tag.level.clear` |
| Search | `tag.find`, `tag.search`, `library.list` |
| Names | `string_id.list`, `string_id.uses`, `string_id.rename`, `string_id.merge` |
| Beside it | `tag.changes`, `tag.uses`, `tag.refs`, `tag.checkpoint.list`, `tag.checkpoint.restore`, `game.preview` |
| Bytes | `tag.bytes`, `edit.raw.append` |
