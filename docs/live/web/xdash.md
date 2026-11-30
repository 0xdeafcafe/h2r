# The 3D dashboard

Status: Partly built. The main menu, the Games screen behind it and the site's sounds are built; sign-in and Settings are not.
Code: `web/src/xdash/scene.ts` (`createXdash`). Tests: `web/test/xdash.test.ts`. Dev page: `web/xdash.html`.
Switch: none.

A replica of the original Xbox dashboard's main menu, drawn by three.js on
the GPU: the cell wall round the camera, the orb, the pods and bars of the
four items, their words and the A/SELECT pod, moving as the retail script
moves them. Every mesh, shader and glyph is this project's own; what comes
from the original is numbers, from its scene and script and from Theseus's
documentation of its engine ([THIRD_PARTIES.md](../../../THIRD_PARTIES.md)).
The rule that must hold: no file of the original ships, and a number that
was set by eye to match a capture says so where it is set.

## How it works

`createXdashScene` builds the scene and camera. `createXdash` draws them
each frame straight to a canvas of its own, and the room's TV draws them
into its own target. The camera is the main menu's viewpoint (position,
axis-angle orientation, a vertical field of view of 1.3 radians) with a
projection whose aspect is the original's fixed 1.5 on a canvas from 4:3
to 1.6 wide per unit high (`ASPECT_WIDE`, 1.875, from 1.6), near 0.1 and
far 1000. A canvas taller than 4:3 keeps the 4:3 view across, stretched as
the original's picture is, and sees more above and below (`lens`: aspect
`1.125 · shape`, and `tan(fov / 2)` times `tall = (4/3) / shape`); the
site's canvas fills the window at any shape. Its drift turns it at most 1° in
yaw, `sin(t/4 · π/2)`, and in pitch, `sin(t/4 · π)`.

The site's page (`src/dash/XdashMenu.tsx`) and the room's TV
(`web/src/halo2/dashboard.ts`) both run the scene on the page's clock,
`performance.now()` in seconds, so the sway, drift and pulses agree as one
hands over to the other through the TV's glass. The TV changes the
camera's field and aspect as the room's camera goes into or out of its
glass (`tvLens`, [web-room-tv.md](../../apps/h2-web/web-room-tv.md), "The aspect's morph").

Nothing writes depth, as in the original, where every shape draws with
z-writes off and SRCALPHA/INVSRCALPHA blending: the draw order is the order
of the scene file, the wall first (`renderOrder` 0 and 1), then the menu's
shapes as `menu.ts` walks the layout.

### The wall

`wall.ts`. Two spheres round the camera at the shell's transform (scale
150, centre (0, −20, 80)), swaying together about +Y by
`sin(π · t · 0.75/60) · π/8`: a net sphere of radius 0.92 drawn as lines
(one square tile, repeated 32 round and 16 pole to pole, in the
InnerWall_01 falloff), and a plain sphere of radius 1 just outside it
(InnerWall_02). The tile counts are measured against the reference captures,
not taken from the scene's mesh.

A line thinner than a pixel is drawn a
pixel wide at its true coverage, so it stays a fainter line; this is what
the room's TV, at 640 × 480, sees of the main menu's net. Once the tile's
lines crowd within a few pixels of each other, the net fades to their mean
coverage rather than breaking into speckle.

### Materials

`falloff.ts` and `materials.ts`. Most shapes use the original's falloff:
per vertex, `colour = side + (front − side) · |n · v|`, where `v` points
from the eye. The colours are the retail table's:

| Name | Side (RGBA) | Front (RGBA) | Notes |
|---|---|---|---|
| MenuCell | 243,255,107,192 | 20,192,0,0 | |
| FlatSrfc/PodParts | 191,255,107,51 | 0,255,18,0 | |
| FlatSurfaces | 243,255,107,192 | 20,192,0,0 | FlatSurfaces2sided: the same, both faces |
| Tubes | 242,250,153,215 | 7,104,0,37 | both faces |
| CellEgg/Parts | 243,255,107,178 | 30,255,0,0 | |
| EggGlowPulse | 178,208,0,0 | 255,255,128,a | `a = (1 − |sin(t · π/2)|) · 128 + 64` |
| EggGlow | 254,255,188,0 | 254,255,188,228 | clear at rest; a press lights it, fading out over 1.25 s |

