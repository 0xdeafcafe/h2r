# Campaign encounters in the scenario editor

Status: Built. Orders, squad groups and AI triggers are read and their own fields set, and an order's area sets edited; adding or removing orders, groups and triggers is not offered.
Code: `crates/tools/scenario-core/src/encounters.rs` (`EncounterState`, `Encounters`), `encounters/fields.rs` (`fields`), `encounters/audit.rs` (`audit`), `Session::edit_encounters` (`session.rs`), `Session::bind_firing_positions` and `audit_encounters` (`session/nav.rs`). Tests: `crates/tools/scenario-edit/src/encounter_tests.rs`, `crates/tools/scenario-core/src/encounters/audit/tests.rs`, `nav_view/reach.rs`.
Switch: none (growth follows Edit > Allow growing full blocks, [scenario-editor.md](scenario-editor.md) §6).

A campaign level's AI lives in the scenario: squad groups, squads with
their starting locations, zones with their firing positions and areas,
and orders. The editor keeps those blocks as raw element bytes with their
nested blocks, so every byte it does not name survives a save. An edit
replaces the whole `Encounters` value as one step of the map's undo.

## How it works

```
scnr +0x158 squad groups (0x24)
     +0x160 squads (0x74) ── +0x48 starting locations (0x64)
     +0x168 zones (0x38) ─┬─ +0x28 firing positions (0x20)
                          └─ +0x30 areas (0x88) ── +0x80 flight hints (kept as is)
     +0x178 character palette (char refs)
     +0x240 orders (0x7c) ─┬─ +0x54 primary areas (zone, area)
                           └─ +0x5c secondary areas
     +0x248 AI triggers (0x30) ── +0x28 conditions (0x38)
```

Offsets and their evidence are in `crates/formats/tag-defs-data/defs/scnr.txt`.

| Step | Code |
|---|---|
| Read | `Scenario::decode` calls `EncounterState::decode` with a reader that takes a block from the payload or, when an earlier save grew it, the metadata no tag owns. A block that does not read sets `error`; the rest of the scenario still opens |
| Name | `EncounterState::resolve_names`: starting location names are string IDs, read from the map's table |
| Edit | `Session::edit_encounters(label, merge, edit)`: `edit` changes a copy; `EncounterState::check` and the growth switch may refuse it; then `Op::Encounters` applies it. Commands with one merge key make one undo step (a drag) |
| Fields | `fields(target)`: each element kind's named fields, their type, what an index field indexes, and whether it is folded or read-only. `Encounters::set` checks indices against the palettes and blocks |
| Write | `EncounterState::changes`, called from `Scenario::changes` |

Firing positions stay in area order: each area's positions are one run,
and the area's first and count name it (`Zone::regroup`). Adding a
position puts it at the end of its area's run. Moving one sets its area's
mean again and clears its pathfinding sector to all ones, as retail leaves
positions the sectors miss. A new position copies the flags and cluster
of the zone's nearest one. The session replaces the cluster from the
collision leaf and binds the sector in that same structure.

`Encounters::put_sector(zone, index, on)` binds a position to the sector
it stands on (`nav_view::OnSector`: the sector's index in its BSP's data
and the surface's yaw and pitch at `+0x18`), or clears it with `None`.
`Session::bind_firing_positions(zone?, merge)` binds every position (of
one zone) as one undo step, using only the zone's fixed BSP (`+0x24`)
when one is set.
The editor binds an added, filled or moved position in its own step
([encounters.md](../../apps/studio/encounters.md#sectors)).

### Checks

`audit(state, pathfinding)` answers `Finding {code, severity, target,
message, at, bindable}`, errors first. The codes and what each finds are
in [encounters.md](../../apps/studio/encounters.md#checks).
`Session::audit_encounters` runs it over the open map and its
pathfinding. It reads `nav_view::LevelPathfinding::locate` (the sector a
point stands on) and `islands` (sectors joined by links).

### The scripts they name

A squad (`+0x50`), a starting location (`+0x40`), an order (`+0x2c`) and a
trigger's condition (`+0x10`) each keep a script's name and its place in the
level's list. `Encounters::script_uses` counts the squads, orders and triggers
that name one, and `rename_script` gives it another name in all of them. The
place stays. Code: `crates/tools/scenario-core/src/encounters/scripts.rs`.

### Writing

| Change | Written as |
|---|---|
| Element bytes, any count no larger than the source's | patches of the changed runs, the nested pair's count patched |
| A nested block longer than its source (a squad's spawns, a zone's positions or areas, an order's primary or secondary areas) | a `TagGrown` at the pair inside the element |
| Added character palette entry | `Session::add_encounter_character` resolves a unique local `char` path. A `TagGrown` at scenario +0x178 preserves all existing indices and appends the new tag reference. Adding the same path again reuses its index. |
| More squads or zones than the source | one `TreeGrown` of the whole top block: the elements, then each one's nested blocks, the nested addresses rebased where the copy lands (`save.rs`) |

A package holds the change in the level's document
([level-document.md](level-document.md#squads-and-where-they-fight)), which
the package build writes into the scenario.

## Rules and limits

- The map's own squads, zones and areas stay, and groups and orders keep
  their count: scripts and orders name them by their place
  (`KEEP_SOURCE`). Squads added in the session may be removed, unless a
  script compiled in Studio names one that would go or change its index
  (`KEEP_SCRIPTED_SQUAD`).
- A squad's or squad group's name is one no other squad or group has,
  ignoring case, and one a script can spell
  ([scenario-editor.md](scenario-editor.md), "Names"). The map's own
  repeats stay until they are renamed.
- On a map with compiled scripts, the map's own starting locations stay
  (`KEEP_SCRIPTED_START`): a script may name a squad's spawns by their
  place.
- Growth is refused with `GROWTH_REFUSAL` while the switch is off.
- An order's area sets are written (`Encounters::add_order_area`,
  `remove_order_area`; an area a set already names is refused). An area
  entry's `+2` is written zero, as the Halo 1 converter writes it. The
  order's other nested blocks (triggers, transitions) are read, not
  written.
- AI triggers and their conditions keep their count. Only a script's name in
  one is written.
- Halo 2 has no AI objectives block: orders are its squads' goals.

## Not verified

- That the game runs a squad from a grown squads block and an added
  firing position with no sector; the tests read the bytes back only.

## Related

- [scenario-editor.md](scenario-editor.md): the placement blocks, the
  save rules and growth.
- [encounters.md](../../apps/studio/encounters.md): the Studio editor and
  `encounters.*`.
