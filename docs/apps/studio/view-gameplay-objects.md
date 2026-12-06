# Gameplay objects in the level view

Status: Design. Studio draws the level, models and game type markers. This design adds Sapien-style placement bounds and a Function overlay to that view.
Code: `crates/tools/scenario-edit/src/marker_view.rs`, `render.rs`, `layers.rs`, `native_view.rs` and `crates/apps/studio/src/viewport.rs`.
Switch: none.

| In the level view | What the designer sees |
|---|---|
| Look across the level | The game-lit scene, including sky, objects and blended materials. A spawn reads as a facing, a zone as a boundary and a machine as its model. |
| Point or select | The placement stands out against the scene. The caption identifies it. Selection exposes its handles and the fields behind its shape. |
| Turn on Function | A button shows its group, a platform shows its travel and a launch pad shows its destination where the data supports one. The legend distinguishes authored geometry, predictions and recorded motion. |

## What it takes after

| Reference frame | Visible cue | Studio choice |
|---|---|---|
| H1A Sapien, `h1a-sapien-c20.jpg` | Lit interior in the Game window, hierarchy and properties alongside | Keep the lighting and silhouette legible while inspecting a row. |
| H2 Sapien, `h2-sapien.jpg`, `netgame_equipment_04_large.jpg` | Small coloured wire boxes and facing handles over textured scenery. An equipment row has a selected position in the world and settings beside it. | Fine bounds, a clear selection and the same identity in the viewport and inspector. |
| H3 Sapien, `h3-sapien.jpg` | Coloured triangles and wire handles over a lit arena, with spawn folders by game type | Direction at a glance and a game type filter. |
| Reach Sapien, `hr-sapien.jpg` | Dense overlapping handles, outlined objects and an in-world caption | Keep captions local to the pointer and simplify distant marks. |

The supplied screenshots guide composition and visual weight. They supply neither tag semantics nor assets.

## How it works

| Stage | Existing path (**Code**) | Design |
|---|---|---|
| Scene | `Viewport::render` in `render.rs` draws available native BSPs and placed models, then the remaining scene geometry. `native_view::Lighting::Game` selects the game lighting path. Studio's `api/view.rs` (`native_stats`) reports missing models, unresolved materials and base-pass fallbacks. | Use the same camera, colour target, scene depth and lighting with annotations on or off. Gameplay includes Structure, Objects, Sky and Fog. Its current `Preset::shows` excludes Sky and Fog. Keep full game rendering as the visual target. Use the paired Game panel’s Editor camera for the reference frame. |
| Placement | Studio's `viewport::upload_placements` serves the window and `api::view::draw_with`. It filters with `Layers::placement`, calls `marker_view::placed_with`, draws models and leaves unhandled rows to the generic glyph path. | Build the annotation index from the open **edited** scenario, associated tags and document areas. Preserve a hill's member rows, a volume's roles and a live-linked placement's identity. Emit one visible form per logical object. |
| Function | Map fields, model resources, static checks and optional game traces have different owners. | Cache facts and links by document revision and source row. Build expensive paths on demand. A record carries source and units. Field values are read, computed paths predicted and game samples measured. Editor defaults carry their own label. |
| Draw and pick | `Viewport::draw_overlays` loads scene depth. Studio draws labels and gizmos separately. `Session::pick_visible_linked` and `pick_volume` handle placements and trigger volumes. | One filtered, projected set drives the gameplay batches, captions and overlay hit targets. Feed the same camera, viewport size and selection into snapshots. Keep model and volume intersection tests for world picks. |

The native editor frame and the paired game picture are separate surfaces. The paired picture supplies colour and a camera, with no scene depth for this pass (`crates/apps/studio/src/play/camera.rs`). World-render parity, including fog and object materials, belongs to [the scenario viewport](editor-scenario.md). An overlay-off comparison against the same editor camera isolates annotation errors from scene errors.

### The four states

| State or mode | In the view | Interaction |
|---|---|---|
| Rest | Kind glyph or model. Thin outlines at 0.55 alpha, floor edges and corner posts on zones. Rest fill at most 0.08. | Shapes carry the meaning at a distance. |
| Hover | Brighter two-pixel outline, short caption, nearest known relation. | Caption gives kind, team and relevant field, such as a channel or respawn delay. |
| Selected | White outline, applicable transform or area handles, function detail. | Inspect all relations in the Bench. Read-only and unresolved records explain why a handle is absent. |
| Function | A toggle in Studio's Overlays picker. Near objects also draw their function. | Selection already shows its own function. Keep the scene shortcut F for Frame selection (`app/shortcuts.rs`). |

