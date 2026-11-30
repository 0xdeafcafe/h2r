# The 3D dashboard

Status: Partly built. The main menu is built; the menus behind it (Memory, Music, Xbox Live, Settings) and the sound are not.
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
projection whose aspect is fixed at 1.5 whatever the canvas's shape
(`ASPECT_WIDE`, 1.875, on a canvas from 1.6 wide per unit high), near
0.1 and far 1000, as the original's is. Its drift turns it at most 1° in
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
not taken from the scene's mesh. A line thinner than a pixel fades to its
mean coverage rather than breaking into speckle.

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
`1 − d`; GameHilite, the selected bar, is a yellow-green gradient (darker
across the middle, lighter at its edges and ends) whose alpha pulses as
`(1 − |sin(t · π/2)|) · 0.25 + 0.75`. `PodHarness` is FlatSrfc/PodParts
at half the side alpha (26), on the orb's harness sphere only
(`Main_memory_pod03`): set by eye against the capture.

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
item about its own y. The selected bar takes GameHilite and the others
FlatSurfaces2sided. The selected word takes HilightedType and the others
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

- **heading**, blocky: each glyph is square strokes on a grid 6 high, with
  a few diagonals;
- **body**, a thin condensed sans with cut corners.

A word is painted into a canvas once and shown on a quad in its Text node's
plane (x right, y up from the baseline), coloured by its material:

- NavType 190,250,94,178;
- HilightedType 3,44,0,255;
- XBoxGreen 139,200,24,255.

`translate` maps the script's keys to their words (XONLINE is "XBOX
LIVE"). The cap heights (`CAP`: 0.54 for heading, 0.74 for body) and the
heading's baseline drop (`DROP`) are set by eye against the capture. The
Text nodes don't give them.

### The frame

`createXdash` draws straight to its canvas: an 8-bit, multisampled context
with no depth or stencil buffer, as nothing writes depth. Against the
captures the colours land as the shaders write them, so there is no
display pass.

The pixel ratio starts at the device's, at most 2 (`RATIO`). It steps down by 0.25, to no lower than 1, when over a quarter of 60 frames
take longer than 18 ms. That covers a big screen or a slow GPU. It doesn't
step back up in the same session.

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
- `dispose()`.

The dev page `web/xdash.html` (not built) takes:

- `?w=&h=` for its size;
- `?ref=<file in public/_ref/>&split=` to lay a capture over the left part
  of the frame;
- `?attract=1` to fly the menu in;
- `?art=<url>` to hold a picture in the orb;
- the arrow keys to move, Enter or A to press.

## Rules and limits

- No original file ships: not a mesh, texture, font or sound. Numbers only.
- Three values are set by eye against the captures, each commented where it
  is set:
  - the wall's tile counts;
  - the harness sphere's alpha;
  - the type's cap heights and baseline drop.
- The menus behind the items, the sounds, the 3- and 5-item layouts and the
  Theseus-only cell orb are not built.

## Evidence

- The retail engine's transform, draw state and projection rules come from
  Theseus's `SceneGroups.md`, and the material colours from its
  `materials_retail.inl` ([THIRD_PARTIES.md](../../../THIRD_PARTIES.md)).
- The selection and the attract come from the retail `default.xap`
  (`Update4ButtonMainMenu`, `MainMenuAttract`, the main menu's `onLoad`).
