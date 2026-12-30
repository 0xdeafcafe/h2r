# Inspect: why the running game looks and acts as it does

Status: Design, with slice I1 built (the Inspect tool and its hop, the `game:face` and `game:pixel` addresses, `bary` and `vertices` on `render.pick`, the Face lens and its Draft, `check.run geometry.seams`, the strip's speed and step size) and the Views switch built (`render.mode`, `inspect.mode`, View's Shading; the Targets lens and the Draft's modes are not). What else exists is the game's methods marked "has" below, and in Studio the transport actions, the Render passes tree, the debug-view overlays, the Free camera and the live picture.
Code: `crates/apps/studio/src/app/inspect.rs`, `ui/inspect.rs`, `api/inspect.rs`, `play/inspect.rs` and `crates/tools/mesh-edit/src/seams.rs` (I1, built); planned for the other slices in `crates/apps/studio/src/ui/inspect/` and `api/inspect.rs` (Studio), `crates/extensions/agent/src/` and `crates/extensions/game/src/` (the game's methods), `crates/engine/native-render/src/` (the probes). Tests: each slice names its proof.
Switch: none. Every probe is armed by a call and costs nothing unarmed.

| The owner asks | Answered by | Where in the frame |
|---|---|---|
| Can I pause, step, slow and scrub the game? | [Time](#time) | the transport actions of the status bar's game menu, the Bench's strip |
| Why is this pixel this colour? Why is this face lit? | [A pixel](#a-pixel) | a pick in the World, the **Why** lens |
| Why is this seam in the geometry visible? | [A face](#a-face) | a pick in the World, the **Face** lens |
| Why is this AI doing that? | [An AI](#an-ai) | a pick in the World, the **Mind** lens |
| Can I turn each pass, layer and light off or solo it? | [Layers](#layers) | the game's **Layers** lens |
| Can I tweak exposure, the sun, the fog, the lights? | [Live values](#live-values) | the game's **Values** lens, the picked thing's rail |
| Can I see wireframe, normals, lightmap UVs, overdraw, the targets? | [Views](#views) | `render.mode`, View's **Shading**, the **Targets** lens |
| Physics bodies, contacts, scripts, timers? | [Sim](#sim) | the game's **Sim** lens, a body's **Contacts** lens |

Inspect is a capability of the frame, not a window. The World has one
game view, and every inspection is that view in a different projection:
an inspection view (`render.mode`, View's Shading: [Views](#views)). A pick in the
game's picture is a hop to a `game:` address, and the Bench explains the link in
front, in the [one shape](benches.md#one-shape) every bench has. The rule
that must hold: an inspection reads the game or switches a private view of
the drawn frame, and never changes what the simulation computes
(`sim.hashes` are equal with every probe armed or not).

Mockups use invented names, counts and values.

## How it works

### Where it sits in the frame

```text
| Go to… | Package: Unsorted · 0 ▾             • game ▾   > || Step   Aim Edit |
| example ▾ > [G] game > [G] pixel 640,300 @ 9120                              |
+---------------------------+---+----------------------------------------------+
| View      Lighting     Controls | | [G] PIXEL 640,300  tick 9120  view 0  live   |
| World: the game's picture | | | Why  Face  Tag data  Live                    |
|   + pick marker           | | +---------------------------+------------------+
|   + the picked face,      | | | STAGE the pixel, 32x zoom | RAIL             |
|     light or path drawn   | | | Game                      | passes, lights,  |
|     as world lines        | | | STRIP 1x 1/2 1/4 1/10     | lightmap, fog    |
+---------------------------+ | |   ring  [-----|====]  9120 | LINKS shader,    |
| OUTLINE                   | | | CHECKS  COST              | bitmaps, page    |
+---------------------------+---+---------------------------+------------------+
```

| Frame part | Inspect uses | New controls | Kind ([Controls](frame.md#controls)) |
|---|---|---|---|
| Global bar | the transport actions that are there: `>`, `||`; **Step** joins them | **Step** | action |
| Chain row | `game:` links, as any other link | none | tab |
| World tool strip | **Inspect**: a click picks instead of selecting | one tool | tool |
| Viewport | how to draw the scenario | **View**'s **Shading** | segmented |
| Bench header | the link's facts, then its lenses | lenses only | segmented |
| Bench body | stage, rail, strip, checks, cost, links | rows of the kinds below | toggle, segmented, action, picker |
| Foot | **Problems** lists the findings | none | |

The `G` type ([Types and destinations](frame.md#types-and-destinations))
takes these addresses. `game:object/<handle>` exists; `game:face` and `game:pixel` are built (`app/inspect.rs`, read by `app/places.rs`), the rest
are added to it with their slices. `<bsp>` is the BSP's place in the open map's list of BSPs, `c7` is cluster 7 and `i3` is
placement 3 of the instanced geometry, explained in its definition's own space.

| Address | Made by | Primary lens | Other lenses |
|---|---|---|---|
| `game:` (the session's game) | the game session menu, **Go to…** | Layers | Values, Targets, Sim, Perf (the Engine bench's rows) |
| `game:pixel/<view>/<x>,<y>@<frame>` | a Shift-click, or a click that meets nothing | Why (I2); until then Face | Face (the face under it) |
| `game:face/<bsp>/<c cluster or i placement>/<part>/<triangle>` | an Inspect click, a finding's row | Face | Why (the pixel at its centre) |
| `game:object/<handle>` | an Inspect click, the Live rows | Live | Contacts when it has a body, Mind when an actor drives it |
| `game:actor/<datum>` | an Inspect click on a unit, the Sim lens | Mind | Live (its unit) |
| `game:light/<n>` | a row of a pixel's lights, the Layers tree | Light | Tag data (its `ligh` tag) |
| `game:body/<entity>` | the Sim lens, an object's Contacts | Contacts | Live |
| `game:script/<slot>` | the Sim lens | Thread | the script's source (`script:`) |

`render.pick` names the structure hit and objects under the point, nearest first. Outside the World tool, the address chain opens the nearest hit or the pixel for a Shift-click, and the level comes to the front when a tag's tab was there.

### The one shape, for an inspection

| Part of the shape | Holds |
|---|---|
| Here | the game's picture with the pick's marker, and what the lens names drawn in the world: the face and its neighbours, a light's reach, an actor's path and sight lines (a `WorldLineSource`, as the debug views draw) |
| Stage | the picked thing alone: the pixel's neighbourhood zoomed, the face's wire with its lightmap texels, the actor's route from above, a target's picture |
| Rail | the parts as rows (passes, lights, perception records, contacts), then the picked row's fields |
| Strip | time: the speed, the step size and the ring ([Time](#time)) |
| Checks | findings with a severity, also listed in **Problems** |
| Cost | what the probe costs the game while armed: extra draws, readbacks, ring bytes |
| Links | the tags behind it: shader, bitmaps, the lightmap page, the `ligh`, `fog `, `char` tag, the script |

| Bench rule | How Inspect keeps it |
|---|---|
| An edit is a patch | Inspect edits nothing itself. A value shown in a rail that is a tag field is edited through its tag's Tag data path (`patches.add`); a scratch value is a `render.param` until **Bake into tags** ([Live values](#live-values)) |
| Draft first | Face, the projections' Draft modes (wireframe, normals, lightmap, lightmap density and seams) and the seam checks have a Draft from the open level, with no game. Why, Mind, Contacts, Layers and Targets are the game's own state: their stage is **Game** only, a declared hole, and with no game the Bench says `No game is paired` and offers **Start game** |
| API | every row is a Studio method (`inspect.*`), which forwards the game's method named beside it |
| Own game only | Studio launches its game and never attaches to another in its UI, so every read, pick, pause, override and value acts on a game Studio started. `game.connect` and `game.list` are agent API only ([game-view.md](game-view.md#the-one-session)) |

```mermaid
flowchart LR
  C["Inspect click in the World"] --> P["render.pick"]
  P --> H["hop: game:pixel, face, object, actor"]
  H --> B["Bench lens"]
  B -- Why --> X["render.explain"]
  B -- Face --> F["Studio: the level's own mesh"]
  B -- Mind --> A["ai.actor"]
  B -- Contacts --> K["havok.contacts"]
  X --> L["rows link to game:light, tags"]
```

## Time

| Control | Where | Game method | State |
|---|---|---|---|
| Pause, resume | the game menu's transport actions | `host.pause {on}` | has; Studio's `game.control` |
| **Step** (1 tick; the strip sets 1, 5, 30) | the game menu; the strip | `host.step {ticks}` | has |
| Speed `1×  1/2  1/4  1/10` | the strip, a segmented control | `cheat.set {name: "game_speed", value}` | Studio sends it only to its own game and highlights the speed confirmed in the reply |
| Hold on a condition: **Pause when…** (a script wakes, a contact starts, a timer ends) | the strip, a picker | `host.pause.when {on: [{kind, id}], once?}` → `{armed}`; the hold answers as `host.pause` does, with `why` | new |
| The ring: scrub the last N seconds | the strip | `time.ring`, `time.seek` (below) | new |

A paused game keeps drawing its last frame, so picks, probes and private
views all work under the pause. `render.explain`, `render.target` and the
light probe take "the next frame that walks": under a pause the window's
redraw of the held scene is that frame.

### The ring

| Method | Access | Params | Result |
|---|---|---|---|
| `time.ring` | act | `{seconds?}`: 0 turns it off; none reads | `{on, from_tick, to_tick, keyframes, bytes, cap, why?}` |
| `time.seek` | act | `{tick}` inside the ring; `{live: true}` returns to the newest tick | `{tick, held, replayed}`: the game holds at `tick` |

The ring is the film player's session ring turned on the live game. The
recorder already writes the inputs of every tick, and `theater.seek` already
loads the nearest keyframe and replays to a tick (`theater.keyframes`: one
entry for each stretch of 150 ticks). `time.ring` keeps the same keyframes
(`snapshot_glue.rs`) for the last `seconds` of play, and `time.seek` loads
one and replays the recorded inputs to the tick, then holds.

| Rule | |
|---|---|
| A seek is a view | at a past tick every read and probe works; **Resume** there asks: return to live, or play on from here and drop the ring's later ticks |
| Refusals | Live, co-op, a client, a recording film and an active editor file preparation refuse the ring by name, as snapshots refuse them ([snapshots.md](../../runtime/snapshot/snapshots.md)) |
| Replay is exact or it says so | the replayed tick's `sim.hashes` are compared with the hash kept for that tick; a mismatch marks the ring `diverged at <tick>` and the strip says it |
| Cost | shown in the Cost rows from `time.ring`'s `bytes`; the ring is off until the strip's **Keep last 30 s** toggle is on |

Until the ring is built the strip scrubs pictures only: Studio keeps the
last 30 s of `render.picture` frames with their ticks, and the stage shows
a past frame marked `picture only`. Nothing can be picked in it.

## Pick anything

### Available in World

Press **I** to take Inspect. A click in the released game picture keeps the
nearest hit beside the game. Other hits are links. Shift-click asks for a
pixel, including dynamic light readings and transparent surfaces. Arrow
keys over the focused picture move the crosshair one game pixel. **Why**
shows the last pixel's frame, view and window size. The copy button
keeps its full address. The brightest measured dynamic light and any
probe notes appear above **Surface**. **Other hits** lists the other
intersections nearest first, with their distance, test and source.
Object hits use bounding spheres. Resuming a paused game clears the sample.
Press **F6** to pause or resume the game.
**Open material** follows the hit shader in the matching level.
**Passes at this pixel** is unavailable because the game's pick reports
intersections and light contributions. It has no per-pass colour samples.

Face compares an edge and its neighbour in a local projection and in
lightmap UV space. A lightmap seam is labelled on the selected edge and
the status bar counts findings on the selected face. Click a shared edge in the picture or select its row
below to change edges. `inspect.face {address, show: true, edge}` selects
the same edge by its zero-based number. `show` brings the camera round to the
front of a face that was not in hand; a click in the picture leaves it.

Return opens the neighbour. Vertices shows the three corners. A gap
suggests where to look for a seam. Check all faces sends geometry
findings to Problems. Instances still use definition space.

Layers brings the Passes pane beside the pick (`ui/inspect.rs`,
`ui/screens/running/passes.rs`): each pass group of the last frame with
On, Off and Solo, and Reset all over them. Why has the same pane next to
Other hits. [Running game → Rendering](design/running-game.md#rendering)
keeps the single operations and the timing. Values
shows numeric settings from Studio's renderer for copying. It cannot
infer a writable tag field from a number. The browser has no paired game
and disables Inspect. The following designs describe the remaining probes
and the planned displays that use them.


### A pixel

```text
[G] PIXEL 640,300  tick 9120                         Why | Face | Live
+------------------------------+----------------------------------------------+
| STAGE 32x zoom, the texel    | FINAL  0.41 0.36 0.30                        |
| grid of the lightmap page    | HIT    structure  cluster 7 part 2 tri 418   |
| drawn over it                | SHADER [H] wall_panel > Material             |
|                              | PASSES                          delta        |
|                              |  v0/opaque/world#0   lightmap    +0.22 ...   |
|                              |  v0/opaque/lights#0  light 3     +0.14 ...   |
|                              |  v0/sorted/fog#0     fog         +0.05 ...   |
|                              | LIGHTS  [G] light 3  0.31   layer 12  Solo   |
|                              | LIGHTMAP page 4  uv 0.412,0.730  texel 52,93 |
|                              | FOG  planar  amount 0.12  [T] fog > Tag data |
+------------------------------+----------------------------------------------+
```

`render.pick {lights: true}` answers the hit, the shader and the dynamic
lights. One new method answers the rest in one frame, so every number is of
the same frame.

| Method | Access | Params |
|---|---|---|
| `render.explain` | read | `{x, y, unit?, view?}`, as `render.pick` takes them |

| Result field | Holds | Read from |
|---|---|---|
| `frame`, `view`, `hit` | the frame and `render.pick`'s nearest structure or object hit, with `bary` (the point's barycentrics in the triangle) | `crates/extensions/game-render/src/render_pick.rs`, `native_render::world_pick::pick` |
| `final` | the displayed colour at the point, and the target's format | the display target, one texel |
| `passes[]` | `{op, pass, stage, before, after, delta, wrote}` for every op of the walk that had the view's colour target bound, in the walk's order; `op` is a `render.passes` id, so each row has its **Off** and **Solo** | a one-texel read of the target after each op: `target_tap` generalised from one `{stage, nth}` to every op of one walk (`frame_graph.rs`, `Walk::tap`) |
| `lights[]` | as `render.pick`'s: `{n, position, layer, contribution, rgb}` | `native_render::light_probe` |
| `lightmap` | `{page, bitmap, uv, texel: [x, y], size, rgb, filtered_rgb}`: the page the batch binds, the UV interpolated at `bary`, the texel under it, its stored colour and the filtered sample the shader read; null when the batch has no page | the hit triangle's lightmap UV stream and the batch's page (`world.wgsl`'s `lightmap_uv` and `lightmap` binding); the texel is read from the page's texture |
| `shader` | `{tag, template, vertex, pixel}`: the tag's name and the translated programs' ids, as `render.programs` lists them | the hit's batch |
| `bitmaps[]` | `{stage, tag, uv, mip}` for each texture the batch binds | the batch's bind group and the UVs at `bary` |
| `fog` | `{kind: planar or atmospheric or patchy, tag, amount, colour, distance}`; `amount` is the fog ops' share of `passes[]`, measured, not modelled | `native_render::fog` (the frame's fog item) and the `pass.fog` rows |
| `notes` | what could not be read (a depth-writing draw, a target format with no texel read, an object hit with no triangle) | |

| Question | The row that answers it |
|---|---|
| Why is this face lit? | `lights[]` names each dynamic light with its share; `lightmap.rgb` is the baked share; a light's row hops to `game:light/<n>`, whose stage is `render.lights.mask` |
| Why is it lit only up to a line? | the light whose mask has that edge; its lens shows the light's volume and its shadow casters |
| Which pass made it this colour? | the largest `delta` in `passes[]`; **Solo** on the row redraws the picture with that op alone |
| Is it the lightmap or the texture? | View's **Shading > Lightmap only** ([Views](#views)), and the `lightmap` row's texel |

Cost: one extra texel copy an op and the light probe's second draw of each
light, for one frame, armed by the call. An object hit is tested against
its bounding sphere; `render.explain` adds a triangle test of the object's
drawn model at the frame's pose so `bary`, the UVs and the region name are
exact (`native_render::model`, the pose the frame drew).

### A face

A face is explained by Studio from the level it has open, not by the game.
`render.pick` already names `bsp`, `cluster` or `instance`, `part` and
`triangle` of the drawn structure, and the open level's `sbsp` holds the
same mesh. So the Face lens has a Draft, works with no game, and the same
analysis runs over a whole level as a check. The **Level geometry** heading
marks the source. In **Surface**, a pixel's face row opens the Face lens in the same pane. Other hits open their
own details and object hits open [Running game](design/running-game.md).
The picture outlines cluster faces and marks the selected edge in gold.
Selecting a **Finding** shows its explanation below the list and selects
the corresponding edge when it has one. **Face measurements** in the
face heading shows the local projection, UV plot and **Copy face**.

The **Lightmap coordinates** grid labels both faces and marks the selected
edge on each. When the centres of two UV islands are more than three
times the larger island's span apart, **Shortened gap** brings them closer
at the same scale. Use **Page spacing** in the heading to see the actual
separation. **Gap** always gives the measured fraction of the page.

The pane below the picture switches between **Neighbours** and **Vertices**.
Select an edge to compare the two faces or double-click to open the
neighbour. The toolbar above the table holds the speed, step size and
seam check. Where space allows it also shows Pause or Resume, Step and
the current tick.

| Studio method | Params | Result |
|---|---|---|
| `inspect.face` | `{address}` or `{bsp, cluster or instance, part, triangle}` | `{triangle: {positions[3], normals[3], uvs[3], lightmap_uvs[3], area, texels_per_unit}, face_normal, material, shader, lightmap: {page, rect}, neighbours[3], findings[]}` |
| `check.run {what: "geometry.seams", target?}` | none (every BSP of the open level), `bsp:<n>` or `bsp:<n>/c<cluster>` | every finding of the target as rows (`area`, `code`, `severity`, `message`, `target` the face's address, `at`, `size`, `edge`); `all` does not run it. The rows are not yet in **Problems** |

`neighbours[]` has one row an edge: `{edge, triangle, part, shared, normal_angle, uv_gap, lightmap_gap}`, where `shared` is `welded` (the same two vertices), `coincident` (equal positions, different vertices) or `none`.

| Finding | Means | Seen in the game as |
|---|---|---|
| `open_edge` | an edge with no neighbour that is not on the level's boundary | a crack to the sky or the clear colour |
| `t_junction` | a vertex of another triangle lies on this edge, inside it | a sparkling line of single pixels along the edge |
| `crack` | neighbour edges whose ends differ by more than a tolerance | a gap that opens with distance |
| `normal_split` | coincident vertices whose normals differ by more than an angle | a hard shading line across a smooth wall |
| `lightmap_seam` | neighbours that are joined in the world and apart in the lightmap: their lightmap coordinates at the joint differ by more than a threshold (the page's texels are not compared yet) | a brightness step along the edge |
| `lightmap_bleed` | a triangle's lightmap rect within one texel of another chart's | a dark or bright fringe at the edge |
| `degenerate` | a zero-area triangle, or two that face each other in one plane | flicker |
| `instance_gap` | an instanced placement's edge that meets a cluster's with no shared vertex (`mesh_edit::seams::instance_gaps`; the level check does not run it yet: the placements' transforms are not read for it) | a line where a placed piece meets the wall |

Each finding has `at` (a world point), `size`, `edge` and `why` in one line.
A click on a finding's row frames it in the World and draws the edge. The
analysis is one module of the mesh kernel (`crates/tools/mesh-edit/src/seams.rs`),
over the vertex and index streams of a section (`mesh_edit::Source`); Studio runs it over a BSP's clusters as one soup, so a cluster's border is a joint. A
level's edge is not an open edge: an edge on a face of the soup's bounding box is left out.

The game adds two things. `render.pick`'s structure hit gains `bary` and
`vertices` (the three vertex indices in the part), so Studio finds the same
triangle whatever the index order. The seam views of [Views](#views) show
in the game's picture what the findings list.

### An AI

Pause the game in Studio and each actor's internal state is drawn in the
World, next to its unit. The Mind lens shows the same state for the picked
actor. The state is what the actor holds at the tick it is paused on:
step, and it is read again.

```text
[G] ACTOR 0x2f1a  elite_major  squad bridge_guard  team covenant    Mind | Live
+-----------------------------+-----------------------------------------------+
| STAGE the route from above: | STACK  combat > engage > fight_ranged   12 t  |
| path points, goal, firing   | TARGET [G] player 0   visible   8.2 wu        |
| position, sight lines to    | KNOWS                       seen    status    |
| each known prop             |  [G] player 0      *        9118    visible   |
|                             |  [G] marine 0x2e   .        9002    inferred  |
|                             | PATH   goal firing point 14   6 points  ok    |
+-----------------------------+-----------------------------------------------+
```

| Where | Draws |
|---|---|
| The World, per actor | beside its unit: the behaviour stack, the target, the known props (a line to each, coloured by status) and the path with its goal and firing position, as world lines and a plate |
| The Mind lens | the same rows for the picked actor, its stage the route from above with the `nav` debug view's sectors under it |

`world.ai` lists the actors with datum, unit, squad, team, top behaviour,
combat status, sector and focus object. One method reads the rest.

| Method | Access | Params | Result |
|---|---|---|---|
| `ai.actor` | read | `{actor}` (a datum) or `{unit}` | `{at, actor, unit, character, squad, team, combat_status, stack: [{layer, id, name, since}], target: {object, prop, status}, props: [{prop, object, class, status, last_seen, last_position, distance, selected}], firing_position: {index, position}, path: {status, goal, points[], age}, orders: {squad_order, zone}, script: {slot}}` |

| Field group | Read from | Owner |
|---|---|---|
| `stack` | the actor's four behaviour frames, as `world.ai` reads the top one (`crates/extensions/agent/src/ai.rs`), with the retail names table | retail code, read as records |
| `props`, `target` | the actor's prop records and the selected one (`crates/engine/sim-ai/src/props/`, `perception.rs`, `targeting/`) | Rust |
| `firing_position` | `sim-ai/src/firing_positions/` | Rust |
| `path` | the actor's path record and its points (`sim-ai/src/path/`) | Rust |
| `orders`, `script` | the squad's order record and the actor's command-script thread | retail code, read as records |

The behaviours themselves are retail code
([ai-boundary.md](../../engine/sim-ai/ai-boundary.md): Rust owns what an
actor knows and where it can go; retail keeps how it decides). Inspect
shows the state a decision was made from, not the decision's reasons: no
trace is recorded, and nothing hooks the behaviour code. The reads happen
only in Studio's own game, and a read is outside the hashed state, so
`sim.hashes` are equal with the plates drawn or not. **Pause when…**
([Time](#time)) holds the game on a script's wake, a contact or a timer,
so the plates are there at the moment that matters.

## Layers

The game owns pass overrides, so Inspect and the Rendering page show the
same ones. Inspect turns whole pass groups; the Rendering page also turns
single operations. The tree below describes the planned per-layer controls.

```text
LAYERS                                          frame 5120  tick 9120
 v view 0
   v opaque
       world                  mandatory
       objects               [On  Off  Solo]
       lights
         layer 12 diffuse    [On  Off  Solo]
         layer 13 specular   [On  Off  Solo]
         light 3  [G]        [On  Off  Solo]     4.2 -1.0 2.6
   v sorted
       fog                   [On  Off  Solo]
 v structure
       layer 15              [On  Off  Solo]
       cluster 7 part 2      [On  Off  Solo]     (added by a pick)
 Reset all
```

| Row kind | Listed by | Switched by | State |
|---|---|---|---|
| Pass groups and ops | `render.passes` | `render.pass.set {id, mode}` | has |
| Structure layers and parts | `render.toggle` (`structure.*`) | `render.toggle {name, on}` | has, on and off only |
| Light layers and single lights | `render.toggle` (`light.*`), `sim.lights` | `render.toggle {name, on}` | has, on and off only |
| All of them as one tree, with Solo | `render.layers` → `{frame, tree, overrides}`: the pass tree with `structure` and `lights` branches, each light row carrying `{n, position, object, tag}` | `render.pass.set` takes `structure.*` and `light.*` ids with `off`, `solo` and `on` | new: one listing, and Solo for lights and structure (a solo light skips every other light; a solo part hides the other structure parts) |

A pick adds its rows: `render.pick`'s `parts[].toggle` and a pixel's
`lights[].n` are the ids, so "hide this surface" and "solo this light" are
one click from the Why lens. The overrides are the game's private view
overrides ([agent-api-render-passes.md](../../extensions/agent/agent-api-render-passes.md)):
never saved, never in the sim. The lens header's read-out says how many are
held, and **Reset all** releases them.

## Live values

Two kinds of value, and only one is new.

| Kind | What it is | Edited by | Saved as |
|---|---|---|---|
| A tag field that fed the picked thing | the fog tag's density and colour, a `ligh` tag's colour and intensity, the sky's sun, a shader's parameters | the field's own editor in the rail, the same write path as the Tag data tab (class Field: the game takes it next frame) | a patch at once, in the write target; undo removes it |
| A scratch value | a `render.param`: a multiplier or override the renderer reads each frame, for looking before deciding | a slider row in the Values lens | nothing until **Bake into tags**, then one patch a source field |

`render.param` exists (`Hub::declare_param` and `Hub::declare_param_with`,
`crates/platform/hot-render/src/lib.rs`). The game declares these in
`crates/extensions/game-core/src/hot_glue.rs` (so far the `sun.*` rows), each read once a frame where
the named stage builds its uniforms.

| Param | Default | Scales or sets | Read in | Bakes into |
|---|---|---|---|---|
| `display.exposure` | 1 | the final colour before the display transfer (stops, as a power of two) | the last post stage (`screen_gpu.rs`) | nothing: no tag holds it ([Decisions](#decisions) 5) |
| `lightmap.scale` | 1 | the lightmap sample of the world pass | `world.wgsl`'s uniform | the level's lightmap recipe ([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md)) once it exists; else nothing |
| `light.scale`, `light.specular` | 1 | every dynamic light's layer 12 and layer 13 colour | `native_lights_glue.rs` | each `ligh` tag's intensity, on request |
| `light.<n>.scale` | 1 | one light, made by the first call that names it, as `light.skip<N>` is | the same | that light's `ligh` tag |
| `sun.scale`, `sun.yaw`, `sun.pitch` (built; degrees, NaN is the tag's) | 1, tag, tag | the sun's strength and direction where the frame has one (`sun_live.rs`, read by `GpuWorld::sun_frame`; `render.sun` sets the same state) | the sun's uniforms | the `sky ` tag's light |
| `sun.time`, `sun.time.speed`, `sun.time.real`, `moon.*`, `night.floor` (built) | NaN, 0, 0 | the time of day on the map's world, the moon and the night's floor ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Day and night") | the sun's uniforms, the sky tint | the map's `wrld` tag |
| `own.lamp.*`, `own.above.*`, `own.below.*` (`.r`, `.g`, `.b`), `own.through` (built) | NaN | the light a sky of the level's own gives its clouds and mist, in force once all ten are set and no clock is ([clouds.md](../../engine/native-render/post/clouds.md#a-sky-of-the-levels-own)) | `native_render::own_light` | `own_light` in the map's environment file |
| `grade.contrast`, `grade.colour` (built) | NaN | the map's own contrast (0 to 0.5) and strength of colour (0.5 to 1.3) under Dynamic lighting, in force once both are set ([glamour.md](../../engine/native-render/post/glamour.md#a-maps-own-contrast-and-colour)) | `native_render::glamour` | `grade` in the map's environment file |
| `lightmap.scale` (built) | 1 | a multiplier on the structure's retail lightmap page (the sun stage's, the arm's light, or the plain fetch; the Halo 1 placeholder's page): the frame blocks carry `scale - 1` (`program::frame_pixel` `alpha_ref.z`, `h1::world::frame_bytes` `fog_colour.w`) | `options.rs` | retail's page |
| `lightmap.source`, `shadows.source` (built) | 0 | a knob the Lighting row sets, forced over it for an A/B on one running game: 0 the row's; `lightmap.source` 1 retail's pages, 2 our bundle where a BSP has one; `shadows.source` 1 Retail, 2 High, 3 Ultra, 4 Off (`RenderOptions::with_forced_knobs`, [graphics-options.md](../../engine/native-render/post/graphics-options.md), "Internal knobs") | `options.rs` | nothing |
| `lightmap.view` (built) | 0 | which term the layer-3 arm draws where it draws a bundle (retail pages untouched): 0 the light, 1 ambient with its vectors, 2 the sun term, 3 the drawn shade (grey), 4 the baked `sun.w` (grey), 5 the ambient alone; the frame block carries it (`program::frame_pixel` `alpha_ref.w`, `xps_lm_view`) | `options.rs` | 0 |
| `glow.lights` (built) | 1 | under Lighting Dynamic, whether glowing objects cast their glow lights (1) or not (0), for an A/B ([glow-lights.md](../../engine/native-render/lighting/glow-lights.md)) | `native_render::glow_lights` | nothing |
| `glow.lights.scale` (built) | 2 | a multiplier on every glow light's colour | `native_render::glow_lights` | nothing |
| `emitted.lights` (built) | 1 | under Lighting Dynamic, whether plasma bolts in flight and shield hits and pops cast their lights (1) or not (0) ([emitted-lights.md](../../engine/native-render/lighting/emitted-lights.md)) | `native_render::glow_lights` | nothing |
| `lights.budget` (built) | 20 | under Lighting Dynamic, how many of the game's own lights a view ranks at full weight (3: retail's, which fades muzzle flashes and blasts out; at most 32) ([dynamic-lighting.md](../../engine/native-render/lighting/dynamic-lighting.md), "Gunfire and explosions") | `native_render::glow_lights` | nothing |
| `flashlight.spot` (built) | 1 | under Lighting Dynamic, whether the first-person flashlight draws as a gelled spot (1) or with retail's program (0) ([flashlight-spot.md](../../engine/native-render/lighting/flashlight-spot.md)) | `native_render::glow_lights` | nothing |
| `flashlight.focus` (built) | 1.2 | Dynamic flashlight focus, from 1 (the map's width) to 2 (tightest). Applies while `flashlight.spot` is on. | `native_render::glow_lights` | nothing |
| `headlights.beam` (built) | 1 | under Lighting Dynamic, whether vehicle headlights draw as soft beams (1) or with retail's program (0) ([headlights.md](../../engine/native-render/lighting/headlights.md)) | `native_render::glow_lights` | nothing |
| `headlights.range`, `headlights.scale` (built) | 2.5, 6 | the beams' reach (1 to 4, times the tag's; NaN the default) and strength (0 to 16, times the tag's colour A, drawn in as many passes as keep each under 1). Apply while `headlights.beam` is on | `native_render::glow_lights` | nothing |
| `dynamic.ambient`, `dynamic.sun`, `dynamic.sun_saturation` (built) | 0.6, 1, 0.3 | under Dynamic, scales on every cluster's sky hemisphere and sun, and how much of the sky light's hue the sun keeps (0 white) ([dynamic-cluster-light.md](../../engine/native-render/lighting/dynamic-cluster-light.md), "Dials") | `native_render::cluster_light::dials` | nothing |
| `dynamic.gi`, `dynamic.gi.bounce`, `dynamic.gi.fill` (built) | 1, 1, 0.25 | under Dynamic, 1 lights interiors from the probe volume (the sky's, the sun's bounce and the glow and baked lights, traced at load) and 0 from each cluster's hemisphere; the bounce's scale; the share of the hemisphere kept where no sky is seen ([dynamic-cluster-light.md](../../engine/native-render/lighting/dynamic-cluster-light.md), "Probe volume") | `native_render::cluster_light::dials` | nothing |
| `exposure.lock` (built) | NaN | under Dynamic, holds the exposure at these stops; NaN runs the adaptive law. For measures against Retail | `native_render::exposure` | nothing |
| `nobake.sun`, `nobake.sky` (built) | 0.9, 1.4 | under Dynamic on a BSP with no bundle, the sky sun's strength in page units and the sky term's gain (both **Guess**; [dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "No bake") | `native_render::nobake` | nothing |
| `sky.authored`, `sky.cloud`, `sky.repaint` (built; NaN is the item's) | NaN (0.6, 0.5, 0.5) | under Dynamic, the painted sky's share against the model; how far cloud cover dims and greys the sky light; the dome's tint (read by nothing yet) | `native_render::atmosphere` | the map's `sky-light` item, by **Save to scenario...** |
| `atmo.rayleigh`, `atmo.mie`, `atmo.albedo`, `atmo.scale` (built; NaN is the item's) | NaN (1, 1, 0.3, 0.05) | under Dynamic, the model's Rayleigh and Mie scales, the ground albedo, and km of air a world unit | `native_render::atmosphere` | the same |
| `fog.aerial` (built; NaN is the item's) | NaN (0.5) | under Dynamic, the aerial perspective's share against Halo's fog; saved with the sky light, read by no pass | `native_render::atmosphere` | the same |
| `flare.skip`, `flare.glow`, `flare.sky`, `flare.depth` (built) | 0, 1, 1, 1 | a bit mask of reflection indices left out of the flare pass, the late glow, the sky's flares, the reflections' depth test: to isolate a flare's part live | `native_render::flare_debug` | nothing |
| `particle.sun`, `particle.shadow` (built) | 0.6, 1 | under Dynamic, the sun's share of a blended particle's light through the cascades (0 retail's colour), and the gain on blended particles' opacity in the soft shadow they cast on the ground (0 none, at most 4) ([native-particles.md](../../engine/native-render/objects/native-particles.md), "Sun and smoke shadows") | `native_render::particle_light` | nothing |
| `fog.density`, `fog.colour` | 1, tag | the frame's fog item | `native_render::fog`, `fog_gpu.rs` | the `fog ` or `fpch` tag |
| `glow.scale` | 1 | the post glow | `glow.rs` | nothing |
| `shadow.darkness` | 1 | object shadows | the object-shadow stage (`frame_graph/shadows.rs`) | nothing |

The listing grows so a client can draw a row without a table of its own:

| Method | Change | Result row |
|---|---|---|
| `render.param` (list) | each row adds the fields at the right | `{name, value, default, about, kind: scalar or angle or colour, min, max, step, unit, source?: {tag, path, op: scale or set}}` |
| `render.param {name, value}` | `value` may be three numbers for a `colour` | the row |
| `render.params.reset` | new: every param back to its default | `{reset}` |

| Rule | |
|---|---|
| Undo | a drag is one step of Studio's undo stack; undo sends the value before it. The game keeps no history |
| Changed is visible | the Values lens lists changed params first, each with **Reset**; the game session menu says `3 values changed` while any is off its default |
| Bake | **Bake into tags** on a row with a `source` writes `patches.add` (`set`) of the field at the tag's value times the scale (or the set value), then resets the param, so the picture does not change. It is one undo step. A row with no source has the action off, with the reason |
| Never in the sim | a param is read by render stages only. A value the simulation reads (a light the AI sees by, fog that hides a target) is changed as a tag field, not as a param |
| Retail look | every default draws the retail frame; a param off its default is named on the game's editor plate |

## Views

Use `render.mode` or Studio’s `inspect.mode` to choose how the game draws
the scenario. **Lit** shows the finished game picture by default. Geometry
and lighting inspection views are private to the editor and leave the
simulation unchanged. A view the game cannot draw goes back to the one
before, and the bench says why.

In World, [View → Shading](frame.md#one-world) offers Game, Flat,
Lightmap only, Texel density and Collision. The API exposes the remaining
views.

| View group | Modes | API projection |
|---|---|---|
| Geometry | `wireframe`, `normals`, `depth`, `overdraw` | `preview` |
| Lighting | `lightmap`, `lightmap_density`, `lightmap_seams`, `lights` | `lighting_art` |
| Lit | `lit` | `full` |

| Method | Access | Params | Result |
|---|---|---|---|
| `render.mode` | act, built | none lists; `{name}` sets; `{name: null}` or `{name: "lit"}` resets | `{mode, projection, modes: [{name, projection, about, why?}]}` |
| `render.targets` | read | none | `{frame, targets: [{name, width, height, format, kind: colour or depth, written_by: [op]}]}` |
| `render.target` | read | has; grows to take depth targets and `Rgba16Float` | adds `range: [min, max]` when the PNG is a remapped depth or float target |

| Mode | Shows | How it is drawn |
|---|---|---|
| `lit` | the game | built |
| `wireframe` | every drawn triangle's edges over a dimmed frame, structure and objects in two colours | built: barycentric edges in the fragment shaders of `world.wgsl` and `models.wgsl`, the frame dimmed to a quarter; the GPU says where in its triangle a pixel is; one that can't takes the corner from the vertex's index, exact only where triangles share no vertices |
| `normals` | the shaded normal as a colour | built: a branch of both fragment shaders chosen by the frame uniform's `depth.w` (`debug_mode::DebugMode::code`) |
| `lightmap` | the lightmap alone, no base map, no dynamic lights | built: the same branch; objects have no lightmap and draw grey, in the game's object programs too |
| `lightmap_density` | texels a world unit as a colour ramp, with the texel grid drawn near the camera | built: the branch, from the lightmap UV's and the world position's screen derivatives and the page's size (a log ramp, 1/4 to 16 texels a unit) |
| `lightmap_seams` | the findings of [A face](#a-face) as lines, and the edges where neighbouring triangles sample lightmap texels further apart than a threshold | the game draws `lightmap`; the lines are world lines from Studio's findings, not drawn yet |
| `overdraw` | how many times each pixel was written, as a ramp | built for the world's and the objects' fixed passes: an additive, depth-free pipeline of the same shaders counts into the colour, cleared before the world's first pass; red is the count times 16, not a ramp |
| `lights` | how many dynamic lights touched each pixel | not built: `render.mode` refuses it by name |
| `depth` | the view's depth, linear | built: the branch, near is bright |

The mode draws in the window's picture: the owner looks at the World, and
the game is Studio's own. In Draft the same switch drives Studio's own
render for `wireframe`, `normals`, `lightmap`, `lightmap_density` and
`lightmap_seams`; the other modes are greyed with `needs the game`, and
`Full` draws the Draft as it is. Those five modes have Draft, Game and Diff
on the stage, through `bench.stage`.

A switch that needs the game (a game-only mode, **Walk here**, **Launch**, the Player or fly camera, scripts on or off) shows no Halo 2
menu, movie or loading screen: the World keeps Studio's own frame with a
`Preparing the live view of <level>…` pill until the game's first frame in the level, then
cuts to it ([game-view.md](game-view.md#no-loading-screens)).

The Targets lens is the render-target browser: `render.targets` as the
rail's list, the picked target's `render.target` PNG on the stage, and a
picker for the op to read it after (`stage`, `nth`). It reads on a click
and on **Refresh**, never by itself each frame: a target read waits for a
frame and copies a texture.

## Sim

The Sim lens of the game lists what the simulation holds, each row a chip
that hops to its address. The same rows appear for one picked object.

| Rows | Method | State | A row's lens shows |
|---|---|---|---|
| Bodies | `havok.bodies {near?, radius?, limit?}` | has | Contacts: the body's shape, mass, velocity, state, its `havok.contacts {object}` points with normal, distance and impulse, and its `havok.agents` pairs |
| Bodies and contacts in the picture | `debug.view` names `havok_bodies` (shapes, coloured by `active`, `inactive`, `fixed`) and `havok_contacts` (a point and its normal, scaled by impulse) | new names on a built method | drawn in Here by the game's debug views (`crates/extensions/game-render/src/debug_views.rs`) from the same reads |
| A ray | `collision.trace {start, delta, flags}` | has | the Inspect tool with Alt held traces from the camera through the click and lists what it hit |
| Scripts | `hs.threads`, `hs.globals`, `hs.calls` | has | Thread: the script's name and kind, its wake tick, the calls it made since the bench opened, and a link to its source |
| Actors and squads | `world.ai`, `sim.ai.squads` | has | Mind ([An AI](#an-ai)) |
| Timers | `sim.timers` → `{tick, timers: [{kind, owner, name, started, ends, remaining}]}` | new | a read-out row each, soonest first |
| Events | `sim.events {kinds?}` | has | the last tick's deaths, damage and deletes, under the timers |

| `sim.timers` kind | Read from |
|---|---|
| `script_wake` | a script thread's wake tick (`hs.threads`) |
| `round`, `respawn` | the game engine's round clock and each player's respawn tick (`crates/engine/sim-game`, `sim-players`) |
| `rules` | timers a `.rules` script holds (the rules engine's own table) |
| `object` | an item's respawn and a detonation's fuse (`sim-objects`) |
| `ai_pair` | the AI pair timers (`sim-ai/src/pair_timers.rs`) |

**Pause when…** takes a script's wake, a contact's start on a body and a
timer's end as conditions, so the game holds on the tick the thing happens.
The Sim lens edits nothing: an object is changed through its placement or
tag, and `world.object.set` stays a method for agents.

## Interfaces

New methods of the game ([agent-api.md](../../extensions/agent/agent-api.md)),
with the slice that adds each.

| Method | Access | Slice | Section |
|---|---|---|---|
| `render.explain` | read | I2 | [A pixel](#a-pixel) |
| `render.pick` gains `bary`, `vertices` (built) | read | I1 | [A face](#a-face) |
| `render.layers`; `render.pass.set` takes `structure.*` and `light.*` | read, act | I3 | [Layers](#layers) |
| `render.param` rows gain `kind`, range and `source`; `render.params.reset`; the declared params | act | I4 | [Live values](#live-values) |
| `ai.actor` | read | I5 | [An AI](#an-ai) |
| `render.mode` (with its projection), `render.targets`; `render.target` takes depth and float | act, read, read | I6 | [Views](#views) |
| `debug.view` names `havok_bodies`, `havok_contacts`; `sim.timers` | act, read | I7 | [Sim](#sim) |
| `host.pause.when` | act | I5 | [Time](#time) |
| `time.ring`, `time.seek` | act | I9 | [The ring](#the-ring) |

Studio's methods ([agent-api.md](agent-api/agent-api.md)): `inspect.pick {x, y}`
(the hop a click makes), `inspect.get {address, lens}` (the lens's rows as
the Bench shows them), `inspect.face`, `inspect.layers.set`,
`inspect.value.set`, `inspect.value.bake`, `inspect.mode {projection?, name?}` and
`inspect.time {pause?, step?, speed?, seek?}`. Each forwards the game's
method and adds the chips, so the assistant and agents get the Bench's answer.

## Build slices

In order of value to the owner's questions. Each slice ships a lens that
is whole by itself.

| # | Slice | Game side | Studio side | Proof |
|---|---|---|---|---|
| I1 (built) | The pick and the frame: the Inspect tool, `game:` addresses, the hop, the rail of hits, **Step** and the speed on the strip. The Face lens with its Draft and `check.run geometry.seams` | `bary`, `vertices` on `render.pick` | `app/places.rs`, `ui/inspect/`, the seam analysis in `mesh-edit` | `mesh-edit` tests: a mesh built with one of each finding yields exactly those findings; `api::tests`: a pick on the fake game hops to the hit's address; `headless::frame_shots`: the Face lens, checked against Controls; `render_pick` test: `bary` reconstructs the hit point |
| I2 | Why: `render.explain`, the pixel bench, light rows that hop to `game:light/` with the mask on the stage | `render.explain`, the per-op texel tap | the Why and Light lenses | native-render GPU test: a frame of three known ops answers three deltas that sum to the final colour, and the lightmap texel of a known UV; a frame shot of the Why lens; on a game: the shot of one wall pixel with its rows, attached to the lane report |
| I3 | Layers: one tree with `On Off Solo`, lights and structure included; the Render passes panel is removed | `render.layers`, Solo for `light.*` and `structure.*` | the Layers lens | `pass_tree` tests: a solo light skips the others and nothing else; `sim.hashes` equal with overrides held; the UI gate over the lens's four fixtures |
| I4 | Live values: the declared params, the Values lens, undo, **Bake into tags** | the params and their reads; the listing's new fields | the Values lens, the rail's tag-field editors | hot-render test: the listing's fields; one GPU test a param (the uniform changes, default draws the same hash as no param); `api::tests`: bake writes one patch and resets the param, undo restores both |
| I5 | Mind: `ai.actor`, each actor's state drawn in the World at a pause, **Pause when…** | `ai.actor`, `host.pause.when` | the Mind lens, its stage and the World's plates | `ai.actor` over invented actor records: the stack, target, props and path read back; `sim.hashes` equal with the plates drawn or not over 900 ticks; a frame shot of the World at a pause and of the Mind lens |
| I6 | Views: `render.mode`, the viewport's **Render mode** menu, the Draft modes, the Targets lens | `render.mode`, `render.targets`, depth and float target reads | the switch and the Targets lens | GPU tests: `wireframe` over one triangle lights its edges only, `overdraw` of two stacked quads reads 2; `bench.compare` of Draft and Game `normals` on the content stage under a threshold; frame shots of each mode |
| I7 | Sim: the Sim lens, Contacts, Thread, the two debug views, `sim.timers` | the debug-view names, `sim.timers` | the lenses | `debug_views` test: a body and a contact from invented reads give the expected lines; `sim.timers` over invented state, soonest first; a frame shot |
| I9 | The ring: picture scrub first, then `time.ring` and `time.seek` | the session ring on a live game | the strip's ring | a seek to each kept tick replays to the hash kept for it; the refusals by name; ring bytes a second in a note |

I1 needs nothing. I2 to I7 need I1 and are independent of each other.
I9 needs nothing of the others and is last because it is the
largest and the least certain.

## Rules and limits

- No new bar, window or dock. A new control is one of the kinds of
  [Controls](frame.md#controls), drawn by its helper, and the UI gate
  checks every lens.
- An inspection never writes the sim. `render.param`, `render.mode`,
  `render.pass.set` and the probes are read by render stages only; the ring's
  keyframes live outside the hashed state, and `ai.actor` reads guest records only.
- A probe is armed by a call and released by its answer, a reset or a map
  load. The Cost rows name every armed probe, and closing the lens
  releases its own.
- The shared `h2 serve` a user started is never paused, slowed or
  overridden by an agent's Studio. Those calls go to a game Studio
  launched.
- Game data stays out of the repository: explain and target PNGs and ring
  keyframes live under the cache directory.
- A pixel of the HUD or a menu is not explained: the pick says `HUD` or
  `screen <name>` and hops to that bench.

## Evidence

- The pick, the light probe, the target tap, the pass tree and its
  overrides, the debug views, the Havok and script reads and the pause are
  built (**Code**, the pages under [agent-api.md](../../extensions/agent/agent-api.md)).
- Only the `sun.*` rows are declared in production
  (`declare_sun_params`); the other `declare_param` calls are in tests (**Code**, `crates/platform/hot-render/src/tests.rs`,
  `crates/extensions/agent/src/menu/tests.rs`).
- The renderer has no exposure term: `display.exposure` is a value of ours
  (**Design**; **Code**, no such name under `crates/engine/native-render/src`).
- The behaviour table module holds no ported function, so decisions are
  retail code and Inspect shows state, not reasons (**Code**, `crates/engine/sim-ai/src/behaviour/table.rs`;
  [ai-boundary.md](../../engine/sim-ai/ai-boundary.md)).
- The world pass samples one lightmap page a batch at an interpolated UV
  (**Code**, `crates/engine/native-render/src/world.wgsl`).

## Not verified

- That the native world keeps the lightmap UV stream readable on the CPU
  after upload. If it does not, `render.explain` reads the UVs again from
  the map through the loader.
- That `render.pick`'s `part` and `triangle` map to the `sbsp` section's
  triangle through `vertices` for strips as well as lists. The Face lens
  finds a triangle by `vertices` first and by its place in the part second;
  the world drops degenerate triangles from a part, so the two can differ.
- The Face lens's shader name, lightmap page and texels a unit: the Draft
  reads the section's streams only (`inspect.face`'s `missing`).
- That `game_speed` changes pacing only and leaves a tick's results equal.
- That the window redraws a held scene under `host.pause`, so a probe
  armed in a pause is answered without a step.
- That four frames are the whole behaviour stack for every character.
- That a keyframe taken during live play loads and replays to the same
  hash outside film playback, and what a ring of 30 s holds in bytes.
- That a line pipeline is available on every GPU target the game runs on;
  the fallback is edges from barycentrics in the fragment shader.

## Decisions

| # | Question | Pick |
|---|---|---|
| 1 | Where does Inspect live? | In the World's one game view: View's Shading in the viewport and `render.mode`, and every inspection is a projection of that view. Picks hop as `game:` addresses and the lenses are the `G` type's |
| 2 | Who explains a face? | Studio, from the open level (2a): it works with no game, runs as a whole-level check, and adds almost nothing to the game |
| 3 | How deep is the AI "why"? | Pause in Studio and see each actor's internal state (behaviour stack, target, known props, path) drawn next to its unit in the World, and the same in the Mind lens. `ai.actor` is the one method; there is no `ai.trace`, `ai.decisions`, diff recorder or behaviour-table observer |
| 4 | Is there a trace switch? | No. The AI reads happen only in Studio's own game, at a pause |
| 5 | Where is a value with no tag (exposure, glow, shadow darkness) saved? | Nowhere (5a): a scratch value, lost with the session. A level's grade would be its own design |
| 6 | Do the Layers lens and the Render passes panel both stay? | The lens replaces the panel (6a): one tree, one name |
| 7 | Can Studio attach to a game in its UI? | No. Studio launches its own game and nothing else; `game.connect` and `game.list` remain agent API only. There are no attached-game cases: no Edit lease, no read-only Inspect |
| 8 | Scrub: how much? | Picture scrub in I1's strip, the real ring last (8a, I9): the ring is the largest and least proven piece |
| 9 | What does **Resume** at a past tick do? | Asks each time (9a): return to live, or play on from here |
| 10 | Does a view mode change the window's picture or a private capture? | The window's picture, on Studio's own game; there is no capture |

## Related

- [frame.md](frame.md), [benches.md](benches.md), [game-view.md](game-view.md), [editor-play.md](editor-play.md), [live-editors.md](live-editors.md)
- The game's methods: [agent-api.md](../../extensions/agent/agent-api.md), [agent-api-render-checks.md](../../extensions/agent/agent-api-render-checks.md), [agent-api-render-passes.md](../../extensions/agent/agent-api-render-passes.md), [agent-api-edit.md](../../extensions/agent/agent-api-edit.md), [agent-api-world.md](../../extensions/agent/agent-api-world.md)
- [ai-boundary.md](../../engine/sim-ai/ai-boundary.md), [native-lights.md](../../engine/native-render/lighting/native-lights.md), [gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md), [snapshots.md](../../runtime/snapshot/snapshots.md)
