# Block-out and sketch to terrain: a new map in an afternoon

Status: Slice 6, first cut (the plan document and the generator, `plan_gen`; `plan.get`, `.set`, `.check`, `.generate`, `.result`, `.accept`, `.discard`; Accept as one undo step of the block-out with a source-revision check; the Plan layer in block-out mode) is built and its unit tests pass (`plan-gen`, `api::tests::plan_tests`, `app::blockout_plan`); not yet tried on a running game. The Plan tool and the Plan bench, `plan:<map>` (`app::plan_marks`, `plan.place`), are written and not yet compiled or run. Slice 4 (the live path: a brush edited in Studio is a live instance in the paired game, `app::blockout_live`; the structure's collision is committed again for brushes the edit leaves behind; the fallback is a Problems row; Play here is a button of the brush's bench) is built and its unit tests pass (studio, agent, game-render, native-render); not yet proven on a paired game, and the game draws and collides with instances (`world.instance.*` keeps them; the bodies' stage draws them and the whole collision query consults their planes, so it answers `drawn: true` and `collides: true`; a face draws its material's base map, lit by the level's sun and ambient, with a depth offset over coplanar structure, culled per part). Slices 1 to 3 (the gauges, the document and its build, and the tools: block-out mode, every brush tool, face and gauge snaps, groups, face handles, `blockout.mode`, `.add`, `.set`, `.remove`, `.place`, `.group`, `.move`, the Draft preview, and the textured, Quick-lit World with the material picker) are written and not yet compiled or run; slices 4 to 8 are design. What the page stands on is built and is named with **Code**: the block-out pieces, the fresh structure build, File > New scenario, the collision compiler, the static checks.
Code: `crates/tools/blockout-build` (document, solids and cuts, build, gauges), `crates/tools/content-kit/src/stage/brushed.rs` (the brushed structure the stage installs), `crates/tools/starter-map` (`structure`), `crates/apps/studio/src/api/blockout_doc.rs` (`blockout.gauges`, `blockout.measure`, `blockout.get`, `blockout.build`), `crates/apps/studio/src/api/blockout_edit.rs` (`blockout.mode`, `.add`, `.set`, `.remove`, `.place`, `.group`, `.move`), `crates/apps/studio/src/app/blockout.rs` (the mode's state, undo, the edits and the face handles' geometry), `crates/apps/studio/src/app/blockout_tools.rs` (the brush tools' gestures, the gauge and face snaps, groups), `crates/apps/studio/src/viewport/blockout.rs` (grid, gauges, handles, the pointer, and the built structure's edges over the game's picture), `crates/apps/studio/src/viewport/blockout_textured.rs` (the lights the build and the look flow use, the disc maps a pick's shader is read from), `crates/tools/scenario-core/src/scene.rs` (`shader_looks`), `crates/apps/studio/src/app/blockout_bench.rs` (the `brush:` node: its settings and edits, `play_here_off`), `crates/apps/studio/src/app/blockout_live.rs` (the live edit: `plan`, `run`, `run_bake`, the fallback's Problems row), `crates/apps/studio/src/play/blockout_live.rs` (the socket it goes over, once a frame), `crates/tools/blockout-build/src/build.rs` (`instance`), `crates/extensions/agent/src/hot/instances.rs` (`world.instance.*`) and `edit.collision.pairs` (`crates/extensions/agent/src/hot/collision.rs`), `crates/apps/studio/src/ui/blockout.rs` (the Block-out group in Find placements), `crates/apps/studio/src/ui/screens/world/blockout.rs` (the Block-out pane), `content/blockout/materials.yaml`, `crates/tools/plan-gen` (the plan, `generate`, the receipt, the Boarding Lock fixtures), `crates/apps/studio/src/api/plan.rs` (`plan.*`), `crates/apps/studio/src/app/blockout_plan.rs` (proposals, Accept, the marks the Plan layer draws), `crates/apps/studio/src/viewport/blockout.rs` (`paint_plan`, `plan_input`), `crates/apps/studio/src/app/plan_marks.rs` (the Plan tool's operations and bench), `crates/apps/studio/src/ui/screens/world/blockout/plan.rs` (the pane's Plan). Planned: `.claude/skills/h2-blockout/SKILL.md` (new). Tests: named per slice.
Switch: none.

Two ways to get a level off the ground. **Block-out** is a mode of the
World: brushes on a grid, sized against Master Chief and the vehicles,
played in the running game as they are laid. **Sketch to terrain** takes
a top-down plan with tips ("river here", "Warthog loop") and an agent
skill turns it into terrain, brushes, placements and base textures. The
rule that must hold: **both write the same two source files, and one
build turns those into the map**, so a hand edit and an agent pass are
the same kind of change and either can follow the other.

```text
 sketch.png, tips ──agent──> plan.yaml ──plan-gen──┐
                                                   v
 block-out tools ───────────────────────> blockout.yaml + terrain.png      (the package's sources)
                                                   │ blockout-build
                 ┌───────────────┬─────────────────┼────────────────┬───────────────┐
                 v               v                 v                v               v
           render mesh      collision          clusters,        lightmap       placements
           (sbsp parts)   (BSP + MOPP)      portals (zones)      (ltmp)      (scnr blocks)
                 └───────────────┴─────────────────┼────────────────┴───────────────┘
                                                   v
                     derived map package ──> maps.load, or the live edit path
```

Evidence labels are those of [docs-style.md](../../meta/docs-style.md).
Every figure in a mockup is an example, not read from a disc.

## What exists to build on

| Piece | Where | Gives |
|---|---|---|
| Shapes and their solids | `forge_shapes::{PieceDef, Shape, Solid}` ([forge-blockout.md](../../extensions/forge/forge-blockout.md)) | block, wall, floor plate, ramp, wedge, stairs, cylinder, arch and five seeded rocks, each a closed shell with roles, texture coordinates and convex hulls (**Code**) |
| Units and the grid | the same page, "Units and the grid" | 1 unit is a hundredth of a world unit; the grid is a power of two, 16 by default (**Code**) |
| A structure from nothing | `content_kit::stage::map::build_over`, `h1_convert::structure::{pack, Structure::write}` ([content-stage.md](content-stage.md)) | an `sbsp` and `ltmp` from convex faces: render mesh, collision, MOPP, one cluster, a sun and sky-fill lightmap (**Code**) |
| File > New scenario | `starter_map`, `map.new`, `content/new-map/courtyard.yaml` ([editor-scenario.md](editor-scenario.md#new-maps)) | a derived package that boots: a floor, pieces as crates, spawns and flags for every retail mode (**Code**) |
| Collision from polygons | `collision_build::{build, merge, verify}` ([modeling.md](../../tools/mesh-edit/modeling.md)) | a Halo 2 collision BSP from convex polygons, solids merged into a level, the acceptance check (**Code**) |
| Portals and the flood | `h1_convert::{clusters, flood}` | Halo 2 portals written, and the engine's flood run offline to count its nodes (**Code**) |
| Nav and static checks | `forge_nav`, `app::playtest_static`, `playtest.static` ([playtest.md](playtest.md)) | the bots' mesh over a level with its solids, reachability, traps, spawn sight lines, game type readiness (**Code**) |
| Sculpting | `mesh_edit` sculpt, `geometry_edit::level_rebuild` | a stroke on a structure cluster with its collision rebuilt (**Code**) |
| Edits into a running game | [realtime-edits.md](realtime-edits.md), "What is live and what is not" | vertex moves, section topology, level collision adds and rebuilds without a reload (**Code**) |

`crates/tools/workspace/src/primitives.rs` is the UI primitive builder
and has no part in this.

## The block-out tools

**Level > Block-out** (⇧B) turns it on, and its pane comes at the right of the
World. Select a brush in the viewport to have its settings in that pane. The [Level pane](frame.md#the-level-pane)
lists brushes under **Block-out**, with a search that matches their names.
See [One World](frame.md#one-world) for the viewport controls.

The construction grid is drawn on the floor plane and hidden by geometry
in front of it. Its marked axes stay at the origin. As you zoom out, the
grid shows fewer subdivisions.

**Show > Building grid** over the picture hides it. The grid size still sets
the snap spacing for brushes. **Block-out edges** marks visible creases and open borders. Coplanar face
splits stay quiet while you judge the silhouette.

**Size guides** shows a player and a vehicle beside the brushes.

| Band of the pane | Holds |
|---|---|
| The next brush | its shape, whether it cuts, the two snaps, the grid; **Play here** and **Leave block-out** |
| The picked brush | solid or a cut, its material, its size in steps of the grid, its group |
| Each kind of face | a material for the floor, the walls, the ceiling or the trim alone |
| How it measures up | what the gauges say of it |
| Reference | the visual bible's cards for it |
| Plan | [the Plan tool](#the-first-cut)'s marks, sketch and proposal |

| Tool | Gesture | Makes | Starts at |
|---|---|---|---|
| Floor | drag a rectangle on the grid | `FloorPlate` | the dragged plan, 16 u thick |
| Wall | drag a line; the height is the last used | `Wall` | standing height x 2 |
| Ramp | drag from the foot to the top of the surface under the cursor | `Ramp`, turned to the drag | the rise between the two points |
| Wedge | as Ramp | `Wedge`, a ramp cut square at the top | the same, 256 u wide |
| Stairs | as Ramp | `Stairs`, riser nearest the step gauge | the same |
| Platform | drag a rectangle, then pull up | `Block`; the height snaps to gauge heights | one jump high |
| Cover | click | `Block` in two presets: low (crouch height) and high (standing height) | 192 x 64 u |
| Bridge | click two edges | a deck `Block` and two low rails, saved as one group | Warthog width x 1.5 |
| Pillar, Arch | click, then drag the size | `Cylinder`, `Arch` | a doorway the widest picked vehicle clears |
| Rock | click; the wheel rerolls the seed | the natural set | by shape |
| Water | drag a rectangle on the grid ([Water](#water)) | a `Block` of `form: water`, 8 u thick | the dragged plan, its top at the ground |
| Terrain | the ground tool's strokes and ramps ([ground.md](ground.md), "Operations") | height samples | radius 4 cells |
| Zone | drag a box; a Door is an Arch or a gap marked as a portal | a cluster and its portals | |
| Plan | paint regions, draw paths, drop points and tips | `plan.yaml` | |

| Aid | Does |
|---|---|
| Grid | the block-out grid (1 to 64 u, `[` and `]` step it); every tool rounds positions and sizes to it |
| Face snap | a dragged face stops on the nearest parallel face of another brush within one grid step |
| Surface snap | a new brush rests on the terrain or brush under the cursor (`tool.drop`'s rule) |
| Angle snap | 15 degrees by default; a quarter turn keeps every corner on the grid |
| Gauge snap | a height or a gap stops on the gauge values (step, crouch, stand, jump) and the readout names which |
| Face handles | each face of the picked brush pulls or pushes by a grid step, the opposite face staying put (the monitor's Resize, [forge-blockout-set.md](../../extensions/forge/forge-blockout-set.md), "In the monitor") |
| Duplicate, array, mirror | Cmd+D; Alt-drag repeats along the drag; Mirror copies a group across the plan's symmetry line |
| Play here (F6) | the player stands at the editor camera in the one game (`mirror.player`); F6 again returns the camera |

The tool is the pane's **Shape**; the gesture is read by `viewport/blockout.rs`
and made by `blockout_tools::tool_specs`, the same function
`blockout.place` calls, so a drag and a socket call are one edit and one
undo step. A drag that starts on the picked brush moves it, and its group,
instead of drawing.

| Gesture | Tools |
|---|---|
| a rectangle on the grid | Box, Floor, Platform, Water |
| a line, end to end or foot to top; the turn snaps to 15 degrees, the length to the grid | Wall, Ramp, Wedge, Stairs, Bridge |
| a click | Cover, Pillar, Arch, Rock |

A tool with gauges read takes what it needs from them: a ramp is as wide
as the widest vehicle, stairs take their riser from the step gauge and
their count from the rise, a low cover is crouch height, an arch is wide
enough for a vehicle. The snaps are switched in the pane (**Stops at
faces**, **And where things fit**; on by default) and by `blockout.mode {snap}`.

| Snap | Maths (`blockout_tools`) |
|---|---|
| Gauge | a height stops on the nearest of stand, crouch, jump up, a vehicle's height and the step with its multiples; a length on the width, a vehicle's width or the jump across; within one grid step, and the stop is named (`notes`, the World's readout) |
| Face | a dragged face on an axis stops on the nearest parallel face of another brush within one grid step (a brush turned off the axes has none on x or y); the opposite face stays put |

A brush is a node, `brush:<map>/<id>`, with the mark `D` and the World
as its destination; `terrain:<map>` and `plan:<map>` are the other two.
Undo is the window's one history.

**Groups.** Brushes that share a `group` are one object to the tools: a
click on any picks them all (the rest are outlined), a drag of the picked
brush moves them as one edit, and Find placements lists a group as a node of
its own, whose header picks it. The pane's **Group** puts the
brush in a group, starts a new one or leaves it; `blockout.group` does
the same for several brushes at once. A Bridge is made as one group.
Grouping, moving and removing a group are one undo step each.

### Water

The World's [Water tool](water.md) places water on any open level, a block-out map included, as a package item the game's loader lays into the level's water. The block-out Water brush below stays the way a brush-built structure carries water in its own build. `blockout.mode {on: true, tool: "water"}` puts the brush tool in hand. A drag on the grid makes a `Block` brush of `form: water`, 8 u thick, its top at the ground: the top of the bounds is the water's level, and `blockout.set {id, at}` raises or lowers it (one undo step). `blockout.add {kind: "water"}` makes the same brush; `blockout.place {tool: "water", from, to}` is the drag.

The build lays no solid and no collision for it. It draws two faces, one up and one down, with the look its brush names: `faces.water`, else the document's `materials.water`, else `dev` (a tool-made brush has no look until one is named; give a `shad:<tag path>` of a water-template shader of the base, which the Halo 2 water path then draws as water). Water on a map that is not a block-out map is placed with the [Water tool](water.md), not with brushes.

### Gauges

Sizes are judged against the player, not against numbers. The gauges
are read from the base map's own tags when the level opens, as the
stage reads the player's size (`content_kit::stage::layout`), so no
figure of the game is in the repository.

| Gauge | Read from | Judges |
|---|---|---|
| Stand, crouch, width | the base's multiplayer biped: its two heights and its radius | doors, ceilings, cover, corridors, chokes |
| Step | the biped's step limit | stair risers, kerbs |
| Jump up, crouch-jump up | the biped's jump velocity and the globals' gravity (**S**; slice 1 measures a jump) | ledges, platforms |
| Jump across | run speed times the jump's air time (**S**, the same proof) | gaps, river widths |
| Walkable slope | the biped's slope limit (`+0x2b8`, its cosine; `+0x29c`, the angle in radians) | ramps, terrain |
| Vehicle width, height, turn | each vehicle's physics bounds; the turn circle is measured once in a game (**S**) | paths, doors, bridges, loops |
| Vehicle climb | the steepest slope the vehicle drove up from standing, measured once in a game (**S**; `measured.climb`); until then, for one with friction points, the slope its grip is gone at (`vehi +0x2c4`, a cosine), which it cannot climb however strong its engine is | the ground brush's verdict (`Gauges::climbers`) |
| Fall | the height damage starts at (**S**) | drops, perches |

The World draws them three ways: figures standing at the cursor (a
Chief, a crouched Chief, each picked vehicle's box), rings on the ground
for jump reach, and **How it measures up** in the pane, which reads each
dimension as a verdict ("wide 96 u: Chief yes, Ghost no"). The same
verdicts are the gauge findings of `blockout.check`.

### In the browser

**Level > Block-out** is the same mode on a [map made there](../studio-web/web-editor.md#a-map-made-here): its shapes, snaps, groups, materials, size guides, Undo and Plan. It has no Reference and no **Play here**.

| Part | In the page |
|---|---|
| `blockout.yaml` | in the map's package among the page's files, written at each step (`app::blockout::document_of`, `ToolStore::write_blockout`) |
| the plan | `plan_gen` runs in the page, on the marks drawn there. **Bring in a sketch** picks its picture through the page, which keeps it to itself. **Take them** writes `plan.yaml` and its receipt beside `blockout.yaml` (`App::plan_accept`) |
| the gauges | the player's and the vehicles' own tags, read off the open map (`default_gauges` in `crates/apps/studio/src/app/browser/blockout_live.rs`). Gravity is measured in a running game, so nothing says how high he jumps until it is known |
| the level | **Build** in the pane builds it again with the shapes, in place of **Play here** (`App::blockout_build`). It needs the disc and the level saved. Until then the pane says that the level has the shapes as it was last built |

## The data

Two files in the package hold a level's block-out, and nothing else
does.

```yaml
# sources/quarry/blockout.yaml
map: quarry
base: coagulation            # the disc map whose globals, shaders and objects the build reads
grid: 16
terrain: {heights: terrain.png, origin: [-81.92, -81.92, 0], cell: 64, z: [0, 4096]}
materials: {floor: starter/grass, wall: starter/rock, trim: starter/metal_trim}
mood:
  sun: {azimuth: 215, elevation: 50, color: [1.0, 0.85, 0.6], intensity: 1.0}
  fill: {color: [0.45, 0.64, 1.0], intensity: 0.4}
  sky: stage                 # or sky:<tag path> of a sky the base holds
brushes:
  - {id: b12, kind: ramp, shape: ramp, size: [512, 256, 128], at: [-2.56, 4.0, 0], yaw: 90, group: red-base}
  - {id: b14, kind: platform, shape: block, size: [384, 256, 128], at: [2.56, 4.0, 0], faces: {floor: starter/metal}}
  - {id: b31, kind: cover, shape: boulder, size: [96, 96, 64], param: 3, at: [0, -6, 0], form: piece}
zones: []
```

| Part | Is | Limits (**Design**) |
|---|---|---|
| Brush | a `forge_shapes::PieceDef`, a position, a yaw, a form, a group. The `pieces` list of `content/new-map/courtyard.yaml` is this list | 4 to 2,048 u an axis; convex; `add` or `cut` |
| Terrain | a 16-bit greyscale PNG, one sample a cell corner, the value a height in units | cell 64 u; up to 257 x 257 samples (164 world units square) |
| Materials | the level's defaults by role, and a brush's own by role; a name of the starter set or a `shad` key of the base | the slots are fixed at build |
| Mood | the sun, the sky fill and the sky over the template's (below, "Mood") | optional; absent, the template's lights exactly |
| Zone | a box and the doors that bound it | below, "Clusters and portals" |

| Form | Is | Used |
|---|---|---|
| `structure` (default on a map of ours) | faces of the level's `sbsp` | floors, walls, anything permanent |
| `piece` | a Forge block-out crate with a fixed body ([forge-blockout.md](../../extensions/forge/forge-blockout.md), "A definition as tags") | on a retail map, where the structure is not rebuilt; for a thing a Forge session should move later |
| `clip` | collision only | invisible walls, the map's edge |

### Mood

`mood` (`blockout_build::mood`) sets a level's light over the template's
`lights` block. Each part is optional and changes only what it names. A
document with no `mood` writes no `mood` and lights exactly as the template
does. The template's `flat` and `dark` greys never change.

| Field | Is | Takes |
|---|---|---|
| `sun.azimuth` | degrees counter-clockwise from +x of the sun's side of the sky | finite, -360 to 360 |
| `sun.elevation` | degrees above the horizon | over 0, up to 90 |
| `sun.color` | linear RGB | each 0 to 1, not all 0 |
| `sun.intensity` | the stage's `lights.sun.power` | over 0, up to 4 |
| `fill.color` | linear RGB of the sky fill | each 0 to 1, not all 0 |
| `fill.intensity` | the stage's `lights.fill` is `color * intensity` | 0 to 4 |
| `sky` | `stage` (the stage's dome), or `sky:<tag path>`, a `sky ` tag of the base | the base must hold it |

A value out of range is refused by its field (`mood.sun.elevation: 95
degrees is not over 0 and up to 90`), and an unknown field by name.

| Reader | Takes |
|---|---|
| The build | `starter_map::Template::lit_layout`: the ground's layout with the mood's sun and fill, so the lightmap and the stage's sky dome follow them. `Template::sky` names a base sky as a closure root, and `content_kit::stage::map::Over::sky` names it as the scenario's one sky in place of the dome |
| Quick light | `viewport/blockout_textured.rs::quick_layout_lit` (below, "Lighting") |
| The look | `look::preview` and the key's measured light ([concepts.md](concepts.md#lighting)): a look's Accept writes `mood.sun` and `mood.fill` |

The build key covers the mood, so a changed mood builds again. A base's sky
by key builds into the map, but no built map with one has been booted yet
([concepts.md](concepts.md#not-verified)).

### From brushes to a structure

`blockout_build::build` (**Design**) is a pure function of the two
files, the base's facts and its own version: the same input gives the
same bytes, as `forge-shapes` promises for a definition.

| Output | Made by | Notes |
|---|---|---|
| Faces | `Shape::generate` per brush, turned and moved; the terrain triangulated | a face buried inside another solid is dropped from the render mesh, never from collision |
| Render mesh | faces grouped by cluster, then by shader, packed by `h1_convert::structure::pack` | one part a shader; the texture coordinates are the shape's, so tiles continue across brushes on the grid |
| Collision | the terrain compiled as the level (`collision_build::build`), each structure brush merged as a closed solid (`collision_build::merge`), checked by `verify::check` | merging is what keeps touching brushes from giving the compiler coplanar overlapping surfaces, which it refuses. With no terrain, more than four solids are merged into planes that part them (`collision_build::scaffold`), so the tree [stays shallow](../../tools/mesh-edit/modeling.md#the-depth-of-a-tree) |
| MOPP | `h1_convert::convert::structure_mopp` | as the stage |
| Clusters, portals | one cluster with no zones; else below | |
| Lightmap | below, "Lighting" | |
| Sky | the stage's dome, or the base's sky by key (`mood.sky`, above) | |
| Pieces | `forge_build::blockout::install` for each `piece` brush, with a crate palette row | as File > New scenario |
| Placements | a scenario-edit recipe through a `Session` (`starter_map::build::place`) | spawns, flags, items, vehicles. A brush's `at` is its lowest corner (`blockout_build::solid::Placement`): a floor plate at z -0.16, 0.16 thick, has its top at z 0, and a bench at z 0 stands on it. Every netgame equipment entry the recipe writes has its four game-type slots at 12, which matches every engine (`map::scenario_layout::game_types::ALL`), and an item's `respawn` (seconds) is the entry's respawn time; a crate or other object added past the base's entries is a copy of the base's first, keeping its tail and taking no scenario object name (`Session::add_unnamed_copy`) |
| Bots' mesh | `forge_nav` over the built map | pieces are solids of it already |

**The terrain's triangles.** A height grid of 256 x 256 cells is
131,072 triangles, and a collision BSP holds under 32,768 surfaces and
planes (`collision_build::Limits::HALO2`). The build triangulates
adaptively: flat ground merges into large triangles, and a path's edges
and a brush's footprint are kept exact. The budget is 16,000 terrain
triangles; over it the detail falls to what fits, and a level whose exact
edges alone need more is refused with the blocks that cost most.
Render and collision use the same triangles, so a bullet never hits air.
The sheet, its brushes and this triangulation are the `ground-edit` crate
([ground.md](ground.md)); the block-out build does not read one yet.

**Overhangs.** A height grid has none. A cliff with an overhang, a cave
or a tunnel is brushes and natural pieces on the terrain. **Freeze
terrain** turns the grid into a plain mesh for the sculpt tools, one
way.

### Clusters and portals

A level with no zones is one cluster and draws whole, as the stage and
the courtyard do. That holds for a block-out: a few thousand faces.

The engine draws a structure by flooding portals from the camera's
cluster, one node per chain of portals, 256 nodes at most
(`h1_convert::flood`). A grid of open portals would run the flood out,
so portals are never laid automatically over open ground.

| Step | Does |
|---|---|
| Zone | a box marks an interior; its faces go to a cluster of their own; the rest is the outdoor cluster |
| Door | an opening in a zone's wall becomes one portal polygon, fitted to the opening |
| Write | `h1_convert::clusters`' portal and cluster layout, each collision leaf naming its cluster |
| Check | `h1_convert::flood` from sample points in every cluster: a cluster no flood reaches, a flood over 200 nodes and a door that seals nothing are Problems |

### Lighting

| Stage | Light | Runs | Cost |
|---|---|---|---|
| Live | the level's sun and ambient on each live instance's faces, in the game ("Into the running game") | on each edit | the live edit's |
| Quick | the sun with its shadows, and from all round the sky fill above and the sunlit ground's light below (`Lights::around`), so a side away from the sun can be seen; no ray bounces (`content_kit::stage::light`) | on a build into the map | under a second for a courtyard (**S**) |
| Bake | bounced light on the GPU: [gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md) | on demand, and before a package is shared | that page's |

The World is the game's picture ([frame.md](frame.md#one-world)): the
brushes are drawn by the game as live instances, and Studio draws the
construction grid and the built structure's edges over the picture
(`blockout::overlay`, `crease_lines`, `grid_lines`) the moment the document
builds.

The sun, the fill and the sky are the template's `lights` block with the
document's `mood` over it (above, "Mood"). A baked page that is stale against
the brushes is named on the toolbar beside the reload count.

### Into the running game

The loop has two speeds. The game is the one game of the status bar;
Studio never reloads a game it did not start.

An edit shows at once as a **live instance** (**Code**, slice 4): the
brush's convex hulls as faces with their materials and planes to collide
with, which the game draws and collides with beside its structure
(`world.instance.set`, [agent-api-edit.md](../../extensions/agent/agent-api-edit.md),
"Live instances"). Nothing is built: the structure is built again on an
explicit reload, and the instances go with it (the bake).

The game draws an instance as a face of its material: the shader the
material names in `content/blockout/materials.yaml` (its base map, read from
the running map, else the map its set was picked from), on the build's
texture coordinates, so it reads the same texel the baked structure will.
Detail and bump maps are not drawn, and `dev` draws white. It is lit by the
level's sun and ambient, drawn with a small depth offset toward the camera
so a face coplanar with structure shows, and culled part by part by its
box ([native-objects.md](../../engine/native-render/objects/native-objects.md),
"Live instances").

| Edit since the structure was built | The game | Shows |
|---|---|---|
| A brush added | an instance of it | next frame |
| A brush moved, resized, turned or given a material | an instance of its new shape; `edit.collision.pairs`, `.stage` and `.commit` `rebuild` take its old shape out of the structure's collision | next frame; bodies after one structure activation; the built shape stays drawn until the bake |
| A brush removed | the same collision commit | its faces stay drawn until the bake |
| A brush as it was built again | its instance is removed | next frame |
| A group or a kind | nothing | |
| A `piece` brush whose definition is loaded | `world.placement.edit` | next tick |
| A `piece` brush of a new size | the Forge pending ghost until a rebuild | at the rebuild |
| A zone, a door, a clip or a cut, another base, Quick or Bake light | `workspace::build` of the map item, then `map.reload` | seconds (**S**, the laptop measures) |
| Spawns, flags, items | `world.placement.edit` | next spawn or next game |

`app::blockout_live::plan` reads the document the structure was built from
(`Live::baked`, the document of the first edit since the map was loaded or
the last bake) and the document now: a structure brush whose instance
(`blockout_build::instance`) differs from the built one is wanted, one
that is as built is not, and the game is sent the difference to what it
holds (`set`, `remove`, at most 32 instances a call). Edits made before the
game is next driven are one. The calls are `play::blockout_live`'s, over a
socket of its own, once a frame.

A game that answers `drawn: false`, `collides: false` or `bodies: false`
(a reply with no `bodies` is false) has not shown the player anything: the
edit falls back. So does an edit the table sends
to `workspace::build`, a game in View mode, and a socket that does not
open.

The reason is a Problems row (source `build`, code
`blockout.live.reload`: "the paired game does not show this edit: ... The
map needs workspace::build and map.reload"), and stays until an edit goes
live again. Studio does not build or reload for the user: the game is not
always its own.

The pane says what is live: "2 brushes live as instances; reload to bake",
with "(1 built shape is still drawn as it was)" while a built brush's old
faces stand. The bake is a reload that binds (`play/edits.rs`,
`Blockout::baked`): the document is then the structure's, the instances
are dropped (`world.instance.clear`, and the game drops them with the
map), and the line goes. A bake of Studio's own accord when it has been
idle for a few seconds is not built: it would build and reload a game
without being asked.

**Play here** is a button of the pane (`blockout_bench::play_here_off`):
the player stands at the World camera's ground point in the paired game
(`Request::PlayHere`, `Play::teleport_to_camera`, the move `mirror.player`
makes). With no game paired it is greyed with the reason in its tooltip.
F6 is not bound.

A draft section is not one drawn from a lightmap bucket, so an instance
needs no lightmap: Draft light and Quick light (the sun and sky fill) are
the two it takes. Bake light waits for a build (**S**).

## Sketch to terrain

```mermaid
flowchart LR
  S[sketch + tips] -->|agent reads| P[plan.yaml]
  D[Plan tool in the World] --> P
  P -->|plan.generate, seeded| R[proposal: blockout.yaml, terrain.png, placements]
  R --> C[checks + renders]
  C -->|problems| P
  C -->|clean| A[Accept: sources written, map built]
  A --> H[hand edits, further passes]
```

The agent's judgement stops at `plan.yaml`. Everything after it is code:
`plan_gen::generate(plan, source, options)` (**Code**) is deterministic:
the same plan over the same `blockout.yaml` gives the same bytes. The
noise steps, when they land, take theirs from `forge_shapes::noise` and
the seed. An agent never writes a vertex or a
height sample; it changes the plan or calls the block-out methods a
person's tools call.

### The sketch and the plan

| Input | How it becomes a plan |
|---|---|
| Drawn in Studio | the Plan tool on the World's top view: paint a region, draw a path, drop a point, type a tip on any of them |
| An image | a PNG or a photo of paper, kept as `sources/<map>/sketch.png` and shown as an underlay. The skill's agent looks at it and writes the plan; the owner corrects the plan over the underlay |
| Tips | free text on a mark, or loose ("the middle should feel exposed"). The agent maps each to the vocabulary below and keeps the original words as `note` |

```yaml
# sources/quarry/plan.yaml
size: [160, 120]                 # world units; or `scale: {from: [x, y], to: [x, y], is: 40}` on an image
symmetry: rotate-180             # none | mirror-x | mirror-y | rotate-180
style: {ground: grass, rock: rock, red: human, blue: forerunner}
regions:
  - {id: r1, tip: high-ground, outline: [[20, 30], [48, 28], [52, 60], [18, 58]], height: 2 jumps}
  - {id: r2, tip: base, team: red, outline: [...]}
paths:
  - {id: p1, tip: river, points: [[0, 70], [60, 64], [160, 50]], width: 10}
  - {id: p2, tip: warthog-loop, points: [...], closed: true}
points:
  - {id: s1, tip: sniper-perch, at: [44, 40], sees: [r2, p2], note: "sniper perch"}
```

Lengths in a plan are world units, or gauge words (`2 jumps`,
`3 warthogs`, `1 crouch`), which is how a tip stays true on any biped.

### The tip vocabulary

| Tip | Mark | The generator | The check |
|---|---|---|---|
| `high-ground`, `low-ground` | region | sets the region's height; blends its edge over a slope a player walks unless `cliff` | at least two walkable ways up |
| `cliff` | line, or a region's edge | a step no jump clears, faced with `Cliff` pieces | no way over it by jump |
| `river`, `lake` | path, region | carves a bed along the fall of the ground; wadeable unless `deep`; fords where a path crosses | no player start in it; a crossing every 60 units |
| `warthog-loop`, `road` | path | flattens a track 1.5 Warthogs wide, slope under the drive limit, bends no tighter than the turn gauge | the loop closes on the bots' mesh at vehicle width |
| `footpath` | path | a track two Chiefs wide at a walkable slope | both ends reach each other |
| `bridge` | line | a Bridge group over what it crosses | the deck is on the mesh |
| `tunnel`, `cave` | path | a roofed corridor of brushes, a zone with a door each end | the flood reaches it |
| `base` | region with a team | a flat pad and a base prefab in the team's style: walls, two doors, a flag room, the team's starts | CTF and Assault ready; no enemy start in sight |
| `sniper-perch` | point | a raised pad with cover on two sides and one way up | a line of sight to each `sees` target; the way up is on the mesh |
| `cover`, `open` | region | scatters low and high cover and rocks; or keeps the region bare | no sight line over 40 units inside `cover` |
| `choke` | point | narrows the passage to three Chiefs | every route between the bases passes a choke or `open` |
| `spawn` | region | player starts facing the centre | each on the mesh, none in an enemy's sight |
| `power-weapon`, `vehicle` | point | a netgame item; the plan names the tag | on the mesh; equal travel from each base within 15 % |
| `teleporter` | two points | a linked pair | both ends on the mesh |
| `boundary` | closed line | the map's edge: a cliff ring or `clip` walls and a kill volume | no fall without an end |

A tip outside the table is kept as `note`, changes nothing and is
listed in the proposal as unread, so the vocabulary grows from what the
owner writes.

### Generation

| # | Step | Does |
|---|---|---|
| 1 | Frame | size, symmetry (the plan's half is generated, then mirrored or turned) |
| 2 | Heights | each region's target height; a smooth field between them; seeded noise by region kind (none on `base`, `open` and paths) |
| 3 | Carve | river beds and lakes downhill; cliff lines sharpened |
| 4 | Paths | each path routed over the field by slope cost, flattened to its width, its slope capped; a path the field cannot carry is a refusal naming the stretch |
| 5 | Structures | bases, perches, bridges, tunnels as groups of brushes from `content/blockout/prefabs/` (new), sized by the gauges |
| 6 | Cover | scatter along routes until no sight line between two teams' regions passes the limit |
| 7 | Boundary | the edge ring; `clip` and kill volumes |
| 8 | Placements | starts, flags, items, vehicles, for every mode the plan claims (`starter_map::coverage`) |
| 9 | Materials | the table below |
| 10 | Check | "The check pass" |

`plan.generate {only: [ids]}` regenerates the marks named and leaves
hand-made brushes and every cell outside their reach alone. Which mark
made which brush, and as what, is in the proposal's receipt, not on the
brush (`blockout.yaml` refuses fields it does not know); a brush whose
value differs from its mark's last generated one was edited by hand.

### The first cut

`plan_gen` (**Code**) makes what the Boarding Lock study needs
(`crates/tools/plan-gen/fixtures/`, an original cargo-lane map): a frame
with `origin`, explicit marks, lengths in world units in steps of 0.01.

| Mark | Makes |
|---|---|
| `cover`, `high-ground` region, four axis-aligned corners | a `block` brush: the rectangle, `height` tall from `bottom` (default 0) |
| `footpath` path, two points due east or west | a `ramp` brush rising from the first point to the second, `width` wide (even hundredths), `height` tall; turned 180 degrees when it runs west |
| any other tip of the vocabulary | nothing: `unsupported` in the receipt, its fields carried |
| a tip outside it | nothing: `unread`, its fields carried |

A mark takes `brush` (the id it makes, default the mark's id), `group`,
`faces` and `note`. The candidate keeps every brush of the source in its
order, replaces the brushes the marks make, and appends new ones.

| The brush a mark makes | Replaced when |
|---|---|
| new | always |
| made by the mark at the last Accept, unchanged since | always |
| made by the mark at the last Accept, changed or removed by hand since | never: the mark is a `conflict`, the brush stays as the person left it |
| any other | only when the mark names it in `brush`, and it is a structure brush |

A plan is refused, with the mark and field named and nothing proposed,
for: two marks with one id; a tip in the wrong list; too few points, a
repeated point or a region with no area; an outline that is not a
rectangle, or a path that is not one east or west run; a point or brush
outside the frame; no mark the generator makes; an existing brush
replaced without `brush`; a length off the hundredths; a field the tip
does not take; `symmetry` other than `none`.

The receipt names each mark's status (`proposed`, `unchanged`, `kept`,
`conflict`, `unsupported`, `unread`), its brushes as generated, why it
makes nothing, and the source's revision (SHA-256 of its YAML). Accept
is refused when the document's revision has moved since. Studio keeps the
receipt of the last Accept per package in memory
(`app::blockout_plan`): it is written to the package when the sources and
the receipt can share one undo step.

**The Plan layer.** In block-out mode the World draws each mark of the
plan on the ground, labelled with its id and tip, and with `unsupported`,
`unread` or `conflict` in place when the latest ready proposal makes
nothing of it; that proposal's changed brushes are wire. **Show** has a
**Plan** row under **Drawing** once a plan or a draft is there. The draft draws its sketch under the marks with a scale bar.

**The Plan tool.** **Draw** in the pane's **Plan** turns the World's camera
straight down and brings the plan, `plan:<map>`, forward. It draws
on the draft (`app::plan_marks`, the band `ui/screens/world/blockout/plan.rs`):

| Kind | Gesture | Op (`plan.place`) |
|---|---|---|
| Region | drag a rectangle on the ground | `add` of a region, its four corners |
| Path | click its points; a double-click or Enter ends it | `add` of a path |
| Point | click | `add` of a point |
| any | drag a mark's handle | `move` |
| any | the bench's tip picker | `tip` |
| any | Delete, or the bench's Delete mark | `remove` |

A gesture and `plan.place` are one operation, staged the way `plan.draft`
stages a plan. Points land on hundredths of a world unit and the plan's
frame grows to hold every mark (the first mark's frame is the sketch's, or
the mark's bounds and 8 units); a new cover, high-ground or footpath mark
takes the study's sizes (0.9 high, 1.25 high, 2 wide rising 1.25), which a
drawing does not give. Undo and Redo step the draft's marks while the tool
is on or the plan is in front.

The band lists each mark as `makes`,
`unsupported` or `unread`, sets the tip of new marks and of the picked mark
from a list, imports the sketch (at 0.05 units a pixel, centred on
the origin) and sets its scale from two clicked points and the length
between them, and has Generate, Accept and Discard for the draft's
proposal. A draft drawn only by hand needs no read approval; any edit takes
an agent read's approval away. The review before an agent's read is
[concepts.md](concepts.md#flow-1-sketch-to-block-out).

### Base textures

The starter set is the disc's own shaders, in three sets of eight, picked
by tag path in `content/blockout/materials.yaml`. No pixel of the disc is
in the repository: the file holds the paths, a line for each material's
role, the map each set was picked from, and under `fits` the picks the
look flow may rank for each role (`Starter::fitting`; glass and plain
lights fit no floor or wall; [concepts.md](concepts.md#material-look)).

| Set | Picked from | Materials (`starter/<set>_<name>`) |
|---|---|---|
| Human | `03a_oldmombasa` (also 03b, 01b) | `floor`, `wall`, `trim`, `metal`, `concrete`, `ground`, `glass`, `light` |
| Covenant | `07a_highcharity` | `floor`, `wall`, `trim`, `metal`, `panel`, `rock`, `glass`, `light` |
| Forerunner | `08a_deltacliffs` (also 06a, 07a) | `floor`, `wall`, `trim`, `metal`, `panel`, `tech`, `glass`, `light` |

A shader outside the sets is `shad:<tag path>`. The `dev` material uses
the stage's measured grid in builds and a neutral surface in Studio.

Terrain takes these by rule when its slice lands: cliffs the set's rock, ground its
`ground`, water the base's by key. One material a triangle, hard edges;
team trims take the team's colour. A slot is rebound
to any shader of the base by key, or to a bitmap ([pixels.md](pixels.md)).

**How the World draws them.** The game draws each brush's faces as a
live instance under its material's base map ("Into the running game"). The
texture coordinates are the build's: world position over the material's
repeat along the face's dominant axis, so touching brushes read the same
texel either side of their join. A pick's swatch is read by
`scene::shader_looks` from the document's base map, else from the map its
set was picked from (`blockout_textured::Sources`, `app::look`).

The repeat is 2.56 units unless `repeats` in `materials.yaml` gives the
pick its own, 2.56 to 8 (`Starter::repeat`). The Forerunner plate spans
5.12 and its walls and panels 3.84, so a slab top reads as a few large
plates, not a fine grid. Build and live instance take the same repeat
(`instance_models::build_with`).

**Picking a material.** **Made of** in the pane (the grid and the three sets by
name, a tooltip for each role) sets every face role; **Each kind of face** has
a list a role (Floor, Wall, Ceiling, Trim) that sets that role alone, in the
brush's `faces`. Each is one undo step.

### The check pass

`blockout.check` (**Design**) is one list, each finding with a target
the World flies to. It runs after every generation and on demand.

| Check | From | A problem when |
|---|---|---|
| Starts | `playtest.static` | a start off the bots' mesh; a team without one; fewer than the seats |
| Reachability | `playtest.static` | a start that cannot reach another; an island; a trap with no way back |
| Spawn sight | `playtest.static` | two teams' starts see each other within 40 units |
| Game types | `playtest.static` | a mode the plan claims lacks a flag, a bomb, a hill or a start |
| Sight lines | level collision rays between regions' sample points (new) | a line over the limit with no cover; a perch that misses a `sees` target |
| Gauges | brushes and paths against the gauge table (new) | a door a Chief cannot pass; a ledge between jump and crouch-jump height marked as a route; a loop narrower than its vehicle; a slope over the limit on a path |
| Balance | travel along the mesh from each base (new) | a power weapon or the middle over 15 % nearer one team |
| Bounds | a drop from every edge cell (new) | a fall that meets no floor and no kill volume |
| Budget | the build's counts | terrain over 16,000 triangles; collision near its limits; a flood over 200 nodes; pieces over the object budget |
| Collision | `collision_build::verify::check` | the compiler's own sentence; each solid passes it whole and so does the merged level (each merge gives every level leaf its own copy of the solid's tree, so its references lie on its path, merge.rs) |

`playtest.run` (bot matches, heat layers) is the second pass once its
real source is built ([playtest.md](playtest.md)); the static list does
not wait for it.

## The agent skill

`.claude/skills/h2-blockout/SKILL.md` is written against the plan, draft and review methods that are built (it stops at the owner's Accept and uses `blockout.check` only once it is ready); the outline below is the fuller design, in the shape of
`h2-studio-content`: front matter with `name` and a `description` that
says when to use it, then steps with the commands.

```markdown
---
name: h2-blockout
description: Use when starting a new map from a sketch, a plan or a
  list of tips, or when refining a block-out (terrain, brushes, cover,
  base textures). Covers plan.yaml, plan.generate, blockout.* and the
  checks, renders and play-test a block-out lane's report attaches.
---
# Block out a map from a plan
## 1. Find Studio and the game        h2 studio status; session.methods; game.list
## 2. Make or open the map            map.new {name, kind, template: "empty"}
## 3. Read the sketch                 look at the image; plan.set {plan}; plan.check
## 4. Generate                        plan.generate {seed}; plan.result {id}
## 5. Look                            open every render the proposal names
## 6. Check                           blockout.check; playtest.static
## 7. Fix                             change the plan (plan.set) or a brush (blockout.set); at most 5 rounds
## 8. Accept                          plan.accept {id}; review.add for the owner
## 9. Play                            game.connect; maps.load; mirror.player; view.snapshot
## 10. Report                         the plan, the renders, the check list, what stands and why
```

| Rule of the skill | Why |
|---|---|
| Change the plan first, a brush second, never a file by hand | the plan stays the map's source and a later pass can regenerate |
| Look at every render cited | a top view that was not opened proves nothing |
| Use the game that is running; start none beside the owner's | one game |
| A tip the vocabulary lacks goes in the report as unread | the table grows by decision, not by guess |
| The sketch is sent only to the model provider already configured | the owner's drawing is theirs |

Later passes are the same skill entered at step 6 with a narrower aim:
**fix problems**, **cover pass**, **texture pass**, and a **detail
pass** that swaps brushes for the base's own scenery by key. Each ends
in a proposal, as the Output pane's Generate results do.

## Interfaces

Studio's socket API. Every method is planned; `blockout.render` and
`blockout.describe` exist for a single definition and keep their shape.

| Method | Access | Params | Answers |
|---|---|---|---|
| `map.new` | act | gains `template?` (`ground`, `empty`, `courtyard`, `range`, `incursion`) and `size?` | as today |
| `blockout.get` | read | `{map?}` | the document: grid, materials, brushes, zones, terrain header, the build's counts |
| `blockout.mode` | act | `{on?, map?, select?, tool?, cut?, snap?}` | the mode, the package, the picked brush, the grid, the tool, the snaps, the groups, whether the gauges are read, the Draft preview |
| `blockout.add` | act | `{kind \| shape, size?, at, yaw?, form?, faces?, group?, param?, id?}` | `{id, name, brush, verdicts, preview, waits}` |
| `blockout.set`, `blockout.remove` | act | `{id, ...}`, `{id \| group}` | the brush, or the ids removed, with `preview` and `waits` (`blockout.build`: the map is rebuilt by it, not by an edit; a paired game shows the edit as a live instance) |
| `blockout.place` | act | `{tool, from, to?}` | the ids and brushes the tool's gesture made, and `notes`: what the sizes stopped on |
| `blockout.group` | act | `{ids, group?}` | the group (null leaves), its members and every group |
| `blockout.move` | act | `{id \| group, by, whole?}` | the ids moved; a brush of a group moves the group unless `whole` is false |
| `blockout.terrain.stroke` | act | `{tool, at, radius, strength, to?}` | the cells changed, the triangle count |
| `blockout.terrain.read`, `.write` | read, act | `{out}`, `{heights}` (a 16-bit PNG) | the header |
| `blockout.gauges` | read | `{}` | each gauge, its value in units and the tag it was read from |
| `blockout.measure` | read | `{id}` or `{from, to}` | the verdict rows of THIS BRUSH |
| `blockout.build` | act | `{light?: "draft" \| "quick" \| "bake", wait?}` | the receipt: counts, time, what was rebuilt, the `map_id` |
| `blockout.check` | read | `{only?}` | `{ok, problems: [{check, text, target}], budget}` |
| `plan.get`, `plan.set`, `plan.check` | read, act, read | `{map?}`, `{plan, map?}`, `{plan?, map?}` | the plan; the marks it `makes`, `unsupported` and `unread`, and its `references` block with `current` ([visual-bible.md](visual-bible.md#for-the-block-out-generator); writes `plan.yaml`); `ok`, or the refusal naming the mark and field |
| `plan.underlay`, `plan.sketch`, `plan.draft` | act, read, act | `{image?, scale, origin?, turn?, draft?, map?}`, `{draft, grid?}`, `{draft?, plan?, map?}` | the Plan bench's draft: a calibrated sketch, its gridded sheet, staged marks ([concepts.md](concepts.md#flow-1-sketch-to-block-out)); no package file is written |
| `plan.place` | act | `{op?, kind?, tip?, from?, to?, outline?, points?, at?, id?, handle?, draft?, map?}` | one mark of the draft added, moved, retipped or removed: the Plan tool gesture's operation; answers the draft and `mark` |
| `plan.generate` | act | `{seed?, only?, draft?, map?}` | `{id, state}` at once; a draft that is an agent's read only once the owner has approved it |
| `plan.result` | read | `{id?}` | `{state, draft, draft_digest, counts, changed, brushes, unsupported, unread, conflicts, receipt, check, renders: [], will_write}`, or `refused`; nothing is written yet |
| `plan.accept`, `plan.discard` | act | `{id}` | `blockout.yaml` and `plan.receipt.json`, and for a draft `plan.yaml`, `sketch.png` and `sketch.yaml`, written as one undo step, `written`, `changed`, `preview`, `waits: ["blockout.build"]`; refused when the document or the draft changed since the proposal |

| Existing method | Used for |
|---|---|
| `view.snapshot {camera, out}`, `view.layers` | the top view with the plan laid over it, eye-level views at each start and perch |
| `playtest.static`, `playtest.run` | the checks above; bot matches |
| `game.start`, `game.connect`, `mirror.player`, `game.preview` | the one game; Play here; a picture from the game |
| `review.add`, `review.wait` | the owner's verdict on a proposal |
| the game's `maps.load`, `map.reload`, `host.screenshot`, `input.pad` | loading the build, walking it |

## Patches and packages

A new map is a package, and the package is all that is shared.

| In the package | Is | In Git |
|---|---|---|
| `package.toml` | the manifest, with a `map` item (`mode = "fresh"`, the base named) and `requires = ["blockout-materials"]` | yes |
| `sources/<map>/blockout.yaml`, `terrain.png` | the block-out | yes; the PNG through LFS |
| `sources/<map>/plan.yaml`, `sketch.png` | the plan and the owner's own drawing | yes |
| `sources/<map>/*.png` | textures painted or generated for this map | yes |
| `patches.yaml` | `new` for the map's `scnr`, `sbsp` and `ltmp`, each naming its source; `block` ops for placements moved by hand after generation | yes |
| `<data>/maps/<name>/` | the derived map (`[package] tool = "studio"`: the game's Custom Maps, re-listed after each `blockout.build`, [map-select.md](../../extensions/game/map-select.md#custom-maps)), its receipt and `report.json` | never; each machine builds its own from its disc |

| Rule | Because |
|---|---|
| No disc byte in a package | a `Map` material and the base are keys; the receiver's tree supplies them |
| The scope is fixed: this level | a structure is level-local ([frame.md](frame.md), "Scoped patches") |
| `blockout-materials` is its own package | every block-out map shares the Human, Covenant and Forerunner sets of disc shaders; a look change is one package swap |
| On a retail map only `piece` and `clip` brushes exist | a retail structure is not rebuilt; the brushes are a Forge document's pieces, so the map is a Forge map |
| A package built on another disc build is checked by the import preflight | the base's variant is named by hash in the receipt |

## Slices

| # | Slice | Ships | Proof |
|---|---|---|---|
| 1 | Gauges and grid (gauges and verdicts as data in `blockout.gauges {at}`; the World drawing and its toolbar mode are not wired; gravity, step and vehicle size stay `needs` until measured) | `blockout.gauges`, `blockout.measure`, the figures, rings and grid in the World, read-only | on the stage in a running game: the Chief figure against the player (`mirror`), a recorded jump's apex and reach within 2 u of the gauge, a Warthog between two walls set to its width |
| 2 | The document and the build (built; the starter picks in `content/blockout/materials.yaml` are made and checked against the disc) | `blockout.yaml`, `blockout_build::build` to `sbsp` and collision, `map.new {template}`, `blockout.build` | invented-map tests: `verify::check` passes, random segments agree with `collision_build::query`, two builds are byte-equal; the courtyard rebuilt as structure boots (`maps.load`) and a pad script walks the ramp |
| 3 | The tools (first part built: block-out mode as a tool mode of the World, the grid and gauges drawn from `blockout.gauges`, the box brush with grid snap, face handles, one undo step an edit; the Draft preview is the built faces as the `Block-out` layer of the viewport's Draft renderer, rebuilt after each edit; no strip over the World: the grid size is in the View menu, new brushes cut by the Cut tool, the brush tool is a list on the toolbar, and the picked brush's form, material, size, group, snaps and verdicts are the `brush:<package>/<id>` Bench node (`controls::*` only); Find placements lists the brushes under one Block-out kind, groups as nodes, picked in step with the World; the brush tools (Box, Floor, Wall, Ramp, Wedge, Stairs, Platform, Cover, Pillar, Arch, Rock, Bridge), gauge and face snaps, groups. Left: the brush bench's Tag data and Changes tabs, duplicate, array and mirror; Terrain, Zone and Plan are slices 5, 6 and 8) | Block-out mode: every brush tool, snaps, face handles, groups, undo, the brush bench, `blockout.mode`, `add`, `set`, `remove` | frame shots through the UI quality gate (`0b-block-out`, `0c-block-out-brush` with its bench, `0d-block-out-off`); `app::blockout_bench` (the node, its settings and edits), `ui::blockout` (the Block-out group in Find placements), `viewport::blockout` (the Draft's vertices); the courtyard built by socket calls equals the template's build, each tool's brush by `blockout.place`, a group's pick, move and remove as one undo step (`api::tests::blockout_edit_tests`); the snaps' maths and the tools' gestures (`app::blockout_tools`); brush group nodes (`ui::blockout`); one frame shot a tool (`0e-block-out-<tool>`); the textured World: `0f-block-out-textured` (fixture pictures, no disc) and, with the disc (`--ignored`), `0f-block-out-textured-<set>` with each set's real shaders; `blockout-build` (the picks, UVs world-aligned across touching brushes), `viewport::blockout_textured` (looks, batches, the Quick page; every pick resolves on the disc), `app::blockout_bench` (the picker's sets, a face's own material) |
| 4 | Live (built, unit tests pass, not yet proven on a paired game: live instances for every structure edit, the structure's collision committed again for what an edit leaves behind, the fallback named in Problems, the bench's line, Play here, the bake on a bound reload; the game keeps, draws and collides with instances (`world.instance.*`, `edit.collision.pairs`); faces draw their materials' base maps, not a shader's detail or bump) | edits into the running game, Draft light, Play here | `blockout.add` then a player standing on the brush with no `map.reload`; the edit-to-standing time in a dated note (the laptop measures it). Tests: `app::blockout_live::tests` (the calls of each edit kind against an invented game, the bake, the fallback rows, Play here off with no game), `agent::hot::instances::tests`, `native_render::instance_models::tests`, `game::instance_draw::tests`, `sim_collision::hulls::tests`, `agent::hot::collision::tests::pairs_read_what_a_commit_names_in_was` |
| 5 | Terrain and materials | the height grid, the strokes, adaptive triangles, materials by rule (the starter set and the textured World are in slice 3) | a budget test at the largest size; `view.snapshot` top and eye views; a Warthog driven up a slope at the drive limit |
| 6 | Plan and generator (first cut written, not run: `plan_gen` for `cover`, `high-ground` and straight `footpath` marks, unsupported and unread marks carried in the receipt, hand edits kept on regenerate; `plan.*`; Accept as one undo step with the revision check; the Plan layer draws and labels marks. Left: terrain and the other tips, symmetry, gauge words, the prefabs, renders) | `plan.yaml`, the Plan tool, `plan_gen`, `plan.*`, the prefabs | `plan_gen::tests` (Boarding Lock's exact brushes, a second run byte-equal, eight malformed plans refused, a hand edit kept, `only`), `api::tests::plan_tests` (set, generate, result, accept, undo, a late proposal refused), `app::blockout_plan::tests` (the layer's labels), `app::plan_marks::tests` and the Plan tool's tests in `api::tests::plan_draft_tests` (a gesture is its `plan.place`, undo, hundredths, delete, approval taken away, the bench's capture); still to come: three fixture plans: byte-equal on a second run, every tip's check clean, the generated regions against the plan's outlines as an overlap figure |
| 7 | Checks and the skill | `blockout.check`, `h2-blockout`, the proposal in the Output pane | the skill from a committed sketch of ours to a map that loads with every claimed mode ready and no problem left; the report's renders |
| 8 | Zones and baked light | Zone and Door, clusters and portals, the flood check, the Bake stage | a two-room fixture: each room drawn only through its door, node counts under the limit; a baked render beside a quick one |

Slices 1 to 4 are (a). Slices 5 to 7 are (b) and need only slice 2.
Slice 8 waits on [gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md).

## Risks

| Risk | Effect | Answer |
|---|---|---|
| Collision limits | a large terrain cannot compile | the triangle budget, checked before the compile; a level cut into more than one structure BSP is out of scope |
| Splits in the BSP tree raise the surface count past the input's | a level under budget is still refused | slice 2 measures the growth on the largest fixture and sets the budget from it |
| The live rows are unproven on a map of ours | "at once" becomes a rebuild of seconds | slice 4 proves or drops each row; the rebuild path works regardless |
| One cluster draws everything | frame time on a big terrain | measured on the laptop in slice 5; zones in slice 8 |
| The agent misreads a sketch | a map that is not the one drawn | the plan over the underlay is the owner's check before any generation; nothing is written before Accept |
| A generator that makes dull or unplayable maps | hand work after all | the check pass gates playable; taste comes from the plan, the prefabs and the passes, all data |
| The starter textures look poor | the map reads badly | one package to redo; `dev` stays a choice a face |
| Bots' mesh rejects generated ground | the checks cannot run | the stage's ramps and steps are the known shapes; slice 5 adds terrain fixtures to `forge-nav`'s tests |
| Campaign maps need pathfinding the build does not make | AI stands still | multiplayer first; `pathfind::generate` from the collision is a later row |

## Decisions

The owner's picks, 2026-12-04.

| # | Decision | Chosen |
|---|---|---|
| 1 | What a brush is on a map of ours | part of the structure (lit, one body with the level); a crate piece only where asked. The courtyard's pieces move to structure |
| 2 | Where the starter textures come from | the disc's own shaders, picked into three sets: Human, Covenant and Forerunner. `blockout-materials` holds the picks by tag path, no pixels |
| 3 | Who reads an image sketch | the skill's agent, which sends the picture to the model provider; drawing the plan in Studio sends nothing |
| 4 | Carving | subtracting brushes: a brush with `form: cut` removes its volume from the structure and the terrain before collision is built. Cuts apply in brush order |
| 5 | Water | a flat plane with no collision, drawn with a water shader of the base by key (`faces.water` or `materials.water`; the stage's grid until one is named) |
| 6 | Terrain blending | one material a triangle. Blended ground through a blend-map template is a later texture pass |
| 7 | Which vehicles are gauges | Warthog, Ghost and Scorpion by default; the others on a menu |
| 8 | The largest map | 164 world units square of terrain, one structure BSP |

## Not verified

- Whether a section of a map of ours takes a topology change live, and whether a draft section avoids the lightmap-bucket reload.
- The growth of the collision surface count through tree splits on terrain.
- The jump, reach, fall and turn gauges as computed from tags, against a game.
- The native renderer's cost for one cluster of 16,000 terrain triangles and a few hundred brushes.
- Whether the bots' mesh builder accepts adaptive terrain triangles as it accepts the stage's floors.
- The build time of a block-out map, which sets how slow the rebuild rows are.
- Whether a `fresh` map's structure can carry every starter material slot unused without cost at load.

## Related

- [frame.md](frame.md): the window, the World, scoped patches.
- [concepts.md](concepts.md): the sketch's remaining gaps, concept paintings over block-out views, a chosen concept as a proposed look.
- [forge-blockout.md](../../extensions/forge/forge-blockout.md), [forge-blockout-set.md](../../extensions/forge/forge-blockout-set.md): the shapes, the dev textures, pieces in a Forge session.
- [editor-scenario.md](editor-scenario.md#new-maps), [content-stage.md](content-stage.md): the fresh build this one grows from.
- [modeling.md](../../tools/mesh-edit/modeling.md), [modeling-targets.md](../../tools/mesh-edit/modeling-targets.md): the collision compiler, sculpting, portals.
- [structure-bsp.md](../../formats/tags/structure-bsp.md), [collision.md](../../formats/tags/collision.md), [pathfinding.md](../../formats/tags/pathfinding.md): the formats written.
- [playtest.md](playtest.md), [forge-nav.md](../../tools/forge-nav/forge-nav.md): the checks and the bots' mesh.
- [realtime-edits.md](realtime-edits.md): the live paths.
- [gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md): the bake.
