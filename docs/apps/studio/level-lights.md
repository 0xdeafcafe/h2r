# Lights: what reaches a spot, new lights, lit views and partial bakes

Status: Built: what reaches a spot (`lighting.at`), new lights (`light.new`), lit and not lit (`view.lighting`), the light and the time of an object's picture (`view.object_light`, `view.object_time`), partial bakes. Partial bakes are not yet run on a real level.
Code: `crates/apps/studio/src/app/object_lights.rs` and `crates/apps/studio/src/app/object_picture.rs` with `object_picture/` (an object's picture), `crates/apps/cmd-live/src/lighting/probe.rs` (the bake's scene, asked about one spot), `crates/apps/studio/src/app/light_probe.rs` (`lighting.at`), `crates/apps/studio/src/app/new_light.rs` (`light.new`, `light.presets`), `crates/apps/studio/src/app/new_light/play.rs` (the play copy's lights), `crates/apps/studio/src/app/lit.rs` (`App::lit`), `crates/apps/cmd-live/src/lighting/pages.rs` (the pages a light falls on), `crates/apps/studio/src/app/light_bake_auto/reach.rs` (an edited light's bake). Tests: beside each.
Switch: none.

The core under the [Light tool](lighting-editor.md): it says which lights
reach a spot and why one does not, makes lights of the kinds the game has,
shows a level lit or not in every 3D view, and bakes again only what a
changed light can reach. The sums are the bake's own (`light_bake`), never a
copy of them.

## How it works

```text
 open level (rows, unsaved)  ─┐
 light tags (unsaved)        ─┼─> lights ─┐
 light tags a package adds   ─┘           ├─> light_bake: reach, facing, blocked ─> lighting.at
 saved map (triangles, cutouts, skies) ───┘
 the bake or retail page under the spot ─────────────────────────────────────────> its value there
```

### What reaches a spot

`lighting.at` answers for one point on a surface. The point is given, or
picked under a place in the World's picture. Each light has one state:

| State | Meaning |
|---|---|
| `lights` | it adds light here |
| `blocked` | it would, but a surface is in the way: the point and its shader are named |
| `out_of_reach` | the spot is past its radius or cutoff |
| `outside_cone` | the spot is outside its sides or behind it |
| `facing_away` | the surface faces away from it |
| `not_modelled` | an orthogonal or a pyramid light, which the bake leaves out |
| `unread` | its tag or shape does not read, and why |

- `share` is the part of the light's full strength that falls on the spot:
  its falloff, times how squarely the surface faces it, times its gel.
- `adds` is the light tag's colour times that share, in lightmap units: a
  retail page's 255 is 1. It is what the bake adds there. The bake does not
  read a tag's brightness or its flicker, so they are shown beside it
  (`intensity`, `brightness`) and are not in the sum.
- `direct` totals the lights and suns the lightmaps hold (`baked`) and the
  lights drawn live only (`live_only`).
- The skies' lights are listed apart (`suns`). Each is taken from its sky
  tag, as the bake takes it, not from the time of day a view shows.
- Lights of other BSPs are counted, not listed.
- Lights on objects, glow, the open sky and bounced light are not listed.
  They are in the baked value only, so it is normally above `direct`.

`page` is what the lightmaps hold there. `retail` is the retail page's texel
as the game samples it, 0 to 1. `ours` is our bake's texel, as linear light
and as its page stores it, when the BSP has a bake; `bake` says whether that
bake is current or stale. A surface with no lightmap page has neither.

The rows and the tags are the open level's, unsaved edits included. The walls
are the saved map's, read once for a BSP on a thread: the call answers
`reading` until they are in. A gel the saved level does not place lights
flat, with a `note`.

### New lights

`light.new` makes a light and aims it. The row of the level holds what the
row can say, and a light tag the rest:

| In the level's row | In its light tag |
|---|---|
| place, facing and target | colour and brightness |
| kind, reach, falloff, cone, width, height | flicker |
| baked, live or both | beam (a light volume), gel, shadow |

