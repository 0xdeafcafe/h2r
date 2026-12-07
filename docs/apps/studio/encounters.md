# The Encounters editor

Status: Built.
Code: `crates/apps/studio/src/app/encounters.rs` (`App::encounter_apply`), `ui/encounters.rs` (`draw`), `viewport/encounters.rs` (`overlay`, `input`), `viewport.rs` (`ViewportView::encounter_gizmo`), `api/encounters.rs`. Tests: `crates/apps/studio/src/api/tests/encounters_tests.rs`, and the unit tests in those files.
Switch: none.

The **Encounters** level tab (short label **AI**) edits a campaign
level's squads, spawns, zones, areas, firing positions and orders. The
document is the scenario session's
([encounters.md](../../tools/scenario-edit/encounters.md)): every
command is one step of the map's undo, and a drag is one step.

## How it works

```
 [people] [crosshair]  + Squad  + Zone  [x] Show
 [search: squads, characters, weapons, areas]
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
| Outliner | Groups (at their parents' depth) > squads > spawns; zones > areas > positions; orders. Each squad and spawn shows its character and weapon with their glyphs (a spawn's own, else its squad's). Search keeps the rows with every word. A click selects, a second opens or closes; a double-click frames |
| Inspector | The selection's main fields up front, the rest under **More**. Palette fields are value menus with glyphs; an area field lists the zone's areas with their colours. An edited field of a squad, group, zone, area or order shows the accent square that puts the map's value back |
| Commands | Squad: Add spawn, Remove (squads added in the session). Spawn: Snap to ground, Remove. Zone: Add area. Area: Add firing position, Fill (count, spacing). Position: Snap to ground, Remove. Every kind but a group: Frame |

### In the viewport

Drawn while the tab is open and **Show** is on (`viewport/encounters.rs`):

| Element | Drawn as |
|---|---|
| Spawn | The character glyph (people, `#D55E00`) with a line the way it faces; the selected squad's line in white |
| Firing position | A disc in its area's colour (the marker palette, in turn per area) |
| Area | The hull of its positions, bright when selected |
| Selected squad's order | Lines from its spawns' centre to each primary area (accent) and secondary area (dim) |

A click picks the nearest spawn or position within 9 px. The gizmo moves
the selected spawn or position and turns a spawn about Z; the drag is one
undo step. **Fill** throws Scatter's points (`viewport/scatter.rs`) on the
ground over a disc round the area's positions, keeping `spacing` from
every position in the zone, and adds them as one step. Each Fill throws
again with the next seed.

## Interfaces

| Method | Params | Answers |
|---|---|---|
| `encounters.list` | `search?` | groups, squads with spawns, zones with areas and positions, orders, the character and weapon palettes, `selected`, `placing`, `unsaved`, `error?` |
| `encounters.select` | `target` or null | the target and its fields (`name`, `label`, `value`, `folded`, `read_only`, `help`) |
| `encounters.edit` | `op`: `set` (`target`, `fields`), `add` (`kind` start, position, squad, zone or area), `remove` (`target`), `fill` (`zone`, `area`, `count?`, `spacing?`, `seed?`) | `target`, `added?`, `unsaved` |

A target is `{kind, index}`, with `squad` for a start and `zone` for an
area or position. Angles are radians. Wrong params are `INVALID_PARAMS`.
Removing the map's own squads, growing while growth is off, and Fill with
no ground are `REFUSED`. `ai.*` is the AI generators' layer, not these
blocks.

## Rules and limits

- What may be removed and when a block may grow are the scenario
  editor's rules ([encounters.md](../../tools/scenario-edit/encounters.md)).
- The selection clears when another map opens.

## Not verified

- A play of an edited level: that the game spawns an added squad and
  uses filled positions.

## Related

- [editor-scenario.md](editor-scenario.md): properties and the place tools.
- [design-standards.md](design-standards.md): glyphs and controls.