### Bounds

| Bounds picker | Modelled object | Object without a model |
|---|---|---|
| Off | Model and normal selection handles | Kind glyph or authored volume |
| Bodiless and hover (default) | Box on hover or selection | Glyph with a thin extent where known |
| All | Thin oriented box on every visible model | Same glyph and extent |

Transform the local model bounds' eight corners with `native_view::placement_matrix`. `placed_sphere` is a culling bound. Model picking in `scene.rs` tests model geometry. A missing model keeps its selectable glyph. A display box never changes a click on the mesh into a hit on empty air.

## The kinds

Offsets below name Xbox Halo 2 root blocks or fields **within a row**. Layout sources are `crates/formats/map/src/scenario_layout.rs` and `crates/formats/tags/src/defs/scnr.txt` unless another reader is named. H1 and H3 conversions show what survives in the edited map. Source-only features carry a separate label.

### Players

| Placement | Rest and selection | Function and evidence |
|---|---|---|
| Player start | Flat triangle on a pad along authored yaw, team pips. Selection adds the existing 0.7-world-unit figure scale (`game-markers/src/kind.rs`). | First look draws a 60-degree floor wedge clipped against static blockers and lines to visible opposing starts. Reuse the eye height (0.6), sight range (40) and blocker test from Studio's `app/playtest_static.rs::sight`. Share structured start pairs with that check. **Look through** sets the editor camera to that eye and yaw. |
| Start use | Double ring for a known initial-only start in the active mode. Unknown use keeps a single ring. | `starting_locations` at +0x100 has position, facing +0x0c and team +0x10. The schema names four mode words at +0x14 and four use words at +0x1c. `placed_with` emits `SpawnUse::Respawn`. The retail equipment matcher has no verified start-location caller. Show authored/imported use with its source. |
| Spawn influence and starting loadout | A source zone with known transform and extents draws its boundary. Map-wide settings and loadouts belong in the inspector. | Root +0x318, row +0x48 contains influence type, inner and outer radii and weight, with no centre or start index. Root +0x128 holds starting equipment, mode slots and five collection references beginning at row +0x3c. A matching loadout lists its choices beside the start. |

`viewport/playtest.rs::build` draws spawn fairness as diamonds and posts, with crosses for spawn kills. Reuse its per-start measure for the selected triangle when that layer is visible. Preserve unused/stale states and the separate kill locations.

### Objectives and zones

| H2 netgame flag type | Rest | Function |
|---|---|---|
| 0 / 1, CTF stand / return | Team pennant / capture plate | Join a stand to same-team returns. Label the displayed boundary's source. Route distance requires a connected navigation path. |
| 2 / 3, Assault spawn / goal | Bomb diamond / target ring | Show the authored bomb flags and goal area. Candidate goals carry their compatibility rule when known. |
| 4, Oddball | Ball on a pad | Show the map's reset-height setting (+0x318 row +0x08) when available. It is shared across the map. |
| 7 / 8, teleporter | Sender arrow up / receiver arrow down, with channel | Show the channel links below. |
| 10, territory | Numbered pennant and floor outline | Show its stored area or the labelled editor default. |
| 11 through 18, hill | Crown and hill number from flag type minus ten | Draw its boundary. With sequential rules, connect known successive hills. Runtime ownership and random order need variant or live evidence. |
| Other, including 5, 6 and 9 | Generic placement glyph and raw type | No inferred race route. Script-defined objectives need an explicit binding. |

Root +0x118 names the flags. Row +0x10 is type, +0x12 team, +0x14 identifier and +0x16 flags. `marker_view::flag_kind` assigns default plate/area geometry. `placed_with` prefers a document area, else groups at least three eligible corners with the same **(type, identifier)** and a valid hull. Keep stored, inferred hull and editor default distinct in the inspector. An identifier alone establishes neither play order nor a scoring radius.

Use the existing area editor for live feedback and one undo step per drag (`crates/tools/scenario-edit/src/session/area.rs`). A hull retains its member selection until explicitly converted. Moving a corner refreshes its group, including the old group when its key changes.

### Items and vehicles

