# Tags

Status: Built. The tag document: a form with one value column, its search, its
bytes, the panes beside it, and its **Drive**, **Fire** and **Damage** in the
running game.
Code: `crates/apps/studio/src/ui/screens/tag/`, `crates/apps/studio/src/play/try_it.rs`, `crates/apps/studio/src/play/try_it/place.rs`, `crates/tools/try-range/src/lib.rs`, `crates/apps/studio/src/api/try_it.rs`, `crates/apps/studio/src/ui/screens/library.rs`, `crates/apps/studio/src/ui/tags.rs`, `crates/apps/studio/src/ui/tag_preview.rs`, `crates/apps/studio/src/ui/kit/form/sheet.rs`, `crates/apps/studio/src/app/tag_view.rs`.
Switch: none.

```text
 Vehicle > warthog > Seats > 0 warthog_d     Edits apply to [Only coagulation] [Find a field] [Form|Vehicle|Bytes] […]
 | Object
 |  Bounding radius      [2.40                world units]
 |  Acceleration scale   [1.20                           ]  was 1.00
 |  Model                [warthog             open find x]
 | Seats 8                                                       [+] […]
 | 0 warthog_d   Driver    | Label           [warthog_d              ]
 | 1 warthog_p   Passenger | Camera tracks   0  driver           [+] […]
```

The fields and lists are the kit's [tag forms](../component-kit.md#tag-forms).
What each field type edits is in [tag-fields.md](../tag-fields.md).

## The bar

