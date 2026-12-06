# Gameplay objects in the level view

Status: Design. Nothing here is built; the markers, layers and native object draw it extends are.
Code: `crates/tools/scenario-edit/src/marker_view.rs` (`Placed`, `flag_kind`), `layers.rs` (`LayerId`, `Preset`), `render.rs` (`draw_overlays`), `native_view.rs` (objects through native-render), `crates/formats/game-markers/src/{kind,look,shapes}.rs`. Tests: named per slice under "Slices".
Switch: none.

The level view is the full game render with every gameplay placement drawn
over it as a thin, see-through annotation, as Bungie's Sapien does, plus what
Sapien never had: a state per placement (rest, hover, selected) and a
**Function** mode that draws what the thing does (a launch arc, a door's
travel, the machine a button drives). The rule that must hold: **an
annotation never hides the render and never claims more than its data
says**. Each line drawn carries a source grade (read, predicted, measured).

Fog and object materials in the offline view belong to another page. The
marker shapes themselves are
[gametype-marker-forms.md](../../formats/game-markers/gametype-marker-forms.md);
this page says how each kind sits over the render and what it adds.

```
 rest          hover               selected                 Function mode
 ┌ ─ ┐         ┌───┐ "Blue spawn   ┌───┐ axis handles       ┌───┐╌╌╌╌╌╮  arc, link,
 │ ▲ │  thin   │ ▲ │  CTF, Slayer" │ ▲ │ white box          │ ▲ │     ╰▶ travel, radius,
 └ ─ ┘  box    └───┘  box brighter └───┘ full data shown    └───┘ ◎     timer
 kind colour   caption             every relation drawn     for every kind shown
```

## What it takes after

| Source | Taken | Left |
|---|---|---|
| Halo 2 Sapien | the full game frame; one thin wireframe box per placement, coloured by kind; a pennant glyph for a facing; "Draw transparent geometry" | boxes with no meaning beyond the colour |
| Halo 3 Sapien | spawns as small solid triangles in the team's colour; respawn zones as tinted wire volumes; the hierarchy's folders by game type | every game type's spawns drawn at once |
| Halo: Reach Sapien | wire cylinders and spheres for a labelled object's boundary, updated while dragged; green text captions in the world; "Show all marker handles" | the pile-up: hundreds of triangles with no filter or distance rule |
| Modern editors | hover and selection states, relation lines, predicted paths, density rules, a legend that filters | |

The reference pictures are in the owner's keep (`sapien-refs/`). They are
reference only and are never given to a generator.

## How it works

```mermaid
flowchart LR
  scnr[scenario blocks] --> ann[annotations: one per placement]
  tags[object tags: devi, mach, ctrl, phmo, jmad, ligh] --> fn[function data]
  ann --> lod[density: filter, tier, cluster]
  fn --> lod
  lod --> batch[three batches: wires, fills, glyphs]
  render[native-render frame + depth] --> over[overlay pass]
  batch --> over
```

1. **Annotations.** `scenario_edit::annotate` (new) turns every placement
   of a visible layer into an `Annotation`: its `Placed` marker or its
   object's bounds, its kind, team, game types and state. It replaces the
   list `marker_view` builds; `Placed` stays the shape source.
2. **Function data.** `scenario_edit::function` (new) reads, per kind, the
   fields under "The kinds" into a `Function` value (an arc, a travel, a
   link, a radius, a timer). It is built when a map opens and after an
   edit to the placement or its tag, never per frame.
3. **Density.** Each frame the annotations are filtered by game type,
   given a tier by distance and clustered ("Density").
4. **Draw.** One overlay pass after the scene (`render.rs`,
   `draw_overlays`), reading the scene's depth, in three instanced
   batches ("Staying light over the render").

### The four states

