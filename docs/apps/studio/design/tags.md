# Tags

Status: Built. The tag document: a form with one value column, its search, its
bytes, the panes beside it, and its **Drive**, **Fire** and **Damage** in the
running game.
Code: `crates/apps/studio/src/ui/screens/tag/`, `crates/apps/studio/src/play/try_it.rs`, `crates/apps/studio/src/play/try_it/stage.rs`, `crates/apps/studio/src/api/try_it.rs`, `crates/apps/studio/src/ui/screens/library.rs`, `crates/apps/studio/src/ui/tags.rs`, `crates/apps/studio/src/ui/tag_preview.rs`, `crates/apps/studio/src/ui/controls/sheet.rs`, `crates/apps/studio/src/app/tag_view.rs`.
Switch: none.

```text
 Vehicle > warthog > Seats > 0 warthog_d     Edits apply to [Everywhere on this map] [Find a field] [Form|Bytes]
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
| Edits apply to | **Only here**, **Everywhere on this map** or **In every map**, with all that uses the tag ([click-to-edit.md](../click-to-edit.md#only-here-everywhere-on-this-map-in-every-map)) | ⌥⌘E. Gold edge while it is not every map |
| Find a field | Results at the left of the form | ⌘F. Up and Down walk them and the form follows |
| Form, Bytes | The same field in the other view | ⌘⇧B |
| Vehicle, Biped, Weapon | Its model and how it is put together, under the same bar | A tag opens on its form. A material, an effect or a sky opens on this view |

With no level open there is no choice and the bar says **In every map**.

## A field

| Gesture | Does |
|---|---|
| Click its name | Selects the row |
| Hover its name | What it does, its name in the files, its range, and what it is on the disc |
| Right click | Put back, copy, paste, copy to other tags, move it to **Everywhere on this map** or **In every map**, show its bytes, find who else sets it |
| Drag a number | Changes it; ⇧ finer, ⌥ coarser. The game shows it as it moves |
| Click the old value | Puts it back |
| Drop a tag on a reference | Sets it, if the field takes that kind |
| **used by 9** on a name | How many fields use it. The icon beside it lists them, and every other name of the level, to pick, make, rename or merge |
| **Steer in 3D** beside a marker, a camera, a bone or a joint | Places it over the model ([below](#steer-in-3d)) |
| ⌘C, ⌘V on rows | Copies fields by name, so they paste into another tag |

The value column never moves. A deeper level takes its rail from the label's
side. A number with two ends, a vector or an angle pair shares the column.

A blue bar is a change for every level. A gold bar is a change for this level
alone, and the grey words after the field say what it is everywhere else.

## Steer in 3D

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
| Pieces, Tags, Art | Things to place, the Library's tags, or the art bible's cards and articles where there are some |
| All levels | All levels, this level, changed, favourites. Changed is your own: edits not saved and what your packages change. A tag changed by a package that ships with the game has the package's name on its row |
| Click, double click | Selects and shows its card, opens it |
| Drag | To the World, a field, a folder, a package |
| Right click | Open, open in a new tab, what uses it, make a copy, bring into the open level, **Put in** the package, take out as a file, favourite, copy its path. What needs a level that has the tag is off and says so |
| Search | Names and paths; `h1` and `h3` bring those games' tags. A class's name or code (`weapon`, `weap:`) narrows to it |
| Follows | The tag in front. On this level's tags, also the tag of what is picked in the World (`LibraryUi::follow_placed`) |
| Filter | Beside the search, arrange by folder, by class or [by thing](#by-thing). Choose classes, origins and levels or **Go to the open tag** |
| New tag | Makes one beside the tag picked. Held, right-clicked, or Down on it, it lists everything else there is to make |

## Beside the form

| Pane | Holds |
|---|---|
| Preview | A model that fills the pane, turned by a drag or a [controller](../component-kit.md#a-controller), a sound, a picture, an effect. **Edit on tracks** opens a sound on the Sound screen. Its tabs depend on the kind: **Look**, **Materials**, **Play**, and **Drive**, **Fire**, **Damage** in the running game. **Show in the game** sends the tag there |
| Changes | What differs, with the old and the new value, blue for every level and gold for the open one. Click goes to the field, the arrow puts it back. **Put in** the package saves this tag's changes and no other's (`App::put_in_package`). Right click: the same, **On in** the package that holds it, and **Levels it is for** |
| Used by, Uses | Tags and levels, grouped, with a count on the tab. Double click opens at the field. **Outline in the level** in Used by frames each placement the tag is in ([world.md](world.md#where-a-tag-is-used)) |
| History | Kept points; a click compares, **Put back** restores. Under them the saved changes that touched the tag |

The **Backdrop** choice is shared by the offline asset previews. **Grid** is
the default, with blue lines every world unit, stronger lines every ten
units and a soft shadow at the model's foot. **Plain** uses an even dark
background. **Level** draws the open level behind the object. **Lit from**
sets the light independently. Studio remembers the choice between sessions.

The preview fits the visible model to the area left by the bars and labels.
Drag to orbit around the model and scroll towards the pointer. Resizing the
pane or changing a variant refits the view until you move the camera. Press
**F** or **See it whole** to frame the model again.

**Turret** and the like stand over the preview when the model takes parts, and
**Lit from** under them: the spot of the open level the model is lit from
([level-lights.md](../level-lights.md#the-light-of-an-objects-picture)). A model
whose materials move has **Run** and the time to drag under that
([level-lights.md](../level-lights.md#what-moves-in-it)). The card
over a tag shows its model in the same light at the same time.

**Levels it is for** gives a saved change to the open level, every level with
the tag, the multiplayer or campaign ones, or those ticked in a list with a
search. Each choice says how many levels take it, and a level that would keep
its own value says why.

**Rename it everywhere**, on a name's right click in the form, lists every
field that changes and what would break before it does anything. A name the
level has already is merged into ([string-ids.md](../string-ids.md)).

## Trying it in the game

**Try it** puts the tag in the open level, in ick's own game, with you beside
it. The pane shows the game's picture. A click in it gives the game the keys,
the mouse and the controller; Escape gives them back.

| Tab | Kinds | Try it | While it is tried |
|---|---|---|---|
| Drive | vehicle | You sit in the driver's seat | **Upright**, **Ramp**, **Slope**, **Drop**, the seat |
| Fire | weapon, projectile, effect | You hold it, or the first weapon that fires it | Boards 5, 10, 20 and 30 units off, the weapon |
| Damage | model, vehicle, biped, crate | One stands before you | The weapon |

With no game running, a try starts one at rest and begins as soon as the
level is there: `Starting the game to drive this`, with **Cancel**.

The live test uses the paired game's level. It lays temporary collision
instances for the floor, ramp, slope and deck above the level where there
is room. The offline backdrop choice applies to the picture before the
live test. A separate range needs a temporary game session with the edited
tag and its dependencies remapped into the new map, and a grid material
the game's world renderer can draw.

**Start over** makes a new one at the start. **Stop** puts everything back.

Damage starts with ick's own picture and a list of the parts: a click on a
part hurts it until its next state shows, **Destroy it** leaves nothing, and
**Mend it** makes it new
([model.damage.hit](../model-tab.md#hitting-it)). It needs no game.

```text
 y                 +-----+          a ramp at 30 degrees, open at its end
 |    start        |ramp>|
 +--x  o>    | |  | |    | |        boards, when something is fired
             +---------+-------+
             | slope > | deck  |    15 degrees up to a drop of 4 units
             +---------+-------+
