# The level without the game

Status: Built: [the slices](#slices).
Code: `crates/tools/level-picture` (one frame of a level: `LevelPicture::draw`, `LevelLook`, the stages); `crates/extensions/level-objects` (the sky model and the lit objects); `crates/apps/level-view` (`read.rs` reads the level, `scene.rs` holds its sky and its objects, `decals.rs` its decals, `plants.rs` its decorators, `ground.rs` its height sheet, `bodies.rs` what a run has in it, `level.rs` draws it, `level/backstage.rs` makes its first frames out of sight, `desk.rs` draws a frame at a time, `draw.rs` keeps the program's time, `server.rs` answers, `picture.rs` publishes, `wire.rs` is the protocol); in Studio `crates/apps/studio/src/play/level_view.rs` (what the level is told, who draws the World, the start's priority, a Play that waits), `play/level_view/own.rs` (the level drawn in ick), `play/level_view/calls.rs` (the calls, direct or by the socket), `play/level_view/pace.rs` (a smaller size while a heavy level moves), `play/level_view/edits.rs` (what a person changes), `play/level_view/ground.rs` (the height sheet's blocks on their way), `play/level_view/compare.rs` (the comparison with the game), `play/need.rs` (what needs the game), `play/room.rs` (when the machine has room for one), `play/upkeep.rs` (its early start and its end), `play/cost.rs` (what both cost), `play/bodies.rs` (what a run has in the level) and `ui/play/level.rs` (the World). Tests: the same files, `play/level_view/tests.rs`, `play/level_view/own_tests.rs`, `headless/level_fly.rs`, `play/level_view/edits_tests.rs`, `play/level_view/compare_tests.rs`, `crates/apps/level-view/tests/process.rs`.
Setting: `game_start` in `game.settings` and the Game menu (`auto`), and `warm_up` beside it (on), saved with the layout.

Opening a level starts no process. ick reads and draws the level itself,
as soon as its geometry is read, then better as the rest comes. `h2` has
the simulation, and starts when [something needs it](#what-needs-the-game).
The rules that must hold: **the World shows a picture of the open level
whether or not a game runs**, and **each frame of it is drawn from the
camera of the frame that shows it**.

## How it works

```text
 a frame of ick ──> its camera, its pane ──> LevelView::draw_from ──> submitted ──> the same frame shows it
                                                    ▲
 edits, look, water, ground, plants ── play::level_view::calls ──> Shared ── level_view::desk::Desk
                                                    ▲
 reading, decoding, compiling, first frames ── threads of level_view (read.rs, level/backstage.rs)

 h2: the lifted game, started when needed ── its picture in the World while somebody plays
```

`play::level_view::own::Own` holds the level's renderer
(`level_view::level::Level`) on the window's own wgpu device. It draws into
a texture that ick samples as it is, so no frame crosses a process or a
socket, and none is moved to fit a newer camera. What changes the level goes
to it by the functions that the socket's methods call
(`play::level_view::calls`): those of a frame's look, placements, bodies, air
and water in that frame, those that read or write a file on a thread.

`level_view::desk::Drawing` is the seam to the renderer: what is wanted goes
in with its camera and size, and a picture comes out. It knows no simulation
and no game.

The program `level-view` puts the same `Level` behind a socket, for tests,
for agents and for [a renderer that was built again](#rebuilding-the-renderer).
It answers the picture and camera calls of the game
(`render.picture`, `render.view`, `host.window.resize`, `render.capture`),
with the types of `agent-proto` and `agent-proto-render`.

### No frame waits

A frame of the window never waits for the level. What takes long is elsewhere:

| Work | Where |
|---|---|
| Reading a map, decoding textures, packing models | the readers (`read.rs`) |
| Compiling the world's programs (`NativeWorld::compile`) | the reader, on as many threads as read |
| Uploads | the reader, one structure or one part a frame: it waits for a frame to go by after each, 34 ms at most (`Shared::give_way`) |
| Making the renderer; a level's first frame, with its shadow maps | a thread of its own, out of sight, with render targets the window has no part in (`level/backstage.rs`) |
| Letting go of a level's textures | the same thread |
| A call that reads or writes a file | the thread `h2studio-level` |

A level too heavy for the screen's rate is drawn at three quarters or half
of the pane's size while the camera moves, and whole again 150 ms after it
rests (`play/level_view/pace.rs`). The camera and the rest of the window keep
their rate.

A panic in the drawing is caught (`Own::frame`). Problems says that drawing
the level stopped, the log has why, and it is drawn again from the start
after a second.

### One frame

`level_picture::LevelPicture::draw` draws the level for the World, for
Studio's own pictures and for the browser editor. It has no socket, no
process and no game crate, and builds for wasm32.

`level-view` is a process by its feature `process`, which is on by default.
Without it the crate is the layers of a level's scene (`scene.rs`,
`carried.rs`, `decals.rs`, `plants.rs`, `fog.rs`), which the
[browser's Studio](../studio-web/viewport-desk.md#the-levels-objects) links.

| In | From |
|---|---|
| `Level`: the worlds, the objects for the model pass, the collision, the fog, the camera | the caller's reading of the map |
| `Level::scene`: layers of the caller's own | Studio's viewport and the process add the sky model and the lit objects (`level-objects`), and the browser the lit objects by the process's own layer |
| `Level::dressing`: a sky and water the map does not have yet, drawn over it in the Game look (`dress.rs`; [water and sky](water-and-sky.md#in-studios-picture)) | `level_inputs` in Studio, `level.dress` in the process |
| `LevelLook`: sun, its strength, the sky tag's sun, clouds, the light a sky of the level's own gives its clouds and mist (`own_light`), Lighting row, Lighting look, and whether the world, its transparent geometry, the objects, the fog and the sky model are drawn | `Inputs::with_layers` in Studio, `level.look` in the process |

Out come the renderer's frame, the names of its stages and what they could
not draw. `level_picture::GAPS` is what every level lacks; `NO_SKY_GAP`,
`NO_OBJECTS_GAP`, `NO_DECALS_GAP`, `NO_DECORATORS_GAP` and `NO_WATER_GAP` are
what it lacks without those layers.

### Structure groups

`LevelPicture::draw_parts` draws each visible group with its own colour
and depth buffers. Structure meshes include their instances. Decals
retain their source structure. Placement origins and authored water
triangle centres use the collision trees. The compositor takes the
nearest surface, desaturates and dims the faded group, and tints the
highlight with a one-pixel inner outline. The sky keeps its colour.

Structures that meet both have the ground there, at depths that differ a
little between their pictures. The compositor (`bsp_mix.rs`) gives such a
surface to the highlight, then to the structure being edited: another covers it
only when it is nearer by a margin, a fixed one and half of what the depth
changes by from a pixel to the next. A faded pixel that carries on a surface of
the edited structure beside it takes that one's colour.

The [World picker](bsp-editing.md#the-rendered-bsp) drives the same
groups in native Studio and the browser. The menu draws its own plan
from the opening meshes in `atlas.rs` and `atlas_picture.rs`, independently
of this process. The offscreen `level.bsp_picture` call remains available
to clients that need a camera view from the renderer.

### The order of the pictures

A picture never waits for what it can do without.

| | On show | Needs | Drawn by |
|---|---|---|---|
| 1 | the level in grey, lit by its lightmap | the geometry and the lightmap pages | the fixed pass |
| 2 | the base maps in view, at their smallest stored detail | those textures | the fixed pass |
| 3 | the other base maps, the same way | those textures | the fixed pass |
| 4 | the placed objects | their models | the model pass |
| 5 | the base maps, whole | every base map | the fixed pass |
| 6 | the level as the game draws it | the materials, their textures and programs, the baked light | the game's world |

Pictures 1 to 5 are **sketches** (`scenario_edit::native_view::sketch`):
base map times lightmap, doubled as the game doubles it (`sketch::as_bright`),
through the pass the Flat look uses. They need no
material program and nothing traced. What is in view, and the nearest of it,
is read first.

Two threads read what is no picture, and each part joins the picture that is
on show:

| Thread | Reads | Waited for by |
|---|---|---|
| facts | the placements, the sun and the fog, from the scenario and its sky (`sketch::Placed`) | the objects |
| survey, after it | the structure, [opening view](loading.md#opening-camera) and collision, sharing one triangle grid | a client that gave no camera; the collision look |

- Textures, materials and models are read on every core but two, at most
  eight (`sketch::Readers`: the map open once a thread).
- The draw loop follows the camera with the last sketch while the reader
  makes picture 6. That includes compiling every program of the game's world
  (`NativeWorld::compile`, "the world's programs" in the log): a first draw
  would wait for each of them in turn with the picture standing still.
- The programs compile on as many threads as read the level, at a load's
  priority (`background::load_process`), and the draw loop runs above them.
  Metal keeps what it compiled on the disk for every process of the user, by
  a program's source, so a level opened before, in this renderer or in the
  game, takes only the translation of its programs. Nothing of ours is kept
  beside that ([level-view-programs.md](notes/2026-12-26-level-view-programs.md)).
- The lit objects' models are read on as many threads, and their programs
  parsed beside them (`HostObjects::load_ahead`).
- Picture 6 is then drawn out of sight until nothing of it has waited to
  compile for 200 ms, or for 20 s (`Level::warm`). The sketch stays until
  then, so no frame has holes, and what only a first draw makes, such as the
  sun's shadow maps, holds no frame of the window (`level/backstage.rs`).
- The level is drawn again while a program of its sky or its objects still
  compiles, and counts as settled after that.
- The light volume is traced only for Evolve's frames, which take it when it
  is done. No picture waits for it. The engine starts the trace for every
  level when the game's world is read, after the sketches; the draw loop and
  the readers run at a higher priority.
- If the materials do not read, the sketch stays and the reason is among
  the gaps.
- The structure of an [imported level](#an-imported-level) is read on a thread of
  its own from the start, and picture 6 waits for it. Until then a structure with
  no base map at all is grey in its lightmap.
- The sky model, the lit objects, the decals, the plants and the level's own
  water are read on
  threads of their own once the objects' models are, and join the picture that
  is on show when they are ready.
- An edited copy shows no sketch: the picture before it stays until the
  whole copy is ready, its sky, its objects and its collision with it.
- The last two levels read stay in the process, decoded and compiled, for
  [a while](#what-it-costs).
  Opening one of them again costs its upload and the trace. A map file that
  changed is read again.

Each stage writes one line to ick's log, or to a process's (`game.status`
`level_view.log`):

```text
level-view: <level>: <stage>: <n> ms, <m> ms after the open
```

### The sky and the objects

`scene.rs` loads both with the game's own loaders and draws them with its own
stages (`level_objects::host`: `HostSky`, `HostObjects`), given nothing of a
game (`Seams::ALONE`).

| | Sky model | Placed objects |
|---|---|---|
| From | the scenario's first `sky ` tag | the open document's placements (`level.place`), else the map's |
| Drawn in | every look | the Game look; the debug views have the model pass's |
| Layers | its transparent layer | depth, main, emblems and glass (`HostObjects::stage_sorted`) |
| Light | its own materials | the game's rule over the floor under each (`HostObjects::light_over`, `0x000d4080`), else the sky's sun |
| Shadows | none | on the built ground, below ([Object shadows](#object-shadows)) |
| Moves | with the camera, as the game's | with an edit, at once: its light is looked up where it stands |
| Carries | nothing | the objects its model's default variant attaches, on their markers and in its light: the Warthog's gun (`carried.rs`) |

The model pass draws the objects until every program of the lit ones is
compiled, and again while a new one compiles. An object is at rest: the
simulation gives it its pose and its function values.

The game's rule reads the lightmap's texel and the base map's under the
middle of the object's bounding sphere (`HostObjects::light_point`,
`LevelLights::sample`), as they are stored. What it makes of them is in the
map's own globals: a `gldf` tag, which every retail map names
([the light over a floor](../../engine/native-render/objects/native-objects-host.md#the-light-over-a-floor)).
The texel is the one the game reads, which is not the one
drawn there: the game takes a swizzled page's bytes for rows (`game_texel`), so
an object in a shadow can take the light of a lit place. The base maps are the
sketches' coarse ones. Studio's
own viewport and the Pose stage have a rule of their own
(`host::floor_light`).

A vehicle stands where the scenario puts it. The game drops it onto its
suspension, so its floor texel can be a neighbour of the one read here.

### A run of the simulation

A match gone over from its film, one that is still played and a mission that
runs with no picture stand in the level with their own models. Studio reads the
run and sends one moment of it (`play::bodies`), and the renderer draws it
(`crates/apps/level-view/src/bodies.rs`). None of them needs a game in the World.

| | |
|---|---|
| Sent | Each object with its tag, its place, its nodes and, for a bot, its team's colour |
| Hidden | The vehicles, weapons, equipment, machines, crates and creatures the level places: the run has them where they are by then |
| Between two moments | Each body goes from where it was to where it is over the time given, turning as it goes. A step of more than 4 world units is taken at once |
| Models | Read from the map on a thread of their own, one after another. A body appears when its model is there |
| Not drawn | A body with no model or another number of nodes. `level.status` names it in `missing`, and the World marks it |

A character is drawn in its model's default variant. A weapon that is carried
is drawn while it is the one in use, at the nodes it has in the hand. A second
one in the other hand is left out, because nothing in a tick tells it from one
that is put away.

While a run is on show the World keeps this picture, whatever game is at rest
behind it. Playing puts the game's back.

### Object shadows

Under every lighting but Dynamic the frame graph draws the game's object
shadows (`native_render::frame_graph::shadows`), which need the ground they
fall on. The reader gives the objects the level's BSPs
(`Lit::stand_on`, `level_objects::ShadowGround`). How dark a shadow is comes
from the light under its object: on a dark floor it is faint, as in the game.
Under Dynamic the sun's cascades carry the objects.

Not built: a shadow on a ground sheet laid over the built ground.

### The decals

A structure places its own decals: signs, stains, the marks under lamps. The
game builds each one when its cluster comes into play. `placed.rs` in
`level_objects::decals` builds all of them once, with the game's own builder
and no guest ([native-decals.md](../../engine/native-render/objects/native-decals.md#a-levels-own-with-no-game)).

They are drawn in the Game look with the World layer on, over the world and
under the objects. A decal that is not drawn is counted among the gaps with
its reason.

### The plants

`plants.rs` draws the level's decorators: grass, reeds, small stones. A
structure ships with its own, and `level.plants` adds those a person lays,
which no build has put in the map. Both go through
`level_objects::plants::HostPlants`
([native-plants-host.md](../../engine/native-render/objects/native-plants-host.md)),
in the Game look with the World layer on, over the decals and under the
objects.

- None fades with distance and each draws at its first detail level, where
  the game fades one out within 8, 16 or 24 units.
- `level.status` names the laid sets that are drawn in `plants`, once a frame
  drew them with no program still compiling. Studio marks the plants of any
  other set with dots.
- A set the open level does not have is among the gaps.
- A map built with the open package has its plants of its own as well. They are
  drawn once ([plants-document.md](../../tools/scenario-edit/plants-document.md#a-built-map-in-studio)).

### What is not built yet

A structure placed on the level is in no map until a build puts it there, and
one that does not fit is never built. Studio sends the triangles of each
(`level.stand`), and `level_objects::ground::HostStood` draws them solid in
one pale colour, lit from the sun, in the opaque slot with the ground.

- A shape crosses once, in a file. A move sends its place alone.
- `Standing::solid` names those it draws, and Studio leaves out their ghosts
  (`viewport/structures.rs`). Where a game draws the World they are ghosts.
- They have none of their own materials.

### The ground

A new map's ground is a height sheet ([ground.md](ground.md)), which no map
file has. Studio sends its blocks, and the process draws them with the meshes
and the pictures the game makes for its live patches
(`level_objects::ground`).

```text
 Studio's sheet ─ blocks that changed ─> level.ground ─> Sheet ─> HostGround ─> opaque slot
 a material's name ─> a thread: the level that has it ─> its picture ────┘
```

| | How |
|---|---|
| What is sent | every block to a process that has none of the sheet, then those a stroke changed, 16 a call; `cells` names every block there is, so one that is gone goes |
| Caves | the rock of each cave the map was not built with (`Ground::rock_beside`), in a file, beside blocks that are open at its mouths. A cave of the map is in its own parts |
| What is made again | a block that changed, and a neighbour whose edge or paint it reaches |
| Pictures | read once each, on a thread of its own; a material is white until its picture comes, and `level.status` is not settled before |
| Light | the way to the sun, as the look has it |
| Drawn in | every look that draws the world, with the World layer on |

A map built with a ground has it among its own parts
(`surface_materials::ground::draws_built` knows their shaders). Studio sends
no sheet while the level it opened was built with the same one, so the built
ground shows with its baked light. The first change sends the whole sheet, and
while one lies there `NativeWorld::leave_out` draws the level without its
built ground, in every look.

A material with no picture stays white, and `level.status` names it with the
cause in its gaps. An edited copy keeps the ground; another level starts with
none.

### The level's own water

`water.rs` draws the pools and lakes a level came with, in the Game look, over
the lit world and under the screen fog. It lifts them from the structure's
see-through parts by the code the game uses
([water.md](../../engine/native-render/water.md), the crate `level-water`), and
the world's transparent layer leaves those parts out. `level.water` gives each
its style and its shore by its ID, so Halo 1, 2 and 3 water shows here with no game.

Halo 3's gets its shore from the ground the level draws, or from the blocks and
the rock of `level.ground` while a sheet lies there
([The shore](../../engine/native-render/water.md#the-shore)). It is measured on
a thread and the water is drawn as it was until that ends; a picture has not
settled before it does.

| Left out | What it needs |
|---|---|
| Mirrors in it | a second picture of the level under the water's plane: water reflects its own cube map |
| The [open sea](../../engine/native-render/water.md#the-open-sea) as Halo 2 made it | the grid round the camera, which the game builds in its memory. In another Halo's water it is drawn here, and the foam along it is not |

The waves are where the picture's clock has them, so they move when the picture
is drawn again and stand when nothing asks for one. The browser's Studio does
not draw this layer: it is behind `process`.

**Tests:** `a_picture_of_some_structures_has_their_water_alone`,
`a_level_has_the_water_styles_it_is_given_until_another_opens`,
`the_levels_own_water_is_told_its_styles`,
`ground_dug_under_water_moves_its_shore`.

A Halo 3 level's own water is not among these: it is drawn with its
[structure](#an-imported-level).

### An imported level

`imported.rs` draws the structure of a level whose materials are Halo 3's, by
the crate the game draws them with
([imported-level.md](../../engine/native-render/world/imported-level.md)). The
game's world leaves those structures out. `level.open` names the data folder
(`data`) that holds the level's light, pictures and water.

The structures are read and uploaded one after the other, each let go of
before the next. They share the level's pictures (`level_imported::Pictures`):
a mission's dozen structures name mostly the same ones, so each is read and
uploaded once.

| Layer | Slot | Draws |
|---|---|---|
| `Imported` | Opaque, before the objects | the solid parts, and the debug views |
| `Over` | AfterLights and Transparents, after the sky | the level's own water, then its glass |

The structure the eye is in is drawn last, as what stands in the level is lit by
the last one. What a structure lacks is among the gaps, and a level with such a
gap is read again each time it is opened. Objects and skies with Halo 1 or Halo 3
parts draw in `level-objects` (`host/imported.rs`).

**Tests:** `the_structure_the_eye_is_in_is_drawn_last`,
`a_style_chosen_for_imported_water_is_named`,
`a_level_of_halo_2_has_no_imported_world`, and with the discs
`an_imported_halo_3_level_leaves_nothing_undrawn`.

### The screen fog

A game view blends the sky's fog over its finished world, so what is far
away takes the fog's colour (`0x00025d50`). On Coagulation that is 40% of
the sky's `fog_a` over the ring and the canyon's far walls.

```text
 opaque ─> the world's later layers ─> emblems ─> sky model ─> screen fog ─> objects' glass
```

`fog.rs` draws it in the Game look with the Fog layer on:

| | From |
|---|---|
| Colours, densities, distances | the sky tag's `fog_a`, `fog_b` and `sky_fog` (`AtmosphereUniforms::screen_sky`) |
| Where it goes | the game's ported setup, over the executable's constants (`scene_extract::fog_screen`) |
| Thickness by distance | the shader tags' ramp bitmap (`NativeWorld::fog_ramp`) and the frame's depth |
| Drawn by | `native_render::fog_screen::ScreenFogGpu` |

It comes with the game's own world: a sketch has none, and a debug look has
none. The world's own glass is drawn before it, where the game sorts that
glass after it. Under a 3D sky it keeps the map's colours at every hour.

### Who reads the picture

ick draws the level for a pane that shows it, and with no pane while the
level is being read, for a comparison and always under `h2studio --serve`
(`LevelView::step`). It draws only what changed: a level at rest costs no
GPU time once it has settled, unless rain or water moves in it.

The program `level-view` draws only for a reader: a picture whose newest
frame stays unread for a second is asleep. Another level wakes it until it
has a frame of that one.

| Reader | When |
|---|---|
| The World | while it shows the picture |
| `shell.capture` under `--serve` | it accepts a sketch of the current edit at the pane’s size, with a 5 s preview limit. It waits for a copy of the map that an edit is written to and for a picture being recoloured. `settle: true` allows up to 20 s for a first picture and 10 s more to settle. Both draw what is available at the limit |
| `render.capture` | until it is answered |

### Who draws

| Moment | World's picture | `h2` |
|---|---|---|
| A level is opening | the last level's frame is gone; the footer has the read's progress | none |
| Editing | ick | none, at rest, or [warming up](#warming-up) at low priority |
| Something needs the game before it is up | ick, and one line under it: what the game starts for, its progress and **Cancel** | normal priority |
| Playing: Play, Walk here, Simulate, a Spartan, Try it, a film, a scene | the game | running |
| Play stops | ick, in that very frame | at rest |
| The game stops or crashes | ick, and the reason with **Restart game** and **Details** under it | gone |
| The game is on another level | ick, and `The game is on <map>: edits stay here` with **Open in ick** | left alone |
| A game ick did not start runs on this level | the game | left alone |
| ick cannot draw the level | the game when it is up, else its waiting line, or why there is no picture when no game starts | as `auto` starts it |

`Play::game_has_the_world` decides. The game at rest is sent the editor's
camera and the pane's size all the same, so Play begins from the same place
at the right size. `game.status` `world.drawn_by` says whose picture is on
show, `camera_age_ms` how old its camera is (0 when ick draws) and
`level_frame_ms` how long drawing the level held the last frame.

**Details** opens the game's
[status screen](game-view.md#the-worlds-loading-and-recovery-screen) over
the picture; Escape closes it. The Cinematics stage and a popped-out Game
window show the game's picture only.

### Starting the game

| `game_start` | In the Game menu | Opening a level | What needs the game |
|---|---|---|---|
| `auto` (default) | **Start the game when needed** | starts nothing; the game may [warm up](#warming-up) | starts `h2`, which ends when nothing needs it |
| `background` | **Start the game with the level** | starts `h2` at rest, low priority | mounts it in place |
| `play` | **Start the game on Play** | starts nothing | Play, Walk here and Simulate start `h2`; the rest is refused |
| `never` | **Never start the game** | starts nothing | refused, naming the setting |

A level ick cannot draw starts the game under `auto` too: its
picture is the only one there is.

The choice is **Start the game** in the Game menu. Changing it leaves a
running game alone. `game.settings {live_world}` is the same choice as
`background` or `play`.

With the level on show and no game ready, what needs the game is kept
(`Bridge::play_due`, `game.status` `play_waits` and `starting`) and made
when the game shows the level at rest. Stop, another start, another level
or a start that fails drops it. **Launch** does not wait: it starts a game
of its own.

Low priority is macOS's background state for the process (`setpriority`,
`PRIO_DARWIN_BG`). Studio takes it off when Play is asked for, when the
game is about to show the level, or when ick is not drawing the level and
the game's picture is what the user waits for. Other systems start the game
at normal priority: they do not let a process raise it again.

### What needs the game

The renderer and the simulation are two programs, used alone or together.
`play::need::Need` lists what Studio does with a level, which of them it
runs, and the line the user reads while the game starts for it.

| Need | Runs | While it starts |
|---|---|---|
| Looking at a level, editing it (`level`) | picture | |
| Play, Walk here, Simulate (`play`, `walk`, `simulate`) | both | Starting the game to play this level |
| **Try it** in a tag on the [Range](design/tags.md#range) | both, a private map | Building the range |
| **Try it** in the open level (`drive`, `fire`, `damage`) | both | Starting the game to drive this |
| **Get in** in the level's list (`get_in`) | both | Starting the game to get in |
| A rules script's run (`rules`) | both, a game of its own | Starting the game to run these rules |
| **Ask the game** in Scripts (`script`) | both | Starting the game to ask its scripts |
| A tag's Live tab, Session, Objects, Rendering (`values`) | both | Starting the game to read its live values |
| Warming up (`warm_up`) | both | Getting the game ready behind the picture |
| Matches, or a mission, with no picture (`matches`) | simulation | Playing matches with no picture |

`game.need {for}` starts the game for one of them and answers at once;
without `for` it lists them. What the simulation does alone, and what it
cannot yet, is
[What runs with no picture](playtest.md#what-runs-with-no-picture).

#### Warming up

Under `auto` the game also starts unasked, once a level, so that the first
Play is quick. `play::room::warm_up` decides, from what `host_shell::machine`
says and what the hand does. The World goes on showing ick's own
picture (`play::upkeep`).

| It waits for | Until |
|---|---|
| The picture | the whole level has been on show for 10 s |
| The hand | nothing dragged, typed or moved for 8 s |
| Memory | 4 GiB free, or a quarter of the machine's when that is more, and no pressure |
| Load | no more than half of the cores busy |
| Power | not on battery, nor saving power |

**Get the game ready early** in the Game menu, or `game.settings {warm_up}`,
turns it off. A start that fails here is logged and shown to nobody. `game.cost`
`own.warm_up_why` and the Session pane say why it has not happened.

#### When it goes

A game of Studio's own that nothing has needed for 5 minutes ends; for 20
seconds, when the machine is short of memory. The World shows ick's own
picture before and after.

It stays while it plays or is paused in play, while something is tried in it
or waits for it, while an edit has yet to reach it, while it is read,
measured, rebuilt or shown in the Game window, and under `h2studio --serve`.
A game paired by hand is never ended (`Play::kept_by`).

### What it costs

`game.cost` reads, and the Session pane shows under **Renderer and game**:

| Number | Of | Counted |
|---|---|---|
| `memory` | `h2`, ick with the level in it, and a rebuilt `level-view` | what the system charges the process (`mem_watch::footprint`) |
| `first_picture_ms` | the level, `h2` | from the level's opening, or the game's own start, to a picture of the level |
| `whole_picture_ms` | the level, `h2` | the same, to picture 6, or to the game having nothing left to compile |

A number nobody took is `null`, and has no line in the pane. The first
picture of the game is its first frame of the level. `game.status`
`level_view` has the renderer's own `first_ms` and `whole_ms`, counted from
the open.

What the renderer holds, and when it lets go:

| Held | Let go |
|---|---|
| The sketches' textures | when picture 6 is on show |
| The decoded levels: the open one and the one before | 30 s after picture 6 is on show; at once when memory is short; before another level is read when the process holds over 4 GiB (`read::ROOM`), as it does after a mission of Halo 3 |
| The open level's textures, meshes and programs | when another level opens |
| The render targets, two sets | with the device |

ick lets go of the decoded levels when its window has not been seen for 10 s,
or the machine is short of memory (`level.spare`). Going back to a level after that reads its map
again, as does an edited copy.

### How long a frame takes

With the disc, `headless::level_fly::flying_through_a_level` opens a
multiplayer and a campaign level, flies a fixed path through each for ten
seconds at the screen's rate, checks that every frame is drawn from its own
camera, and prints the median, the 95th of a hundred and the worst time that
a frame held the window, while the level opens and while it flies:

```sh
H2_DISC=/path/to/halo2.iso scripts/agent-build \
  cargo xtask test -p studio -E 'test(flying_through_a_level)' --run-ignored only --no-capture
```

While ick runs, `game.status` `world.level_frame_ms` is the last frame's. A
frame of the level that holds the window for 50 ms is named in ick's log,
the first of each level.

### Edits

| Edit | To the level's picture, a call or its method | To the game |
|---|---|---|
| Moving, adding, removing a placement | `level.place`: the whole list, newest wins | the live link, as today |
| Time of day, sun, clouds, the light of the level's own sky, Lighting look | `level.look`. Clouds only `content/sky` has are drawn too, as Studio's game is sent them (`play::env_sync`) | `render.*`, as today |
| Layers | `level.look` | the viewport's own |
| The ground's shape and paint | `level.ground`: the blocks that changed, in the next frame | `world.patch.set` |
| A paint stroke, a recoloured picture | `level.image`: the first image's pixels, in the next frame; a compressed picture is packed as its own format | `pair.preview` |
| Tag fields, BSP data, geometry, a bitmap's other images, size or format, undo of them | an edited copy of the level, read again (`level.open {keep}`) | the mount or the reload |
| A finished lighting bake for the open level | an edited copy binds the new lightmaps | the lightmap reload |

An edited copy is written when nothing has changed for 300 ms, no stroke is
down and the process has read the copy before it. It holds the level with
every edit made so far, saved or not, and leaves the document's own state
alone (`PreviewSnapshot::showing`). While the process reads it, the last
picture stays, with the camera, the placements and the painted images.

What the level places and its map lacks is built into the copy, on the thread
that writes it: a tag of another map, the document's own copy of a tag, a
vehicle made of a mesh file (`App::brought_to_draw`, by the build a
[play copy](editor-scenario.md#from-another-map) gets). The build gives such a
tag a number of its own, so `level.place` and `level.bodies` name it by that
(`Said::numbers`). When the build fails the rest of the level is drawn, and
`why` says so.

The World shows the level without waiting for edits made before its first
picture; they follow in the first copy.

`game.status` `level_view.edits` says whether the picture has the edits:

| `state` | Means |
|---|---|
| `shown` | it has all of them |
| `waiting` | a copy is due, being written or being read |
| `failed` | `why` says why the copy was refused, not written or not read, and the picture is the one before; or what the map lacks that the copy could not be given. The next edit tries again |

### What the renderer alone does not draw

`level.status` names each one that applies to the open level, and
`game.status` passes the list on as `level_view.gaps`. Object parts that are
not drawn have a line for each reason, with one part and how many it holds for.

| Missing at rest | Cause | What closes it |
|---|---|---|
| A style chosen for a Halo 3 level's own water | the join of a package's water with the level's is `game-render`'s | `native_water_authored` in a crate with no game |
| A player's emblem on an object | the profile is the game's: the emblem's layer draws with no emblem names answered | a profile in `level.open` |
| Lit vehicles | an object's lights and glows come from its function values, which the simulation computes | functions at rest values |
| A vehicle or a weapon as it has settled | the simulation drops each one onto the ground; here it stands where the scenario has it | the settled places in `level.place`, from a game that ran |
| Animated objects | poses come from the simulation's animation graphs | the idle animation's first frame, or its clock, without a simulation |
| Cloth | its points are simulated | the rest shape from the model |
| Effects and particles | spawned by the simulation; `sim-effects` runs on guest state | none planned |
| The ground's own shading: what each place sees of sky and sun, shadows on it, and its colour in the Lighting looks | the game traces rays for it (`built_light` in `game-render`) | the trace in a crate with no game |
| Weather | the rain and snow particles are the simulation's; the fog and the sky's colour are drawn | none planned |
| Dynamic lights | the light table is filled by the game | scenario light placements as typed rows |
| Open water | the sea's grid is built in the game's memory ([above](#the-levels-own-water)) | the grid from a camera and the definition's tags |
| Decals the game throws: bullet holes, scorches, blood | the simulation makes them | none planned |
| Plants of a set the open level does not have | its models and shaders are not in the map | a build with the set in it |
| Mirrors, in water too | their passes take the game's camera stack | `World::water` planes as stages |
| Bloom and screen effects | read from the game's post state; the screen fog is drawn | the sky's and scenario's values as a struct |

### The same picture, checked

`view.compare_renderers` (`play/level_view/compare.rs`,
`api/compare_renderers.rs`) compares the renderer's picture of the open
level with the game's, pixel by pixel. It is the test for closing each gap
above, and for an engine edit built by `game.rebuild {target: "renderer"}`:
the game still draws with the old code.

| Step | |
|---|---|
| 1 | the process draws from the camera the game was last sent, at the size of the game's picture |
| 2 | both pictures hold still for 1.5 s: the whole level is up, its edits are in, the frame's own camera is the one asked for |
| 3 | both are read from the pictures the World shows, and compared on a thread of their own |
| 4 | the process goes back to the pane's camera and size |

It answers at once. `view.compare_renderers.status` has the rest:

| Key | |
|---|---|
| `state`, `waits_for`, `why` | `idle`, `waiting`, `comparing`, `done` or `failed`; what it waits for; why it failed. It waits 90 s |
| `result.differing`, `share`, `max_channel`, `mean`, `first`, `within_bar` | the numbers of `render.compare`, and the share of the pixels that differ |
| `result.game`, `result.renderer` | each picture's PNG and the camera in its frame; the game's tick; the renderer's `gaps` and whether it has the edits |
| `result.diff` | the difference picture |
| `result.over_the_game` | what only the game draws over the level: `markers`, `gizmo` |

The PNGs go to `view/compare` under Studio's output directory; the last five
comparisons' are kept. It is refused while the game plays, draws from its
player's view or is on another level: `game.pause` or stopping Play holds
the game's picture still. A game that has just come up is waited for until
it draws from the editor's camera. Both draw the Lighting row Studio shows, but not
on one clock, so water and moving clouds differ. The renderer has each object
where the scenario puts it. Once the game has run, a vehicle can be somewhere
else in its picture (`result.game.tick` past 0). To see what a change alone
does, compare before and after it: the gaps are the same in both.

### Rebuilding the renderer

`game.rebuild {target}` (`play/rebuild/renderer.rs`):

| `target` | Builds | Restarts | Keeps |
|---|---|---|---|
| `renderer` | `-p level-view` | `level-view` | the game, the edits, the camera, the selection |
| `game` (default) | `-p cli --bin h2` | the game | the edits, the camera ([engine-loop.md](engine-loop.md)) |

The build, its errors and its answer are the game's. What draws the level
draws on until the build has worked. It then gives its last picture, and the
new `level-view` opens the same level in a process of its own, whose picture
the World shows from then on. Where the game's picture is on show it
stays there: `before` and `after` are the renderer's own pictures.

A new process that ends, cannot open the level or draws nothing in 300 s is
replaced by the binary from before the build (`level-view-before`), and the
answer has the reason. `after` is taken once the whole level is up and has
settled, or 120 s after the first picture.

`level-view` is built where the running one came from. One that was never
built goes beside the `h2` in use.

A `native-render` edit rebuilds eight crates of the process:

| Crate | Seconds |
|---|---|
| `native-render` | 49 |
| `level-light` | 7 |
| `scenario-edit` | 45 |
| `h1-render`, `h3-render`, `level-objects`, `level-frame`, `level-view` | not measured |

The measured ones compile one after the other, about 100 s. The seconds are
kache's medians for a play build
([the figures](../../dev/notes/2026-12-26-rebuild-time.md)). The game's
chain for the same edit ends in `boot` and `h2`, past `game-core` (154 s)
and `game-render` (102 s). `level-view` is built with its own feature set,
so its first build compiles the engine crates it uses once more.

## Interfaces

The process takes `--socket PATH`, exits when Studio does (`H2_EDITOR_PID`),
and answers one JSON-RPC line per request.

`level.status.present` identifies the same draw as `present` in the picture
stream. It continues across levels while `frames` starts again at each new
level. The status can arrive before the picture it describes.

| Method | Does |
|---|---|
| `level.open` | reads a map in the background; a newer one replaces it. Answers the open's `serial`. `keep` reads the open level again from an edited copy: its picture, camera, placements, images and ground stay, for good if the copy does not read. `custom` marks a map people made, whose lighting is baked. `store` is the tag store's own copy of the level, with `image` naming the two files of a level built from the store (an imported Halo 1 or Halo 3 level). `data` is the game's data folder, where an import writes a level's light, pictures and water; without it the folder `bakes` names is used. `objects` names tags to read besides those the level places (`group:path`), for `level.place` to place |
| `level.status` | the level, `opening`, `ready` (there is a picture) or `failed` with the reason; `reading`, more of the level is on its way, and `stage`, what is being read; frames drawn, whether the whole level is up and has settled, the gaps; `first_ms` and `whole_ms`, how long the open took to its first and to its whole picture; `kept`, the levels kept decoded; `shown`, the open in the picture; `undrawn`, the images sent that no surface of the world uses; `unread`, the placed objects whose models the level was read without; `plants`, the sets of `level.plants` that are drawn |
| `level.image` | a bitmap's first image from a file of RGBA pixels, for the open its `serial` names; without `pixels` it lets the bitmap go |
| `level.look` | A whole `LevelLook` with defaults for omitted fields. The optional `bsps` object gives disjoint scenario indices, for example `{"full":[0],"faded":[1],"highlight":2}`. Unlisted structures are hidden. Omitting `bsps` draws the whole level. |
| `level.bsp_picture` | `{"name":"03a_oldmombasa","bsp":0,"eye":[0,0,1],"forward":[1,0,0]}` draws a 192 × 108 single-structure view. Add `"overhead":[centreX,centreY,span,cutZ]` for a 360 × 360 plan. Returns `rgba` in lowercase hex, row-major from the top left. Requires the named level fully loaded. Uses separate render targets and leaves the published camera and frame alone. |
| `level.dress` | what the map wears over it, for the open its `serial` names: `sky`, a file of RGBA pixels twice as wide as high, and `water`, a file with a JSON list of bodies. With none of them the level is drawn as the map has it |
| `level.air` | the air and the mist drawn in place of the level's own fog, for the open its `serial` names: `air`, a `sky_edit::Veils`. Without it the level has its own, and with an empty one the air is clear. `mist`, a `level_mist::Shown`, is the level's mists and the hour they are drawn at, as volumes. Retail's lighting draws none of them |
| `level.water` | the styles and the shores of the level's own water, for the open its `serial` names: `styles`, `original`, `halo1`, `halo2`, `halo3` or `freshwater` by the water's ID, and `shores` by the same IDs. A water with no style is drawn as it was made, under every lighting |
| `level.ground` | blocks of the height sheet under the level, for the open its `serial` names: at most 16 `blocks`, painted with `materials`, and `cells`, every block the sheet has. `rock` names a file of 32 bytes a corner (`wire::ROCK_BYTES`), three to a triangle, and its `material`: the caves the map was not built with. A call without it has none. Answers how many `blocks` it holds |
| `level.plants` | plants laid on the level, for the open its `serial` names: `sets`, each a decorator set's `tag`, a `file` of 36 bytes a plant (`wire::PLANT_BYTES`), `held` for the stroke in hand and `built` for those the level may have been built with, which it does not draw of its own. A set not named stays as it was; one with no file has none. Answers how many `plants` are laid, without the `built` |
| `level.stand` | the structures that stand on the level and are not in its map, all of them, for the open its `serial` names: `pieces`, each a `shape`'s name, `at`, `yaw` in radians and, the first time, a `file` of 12 bytes a corner (`wire::STAND_BYTES`), three to a triangle, about the structure's middle. A shape is held while a piece has it. Answers how many `pieces` stand |
| `level.place` | the placements to draw, all of them, for the open its `serial` names |
| `level.spare` | lets go of the decoded levels it keeps for a quick open: nothing of the picture |
| `level.life` | the creatures of the flocks as they are at this moment, all of them, drawn beside the placements, for the open its `serial` names ([creatures.md](creatures.md)) |
| `level.bodies` | what a run of the simulation has in the level at a moment, all of it, for the open its `serial` names: `bodies`, each an `id`, its `object` tag, `at` and `nodes` as 13 numbers each, and `colours`; `hides`, the blocks whose placements are left out; `over_ms`, how long the bodies take to get there, 1,000 at most. With neither bodies nor `hides` the level is as it is placed. `level.status` answers how many are drawn (`bodies`) and which are not (`missing`) |
| `level.eyes` | the lenses of a headset to look through in place of the camera: `eyes`, the left one first, or one by itself, each its place `at`, its `forward` and `up` and its `lens`, the tangents to the left, right, up and down. The picture is shared among them side by side, both of the same moment, and the frame's camera is the left one's. Without any it is the camera's again; another level lets them go |
| `render.view`, `render.view.live` | the camera, as the game takes it |
| `host.window.resize` | the picture's size in pixels |
| `render.picture.open`, `.close` | the picture, on a surface or a ring. A frame's `tick` is the `serial` of the open it shows |
| `render.capture` | the picture as a PNG, once it has settled (two seconds after the last change or compiled program); `tick`, `pass`, `lighting`, `options` and `game_id` are refused |
| `session.status`, `session.methods` | as the game's |

## Slices

| | What | State |
|---|---|---|
| 1 | The program: opens a level, draws it, publishes the picture | Built |
| 2 | Studio shows it with no game; the game starts at low priority; the setting | Built |
| 3 | The sky model and the lit objects, in a crate with no game (`level-objects`) | Built |
| 4 | Tag, bitmap and geometry edits reach the picture | Built |
| 5 | ick draws the level itself in Edit, whether or not a game is at rest | Built |
| 6 | `game.rebuild {target: "renderer"}` | Built |
| 7 | `view.compare_renderers` | Built |

## Rules and limits

- `level-view` never depends on `game-core`, `game-render`, `agent` or `boot`.
  The test `the_process_links_no_game_crate` reads `Cargo.lock` for it.
- The World needs no program but ick. `level-view` is found beside Studio's
  binary, then beside the `h2` in use, for `game.rebuild`.
  `h2 update`, `just install-studio` and the Windows zip put it there;
  `ick.app` finds the one beside the installed `h2`. No Linux package
  has Studio.
- It ends with the Studio that started it: on Unix once its parent is
  another process, on Windows once Studio's process has ended.
- A renderer that breaks, or a process that ends, is started again after 1 s.
  After three times in a row it is left alone until another level opens.
  `game.status` `level_view` has its state and reason, and the pid and log of
  a process.
- Its socket is `<cache>/level-view/<pid>-<n>.sock`, apart from the games'
  sockets, which `launch::discover` lists.
- A level whose map is only in Studio's memory (a new map, a package) is
  written to a file in a temporary folder that goes with the process.
- A Halo 1 map read from its source has no Halo 2 map for the process and
  keeps its card.
- The levels kept hold their decoded textures in memory. A level from
  Studio's memory has a new file at each open, so it is read again.
- The traced light volume is not kept: the engine takes no volume made
  before.
- An edited copy costs a whole read of the level, and the process holds two
  copies of the level until it is read. Its bitmaps are encoded on Studio's
  own thread, as a save encodes them.
- Edits a save refuses are refused in a copy too, with the same reason.
- `level.image` paints the world's surfaces. A bitmap only objects use is
  shown by a copy.
- An edited copy loads its sky, every object, its decals and its plants again.
- Decals are drawn after the world's glass, where the game sorts the glass
  after them.
- A floor with no base map lights no object: it takes the sky's sun.

## Not verified

- The time from opening a level to each of its pictures, with and without
  the game starting behind it.
- How much longer a game takes to boot in the background state.
- How long the sky model and the lit objects take to load, and how far they
  are from the game's.
- The memory each process holds with one level open, and how much
  `level.spare` gives back. `game.cost` reads it.
- How long the first Play takes under `auto`, with the game warmed up and
  without.
- How long a frame of the window takes while the camera flies through a heavy
  level. `headless::level_fly::flying_through_a_level` prints it.
- The moment Play begins and ends, on a real game.
- What of a process's CPU and GPU time each takes: `game.cost` has neither.
- The time from an edit to its picture.
- The ground beside the game's, on any map.
- The decals, the plants and the level's own water beside the game's, on any map.
- A run of the simulation in a window: its models, its poses and how smoothly
  it goes from one moment to the next.
- A real build of the renderer by `game.rebuild`.
- A comparison of two real pictures, and how far apart they are on any level.

## Related

[game-view.md](game-view.md), [loading.md](loading.md),
[engine-loop.md](engine-loop.md), [frame.md](frame.md),
[sim-render-split.md](../../engine/sim-bridge/sim-render-split.md),
[the level frame spike](../../engine/native-render/notes/2026-12-07-level-frame-spike.md).
