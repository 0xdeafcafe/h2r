# Gameplay objects in the level view

Status: Design, GO1 through GO3 built. Studio draws compact gameplay markers over the level, expands them on hover or selection and groups distant placements into counted dots. The Function preset exposes available authored details. Later slices supply links, motion and flight previews.
Code: `crates/formats/game-markers/src/look.rs`, `kind.rs`, `shapes.rs`, `crates/tools/scenario-edit/src/gameplay_view.rs`, `gameplay_view/density.rs`, `render/gameplay_batches.rs`, `marker_view.rs`, `render.rs`, `layers.rs`, `native_view.rs`, `crates/apps/studio/src/viewport.rs`, `viewport/gameplay.rs` and `viewport/placements.rs`.
Switch: none.

| In the level view | What the designer sees |
|---|---|
| Look across the level | The game-lit scene, including sky, objects and blended materials. A spawn reads as a facing, a zone as a boundary and a machine as its model. |
| Point or select | The placement stands out against the scene. The caption identifies it. Selection exposes its handles and the fields behind its shape. |
| Pick the Function preset | A button shows its group, a platform shows its travel and a launch pad shows its destination where the data supports one. The legend distinguishes authored geometry, predictions and recorded motion. |

## What it takes after

| Reference frame | Visible cue | Studio choice |
|---|---|---|
| H1A Sapien, `h1a-sapien-c20.jpg` | Lit interior in the Game window, hierarchy and properties alongside | Keep the lighting and silhouette legible while inspecting a row. |
| H2 Sapien, `h2-sapien.jpg`, `netgame_equipment_04_large.jpg` | Small coloured wire boxes and facing handles over textured scenery. An equipment row has a selected position in the world and settings beside it. | Fine bounds, a clear selection and the same identity in the viewport and inspector. |
| H3 Sapien, `h3-sapien.jpg` | Coloured triangles and wire handles over a lit arena, with spawn folders by game type | Direction at a glance and a game type filter. |
| Reach Sapien, `hr-sapien.jpg` | Small solid pennants, hairline wire boxes and single ground outlines in the Game window | Keep one compact glyph per placement. Reveal the detailed Forge shape under the pointer or on selection. |

The supplied screenshots guide composition and visual weight. They supply neither tag semantics nor assets.

## How it works

| Stage | Existing path (**Code**) | Design |
|---|---|---|
| Scene | `Viewport::render` in `render.rs` draws available native BSPs and placed models, then the remaining scene geometry. `native_view::Lighting::Game` selects the game lighting path. Studio's `api/view.rs` (`native_stats`) reports missing models, unresolved materials and base-pass fallbacks. | Use the same camera, colour target, scene depth and lighting with annotations on or off. The Gameplay preset (`layers.rs`, `Preset::shows`) includes Structure, Sky, Fog and Objects under the annotations. Keep full game rendering as the visual target. Use the paired Game panel’s Editor camera for the reference frame. |
| Placement | Studio's `viewport/placements.rs::Placements::sync` serves the window and `api::view::draw_with`. It caches authored forms, grouped hills, model bounds and the map palette. The current layer switches select the logical objects to project and pack with `Projected::repack`. | The index holds one annotation per logical object: a hill keeps its member rows, a volume with several roles draws once in its most specific visible role, a live-linked placement has no box. Later slices add associated tags and Function records to the same index. |
| Function | Map fields, model resources, static checks and optional game traces have different owners. | Cache facts and links by document revision and source row. Build expensive paths on demand. A record carries source and units. Field values are read, computed paths predicted and game samples measured. Editor defaults carry their own label. |
| Draw and pick | The overlay pass loads scene depth and draws the layer overlays, then the gameplay batches (`render/gameplay_batches.rs`). Studio draws labels and gizmos separately. `Session::pick_filtered_linked` and `Session::pick_filtered_volume` handle placements and volumes. Projected hits identify dots and counts. These picks also name the hovered annotation (`viewport/gameplay.rs::hover_target`). | One filtered, projected set drives the gameplay batches, captions and overlay hit targets. Feed the same camera, viewport size and selection into snapshots. Keep model and volume intersection tests for world picks. |

The native editor frame and the paired game picture are separate surfaces. The paired picture supplies colour and a camera, with no scene depth for this pass (`crates/apps/studio/src/play/camera.rs`). World-render parity, including fog and object materials, belongs to [the scenario viewport](editor-scenario.md). An overlay-off comparison against the same editor camera isolates annotation errors from scene errors.

### The states

