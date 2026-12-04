# Inspect: why the running game looks and acts as it does

Status: Design. Nothing here is built. What exists is the game's methods marked "has" below, and in Studio the transport actions, the Render passes tree, the debug-view overlays, the Free camera and the live picture.
Code: planned in `crates/apps/studio/src/ui/inspect/` and `api/inspect.rs` (Studio), `crates/extensions/agent/src/` and `crates/extensions/game/src/` (the game's methods), `crates/rewrites/native-render/src/` (the probes), `crates/rewrites/engine/src/ai_update/` (the AI recorder). Tests: each slice names its proof.
Switch: none. Every probe is armed by a call and costs nothing unarmed.

| The owner asks | Answered by | Where in the frame |
|---|---|---|
| Can I pause, step, slow and scrub the game? | [Time](#time) | the global bar's transport actions, the Bench's strip |
| Why is this pixel this colour? Why is this face lit? | [A pixel](#a-pixel) | a pick in the World, the **Why** lens |
| Why is this seam in the geometry visible? | [A face](#a-face) | a pick in the World, the **Face** lens |
| Why is this AI doing that? | [An AI](#an-ai) | a pick in the World, the **Mind** lens |
| Can I turn each pass, layer and light off or solo it? | [Layers](#layers) | the game's **Layers** lens |
| Can I tweak exposure, the sun, the fog, the lights? | [Live values](#live-values) | the game's **Values** lens, the picked thing's rail |
| Can I see wireframe, normals, lightmap UVs, overdraw, the targets? | [Views](#views) | the World's view menu, the **Targets** lens |
| Physics bodies, contacts, scripts, timers? | [Sim](#sim) | the game's **Sim** lens, a body's **Contacts** lens |

Inspect is a capability of the frame, not a window. A pick in the game's
picture is a hop to a `game:` address, and the Bench explains the link in
front, in the [one shape](benches.md#one-shape) every bench has. The rule
that must hold: an inspection reads the game or switches a private view of
the drawn frame, and never changes what the simulation computes
(`sim.hashes` are equal with every probe armed or not).

Mockups use invented names, counts and values.

## How it works

### Where it sits in the frame

```text
| Go to… | Writes to scratch ▾                 • game ▾   > || Step   Aim Edit |
| Here: example  Levels ▾ > [G] game > [G] pixel 640,300 @ 9120                |
+---------------------------+---+----------------------------------------------+
| Game Draft   Lit ▾  tools | | | [G] PIXEL 640,300  tick 9120  view 0  live   |
| World: the game's picture | | | Why  Face  Fields  Live                      |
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
| World head | the view mode beside **Game** and **Draft** | **Lit ▾** | menu |
| Bench header | the link's facts, then its lenses | lenses only | segmented |
| Bench body | stage, rail, strip, checks, cost, links | rows of the kinds below | toggle, segmented, action, picker |
| Drawer | **Problems** lists the findings | none | |

The `G` type ([Types and destinations](frame.md#types-and-destinations))
takes these addresses. `game:object/<handle>` exists; the rest are added to
`app/places.rs`.

| Address | Made by | Primary lens | Other lenses |
|---|---|---|---|
| `game:` (the session's game) | the game pill, **Go to…** | Layers | Values, Views, Targets, Sim, Perf (the Engine bench's rows) |
| `game:pixel/<view>/<x>,<y>@<tick>` | an Inspect click | Why | Face (the face under it) |
| `game:face/<bsp>/<cluster or instance>/<part>/<triangle>` | an Inspect click, a finding's row | Face | Why (the pixel at its centre) |
| `game:object/<handle>` | an Inspect click, the Live rows | Live | Contacts when it has a body, Mind when an actor drives it |
| `game:actor/<datum>` | an Inspect click on a unit, the Sim lens | Mind | Live (its unit) |
| `game:light/<n>` | a row of a pixel's lights, the Layers tree | Light | Fields (its `ligh` tag) |
| `game:body/<entity>` | the Sim lens, an object's Contacts | Contacts | Live |
| `game:script/<slot>` | the Sim lens | Thread | the script's source (`script:`) |

One click answers all of it at once: `render.pick` names the structure
hit and the objects under the point, nearest first. The hop goes to the
nearest hit's own address (an actor's unit hops to `game:actor/`), and the
others are rows of the rail, each a chip. Shift-click always hops to the
pixel.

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
| An edit is a patch | Inspect edits nothing itself. A value shown in a rail that is a tag field is edited through its tag's Fields path (`patches.add`); a scratch value is a `render.param` until **Bake into tags** ([Live values](#live-values)) |
| Draft first | Face, Views (wireframe, normals, lightmap density and seams) and the seam checks have a Draft from the open level, with no game. Why, Mind, Contacts, Layers and Targets are the game's own state: their stage is **Game** only, a declared hole, and with no game the Bench says `No game is paired` and offers **Start game** |
| API | every row is a Studio method (`inspect.*`), which forwards the game's method named beside it |
| Attached game | reads and picks work. Pause, step, speed, overrides and values are off with the reason `Studio did not start this game` unless the **Edit** switch holds the lease |

```mermaid
flowchart LR
  C["Inspect click in the World"] --> P["render.pick"]
  P --> H["hop: game:pixel, face, object, actor"]
  H --> B["Bench lens"]
  B -- Why --> X["render.explain"]
  B -- Face --> F["Studio: the level's own mesh"]
  B -- Mind --> A["ai.actor, ai.decisions"]
  B -- Contacts --> K["havok.contacts"]
  X --> L["rows link to game:light, tags"]
```

## Time

| Control | Where | Game method | State |
|---|---|---|---|
| Pause, resume | global bar, the transport actions | `host.pause {on}` | has; Studio's `game.control` |
| **Step** (1 tick; the strip sets 1, 5, 30) | global bar; the strip | `host.step {ticks}` | has |
| Speed `1x  1/2  1/4  1/10` | the strip, a segmented control | `cheat.set {name: "game_speed", value}` | has; Studio sends it only to its own game |
| Hold on a condition: **Pause when…** (an actor's behaviour changes, a script wakes, a contact starts) | the strip, a picker | `host.pause.when {on: [{kind, id}], once?}` → `{armed}`; the hold answers as `host.pause` does, with `why` | new |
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
|                              | FOG  planar  amount 0.12  [T] fog > Fields   |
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
| `frame`, `view`, `hit` | the frame and `render.pick`'s nearest structure or object hit, with `bary` (the point's barycentrics in the triangle) | `crates/extensions/game/src/render_pick.rs`, `native_render::world_pick::pick` |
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
| Is it the lightmap or the texture? | **Lit ▾ → Lightmap only** ([Views](#views)) and the `lightmap` row's texel |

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
analysis runs over a whole level as a check.

| Studio method | Params | Result |
|---|---|---|
| `inspect.face` | `{address}` or `{bsp, cluster or instance, part, triangle}` | `{triangle: {positions[3], normals[3], uvs[3], lightmap_uvs[3], area, texels_per_unit}, face_normal, material, shader, lightmap: {page, rect}, neighbours[3], findings[]}` |
| `check.run {what: "geometry.seams", target}` | a level, a BSP or a cluster | every finding of the target, as rows for **Problems** |

`neighbours[]` has one row an edge: `{edge, triangle, part, shared, normal_angle, uv_gap, lightmap_gap}`, where `shared` is `welded` (the same two vertices), `coincident` (equal positions, different vertices) or `none`.

| Finding | Means | Seen in the game as |
|---|---|---|
| `open_edge` | an edge with no neighbour that is not on the level's boundary | a crack to the sky or the clear colour |
| `t_junction` | a vertex of another triangle lies on this edge, inside it | a sparkling line of single pixels along the edge |
| `crack` | neighbour edges whose ends differ by more than a tolerance | a gap that opens with distance |
| `normal_split` | coincident vertices whose normals differ by more than an angle | a hard shading line across a smooth wall |
| `lightmap_seam` | neighbours that are joined in the world and apart in the lightmap, whose texels along the shared edge differ by more than a threshold | a brightness step along the edge |
| `lightmap_bleed` | a triangle's lightmap rect within one texel of another chart's | a dark or bright fringe at the edge |
| `degenerate` | a zero-area triangle, or two that face each other in one plane | flicker |
| `instance_gap` | an instanced placement's edge that meets a cluster's with no shared vertex | a line where a placed piece meets the wall |

Each finding has `at` (a world point), `size`, `edge` and `why` in one line.
A click on a finding's row frames it in the World and draws the edge. The
analysis is one module beside the mesh kernel (`crates/tools/mesh-edit`),
over the vertex and index streams Studio's Draft render already reads.

The game adds two things. `render.pick`'s structure hit gains `bary` and
`vertices` (the three vertex indices in the part), so Studio finds the same
triangle whatever the index order. The seam views of [Views](#views) show
in the game's picture what the findings list.

### An AI

```text
[G] ACTOR 0x2f1a  elite_major  squad bridge_guard  team covenant    Mind | Live
+-----------------------------+-----------------------------------------------+
| STAGE the route from above: | STACK  combat > engage > fight_ranged   12 t  |
| path points, goal, firing   | TARGET [G] player 0   visible   8.2 wu        |
| position, sight lines to    | KNOWS                       seen    status    |
| each known prop             |  [G] player 0      *        9118    visible   |
|                             |  [G] marine 0x2e   .        9002    inferred  |
|                             | PATH   goal firing point 14   6 points  ok    |
|                             | DECISIONS                                     |
|                             |  9108 engage: guard > fight_ranged            |
|                             |       target visible since 9104; range 8.2    |
|                             |  9040 combat: idle > guard                    |
|                             |       heard weapon 9038 at 12 wu              |
+-----------------------------+-----------------------------------------------+
```

`world.ai` has the actor's datum, unit, squad, team, top behaviour, combat
status, sector and focus object. Three methods add the rest.

| Method | Access | Params | Result |
|---|---|---|---|
| `ai.actor` | read | `{actor}` (a datum) or `{unit}` | `{at, actor, unit, character, squad, team, combat_status, stack: [{layer, id, name, since}], target: {object, prop, status}, props: [{prop, object, class, status, last_seen, last_position, distance, selected}], firing_position: {index, position}, path: {status, goal, points[], age}, orders: {squad_order, zone}, script: {slot}}` |
| `ai.trace` | act | `{actors: [datum] or "all", on, depth?}` | `{tracing, depth, bytes}` |
| `ai.decisions` | read | `{actor, since?, limit?}` | `{events: [{tick, kind, layer?, from, to, inputs}], next}` |

| Field group | Read from | Owner |
|---|---|---|
| `stack` | the actor's four behaviour frames, as `world.ai` reads the top one (`crates/extensions/agent/src/ai.rs`), with the retail names table | retail code, read as records |
| `props`, `target` | the actor's prop records and the selected one (`crates/rewrites/sim-ai/src/props/`, `perception.rs`, `targeting/`) | Rust |
| `firing_position` | `sim-ai/src/firing_positions/` | Rust |
| `path` | the actor's path record and its points (`sim-ai/src/path/`) | Rust |
| `orders`, `script` | the squad's order record and the actor's command-script thread | retail code, read as records |

#### The decision trace

The behaviours themselves are retail code
([ai-boundary.md](../../rewrites/sim-ai/ai-boundary.md): Rust owns what an
actor knows and where it can go; retail keeps how it decides). The trace is
recorded in two steps, and the first needs no hook in the behaviour code.

| Step | Records | Where | Cost |
|---|---|---|---|
| 1. The diff recorder | per traced actor, after the AI row of the tick, a compact state is compared with the last tick's: the four behaviour frames, the selected prop and its status, the firing position, the path's goal and status, the combat status, the squad order. Each difference is an event (`behaviour`, `target`, `position`, `path`, `status`, `order`). `inputs` carries what Rust knew at that tick: the prop's status change and tick, distances, damage taken (`sim.events`), the order change | `crates/rewrites/engine/src/ai_update/row.rs`, after row 3; a ring of `depth` events an actor (default 64) in the agent extension, outside the guest arena | reads only; about 100 bytes compared an actor a tick; nothing when no actor is traced. **S**: under 1 % of the AI row with every actor traced, to be measured |
| 2. The candidates | for a traced actor, each behaviour the dispatcher asks and the answer it gets, so an event also says what was considered and refused | observers on the behaviour table's entry and return, as the `traces` debug view observes the collision query (`debug_views`); the table is `sim-ai/src/behaviour/table.rs`' window | an observer call a candidate a tick for traced actors only; needs the table's entry layout as named research points (**S**: one decision entry a behaviour, verified with `h2 disasm`) |

Step 1 answers "what changed, when, and what did it know". Its reasons are
the facts beside the change, stated as facts ("target visible since 9104"),
not the retail condition that fired. Step 2 gives the conditions. The trace
is outside the hashed state and reads guest records only, so a traced run
and an untraced one have equal `sim.hashes`.

The stage draws from `ai.actor`: the path's points and goal, the firing
position, a line to each prop coloured by status, and the `nav` debug
view's sectors under it. **Pause when…** on a behaviour change
([Time](#time)) holds the game at the tick of the next event.

## Layers

One tree, one rule for every row: `On  Off  Solo` as a segmented control,
drawn by `controls::segmented`. It replaces the Render passes panel's
buttons and moves the tree from **Level tools** to the game's Layers lens.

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
| A tag field that fed the picked thing | the fog tag's density and colour, a `ligh` tag's colour and intensity, the sky's sun, a shader's parameters | the field's own editor in the rail, the same write path as the Fields lens (class Field: the game takes it next frame) | a patch at once, in the write target; undo removes it |
| A scratch value | a `render.param`: a multiplier or override the renderer reads each frame, for looking before deciding | a slider row in the Values lens | nothing until **Bake into tags**, then one patch a source field |

`render.param` exists (`Hub::declare_param`, `crates/platform/hot-render/src/lib.rs`)
and no production code declares one. The game declares these in
`crates/extensions/game-core/src/hot_glue.rs`, each read once a frame where
the named stage builds its uniforms.

| Param | Default | Scales or sets | Read in | Bakes into |
|---|---|---|---|---|
| `display.exposure` | 1 | the final colour before the display transfer (stops, as a power of two) | the last post stage (`screen_gpu.rs`) | nothing: no tag holds it ([Decisions](#decisions) 5) |
| `lightmap.scale` | 1 | the lightmap sample of the world pass | `world.wgsl`'s uniform | the level's lightmap recipe ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md)) once it exists; else nothing |
| `light.scale`, `light.specular` | 1 | every dynamic light's layer 12 and layer 13 colour | `native_lights_glue.rs` | each `ligh` tag's intensity, on request |
| `light.<n>.scale` | 1 | one light, made by the first call that names it, as `light.skip<N>` is | the same | that light's `ligh` tag |
| `sun.scale`, `sun.yaw`, `sun.pitch` | 1, tag, tag | the sun's colour and direction where the frame has one (`program.rs`, `sun_direction`; `sun_casters.rs`) | the sun's uniforms | the `sky ` tag's light |
| `fog.density`, `fog.colour` | 1, tag | the frame's fog item | `native_render::fog`, `fog_gpu.rs` | the `fog ` or `fpch` tag |
| `glow.scale` | 1 | the post glow | `glow.rs` | nothing |
| `shadow.darkness` | 1 | object shadows | `shadow_filter_gpu.rs` | nothing |

The listing grows so a client can draw a row without a table of its own:

| Method | Change | Result row |
|---|---|---|
| `render.param` (list) | each row adds the fields at the right | `{name, value, default, about, kind: scalar or angle or colour, min, max, step, unit, source?: {tag, path, op: scale or set}}` |
| `render.param {name, value}` | `value` may be three numbers for a `colour` | the row |
| `render.params.reset` | new: every param back to its default | `{reset}` |

| Rule | |
|---|---|
| Undo | a drag is one step of Studio's undo stack; undo sends the value before it. The game keeps no history |
| Changed is visible | the Values lens lists changed params first, each with **Reset**; the game pill's menu says `3 values changed` while any is off its default |
| Bake | **Bake into tags** on a row with a `source` writes `patches.add` (`set`) of the field at the tag's value times the scale (or the set value), then resets the param, so the picture does not change. It is one undo step. A row with no source has the action off, with the reason |
| Never in the sim | a param is read by render stages only. A value the simulation reads (a light the AI sees by, fog that hides a target) is changed as a tag field, not as a param |
| Retail look | every default draws the retail frame; a param off its default is named on the game's editor plate |

## Views

A view mode redraws the game's frame in a diagnostic form. It is a private
view override like a pass switch: nothing is saved and the sim does not see
it.

| Method | Access | Params | Result |
|---|---|---|---|
| `render.mode` | act | none lists; `{name}` sets; `{name: null}` or `{name: "lit"}` resets; `{name, capture: true}` draws it into a private capture and leaves the window's picture alone | `{mode, modes: [{name, about, why?}], path?}` |
| `render.targets` | read | none | `{frame, targets: [{name, width, height, format, kind: colour or depth, written_by: [op]}]}` |
| `render.target` | read | has; grows to take depth targets and `Rgba16Float` | adds `range: [min, max]` when the PNG is a remapped depth or float target |

| Mode | Shows | How it is drawn |
|---|---|---|
| `lit` | the game | |
| `wireframe` | every drawn triangle's edges over a dimmed frame, structure and objects in two colours | the world, instance and object stages drawn again with a line pipeline over the frame's depth (`world.rs`, `model_gpu.rs`); a new debug stage at the end of the walk |
| `normals` | the shaded normal as a colour | a fragment variant of `world.wgsl` and `models.wgsl` chosen by a uniform |
| `lightmap` | the lightmap alone, no base map, no dynamic lights | the same variant |
| `lightmap_density` | texels a world unit as a colour ramp, with the texel grid drawn near the camera | the variant, from the lightmap UV's screen derivatives and the page's size |
| `lightmap_seams` | the findings of [A face](#a-face) as lines, and the edges where neighbouring triangles sample lightmap texels further apart than a threshold | world lines from Studio's findings; the game needs no analysis of its own |
| `overdraw` | how many times each pixel was written, as a ramp | an additive count target every colour-writing stage also writes while the mode is on; read by the debug stage |
| `lights` | how many dynamic lights touched each pixel | the light probe's scratch target, summed |
| `depth` | the view's depth, linear | the debug stage |

The World's head carries the mode as **Lit ▾** beside **Game** and
**Draft**. In Draft the same menu drives Studio's own render for
`wireframe`, `normals`, `lightmap`, `lightmap_density` and `lightmap_seams`;
the others are greyed with `needs the game`. The Views lens's stage has
Draft, Game and Diff for those five, through `bench.stage`.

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
| Bodies and contacts in the picture | `debug.view` names `havok_bodies` (shapes, coloured by `active`, `inactive`, `fixed`) and `havok_contacts` (a point and its normal, scaled by impulse) | new names on a built method | drawn in Here by the game's debug views (`crates/extensions/game/src/debug_views.rs`) from the same reads |
| A ray | `collision.trace {start, delta, flags}` | has | the Inspect tool with Alt held traces from the camera through the click and lists what it hit |
| Scripts | `hs.threads`, `hs.globals`, `hs.calls` | has | Thread: the script's name and kind, its wake tick, the calls it made since the bench opened, and a link to its source |
| Actors and squads | `world.ai`, `sim.ai.squads` | has | Mind ([An AI](#an-ai)) |
| Timers | `sim.timers` → `{tick, timers: [{kind, owner, name, started, ends, remaining}]}` | new | a read-out row each, soonest first |
| Events | `sim.events {kinds?}` | has | the last tick's deaths, damage and deletes, under the timers |

| `sim.timers` kind | Read from |
|---|---|
| `script_wake` | a script thread's wake tick (`hs.threads`) |
| `round`, `respawn` | the game engine's round clock and each player's respawn tick (`crates/rewrites/sim-game`, `sim-players`) |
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
| `render.pick` gains `bary`, `vertices` | read | I1 | [A face](#a-face) |
| `render.layers`; `render.pass.set` takes `structure.*` and `light.*` | read, act | I3 | [Layers](#layers) |
| `render.param` rows gain `kind`, range and `source`; `render.params.reset`; the declared params | act | I4 | [Live values](#live-values) |
| `ai.actor`, `ai.trace`, `ai.decisions` | read, act, read | I5, I8 | [An AI](#an-ai) |
| `render.mode`, `render.targets`; `render.target` takes depth and float | act, read, read | I6 | [Views](#views) |
| `debug.view` names `havok_bodies`, `havok_contacts`; `sim.timers` | act, read | I7 | [Sim](#sim) |
| `host.pause.when` | act | I5 | [Time](#time) |
| `time.ring`, `time.seek` | act | I9 | [The ring](#the-ring) |

Studio's methods ([agent-api.md](agent-api/agent-api.md)): `inspect.pick {x, y}`
(the hop a click makes), `inspect.get {address, lens}` (the lens's rows as
the Bench shows them), `inspect.face`, `inspect.layers.set`,
`inspect.value.set`, `inspect.value.bake`, `inspect.mode` and
`inspect.time {pause?, step?, speed?, seek?}`. Each forwards the game's
method and adds the chips, so Chat and agents get the Bench's answer.

## Build slices

In order of value to the owner's questions. Each slice ships a lens that
is whole by itself.

| # | Slice | Game side | Studio side | Proof |
|---|---|---|---|---|
| I1 | The pick and the frame: the Inspect tool, `game:` addresses, the hop, the rail of hits, **Step** and the speed on the strip. The Face lens with its Draft and `check.run geometry.seams` | `bary`, `vertices` on `render.pick` | `app/places.rs`, `ui/inspect/`, the seam analysis in `mesh-edit` | `mesh-edit` tests: a mesh built with one of each finding yields exactly those findings; `api::tests`: a pick on the fake game hops to the hit's address; `headless::frame_shots`: the Face lens, checked against Controls; `render_pick` test: `bary` reconstructs the hit point |
| I2 | Why: `render.explain`, the pixel bench, light rows that hop to `game:light/` with the mask on the stage | `render.explain`, the per-op texel tap | the Why and Light lenses | native-render GPU test: a frame of three known ops answers three deltas that sum to the final colour, and the lightmap texel of a known UV; a frame shot of the Why lens; on a game: the shot of one wall pixel with its rows, attached to the lane report |
| I3 | Layers: one tree with `On Off Solo`, lights and structure included; the Render passes panel is removed | `render.layers`, Solo for `light.*` and `structure.*` | the Layers lens | `pass_tree` tests: a solo light skips the others and nothing else; `sim.hashes` equal with overrides held; the UI gate over the lens's four fixtures |
| I4 | Live values: the declared params, the Values lens, undo, **Bake into tags** | the params and their reads; the listing's new fields | the Values lens, the rail's tag-field editors | hot-render test: the listing's fields; one GPU test a param (the uniform changes, default draws the same hash as no param); `api::tests`: bake writes one patch and resets the param, undo restores both |
| I5 | Mind, step 1: `ai.actor`, the diff recorder, `ai.decisions`, **Pause when…** | the three methods, the recorder after row 3, `host.pause.when` | the Mind lens and its stage | engine test over invented actor records: a behaviour, target and path change yield three events with the tick and inputs; `sim.hashes` equal traced and untraced over 900 ticks; a frame shot of the Mind lens; the recorder's cost in a note |
| I6 | Views: `render.mode`, the **Lit ▾** menu, the Draft modes, the Targets lens | `render.mode`, `render.targets`, depth and float target reads | the menu, the Views and Targets lenses | GPU tests: `wireframe` over one triangle lights its edges only, `overdraw` of two stacked quads reads 2; `bench.compare` of Draft and Game `normals` on the content stage under a threshold; frame shots of each mode |
| I7 | Sim: the Sim lens, Contacts, Thread, the two debug views, `sim.timers` | the debug-view names, `sim.timers` | the lenses | `debug_views` test: a body and a contact from invented reads give the expected lines; `sim.timers` over invented state, soonest first; a frame shot |
| I8 | Mind, step 2: the candidates each behaviour layer considered | observers on the behaviour table's entries | a fold under each decision | the entry layout as research points with their `h2 disasm` evidence; a differential run: the observed winner equals the stack's next top on every traced tick |
| I9 | The ring: picture scrub first, then `time.ring` and `time.seek` | the session ring on a live game | the strip's ring | a seek to each kept tick replays to the hash kept for it; the refusals by name; ring bytes a second in a note |

I1 needs nothing. I2 to I7 need I1 and are independent of each other.
I8 needs I5. I9 needs nothing of the others and is last because it is the
largest and the least certain.

## Rules and limits

- No new bar, window or dock. A new control is one of the kinds of
  [Controls](frame.md#controls), drawn by its helper, and the UI gate
  checks every lens.
- An inspection never writes the sim. `render.param`, `render.mode`,
  `render.pass.set` and the probes are read by render stages only; the AI
  trace and the ring's keyframes live outside the hashed state.
- A probe is armed by a call and released by its answer, a reset or a map
  load. The Cost rows name every armed probe, and closing the lens
  releases its own.
- The shared `h2 serve` a user started is never paused, slowed or
  overridden by an agent's Studio. Those calls go to a game Studio
  launched, or to an attached game under the Edit lease.
- Game data stays out of the repository: explain and target PNGs, traces
  and ring keyframes live under the cache directory.
- A pixel of the HUD or a menu is not explained: the pick says `HUD` or
  `screen <name>` and hops to that bench.

## Evidence

- The pick, the light probe, the target tap, the pass tree and its
  overrides, the debug views, the Havok and script reads and the pause are
  built (**Code**, the pages under [agent-api.md](../../extensions/agent/agent-api.md)).
- No production code declares a `render.param`: the only `declare_param`
  calls are in tests (**Code**, `crates/platform/hot-render/src/tests.rs`,
  `crates/extensions/agent/src/menu/tests.rs`).
- The renderer has no exposure term: `display.exposure` is a value of ours
  (**Design**; **Code**, no such name under `crates/rewrites/native-render/src`).
- The behaviour table module holds no ported function, so decisions are
  retail code (**Code**, `crates/rewrites/sim-ai/src/behaviour/table.rs`;
  [ai-boundary.md](../../rewrites/sim-ai/ai-boundary.md)).
- The world pass samples one lightmap page a batch at an interpolated UV
  (**Code**, `crates/rewrites/native-render/src/world.wgsl`).

## Not verified

- That the native world keeps the lightmap UV stream readable on the CPU
  after upload. If it does not, `render.explain` reads the UVs again from
  the map through the loader.
- That `render.pick`'s `part` and `triangle` map to the `sbsp` section's
  triangle through `vertices` for strips as well as lists.
- That `game_speed` changes pacing only and leaves a tick's results equal.
- That the window redraws a held scene under `host.pause`, so a probe
  armed in a pause is answered without a step.
- The diff recorder's cost with every actor traced, and that four frames
  are the whole behaviour stack for every character.
- That the behaviour table has one decision entry a behaviour that an
  observer can read the answer of.
- That a keyframe taken during live play loads and replays to the same
  hash outside film playback, and what a ring of 30 s holds in bytes.
- That a line pipeline is available on every GPU target the game runs on;
  the fallback is edges from barycentrics in the fragment shader.

## Decisions

| # | Question | Options | Recommended |
|---|---|---|---|
| 1 | Where does Inspect live? | (a) lenses of the `G` type, picks as `game:` hops; (b) a new Inspect bar or window | (a): the frame's rules allow nothing else, and a pick gets Back, Forward and Links for free |
| 2 | Who explains a face? | (a) Studio, from the open level, with the game only naming the triangle; (b) a `render.face` method in the game | (a): it works with no game, runs as a whole-level check, and adds almost nothing to the game |
| 3 | How deep is the AI "why" at first? | (a) step 1 only, the diff recorder; (b) wait for the behaviour-table observers | (a) first, then (b) as I8: step 1 is days, reads only, and answers most "why did it stop shooting" questions |
| 4 | Is the trace always on? | (a) armed by an actor's Mind lens or `ai.trace`; (b) on for every actor | (a), with **Trace all** as a toggle, until the cost note says (b) is free |
| 5 | Where is a value with no tag (exposure, glow, shadow darkness) saved? | (a) nowhere: a scratch value, lost with the session; (b) a `look` section of the package, read at map load | (a) for I4. (b) is a real feature (a level's grade) that wants its own design |
| 6 | Do the Layers lens and the Render passes panel both stay? | (a) the lens replaces the panel; (b) both | (a): one tree, one name |
| 7 | On an attached game, what may Inspect do? | (a) reads and picks always, overrides and time only under the Edit lease; (b) reads only, ever | (a) |
| 8 | Scrub: how much? | (a) picture scrub in I1's strip, the real ring last (I9); (b) the ring first; (c) no ring, use `state.save` by hand | (a): the ring is the largest and least proven piece |
| 9 | What does **Resume** at a past tick do? | (a) ask each time; (b) always return to live; (c) always branch | (a) |
| 10 | Does a view mode change the window's picture or a private capture? | (a) the window on Studio's own game, a capture on an attached one; (b) always a capture | (a): the owner looks at the World, and an attached player's picture is theirs |

## Related

- [frame.md](frame.md), [benches.md](benches.md), [game-view.md](game-view.md), [editor-play.md](editor-play.md), [live-editors.md](live-editors.md)
- The game's methods: [agent-api.md](../../extensions/agent/agent-api.md), [agent-api-render-checks.md](../../extensions/agent/agent-api-render-checks.md), [agent-api-render-passes.md](../../extensions/agent/agent-api-render-passes.md), [agent-api-edit.md](../../extensions/agent/agent-api-edit.md), [agent-api-world.md](../../extensions/agent/agent-api-world.md)
- [ai-boundary.md](../../rewrites/sim-ai/ai-boundary.md), [native-lights.md](../../rewrites/native-render/lighting/native-lights.md), [gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md), [snapshots.md](../../runtime/snapshot/snapshots.md)
