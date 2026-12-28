# Fog and mist

Status: Partly built. The tool, its calls, the document, Studio's picture and the package build are in. A native game draws no volumes on a map of the disc: the boot does not hand its packages' fog over ([mist.md](../../../engine/native-render/post/mist.md#from-the-fog-document)). None of it has been seen in a running game.
Code: Studio `crates/apps/studio/src/app/level_fog.rs`, `app/mist_places.rs`, `app/day_rows.rs`, `app/fog_shore.rs`, `viewport/fog_tool.rs`, `viewport/mist_tool.rs`, `ui/screens/world/fog.rs`, `ui/screens/world/fog/places.rs`, `ui/screens/world/day.rs`, `ui/kit/haze.rs`, `api/fog.rs`; the document `crates/formats/content/src/fog_doc.rs`; the build `crates/tools/workspace/src/fog_item.rs`; the sums and the presets `crates/tools/sky-edit/src/air.rs`, `mist.rs`, `fogs.rs`; the picture `crates/tools/level-picture/src/air.rs` and `mist.wgsl`.
Switch: none.

**Fog** in the World's strip (M) sets how thick the air of a level is, and lays
mist on its ground. It shows no control that the chosen lighting ignores.
The status line names the picked mist and its scope. The picture reports
hidden mist, including ground mist hidden while shaping a local patch.

```text
 [To start from v] | You see [  62 units ] | [Mist]
 +----------------------------------------------+  +--------------------------+
 |                                              |  | v Ready-made             |
 |            ___---- the ring ----___          |  |   [pic] [pic] [pic]      |
 |        .--'    You see 62 units    '--.      |  | v The air                |
 |       (              ^                 )     |  |   how thick |   __:o--   |
 |        '--.          | the arrow    .--'     |  |             |_o/  :      |
 |     ~~~~~~ '--  [ ] Ceiling 3.20             |  |   colours   |##o####o#  |
 |      the line where its top meets the ground |  | v Mist  2              + |
 +----------------------------------------------+  |   [#] Over the level  eye|
 | > key  06:30  |0 . . 6 . . 12 . . 18 . . 24| |  |   [#] Over the pit    eye|
 |  Air          |------o--------o------------| |  | v Over the pit           |
 |  Over the pit |---o-----o------------------| |  | v Torn and moving        |
 +----------------------------------------------+  | v Light in it            |
                                                   +--------------------------+
```

The mists are rows under **Fog and mist** in the Level pane too, each with its
colour. A press on one takes the tool with that mist picked.

## Where it is kept

| Level | Its air | Its mist |
|---|---|---|
| of the disc | the [fog document](../../../tools/scenario-edit/fog-document.md) of a package | the same |
| made here | its sky document's fog, with keys over the day | `sources/<map>/fog.toml` in its own package, with keys, [built into the map](../../../tools/scenario-edit/fog-document.md#on-a-map-made-here) |
| in the browser | its sky document's fog, once it has a sky of its own | the fog document `h2studio` saves, in Unsorted |

A level that was never changed has its own tags' air, and the tool shows that:
the first change makes a document from it. **As it came** takes the air out of
the document again. With a file or a map package of its own a level has no fog
document, and the tool is off with the reason. The mist of a map made here is
written half a second after its last change, as its sky is
(**Test** `the_mist_of_a_map_made_here_is_written_as_it_goes_and_a_preset_is_one_step`),
and the pane says so while its built map has another.

The browser writes mist half a second after its last change, and lays it over
the level again when that opens (`keep_mist` and `lay_kept_mist` in
`app/environment/level_docs.rs`, **Test**
`the_mist_a_page_keeps_is_the_level_s_fog_document_in_unsorted`). A document
that does not open is left as it is: the Log says why, and the mist is off.

The Sky pane has no fog of its own. Its **Fog** band says how far one sees,
lists a sky's fogs with an eye each, and opens this tool.

## The air

One or two fogs by distance. Each hides nothing up to where it starts, and as
much as it ever does from where it is full. The second lies over the first:
with `a` and `b` how much each hides, both hide `1 - (1 - a)(1 - b)`, as the
game puts a sky tag's `fog_a` and `fog_b` together
(**Test** `two_ramps_lie_over_each_other_as_the_game_has_them`).

| Part | Does |
|---|---|
| The curve | how much is hidden, by distance, over the colour it is hidden in. A handle at the foot is where a fog starts. One on the curve is where it is full: along for the distance, up and down for how much it hides |
| Its dashed line, "you see 62" | the same distance as **You see**. A drag takes the whole curve with it |
| The pointer on it | a faint ring in the picture, as far off as the pointer is along the curve |
| Its colours | a stop for each fog, where it is full. A second stop is a second fog, and one taken out is a fog less. A third is not taken |
| **You see**, in the air band's menu | the distance at which nine tenths is hidden, or where the fog is full when it never hides so much. Setting it scales every distance |
| The numbers | **Starts, full** shows both distances side by side for fixed fog. The air band's menu has the second fog's numbers when there are two. On a map made here each field has a key for the hour, as the Sky tool's do |
| Takes the light | how much of the light that falls on it the air gives back, of what its colours do: 1 is all of it, 0 is black. One number for both fogs. A map made here has it in its sky, with keys (`sky_edit::Fog::takes`); another level's is in its fog document (`LevelAir::takes`, **Test** `the_air_gives_back_less_light_and_keeps_its_colour`). The lamp on the band has the picture without that light while it is held down |

Colours are shown as a screen has them, and end at white: the game has no fog
brighter than that. There is no colour by height, since the game has none.

## Mist

Everything lower than one height is in it, over the whole level.

| Number | Is |
|---|---|
| Colour | what one sees in it |
| Ceiling | its height. The arrow in the picture |
| See in it | how far, for one who stands in it |
| Amount, in the Ground mist band's menu | 0 is none of it, 1 all of it. A volume's own |
| Thins upwards | how far under its ceiling it is whole. More is a softer top |
| Hides | the most it hides. Retail's own |
| Sheets | torn sheets that drift by, with the look of a drifting fog the level came with. Off with none |

## Mist in one place

```text
 [To start from v] | Air Box Round Draw Hollow | Thicken Thin  Size [1.5] | You see [ 62 ] | [Mist] | [As in game] [Without fog]

              o   ^ ceiling                      Mist  3                               +
            #-----#-----#    # shapes it         [#] Over the pit    box, 4.4 by 5.1 (eye)
            : ......... :    . the soft edge         Keep dry        keeps out, 3 by 2 (eye)
            # : moves : #    o turns it          [#] Ground mist    whole level     (eye)
            : ...===> . :    => its drift        ------------------------------------------
            #-----#-----#                        the bands of the picked one
                  v floor
```

The list's **+** has the whole level, a box, a round, an outline and a hollow:
the first lays mist, the others take their tool in hand.

A row drags up or down to another place in the list (`App::mist_to`, **Test**
`the_list_has_the_order_it_is_given`). The order is the list's alone: mists
that meet add up, whichever is higher.

Picking mist in one place brings its list and inspector to the top of the
Fog pane. **Show the air**, in the Mist band's menu, also shows the air and
ready-made presets. The picked mist's band menu holds its name, shape, ground
attachment, exclusion, patch size and removal. **In a game** says how the
game draws the picked mist, and its heading, pointed at, says what is left out
piece by piece: only what this mist has (`places::left_out`, **Test**
`a_game_leaves_out_what_the_mist_has_and_nothing_else`). While **See in it** is
pointed at, the picture has a ring that wide round the place the pointer last
was on the ground, or round the mist's middle.

The bar's tools, the handles and the numbers are there while the level is lit
as Evolve (`App::mist_off`, **Test**
`mist_in_one_place_has_its_tools_its_row_and_its_numbers`). Under Retail the
list dims the level's placed mists and says why.

| Tool | Key | Makes |
|---|---|---|
| Air | 1 | nothing: the ring and the arrow of the whole level |
| Box | 2 | a box dragged on the ground. Shift keeps it square |
| Round | 3 | a round dragged from one side to the other. Shift keeps it a circle |
| Draw | 4 | an outline, pressed corner by corner. Return, a double click or the first corner closes it |
| Hollow | 5 | mist that fills the low place that is pressed, up to where it would run over |
| Thicken | B | paint on the picked mist, or new mist on the ground with none picked |
| Thin | Shift B | the picked mist painted away. With none picked, a place that keeps mist out |

New mist lies from the lowest ground in its shape and is 1 unit high. It looks
as the level's mist does, where there is one. A hollow needs higher ground all
round it, and a hilltop is refused.

| Handle | Drag |
|---|---|
| Inside it | moves it along the ground |
| A corner, or the middle of a side | shapes it. A double click on a side of an outline adds a corner |
| The knob | turns it. Shift goes by 15 degrees |
| The dashed line inside its sides | its soft edge |
| The arrow up, the arrow down | its ceiling, its floor. Option and the arrow up is its floor too |
| The gold arrow | its [drift](#handles-in-the-picture), where it has patches |

| Key over the level | Does |
|---|---|
| `,` `.` | the hour back and on by a quarter |
| `[` `]` | a smaller brush, a larger one |
| Up, Down | the ceiling by 0.05, with Shift by 0.5 |
| K | keys what changed of it since it was picked, or since the last key, at this hour. **Key all of it** in a row's menu keys the rest (**Test** `a_key_on_the_whole_level_s_mist_is_for_what_changed`) |
| H | hides every other mist, then shows them |
| G | [As in game](#in-the-picture), on and off |
| Shift G | [Without fog](#in-the-picture), on and off |
| F | frames it |
| Backspace | takes the picked corner out, or the mist |
| Cmd C, V, D | copy, paste where the pointer is, another beside it |
| Escape | lets go of one thing at a time: the drag, the outline, the brush, the picked mist, the tool |

One drag or one stroke is one step of Undo (**Test**
`a_drag_is_one_step_and_is_made_from_what_was_taken`,
`a_stroke_is_mist_on_the_ground_and_one_step`), and so is a drag of keys of the
air and of a mist together
(`a_drag_of_keys_of_the_air_and_of_the_mist_is_one_step`). Undo and Redo take the
air and the mist in the order they were changed
([Undo](../environment-state.md#undo)). Mist is copied as text, so it
pastes in another level too.

| Number | Is |
|---|---|
| Lies on the ground | it goes up and down with the ground, and its floor and ceiling are over it. Else they are heights of the world |
| Is clear of mist | it is no mist: it keeps the others out, as of a room |
| Floor, Ceiling | where it begins and ends |
| Thins upwards | how far under its ceiling it is whole |
| Soft edge | how far inside its sides it comes in. Paint has its own |
| Colour, See in it, Amount | as of the level's mist |

What only a volume shows is in bands of its own, for the mist over the whole
level as well:

| Band | Holds |
|---|---|
| Torn and moving | Patches: how torn it is. With any, **Drift**: with the wind, or its own way. With the wind it has the way of the sky's wind and **How much** of its speed; its own way has a speed and a direction, and dragging the gold arrow gives it one. Patch size is in the mist's band menu |
| Light in it | how much light it takes, how much brighter it is towards the light, whether the level's shadows show in it, and its own glow. The lamp beside the first has the picture without that light while it is held down (**Test** `a_mist_whose_light_is_held_off_is_dark_in_the_picture_alone`) |
| | Mist takes the wind as it blows at noon, without gusts. The document keeps the share (`Drift::wind`) and the way and speed that come of it, so a game reads those alone; changing the wind changes both in one step (**Test** `mist_with_the_wind_goes_along_when_the_wind_is_changed_and_that_is_one_step`). A level with no sky of its own has no wind |
| Painted | what the brush did, seen from above in the mist's colour. **Fill** makes all of it as thick as its thickest. **Clear** takes the paint off: a shape is whole again, and mist that is all paint is empty |

A level holds 32 (`MAX_PLACES`). A row's menu also lays one over the whole
level, where that has no mist yet.

## By the hour

A map made here has keys on every number of its air. Mist can have keys on its
height, its colour, how far one sees and how much of it there is
(`ui/screens/world/keyed.rs`). A volume goes by them. The game's own tags hold
one hour, so while they are what is drawn the picture and the pane have the
mist as it is at that hour, without the keys: the hour there is most of it, or
the one a map made here is built at (`App::mist_hour`, **Test**
`mist_with_keys_is_shown_and_changed_at_the_hour_the_game_has_it`).

**The day** is the pane under the picture (`ui/screens/world/day.rs`,
`app/day_rows.rs`). It has a row for the air and one for each mist, from
midnight to midnight, in the colours they have then. The
[Skybox](skybox.md#the-day) and the World's Sky tool have the same pane with
the sky's rows first.

| In the pane | Does |
|---|---|
| The play button, or Space | lets the day run, or stand still |
| The key button, or K | keys all of the picked row at this hour |
| The layers button | adds the sky's rows: the horizon, what is in it, its light and its weather |
| The arrow before a name | shows a row for each value of it, with that value's keys alone |
| A press or a drag on the ruler | takes the picture to that hour |
| A press on a row's name | picks that mist, or the air |
| A key dragged along | takes all that is keyed there to another hour |
| A key dragged up or down | the row's amount at that hour, or the value of an opened row |
| Delete | takes the picked keys out |

A key of a closed row is of everything in it that has keys at that hour. A key
of a value's row is of that value, and the others keep theirs (**Test**
`a_key_of_one_value_leaves_the_others_where_they_are`). The air of a map of the
disc is the same all day, so its row has colours and no keys. The bar and the
pane say when a running day keeps keys from being changed.

| Preset | Is |
|---|---|
| dawn mist | pale mist in the low places, thickest at 6.5 and gone by 11 |
| marsh | dull green, knee high, with murk behind |
| blizzard | white all round |
| dust | warm air and torn sheets |
| Flood spores | dim yellow, in patches at the floor |
| deep blue | blue air with a second fog far off |

A preset is a picture of itself over a small invented valley
(`sky_edit::fogs::picture`). A press gives the level its air and its mist, on
the ground players start on, as one step of Undo.

## Handles in the picture

| Handle | Drag |
|---|---|
| The ring round the eye, held straight ahead | nearer or further: how far one sees. It lies on the ground the camera looks at |
| The arrow before the eye, on a square at the mist's height | up or down. Its label has the ceiling, and how far over the ground that is |
| The gold arrow | the way the mist drifts, and by its length how fast. It is there while the mist has patches, which are what shows a drift |

A drag is one step of Undo (**Test** `the_handles_move_the_sight_and_the_mist`).
Escape lets go of a handle, then puts the tool away. The ring and the first
arrow stand down while another tool of the bar is in hand or a placed mist is
picked, which has [handles of its own](#mist-in-one-place).

A blue line in the picture is where the top of the mist in hand meets the
level (`app/fog_shore.rs`, `content::fog_doc::Floors::crossings`). What is
lower is in it. The line is no handle.

The picture has a ready-made fog while the pointer is on its card: its air, and
its mist in place of the level's own (`App::level_haze`). The document stays as
it is until the card is pressed.

## In the picture

`App::level_haze` is what Studio's picture draws (**Test**
`the_picture_has_the_mist_as_a_plane_under_retail_and_as_volumes_under_evolve`).
The World's own view, Studio's pictures of a level (`level.air`,
[level-view.md](../level-view.md)) and the browser all have it. A level that
has its own air draws that itself, and only the mist is added.

| Lighting | The air | Mist |
|---|---|---|
| Retail | the two fogs by the view's depth (`level_picture::air`) | the whole level's, by its sum along the way to each pixel (`Plane::veil`) |
| Evolve | the same | every mist as a volume, by [the game's own pass](../../../engine/native-render/post/mist.md) (`level_picture::mist`) |

Two buttons of the bar have the picture leave fog out, one or the other, while
the Fog tool is in hand (`App::fog_view`). The document keeps all of it.

| Button | The picture then has |
|---|---|
| **As in game**, on a level of the disc under Evolve in a native game | the whole level's mist, flat, at the hour its tags hold, and no mist in one place (**Test** `as_in_game_leaves_out_the_volumes_a_map_of_the_disc_has_none_of`) |
| **As in game**, on a map made here with mist changed since its last build | the mist it was built with |
| **Without fog** | clear air and no mist (**Test** `without_fog_the_picture_is_clear_and_the_level_keeps_its_own`) |

**As in game** is off with the reason where the picture is the game's already.

Under Retail mist is close to what the game draws of a plane, and not the
same: the game multiplies a ramp by distance with one by depth. Under Evolve
the level's lamps light the mist in the game and not in Studio's picture. The
browser's has no shadows in it either: its light is the hour's.

## In a game

| Control | Retail | Evolve | Kept in |
|---|---|---|---|
| The air's two fogs: distances, colours, how much they hide | `sky ` `fog_a`, `fog_b` | the same | tags |
| The air: how much light it takes | in the colours of `fog_a`, `fog_b` | the same | document |
| Mist: height, colour, how far one sees, how it thins | a `fog ` tag on a plane of each BSP | the volume, which stands in for that plane | tags and document |
| Mist: the most it hides | the `fog ` tag | not read by the volume | tags |
| Mist: sheets | `patchy_fog` with one of the level's `fpch` | not read by the volume | tags |
| Mist: how much, by the hour | the one hour | the volume | document |
| Mist: glow, how it takes the light, shadows in it, patches, drift | none | the volume | document |
| Air: shafts | none | the volume | document |
| Mist in one place: box, round, outline, painted, on the ground | none | the volume | document |

A colour over white, which glow needs, is in no fog tag. A `fog ` plane has no
sides and covers all lower ground. Drifting sheets need a `fpch` tag, which
only some levels have.

Under Retail the pane, the bar and the calls offer the Retail rows alone and
say why the others are off (`App::volumes_off`, **Test**
`what_only_volumes_show_is_offered_where_they_are_drawn`). The document keeps
all of it under either.

On a map of the disc a native game draws no volumes yet. There the whole
level's mist is its flat plane under Evolve too, and a placed mist is not in
the game at all. The pane, each row of the list and `fog.state` say so, and the
tools stay in hand (`App::game_skips_volumes`, **Test**
`a_map_of_the_disc_is_told_that_its_game_draws_no_volumes`). One constant,
`GAME_SKIPS_THE_DISCS`, takes all of that away when the boot makes its call.

`level-mist` turns the document into the renderer's volumes, for the game and
for Studio's picture alike ([mist.md](../../../engine/native-render/post/mist.md#from-the-fog-document)).

A soft particle effect placed for the author would be another way to have
mist in one place under Retail. Nothing here makes one, and it is not verified
that a level takes one.

## Calls

| Call | Does |
|---|---|
| `fog.state` | the air, whose it is, how far one sees; the mist, and the mist in one place; what sheets can look like; why any of them cannot be changed |
| `fog.preset {name}` | a preset's air and mist |
| `fog.air {near?, beyond?, sight?, as_it_came?}` | changes the fogs, scales them to a distance, or gives the level its own again |
| `fog.mist {height?, colour?, sight?, amount?, at?, hidden?, deep?, thickest?, sheets?, body?, off?}` | lays mist, changes it, or takes it away. With `at` a value is a key at that hour |
| `fog.place {name, shape?, floor?, ceiling?, …, keeps_out?, rename?, off?}` | puts mist in one place, changes it, or takes it away |
| `fog.fill {at, near?}` | fills a low place |
| `fog.brush {dabs, size?, name?, thin?, near?}` | paints mist, or paints it away |
| `fog.order {name, row}` | puts a mist at another place in the list |
| `fog.view {view?, way?}` | sets how much fog the picture has (`all`, `game` or `off`) or which toolbar action is in hand (`air`, `box`, `round`, `draw` or `hollow`) |

Each is one step of Undo (`doc.undo`; `level_sky.undo` for the air of a map
made here by itself), but for `fog.view`, which changes no document. With the
Fog tool in hand `doc.undo` takes the air and the mist in the order they were
changed ([Undo](../environment-state.md#undo)).

## Not built

- `starter_map::sky::dress` and `starter_map::fog` build one hour of the air
  and of the mist. Only the volumes go by keys.

## Not verified

- Any of it in a running game, or the World's view on a level of the disc.
- Sheets on a level that has a `fpch`.