| Placement | Rest and selection | Function |
|---|---|---|
| Netgame equipment at +0x120 | Show the resolved model at half opacity over its pad, with a kind-coloured rim. Selection shows it solid. An unresolved model keeps a selectable glyph. | Timer ring shows configured seconds, bounded visually at 180 s with the actual value printed. Read row +0x0e respawn, +0x10 abandon limit, +0x12 mode, +0x40 position, +0x4c orientation and +0x58 reference. Show the trigger mode and abandon field separately. |
| Item / vehicle collection | Use the first non-null entry as the representative, as `object_collision::resolve` does. Show its glyph if the model fails. | List weighted entries, variants and unresolved references from `itmc.txt` or `vehc.txt`. A zero placement override takes the signed collection delay at +0x08 when available. Label the dial as a configured delay. |
| Placed vehicle | Model and oriented bounds. Seat pips only for resolved seat markers (`unit.txt`, `scene::marker_frames`). | Draw its footprint for clearance. A turn circle requires a steering model. Only a netgame spawner has the netgame delay. |
| Weapons, equipment, crates, scenery | The ordinary placed model or a selectable glyph, with bounds on demand. | Preserve selection, palette resolution and live-linked model suppression. `scenario_layout::BLOCKS` owns the root offsets. |

Equipment mode matching uses `scenario_layout::game_types::{item_slots,first_match}` for the four signed slots from row +0x04, including the shared CTF/Assault codes and wildcard/exclusion slots. `RESPAWN_MODES` describes what starts a timer while the object exists. An absent object can respawn even with an unrecognised mode.

### Devices

| Kind | Rest and selection | Function and source |
|---|---|---|
| Door, machine type 0 | Model and door glyph. Show activation ring for a positive finite radius. | `devi.txt` names activation radius +0x118, delay +0x10c and `mach` hold-open time +0x120. Preview closed/open poses with a resolved position clip. Label hold-open seconds separately from travel. |
| Platform, lift or rail, type 1 | Model and up/down glyph. Scrub position from 0 to 1 in the inspector. | Sample the verified position clip, compose skeleton parents and placement, and draw the path of `mach.elevator_node` (+0x12e), end poses and rider rings. The dial may show **nominal** full-power travel, 1 / positive position rate. Power, depowered rate, acceleration and script tracks affect actual time. |
| Gear, type 2 | Model and rotation glyph | Show a wrap indicator for looping position. Draw the axis and travel only from resolved poses. A wrap bit supplies neither axis nor cycle duration. |
| Control / button | Hand glyph at the placed model or its origin. Inspector shows type, trigger, value and action string from `ctrl` +0x11c/+0x11e/+0x120/+0x124 in `devi.txt`. | Power and position membership lines. A prompt or membership supplies no use radius. |
| Gravity lift, jump pad or man cannon | Stacked chevrons. Use a direction only when the field or predicted route supplies one. | Launch guide, collision result and recorded ride as available. A moving platform has a position track and does not imply a launch. |

Sample the resolved clip at 16 normalised positions including both endpoints with `tags::anim_sample::AnimationClip::sample`. Compose its node pose and scaled placement with `native_view::posed_nodes`, then submit through `NativeObjects::place_posed`.

An unsupported codec, missing track or invalid node keeps the model and a named reason. Scrubbing changes the editor preview only.

### Volumes, sound and decals