| State | Shows | Never shows |
|---|---|---|
| **Rest** | the kind's glyph or thin box in its colour at 0.55 alpha; a volume's floor outline and corner posts | captions, relation lines, fills over 0.08 alpha |
| **Hover** | the box at full alpha and 2 px; a one-line caption ("Blue spawn: CTF, Slayer"); the kind's nearest relation (a teleporter's partner, a button's first machine) at half alpha | handles |
| **Selected** | a white box, the axis handles (translate, rotate, the kind's own: a radius, an extent), every relation, the data panel on the Bench | other placements' relations |
| **Function** | for every placement the tier allows: what it does, drawn in the world | anything unread: an unknown is a named gap in `view.stats` |

Function is a view toggle (`F`, and a chip on the view strip), not a
layer: it applies to the layers already shown. Selected always draws its
function, so Function mode only widens that to the rest.

### Bounds

A placement with a model (scenery, a weapon, a vehicle, a machine) draws
the game's own model; its Sapien box is the oriented bounds of that model
(`native_render::model`'s bounds, as picking uses). A placement with no
model (a spawn, a flag, a volume, a sound, a decal) is its glyph. "Bounds"
on the view strip has three settings: **Off**, **Bodiless and hover**
(default: a modelled object's box appears on hover and selection only),
**All** (Sapien's look).

## The kinds

Sources: **Code** is the definition file named; **S** is supposed, with
what would verify it. "H1" means a map converted by `h1convert`, "H3" one
imported by `h3convert`; both arrive as a Halo 2 `scnr`, so the view reads
one layout and the Halo 3 source fields matter only where the import
drops them.

### Players

| Kind | Rest | Hover and selected | Function | Data | Maps |
|---|---|---|---|---|---|
| Player spawn | Halo 3's small solid triangle on a pad ring, pointing along the facing, team colour; an initial-only spawn has a double ring | caption with team, game types and use; selected adds a 1.7 unit standing figure outline, so head room and cover read | the **first look**: a 60 degree wedge on the floor along the facing, cut where level collision stops it, and lines to every enemy spawn it can see within 30 units; the spawn zone weights that reach it as rings; "Look through" on the Bench puts the view camera at eye height | `scnr +0x100` `starting_locations`: `position`, `facing +0xc`, `team +0x10`, `type_0..3 +0x14`, `spawn_type_0..3 +0x1c` (`crates/formats/tags/src/defs/scnr.txt`) | H1, H2, H3 |
| Spawn zone weights | none | on a selected spawn only | inner and outer rings, labelled with kind and weight | `scnr +0x318` `block_318`: `dynamic_spawn_lower_height`, `dynamic_spawn_upper_height`, and `+0x48` rows of `overload_type` (enemy, friend, hill inclusion, ...), `inner_radius`, `outer_radius`, `weight` (**Code** `scnr.txt`; block name **S**) | H2 |
| Starting equipment | no world place: a row on the legend per game type | | the profile's collections as item silhouettes beside the selected spawn | `scnr +0x128` `starting_equipment`: `type_0..3`, `collection_1..5` | H1, H2, H3 |

The playtest layer `Playtest(Spawns)` (`layers.rs`) colours the same
triangle by measured fairness when it is on; this page adds no second
spawn overlay.

### Objectives and zones

`marker_view::flag_kind` maps a netgame flag's `type` (`scnr +0x118`,
`+0x10`) to its marker. Types 5, 6 and 9 map to nothing today.

| Kind | Flag type | Rest | Function | Extra data |
|---|---|---|---|---|
| CTF flag stand | 0 | pennant glyph on a pad, team colour | a line to that team's return, with the walking distance from the bots' nav mesh when it is built | `team +0x12` |
| CTF return | 1 | capture plate ring | the scoring volume as a wire cylinder, live while dragged | area (`game_markers::Area`) |
| Assault bomb spawn | 2 | diamond on a pad | a line to each goal it can arm | `flags +0x16`: `multi_flag_bomb`, `single_flag_bomb`, `neutral_flag_bomb` |
| Assault goal | 3 | target ring | the plant volume; the arm radius | area |
| Oddball spawn | 4 | ball glyph | the reset height plane under it | `block_318` `game_object_reset_height` |
| Teleporter sender, receiver | 7, 8 | amber up-arrow column, cyan down-arrow column | "Links" below | `identifier +0x14`: the channel (`scenario_layout.rs`, **V**) |
| Territory | 10 | numbered pennant; floor outline | the boundary as a wire volume; order arrows 1 to 2 to 3 | `identifier` |
| KOTH hill | 11 to 18 | crown glyph with the hill number; floor outline and corner posts | the boundary as a wire volume, white as Sapien's, tinted by team when owned; the hill order as numbered arrows between hills | corners: flags of one hill number (`marker_view`, `area_from`) |
| Race checkpoint | **S**: 5 or 6 | numbered gate glyph | the lap as a polyline through the checkpoints in `identifier` order | **S**: types 5, 6; verify with `h2 disasm` at the flag type switch and a census of `type` over the disc's maps |
| Juggernaut, VIP | none | no flag: they are game types of a spawn | spawns of the type keep full colour under the game type filter | `starting_locations` `type_n` = `juggernaut`, `vip` |
| VIP destination, infection safe zone | Halo 3 only | territory's form in the game type's colour | the boundary | H3 `scnr` crate placements with `boundary_shape +0x91`, `boundary_shape_width_radius`, `box_length`, `height` (`crates/tools/h3map/src/defs/scnr.txt`); the import keeps hills and territories only (`docs/tools/h3/scenario.md`) |

A zone's volume updates on every drag frame (Sapien's live respawn
zones): the wall mesh is `shapes::wall` re-run for the one edited area,
not the map.

### Items and vehicles

| Kind | Rest | Hover and selected | Function | Data | Maps |
|---|---|---|---|---|---|
| Netgame weapon and equipment spawn | the item's **real model**, ghosted: drawn by native-render at 0.5 alpha with a kind-coloured rim, on a pad ring | caption: item, respawn time, game types; selected draws the model solid | a **timer dial** on the pad: a ring whose arc is `respawn_time` on a 180 s scale, the seconds as stroke digits; an item that never respawns has a barred ring; the abandon time as a second, thinner arc | `scnr +0x120` `netgame_equipment`: `item +0x58` (`itmc`, `vehc`, `weap`, `eqip`, ...), `respawn_time +0xe`, `abandon_limit +0x10`, `respawn_mode +0x12`, `type_0..3 +0x4`, `position +0x40`, `orientation +0x4c` | H1, H2, H3 |
| Item collection with several entries | the first entry's model | | the entries as a row of silhouettes with their chance | `itmc.txt` | H1, H2 |
| Vehicle | the game's model, as a placement; ghosted when it is a netgame spawn | selected adds the seats as numbered pips at their markers | the timer dial; a turn circle on the floor from the vehicle's bounds, so a spawn boxed in by walls shows | `scnr +0x70` `vehicles`, `vehc`, `vehi` seats (`crates/formats/tags/src/defs/vehc.txt`, `unit.txt`) | H1, H2, H3 |
| Placed weapon, equipment, crate, scenery | the game's model | Sapien box | none | `scnr +0x90`, `+0x80`, `+0x328`, `+0x50` | all |

A ghost is one more instance in the object batch `native_view.rs` already
draws, with an alpha and rim colour per instance. No second model path.

### Devices

| Kind | Rest | Hover and selected | Function | Data | Maps |
|---|---|---|---|---|---|
| Door (`machine_type` 0) | model; a small door glyph | caption with open time | the **activation ring** on the floor at `activation_radius`; the door at position 1 as a ghost; open time and delay as a dial | `devi.txt`: `activation_radius +0x118`, `delay_time +0x10c`, `position_rate +0xc8`; `mach`: `machine_type +0x11c`, `door_open_time +0x120` | H1, H2, H3 |
| Lift, platform, rail (`machine_type` 1) | model; an up-down glyph | selected adds a scrub bar on the Bench (position 0 to 1) that moves the model | the **travel**: the path of the `elevator_node` sampled at 16 positions as a polyline with a tick each second of ride (1 / `position_rate`), ghosts at 0 and 1, the rider's standing ring at each end | `mach`: `elevator_node +0x12e`; `jmad` device position animation sampled with `tags::anim_sample`; `devi` rates | H1, H2, H3 (H3 machines are static after import: `docs/tools/h3/objects.md`) |
| Gear, flywheel (`machine_type` 2) | model | | a turn arrow round its axis with the period | `mach`, `devi` `device_flags` bit 0 (wraps) | H2 |
| Control, button | model; a hand glyph | hover draws the first link | **link lines** to every device in its position group and power group; the use radius | `ctrl`: `control_type +0x11c`, `control_trigger +0x11e`, `control_value +0x120`, `action_string +0x124`; groups: "Links" | H1, H2, H3 |
| Light fixture | model; a bulb glyph in the light's own colour | | the light's reach as a wire sphere or cone | `scnr +0xe8` `light_fixtures`, `+0xf0` palette (`ligh`), `ligh.txt`. The Halo 2 disc has no `lifi`; a Halo 1 fixture arrives as a platform machine with lights attached (`devi.txt` header) | H1; H2 placed lights |
| Gravity lift, man cannon, jump pad | model; a chevron-stack glyph pointing along the launch | hover draws the arc | "Launch arcs" below | physics model phantoms | H2, H3; ours |

### Volumes, sound and decals

| Kind | Rest | Hover and selected | Function | Data | Maps |
|---|---|---|---|---|---|
| Trigger volume | floor outline and corner posts, yellow; no fill | the full wire box, its name; handles on faces | the scripts that test it, as a list on the Bench with a line to each device or squad the script then names | `scnr +0x108` `trigger_volumes`: `name`, `forward +0xc`, `up +0x18`, `origin +0x24`, `extents +0x30`, `object_name +0x4` (`volumes.rs`) | H1, H2, H3 |
| Kill volume | the wire box with a hatched top face, vermilion | name | the fall line: where a player walking off the nearest ledge enters it | `scnr +0x230` `kill_triggers`; H3 also `trigger_volumes +0x40` `kill_trigger_volume_index` | H1, H2, H3 |
| BSP switch | the wire box, blue, with an arrow through it | source and destination BSP names | | `scnr +0x130` `bsp_switches` | H2 campaign |
| Soft ceiling, soft kill | the surface as a wire sheet with a dashed edge, orange; never a fill | type and who it ignores | a short push arrow (acceleration), a countdown glyph (soft kill), a slide arrow (slip surface) | H3 `scnr +0x23c` `soft_ceilings`: `flags` (ignore bipeds, vehicles, camera), `name`, `type` (`acceleration`, `soft_kill`, `slip_surface`); the surfaces are in the structure (**S**: which `sbsp` block; verify in `h3map/src/defs/sbsp.txt` against Guardian). Ours: `game_markers::Volume::Soft` | H3; ours |
| Sound scenery | a speaker glyph | the sound's name | the near and far distance as two wire spheres, the far one dashed; "Hear" plays it through `sound-edit` | `scnr +0xd8` `sound_scenery`, palette `ssce`; the placement's `+0x24..+0x50` and `ssce +0xbc..+0xcc` are unnamed (**S**: distance bounds and cone; verify by a census against the sounds' class distances) | H1, H2, H3 |
| Decal | the game's decal; a small square glyph on the surface normal | its tag | the projection box | `scnr +0x138` `block_138`: `decal_type`, `yaw`, `pitch`, `position`; palette `+0x140`; `deca.txt` `radius +0x10` (block names **S**) | H1, H2; H3 decals are projected onto the structure at import |

## Links

A link is a line between two placements with an arrowhead at the end that
is acted on. Rest draws none; hover draws the nearest; selected draws all.

| Link | From, to | Data | Line |
|---|---|---|---|
| Teleporter | sender to every receiver of its channel | netgame flag `identifier`, as `autonav::traversals` pairs them | amber to cyan gradient arc, 1 unit above the straight line, so it clears floors |
| Control | button to each device of its group | Halo 3: placement `power_group_index +0x54`, `position_group_index +0x56`, `scnr +0x134` `device_groups`. Halo 2: `scnr +0xa0` `block_a0` (name, `initial_value`, `can_change_only_once`) and the placement's group words (**S**: `+0x34`, `+0x36` in the machine's unknown `+0x24..+0x40`, from `docs/rewrites/sim-objects/notes/2026-12-06-device-system-research.md`; verify with `h2 disasm 0x1076e0`) | solid, power in yellow, position in white |
| Script | a script to the device, volume or object it names | `hs` scenario scripts: an object name operand of `device_set_position`, `device_set_power`, `volume_test_objects` | dotted, with the script's name |
| Parent | a trigger volume to its `object_name` | `trigger_volumes +0x4` | grey dashed; the volume is listed and not drawn (`volumes.rs`), the line ends at the parent |

Controls on a Halo 2 map sit at `scnr +0xb8` (`block_b8`, stride `0x44`)
with their palette at `+0xc0` (**S**: named by position between machines
and sound scenery; verify against a campaign map's `ctrl` tags).
`BlockKind` gains `Controls` and `LightFixtures` when verified.

## Launch arcs

The arc is the path a standing player's centre follows from the pad to
where it next touches walkable collision.

```
            ╭──●──●──╮          ● a tick each 0.25 s
        ●──╯          ╰──●      ◎ landing ring (walkable)
    ●──╯                  ╰●    ✕ landing cross (not walkable, or a kill volume)
 ▲▲▲                        ◎
 pad
```

| Step | Does | Data |
|---|---|---|
| 1 | find the push volume | the object's `phmo` phantom shape. H3: `phantom_types` (`h3map/src/defs/phmo.txt +0x34`): `direction_acceleration`, `direction_maximum_velocity`, `center_acceleration`, `axis_acceleration`, flags `use_acceleration_as_force`, `negates_gravity`, `ignores_players`. H2: `phmo` `materials +0x8` `phantom_type`, `type6_shapes +0x108`, and `block_28` (stride `0x68`, layout not established) |
| 2 | integrate | a point mass enters at the pad centre at walking speed along the facing, takes the phantom's acceleration up to its maximum velocity while inside the shape, then falls under the game's gravity; 30 steps a second, at most 10 s |
| 3 | stop | at the first hit on level collision (`collision_view`'s surfaces); the landing is walkable when the bots' nav mesh has a polygon within 0.6 units |
| 4 | draw | a ribbon 2 px wide in the lift colour, ticks each 0.25 s, the apex height as a caption, the landing ring or cross |

- **Three entries.** The arc is drawn for a standing entry, a running
  entry and a running jump, as a fan of three, the standing one solid.
  A vehicle arc is off by default.
- **Grades.** *Read*: every number came from the tag (solid ribbon).
  *Predicted*: the phantom layout is not established for the game, so the
  envelope of `autonav::traversals::lift_link` picks the landing (dashed
  ribbon, "predicted" in the caption). *Measured*: a paired game recorded
  the ride (`playtest`'s traffic samples through the pad), drawn as a
  thin white line beside the prediction. A Halo 2 lift is *predicted*
  until `block_28` is decoded.
- **Not a lift by name.** `lift_kind` keys on tag names. The view uses
  it only for the *predicted* grade; a pad of ours declares its push in
  its tag and is always *read*.

## Colour

Hue says the **kind**, never the team, except on things a team owns.
Shape repeats what hue says, so the view reads with any colour vision and
in a greyscale capture.

| Family | Colour (linear RGB) | Glyph | Kinds |
|---|---|---|---|
| Player | team colour, else neutral `0.88 0.92 0.96` | triangle | spawns |
| Objective | team colour, else white | pennant, crown, target, ball | flags, hills, territories, goals |
| Item | orange `0.90 0.62 0.00` | long gun, diamond | weapons, equipment |
| Vehicle | blue `0.00 0.45 0.70` | wedge with a cab | vehicles |
| Device | bluish green `0.00 0.62 0.45` | door, up-down, hand, bulb | machines, controls, light fixtures |
| Travel | sky blue `0.34 0.71 0.91`; sender amber `0.90 0.62 0.00` to receiver sky blue | chevron stack, arrow in a ring | lifts, pads, teleporters |
| Trigger | yellow `0.94 0.89 0.26` | box, no glyph | trigger volumes |
| Danger | vermilion `0.84 0.37 0.00`, hatched | box with hatch, dashed sheet | kill volumes, soft kill |
| Ambient | reddish purple `0.80 0.47 0.65` | speaker, square | sound scenery, decals |
| Selected | white | | any |

- The hues are the Okabe-Ito set, which stays apart under protanopia,
  deuteranopia and tritanopia. They replace `look.rs`'s `WEAPON`,
  `VEHICLE`, `EQUIPMENT`, `TRIGGER`, `KILL`, `SOFT`, `BSP_SWITCH`,
  `SENDER` and `RECEIVER`, so Forge and Studio stay one palette.
- **Teams.** Red and green teams collide for a red-green colour-blind
  reader, so a team-coloured glyph also carries the team's number as
  pips under it (1 to 8) and the caption says the team.
- **Danger is never red alone.** A kill volume is vermilion and hatched;
  a soft ceiling is orange and dashed.
- **Contrast.** Every wire has a 1 px dark halo (the line shader's outer
  band at 0.35 alpha black), so a yellow box reads on snow and a blue one
  on shadow. The halo is in the same draw.
- **Grades** use line style, not hue: solid read, dashed predicted, thin
  white measured.

## Density

Reach's Sapien frame holds about 200 triangles and reads as noise. Four
rules keep ours readable; each is a number in `layers.rs` or
`game_markers::look`.

| Rule | Does | Default |
|---|---|---|
| **Game type filter** | one game type is "edited" (the view strip's picker, a select dialog). A placement whose `type_0..3` (or flag type) is not in it draws at a quarter alpha with no glyph fill, as `Mesh::faded` does today; "Hide others" removes them | the map's first game type with placements; "All" shows everything at full |
| **Tiers by distance** | near (under 24 units): full form. Mid (24 to 48): glyph and floor outline only, no body, no captions. Far (over 48): a 3 px dot in the kind's colour. Selected and hovered are always near | `PLATE_MAX_SCALE`, `PLATE_HIDE` of `marker_view.rs` become the tier bounds |
| **Fade** | alpha falls evenly across the last quarter of each tier, so nothing pops | on |
| **Clusters** | far-tier placements of one kind and team within 40 px on screen draw as one dot with a count; a click frames them | on; off in an orthographic top view under 60 units across |
| **Function budget** | Function mode draws function for near-tier placements only, and at most 64 arcs and 128 links a frame, nearest first; the rest are counted in `view.stats` | on |
| **Solo** | Alt-click a legend row shows that kind alone over the render | |
| **Volumes** | a volume that contains the camera draws its floor outline only, so the view is never inside a fill | on |

`Layers::all_labels` keeps its meaning: captions for every near-tier
annotation.

## Staying light over the render

| Cost | Rule |
|---|---|
| Draw calls | three for the whole overlay: wires (instanced segments, width and dash in the instance), fills (alpha under 0.1), glyphs (camera-facing quads from one stroke atlas built from `game_markers::Icon`). The x-ray variant doubles it only when `Layers::xray` is on |
| Depth | the pass reads the scene's depth and writes none. A hidden wire draws at 0.15 alpha when x-ray is on, else not at all |
| Transparent geometry | "Transparent geometry" on the view strip (Sapien's "Draw transparent geometry") hides the render's blended layers, so placements behind glass and water are reachable; annotations are unchanged |
| CPU | annotations and function data are built at open and on edit. A frame only filters, tiers and writes instance data: one pass over the annotations, no allocation after the first frame |
| Arcs and travels | integrated once per placement and cached by (placement bytes, tag id); a drag re-runs the one being dragged |
| Ghost models | instances in native-render's existing object batch; no extra pass |
| Budget | overlay under 0.5 ms GPU and 0.3 ms CPU at 1080p with 2,000 annotations (**Design** target; measured in slice 1 and recorded in `notes/`) |
| Antialiasing | the wires go through the view's edge antialiasing with the scene (`render.rs`, `edge_antialiasing`) |

## Interfaces

| Surface | Change |
|---|---|
| `LayerId` | adds `Devices`, `Controls`, `LightFixtures`, `Travel` (lifts, pads, teleporters), `Volume(VolumeKind::Soft)`, `SoundScenery` and `Decals` as gameplay layers; `Preset::Gameplay` shows them |
| `Layers` | adds `function: bool`, `bounds: Bounds`, `game_type: Option<GameType>`, `hide_others: bool`, `transparent_geometry: bool` |
| `view.layers` | carries the new fields and layer ids |
| `view.annotations` (new) | lists annotations: kind, placement, state, tier, links, function with its grade. Agents check a map's lifts and links with it instead of reading a picture |
| `view.function` (new) | one placement's function data in full: an arc's samples, apex, landing and grade; a travel's samples and time; a control's targets |
| `view.stats` | counts by tier, clustered, function drawn and skipped, and each named gap ("phantom layout not established: 4 lifts predicted") |
| `markers.render` | takes `function: true` |

All are documented in
[agent-api-methods.md](agent-api/agent-api-methods.md) in the slice that
adds them.

## Rules and limits

- An annotation draws only what a field or a computation gives it. A kind
  whose data is unread draws its rest form and a named gap, never a
  guess that looks read.
- No retail picture is an input to any generated asset; the glyphs are
  stroke drawings of ours in `game_markers::icon`.
- The play form of a marker is unchanged: this page touches the edit
  form and Studio's view only.
- A Halo 1 or Halo 3 fact enters through the converted Halo 2 scenario.
  Where an import drops a field a kind needs (Halo 3 boundaries on VIP
  and infection, soft ceilings, phantom types), the import keeps it in
  its losses file and the view reads it from there; no `h3_` code enters
  `scenario-edit` ([multi-game.md](../../dev/multi-game.md)).
- Halo 3 man cannons do not push in play (`docs/tools/h3/objects.md`).
  The arc drawn for one says "not simulated in play" in its caption.

## Slices

Sizes: S under a day, M one to three, L a week. Tests are on invented
data unless marked disc.

| # | Slice | Size | Owns | Accepted when |
|---|---|---|---|---|
| GO1 | **Annotations and the overlay batches**: `annotate`, the three batches, the halo, states for the kinds drawn today | M | `scenario-edit/src/annotate.rs` (new), `render.rs` | `annotate::tests::every_visible_placement_has_one_annotation`; `render` test: 2,000 annotations make three draws; the budget row measured into `notes/` |
| GO2 | **Colour and glyphs**: the palette in `look.rs`, team pips, hatch and dash, the new glyphs | S | `game-markers/src/{look,icon}.rs` | `look::tests::kind_hues_stay_apart_under_three_dichromacies` (pairwise distance over a threshold after a Viénot simulation); every `Kind` has a distinct glyph |
| GO3 | **Density**: game type filter, tiers, fade, clusters, solo, the view strip controls | M | `scenario-edit/src/density.rs` (new), `layers.rs` | `density::tests::{tier_by_distance, selected_is_always_near, clusters_merge_within_forty_pixels, other_game_types_fade}` |
| GO4 | **Spawns and objectives**: triangle spawns, first look, zone weights, live zone volumes, order arrows | M | `scenario-edit/src/function/players.rs` (new) | `first_look_stops_at_a_wall`; `hill_order_follows_identifier`; dragging an area rebuilds one wall mesh |
| GO5 | **Items and vehicles**: ghost models, timer dials, collection rows | S | `native_view.rs` (instance alpha and rim), `function/items.rs` | `dial_arc_is_respawn_over_180`; a ghost adds no draw call |
| GO6 | **Links**: teleporters, parents, device groups, script operands | M | `function/links.rs`, `layout` (`Controls`, device groups after the **S** rows are verified) | `senders_link_every_receiver_of_their_channel`; `control_links_its_group`; disc: group words census |
| GO7 | **Machines**: door ring, travel path, ghosts at 0 and 1, the scrub bar | M | `function/devices.rs` | `travel_samples_follow_the_elevator_node`; `ride_time_is_one_over_position_rate` |
| GO8 | **Launch arcs**: the integrator, three entries, grades, landing | M | `function/arc.rs` | `arc_lands_on_the_platform_of_the_fixture`; `unread_phantom_is_predicted_and_dashed`; `landing_in_a_kill_volume_is_a_cross` |
| GO9 | **Volumes, sound, decals, light fixtures**: hatch, soft sheets, distance spheres, projection boxes | M | `function/ambient.rs`, `volumes.rs` | `camera_inside_a_volume_draws_outline_only`; `soft_ceiling_types_have_three_glyphs` |
| GO10 | **Agent API**: `view.annotations`, `view.function`, the `view.layers` and `markers.render` fields, the doc | S | `crates/apps/studio/src/api/` | API tests per method; `agent-api-methods.md` rows |
| GO11 | **Measured arcs**: a paired game's rides drawn beside predictions | S | `playtest` samples to `function/arc.rs` | a recorded ride through a pad draws as measured |

GO1 first. GO2 and GO3 follow together. GO4, GO5, GO6, GO7, GO9 are
independent after GO3. GO8 needs GO1 only; its *read* grade for Halo 2
waits on the phantom layout. GO10 follows whichever of GO4 to GO9 land.

## Evidence

| Fact | Label |
|---|---|
| Starting location, netgame flag, netgame equipment, trigger volume, kill trigger and BSP switch fields | **Code** `crates/formats/tags/src/defs/scnr.txt`, `crates/formats/map/src/scenario_layout.rs` |
| Flag type to marker | **Code** `marker_view::flag_kind` |
| Teleporter channel is `identifier` | **V** `scenario_layout.rs` (coagulation, waterworks, beavercreek) |
| Device and machine fields, rates per second | **Code** `crates/formats/tags/src/defs/devi.txt` (**E**, **V** per field there) |
| Halo 3 phantom types, soft ceilings, boundaries, device group indices | **Code** `crates/tools/h3map/src/defs/{phmo,scnr}.txt` |
| Lifts found by tag name, envelopes estimated | **Code** `crates/live/bots/src/autonav/traversals.rs` |

## Not verified

- Halo 2's phantom type layout (`phmo` `block_28`), which the *read*
  arc grade needs.
- The Halo 2 control block and the device group words of a placement.
- Netgame flag types 5, 6 and 9.
- Sound scenery's placement tail and the decal block names.
- The gravity the arc integrates with: taken from the sim's constant
  when GO8 is built, and checked against one measured ride.
- The overlay budget.

## Decisions for the owner

| # | Question | Options | Pick |
|---|---|---|---|
| 1 | Sapien boxes on modelled objects | a: on hover and selection only, with "Bounds: All" a click away; b: always, as Sapien | **a**: the render stays the picture; b is one toggle |
| 2 | Is Function a view toggle or a preset? | a: a toggle over any preset; b: a seventh preset | **a** |
| 3 | Default game type filter | a: the map's first game type, others faded; b: All | **a**: it is the density rule that matters most |
| 4 | One palette for Forge and Studio | a: replace `look.rs` colours with the colour-blind safe set in both; b: Studio only | **a**: one language; Forge's weapon orange and vehicle blue barely move |
| 5 | Halo 2 lift arcs before the phantom layout is decoded | a: ship *predicted* arcs from the bots' envelopes, dashed; b: draw no arc until read | **a**, and schedule the `block_28` decode as its own research slice |
| 6 | Spawn glyph | a: Halo 3's flat triangle at rest, the figure outline on selection; b: today's standing figure always | **a** |
| 7 | Arcs drawn | a: standing, running, running jump; b: standing only | **a**, vehicles off |
| 8 | Halo 3 fields the import drops (soft ceilings, VIP and infection boundaries, phantoms) | a: keep them in the import's losses file and draw them; b: leave them out until the game plays them | **a**: the view is where a designer learns what the map held |
| 9 | Script links | a: in GO6, from operands of the device and volume builtins; b: later, with the script editor | **a** |
| 10 | Far tier | a: dots and count clusters; b: hide beyond 48 units as today | **a** |

## Related

- [gametype-marker-forms.md](../../formats/game-markers/gametype-marker-forms.md), [gametype-markers.md](../../formats/game-markers/gametype-markers.md): the marker shapes and forms.
- [editor-scenario.md](editor-scenario.md): what the viewport renders.
- [inspect.md](inspect.md): the layer tree, Off and Solo, the paired game.
- [playtest.md](playtest.md): the measured layers.
- [scenario-editor.md](../../tools/scenario-edit/scenario-editor.md): block and field addresses.
- [objects.md](../../tools/h3/objects.md), [scenario.md](../../tools/h3/scenario.md): what a Halo 3 import keeps.