```

| Question | Answer |
|---|---|
| Where | On live instances (`world.instance.set`) in clear air over the level, near where the World looks, else over a player start. The [content stage](../content-stage.md) is another map: it has not the edited tag, and loading it would drop the level |
| No room, or a game whose instances hold nothing up | On the ground where the World looks. **Ramp** and **Slope** are off, and **Drop** lets go from 5 units up |
| An edit | Reaches the thing as it is typed. A field read only when an object is made makes it again where it is, 0.4 s after the last key, and you get back in |
| What comes back at the end | The player's place, what they held, Edit or Play, the World's camera and its picture. What was made is deleted |
| What does not | The level's own time: while a tag is tried the simulation runs, so its actors and vehicles carry on. The tag's edits stay |
| What ends it | **Stop**, another page or tab for half a second, **Edit**, or the level loading again |
| The [subject](../live-editors.md#the-subject) | Does not stand meanwhile |

One call is out at a time (`play::try_it::Step`), in the order it lists.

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
| Search | `tag.find`, `tag.search`, `library.list`, `library.thing` |
| Names | `string_id.list`, `string_id.uses`, `string_id.rename`, `string_id.merge` |
| The package | `tag.save`, `patches.picker`, `patches.rescope` |
| Beside it | `tag.changes`, `tag.uses`, `tag.refs`, `tag.checkpoint.list`, `tag.checkpoint.restore`, `game.preview` |
| In the game | `preview.try`, `preview.do`, `preview.stop`, `preview.state`, `model.damage.hit` |
| Bytes | `tag.bytes`, `edit.raw.append` |

## By thing

In the Library choose **By thing** and open **Weapons**, then **Sniper
rifle**. Its row opens the weapon and shows its picture on hover. The
first child is the weapon tag. Open a part to see its tags. A mounted gun
is a link to a weapon with its own parts.

Membership follows tag references in the level or across the Library.
The path supplies a fallback name only. Each walk visits a tag once and
stops at another thing. Two or more distinct things using a part put it
in **Shared with others** under each owner. This section starts closed
and gives the number of owners on each row. A common effect and its
pictures stay out of the way without losing the links. **Everything
else** groups the remaining tags by class.

Filters keep the parents of matching tags. Search puts matching things
before individual tags. **Go to the open tag** prefers the thing itself
over a link to it. The Library and the agent read the same parts from
the reference index.

| Kind | Tags that start a thing |
|---|---|
| Weapons, Vehicles, Equipment | `weap`, `vehi`, `eqip` |
| Characters | A biped or creature (`bipd`, `crea`). The AI definitions that choose it belong with it |
| Scenery and machines | Scenery, crates, machines, controls, light fixtures and sound scenery |
| Levels and skies | A scenario (`scnr`) or sky (`sky`) |
| Menus and HUD | Screens, screen collections, shared UI and HUD globals. A weapon's HUD interface belongs with the weapon |

`app/graph/things.rs` groups parts by class. Models include collision and
physics. Animations, pictures and materials, shots and damage, effects,
sounds, behaviour and variants, HUD and text, and structure and weather
each have a section. Unclassified dependencies go in **Other parts**.
**Other things** holds links. The menu acts on the selected tag. **Bring
into** uses the existing copy operation with dependencies.

Three relationships need more than the class of the target.

- **In your hands** joins the model and animation graph in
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
A path suffix or class distinguishes things with the same name.