| Kind | Rest | Function and limits |
|---|---|---|
| Trigger / kill / BSP switch | Floor wire and posts. Kill adds a hatched top, switch an arrow. Select for full box and editable faces. | `volumes.rs::entry_frame` reads forward +0x0c, up +0x18, corner origin +0x24 and full extents +0x30 in a +0x108 trigger row. Kill (+0x230) and switch (+0x130) rows reference that trigger. Show all roles in the inspector and the most specific visible style once. A switch names source and destination BSP indices. |
| Parented trigger | Listed with parent name | Resolve the +0x04 object-name index and a world transform before drawing. `TriggerVolume::in_world` excludes relative frames from world drawing today. |
| Soft ceiling / soft kill | Dashed surface edge or hatch when source geometry is available | Show type and ignore flags from H3 `scnr` +0x23c. A name and type alone have no surface to project. |
| Placed light / machine with a light attachment | Bulb glyph at source | H2 +0xe8/+0xf0 names `ligh` placements/palette. For sphere or frustum, resolve placement overrides, scale and tag fields as in `crates/apps/cmd-live/src/lighting/solver/lamp.rs` (`Placement::read`, `lamp`). Use the solver's shape calculation independently of bake eligibility. An object attachment needs its marker transform. The `lifi` object slot is +0xc8/+0xd0. H1 fixtures can convert to machines. |
| Sound scenery | Speaker with direction where available | +0xd8/+0xe0 holds placements/palette. In the row, shape +0x34, height +0x38, distance pair +0x3c, cone pair +0x44 and gain +0x4c describe sphere or vertical cylinder and its overrides. Draw near/far reach from each positive override, else resolve the looping sound’s bound. A cylinder uses horizontal distance between its end planes. **Hear** auditions a resolved sound permutation through Studio’s `sound.play`. See `crates/tools/h3convert/src/scenario.rs` (`sound`, `sound_placement`) and `sound_scenery.rs` for the H2 output and tag bounds. |
| Decal | Square aligned to authored yaw/pitch | Root +0x138 holds palette index, two signed rotation bytes and position. +0x140 holds the palette. `deca.txt` defines a radius **pair** at +0x10. Draw the footprint range. Projection depth requires its own field. H3 decals baked into the structure have no independently selectable H2 decal row. |

## Links

| Relation | Resolution | Drawing |
|---|---|---|
| Channel | Every sender to every receiver with the same signed identifier. The flag join works without a nav mesh (`crates/live/bots/src/autonav/traversals.rs`). | Directional sender-to-receiver line. An unmatched end names the channel. |
| Device group | H2 `tags::object::OBJECT_TYPES` gives machine +0xa8/+0xb0, stride 0x48, and control +0xb8/+0xc0, stride 0x44. Groups at +0xa0 have stride 0x28. Signed row words +0x34/+0x36 are power/position, with -1 meaning none (`crates/tools/h1campaign/src/scenario.rs`, `H2_DEVICE_FIELDS` and its writer). | Resolve the control's group to each participating device and label both endpoint roles. Membership is an undirected relation. Give a direction only to a verified action. Invalid index or wrong palette group gives a gap. |
| Script operand | Walk `hs::Scenario::read` and `Scenario::expression` from script roots. Resolve typed literal operands of supported device setters and volume tests to a scenario object name or volume index. | List the script name, call and operand on the placement. Show a world line only for two resolved spatial endpoints with a known relation. Co-occurrence in a script supplies no causal edge. Computed operands stay unresolved. |
| Parent | Resolve a volume's parent through `scenario_layout::OBJECT_NAMES`, object type and placement index. | Dashed transform link when both endpoints are located, otherwise an inspector reference. |

## Launch arcs

| Evidence | Display | Required inputs |
|---|---|---|
| Read | Solid arrow or wire push volume | A decoded shape, transform and supported force fields, with units and player applicability. H2 `phmo.txt` has the materials block at +0x40, material **row** phantom index +0x08 and the incompletely decoded +0x28 block (stride 0x68). None of these alone gives a launch vector. |
| Predicted route | Dashed guide between source and candidate receiver. Caption says **estimated route**. | The bots' private `lift_kind` and `lift_link` classify names and select a navigable edge. Expose a shared read-only result keyed to its source placement. The endpoints supply no flight time, entry velocities or apex. Without a match, show the chevrons alone. |
| Predicted flight | Dashed arc, labelled entry, apex, ticks at 0.25 s and first contact. Separate standing, running and running-jump lines where their start velocities are known. | Use the supported shape, player profile, local axes, velocity caps, force flags and map gravity. Step at 30 Hz for the preview. Sweep segments against collision, stop at first hit or 10 s. Show walkable only for a supported surface outside kill volumes. A timeout ends open. Even with read coefficients this is a prediction. |
| Measured ride | Thin white polyline beside the estimate, with sampled times | One attributed actor in one continuous game trace, from entry at this pad through exit and landing. Show the trace interval and map revision. Traffic heat cells supply no actor trajectory. |

H3 `phmo.txt` has a phantom-types block at +0x34 with centre, axis, direction and orbit terms. Source fields require shape binding and force semantics. Where conversion drops push, the inspector says **source only, no push in play**. A predicted arc never promotes an unsupported source effect into gameplay.

## Colour

