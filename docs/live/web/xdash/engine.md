# The 3D dashboard's engine: camera, wall, materials, parts and levels

Status: Built. The pieces every screen of the [3D dashboard](../xdash.md) draws with.
Code: `web/src/xdash/scene.ts`, `wall.ts`, `falloff.ts`, `materials.ts`, `hiliteTextures.ts`, `parts.ts`, `level.ts`. Tests: `web/test/xdash.test.ts`, `web/test/xdash-wall.test.ts`.
Switch: none.

| Piece | File | Retail counterpart |
|---|---|---|
| [The camera](#the-camera) | `scene.ts` | the main menu's viewpoint |
| [The wall](#the-wall) | `wall.ts` | InnerWall_01, InnerWall_02 |
| [Materials](#materials) | `falloff.ts`, `materials.ts` | `materials_retail.inl` |
| [GameHilite](#gamehilite) | `materials.ts`, `hiliteTextures.ts` | GameHilite, its two textures |
| [The parts](#the-parts) | `parts.ts` | the scene's meshes |
| [Levels](#levels) | `level.ts` | CLevel |

## The camera

`createXdashScene` builds the scene and camera. The camera is the main
menu's viewpoint (position, axis-angle orientation, a vertical field of
view of 1.3 radians) with a projection whose aspect is the original's fixed
1.5 on a canvas from 4:3 to 1.6 wide per unit high (`ASPECT_WIDE`, 1.875,
from 1.6), near 0.1 and far 1000.

A canvas taller than 4:3 keeps the 4:3 view across, stretched as the
original's picture is, and sees more above and below (`lens`: aspect
`1.125 · shape`, and `tan(fov / 2)` times `tall = (4/3) / shape`); the
site's canvas fills the window at any shape. Its drift turns it at most 1° in
yaw, `sin(t/4 · π/2)`, and in pitch, `sin(t/4 · π)`.

## The wall

`wall.ts`. Two spheres round the camera at the shell's transform (scale
150, centre (0, −20, 80)), swaying together about +Y by
`sin(π · t · 0.75/60) · π/8`: a net sphere of radius 0.92 drawn as lines
(one square tile in the InnerWall_01 falloff), and a plain sphere of radius
1 just outside it (InnerWall_02). The tile repeats 48 round and 24 pole to
pole, one tile per quad of the net's mesh (`cellwall.xm`: u 0 to 48, v 1 to
−23 over 25 rings).

Its lines are 0.027 of the tile wide, from the texture's
mean alpha (`cellwall.xbx`, 0.145, over the tile's 5.4 tile widths of line).
The texture is white lines on clear, so a line takes the falloff's colour
and alpha and the space between them shows the plain sphere and the black
behind it. The Games screen's shell keeps 32 by 16, set by eye: its mesh
(`Inner_cell-FACES.xm`) is not among the reference files.

Retail draws a 720 × 480 picture (aspect 1.5), where the net's lines are
under a pixel over most of the wall: the texture's filtering spreads each
over about a pixel at about half strength, so they read thin and muted
against the dark field.

The net draws them the same way at any size: each
pixel takes the share of a retail pixel's footprint the line covers
(`retailPixel`: our pixels per retail line, from the drawn picture's height
and the camera's field of view against the viewpoint's 1.3 radians; never
under one of ours). The room's TV, at 640 × 480, is close to retail's own
size.

Once the tile's lines crowd within a few retail pixels of each other,
the net fades to their mean coverage rather than breaking into speckle.
Measurements: [notes/2026-11-30-xdash-wall-net.md](../notes/2026-11-30-xdash-wall-net.md).

## Materials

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
(`Main_memory_pod03`): set by eye against the capture. The Games screen's
materials are in [games.md](games.md).

## GameHilite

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
one are in [notes/2026-11-30-gamehilite-textures.md](../notes/2026-11-30-gamehilite-textures.md).

The main menu's bars (`games_metapanel`, `music_metapanel`,
`settings_text_metapanel`) take the retail mesh's shape and UVs
(`parts.ts` `bar`, `BAR_LEAN`, `BAR_UV`). The outline is the mesh's widest
ring, 14 points: two tabs at the pod end and the far end's corner cut at
45°, which the scene's turn puts at the top right. The slab is 0.75 thick
and leans 0.0073 a unit along `x`. `u` is piecewise linear in `x` through
the mesh's knots, `v` linear in `z`. The kit's bars (`kit.ts`
`Builder.bar`) span the texture across their extent.

## The parts

`parts.ts`, with each screen's own parts files (`filesParts.ts`,
`liveParts.ts` and the rest). Every shape the scene places is built from a
few kinds:

- a plate: an outline with holes, extruded to a thickness, edges rounded,
  or with a measured edge profile (`edge`, inset against height, moved in
  along each corner's mitre);
- a lathe: a profile turned round an axis;
- a tube: a centreline and a radius;
- a shell: a band of a sphere hollowed by a cylinder;
- a disc;
- ribs: stations evenly spaced along a curve, the spans between them
  alternating a core and a rib (Live Today's grills);
- a sweep: a quarter round about a line, its radius varying along it, with
  its flat wall (Live Today's header band);
- a group: several parts merged into one geometry.

The outlines, profiles and centrelines are measured sizes of the retail
meshes, a few points each. A scene sphere (`sphere:<r>`) takes its radius
from its name. `partGeometry` caches each part and returns null for a key
it doesn't know.

## Levels

`level.ts`. Every screen is a level at its own place in one world, with its
own viewpoint and shell, as the retail engine's CLevel has them.

Going to a level flies the camera to its viewpoint over a second, straight,
and takes the new field of view at once. The retail flies at a constant
rate; this one eases out, `1 − (1 − t)³` (`settle`): a level's shell is a
few units across at the end of a flight hundreds long, so at a constant
rate it grows from a dot to the whole picture in the last few frames.

Over the same second the old level fades out and the new one in, each by
`(end − now) / 0.75` clamped to 0..1, through a `levelAlpha` uniform that
`fadeWithLevel` puts into every material of the level. Input waits for the
arrival. `scene.ts` `goTo` makes the move.

## Related

- [xdash.md](../xdash.md): the overview, the frame, the interfaces and the
  limits.
- [main-menu.md](main-menu.md), [games.md](games.md),
  [overlays.md](overlays.md) and [type.md](type.md) build on these pieces.
