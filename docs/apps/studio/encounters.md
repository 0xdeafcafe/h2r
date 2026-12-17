# The Encounters editor

Status: Built.
Code: `crates/apps/studio/src/app/encounters.rs` (`App::encounter_apply`), `app/encounters_live.rs` (`Live`), `ui/encounters.rs` (`draw`), `viewport/encounters.rs` (`overlay`, `input`), `viewport.rs` (`ViewportView::encounter_gizmo`), `api/encounters.rs`; the checks are `scenario_edit::encounters::audit` and `scenario_edit::nav_view` (`reach.rs`). Tests: `crates/apps/studio/src/api/tests/encounters_tests.rs`, and the unit tests in those files.
Switch: none.

The **Encounters** level tab (short label **AI**) edits a campaign
level's squads, spawns, zones, areas, firing positions and orders,
checks them against the level's AI pathfinding, and shows the paired
game's actors live. The document is the scenario session's
([encounters.md](../../tools/scenario-edit/encounters.md)): every
command is one step of the map's undo, and a drag is one step. What
Sapien offers for the same work, from c20, and what is still missing:
[notes/2026-12-07-c20-h2-ai.md](notes/2026-12-07-c20-h2-ai.md).

## How it works

```
 [people] [crosshair]  + Squad  + Zone  [x] Show  [zap]
 [search: squads, characters, weapons, areas]
 > Problems 3                                (closed until asked)
 Live AI 5                                  (while [zap] is on)
   [people] grunts  fight                      combat 4
 Squads 12
   assault                                     3
     [people] grunts   2  [people] grunt [swords] plasma_pistol
        spawn 0           [people] grunt [swords] plasma_pistol
 Zones 4
   [map] zone_a                2 areas  3 positions
     [focus] front                             2
        [crosshair] position 0        10.0 5.0 0.0
 Orders 6
 ──────────────────────────────────────────────────
 [people] grunts
 Squad #0 · 2 spawns
 [Ask Agent]
 [!] squad grunts has no initial order
 Name, Character, Weapon, Secondary, Normal, Legendary
 Team, Group, Zone, Order
 [Add spawn] [Remove] [Frame]
 > More: flags, delay, vehicle, grenades, upgrade, script
```