| Family | Colour cue | Shape cue |
|---|---|---|
| Starts and owned objectives | Authored team colour, else neutral | Triangle, pennant, target or crown. The caption names the team and 1 to 8 pips identify it without hue. |
| Items / vehicles | Orange / blue | Item silhouette / vehicle wedge |
| Devices / travel | Bluish green / sky blue, with amber senders | Door, platform arrows, hand, bulb / directional chevrons |
| Trigger / danger | Yellow / vermilion | Open posts / hatched top, dashed soft edge |
| Sound / decal | Reddish purple | Speaker / surface square |
| Selection / measurement | White | Selection box with handles / thin trace with time marks |

Set fixed family colours in `game_markers::look` for Forge and Studio. Preserve authored team colours and use the shared team defaults where none resolve. Studio's `upload_placements` currently passes `Palette::default()`. Store the Okabe-Ito swatches with an explicit colour space and apply the renderer's conversion once.

A dark one-pixel fringe separates each expanded wire from bright surfaces. Check glyphs, pips and line styles in greyscale against bright and dark backgrounds.

## Density

| Rule | Design default |
|---|---|
| Game type | Follow the edited variant (`viewport/mirror.rs::edited_game_type`). Otherwise choose the first supported mode with a **mode-specific** placement in `variants::GameType::ALL` order, else All. Fade proven nonmatches to quarter alpha and omit their fill. Hide others removes them from overlay picking too. Shared or unknown objects stay visible. |
| Tiers | Under 24 world units, full form. From 24 to under 48, glyph and floor outline. From 48, three-pixel dot. Cross-fade neighbouring forms over the last quarter of the nearer tier. Hover and selection keep near detail when visible. These are new annotation distances. `PLATE_MAX_SCALE` caps plate scale and `PLATE_HIDE` hides the plate only. |
| Clusters | Group far dots of the same kind and team in 40-pixel screen cells. Show a count, click to frame member bounds, resolve ties by stable row order. Disable clustering in a top view narrower than 60 world units. |
| Budget and priority | Selected, hovered, then nearest visible, with row ID as tie-break. At most 64 flight arcs and 128 relation lines per frame including selection. The inspector still lists every relation and reports omitted draws. A camera inside a volume sees its floor outline. |
| Legend and labels | Solo a kind while preserving the scene and restore the preceding visibility on exit. All labels makes near captions eligible. Keep Studio's occlusion, overlap and count caps (`viewport/mirror.rs::mark_occluded`, `declutter`). |

## Staying light over the render

| Cost | Existing path (**Code**) | Design and acceptance |
|---|---|---|
| Draw calls | `Viewport::set_layer_overlay` stores separate optional face/line buffers per layer. `draw_overlays` draws each visible, nonempty layer/topology, with an extra occluded variant for x-ray where supported. | Pack only gameplay annotations across visible layers into fills, screen-width wire quads and billboard glyphs. One instanced draw per nonempty class: 0 to 3 visible, up to 3 more for x-ray. Include fringe, dashes and pips in those classes. Count the construction grid, collision, nav, playtest, model parts and UI separately. |
| Depth and blend | The overlay pass loads colour and the scene depth **attachment**. Visible uses less-or-equal, hidden uses greater, with depth writes disabled. `native_view::DEPTH_RULE` supplies the native depth convention. Optional edge antialiasing runs after overlays. | Use the same depth mapping for expanded primitives. Order fills before outlines and glyphs, scale hidden alpha in the occluded variant. Include the gameplay batches when deciding whether to store scene depth and open the pass. Zero visible instances add zero draws. |
| CPU and uploads | Studio's `viewport.rs` currently rebuilds placements when the quantised eye changes and `upload_placements` also uploads collision, nav and playtest overlays. | Cache immutable shapes and indices, retain growing CPU/GPU instance buffers, update changed ranges. Camera, hover and filter changes reproject/repack visible rows without parsing tags or rebuilding unrelated layers. Recompute hulls, links and paths on changes to their inputs, including undo, map reload, tag content, collision, nav or gravity. |
| Clustering, captions and trails | Screen labels are separate from GPU marker meshes. A single transparent batch can still cover most of the picture. | Cull behind-camera/offscreen bounds first, bin in screen cells and bound path samples, labels and relation expansion. Record visible instances, vertices, uploaded bytes, draws and skipped details. Exercise overlapping near volumes as well as many distant dots. |
| Models and transparency | `NativeObjects::place` supports highlight. `native_render::model_gpu::GpuModels::encode` submits indexed model parts. A highlight does not give a model half opacity. | Ghosts replace the source model for an item preview. Endpoint ghosts add separately counted model draws. Use sorted alpha blending, depth test on, writes off. Keep cut-outs. A **Transparent geometry** control gates supported blended scene passes in both render paths, while keeping structure picking on its existing geometry. The selection tree still reaches a placement behind glass. |
| Timing | No measured annotation budget. | **Design target** at 1920×1080 with 2,000 annotations: p95 added CPU under 0.3 ms and GPU under 0.5 ms. Compare warmed identical scene/camera sequences with gameplay annotations off/on. Time planning and uploads, timestamp GPU work where supported, and report added model draws and end-to-end frame delta separately. |