The others are their own shaders: TextBacking is black under a round mask
`1 − d`, and GameHilite is described below. `PodHarness` is FlatSrfc/PodParts
at half the side alpha (26), on the orb's harness sphere only
(`Main_memory_pod03`): set by eye against the capture.

### GameHilite

`materials.ts` `gameHilite`, `hiliteTextures.ts`. One material, as retail
has (`materials.cpp:742-761`): it draws its texture's RGB on the mesh's own
UVs, and its alpha is the pulse `(1 − |sin(t · π/2)|) · 0.25 + 0.75`, one
uniform every GameHilite shares so all of them pulse in step. It culls back
faces, as `CAppearance::Render` sets (CULLMODE CCW, Theseus
`ShapeRender.md`). Which bar it is comes from the texture:

- **GameHilite_01**, the selected bar: green 114 through the middle rising
  to 190 at the top and bottom rows, the same edge profile in from the ends
  and along two cuts, the glows combined as a screen; past the top-right
  and bottom-left cuts a flat 177,207,0. Red is `−2.75 + 0.8688 · green`,
  blue 0.
- **outline**, the List's unselected bar: fill 5,34,0 and a four-texel line
  (core 80,124,32) along the bottom, up the right side and along 45° cuts at
  the top right and bottom left; none along the top or the left end.

Both are 512 × 64, painted into `DataTexture`s from numbers measured on the
retail files with `xpr.py`; no retail texture ships. Row 0 is `v = 0`. The
measurements, the fit and how far the painted texture is from the retail
one are in [notes/2026-11-30-gamehilite-textures.md](notes/2026-11-30-gamehilite-textures.md).

The main menu's bars (`games_metapanel`, `music_metapanel`,
`settings_text_metapanel`) take the retail mesh's shape and UVs
(`parts.ts` `bar`, `BAR_LEAN`, `BAR_UV`). The outline is the mesh's widest
ring, 14 points: two tabs at the pod end and the far end's corner cut at
45°, which the scene's turn puts at the top right. The slab is 0.75 thick
and leans 0.0073 a unit along `x`. `u` is piecewise linear in `x` through
the mesh's knots, `v` linear in `z`. The kit's bars (`kit.ts`
`Builder.bar`) span the texture across their extent.

### The orb

`ball.ts`. In the retail scene the ball is a picture on a flat disc facing
the eye (`Main_pod_backing01`, MainMenuOrb). Here the picture is painted in
the fragment shader: a glass ball lit from the lower right, its colour
stepping from yellow at the hot spot to green at the rim, a rim and a
crescent reflection, the X raised on it as two strokes whose upward edges
catch the light, and a highlight dot. The disc's alpha is the retail
radial mask, `clamp((1 − |2·uv − 1|) · 3)`.

### The parts

`parts.ts`. Every shape the scene places is built from a few kinds:

- a plate: an outline with holes, extruded to a thickness, edges rounded;
- a lathe: a profile turned round an axis;
- a tube: a centreline and a radius;
- a shell: a band of a sphere hollowed by a cylinder;
- a disc.

The outlines, profiles and centrelines are measured sizes of the retail
meshes, a few points each. A scene sphere (`sphere:<r>`) takes its radius
from its name. `partGeometry` caches each part and returns null for a key
it doesn't know.

### The layout

`layout.ts`. The main menu's scene as the retail file lays it out: each
group's name, translation, rotation (axis and angle) and scale, its
spinners (all at 0 rpm at retail), and its shapes, each a part and a
material, with the material's script name where the script swaps it
(`matDef`). The order is the file's.

### The main menu

`menu.ts`. `createMainMenu` walks the layout. A group's matrix is the
original's: translation · rotation · scale. The scale orientation and the
centre are ignored, as the engine's `CalcMatrix` ignores them. It sets the
menu up the way the retail script does for four items:

- The Launcher item (`Main_memory_ringpin_4`), the orb's cell form
  (`Main_pod_backing02`) and the cell form's arms are hidden.
- The four ring pins are at the script's four item positions.

The selection follows the script's `Update4ButtonMainMenu`:

| Item | Script index | Ring turn (rad) | Glowing pod |
|---|---|---|---|
| Memory | 0 | −0.25 | `game_select_pod_inner02` |
| Music (default) | 1 | 0 | `game_select_pod_inner` |
| Xbox Live | 2 | 0.25 | `game_select_pod_inner04` |
| Settings | 4 | 0.5 | `game_select_pod_inner05` |