| Part | Click | Else |
|---|---|---|
| A step of the path | Follows the link. The kind and tag name lead to the selected entry or field. The last step is plain | Right click: its siblings |
| Edits apply to | **Only here**, **Everywhere on this map** or **In every map**, with all that uses the tag ([click-to-edit.md](../click-to-edit.md#only-here-everywhere-on-this-map-in-every-map)) | ⌥⌘E. The closed choice shows the level when it fits, otherwise **This map** |
| Find a field | Results at the left of the form, including flag names | ⌘F. Up and Down walk them and the form follows |
| Form, Bytes | The same field in the other view | ⌘⇧B |
| Vehicle, Biped, Weapon | Open its model from the whole-tag menu | These three open on Form. A narrow view switch also lists their editors |
| Wave, Lips, Music, Lines, Structure | The sound, loop, dialogue or level structure in the same document | The view switch folds to a menu when space runs short |
| … | Unsaved count, Changes, Running game, Ask Agent and actions for the whole tag | Copy a reference, open in World, import, export or keep a checkpoint |

The closed choice reads **Every level**, **Only** followed by the level name,
or **Only here**. A long level name contracts to **This map**.
With no level open there is no choice.
**Edits apply to** sets the reach of the next edit. Choose the package
with **Saves to** beside the main **Save**. Back and Forward remember the
view. On desktop the game status opens **Running game → Objects** for
the tag. Back returns to the view you left.

## A field

| Gesture | Does |
|---|---|
| Click its name | Selects the row |
| Hover its name | What it does, its name in the files, its range, and what it is on the disc |
| Right click | Put back, copy, paste, copy to other tags, move it to **Everywhere on this map** or **In every map**, show its bytes, find who else sets it |
| Drag a number | Changes it; ⇧ finer, ⌥ coarser. The game shows it as it moves |
| Click the old value | Puts it back |
| Hover a reference | Its picture, kind and full path, keeping the field on one line |
| Click a reference | Search and preview a candidate. **Use it**, Return or a double click sets it. **Open in tab** leaves the field alone |
| Drop a tag on a reference | Sets it, if the field takes that kind |
| **used by 9** on a name | How many fields use it. The icon beside it lists them, and every other name of the level, to pick, make, rename or merge |
| **Steer in 3D** beside a marker, a camera, a bone or a joint | Places it over the model ([below](#steer-in-3d)) |
| ⌘C, ⌘V on rows | Copies fields by name, so they paste into another tag |

The whole row darkens under the pointer. Values share a column up to
440 points wide. Beside search results the label takes 128 points and
the value up to 300. Beside a short list the entry has its own 112-point
label column. A deeper level takes its rail from the label's side. A number and its unit, a pair of limits or a vector share the column.

The vehicle form leads with type, flags, forward and reverse speed, turn
rate and Seats. Seat rows include their role and the third person camera
and weapon flags when they are set. Each seat starts with its label, entry marker, entry radius,
turn limits and flags. The rest of the definition follows. **Its own fields
first** changes the order of the sections and keeps those controls together.
A scalar at zero shows the start of its bar even
when it has no range.

A block of 2–40 entries at least 720 pt wide shows the entries beside
the fields. Narrower, longer and nested lists use the title's drop-down.
Search by index, name or fact. **Show as a table** adds a filter,
a jump to an index and sortable columns. In either view, add, insert,
copy, paste, duplicate, delete or drag entries. The path keeps the block
and selected entry in sight while the fields scroll.

A blue bar is a change for every level. A gold bar is a change for this level
alone, and the grey words after the field say what it is everywhere else.

### Flags

Flags stand two to a line when the captions fit. The compact view shortens
long vehicle and seat captions. Hover or expand to read the full names.
Both searches use the full names.

Vehicle flags start with six names and each seat with four. Other fields
with more than ten named flags start with eight. Each grid keeps every
named flag that is on or changed, even if it exceeds that count, and fills
the remaining places in definition order. Turning off a visible flag
leaves it in place while the box is closed. **Show all** opens the list in place, with search at the top and
unnamed bits at the end. **Show fewer** closes it. Studio keeps the
open choice for the field name as you move between tags.

**Find a field** matches flag names. Following one of those results
opens that box and shows its matches. The local search accepts words in
any order or a number such as `bit 7`. Return flips the only match or
moves to the first. Escape clears the words, then closes the box.
Arrows move through the shown flags and the fold. The row menu can
turn all bits on or off, copy the whole value or paste it.

## Steer in 3D

A number that is a shape, such as how far a seat looks round, is dragged in the
Preview's Shape view ([field-shapes.md](../field-shapes.md)).

A field that places a camera, a marker, a bone or a joint has **Steer in 3D**
at its right and on its right click. It opens the model with the thing on it
(`ui/screens/tag/steer.rs`, `app/steer.rs`). A thing placed in the level is
steered in the World ([editor-scenario.md](../editor-scenario.md#steer-in-3d)).

```text
 Steer turret
 [From outside|From the marker]                                  [light][fit]
                     the model, and the thing with its rings
                                                             [What it sees  ]
 Drag a ring to turn it          [Back to 0.00, 0.00, 1.00]  [Keep]  [Cancel]
```

| Field | Steers | Shown over |
|---|---|---|
| `translation` of a render model's marker | The marker, on its bone | The render model |
| `camera_marker_name` and `camera_submerged_marker_name` of a vehicle, a character or a seat, and a seat's `seat_marker_name` and `entry_marker_name` | The marker of that name, in the render model | The vehicle or the character |
| `position` of a camera track's point | The point, from the camera marker of the first vehicle or character that uses the track. It moves and tilts only | That vehicle or character |
| `translation` of a render model's or a model's `nodes` | The bone at rest, from the one it hangs from. What hangs from it goes along, and no vertex moves | The model |
| Either `position` of a physics model's ragdoll joint, limited hinge or ball and socket | The joint, on that body. The other body's place moves by as much, so the two stay joined at rest (`app/steer/joint.rs`) | The first model that uses the physics |

| Way | From outside | Through it |
|---|---|---|
| Mouse | A ring turns it, a drag on the thing moves it across the view, a drag beside them looks round, the wheel goes nearer | A drag turns it, the wheel goes ahead |
| Keyboard | Tab to the thing or to a ring's knob, then the arrows, Page Up and Page Down | The arrows, + and -. W A S D fly it, Q and E down and up |
| Controller | Left stick moves it, right stick turns and tilts it, triggers lower and lift it, bumpers lean it, A keeps, B cancels | The same |

⇧ makes the mouse and the keys ten times finer. The corner shows the other
view, and a press changes the two over. Through a camera the picture has the
game's shape, 70 degrees across at 4:3.

Nothing is written while it is steered. Return keeps it in one undo step, and
Escape or Cancel leaves the tag as it was. A marker of the render model is
shared by everything that uses the model, so the change shows on all of them.
A bone is written in every list that has it, as the Rig screen does
(`App::edit_bones`); the picture shows it moved once it is kept.
The order of a camera track's points is not checked here; the
[camera track editor](../camera-tracks.md) says when they are out of order.

A controller works the dialog only while Studio is the window in front and no
game on this machine is being played. In the [browser](../../studio-web/web-editor.md#steer-in-3d), the mouse and keyboard work the same dialog over the model read by the page.

## Library

| Part | Does |
|---|---|
| [Larger pictures](upscale.md) | Check space and time, build a local 2x or 4x pack, stop a build or switch the pack on for the next level |
| Pieces, [Objects](#objects), Tags | Pieces to place, objects and their parts, or individual tags. The art bible's cards and articles are available where installed |
| Whose | The filter chooses all levels, this level, changed or favourites, and the empty search says which: **Search all levels**. Changed is your own: edits not saved and what your packages change. A tag changed by a package that ships with the game has the package's name on its row |
| Click, double click | Selects and shows its card, opens it |
| Drag | To the World, a field, a folder, a package |
| Right click | Open, open in a new tab, what uses it, make a copy, bring into the open level, **Put in** the package, take out as a file, favourite, copy its path. What needs a level that has the tag is off and says so |
| Search | Names and paths; `h1` and `h3` bring those games' tags. A class's name or code (`weapon`, `weap:`) narrows to it |
| Follows | The tag in front. On this level's tags, also the tag of what is picked in the World (`LibraryUi::follow_placed`) |
| Filter | One button at the right of Pieces, Objects and Tags, in the same place for each. In Pieces choose **All levels**, **This level** or a game. In Objects choose **All levels** or **This level**. In Tags also arrange by folder or class, choose origins and levels, or **Go to the open tag**. A Library too narrow for the three names folds them into one choice |
| New tag | In the Tags filter menu. Makes one beside the tag picked. Held, right-clicked, or Down on it, it lists everything else there is to make |

## Beside the form

| Pane | Holds |
|---|---|
| Preview | A model that fills the pane, turned by a drag or a [controller](../component-kit.md#a-controller), a sound, a picture, an effect. **Edit on tracks** opens a sound on the Sound screen. Its tabs depend on the kind: **Look**, **Materials**, **Play**, and **Drive**, **Fire**, **Damage** in the running game. **Show in the game** sends the tag there |
| Curve | The field's plot, editable sets and colour stops. Close returns the space to the other panes |
| Changes | What differs, with the old and the new value, blue for every level and gold for the open one. Click goes to the field, the arrow puts it back. In the filter menu, **Put in** the package saves this tag's changes and no other's (`App::put_in_package`). Right click: the same, **On in** the package that holds it, and **Levels it is for** |
| Used by, Uses | Tags and levels, grouped, with a count on the tab. Double click opens at the field. **Outline in the level** in Used by frames each placement the tag is in ([world.md](world.md#where-a-tag-is-used)) |
| History | Kept points; a click compares, **Put back** restores. Under them the saved changes that touched the tag |

Select the save result in the foot to open Changes. **Last save**
lists the destination, reach and actions for that save. Right-click a
saved row for **Levels it is for** ([Save and live](../tag-fields.md#save-and-live)).

A decal shows its bitmap with its starting opacity and tint. The stage
reports when the bitmap is loading or missing.

The **Backdrop** choice is shared by the offline asset previews. **Grid** is
the default, with blue lines every world unit, stronger lines every ten
units and a soft shadow at the model's foot. **Plain** uses an even dark
background. **Level** is for models and draws the open level behind the object. **Lit from**
offers Studio, Daylight and the open level's spots. Grid and Plain default to
Studio. Level defaults to a light from the level. **Brightness** shows the
metered percentage with **Auto** beside it. Drag or type a value from 25%
to 400% to set it by hand. Press **Auto** to restore metering. The bulb
switches to plain colours. Studio remembers the backdrop, light and
brightness mode.

The preview centres the projected outline and fits it to the picture area.
Drag to orbit around the model and scroll towards the pointer. Resizing the
pane or changing a variant refits the view until you move the camera. Press
**F** or **See it whole** to frame the model again.

Preview starts 316 points tall above Changes. On a vehicle the tabs read **Drive**, **Look**, **Damage**, **Materials**.
On a weapon they read **Fire**, **Look**, **Materials**. In the vehicle's
**Preview settings**, **Fire** leaves the vehicle to try a weapon.
The expanded vehicle strip reads **Drive**, **Fire**, **Damage**, **Look**, **Materials**.
In **Look**, click a vehicle or weapon part to select its posed silhouette.
Hover shows the same silhouette with a thinner stroke. Vehicle seat pins
follow the model markers named by the seats and can be selected in the
picture. **Turret** previews and outlines the chosen region or fitting.
The readout at the foot describes the displayed model.

**Changes** groups edits by tag and shows the scope key below the rows.
A material's values go by the names its form gives them
(`App::shader_words`), as in `tag.changes`. A model's edited meshes have a
row each, with what was done to them; a click goes to Shape.
An unchanged tag shows its name and a zero count. A filter with no matches
offers directions back to **Every change**.

**Preview settings** holds the model's lighting, **See it whole** and
**Show in the game**. Names and controls each share one column. **Parts** sits beside **Variant** when there are
parts to choose. If the materials move, **Time** and the run button appear.
The tag's hover card shows its model and attachments in Studio light with Auto brightness.
[Preview lighting](../level-lights.md#the-light-of-an-objects-picture)

**Levels it is for** gives a saved change to the open level, every level with
the tag, the multiplayer or campaign ones, or those ticked in a list with a
search. Each choice says how many levels take it, and a level that would keep
its own value says why.

**Rename it everywhere**, on a name's right click in the form, lists every
field that changes and what would break before it does anything. A name the
level has already is merged into ([string-ids.md](../string-ids.md)).

## Trying it in the game

**Drive it**, **Try firing…** and **Try it** use **Range** by default.
Choose **Open level** to use the level in the editor. When the launch button
sits over the picture, the choice is in **Range options** at the foot.
Otherwise it sits beside the button. Studio remembers the choice in
`[Studio][TryIt]`. Both use the running game. In the browser the buttons
are off and the pane explains why.

| Tab | Kinds | Try it | While playing |
|---|---|---|---|
| Drive | Vehicle | You sit in the driver's seat | **Upright**, **Ramp**, **Slope**, **Drop**, the seat |
| Fire | Weapon, projectile, effect | You hold it or the first weapon that fires it | Boards 5, 10, 20 and 30 units away, the weapon |
| Damage | Model, vehicle, biped, crate | The object stands in front of you | Shoot it and watch its parts, body and shield. Choose another weapon |

The still keeps its framing during setup. **Cancel** stops setup. The pane
switches to the player's view on a fresh game frame after the player takes
the seat or weapon. A failed start leaves the still, with the whole reason
over its foot (`trial_tools::refusal`), and the button to try again.
An error with no words of its own says that nothing said why and where to
look (`plain::NO_REASON`): the kit never draws a blank one.
A tag of a level that is only looked at is tried too: the button opens that
level, then the tag, and starts there (`Action::TryTag`). A shared cache is
no level, and the pane says to open one that has the tag. Click the game picture for keyboard, mouse and controller input.
**Start over** makes a new subject. Escape or **Get out** ends the trial.
Leaving the pane for 30 frames also ends it.

Damage also works offline. Click a part to show its next damage state,
**Destroy it** to leave nothing or **Mend it** to make it new
([model.damage.hit](../model-tab.md#hitting-it)). Those hits belong to
the still. The game supplies its own damage states during a trial.

In Tag data, **Expand trial** swaps the picture and fields. Resizing keeps
the trial. Drive, Damage and Fire share the vehicle tab. Switching stops
the previous trial first. Fire asks for a weapon of this level and tries it
on foot. The player's hands stay on the wheel while seated.

**While driving** plots the last eight seconds of fresh vehicle speed. The
chart shows km/h, with the exact tick and world units per second in each
sample’s tooltip. The timer follows the game’s tick rate from the first
sample. **Freeze** holds the chart while sampling continues. Pick a point
to inspect it, **Resume** to catch up or **Clear** to discard history.
Changing subject or epoch clears it. The game supplies no per-wheel state,
revs or steering.
Return on the game picture captures input.

### Range

`play/try_it/range.rs` takes a play snapshot with the open level's edits.
A worker builds a private map with the starter template, the subject and
its dependencies, and the weapons available to the picker. A weapon that
cannot be taken whole from the level is left out of the picker's room and
does not stop the subject. Studio starts
that map in place of its own game. The level stays open in the editor.
Ending the trial closes the range game, releases the temporary map and
restores the editor camera. A previous game session ends when the range
starts.

`course.rs` of [try-range](../../../tools/try-range/try-range.md) builds an 80 by 60 floor, ramp, slope, drop, bumps,
wall and targets. The same brushes supply the visible faces and collision.
The slope climbs at 15 degrees to a deck that ends in a 5 unit drop. The
player starts facing the targets. They stand further apart for a vehicle,
so a tank drives between them. There are no AI squads to navigate.
The floor tiles and sky use the grid colours, line spacing and glow from
`app/pose_background.rs`. The game filters the tiles with distance.

**Range options** beside the location picker contains **Ground and Chief
effects**. It starts on and Studio remembers it. The same menu is available
while driving, with a seat picker for vehicles that have multiple seats.
Range effects apply to the next run. Reduced motion keeps the faint
contact glow and omits the spreading rings. The range takes both settings
at launch.

`play/try_it/effects.rs` adds tags to the temporary map alone. The level,
saved edits, packages and exports keep their own materials.

* The grid inherits the floor's physical properties. Its material effects
  add a soft decal and a sequence of widening circles in the grid colour.
  The last fades about a second after contact. Footsteps, body hits and
  shots use free effect slots. Landing and large impact entries have a
  larger circle. The circles cross the lines freely. Their size comes
  from the contact kind. Rolling tyres leave brief marks and skids are
  brighter. Marks depend on the game reporting a contact and following
  the wheel. A stopped wheel gives no continuous contact effect.
* The player's body and first-person arms use private render models.
  Thin highlights pick out texture boundaries on dark plates. Where the
  model's sections are readable, `play/try_it/effects/armour/edges.rs`
  traces their UV seams and sharp folds into the same pictures.
  The visor has a soft reflection. The vehicle and weapon keep their
  materials, even if they share a shader with the player. A damage trial
  of the player's own biped keeps that biped's original body. Use the
  game's vehicle exit control to walk beside the vehicle in the range.

`play/try_it/live.rs` finds each changed field by tag and path in the
range's tag table and translates references for a conditional write.
A field read at creation makes the subject again after 0.4 seconds of
quiet and puts the driver back in. The pane says when a change needs a
restart, including list and resource changes. End the trial and choose
**Try it** again to rebuild the range. The edits stay in the document.

### Open level

`play/try_it/place.rs` lays temporary instances above the open level near
the World camera or a player start. If space or collision is unavailable,
the player uses the ground. **Ramp** and **Slope** are off and **Drop**
lets go from 5 units up. Studio removes the stage and restores the player's
place, weapon, camera and Edit or Play mode. Time passes in the level.

Both places use [the same API](../agent-api/agent-api-pairing.md#trying-a-tag-in-the-game)
and send one call at a time (`play::try_it::Step`). The normal
[subject](../live-editors.md#the-subject) stays out of the way.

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
| A value out of range | It is not taken: a red edge, why under the row, and the range in the tooltip. ⌥Return opens the row's menu, whose first row is **Keep 1.5 anyway** |
| A tag that is gone | The reference is red with its old path. Its search opens on near names |
| A tag from another level | A line over the form: "From zanzibar. Not in coagulation." **Bring it in** |
| Read only | One line explains why. A short layout offers searchable related tags with pictures on hover |
| Recovered draft | A status-bar cell on the open level shows the count and lets you restore the changes or discard the draft |
| Shared data | The question names the field and the other tags. **Edit both** or **Edit all** allows the edit. Opening another tag keeps the edit pending. Cancel, Escape or closing drops it |
| Refused edit | One warning with the reason on hover |
| A list that is full | Add is grey, and its tooltip gives the most the game holds |
| Empty list | "No seats" and **Add** |
| Search finds nothing | "No field with that word", and the same search over every tag |

## Calls

| For | Uses |
|---|---|
| The form | `tag.form`, `tag.data`, `tag.elements`, `tag.set`, `tag.reset`, `tag.choices` |
| Lists | `tag.block.add`, `tag.block.insert`, `tag.block.duplicate`, `tag.block.move`, `tag.block.remove`, `tag.take` |
| One level | `tag.level.choose`, `tag.level.list`, `tag.level.move`, `tag.level.clear` |
| Only here | `tag.own.read`, `tag.own.list`, `tag.own.make`, `tag.own.share` |
| Search | `tag.find`, `tag.search`, `library.list`, `library.object` |
| Names | `string_id.list`, `string_id.uses`, `string_id.rename`, `string_id.merge` |
| The package | `tag.save`, `patches.picker`, `patches.rescope` |
| Beside it | `tag.changes`, `tag.uses`, `tag.refs`, `tag.checkpoint.list`, `tag.checkpoint.restore`, `game.preview` |
| In the game | `preview.try`, `preview.do`, `preview.stop`, `preview.state`, `model.damage.hit` |
| Bytes | `tag.bytes`, `edit.raw.append` |

## Objects

In the Library choose **Objects** and expand **Weapons**, then **Sniper
rifle**. **Weapon** opens the rifle's settings. Its tooltip names the file.
Open a part to see its tags. Private parts omit the object’s name.
A repeated name includes the type of tag or its folder. Search accepts
the display name as well as the tag path. A mounted gun links to a weapon with its own parts.

**Recent** keeps the last five objects opened, newest first. It shows zero before the first one opens. The list
continues with Weapons, Vehicles, Characters, Equipment, Scenery, Lights,
Sounds and Devices.
Object rows use a small model cut-out when available. Parts show their
kind's icon. Hover over the object for its picture, name and levels.
Enter opens it. Drag a placeable object into the level, or right-click
for **Open**, **Place**, **Copy**, **Find uses** and **Add to package**.

Membership follows tag references in the level or across the Library.
The path supplies a fallback name only. Each walk visits a tag once and
stops at another object. Two or more distinct objects using a part put it
in **Shared with others** under each owner. This section starts closed
and gives the number of owners on each row. A common effect and its
pictures stay out of the way without losing the links. **Everything
else** groups the remaining tags by class.

Search opens the branches leading to matches. Clearing the search restores
the folds. The Library and `library.object` read the same parts from the
reference index.

| Kind | Tags that start an object |
|---|---|
| Weapons, Vehicles, Equipment | `weap`, `vehi`, `eqip` |
| Characters | A biped or creature (`bipd`, `crea`). The AI definitions that choose it belong with it |
| Scenery | Scenery and crates (`scen`, `bloc`) |
| Lights, Sounds | Light fixtures (`lifi`) and sound scenery (`ssce`). A light or sound that an object uses is one of its parts |
| Devices | Machines and controls (`mach`, `ctrl`) |
| Levels and skies | A scenario (`scnr`) or sky (`sky`) |
| Menus and HUD | Screens, screen collections, shared UI and HUD globals. A weapon's HUD interface belongs with the weapon |

`app/graph/objects.rs` groups parts by class. Models include collision and
physics. Animations, pictures and materials, shots and damage, effects,
sounds, behaviour and variants, HUD and text, and structure and weather
each have a section. Unclassified dependencies go in **Other parts**.
**Other objects** holds links. The menu acts on the selected tag. **Bring
into** uses the existing copy operation with dependencies.

Three relationships need more than the class of the target.

- **First person** joins the model and animation graph in
  `weap.first_person` to the hands from `matg.player_representations`.
  Multiplayer representations 2 and 3 use weapon entries 0 and 1
  (`app/in_hands.rs`). A representation's hands and body also belong
  to its unit.
- **Behaviour and variants** includes the `char` definitions that point
  back to a character. The model's variant and damage blocks, the
  weapon's HUD and its projectile effects use ordinary outgoing links.
- **All levels** walks each map's own copies before combining results by
  class and path. One weapon in ten maps still counts as one owner.
  Counts use the whole scope before row filters. A repeated link or a
  loop adds no owners.

An explicit name or a level title takes precedence over a leaf name.
A pickup message and a weapon's animation key are unsuitable as names.
A path suffix or class distinguishes objects with the same name.