Record adapter, backend, commit, build profile, lighting, AA, visible composition and sample count with p50/p95 in a dated Studio note. Run static, moving-camera, drag, x-ray and Function cases. Report an unavailable GPU timer as unavailable. PNG readback and first-load costs have separate timings.

## Interfaces

| Surface | Contract |
|---|---|
| `Layers`, Overlays picker | Extend the existing layers and their counts. `LayerId::Placement(Machines)` and `Placement(SoundScenery)` already have rows. Use read-only rows for controls, lights, decals and source-only geometry until their edit contracts exist. Function, bounds, filter and hide-others are view settings. Presets and Solo preserve their meaning. |
| Existing Studio API | `view.layers` reads/applies layer state atomically. Extend it for the new settings. `view.snapshot` draws the scene. `markers.list` describes existing game type markers and their members. `markers.render` is a map-free form sheet. Use snapshots for placement-dependent links, paths and ghosts. |
| Proposed `view.annotations` | Read the open map with optional kind/layer filters and a bounded cursor. Return map revision, logical ID, members, roles, tier and grade. Pin camera, viewport size, filters and revisions for each page sequence. Reject a stale cursor. |
| Proposed `view.function` | Accept revision and annotation ID. Return typed values with units, targets, samples and origin or an explicit unavailable reason. Reject an unknown ID or stale revision. |
| `view.stats` extension | Add a gameplay-overlay object for the evaluated frame: per-tier counts, clusters, requested/drawn/skipped details, actual batch counts and grouped gaps. A missing frame has no timing or draw count. |

Implement the new reads in Studio's `api/view.rs`, register method descriptions and dispatch in `api/mod.rs` and constants in `crates/apps/studio-proto/src/lib.rs`. Document them in [the API method list](agent-api/agent-api-methods.md) when callable. Existing `view.layers`, `view.stats` and `markers.*` clients keep their response fields.

## Rules and limits

| Source | Boundary |
|---|---|
| Edited H2 map | Reject truncated rows, wrong tag groups, non-finite dimensions and invalid references per record. Keep the rest of the map drawable and expose the reason on the object. Index-based IDs are scoped to a document revision. |
| Converted H1 / H3 | Prefer the emitted H2 placement and its actual behaviour. H3 `scenario::convert` writes hill corners and territory flags. It drops respawn zones, Juggernaut and VIP destinations, and Infection havens. Preserve their original shape and height only when bound to source metadata. H3 `mach` and `ctrl` convert to static machines without their groups. H1 campaign conversion can keep controls and write power/position groups (`h1campaign/src/scenario.rs`). |
| Source-only metadata (proposed, decision 8) | The H3 importer writes optional typed records with source map digest, block/row identity, transform, verified shape/units and optional emitted placement ID. Bind to the matching output revision. Read through a game-neutral annotation interface. Present as read-only source geometry. Persist the metadata with the converted package. Compare its source and output digests on load. If an edit breaks a placement binding, suppress its overlay and report the gap. |
| Import evidence | H3 crate boundaries use row +0x8d (shape), +0x9c (width/radius), +0xa0 (length), +0xa4/+0xa8 (heights). Scenery uses a different layout. `crates/tools/h3map/src/defs/scnr.txt` and `crates/tools/h3convert/src/scenario.rs` own these facts. `crates/apps/cmd-h1/src/h3_store_level.rs` writes grouped loss **messages**. They lack the placement data needed to draw a boundary. New game-specific decoding belongs in a game crate under [multi-game.md](../../dev/multi-game.md). |

## Slices

The tests below specify acceptance for each proposed slice. A missing capability has a visible, testable outcome.

