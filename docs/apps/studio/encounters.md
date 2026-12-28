# The Squad tool

Status: Built. No edited level has been played ([Not verified](#not-verified)).
Code: `crates/apps/studio/src/app/encounters.rs` (`App::encounter_apply`), `app/encounters_live.rs` (`Live`), `ui/screens/world/squads/` (`Squads`, `Form`, `List`, `Sheet`), `viewport/encounters.rs` (`overlay`, `input`, `ViewportView::encounter_gizmo`), `api/encounters.rs`; the checks are `scenario_edit::encounters::audit` and `scenario_edit::nav_view` (`reach.rs`). Tests: `ui/screens/world/squads/tests.rs`, `api/tests/encounters_tests.rs`, and the unit tests in those files.
Switch: none.

The World screen's **Squad** tool edits a campaign level's squads, their
members, zones, areas, firing points and orders, checks them against the
level's AI pathfinding, and shows the paired game's actors live. The
document is the scenario session's
([encounters.md](../../tools/scenario-edit/encounters.md)): every
command is one step of the map's undo, and a drag is one step. What
Sapien offers for the same work, from c20, and what is still missing:
[notes/2026-12-07-c20-h2-ai.md](notes/2026-12-07-c20-h2-ai.md).

A member is a starting location of the squad's block, and a firing point
a firing position of its zone's. The socket and the checks use those names.

## How it works

### The tool

Opening Squad selects the previous target or the first visible squad, with
nothing armed: a press picks. Picking
the same row again lets **Follow me** return to its BSP after flying away.
Going to a thing keeps its BSP, and a pick made while the level's collision
is still being read sets the BSP when it is there.
On levels with several BSPs, the Squads list has a column with the BSP
name and marks the current one, and the Level tree says it on hover. Level’s **Only this BSP** also filters the
squads and areas in the tool. The status count follows the current BSP.
Use the World bar to change BSP.

Member numbers match the starts in the picture. The initial order links to
its primary and secondary areas. Editing a shared order affects every squad
that uses it. Secondary areas alone do not cause a retreat.

**Called by** lists spawn actions found in the open events script. **When
they come** shows each trigger, delay and repeat setting. Select a row or choose **Open event** to open that action in Event. An empty cell says nothing about calls from other
scripts or calls the event reader cannot understand.

```text
 [New squad | Member | Firing point] | [move][turn][drop] | snap
 +---------------------------------------+  +-- Squad -----------------+
 | the picture                           |  | Name                     |
 |                                       |  | Who     character, team  |
 |                                       |  | Starts  3    + rows      |
 |                                       |  | Member 2    its values   |
 +-- Squads -----------------------------+  | Orders                   |
 | + delete go | views          [search] |  | When they come           |
 | Squad  Members  Team  Character ...   |  | In a match  gold, red    |
 | Type here to add a squad              |  | [Ask Agent]              |
 +---------------------------------------+  +--------------------------+
```

| Part | Does |
|---|---|
| **New squad**, **Member**, **Firing point** | what a press on the picture puts there, below. One that has nothing to go into is grey and says what to pick. Pressed again, a press only picks |
| **Move**, **Turn** | the handles on the picked member or firing point. Only a member turns |
| **Drop to the ground** | lowers it onto the ground under it. End does the same |
| **In the game** in the list below the picture | reads the running game's AI ([Live AI](#live-ai)). Grey with no paired game |
| The Squad pane | what is picked. A member keeps its squad over it and a firing point its area, and has its own rows in a band under theirs. Pick its squad or area in the list to return to the parent |
| **Character** and weapon fields | Pick from the level’s palette. A direct reference has buttons to open the tag, pick another or clear the assignment. Drop a tag of the same kind from the palette to replace it |
| **Bind to the walkable ground** in **Areas by zone** and **Problems** | Associates each firing point with the piece of ground it stands on |
| The square at the right of a value | filled when the value is not the map's own. A press puts it back. Members and firing points have none: their place in the map moves as others come and go |
| **Fill the area** | adds firing points round an area, by count, room and ground ([below](#on-the-picture)) |
| **Primary areas**, **Secondary areas** | an order's areas. Add picks from every zone's areas, and Delete takes one off |
| **In a match** | the [checks](#checks)' findings about what is picked, four at most, and that a multiplayer level's squads come out only in Firefight |
| **Ask Agent** | under a squad or a member ([assistant.md](assistant.md#ask-agent)), with the chip of its newest [Agent request](assistant.md#agent-requests). It edits that squad only |
| **Squads**, a view | Squads, Areas by zone, Orders, Groups, Problems, or In the game. A row picks, a double click goes there, and a right click has its menu. F2 or **Rename** in the menu edits a squad, group, zone, area or order name. While the level plays, **Take over** makes you one of the squad who is alive ([editor-play.md](editor-play.md#get-in-or-take-over)). A problem goes to its place at once |
| **Squads**, a heading | sorts. A third press gives back the map's order |
| **Squads**, the last line | a name and Return add a squad with nobody in it |
| The status line | what the next press does, how many squads there are, and how many problems. The problems open their view |

A number that is dragged is one step until it is let go, and an ordinary
line of text is taken when it is left. Names in the list and the Squad pane
use Return to keep and Escape to put back. A blank or taken name stays in
the field with the reason beside it. Squads and groups share names for
scripts. A zone, an order and an area each use their own lists of names,
and an area's name is local to its zone. `sheet.rs` draws the fields from
`scenario_edit::encounters::fields`; fields that are seldom needed are
under **More**.

Escape drops a drag, then what is picked, then the tool. Delete takes out
what is picked, and F goes to it.

### On the picture

With the Squad tool in hand (`viewport/encounters.rs`):

| Element | Drawn as |
|---|---|
| Member | The character glyph (people, `#D55E00`) with a line the way it faces. The selected squad's have their numbers over them, the picked one in blue, and the others are faint |
| Firing point | A disc in its area's colour, below |
| Area | The hull of its points, bright when selected, and filled when it belongs to what is picked |
| Selected squad's order | Solid lines to primary areas (**Hold**) and dashed lines to secondary areas (**Fall back**), from the picked start or the centre of the squad |
| Finding with a place | A ring: error red, warning amber, while the findings describe the map as it is, round what the picture has |
| Live actor | A vermilion disc where it stands (outlined white in the selected squad), its behaviour beside it, an amber line to what it is looking at |

What is picked says which areas there are (`shown_areas`), as a campaign
level has a hundred:

| Picked | Areas | Colour |
|---|---|---|
| Nothing | every one | the marker palette, in turn per area |
| A squad or a member | its order's. With no order, those of the zone it starts in | primary blue, secondary gold |
| An order, or a group with one | the order's | the same |
| A zone | the zone's | the palette |
| An area or a firing point | the zone's edges, and that area's points | the palette |

| Press | Does |
|---|---|
| On a member or its number, or a firing point that is shown, within 9 px | picks it, members first |
| A double click inside an area, with nothing armed | picks the area |
| A drag of one, from 4 points on | moves it over the level, as one undo step. Off the level it stays where it was last. Escape puts it back |
| Pick a member | The picture shows its squad, member, character, weapon and facing in degrees. Edit **Faces** to turn just this member |
| On the ground, with **New squad** | a squad with one member there, facing away from the camera, as one undo step. The next press adds to it |
| On the ground, with **Member** | one more in the picked squad |
| On the ground, with **Firing point** | one more point in the picked area |
| The second press of a double click | adds nothing |
| A `char` tag dropped on it | a squad of that character where it is dropped, facing you, and the Squad tool in hand |

With one of the three armed, what is picked says what the next press adds:
a squad or a member, one member; an area or a point, one point. With no visible squad the tool starts at **New squad**
with nothing picked.

A new squad is like the selected one: its character, weapons, team, group
and order. With none selected, or for a dropped character, it is of the
map's first character, or of the one dropped. Its zone is the one with the
nearest firing point in its structure. Where no such zone exists the
squad has no initial zone. See [placement records](bsp-editing.md#which-bsp-a-placement-uses).

A squad says how many of its members come out on normal and on legendary.
One that uses them all goes on to as members are added and taken out. One
that holds some back keeps its number.

**Fill** throws points over a disc round the area's points, keeping
**Apart** from every point in the zone, and adds them as one step. Each
Fill throws again with the next seed.

| Fill, on | Points |
|---|---|
| Walkable ground, or any (`auto`, at first) | walkable ground when the level's pathfinding has floor round the area, else any |
| Walkable ground (`sectors`) | A grid of `spacing / 2` on the floor sectors in the disc (`LevelPathfinding::floor_points`), picked in a seeded order keeping `spacing` (`pick_spaced`). Refused with none |
| Any ground (`ground`) | Scatter's points on the level (`viewport/scatter.rs`) |

### Sectors

A firing position keeps the pathfinding sector it stands on (`+0x14`,
the sector's index in its BSP's data). Studio sets it in the same undo
step as the edit:

| Edit | Sector |
|---|---|
| Place, add, Fill | the sector under the point (`Session::locate_firing_position`), else none (all ones) |
| Move (drag, handles, field, Drop to the ground) | the sector under the new place, else none |
| Bind (a zone in its pane, every zone from **Squads**) | every position's, as one step; positions on no sector keep theirs and are counted |

A point stands on a sector when it lies over the sector's polygon within
0.75 units of its plane (`ON_SECTOR`), a floor before a wall, the zone's
fixed BSP only when set. The surface's facing is set with it.

### Checks

`scenario_edit::encounters::audit`, over the encounters as edited and
the level's pathfinding (the map's, or the built ground's while it is
shown). Made again after each edit (`App::encounter_findings`).

| Code | Severity | Finds |
|---|---|---|
| `no_pathfinding` | error | squads, and no pathfinding sector in the level |
| `squad_bad_index` | error | a squad's zone, order, group or character past its block |
| `spawn_no_character` | error | a spawn whose own and squad's character are none or an empty palette entry |
| `position_off_mesh` | error | a firing position on no sector |
| `position_bad_area` | error | a firing position naming an area its zone lacks |
| `order_bad_area` | error | an order naming a zone or area that is not there |
| `squad_no_spawns` | warning | a squad with no starting locations (`ai_place` places no one) |
| `squad_no_zone`, `squad_no_order` | warning | a squad with spawns and no zone, or no initial order |
| `spawn_off_mesh` | warning | a spawn not in a vehicle and on no sector |
| `position_unbound`, `position_stale_sector` | warning, bindable | a position with no sector, or another sector than the one under it |
| `position_unreachable` | warning | an area of the squad's (its order's primary areas, else its zone's) with positions on sector islands none of its spawns is on |
| `zone_no_areas`, `area_no_positions` | warning | nowhere for an order to send a squad, or to stand |
| `order_no_areas` | warning | an order with no primary areas |
| `area_few_positions` | info | under 3 positions (c20 suggests 10 to 20) |

Islands are sectors joined by pathfinding links. A jump, climb or hoist
hint can join two in the game, and hints are not read
([pathfinding.md](../../formats/tags/pathfinding.md)), so
`position_unreachable` is a warning.

### Live AI

`app/encounters_live.rs`: a thread of its own connects to the paired
game's agent socket and reads `world.ai` and `world.query` (actors, then
players) every 500 ms. Each actor joins its unit's `pos` and its
`focus_object`'s by datum. Six failed reads in a row stop it, with the
error kept. Nothing is written to the game.

## Interfaces

| Method | Params | Answers |
|---|---|---|
| `encounters.list` | `search?` | groups, squads with spawns, zones with areas and positions, orders, the character and weapon palettes, `selected`, `placing`, `unsaved`, `error?` |
| `encounters.select` | `target` or null | the target and its fields (`name`, `label`, `value`, `folded`, `read_only`, `help`) |
| `encounters.edit` | `op`: `set` (`target`, `fields`), `add` (`kind` start, position, squad, zone, area or character; [below](#adding)), `remove` (`target`), `fill` (`zone`, `area`, `count?`, `spacing?`, `seed?`, `source?` auto, sectors or ground), `bind` (`zone?`), `order` (`order`, `set?` primary or secondary, then `add` {`zone`, `area`, `kind?` 0 default, 1 search, 2 goal} or `remove`: an index) | `target`, `character?`, `added?`, `bound?`, `kept?`, `missed?`, `unsaved` |
| `encounters.check` | `severity?` (error, warning, info: that level and worse), `code?` | `findings` (`code`, `severity`, `target`, `message`, `at`, `bindable`), `counts`, `pathfinding` (`sectors`, `islands`) |
| `encounters.live` | `on?` | `on`, `age_ms`, `at`, `globals`, `error`, `actors` (`datum`, `unit`, `squad`, `squad_name`, `team`, `behavior`, `combat_status`, `position`, `focus`, `focus_position`, `sector`), `squads` (`squad`, `name`, `alive`) |

### Adding

A squad sent with a `position` comes with its first member there, as one
undo step, and the answer's `target` is that member. It takes `name?`,
`facing?` and `tag?`, the path of a `char` tag in the open map; without a
`tag` it is like the selected squad, as a press on the picture makes it.
`placing` in `encounters.list` says what such a press adds: `squad`,
`start`, `position` or null.

To add a character alone, send `{"op":"add","kind":"character","tag":"objects\\test\\kit"}`
to `encounters.edit` with the full path of a `char` tag in the open map.
The reply gives the `character` palette index to use on a squad or start.
An existing entry returns its index without adding an undo step. Missing,
ambiguous and non-character paths are refused as invalid parameters.

### Targets and refusals

A target is `{kind, index}`, with `squad` for a start and `zone` for an
area or position. Angles are radians. Wrong params are `INVALID_PARAMS`.
Removing the map's own squads, growing while growth is off, Fill with
no ground (or no sectors with `source: sectors`), bind with no
pathfinding and `live {on: true}` with no paired game are `REFUSED`.
`check.run {what: "encounters"}` carries the same findings
([agent-api-media.md](agent-api/agent-api-media.md)). `ai.*` is the AI
generators' layer, not these blocks.

## Rules and limits

- What may be removed and when a block may grow are the scenario
  editor's rules ([encounters.md](../../tools/scenario-edit/encounters.md)).
- The selection clears when another map opens.
- The browser's tool is this one without **In the game** and **Ask Agent**.

## Not verified

- A play of an edited level: that the game spawns an added squad and
  uses filled positions, and that a bound sector is the one the game
  would pick.
- Live AI against a running game: the join is tested on invented
  answers only.
- The checks on a retail level: how many findings a shipped level has.

## Related

- [editor-scenario.md](editor-scenario.md): properties and the place tools.
- [notes/2026-12-07-c20-h2-ai.md](notes/2026-12-07-c20-h2-ai.md): c20's Halo 2 AI setup, the gap table and what remains.
- [design-standards.md](design-standards.md): glyphs and controls.