The turn goes to `theMenuItems` and `Rotating_Large_X` about z, and to each
item about its own y. The selected bar takes GameHilite (GameHilite_01) and the others
FlatSurfaces2sided: the script swaps the material (`D.xap:1370-1475`). The selected word takes HilightedType and the others
NavType. Only the selected item's pod is shown.

A move is the engine's: a transform's `SetTranslation` and `SetRotation`
run over its fade (0.25 s for the ring, the large X and the items), lerping
and slerping at a constant rate from where it is.

`attract` is the script's `MainMenuAttract`. The level starts turned
(axis (−1, −5.1, 0), π) and 400 back. The large X starts at
(−900, 500, 20), the ring at (400, 0, −180) and the orb's pod at
(−400, 13.4, −300). Over 2 s all of them move to their places.

The A/SELECT pod stays hidden and input stays closed until the level
stops. `press` lights the select pod's glow.

### The type

`text.ts`. Two faces, drawn from this project's own glyphs after the look
of the retail ones:

- **heading**, blocky and monospaced, as retail's is: each glyph is
  square strokes on a grid 6 high, with a few diagonals. Every letter and
  digit is 0.97 cap wide (M and I alike), the stroke 0.19 cap, the gap
  between letters 0.19 cap (an advance of 1.16), and a space 0.77 cap from
  letter to letter. The glyphs are designed on a stroke-1 grid of their own
  widths (`GRID`) and `fit` sets them to those metrics;
- **body**, a thin condensed sans with cut corners.

A word is painted into a canvas once and shown on a quad in its Text node's
plane (x right, y up from the baseline), coloured by its material:

- NavType 190,250,94,178;
- HilightedType 3,44,0,255;
- XBoxGreen 139,200,24,255.

`translate` maps the script's keys to their words (XONLINE is "XBOX
LIVE"). The Text nodes don't give the glyph faces' cap heights. `CAP`'s heading
0.605 and the heading face's widths are measured on the main menu and
Games captures, corrected for each text plane's perspective through the
replica's own render; the create and account recovery captures agree
within their error
([notes/2026-11-30-xdash-heading-width.md](notes/2026-11-30-xdash-heading-width.md)).
The heading's baseline drop (`DROP`) is set by eye against the capture.
`CAP`'s body 0.62, for the main menu's SELECT (the one word drawn in the
stroked body face), is measured on the retail capture
([notes/2026-11-30-xdash-body-cap.md](notes/2026-11-30-xdash-body-cap.md)).

Names and numbers the glyph faces don't cover are drawn in a data face
(`kit.ts` `dataText`): Barlow Condensed, the site's own, painted to a canvas
at one unit to the cap height.

A Body Text node drawn in the data face has a cap height of `BODY_CAP`,
0.58 of the node's line, measured on the retail captures of a message and
of the Games screen's meta panel (the same note). `layoutBody` lays its
words out: each newline starts a line, a positive `width` wraps at the last
space that fits, a word wider than the width keeps a line to itself, and
every line's baseline is `LINE_DROP` (1.0 line) under the one before, for a
wrap and a newline alike. `kit.ts` `bodyText` draws those lines.

### Levels

`level.ts`. Every screen is a level at its own place in one world, with its
own viewpoint and shell, as the retail engine's CLevel has them.

Going to a level flies the camera to its viewpoint over a second, straight,
and takes the new field of view at once. The retail flies at a constant
rate; this one eases out, `1 − (1 − t)³` (`settle`): a level's shell is a
few units across at the end of a flight hundreds long, so at a constant
rate it grows from a dot to the whole picture in the last few frames. Over the same
second the old level fades out and the new one in, each by
`(end − now) / 0.75` clamped to 0..1, through a `levelAlpha` uniform that
`fadeWithLevel` puts into every material of the level. Input waits for the
arrival. `scene.ts` `goTo("games")` and `goTo("menu")` make the move.

### Overlays

`layer.ts`, `keyboard.ts`, `keyboardParts.ts`, `message.ts`,
`messageParts.ts`, `wait.ts`. An overlay is the
retail engine's CLayer: it draws over whatever level is current, from a
fixed viewpoint of its own, and the level's camera does not move. Each layer is a scene and camera of its own,
drawn after the level (`Layers.draw`).