- With `tag`, the light uses that light tag. Only the row is new.
- Without it, the light has a light tag of its own. It is written to the package the
  level is saved in, `lights\<map>\<name>` in that package's folder
  ([package-paths.md](../../formats/content/package-paths.md)), and a light volume beside it for a beam.
- A cone is aimed at a point: the row holds the angles and the point. A
  sphere shines every way and takes none.
- The game shines a placed cone along the up axis of its turn
  (`0x000c0520`), so one that is not turned shines straight up, and at its
  target only when that is ahead of it. `new_light::facing` and
  `lighting::aim` go by the same rule.

```text
 light.new ─> the package   tags/lights/<map>/<name>.ligh.yaml   (and .MGS2.yaml)
          └─> the level     a light_fixtures row and its palette entry: one undo step
 Save      ─> the package   levels/<map>.level.toml
 its build ─> the tags first, then the level that places them
```

A level that is a map package or a map file of its own (a new level is) keeps
its new lights' tags itself: `light.new` writes no package, the Lighting tool
holds the sources, and Save, Save as and Export map build them into the map
(`App::with_copies`). Opened again, they are light tags of the map like any
other. An edit of one's look counts as an unsaved change of the level.

The open map does not have a new light's tag, so the scenario holds it as a
tag to come (`Scenario::expect_tag`):

| | A light whose tag is to come |
|---|---|
| light list, `lighting.at` | read from its source in the package. The row says `to_come` |
| a look edit | changes the source, when a drag ends. It is not an undo step |
| Save | writes the row in the level as any other |
| Undo of the new light | takes the row away. The tag stays in the package |
| Studio's play copy | has it: the tag is built into the copy, as the tool holds it |
| an edit of it while the game runs | waits for a reload, in the pending edits. The game reads a placed light's tag as the level loads |
| a game that loads the level from the package | has it |
| Export map | is refused, naming the tag, when a package keeps it |

A play copy builds only the tags its placed lights need: each light tag, and
what it names that a package adds and the map lacks (its beam). They come
from the package's sources through the package build's own code
(`workspace::new_tags`), and the writer of the copy adds them to the map
(`MapEditor::add_tag`, [map-format.md](../../formats/map/map-format.md),
"Adding a tag"). A light that names a tag nobody has is left out of the copy
with its row, and a notice says which and why.

Lengths are metres, angles degrees and flicker hertz. A world unit is 3.048 m.

**Kinds.** `sphere`, `orthogonal`, `frustum` and `pyramid`. The light bake
leaves out orthogonal and pyramid lights, so those are drawn live only.

**Presets** (`light.presets`) are colour, brightness, shape and flicker by
the sort of place a light is for: a street lamp, a corridor, a Covenant
panel. Each is measured from the game's own lights there
([the measurements](notes/2026-12-26-retail-lights.md)) and holds numbers
only. A call changes any of them.

**Flicker** is the game's periodic function on the tag's brightness. `low`
and `high` are the parts of the brightness it goes between, `hertz` how often
the wave repeats:

| Style | Wave |
|---|---|
| `flutter` | noise, as a failing tube |
| `pulse` | a cosine |
| `blink` | a cosine cut off at both ends: on, then off |
| `spark` | noise, mostly off |
| `drift` | slow noise, as a glow |

The noise waves are tables of the game's executable: Studio does not draw
them.