| State or mode | In the view | Interaction |
|---|---|---|
| Off | A hidden layer draws nothing: its annotations never reach the index (`gameplay_view::index`). | The layer switch turns it back on. |
| Rest | One compact glyph per placement. A start has a flat arrow and facing tick, an objective has a small solid pennant, a pad has one ground outline, an area its boundary ("Area states"), a volume its quiet zone ("Zones"), and ordinary models have thin wire boxes. Outlines are one pixel wide at up to 0.55 alpha. Only a zone's faint face rims use the fill batch. | Shapes carry the meaning at a distance. |
| Filtered | A row the outliner's filter names (`Desk::filter`, matched as the outliner matches it). An area draws its boundary brighter; anything else draws its rest shape with its wires at full alpha. Wires are 1.5 pixels (`MARKED_WIDTH`). Drawn at any distance, never in a counted dot. | The outliner and the view agree on what the filter found. |
| Active | An area live in the paired game, such as the current hill: its boundary at full strength, 1.5-pixel wires. No paired game reports its live areas yet, so `Marks::active` stays empty. | Shows where play is now without pointing at it. |
| Hover | The detailed edit mesh adds its pad, plate, team pips and zone walls where applicable. An area keeps its boundary, a little brighter, inside a thin outline in its own colour lifted toward white, with no plate ("Area states"). Outlines widen to two pixels and lighten toward white. A model's full box shows 1.5-pixel corner brackets in its family colour, lifted toward white (`bracket_edges`). | Caption gives kind, team and relevant field, such as a channel or respawn delay. Pointing at any corner of a hill hovers the hill. |
| Selected | Detailed edit mesh in white, with a two-pixel outline and applicable transform or area handles. An area keeps its boundary in its own colour inside a thin white outline, under its plate. A selected weapon, vehicle or pickup in World shows a blue silhouette. Other model boxes show two-pixel white corner brackets over a 0.3-alpha hairline of the whole box ([The gizmo](editor-scenario.md#the-gizmo)). | Inspect all relations in the Bench. Read-only and unresolved records explain why a handle is absent. |
| Boundary | An area draws Halo 2's strip in the open map's hill shader, a glow on the ground and an edge, in every state above ([gametype-marker-forms.md](../../formats/game-markers/gametype-marker-forms.md), "Boundaries as in the game"). The strip scrolls by the viewport's clock. A map with no hill shader draws an upright glow in its place, and the caption says so. | The area reads as the game's. |
| Function | A preset of its own, **Function**, beside Art, Gameplay and the others. Near objects also draw their function. | Selection already shows its own function in every preset. Keep the scene shortcut F for Frame selection (`app/shortcuts.rs`). |

`gameplay_view::Projected::repack` draws a visible annotation as selected when the selection includes any member row or its volume. The pointer can hover any member.

Selection wins over hover, hover over active and active over filtered (`gameplay_view::Marks::state`); Studio's `viewport/placements.rs` fills `Projected::marks` when the index or the filter changes. A resting annotation takes its compact shape from `Kind::rest_mesh`, an area its boundary from `Placed::boundary`, while hover and selection use `Placed::focused_mesh`, and for an area its boundary again under `Boundary::outline` and, selected, `Placed::sign_mesh`. A volume takes its zone in every state from `Placed::zone_mesh` ("Zones"). The area looks are those of [game type marker forms](../../formats/game-markers/gametype-marker-forms.md), "Area states", where the retail hill shader is cited.

#### Zones

A trigger, kill or BSP-switch volume draws as a zone (`gameplay_view::push_zone`, the meshes of [game type marker forms](../../formats/game-markers/gametype-marker-forms.md), "Zone states"): a thin outline of its edges and a glow on each face that fades from its edges to nothing a band in, never a solid box. A kill zone adds a faint diagonal hatch on its top and sides, a BSP switch an arrow on its top.

| State | Edges | Faces | Caption |
|---|---|---|---|
| Rest | 1 pixel, the tint at 0.45 | rim at 0.07 | none |
| Filtered | 1.5 pixels, the tint at 0.8 | rim at 0.1 | none |
| Hover | 2 pixels over the fringe, the tint lifted toward white | rim at 0.14 | kind and name at the zone's top centre, with its roles |
| Selected | 2 pixels over the fringe, white | rim at 0.16, still the tint | kind and name, its roles and its size (`4.0 × 6.0 × 2.0 wu`) |

A kill zone draws its faces, hatch and unselected edges at 0.8 of these (`look::ZONE_KILL_MUTE`). The tints come from the shared set: a trigger and a BSP switch sky blue (information), a kill zone vermilion (danger), a soft kill orange (a warning).

The edges' hidden part draws too, dashed at 0.35 of its alpha, with or without x-ray (`Wire::seen_through`, `render/gameplay_batches.rs`), so a zone inside a wall or under the floor still reads; that costs the wire class one more draw. The layer switches (Trigger volumes, Kill volumes, BSP switches) hide and show zones as before. The caption is `viewport/mirror.rs::label_sources`, placed at `Annotation::label_anchor`.

Collision-only surfaces (the **Collision only** layer: invisible walls, floors and ceilings) draw in the same language, in the barrier's cool grey (`look::BARRIER`): faces at `look::BARRIER_FACE` (0.07) under edges at the resting zone's 0.45, the selected surface's edges white (`viewport.rs::upload_collision`).

#### Area states

A hill, a territory and a siege zone draw in the neutral or siege colour whatever their flag's team field holds: whoever holds one in a match owns it (`Kind::area_owned`, `Placed::drawn_team`). A flag return draws in its team's colour. A bomb goal's ring is white and a hill's grey, as in the game, and the line on the ground is the marker's own colour. The edit form's pips still count the authored team.

`AreaDress` says how a view draws them: `Style::InGame` with the strips or the upright glow in their place, or `Style::Simple`, the outline and band of the shared set's "Area states" (`Placed::area_mesh`) and the full edit form on hover and selection. The style is `Layers::area_style`, one choice for Studio's own view and the marks it sends a paired game: **Areas as in the game** in **View**, or `view.layers {areas}`. It is on by default, no preset changes it, and it is remembered with what **Show** keeps drawn (`app::world_show`).

Pointed at or selected, an area as in the game draws nothing over its material:

| Piece | Hover | Selected |
|---|---|---|
| Strip and ground glow | the edit state's, in the colours they have at rest | the same |
| Outline, 1.5 pixels: the foot full over a dark fringe, the strip's top at `look::BOUNDARY_TOP` 0.4, a spawn zone's inner edge | the area's colour, lifted | white |
| Plate, post, team pips, hill corners | none | white |
| Hairlines at the area's highest and lowest, where the strip does not show them | none | white, `look::BOUNDARY_REACH` 0.3 |
| Handles and gizmo | none | drawn |

### Bounds

The Placement markers layer shows model bounds (decision 1). In the World picture a selected weapon, vehicle or equipment placement has a blue outline of its model. A respawning item's pad and timer appear on hover or when its layer is marked.

| State | Modelled object | Object without a model |
|---|---|---|
| Rest | One muted 12-edge box, centred at 35% of the model dimensions and 0.45 alpha, or the spawner's compact pad | Compact marker, authored footprint or 0.20-unit wire box |
| Hover | The whole oriented box, two pixels, in its family colour | Glyph with a thin extent where known |
| Selected | A blue silhouette for one weapon, vehicle or equipment model in World. Other models show the whole box in white, with the normal selection handles | Same glyph and extent |

`Session::placement_bounds` reads the model-space box of the scene's mesh, else the native model's. An object first placed after the map opened, which the scene has no mesh of, has the box round its collision (`ModelCollision::bounds`), and a vehicle made of a mesh file the box of that file (`Session::know_box`): the level's picture draws both, so no marker stands in their place. Selected, they show the whole box. `gameplay_view::box_corners` places its eight corners with the placement's axes, scale and position (`scene::model_to_world`, the transform `native_view::placement_matrix` gives the native renderer). An unmodelled placement without a dedicated marker uses a small wire box.

The boxes follow the Placement markers layer and each placement's layer, so the Art preset draws none. `placed_sphere` is a culling bound. Model picking in `scene.rs` tests model geometry. A missing model keeps its selectable glyph. A display box never changes a click on the mesh into a hit on empty air.

## The kinds

Offsets below name Xbox Halo 2 root blocks or fields **within a row**. Layout sources are `crates/formats/map/src/scenario_layout.rs` and `crates/formats/tag-defs-data/defs/scnr.txt` unless another reader is named. H1 and H3 conversions show what survives in the edited map. Source-only features carry a separate label.

### Players

| Placement | Rest and selection | Function and evidence |
|---|---|---|
| Player start | A flat 0.24-unit arrow and a 0.08-unit tick on the floor point along the authored yaw. Hover or selection shows Halo 3 Forge's full respawn disc with its rings and team pips. | First look draws a 60-degree floor wedge clipped against static blockers and lines to visible opposing starts. Reuse the eye height (0.6), sight range (40) and blocker test from Studio's `app/playtest_static.rs::sight`. Share structured start pairs with that check. **Look through** sets the editor camera to that eye and yaw. |
| Start use | Both uses share the resting arrow. The detailed initial-spawn form adds three plasma rings and a column above the disc. | `starting_locations` at +0x100 has position, facing +0x0c and team +0x10. The schema names four mode words at +0x14 and four use words at +0x1c. `placed_with` emits `SpawnUse::Respawn`. The retail equipment matcher has no verified start-location caller. Show authored/imported use with its source. |
| Spawn influence and starting loadout | Each respawn and initial zone draws its boundary at its outer radius, a fainter edge at its inner one and its weight in the caption, on the Spawn points layer. It is read only. Map-wide settings and loadouts belong in the inspector. | Zones: root +0x318, rows +0x50 and +0x58 (`scenario_edit::spawn_zones`). Row +0x48 contains influence type, inner and outer radii and weight, with no centre or start index. Root +0x128 holds starting equipment, mode slots and five collection references beginning at row +0x3c. A matching loadout lists its choices beside the start. |

`viewport/playtest.rs::build` draws spawn fairness as diamonds and posts, with crosses for spawn kills. Reuse its per-start measure for the selected start marker when that layer is visible. Preserve unused/stale states and the separate kill locations.

### Objectives and zones

| H2 netgame flag type | Rest | Function |
|---|---|---|
| 0 / 1, CTF stand / return | Solid pennant, 0.24 units wide by 0.18 high. A return draws the goal ring. | Join a stand to same-team returns. Label the displayed boundary's source. Route distance requires a connected navigation path. |
| 2 / 3, Assault spawn / goal | Solid pennant. A goal draws the game's goal ring, sized by its identifier-1 flags. | Show the authored bomb flags and goal area. Candidate goals carry their compatibility rule when known. |
| 4, Oddball | Team pennant | Show the map's reset-height setting (+0x318 row +0x08) when available. It is shared across the map. |
| 7 / 8, teleporter | Small tilted triangle pointing up for a sender and down for a receiver, in the portal's boundary | Show the channel links below. |
| 10, territory | The territory's boundary in the neutral colour | Show its stored area or the labelled editor default. |
| 11 through 18, hill | The hill's boundary in the neutral colour | Draw its boundary. With sequential rules, connect known successive hills. Runtime ownership and random order need variant or live evidence. |
| 6, race checkpoint | Pennant in a boundary of radius 1.5, numbered by its team field | Show its reach. |
| Other, including 5 and 9 | Team-coloured pennant. Hover or selection restores the generic flag glyph. | No inferred race route. Script-defined objectives need an explicit binding. |

Root +0x118 names the flags. Row +0x10 is type, +0x12 team, +0x14 identifier and +0x16 flags. `marker_view::flag_kind` assigns default plate/area geometry. `placed_with` prefers a document area, else groups at least three eligible corners with the same **(type, identifier)** and a valid hull. Keep stored, inferred hull and editor default distinct in the inspector. An identifier alone establishes neither play order nor a scoring radius.

Use the existing area editor for live feedback and one undo step per drag (`crates/tools/scenario-edit/src/session/area.rs`). A hull retains its member selection until explicitly converted. Moving a corner refreshes its group, including the old group when its key changes.

### Items and vehicles

| Placement | Rest and selection | Function |
|---|---|---|
| Netgame equipment at +0x120 | The resolved model sits over a 16-segment ring of radius 0.12 for a weapon or item, or a 0.36 by 0.24 rectangle for a vehicle. Without a model the pad still marks the placement. Point at the spawn or enable its layer to see the start-location cone in World. GO5 adds ghost previews. | Timer ring shows configured seconds, bounded visually at 180 s with the actual value printed. Read row +0x0e respawn, +0x10 abandon limit, +0x12 mode, +0x40 position, +0x4c orientation and +0x58 reference. Show the trigger mode and abandon field separately. |
| Item / vehicle collection | Use the first non-null entry as the representative, as `object_collision::resolve` does. Show its glyph if the model fails. | List weighted entries, variants and unresolved references from `itmc.txt` or `vehc.txt`. A zero placement override takes the signed collection delay at +0x08 when available. Label the dial as a configured delay. |
| Placed vehicle | Model and oriented bounds. Seat pips only for resolved seat markers (`unit.txt`, `scene::marker_frames`). | Draw its footprint for clearance. A turn circle requires a steering model. Only a netgame spawner has the netgame delay. |
| Weapons, equipment, crates, scenery | The ordinary placed model and compact bounds, or a small selectable wire box when the model is missing. | Preserve selection, palette resolution and live-linked model suppression. `scenario_layout::BLOCKS` owns the root offsets. |

Equipment mode matching uses `scenario_layout::game_types::{item_slots,first_match}` for the four signed slots from row +0x04, including the shared CTF/Assault codes and wildcard/exclusion slots. `RESPAWN_MODES` describes what starts a timer while the object exists. An absent object can respawn even with an unrecognised mode.

### Devices

| Kind | Rest and selection | Function and source |
|---|---|---|
| Door, machine type 0 | Model and door glyph. Show activation ring for a positive finite radius. | `devi.txt` names activation radius +0x118, delay +0x10c and `mach` hold-open time +0x120. Preview closed/open poses with a resolved position clip. Label hold-open seconds separately from travel. |
| Platform, lift or rail, type 1 | Model and up/down glyph. Scrub position from 0 to 1 in the inspector. | Sample the verified position clip, compose skeleton parents and placement, and draw the path of `mach.elevator_node` (+0x12e), end poses and rider rings. The dial may show **nominal** full-power travel, 1 / positive position rate. Power, depowered rate, acceleration and script tracks affect actual time. |
| Gear, type 2 | Model and rotation glyph | Show a wrap indicator for looping position. Draw the axis and travel only from resolved poses. A wrap bit supplies neither axis nor cycle duration. |
| Control / button | Hand glyph at the placed model or its origin. Inspector shows type, trigger, value and action string from `ctrl` +0x11c/+0x11e/+0x120/+0x124 in `devi.txt`. | Power and position membership lines. A prompt or membership supplies no use radius. |
| Gravity lift, jump pad or man cannon | Stacked chevrons. Use a direction only when a decoded field supplies one. | Launch guide, collision result and recorded ride as available. An H2 lift draws no guide until its phantom forces decode (decision 5). A moving platform has a position track and does not imply a launch. |

Sample the resolved clip at 16 normalised positions including both endpoints with `tags::anim_sample::AnimationClip::sample`. Compose its node pose and scaled placement with `native_view::posed_nodes`, then submit through `NativeObjects::place_posed`.

An unsupported codec, missing track or invalid node keeps the model and a named reason. Scrubbing changes the editor preview only.

### Volumes, sound and decals

| Kind | Rest | Function and limits |
|---|---|---|
| Trigger / kill / BSP switch | A quiet zone: thin edges and faint face rims, the kill hatch or the BSP-switch arrow ("Zones"). Hover brightens it and adds its caption; selection whitens its edges and adds its size and handles. | `volumes.rs::entry_frame` reads forward +0x0c, up +0x18, corner origin +0x24 and full extents +0x30 in a +0x108 trigger row. Kill (+0x230) and switch (+0x130) rows reference that trigger. Show all roles in the inspector and the most specific visible style once. A switch names source and destination BSP indices. |
| Parented trigger | Listed with parent name | Resolve the +0x04 object-name index and a world transform before drawing. `TriggerVolume::in_world` excludes relative frames from world drawing today. |
| Soft ceiling / soft kill | Drawn as the hard barrier it imports as (decision 8) | Soft ceilings import as hard barriers for now. Show type and ignore flags from H3 `scnr` +0x23c in the inspector. |
| Placed light / machine with a light attachment | Bulb glyph at source | H2 +0xe8/+0xf0 names `ligh` placements/palette. For sphere or frustum, resolve placement overrides, scale and tag fields as in `crates/apps/cmd-live/src/lighting/solver/lamp.rs` (`Placement::read`, `lamp`). Use the solver's shape calculation independently of bake eligibility. An object attachment needs its marker transform. The `lifi` object slot is +0xc8/+0xd0. H1 fixtures can convert to machines. |
| Sound scenery | Speaker with direction where available | +0xd8/+0xe0 holds placements/palette. In the row, shape +0x34, height +0x38, distance pair +0x3c, cone pair +0x44 and gain +0x4c describe sphere or vertical cylinder and its overrides. Draw near/far reach from each positive override, else resolve the looping sound’s bound. A cylinder uses horizontal distance between its end planes. **Hear** auditions a resolved sound permutation through Studio’s `sound.play`. See `crates/games/h3-convert/src/scenario.rs` (`sound`, `sound_placement`) and `sound_scenery.rs` for the H2 output and tag bounds. |
| Decal | Square aligned to authored yaw/pitch | Root +0x138 holds palette index, two signed rotation bytes and position. +0x140 holds the palette. `deca.txt` defines a radius **pair** at +0x10. Draw the footprint range. Projection depth requires its own field. H3 decals baked into the structure have no independently selectable H2 decal row. |

## Links

| Relation | Resolution | Drawing |
|---|---|---|
| Channel | Every sender to every receiver with the same signed identifier. The flag join works without a nav mesh (`crates/live/bots/src/autonav/traversals.rs`). | Directional sender-to-receiver line. An unmatched end names the channel. |
| Device group | H2 `tags::object::OBJECT_TYPES` gives machine +0xa8/+0xb0, stride 0x48, and control +0xb8/+0xc0, stride 0x44. Groups at +0xa0 have stride 0x28. Signed row words +0x34/+0x36 are power/position, with -1 meaning none (`crates/games/h1-campaign/src/scenario.rs`, `H2_DEVICE_FIELDS` and its writer). | Resolve the control's group to each participating device and label both endpoint roles. Membership is an undirected relation. Give a direction only to a verified action. Invalid index or wrong palette group gives a gap. |
| Script operand | Walk `hs::Scenario::read` and `Scenario::expression` from script roots. Resolve typed literal operands of supported device setters and volume tests to a scenario object name or volume index. | List the script name, call and operand on the placement. Show a world line only for two resolved spatial endpoints with a known relation. Co-occurrence in a script supplies no causal edge. Computed operands stay unresolved. |
| Parent | Resolve a volume's parent through `scenario_layout::OBJECT_NAMES`, object type and placement index. | Dashed transform link when both endpoints are located, otherwise an inspector reference. |

## Launch arcs

| Evidence | Display | Required inputs |
|---|---|---|
| Read | Solid arrow or wire push volume | A decoded shape, transform and supported force fields, with units and player applicability. H2 `phmo.txt` has the materials block at +0x40, material **row** phantom index +0x08 and the phantom types at +0x28 (stride 0x68, push terms named but their force semantics unchecked; collision.md "Phantom types"). None of these alone gives a launch vector. |
| Predicted route | Not drawn for H2 lifts (decision 5): nothing until the phantom forces are decoded, GO8's evidence gate. | The bots' `lift_kind` and `lift_link` edges supply endpoints only, with no flight time, entry velocities or apex. |
| Predicted flight | Dashed arc, labelled entry, apex, ticks at 0.25 s and first contact. Separate standing, running and running-jump lines where their start velocities are known. | Use the supported shape, player profile, local axes, velocity caps, force flags and map gravity. Step at 30 Hz for the preview. Sweep segments against collision, stop at first hit or 10 s. Show walkable only for a supported surface outside kill volumes. A timeout ends open. Even with read coefficients this is a prediction. |
| Measured ride | Thin white polyline beside the estimate, with sampled times | One attributed actor in one continuous game trace, from entry at this pad through exit and landing. Show the trace interval and map revision. Traffic heat cells supply no actor trajectory. |

The passive overlay above reads the map. Studio's launcher tool
([editor-scenario.md](editor-scenario.md), "Launchers") is separate: it
draws the arc an author asks for, to a picked target, and writes the turn
and the phantom speed that should give it.

H3 `phmo.txt` has a phantom-types block at +0x34 with centre, axis, direction and orbit terms. Source fields require shape binding and force semantics. Where conversion drops push, the inspector says **source only, no push in play**. A predicted arc never promotes an unsupported source effect into gameplay.

## Colour

| Family | Colour cue | Shape cue |
|---|---|---|
| Starts and owned objectives | Authored team colour, else neutral | Floor arrow or pennant. Hover and selection reveal the detailed marker and its 1 to 8 team pips. |
| Items / vehicles | Orange / blue | Single pad outline, with the item silhouette or vehicle wedge in the detailed form |
| Devices / travel | Bluish green / sky blue, with amber senders | Door, platform arrows, hand, bulb / directional chevrons |
| Trigger / danger / soft boundary / barrier | Sky blue / vermilion, muted / orange / cool grey | A zone's edges and face rims; a kill zone's hatch, a BSP switch's arrow |
| Sound / decal | Reddish purple | Speaker / surface square |
| Selection / measurement | White | Selection box with handles / thin trace with time marks |

One colour-blind-safe set serves Forge and Studio (decision 4): the Okabe-Ito swatches in `game_markers::look::set`, display sRGB, with `look::to_linear` for a drawer that blends in linear light. `look::Family` holds the family colours; `gameplay_view::family_of_block` and `family_of_layer` map a placement to its family. The kinds' colours are listed in [game type markers](../../formats/game-markers/gametype-markers.md), "Colours".

Studio uses the authored team colour for a resting glyph, including team-owned teleporters, but not on an area no team owns ("Area states"). A marker without a valid team uses its neutral or kind colour.

`viewport::gameplay::map_palette` reads the multiplayer globals' team colour block (`matg` +0x16c, `mulg` universal +0x10), the one the game hands Forge, over the shared stand-ins (`look::TEAMS`) for a team the map lacks. Neutral is Halo 3 Forge's spawn and plasma blue, the set's sky blue.

| Detailed edit shape (hover or selection) | What it says without hue | Source |
|---|---|---|
| Respawn disc of 0.25: rim with a glow band, a ring at 0.1 round a faint centre, chevron ahead to 0.42 | facing | Halo 3 Forge (decision 6) |
| Initial spawn: the disc, three plasma rings to 0.75 and a column of light | first spawn | Halo 3 Forge |
| Stake at a hill's, territory's or site's centre inside the boundary | zone centre | Halo 3 Forge |
| Start-location cone at an item spawner's home, about a grenade | where the item comes back | Halo 3 Forge |
| Teleporter sender arrow up, receiver arrow down | direction of travel | ours |
| Team pips: team n draws n + 1 opaque diamonds behind the body, edit form only (`Marker::pips`) | team | ours |
| Hatched kill faces, arrow on a BSP switch's top | danger, switch | ours |

A dark fringe (`look::FRINGE` at 0.45 alpha, one pixel past each side) runs under each expanded (hovered or selected) wire, drawn before the annotation's wires in the wire class (`gameplay_view::fringe`). Resting glyph faces carry the marker colour at full opacity. The detailed form shades its faces by their angle to the floor (`GLYPH_SHADE`). The `markers.render` form sheets (`teams: "all"`, `background: dark|bright`) show every team and neutral in both forms on both floors.

## Density

| Rule | Design default |
|---|---|
| Game type | All modes show (decision 3). The owner narrows the filter to a game type; then proven nonmatches fade to quarter alpha with no fill, and Hide others removes them from overlay picking too. Shared or unknown objects stay visible. |
| Tiers | Under 48 world units, keep the compact resting glyph or ground outline. Under 24, nearby captions and Function details are eligible. From 48, three-pixel dot. Near captions and Function details fade from 18 to 24 units. The resting shape fades into its dot from 42 to 48. An area whose boundary covers more than 4 to 8 pixels keeps its shape at any distance, with a firmer, wider edge and no dot. Hover and selection keep near detail when visible. These are new annotation distances. `PLATE_MAX_SCALE` caps plate scale and `PLATE_HIDE` hides the plate only. |
| Clusters | Group far dots of the same kind and team in 40-pixel screen cells. Show a count, click to frame member bounds, resolve ties by stable row order. Disable clustering in a top view narrower than 60 world units. |
| Budget and priority | Selected, hovered, then nearest visible, with row ID as tie-break. At most 64 flight arcs and 128 relation lines per frame including selection. The inspector still lists every relation and reports omitted draws. A camera inside a volume sees its floor outline. |
| Legend and labels | Solo a kind while preserving the scene and restore the preceding visibility on exit. All labels makes near captions eligible. Keep Studio's occlusion, overlap and count caps (`viewport/mirror.rs::mark_occluded`, `declutter`). |

## Staying light over the render

| Cost | Existing path (**Code**) | Design and acceptance |
|---|---|---|
| Draw calls | The gameplay annotations draw in three classes (`render/gameplay_batches.rs`): fills and glyphs through the overlay face pipelines, wires as instanced quads a set number of pixels wide plus a pixel of feather each side, whose fragments take their coverage from the distance to the centre line, so edges fade over one pixel. One draw per nonempty class, 0 to 3, and one more each with x-ray; without x-ray, one more for the wires when a zone's edges are uploaded, which draws only their hidden dashes (`Batches::draws`). A triangle under `GLYPH_ALPHA` is a fill, else a glyph. Other layers keep `Viewport::set_layer_overlay`'s per-layer buffers. | GO2 adds fringe, dashes and pips to the same classes. Count the construction grid, collision, nav, playtest, model parts and UI separately. |
| Depth and blend | The overlay pass loads colour and the scene depth **attachment**. Visible uses less-or-equal, hidden uses greater, with depth writes disabled. `native_view::DEPTH_RULE` supplies the native depth convention. Optional edge antialiasing runs after overlays. | Use the same depth mapping for expanded primitives. Order fills before outlines and glyphs, scale hidden alpha in the occluded variant. Include the gameplay batches when deciding whether to store scene depth and open the pass. Zero visible instances add zero draws. |
| CPU and uploads | The window caches authored inputs by placement revision and the palette by tag revision. Camera and hover changes repack annotations and refresh caption occlusion. Each GPU batch uploads its changed range. Collision, navigation, playtest layers and model instances have separate upload conditions. | Cache immutable shapes and indices, retain growing CPU/GPU instance buffers, update changed ranges. Camera, hover and filter changes reproject/repack visible rows without parsing tags or rebuilding unrelated layers. Recompute hulls, links and paths on changes to their inputs, including undo, map reload, tag content, collision, nav or gravity. |
| Clustering, captions and trails | Screen labels are separate from GPU marker meshes. A single transparent batch can still cover most of the picture. | Cull behind-camera/offscreen bounds first, bin in screen cells and bound path samples, labels and relation expansion. Record visible instances, vertices, uploaded bytes, draws and skipped details. Exercise overlapping near volumes as well as many distant dots. |
| Models and transparency | `NativeObjects::place` supports highlight. `native_render::model_gpu::GpuModels::encode` submits indexed model parts. A highlight does not give a model half opacity. | Ghosts replace the source model for an item preview. Endpoint ghosts add separately counted model draws. Use sorted alpha blending, depth test on, writes off. Keep cut-outs. The tool options' **Transparent geometry** switch gates blended scene batches and the native sorted transparent passes. Cut-outs retain their alpha test, and structure picking uses the same geometry in either setting. The selection tree still reaches a placement behind glass. |
| Timing | No measured annotation budget. | **Design target** at 1920×1080 with 2,000 annotations: p95 added CPU under 0.3 ms and GPU under 0.5 ms. Compare warmed identical scene/camera sequences with gameplay annotations off/on. Time planning and uploads, timestamp GPU work where supported, and report added model draws and end-to-end frame delta separately. |

Record adapter, backend, commit, build profile, lighting, AA, visible composition and sample count with p50/p95 in a dated Studio note. Run static, moving-camera, drag, x-ray and Function cases. Report an unavailable GPU timer as unavailable. PNG readback and first-load costs have separate timings.

## Interfaces

| Surface | Contract |
|---|---|
| `Layers`, View menu | Extend the existing layers and their counts. `LayerId::Placement(Machines)` and `Placement(SoundScenery)` already have rows. Use read-only rows for controls, lights, decals and script game type zones until their edit contracts exist. Function is a preset (decision 2). Filter and hide-others are view settings. Model bounds follow the Placement markers layer (decision 1). Presets and Solo preserve their meaning. |
| Existing Studio API | `view.layers` reads/applies layer state atomically. It accepts the Function preset, Solo and the scene transparency switch. `view.snapshot` draws the scene. `markers.list` gives the resting marker's bounds and primitive counts alongside its member rows. `markers.render` is a map-free sheet of the detailed edit and play forms, or with `areas` of the areas as this view draws them, in the open map's material. Use snapshots for placement-dependent links, paths and ghosts. |
| Proposed `view.annotations` | Read the open map with optional kind/layer filters and a bounded cursor. Return map revision, logical ID, members, roles, tier and grade. Pin camera, viewport size, filters and revisions for each page sequence. Reject a stale cursor. |
| Proposed `view.function` | Accept revision and annotation ID. Return typed values with units, targets, samples and origin or an explicit unavailable reason. Reject an unknown ID or stale revision. |
| `view.stats` extension | The `gameplay_overlay` object reports the evaluated frame’s viewport, projection, near/middle/far logical counts, clusters, actual batch counts and uploads. It is null before rendering or after its inputs go stale. Later slices add requested/drawn/skipped Function details and grouped gaps. |

Implement the new reads in Studio's `api/view.rs`, register method descriptions and dispatch in `api/mod.rs` and constants in `crates/apps/studio-proto/src/lib.rs`. Document them in [the API method list](agent-api/agent-api-methods.md) when callable. Existing `view.layers`, `view.stats` and `markers.*` clients keep their response fields.

## Rules and limits

| Source | Boundary |
|---|---|
| Edited H2 map | Reject truncated rows, wrong tag groups, non-finite dimensions and invalid references per record. Keep the rest of the map drawable and expose the reason on the object. Index-based IDs are scoped to a document revision. |
| Converted H1 / H3 | Prefer the emitted H2 placement and its actual behaviour. H3 `scenario::convert` writes hill corners and territory flags. It drops respawn zones, Juggernaut and VIP destinations, and Infection havens. Preserve their original shape and height only when bound to source metadata. H3 `mach` and `ctrl` convert to static machines without their groups. H1 campaign conversion can keep controls and write power/position groups (`h1-campaign/src/scenario.rs`). |
| Script game type zones (decision 8) | VIP and Infection are script game types. Their zones are string IDs a `.rules` script names, drawn as generic labelled zones with the ID as the caption. Soft ceilings import as hard barriers. |
| Import evidence | H3 crate boundaries use row +0x8d (shape), +0x9c (width/radius), +0xa0 (length), +0xa4/+0xa8 (heights). Scenery uses a different layout. `crates/games/h3-map/src/defs/scnr.txt` and `crates/games/h3-convert/src/scenario.rs` own these facts. `crates/games/h3-import/src/h3_store_level.rs` writes grouped loss **messages**. They lack the placement data needed to draw a boundary. New game-specific decoding belongs in a game crate under [multi-game.md](../../dev/multi-game.md). |

## Slices

The tests below specify acceptance for each proposed slice. A missing capability has a visible, testable outcome.

| # | Depends on | Build | Acceptance |
|---|---|---|---|
| GO1 (built) | Existing viewport | Index current markers, model bounds and volumes. Draw rest, hover and selection via three batch classes in `render.rs` and the shared Studio placement upload. Include sky/fog in Gameplay. Add draw/upload counters. | Three non-collinear corners of one hill produce one outline, a dual-role volume draws once, an unknown flag keeps its glyph. Same-camera off/on wall fixture preserves scene pixels outside annotations and shows hidden strokes only with x-ray. Test all four batch counts (0 through 3), both depth paths and x-ray bounds. Record the 2,000-row baseline. |
| GO2 (built) | GO1 | Add family colours and edit glyphs in `game-markers`, resolve the map palette in Studio, and add team pips, hazard hatch and selection fringe. | Inspect edit/play form sheets for all teams plus neutral on bright/dark backgrounds. In greyscale the start marker has a facing, sender/receiver point opposite ways and kill/trigger differ. Existing play geometry and authored team mapping pass their fixtures. |
| GO3 (built) | GO1 | Add the density rules, the Function preset, the scene transparency toggle, and filtered hit testing in Studio. Split camera-only uploads from world overlays. | At 24/48 units check tier boundaries, selected priority and a 40-pixel cell split. Hide/solo agrees with picking, snapshots and count totals. A camera move adds zero tag reads or collision uploads. Test blended geometry on/off on native and scene paths, including cut-outs. |
| GO4 | GO2, GO3 | Add Forge-style start markers, first-look wedge/camera, mode-aware captions, objective outlines and live area handles. Share static sight results and draw the measured fairness layer once. | Two opposing starts separated by a wall lose the sightline. Rotation turns the wedge. Unknown use stays visible. A stored area wins over a hull, a corner drag updates only its group, undo restores it. A global weight row creates no spatial zone. |
| GO5 | GO2, GO3 | Resolve item/vehicle model, weighted entries and timer. Add the ghost draw path and seat-marker preview. | Zero override resolves collection seconds. An unresolved reference retains its pad. A two-entry collection lists both weights. An opaque wall hides a ghost behind it. In front, the ghost blends once, preserves cut-outs and replaces the solid model. Count draws for a multi-part model. |
| GO6 | GO1, GO3 | Read controls and device groups without enabling new binary writes. Index channel, group, parent and literal HS references. Expose links on hover and in the inspector. | One sender and two receivers on its channel give two arrows. Cross-role group membership is labelled. Group -1, invalid indices, dynamic script operands and a missing parent produce no invented endpoint. Editing a channel and undo both update its neighbours. |
| GO7 | GO5, GO6 | Bind a machine position clip, reuse posed node rendering for scrubbing, path, endpoint ghosts and timing labels. Ship static device forms when no binding exists. | A fixture with a rotated parent and a scaled placement reaches both authored endpoints. A door shows hold-open time, zero rate omits a nominal duration, and a missing clip leaves a selectable model. Scrubbing leaves the document and paired game untouched. |
| GO8 | GO3 | Add the bounded flight predictor for a declared directional push, with supported shape, gravity, player profile and collision inputs. H2 lifts wait for decoded phantom forces. | An H2 lift with undecoded forces draws no guide. A known push fixture yields distinct standing/running/jump predictions, stops at wall contact, marks a kill landing and caps a no-contact path. Missing or unsupported forces return a reason. H2 phantom decoding has its own evidence gate. |
| GO9 | GO1, GO3 | Add ambient and volume readers in small passes: trigger roles, placed lights, sound, decal footprints, then script game type zones. Keep read-only handles distinct. | One multiply referenced trigger has one box. Check a custom-range lamp, a cylindrical sound override and decal radius bounds. A converted VIP or Infection zone draws as a generic labelled zone under the string ID its `.rules` script names. A soft ceiling draws as its hard barrier. |
| GO10 | GO1, GO3 | Publish the annotation and Function reads, layer options and frame stats. A kind's Function data joins when its producer lands. | Method discovery lists each new read. A synthetic map verifies pagination, stale IDs, atomic rejection of invalid options and an unavailable function. Perspective snapshot, API member IDs and draw counts agree for the same view. Keep the map-free form-sheet test. |
| GO11 | GO8, GO10 | Attach a paired game's timestamped ride to an identified pad using `trace.start`, `trace.stop` and paged `trace.read`. Bind actor, map/build revision, entry and landing. | A continuous, attributed fixture gains a measured line beside its prediction. A changed map, missing tick, swapped actor or ambiguous entry yields no measured ride. Verify one actual ride through the game API and repeat the Function timing case. |

## Evidence

| Claim | Code or existing test |
|---|---|
| GO1: one hill outline, a dual-role volume once, an unknown flag's glyph, bounds at rest and on hover | **Test** `gameplay_view::tests::{three_corners_of_a_hill_make_one_outline,a_dual_role_volume_draws_once,an_unknown_flag_keeps_its_glyph,model_bounds_rest_small_and_muted_and_grow_on_hover,batch_classes_count_the_draws}` |
| Areas as in the game: strip, glow and edge, the glow in the strip's place, colours, far reading, goal size flags, spawn zones, the focused outline | **Test** scenario-edit `gameplay_view::tests::{a_focused_area_keeps_its_material_under_a_thin_outline,a_focused_teleporter_keeps_its_arrow,a_hill_as_in_the_game_is_its_strip_its_glow_and_its_edge,a_view_with_no_strips_stands_a_glow_in_their_place,every_area_flag_draws_a_strip_in_its_colour,a_spawn_zone_hovers_and_is_never_selected,density::a_wide_area_reads_from_far_away}`, `marker_view::tests::{a_goal_takes_its_ring_from_its_size_flags,a_teams_second_goal_is_its_second_flag_and_takes_identifier_two,a_goal_counts_only_in_the_rules_its_bits_name,a_race_checkpoint_is_numbered_by_its_team_field}`, `game_markers` `boundary::tests`, Studio `api::tests::markers_tests::markers_list_gives_the_spawn_zones_and_each_areas_material` |
| GO1: off/on scene pixels, x-ray, batch counts, both depth paths | **Test** `render::gameplay_batches::tests::{annotations_keep_the_scene_and_show_hidden_strokes_only_with_xray,annotations_test_depth_against_the_native_floor}` |
| Zones: per-kind tint, per-state edges and faces, no opaque face, hatch on kill alone, the muted kill | **Test** `game_markers` `volume_look::tests::{each_kind_has_its_tint_from_the_shared_colours,each_state_has_its_edges_and_faces,no_state_draws_an_opaque_face,a_box_face_glows_only_round_its_rim,only_a_kill_zone_is_hatched,a_kill_zone_is_muted}` |
| Zones in the level view: rest, filtered, hover and selected edges, fringes and faces; hidden edges dashed without x-ray | **Test** `gameplay_view::tests::a_dual_role_volume_draws_once`, `render::gameplay_batches::tests::{a_zone_edge_behind_the_scene_draws_dashed_without_xray,the_wire_shader_with_zone_dashes_validates}` |
| GO2: one shared set, greyscale facing, opposite teleporter arrows, kill unlike trigger, pips | **Test** `game_markers` `tests::{every_marker_colour_is_a_swatch_of_the_shared_set,in_greyscale_a_spawn_has_a_facing,in_greyscale_sender_and_receiver_point_opposite_ways,in_greyscale_kill_and_trigger_differ,team_pips_count_the_team_in_the_edit_form}`; play geometry unchanged in `every_kind_has_its_lines_faces_and_bounds` |
| Compact Studio geometry and batch counts | **Test** `game_markers::tests::resting_glyphs_keep_the_facing_and_authored_footprint`, `gameplay_view::tests::a_resting_spawn_is_one_solid_arrow_and_a_facing_tick` |
| GO2: fringe and family colours | **Test** `gameplay_view::tests::{three_corners_of_a_hill_make_one_outline,model_bounds_rest_small_and_muted_and_grow_on_hover,family_colours_are_the_shared_sets}` |
| GO2: the map palette and the form sheets | **Test** Studio `viewport::gameplay::tests::the_map_palette_takes_the_maps_team_colours`, `api::tests::markers_tests::form_sheets_of_every_team_read_on_bright_and_dark` (needs a GPU) |
| GO3: 24/48-unit boundaries, fades, three-pixel dots, 40-pixel cells, narrow top views and selection priority | **Test** `gameplay_view::tests::density::{boundaries_crossfade_and_keep_a_three_pixel_dot,clusters_split_at_forty_pixels_by_kind_and_team,focused_rows_keep_near_detail_and_selection_draws_last,culling_preserves_the_floor_of_an_enclosing_volume}` |
| GO3: click to frame cluster members | **Test** Studio `viewport::gameplay::tests::framing_a_cluster_keeps_its_members_in_both_projections` |
| GO3: visibility, picking, counted clusters and snapshot pixels | **Test** Studio `api::tests::markers_tests::filtered_snapshots_picks_and_tier_counts_agree`, `viewport::mirror::tests::captions_fade_with_their_marker_and_hover_reveals_far_detail` and scenario-edit `layers::tests::solo_is_reversible_and_keeps_scene_placement_switches` |
| GO3: camera-only uploads | **Test** Studio `viewport::placements::tests::camera_motion_repacks_without_tag_reads_or_collision_uploads`, scenario-edit `gameplay_view::tests::density::repacking_reuses_storage_and_drops_stale_hits` and `render::gameplay_batches::tests::gameplay_uploads_only_the_changed_words` |
| GO3: blended passes and cut-outs with transparency on/off | **Test** scenario-edit `tests::hiding_scene_transparency_keeps_cutouts` and `native_view::tests::hiding_native_transparency_keeps_cutouts` (GPU fixtures) |
| GO1: the 2,000-row CPU baseline | **Test** `gameplay_view::tests::two_thousand_rows_baseline` (ignored; run with `--ignored --nocapture`) |
| Grouped hills, explicit areas, modelled pads and generic glyphs | **Test** `marker_view::tests::{a_hills_corners_give_one_hill,a_flag_with_an_area_is_one_hill_at_the_flag,a_modelled_item_keeps_its_pad_and_an_unread_flag_keeps_its_glyph}` |
| Game type matcher, respawn conditions and collections | **Code** `crates/formats/map/src/scenario_layout.rs`, `crates/formats/tag-defs-data/defs/itmc.txt` and `vehc.txt` |
| Device placement, tags and pose | **Code** `crates/formats/tags/src/object/mod.rs`, `crates/formats/tag-defs-data/defs/devi.txt`, `crates/formats/tags/src/anim_sample.rs` and `native_view.rs` |
| Render order, filter and picking | **Code** `crates/tools/scenario-edit/src/render.rs`, `layers.rs`, `scene.rs`, Studio's `viewport.rs`, `viewport/mirror.rs` and `api/view.rs` |
| Map conversions, bot edges and actor traces | **Code** `crates/games/h3-convert/src/objects.rs`, `scenario.rs`, `decals.rs`, `crates/live/bots/src/autonav/traversals.rs` and `crates/extensions/agent/src/trace.rs` |

## Not verified

| Open point | Evidence that closes it |
|---|---|
| Full-frame fidelity of the offline view | Matched-camera editor and paired-game captures with overlays off. Compare sky, fog, lit surfaces, transparents and posed models before judging annotations. |
| Unknown H2 start-mode semantics, unhandled flag meanings and device clip bindings | A retail reader/track selection and matching disc fixture per meaning. Keep the raw value or static form meanwhile. |
| H2 phantom coefficients, shape binding and actual launch timing | A checked field reader, a collision fixture and an attributed game trace for the same placement. |
| Script game type zones and push volumes | A converted map whose `.rules` script names its zones, and decoded push forces with a valid placement transform. |
| Cost and readability on a dense map | The 2,000-row baseline recorded in a dated Studio note, GO1 and GO11 timings plus a near/far, x-ray and Function capture at the working viewport size. |

## Decisions

The owner's picks (2026-12-06):

| # | Question | Pick |
|---|---|---|
| 1 | Model bounds | Draw a muted compact box at rest for an ordinary placed model. A spawner uses its pad. Hover shows the full box in its family colour. |
| 2 | Function control | A preset of its own, **Function**, beside Art, Gameplay and the rest. |
| 3 | Initial game type | All modes shown; the owner narrows the filter. |
| 4 | Family colours | One colour-blind-safe set shared by Forge and Studio, replacing today's colours in both. |
| 5 | H2 lift before force decoding | Nothing drawn for H2 lifts until the phantom forces are decoded (GO8's evidence gate). |
| 6 | Spawn and placement glyphs | Copy Halo 3 Forge's marker shapes. Give Studio's resting glyphs Reach Sapien's size and line weight. Reveal the full Forge shapes on hover or selection. |
| 7 | Player flight previews | Standing, running and running jump; vehicles off. |
| 8 | Dropped H3 features | VIP and infection zones are script game types: their zones are string ids a `.rules` script names, drawn as generic labelled zones. Soft ceilings import as hard barriers for now. |
| 9 | Script references | Direct, typed operands in GO6. |
| 10 | Distant placements | Dots and counted clusters. |

## Related

[Marker forms](../../formats/game-markers/gametype-marker-forms.md) · [Game type markers](../../formats/game-markers/gametype-markers.md) · [Inspect](inspect.md) · [Playtest](playtest.md) · [Scenario layout](../../tools/scenario-edit/scenario-editor.md) · [H3 objects](../../games/h3/objects.md) · [H3 scenario conversion](../../games/h3/scenario.md) · [Game trace API](../../extensions/agent/agent-api-checks.md)