It first lays a full-screen black
quad at alpha `1 − transparency` (the wash), then its children at full
strength, and draws nothing at alpha 0. Showing a layer writes
transparency 0.25 (black at 0.75, the level at a quarter) and hiding it
writes 1; each write lerps the alpha straight from where it is over the
layer's fade: 0.25 s for the keyboard and the message, 0.1 s for the wait
cursor (`LAYER`, `washAlpha`). A layer's projection is the level's aspect
(1.5 or 1.875) with its own field of view, near 0.1 and far 1000.

While a layer is shown it owns the input, as the retail binds its
Joystick: `move`, `select`, `press` and `goTo` do nothing, `pods()` is
empty so the page hides its pod buttons, `hoverPod` lights nothing, and the
Games screen's `act` and `point` do nothing. The room's TV draws the scene
alone, without its layers.

The layers draw in the retail file's order: the keyboard, the message,
then the wait cursor, so a message shows over the keyboard.

#### Keyboard

The keyboard is retail's `theKeyboardLayer` (`x_default.xap`) over
`keyboard.xip`'s scene, from the layer's viewpoint at (10, 6, 150), field of
view 1.2, no turn. `show({ title, text, max })` is ShowKeyboard: the
highlight on DONE, the text loaded wholly selected (cursor −1, so the first
edit replaces it), shift, caps and the page cleared. It grows
`theKeyboardTransform` from scale 0 and alpha 0 to 1 over its 0.25 s fade
while the wash comes up; `close()` is CloseKeyboard, the same back, silent.

The model is the engine's Keyboard node (Theseus `Keyboard.md` and
`keyboard_node.cpp`), as pure functions over `KeyboardState`:

- `PAGES`: alpha, symbols and accents, 5 × 11 cells each. BACKSPACE takes 4
  cells, SPACE 6, `<` and `>` 2 each, so 45 key nodes cover 55 cells
  (`NODE_CELLS`), and a wide key lights from any of its cells (`litNode`).
- Moves: up and down wrap round the rows and keep the column. Left and
  right wrap round the row; a wide key is one stop, landed on at its first
  cell going right and at its last going left. On row 4 SYMBOLS, SPACE,
  `<` and `>` are four stops (`selectLeft`, `selectRight`).