| # | Depends on | Build | Acceptance |
|---|---|---|---|
| GO1 | Existing viewport | Index current markers, model bounds and volumes. Draw rest, hover and selection via three batch classes in `render.rs` and the shared Studio placement upload. Include sky/fog in Gameplay. Add draw/upload counters. | Three non-collinear corners of one hill produce one outline, a dual-role volume draws once, an unknown flag keeps its glyph. Same-camera off/on wall fixture preserves scene pixels outside annotations and shows hidden strokes only with x-ray. Test all four batch counts (0 through 3), both depth paths and x-ray bounds. Record the 2,000-row baseline. |
| GO2 | GO1 | Add family colours and edit glyphs in `game-markers`, resolve the map palette in Studio, and add team pips, hazard hatch and selection fringe. | Inspect edit/play form sheets for all teams plus neutral on bright/dark backgrounds. In greyscale the triangle has a facing, sender/receiver point opposite ways and kill/trigger differ. Existing play geometry and authored team mapping pass their fixtures. |
| GO3 | GO1 | Add the density rules, Bounds and Function controls, the scene transparency toggle, and filtered hit testing in Studio. Split camera-only uploads from world overlays. | At 24/48 units check tier boundaries, selected priority and a 40-pixel cell split. Hide/solo agrees with picking, snapshots and count totals. A camera move adds zero tag reads or collision uploads. Test blended geometry on/off on native and scene paths, including cut-outs. |
| GO4 | GO2, GO3 | Add start triangles, first-look wedge/camera, mode-aware captions, objective outlines and live area handles. Share static sight results and draw the measured fairness layer once. | Two opposing starts separated by a wall lose the sightline. Rotation turns the wedge. Unknown use stays visible. A stored area wins over a hull, a corner drag updates only its group, undo restores it. A global weight row creates no spatial zone. |
| GO5 | GO2, GO3 | Resolve item/vehicle model, weighted entries and timer. Add the ghost draw path and seat-marker preview. | Zero override resolves collection seconds. An unresolved reference retains its pad. A two-entry collection lists both weights. An opaque wall hides a ghost behind it. In front, the ghost blends once, preserves cut-outs and replaces the solid model. Count draws for a multi-part model. |
| GO6 | GO1, GO3 | Read controls and device groups without enabling new binary writes. Index channel, group, parent and literal HS references. Expose links on hover and in the inspector. | One sender and two receivers on its channel give two arrows. Cross-role group membership is labelled. Group -1, invalid indices, dynamic script operands and a missing parent produce no invented endpoint. Editing a channel and undo both update its neighbours. |
| GO7 | GO5, GO6 | Bind a machine position clip, reuse posed node rendering for scrubbing, path, endpoint ghosts and timing labels. Ship static device forms when no binding exists. | A fixture with a rotated parent and a scaled placement reaches both authored endpoints. A door shows hold-open time, zero rate omits a nominal duration, and a missing clip leaves a selectable model. Scrubbing leaves the document and paired game untouched. |
| GO8 | GO3 | Expose placement-keyed bot lift endpoints. Add the bounded flight predictor for a declared directional push, with supported shape, gravity, player profile and collision inputs. | An envelope-only pad draws one dashed destination guide without times. A known push fixture yields distinct standing/running/jump predictions, stops at wall contact, marks a kill landing and caps a no-contact path. Missing or unsupported forces return a reason. H2 phantom decoding has its own evidence gate. |
| GO9 | GO1, GO3 | Add ambient and volume readers in small passes: trigger roles, placed lights, sound, decal footprints, then typed import metadata. Keep read-only handles distinct. | One multiply referenced trigger has one box. Check a custom-range lamp, a cylindrical sound override and decal radius bounds. Round-trip an H3 VIP box with unequal length and width and asymmetric heights, orient it at its source transform, and reject a stale digest. A soft-ceiling row lacking vertices gets no sheet. |
| GO10 | GO1, GO3 | Publish the annotation and Function reads, layer options and frame stats. A kind's Function data joins when its producer lands. | Method discovery lists each new read. A synthetic map verifies pagination, stale IDs, atomic rejection of invalid options and an unavailable function. Perspective snapshot, API member IDs and draw counts agree for the same view. Keep the map-free form-sheet test. |
| GO11 | GO8, GO10 | Attach a paired game's timestamped ride to an identified pad using `trace.start`, `trace.stop` and paged `trace.read`. Bind actor, map/build revision, entry and landing. | A continuous, attributed fixture gains a measured line beside its prediction. A changed map, missing tick, swapped actor or ambiguous entry yields no measured ride. Verify one actual ride through the game API and repeat the Function timing case. |