| Part | What it does |
|---|---|
| Place spawn (people) | Armed with a squad or one of its spawns selected: a click on the level adds a spawn there, facing away from the camera. Esc disarms |
| Place firing position (crosshair) | Armed with an area or one of its positions selected: a click adds a position to that area |
| + Squad, + Zone | A squad with no spawns; a zone with one empty area. Names are `squad_<n>` and `zone_<n>` |
| Live AI (zap) | Reads the paired game's actors twice a second ([Live AI](#live-ai)). Off with no paired game |
| Problems | The [checks](#checks)' findings, errors first, in one closed row with their count (the tooltip counts each severity). Open, six rows show and the rest scroll, so the squads stay in view. A click selects and frames the element. **Bind all to pathfinding** shows when a finding is bindable |
| Outliner | Groups (at their parents' depth) > squads > spawns; zones > areas > positions; orders. The groups and zone holding the selection are open. Each squad and spawn shows its character and weapon with their glyphs (a spawn's own, else its squad's). Search keeps the rows with every word. A click selects, a second opens or closes; a double-click frames |
| Inspector | The selection's main fields up front, the rest under **More**. Over them, the selection's findings (a squad's include its spawns', a zone's its areas' and positions'), at most three. A squad or spawn has **Ask Agent** ([studio-chat.md](studio-chat.md#ask-agent)) and the chip of its newest [Agent request](studio-chat.md#agent-requests): the Chat's `encounters.edit` calls on that squad only, gated against another map or package. Palette fields are value menus with glyphs; an area field lists the zone's areas with their colours. An edited field of a squad, group, zone, area or order shows the accent square that puts the map's value back |
| Commands | Squad: Add spawn, Remove (squads added in the session). Spawn: Snap to ground, Remove. Zone: Add area, Bind. Area: Add firing position, Fill (count, spacing, on: Auto, Sectors, Ground). Position: Snap to ground, Remove. Order: each primary and secondary area with its remove, and **Primary area…** and **Secondary area…** pick another from every zone's areas. Every kind but a group: Frame |

### In the viewport

Drawn while the tab is open and **Show** is on (`viewport/encounters.rs`):

| Element | Drawn as |
|---|---|
| Spawn | The character glyph (people, `#D55E00`) with a line the way it faces; the selected squad's line in white |
| Firing position | A disc in its area's colour (the marker palette, in turn per area) |
| Area | The hull of its positions, bright when selected |
| Selected squad's order | Lines from its spawns' centre to each primary area (accent) and secondary area (dim) |
| Finding with a place | A ring: error red, warning amber, while the findings describe the map as it is |
| Live actor | A vermilion disc where it stands (outlined white in the selected squad), its behaviour beside it, an amber line to what it is looking at |

A click picks the nearest spawn or position within 9 px. The gizmo moves
the selected spawn or position and turns a spawn about Z; the drag is one
undo step. **Fill** throws points over a disc round the area's
positions, keeping `spacing` from every position in the zone, and adds
them as one step. Each Fill throws again with the next seed.

| Fill on | Points |
|---|---|
| Auto (default) | Sectors when the level's pathfinding has floor round the area, else Ground |
| Sectors | A grid of `spacing / 2` on the floor sectors in the disc (`LevelPathfinding::floor_points`), picked in a seeded order keeping `spacing` (`pick_spaced`). Refused with none |
| Ground | Scatter's points on the level (`viewport/scatter.rs`) |

### Sectors

A firing position keeps the pathfinding sector it stands on (`+0x14`,
the sector's index in its BSP's data). Studio sets it in the same undo
step as the edit:

| Edit | Sector |
|---|---|
| Place, add, Fill | the sector under the point (`Session::locate_firing_position`), else none (all ones) |
| Move (gizmo, field, Snap to ground) | the sector under the new place, else none |
| Bind (zone, or every zone from Check) | every position's, as one step; positions on no sector keep theirs and are counted |

A point stands on a sector when it lies over the sector's polygon within
0.75 units of its plane (`ON_SECTOR`), a floor before a wall, the zone's
fixed BSP first. The surface's facing is set with it.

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
| `encounters.edit` | `op`: `set` (`target`, `fields`), `add` (`kind` start, position, squad, zone, area or character), `remove` (`target`), `fill` (`zone`, `area`, `count?`, `spacing?`, `seed?`, `source?` auto, sectors or ground), `bind` (`zone?`), `order` (`order`, `set?` primary or secondary, then `add` {`zone`, `area`, `kind?` 0 default, 1 search, 2 goal} or `remove`: an index) | `target`, `character?`, `added?`, `bound?`, `kept?`, `missed?`, `unsaved` |
| `encounters.check` | `severity?` (error, warning, info: that level and worse), `code?` | `findings` (`code`, `severity`, `target`, `message`, `at`, `bindable`), `counts`, `pathfinding` (`sectors`, `islands`) |
| `encounters.live` | `on?` | `on`, `age_ms`, `at`, `globals`, `error`, `actors` (`datum`, `unit`, `squad`, `squad_name`, `team`, `behavior`, `combat_status`, `position`, `focus`, `focus_position`, `sector`), `squads` (`squad`, `name`, `alive`) |

To add a character, send `{"op":"add","kind":"character","tag":"objects\\test\\kit"}`
to `encounters.edit` with the full path of a `char` tag in the open map.
The reply gives the `character` palette index to use on a squad or start.
An existing entry returns its index without adding an undo step. Missing,
ambiguous and non-character paths are refused as invalid parameters.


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