**Beam** is a light volume (`MGS2`) the light tag names. It starts from one
the map has (`like`, else the hand torch's) with its length, its radius at
both ends, its strength and its colour changed. A map that holds neither
refuses the beam.

**Gel.** Every cone of the game's checked has one, and the game lights
nothing with a cone that has none. A new cone takes the first soft round gel
the map holds (`new_light::SOFT_GELS`; the last is the hand torch's). A map
with none of them says so in a note.

### Lit and not lit

One setting says whether Studio's 3D views show light (`App::lit`). The light
button, `Z` and `view.lighting {lit}` turn all of them at once. Studio starts
lit.

| View | Not lit |
|---|---|
| World, in and out of Play, `view.snapshot` | the renderer's `flat`: base colours, no lightmap, no sun |
| Pose stage, `pose.render` | the Flat rig; the level's light under the spot is left off |
| Animation stage, the face | base colours alone, with no floor |
| An object's picture (below), `model.render`, `anim.pose` | base colours and what shines by itself or reflects, with no shadow and no floor |
| Shader tab, a tag's model preview | base colours alone |

These stay as they are:

- Shaded, Solid and Wireframe in the Model tab and editor. Their shading is
  the shape, not a light.
- `model.grip_draft` and `shader.preview`, whose pictures are compared with
  one another. `model.render` takes its own `lit`.
- Thumbnails, a sky's dome and a menu's scene in the UI screens, which show
  the menu as the game draws it.
- The level behind a character in the Pose stage's Level background.

It is the World's look underneath: not lit is Flat. Lightmap only, Texel
density and Collision are debug looks of the World, and every other view stays
lit under them.

### The light of an object's picture

Model, disc Material, Clip and the tag Preview pane draw objects using the
game's materials. **Lit from** chooses the light and **Brightness** scales
what reaches the model.

| Light | Where it comes from |
|---|---|
| Studio | An even neutral fill, a soft key above and to the left of the camera, and a gentle rim from behind |
| Daylight | A sandy floor in the open on a clear late morning |
| Start 1, Start 2 | The floors where players start |
| A camera's name | The floor at a cutscene point |
| One that was saved | The floor at a spot saved on the Rig screen |
| From the World view | The floor where the World view looks |

Studio keeps all sides lit through an orbit. It supplies ambient fill and
uses the game's two directional slots for the key and rim. At 100%, the
diffuse light on white stays below clipping. The object's own materials
still supply bumps, reflections and what shines by itself. Level spots
and Daylight on the desktop go through the map's rules in
`HostObjects::light_over` ([native-objects-host.md](../../engine/native-render/objects/native-objects-host.md#the-light-over-a-floor)).

**Backdrop default** uses Studio on Grid and Plain. Level uses the first
player start. If that first start gives less than half the light of the
brightest start or camera point, the brighter spot takes over
(`object_lights::own`). A spot needs a floor. The object faces as the spot
does. A worker reads the level the first time a picture asks. Level uses
Daylight until a floor is available, and the selector's tip says why.

Grid draws world-unit lines and a soft contact shadow at the visible model's
foot. The grid fades towards the horizon and as its lines fall below a
pixel. Plain uses an even dark background. Level draws the open level's
BSP and sky behind the object, independent of the World camera. The object
picture uses the current Retail or Evolve mode.

**Brightness** starts on **Auto**. Studio meters the default model's
original base maps, weighted by the surface area of the opaque triangles
that wear them (`preview::Piece::base_value`). It keeps the result with
the object read through an orbit and material playback. Objects with a
readable base stay near 100%. Very dark bases can reach 300%.

Drag or type to set 25% to 400% by hand. Press **Auto** to restore the metered value.
The field is disabled with the light off. In a compact bar it sits in
the **Lit from** menu. Studio saves the brightness mode and light choice
with the backdrop. Hover cards, object thumbnails and model version
pictures use Studio with Auto brightness.

At or below 100%, brightness scales the lamps. Above 100%, the backdrop
pass lifts dark object pixels while tapering the gain towards white
(`pose_backdrop_gpu::encode_object`). Bumps, reflections and material
colour are shaded first. The grid and other backdrop pixels keep their
own colours.

The browser offers Studio, Daylight and Level sun. Its Level backdrop
defaults to the level's sun and sky, with Daylight when the level has no sun.
It keeps the settings in browser storage.

What is not saved shows too. The tags' edits are laid over the map as it is
read, and the shapes of the Shape tool are written into a copy of the map in
memory, as a save would write them (`App::model_shape_changes`,
`bsp_edit::geometry_map`). A model no object of the map has is drawn by
itself, lit as a piece of scenery is.

**What is painted on them.** Paint shows on the object while the brush is
down, on every picture a material samples flat: its colour, its glow, its
bumps, its shine. Nothing is read again for it
(`object_picture::painted`): the painted pixels are put as a save would store
them, decoded for each stage that samples them and written over the
textures of the read. While a stroke is long the writes take half of the time
at most. Undo and Discard write the stored pixels back. An image that is added
to a picture, a frame of a run, is in the map the object is read from
(`App::grown_shown_map`), so adding one or taking it back reads the object
again; painting on it does not. A picture that is painted at a size or in a format the level does not have it in, a cube and a
volume show once they are saved, and the foot of the picture says so of the
first two. A part whose shader came from Halo 1 or Halo 3 shows its paint once
it is saved. So does the shadow of a cut-out part, a grille or a leaf, whose
holes are painted: the shadow's own copy of them is taken as the object is
read (`level_objects::casters::caster_cutouts`).

The plain picture (base maps, one light from the eye, no shadow, no glow) stands in
while the object is read and its pipelines compile, and says so at its foot.
It stays where the game's renderer refuses the object, or a save would refuse
its shape: the foot of the picture says why. A shape that is worked on is
plain after each edit until it is read, which goes without saying.

An agent's pictures are drawn the same way, so it sees what the owner sees:
`model.render`, `anim.sample`, `anim.pose`, `anim.port` and `sound.face`. The
call waits until the picture is whole. Its answer names the `light`, says in
`plain` why it is the plain picture, and lists what was `left_out`. With
`plain: true` a call asks for the plain one, as the Forge palette's small
pictures and `check.sweep` do.

### What a picture lacks

The renderer names what it leaves out by the numbers of its model
(`level_objects::host::LeftOut`). No screen shows that text
(`app::picture_lacks`):

| Where | What it says |
|---|---|
| The top right of the picture | **2 things not drawn**. Its tooltip names them, and a press lists them in Problems (`parts::left_out`) |
| Problems | A note for each of those things, of the last 16 objects pictured (area `pictures`): **2 moving layers of headlights are not drawn**. It opens the material, the painted bitmap, or the object when neither is known |
| Material, its list of what the preview does not show | The words of Problems |
| The log, with Debug shown | The renderer's text in full, once a map |
| `left_out` and `gaps` of the agent API | The renderer's text in full |

A refusal that has numbers, paths or code in it is **Shown plainly: the game's
renderer cannot draw this one**, and the log has the rest. The browser build
has no Problems panel.

### What moves in it

A material can move by itself: a glow that swings between two colours, a
texture that slides. The game's renderer draws it at a time, and Studio has
one clock for it (`app::object_clock`), so every picture of an object shows
the same moment.

| Do | Does |
|---|---|
| Run, Stop | The clock runs, 30 steps a second as the game's does, or stands. It runs when Studio starts |
| Drag the time | Stands it there. The number goes from 0 to the longest period in the object, then starts over |
| T, ⇧T on Model and Clip | Run or stop, an eighth of the period further |

The button and the number are there while something in the picture moves.
Model and Clip have the number in **Preview settings**. Material and the tag
Preview pane show it above the picture. Hover cards and model version pictures
stand at the start of the material loop.

What the running game drives is as it is at rest: a shield that is hit, a
light that goes on with an engine
([native-objects-host.md](../../engine/native-render/objects/native-objects-host.md)).
The plain picture has no glow and no reflection, so nothing in it moves.

`view.object_time {}` reads the clock, `{"seconds": 2}` stands it there and
`{"running": true}` runs it on. An agent's pictures do not go by it: each takes
its own `seconds` (0 when left out), so the same call gives the same picture.
The answer has the `seconds` drawn and the `swing`, the longest period in the
picture in seconds, null when nothing in it moves.

### What the pictures share

The pictures of the window share what draws them (`object_picture::shared`):

| Shared by | What |
|---|---|
| Every picture | The device and unsaved shapes. A full-size preview uses the shared light, brightness and clock |
| Those of one size | A renderer and its targets, for the four sizes drawn last |
| Those of the same objects of the same map, in the same state | What was read: geometry, textures, the look each object is in |
| None: each has its own | The texture that shows it and its size, the objects it follows, what it is of, why it is plain or what it lacks |

A renderer makes its targets again at another size, so pictures of up to four
sizes run at once at one draw each. A fifth size takes over the renderer not
used for longest, which keeps its pipelines. A picture is laid into its own
texture before another of its size is drawn. A read goes when the last picture of
it does. A picture of a model and one of an object that has it are two reads.

Pictures of one object in different looks share its read. The last eight looks
of it are kept, so going from one to another each frame makes none again.

What is shared was made on one device and is let go of when a window on
another shows a picture (`Shared::on`). The window has one device as long as
it is open; under `h2studio --serve` each `shell.capture` is a window of its
own over the same App, and all of them draw on the device of the API's
renders (`Api::gpu`).

An agent's pictures have a device and a renderer of their own
(`object_picture::offscreen`), made by the first call, and keep the last four
reads: a call can come while the window has no frame in hand, and there may
be no window.

`view.object_light {}` lists the lights and reads their brightness.
`{"name": "Studio", "brightness": 125}` sets both for the window.
`{"name": null, "brightness": null}` restores the backdrop's light and Auto brightness.
`model.render` accepts its own `light` and `brightness` and uses the named
backdrop's default light when the request gives only a backdrop.

### Retail and Evolve

The lighting itself is **Retail** or **Evolve**, in Studio and in the game's
Graphics page. Nothing else is offered. Evolve is stored as `dynamic`
([graphics options](../../engine/native-render/post/graphics-options.md)).

### Partial bakes

A light placed, moved, changed or removed marks the lightmap pages it fell on
and falls on. The World's **Bake** bakes those pages alone and carries the
others over from the bundle before, then the paired game reloads:

```text
light at A ──> pages under A ─┐
light at B ──> pages under B ─┴─> bake --pages ──> this BSP's bundle: those pages new, the rest carried
```

The rest is marked out of date: the edit's bounce is not on it until the BSP
bakes whole. The foot line reads "Lighting up to date where you edited · the
rest is out of date", and `lighting.bake.status` answers `phase` `rest` and
how many pages each BSP has left. A light drawn live only marks nothing.
How it is told, kept and mended:
[light-bake-background.md](light-bake-background.md#what-the-baker-can-and-cannot-do).

A page is the smallest thing baked, so a level whose surfaces share few pages
gains little.

## Limits

- No game has drawn a light made this way, and none has loaded a play copy
  with a tag added (Test: the copy reads back, offline). That a placed light draws its
  beam is S: the game's own beams are on lights of objects.
- An orthogonal light has one retail example and a pyramid none, so how the
  game draws a placed pyramid is not known.
- Baked lights are in the lightmaps only once their pages are baked again.
- No level has been baked this way yet (Test: invented pages and a fake bake),
  so the time it takes is not measured. The bake still reads the BSP and its
  caches first; with no cache written it bakes the BSP whole and says so.
- A light in more than one BSP bakes them whole.
- An object's picture has the change colours of the object's own look, not of
  another that is shown. Two of one object in a picture wear one look.
- A spot is lit as its floor is: one in the shade, picked by hand, gives a dark
  picture.

## Related

- [lighting-editor.md](lighting-editor.md): the list, its edits and its calls.
- [light-bake-background.md](light-bake-background.md): how a bake runs in the background.
- [light-lens.md](light-lens.md): the sun and the live inspector.