## Evidence

| Claim | Code or existing test |
|---|---|
| Grouped hills, explicit areas, modelled pads and generic glyphs | **Test** `marker_view::tests::{a_hills_corners_give_one_hill,a_flag_with_an_area_is_one_hill_at_the_flag,a_modelled_item_keeps_its_pad_and_an_unread_flag_keeps_its_glyph}` |
| Game type matcher, respawn conditions and collections | **Code** `crates/formats/map/src/scenario_layout.rs`, `crates/formats/tags/src/defs/itmc.txt` and `vehc.txt` |
| Device placement, tags and pose | **Code** `crates/formats/tags/src/object/mod.rs`, `crates/formats/tags/src/defs/devi.txt`, `crates/formats/tags/src/anim_sample.rs` and `native_view.rs` |
| Render order, filter and picking | **Code** `crates/tools/scenario-edit/src/render.rs`, `layers.rs`, `scene.rs`, Studio's `viewport.rs`, `viewport/mirror.rs` and `api/view.rs` |
| Map conversions, bot edges and actor traces | **Code** `crates/tools/h3convert/src/objects.rs`, `scenario.rs`, `decals.rs`, `crates/live/bots/src/autonav/traversals.rs` and `crates/extensions/agent/src/trace.rs` |

## Not verified

| Open point | Evidence that closes it |
|---|---|
| Full-frame fidelity of the offline view | Matched-camera editor and paired-game captures with overlays off. Compare sky, fog, lit surfaces, transparents and posed models before judging annotations. |
| Unknown H2 start-mode semantics, unhandled flag meanings and device clip bindings | A retail reader/track selection and matching disc fixture per meaning. Keep the raw value or static form meanwhile. |
| H2 phantom coefficients, shape binding and actual launch timing | A checked field reader, a collision fixture and an attributed game trace for the same placement. |
| Imported source-only zones, soft-surface geometry and push volumes | Typed metadata from the matching conversion, a verified geometry join and valid placement transform. |
| Cost and readability on a dense map | GO1 and GO11 timings plus a near/far, x-ray and Function capture at the working viewport size. |

## Decisions for the owner

| # | Question | a | b | Pick and reason |
|---|---|---|---|---|
| 1 | Model bounds | Hover and selection, with All in the picker | Always draw them | **a** keeps the scene legible. |
| 2 | Function control | Toggle over any preset | Separate preset | **a** preserves the working layer set. |
| 3 | Initial game type | First relevant mode when no variant is open, fade other modes | All modes | **a** reduces clutter while shared and unknown starts stay visible. |
| 4 | Family colours | Share the accessible palette across Forge and Studio | Studio only | **a** gives each kind one colour and shape vocabulary. |
| 5 | H2 lift before force decoding | Dashed predicted route where a bot edge exists | Wait for decoded forces | **a** shows the likely exit. A bot edge supplies endpoints only. |
| 6 | Spawn at rest | Facing triangle, figure on selection | Standing figure throughout | **a** makes facing visible at map scale. |
| 7 | Player flight previews | Standing, running and running jump when inputs exist | Standing only | **a** exposes the effect of entry speed. Vehicle prediction stays off. |
| 8 | Dropped H3 features | Retain typed source-only records alongside import diagnostics | Omit until simulated | **a** keeps original design intent visible. Typed metadata replaces the proposed loss-text reader because the log lacks transforms and dimensions. |
| 9 | Script references | Direct, typed operands in GO6 | Defer to the script editor | **a** supplies useful links without inferring execution. |
| 10 | Distant placements | Dots and counted clusters | Hide them | **a** keeps distant activity discoverable. |

## Related

[Marker forms](../../formats/game-markers/gametype-marker-forms.md) · [Game type markers](../../formats/game-markers/gametype-markers.md) · [Inspect](inspect.md) · [Playtest](playtest.md) · [Scenario layout](../../tools/scenario-edit/scenario-editor.md) · [H3 objects](../../tools/h3/objects.md) · [H3 scenario conversion](../../tools/h3/scenario.md) · [Game trace API](../../extensions/agent/agent-api-checks.md)