- `activate`: a character inserts at the cursor, upper case when caps and
  shift disagree (5960's CharUpperW: sharp s stays), and clears shift. SHIFT
  and CAPS LOCK are refused on symbols. BACKSPACE, `<`, `>` and SPACE edit;
  a full string takes no SPACE and raises nothing. DONE trims spaces and is
  refused on an empty string.
- The string holds 31 characters, or `max` where a field's limit is
  shorter; a key past it is refused.

The pad map is `keyboardStep` and `KEYBOARD_PAD`, retail's
`theKeyboardJoystick` with Q11's stand-ins:

| Pad | Action | Cue |
|---|---|---|
| d-pad | move the highlight | `stroke1` |
| A | press the highlighted key | `stroke2` |
| B | cancel: close | none |
| X | next page | none |
| LB / RB (White / Black) | backspace / insert a space | `stroke2` |
| LT / RT | caret left / right | none |
| L3 | shift | none |
| Start | DONE (retail binds none) | `stroke2` |

A refused edit (OnError) adds the `error` cue before the stroke. `act`
returns the cues and the outcome: `done` with the trimmed text, or
`cancel`; either closes the keyboard. `point` moves the highlight to a cell
under the pointer, silently (by eye), and `targets` gives each key's box on
the picture.

`mirror(value, caret)` loads a page input's value and caret into the line
(null for the whole string selected), and `onChange` reports each change
the keys make, so a hidden `<input>` and the 3D line stay one text.

The scene is built in the order Render draws: the five tubes
(TubesFade), the panel back (PanelBacking_02, black, under keyboard_alpha's
26-point contour carried into the mesh's x and z, feathers 0.12 to 0.82
units), the five frame panels (FlatSurfaces plates with their round
holes), the title, the edit line, then each key and its word. A key is a
chamfered slab, a loft of its mesh's four 5-point rings, faces turned out
and backs culled. The key colours are CKeyMatInfo's falloffs:

| Key | Side | Front | Word |
|---|---|---|---|
| Key | 243, 255, 107, 222 | 20, 192, 0, 15 | NavType |
| BrightKey (the function column) | 243, 255, 107, 255 | 25, 225, 0, 34 | NavType |
| highlighted | 178, 208, 0, 255 | 178, 208, 0, 190 | black at 192 (Material #133) |

The title is the Heading face, justified middle. The edit line and the key
words are the Body face in the data face at `BODY_CAP`. The cursor is a
quad 0.1 wide from −0.1 to 0.75 of the line at the caret, in the line's
colour; a selection draws none. The line's −16.8 width never wraps, and 31
characters fit it, so its fade at the end is not built.

On a 1288 × 942 picture the keys and the frame land within 2 px of the
account design's signed-off mock, which draws the same retail data, and the
highlight and key fills match it to the unit
([notes/2026-11-30-keyboard.md](notes/2026-11-30-keyboard.md)).

#### Message

The message is retail's `theMessageLayer` (`x_default.xap`) over
`message.xip`'s scene, from the wait cursor's viewpoint at the scene's own
size (root scale 0.87). It has three calls, as the retail script does:

- `tell(text)`: TellUser, with OK;
- `ask(text, default)`: AskQuestion, with YES and NO and the highlight on
  `default`;
- `block(text)`: BlockUser, with no button, and no input closes it.

`close()` is CloseMessage. ShowProgress and its slider are not built.

Each call turns `MessagePanel` from 1.5 rad about z (its top-left corner)
to 0 and its alpha from 0 to 1 over its 0.25 s fade, while the wash comes
up over the same 0.25 s. The turn is a slerp and the alpha a straight lerp,
each from where it is. Closing turns it back to 1.5 rad and alpha 0.

The scene is built in node order, which is draw order:

- the two supports;
- the panel backing: PanelBacking_01, (4, 20, 0), under panel8's mask, its
  20-point contour carried into the mesh's x and z;
- Rectangle01, black at 128;
- the outline plate;
- two wires;
- the Body text;
- YES, NO and OK;
- the text frame;
- two clips and a third wire;
- the four arms: Cell_Light/LegSkin outside, FlatSrfc/PodParts inside.

Each node keeps its transform with its scale orientation (`nodeMatrix`,
T · R · SR · S · SR⁻¹). Flat pieces are plates traced from their face
rings. Wires are tubes through their rings' centres. The arms are lofts of
three rings, and the two bent arms are the flat arms' points carried to the
same vertices of the bent meshes.

The text is grey (170, 170, 170) in the Body face, wrapped at the node's
width 13 (`bodyText`) at scale 1.65. The lit button is the shared
GameHilite with GameHilite_01 on the button's planar UVs, its word black at
192 (Material #133). The other button is FlatSurfaces, its word NavType. OK
keeps the file's GameHilite and black word.

The input is `messageStep`, retail's `theMessageJoystick`:

- A answers the lit button.
- B on a question lights NO and answers it. B on OK is A. A blocking
  message takes nothing.
- Left and right move between YES and NO and play the scroll beep (the
  `move` cue).

An answer closes the message, and every close asks for the completion beep
(the `complete` cue). `act` returns the answer and the cues, and `point`
lights a button under the pointer (by eye: retail has no pointer).

`web/src/dash/messageDialog.ts` is the page's part: an `alertdialog`,
`aria-modal`, labelled by the words, with an unseen button over each 3D
button where it lands once the swing is done (`targets`). Focus moves to the
lit button on open and follows the highlight, and goes back where it was
on close. Escape is B, the arrows are left and right, Enter or Space is
A, a click is A on that button, and hovering lights it.

On a 720 × 540 picture the text frame spans 221..557 across, as f069's
4:3 picture has it to a pixel, and 127..362 down against retail's
118..368: 0.94 of retail's height
([notes/2026-11-30-message.md](notes/2026-11-30-message.md)).

#### Wait

Wait is retail's `theWaitCursorLayer` (`default.xap`) over
`waitcursor.xip`. Eight segments of a ring, each the same eighth with its
ends cut off-radial so the eight leave gaps, turned 45° on from the last.

The segment is built from its measured outline: an outer edge on radius
21.85 and an inner edge near 3.72, 19.08 deep. The segments keep the
scene's transforms and alternate the solid greens (17, 255, 34),
(18, 193, 10), (10, 117, 28) and (18, 55, 0), flat colours with no light.
They spin at 25 rpm about (0, 0, −1), one turn in 2.4 s, at scale 0.0055
and (0.4, −1.4, 0), from the viewpoint at (0.4247, 0, 6.052), field of view
0.6024. That puts a ring 69 px wide and 80 px tall at (643, 821) on a
1288 × 942 picture, as the retail capture has it
([notes/2026-11-30-wait-cursor.md](notes/2026-11-30-wait-cursor.md)).

### The Games screen

`games.ts`, `filesLayout.ts`, `filesParts.ts`, `filesMaterials.ts`,
`filesMasks.ts`. The
retail Memory files screen (the `theFilesMenu` level of `x_memory3.xap` and
its `Memory_Files2` scene) with a game's things in place of a disk's saved
games. Its level is the retail files level: viewpoint `fileListView`
(position (34.53, 15.29, −212.3), field of view 1.287) and a shell of scale
2.4672 at (34.56, 15.22, −214.2). The scene's content sits in an Inline,
which fades in over two seconds the first time it shows.

`filesLayout.ts` `FILES_SCENE` is the scene as the file lays it out, in world
coordinates (its Inline has no transform): the B and A pods, the arms and
wires, the header plate with its word and line, and the meta panel with four
lines about the selection.

`filesParts.ts` holds the sizes of its meshes,
measured into the part kinds of `parts.ts` (plates, lathes, tubes, shells,
balls, rings, discs and quads).

The grid is drawn as Theseus's reconstruction of `CSavedGameGrid` draws it
(`FILES_GRID`, `FILES_GRID_PARTS`): each piece goes to (x, y, z) in the
grid's space under a frame turned a quarter turn about −x and scaled 0.05942.
A title is its pod (with its picture, and the ring when the title itself is
selected and the list has stopped), its header bar (lit when selected), its
name (grey when selected, green otherwise, at scale 0.06442), and up to
three rows of four icons 0.227 apart.

The list runs down from the scroll:
0.0092 under the header, 0.2455 after the first row, 0.24499 after each
later one and 0.09 between titles. It stops below −1.25, and rows above 0.75
aren't drawn; a view taller than the retail one (`tall`) stretches both
limits about their middle, so the rows reach the window's edges.
Unselected titles draw at half strength, easing as the selection moves.

A title draws in `RenderLoop`'s order: its pod, picture and ring, then its
header bar and name, then its first row and that row's icons. The row
panels are plain FlatSurfacesMemory, with no fade of their own; the disc
row's panel (`firstMURow`) sits where the retail node puts it (translation
2.8, 0.1, 0.18, no scale), its left end beside the pod's ring.

The disc row's header (`MUheader`, `MUhiliteHeader`, mesh
`MEM_L2_sc_panel_header01`) has a leg that drops 3.4 units below its bar
down the pod's right side. It draws after the pod and nothing drawn later
covers it: the first row's panel steps in round it, 0.2 units clear. When
the disc row is selected, the leg shows lit as part of the bar.

A list's thing marked `newLine` starts a new icon row: `lineSlots` pads the
row before it with empty slots, which draw nothing, and the selection
steps over them (`GridSelection`'s `gap`: up and down land on the nearest
thing to the left, right stops at the row's last thing).

`GridSelection` is the grid's selection: `selectTitle` scrolls the new title
to the top over a quarter second and lands on the remembered column (in the
first row going down, the last going up); up, down, left and right are the
retail `selectUp`, `selectDown`, `selectLeft` and `selectRight`. The scroll
eases by `(1 − t) · scroll + t · target` each frame.

The model (`GamesModel`) fills it:

| Retail | Games screen |
|---|---|
| The disk's name, and TOTAL and FREE | GAMES, and the hours played |
| The device row | Halo 2, its pod the box art's top middle: a line of badges (open an ISO or play, the editor, h2 Uplink), then a line of the cloud's kinds or saves, read only |
| A title | None yet: the model has no lists |
| A saved game | One of the row's things, its icon its kind's glyph (or a save's own picture) |
| The meta panel | The selection's name and lines |

The site's model is `web/src/dash/gamesModel.ts` (`gamesModelFrom`).

The selected title's bar is MemoryHeaderHilite while the title itself is
selected and MemoryHeader once one of its things is, and the meta panel's
lines follow the selection, as the script's `OnSelChange` sets them: with a
thing selected, the list's name, then the thing's name and its lines.

`act(input)` answers `pick` with the list's key (`disc` for the top row) and
the item's, for the caller to act on. `picture(key, texture)` sets the disc's,
a list's or a thing's picture (`list/item`), cropped to `crop` where the
model gives one; without one, its badge word and its kind's glyph
(`GLYPHS`) stand in, on a lit glass. The glyphs are Studio's Lucide icons
for now (`LUCIDE`, the editor's subset in `web/src/dash/fonts`, loaded on
first use, every badge repainted when it arrives); stats, which the subset
lacks, is drawn.

The A and B pods have buttons of the page's over them (`pods()`, their
shells' boxes on the picture), on the main menu (A) and the Games screen
(A and B): the pointer on one holds its EggGlow at `HOVER` (0.45, this
project's own, as the retail has no pointer), and a click is that button. A list with nothing in it shows one `emptySlot`, "None yet", that A
does nothing on.

The files materials (`filesMaterials.ts`) add to the table above:

| Name | Kind | Colours (RGBA) |
|---|---|---|
| FlatSurfacesMemory | falloff | 243,255,107,192 / 30,160,0,128 (also on the rows' plates) |
| MetaFlatSurfaces, SavedGameEgg, GameMenuEgg | falloff | 243,255,107,192 / 20,192,0,0 |
| MemoryHeader | falloff | 60,198,67,122 / 7,104,0,37 |
| Black80 | solid | 0,0,0,204 |
| PanelBacking_01 | backing | 4,20,0,255 under the shape's mask (`MASKS`) |
| DarkenBacking | backing | 4,50,0,255, mask factor 10, at most 0.8 |
| MemoryHeaderHilite | falloff | 199,232,0,240 / 97,114,0,130 |
| TitleIcon, SavedGameIcon | icon | the picture, mask factor 3, at most 1 |

A round mask (DarkenBacking, the icons) is `clamp((1 − d) · factor, 0,
most)`, with `d` the distance from its middle on −1..1.

PanelBacking_01 takes its shape from a mask texture on the mesh's UVs: the
material's alpha times the texture's (`materials.cpp`
`CBackingMatInfo::Setup`). The textures don't ship, so `filesMasks.ts`
`MASKS` carries each one as numbers, keyed by the mesh it lies on:

- the 50% contour, as a polygon in the mesh's own x and z;
- a feather per edge, the width over which the alpha runs from 90% to 10%
  of its peak across that edge;
- the peak.

The shader takes the least distance to an edge, in units of that edge's
feather, signs it by whether the point is inside, and puts it through a
smoothstep spanning the feather / 0.6084, so 10% to 90% falls over the
feather. `maskAlpha` is the same sum for the tests.

The header's
NamePanel_Backing (peak 255) feathers over 1.0 to 1.8 units round most of
its edge and 4.2 to 5.6 down its open end. The meta panel's
MemMetaBacking2 is flat at 238 over the panel and fades only at a notch at
its bottom right. The measurement is in
[notes/2026-11-30-games-backing-masks.md](notes/2026-11-30-games-backing-masks.md).
The screen's data words
(the TOTAL line, the meta panel's lines and the grid's names) are Body Text
nodes at `BODY_CAP`.

### The frame

`createXdash` draws straight to its canvas: an 8-bit, multisampled context
with no depth or stencil buffer, as nothing writes depth. Against the
captures the colours land as the shaders write them, so there is no
display pass.

The pixel ratio starts at the device's, at most 2 (`RATIO`). It steps down by 0.25, to no lower than 1, when over a quarter of 60 frames
take longer than 18 ms. That covers a big screen or a slow GPU. It doesn't
step back up in the same session.

### Into and out of the TV

The room's TV shows this replica, and the site's page takes over from it
through the glass ([web-room-tv.md](../../apps/h2-web/web-room-tv.md),
"The aspect's morph"). A new context and its shaders take most of a
second, which would freeze the picture at the handover, so the room makes
the site's replica ahead (`web/src/dash/xdashReady.ts`): `prepareXdash`, in
idle time once the room is ready, on a canvas of its own not yet in the
page, with the remembered disc's cover already in its orb, then `warm()`.
`XdashMenu.tsx` takes it (`takeXdash`) in place of making one, puts its
canvas in the page and draws the first frame at once, not on the next
animation frame, since the view transition holds animation frames until
it is drawn (`dashShown`). Coming from the TV (`fromTv`), the menu starts
as the TV left it, turned to the item with no attract; for GAMES it flies
on to the Games screen `FLY_AFTER` (0.35) seconds after the picture has
taken over. A replica the room made and nobody takes is let go 5 s after
the room goes (`releaseXdash`).

## Interfaces

`createXdash(canvas)` returns:

- `render(seconds)`: draws a frame at the clock;
- `resize(w, h)`;
- `move(±1)`: up or down the menu; false at either end or during the
  attract;
- `bars()` and `orb()`: where the items' bars and the orb land on the
  picture, as boxes from 0 to 1, for the page to lay its own pieces over;
- `press()`: the A button;
- `orbArt(picture)`: a game's picture held in the orb's glass in the X's
  place, seen through the green and fading in over half a second; null
  fades it back to the X;
- `attract()`: the fly-in;
- `goTo(screen)` and `onArrive`: the move between the main menu and the
  Games screen;
- `games()`: the Games screen (`setModel`, `picture`, `act`, `point`,
  `targets`);
- `layers`: the overlays (`get("message")`, `get("wait")`, `show(now)`,
  `hide(now)`, `owner`);
- `message`: the message overlay (`tell`, `ask`, `block`, `close`, `act`,
  `point`, `targets`, `selected`, `onChange`);
- `canvas`: the canvas it draws to;
- `warm()`: compiles every level's shaders ahead, and, on a canvas not
  yet in the page, draws a frame with them, so their first use costs
  nothing later;
- `dispose()`.

The dev page `web/xdash.html` (not built) takes:

- `?w=&h=` for its size;
- `?ref=<file in public/_ref/>&split=` to lay a capture over the left part
  of the frame;
- `?attract=1` to fly the menu in;
- `?art=<url>` to hold a picture in the orb;
- `?overlay=wait` to show the wait cursor's layer, and W to show or hide
  it;
- the arrow keys to move, Enter or A to press.

### Sound

`web/src/dash/dashSound.ts`, the site's only: a falling blip for a move, two
notes a fifth apart for A, a falling note for B, a short high note as a
message closes (retail's Completion Beep, by ear), the keyboard's two
keystrokes (`stroke1` a light tick as the highlight moves, `stroke2` a
firmer click as a key is pressed, after Global Keyboard Stroke 1 and 2, by
ear), two low notes for a refused key (`error`, after Global Error Message
B, by ear), and a band of noise that
sweeps up and back with a low swell while the camera flies between screens
(`DASH_SOUND`). All made with Web Audio; no retail sound ships. The room's
mute (`h2r-room-sound`) mutes them, and they start with the visitor's first
- `?overlay=keyboard` to show the keyboard: by default the scene file's
  NAME SOUNDTRACK and "My Mix", or `&title=`, `&text=` and `&max=`. K shows
  it; while shown, the arrows, Enter (A), Escape (B), Tab (X), Backspace
  (LB), Space (RB), Shift (L3), `[` and `]` (LT and RT) and End (Start)
  drive it;
- `?overlay=message` to show the message: by default f069's BlockUser, or
  `&kind=tell|ask`, `&text=` and `&default=yes|no`. M shows or hides it,
  and `messageDialog.ts` lays its buttons over the canvas;
key, click or touch. The room's TV has its own (`crtAudio.ts`).

## Rules and limits

- No original file ships: not a mesh, texture, font or sound. Numbers only.
- Three values are set by eye against the captures, each commented where it
  is set:
  - the wall's tile counts;
  - the harness sphere's alpha;
  - the heading's baseline drop, and the hyphen's and the digit 1's
    shapes in the heading face (no capture shows them).
- The camera's flight eases out where the retail's keeps a constant rate.
- The keyboard has no Japanese grid, no USB-keyboard path (TIDactivate:
  slice 7's hidden input stands for it) and no fade at the end of the edit
  line. Its pointer highlight is by eye.
- The layer's wash lerps in a straight line: Theseus names the lerper but
  not its curve, and the transform lerps are straight.
- The Games screen's game picker (the retail device picker, for more than
  one game), its per-list screens, sign-in, Settings and the Theseus-only
  cell orb are not built. Game variants, map variants and theater films
  have no source yet.

## Evidence

- The retail engine's transform, draw state and projection rules come from
- The message has no progress bar (ShowProgress), and panel8's one-texel
  bottom rule is not drawn. Its Body words are in the data face, narrower
  than retail's, so a line holds more before it wraps.
  Theseus's `SceneGroups.md`, and the material colours from its
  `materials_retail.inl` ([THIRD_PARTIES.md](../../../THIRD_PARTIES.md)).
- The selection and the attract come from the retail `default.xap`
  (`Update4ButtonMainMenu`, `MainMenuAttract`, the main menu's `onLoad`).
- The Games screen's layout comes from the retail `x_memory3.xap` and the
  `Memory_Files2` scene, and its grid from Theseus's `SavedGameGrid.md` and
  `savegame_grid.cpp`.
