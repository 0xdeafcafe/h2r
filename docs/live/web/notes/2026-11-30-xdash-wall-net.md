# xdash: the cell wall's net against retail

Evidence for [engine.md](../xdash/engine.md), "The wall". Nothing here
states what the code does today; the design page does.

## 2026-11-30: why the wall read lighter than retail

Measured at commit 82afd839a (before the change) and on the change's
working tree. The captures are in the gitignored `web/public/_ref/` and
`$RUSH_KEEP/.../account-design/ref/`; the retail files under
`$RUSH_KEEP/.../xdash-ref/`.

### The data

- `xips/cellwall.xm`, the net's mesh in default.xap's `shell` (header: 1223
  vertices, FVF 0x20000102, stride 24): radius 0.92, 25 rings 7.5° apart,
  u 0 to 48 round and v 1 to −23 pole to pole, one tile per quad. The
  replica tiled 32 by 16, set by eye.
- `cellwall.xbx` (default.xip, 256 × 256 DXT3): white lines (255, 255,
  255) on clear black, alpha 0 between the lines; mean alpha 0.145 (37.0 of
  255). Edge lines 4 texels each side, inner lines 6 to 7 texels across.
  Over the tile's 5.4 tile widths of line, 0.027 of a tile. The replica
  drew 0.024.
- CInnerWallMatInfo::Setup (Theseus `materials.cpp:600`): stage 0 colour
  and alpha are diffuse (the falloff) times texture, so the net is the
  falloff colour at the falloff alpha times the texture's alpha, as the
  replica draws it.
- Retail's picture is 720 × 480 at aspect 1.5 (Theseus
  `scene_groups.cpp:1450`), with the main menu's vertical field of view
  1.3 (default.xap, theMainMenuViewpoint).

### The fill is retail's; the net is not

Green, 40 × 40 px boxes of wall only: 10th percentile (between the lines)
/ 99th percentile (on a line) / mean. Main menu at 1288 × 942
(`retail-web-mainmenu.png` scaled to it; ours at device pixel ratio 2):

| point (x, y) | retail | before | after |
|---|---|---|---|
| centre (560, 760) | 27 / 50 / 30.3 | 25 / 53 / 29.6 | 25 / 35 / 28.9 |
| mid (300, 840) | 34 / 67 / 39.4 | 33 / 69 / 39.4 | 33 / 47 / 38.6 |
| top (640, 50) | 23 / 39 / 25.3 | 23 / 50 / 26.9 | 23 / 32 / 26.9 |
| left edge (30, 470) | 35 / 69 / 38.2 | 34 / 69 / 36.2 | 34 / 58 / 39.2 |
| corner (30, 30) | 36 / 72 / 42.6 | 36 / 73 / 41.6 | 36 / 56 / 43.5 |
| right edge (1260, 300) | 40 / 81 / 45.7 | 39 / 79 / 47.7 | 39 / 63 / 43.6 |

The account recovery capture (the owner's, from the console, 2560 × 1920)
against our field list (`?screen=accounts&state=fields`) at 1270 × 952; a
different screen on the same wall, so the points compare field and line,
not place:

| point (x, y) | retail | before | after |
|---|---|---|---|
| top left (40, 40) | 31 / 48 / 32.8 | 32 / 65 / 34.4 | 32 / 53 / 38.5 |
| left (40, 600) | 28 / 44 / 30.8 | 32 / 65 / 41.3 | 32 / 53 / 37.7 |
| bottom left (60, 900) | 34 / 51 / 37.2 | 33 / 68 / 37.6 | 33 / 54 / 39.2 |
| bottom centre (640, 920) | 31 / 44 / 32.9 | 24 / 50 / 27.5 | 24 / 34 / 27.4 |
| left mid (150, 700) | 24 / 40 / 28.2 | 30 / 62 / 31.8 | 30 / 46 / 33.8 |

Between the lines the replica is within 2 levels of the main menu capture
and within the spread of the console capture, darkest in the middle and
lighter to the edges, so the clear colour, blending order, falloff and
colour space are not the cause: the canvas gets the shader's values
unconverted, as retail's frame buffer does. What differs is the net:

- **Tile count.** Line crossings along six wall-only rows of the main
  menu capture: 22, 21, 24, 19, 20, 18 (124). The replica, lines drawn
  crisp, at 32 tiles: 80; 40: 103; 44: 119; 48: 127. The capture agrees
  with the mesh's 48. At 32 the cells were 1.5 times too big and the lines,
  a share of the tile, 1.5 times too wide.
- **Line strength.** Across a line in the console capture (row 1800 of
  2560 × 1920) the field is 34 and the line peaks at 49 to 51, about 5 px
  wide at half height: 1.2 retail lines wide at half the full line's
  strength. The replica drew a full-strength line (field 33, peak 65 to 66,
  flat-topped). At retail's 480 lines a tile on the main menu is about 24
  px and its lines about 0.6 px, so the texture's filtering spreads them
  over a pixel at about half strength. The main menu capture is a sharp
  high-resolution render, so its lines are crisper than the console's.

With 48 by 24 tiles, lines 0.027 of the tile, and each line box-filtered
over a retail pixel's footprint, the line peaks over the field fall from
2.0 times to 1.4 to 1.7, against the console capture's 1.4 to 1.6, while
the field and the means stay where they were.

Not resolved: the Games screen's `Inner_cell-FACES.xm` is not among the
reference files, so its wall keeps 32 by 16 by eye; the retail video's
Memory frames (`video/f071-35.0s.jpg`) show cells finer than that. The
tile's handedness against the mesh's UVs (retail's v runs down) is not
checked.

Reproduce: `xdash.html?w=1288&h=942&still=1` and
`xdash.html?w=1270&h=952&still=1&screen=accounts&state=fields`; in the page,
`renderAt(3)` and copy `#c` to a 2D canvas in the same task, then take the
percentiles of the green channel over each box. For the crossings, count
local maxima at least 4 levels over their neighbours two pixels away,
along rows 30, 70 and 110 (x 750 to 1288) and 840, 880 and 920 (x 0 to
450), with the net's `retail` uniform held at 1 and `tiles` set in turn.
