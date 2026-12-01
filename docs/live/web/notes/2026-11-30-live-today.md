# xdash: Live Today measured

Evidence for [xdash.md](../xdash.md), "The ACCOUNT screen" and "The parts".
Nothing here states what the code does today; the design page does.

## 2026-11-30: the scene

Measured at commit 4d6135012 from the owner's `livetoday.xip` (the 5960
dashboard's, from the xdash reference set; not in the repo) and its
`default.xap` and `LiveToday.xap`.

- The level: `theLiveTodayViewpoint` fov 0.622, orientation (−0.01971,
  −0.9998, 0.001194, −0.1211), position (102.5, 3.965, −215.8)
  (`LiveToday.xap:334-340`); the shell scale 12.1811 at (100.6, 5.085,
  −223.1), `theLiveTodayWaver` rpm 0.75.
- The menu: `UpdateLiveTodayMenuHilite` (`LiveToday.xap:31-63`) pairs
  text_menu_01..04 with Highlight_06, _05, _07, _08, lit bars taking the
  `highlight` texture and `HilightedType`, the rest `button` and
  `OrangeNavType` (249, 152, 25, 178).
- The Text nodes' justification (`default.xap`): A and B middle, SELECT
  end, BACK begin, the gamertag and date end, the message begin with width
  10.5 and height 8.5.
- The materials (`materials_retail.inl`, the 5960 rows): dark green panels
  solid 9, 41, 0; dark green panels falloff side 0, 0, 0, 0, front 5, 35, 5,
  255; grill grey side 32, 32, 32, 0, front 64, 64, 64, 255; grey side 71,
  83, 69, 0, front 86, 100, 82, 255; button, highlight, LiveChrome, footer
  and live header MK_MODULATE; orangeEggGlow solid 254, 255, 188 (textured
  Pulse1 in 5960, untraced).

Against the data render (the reference set's `rast.py` through the
viewpoint, 1288 × 942), ours at 3 s on `xdash.html?screen=account` lands
the panel, bars, words, icons, pods and chrome on the same pixels. Two
gaps stand: the logo pocket's top edge follows the texture's fill curve,
ragged over x 250-400 on screen, and the unlit bars' far ends show a
lighter end column where retail curls.

## 2026-11-30: the meshes measured

Measured at commit 4d6135012 on `livetoday.xip`'s meshes in their own
coordinates, with the reference set's `mesh.py` (bounds, vertices, UVs) and
`trace.py` (the outline of the faces facing along y, simplified, with holes
and a linear UV fit). Reproduce an outline with
`python3 -I trace.py livetoday.xip <name>-FACES.xm 0.02`.

The other measures were scripts in the session's scratch folder, not
committed as they read retail files: `level.py` (an outline at one height),
`rim3.py` (each vertex height's inset against the bottom loop), `edge.py`
(cross-sections), and one each for the header, grills, tubes, balls,
cylinder, UVs and icons. Every number is in `web/src/xdash/liveParts.ts`.

- Flat panels: outlines from trace.py at tol 0.02 (mainpanel 26 pts, Line06 30, Line07 21,
  Line05 34). top_panel (29) and footer (29) are traced at height 0.045, where their edge is
  widest (level.py, tol 0.02).
- Edge profiles, (inset, height), each the same all round to 0.003 (rim3.py):
  - mainpanel, Line06: (0,0) (0,0.05) (0.02,0.08) (0.05,0.1).
  - Line07: (0,0) (0,0.06) (0.02,0.1) (0.05,0.13).
  - Line05: every one of its 18 heights has 92 vertices at one inset (±0.002). Wall to 0.107,
    crest 0.14 at 0.04 in, inner slope to a floor at y 0.04, 0.24 in.
  - top_panel and footer: a quarter round about 0.19 across and 0.175 high above a wall from
    0.034 to 0.056; cross-sections at top_panel x −2.988 and footer x 0 and its right end agree
    to 0.002.
  - Highlight bars: round all over, 0.085 in at top and bottom, straight from 0.084 to 0.102.
- mainpanel top: a region (x ≈ 0.6 to the right edge, z −0.378 to 1.03) slopes from 0.1 to 0.05,
  −0.0355 per unit z. Not modelled.
- Footer cups: bowls 0.2 round from 0.22 down to 0.042 at the centre (a sphere of r ≈ 0.201
  centred at y ≈ 0.243), centres (−2.798, 0.057) and (3.418, −0.044).
- Header: every vertex lies on a quarter circle about y = 0, z = 0.396 to 0.001; 40 columns of 24
  vertices, 4.1° apart; radius 1.037 at x −2.614, 0.325 at 0.345, 0.521 at 2.628, 0 at both ends.
- UVs, least-squares lines in x and in z:
  - header: u = 0.1275x + 0.512, v = 0.95187z + 0.61056 (0.0001; y plays no part).
  - footer: u 0..1 over x −3.854..4.172, v = 0.92146z + 0.56094 (0.0001).
  - Line07: u 0..1 over x −1.318..2.753, v = 0.21431z + 0.27093 (0.0001).
  - bars: u 0..1 from x −1.917 to the far end, v ≈ 0.5 + 2.83z (0.005; Highlight_06 0.03).
  - gamepic: u 1 → 0 over x −2.647 → 1.328, v = 0.03807 − 0.25652z.
- Grills: one connected mesh each, 68 stations evenly spaced along a bend in the x, y plane
  (top 0.0577 apart, 3.862 long; lower 0.0571, 3.8235; each spacing within 0.0003). Each station
  is a flat annulus from r 0.0717 to 0.1217 (19 vertices round), and the spans between them
  alternate core and rib (34 cores including both ends, 33 ribs), ends closed. A Catmull-Rom
  curve through 7 of the station centres passes within 0.0035 (top) and 0.0016 (lower) of all 68.
  Built: 5130 triangles against the retail 5092.
- Tubes: ring centres are the vertices less r along their normals, clustered.
  - tube_01: 64 rings of 16 vertices, r 0.117 to 0.119, length 20.4.
  - tube_02: r 0.059 to 0.061, length 23.2; its start bends through 90° into +z, ending at
    (−7.38, 1.04, 1.545).
  - Both simplified to within 0.02.
- Pods: sphere fit over 482 vertices: centre (−4.487, 27.745, −7.727), r 0.9565 (inner) and
  1.0485 (outer), each vertex within 0.004; 01 and 02 are the same mesh.
- Cylinder02: r 0.015, y 0 to 6.141, 18 sides.
- Icons (y 0..0.025, square edges):
  - Icon_01 and Icon_03: a ring, r 0.243 to 0.275.
  - Icon_01: an envelope body (5 pts) and flap (3 pts) as islands; top-face area 0.1200 against
    0.1212 for the three pieces.
  - Icon_03: the person triangle and a head of r 0.054 at (0.026, −0.122).
  - Shape10 (head, r 0.0538 at 0.0257, −0.1219) and Shape11 (the same triangle) make the person
    without the ring.
- gamepic: a two-sided card with no thickness, 3.975 × 3.898.


## 2026-11-30: the Live Today textures measured

Measured at commit 4d6135012 with the reference set's `tools/xpr.py` decoder
on the five textures of `livetoday.xip` (button, highlight, LiveChrome,
footer, Live_header; none is in the repo), and `tools/mesh.py` on its meshes
for the UV cover (each texel whose centre a UV triangle covers; Highlight_06-08
for button, Highlight_05 for highlight, Line07, footer, header). Errors are
over covered texels, all channels, painted value rounded.

| texture | size | alpha | meshes | covered |
|---|---|---|---|---|
| button | 256 × 32 DXT1 | 255 | Highlight_06, _07, _08 | 8166 of 8192 |
| highlight | 256 × 32 DXT1 | 255 | Highlight_05 | 8166 of 8192 |
| LiveChrome | 256 × 256 DXT3 | 255 | Line07 | 39192 of 65536 |
| footer | 512 × 64 DXT1 | 255 | footer | 21473 of 32768 |
| Live_header | 1024 × 128 DXT1 | 255 | header | 72555 of 131072 |

All are drawn MK_MODULATE (`materials.cpp:742-761`): RGB from the texture,
alpha the pulse. ADDRESSV is WRAP there and ADDRESSU is never set (the
Direct3D default, WRAP). No other xip uses these five.

### button
Body outline (texel centres): below y = 15.3, right of x + y = 26.5, left of
x − 2y = 213, x 3.5 to 251.5, blended over 1.2 texels. Gloss and body each a
row profile plus a column offset at 15 knots (least squares over columns
4-251). Blue matches red within 2 levels on the profiles. Columns 0-3 and
252-255 flat (means over rows 1-30): 30,76,27; 13,56,11; 16,59,15;
28,71,25 | 18,49,16; 9,39,9; 8,41,8; 13,51,9.

| region (columns, rows) | measured | painted |
|---|---|---|
| gloss (128-224, 4-9) | 63.2,96.4,63.1 | 61.8,95.2,61.8 |
| gloss top (32-224, 2-3) | 68.7,93.8,68.3 | 67.8,92.8,67.8 |
| body (32-224, 17-27) | 9.1,55.8,8.6 | 9.1,55.8,9.1 |
| far-end body (246-250, 18-27) | 4.5,36.9,4.5 | 3.9,36.6,3.9 |
| row 0 (32-224) | 16,47.2,16 | 15.9,47.2,15.9 |
| left gloss below the chamfer (4-6, 17-21) | 38.5,73.7,38.5 | 28.1,65.5,28.1 |

Covered: 3.06 RMS, 90% within 4, worst 49 (column 252, the rim).

### highlight
Per channel: row profile × column gain (rank-one least squares, columns
4-255; gain 1 at column 128, falling to about 0.5 at column 4 and 0.45-0.48
at 255). Columns 0-3 flat: 38,76,24; 63,51,16; 66,51,18; 65,60,23.

| region | measured | painted |
|---|---|---|
| rows 16-18 (32-224) | 223.9,176,67.8 | 223.2,175.1,66.9 |
| rows 8-11 | 187.4,153,81.5 | 188.4,153.6,82.1 |
| row 0 | 103.3,77.3,40.8 | 103.6,77.7,40.9 |
| row 31 | 123,80,24 | 122.6,80.2,23.7 |
| left end (4-8, 8-20) | 122.5,92.1,47.4 | 122,93.2,46.2 |
| right end (246-251, 8-20) | 175.8,128,58.8 | 170.9,128.1,60.6 |

Covered: 4.53 RMS, 90% within 7, worst 50 (column 255, row 28).

### LiveChrome
Neutral grey: red − green 0.96, blue − green 1.89 (means over covered
texels). Green: a 9 × 9 mesh, bilinear, nodes 255/8 apart, least squares over
covered unsaturated texels with a second-difference smoothness term (weight
5), plus a Gaussian at (68, 70), sigma (26, 54), peak 204 (grid search over
centre and sigmas, the mesh refitted at each; clipped at 255). The highlight
region (56-80, 40-70) is 255 in both. Mesh sizes: 5 × 5 gave 9.6 RMS, 9 × 9
unsmoothed 6.0, 9 × 9 smoothed 6.4.

| region | measured | painted |
|---|---|---|
| lower left (32-96, 176-208) | 82.9,83.2,84.8 | 84.2,83.2,85.2 |
| upper right (160-208, 16-48) | 111.7,109.6,110.8 | 107.9,106.9,108.9 |
| dark band (96-160, 128-144) | 73.4,74.5,73.6 | 79.8,78.8,80.8 |

Covered: 6.86 RMS, 90% within 12, worst 27. Whole texture 31.8 (the
uncovered bright corner, bottom right, is dropped).

### footer
Curves read off the blue channel (green is about 5 blue, the blade 13-74):
U the upper band's top, C the crease, B the bottom edge, knots every 8-32
columns; the dark rim is the 6 rows above U (measured 5-7). Cubic Hermite,
central-difference tangents. Each band a(x) + b(x)(t − 0.5), red = blue, 20
knots, least squares with a smoothness term (weight 60; unsmoothed 4.4
RMS).

| region | measured | painted |
|---|---|---|
| green below (150-350, 55-63) | 8.2,65,5.4 | 7,64,7 |
| upper band (400-440, 6-24) | 57.5,66.8,57.3 | 57.4,66.2,57.4 |
| upper band (160-240, 22-26) | 37.6,55.1,36.4 | 37.5,56.4,37.5 |
| lower band (400-440, 36-48) | 49.2,56.8,48.9 | 46.7,56.7,46.7 |
| lower band (120-200, 38-48) | 17,42.6,15.4 | 15.9,43.7,15.9 |

Covered: 4.61 RMS, 90% within 7, worst 34 (column 0, row 16).

### Live_header
A class per texel (green G ≥ 58 and R < 16; black all < 14; dark green R, B
< 14; light grey G ≥ 38; else mid grey) gives S1 (green ends), S2 (outer
line ends), S3 (inner line starts) and S4 (the dark fill starts), read by
hand every 8-32 columns. The rim is rows 117-127. Bands as the footer's, 15
knots, smoothness weight 100.

The pocket: the fill right of x = 36 and left of x = 135.6 + 2.766 y (least
squares through where the black starts at x 320, 336, ..., 464: rows 63, 71,
81, 86, 91, 100, 104, 108, 110, 113). 23894 texels, x 36-457, rows 28-116;
14674 have every channel ≤ 14, mean 2.39, 3.03, 0.65 (painted 2,3,1). The
rest are the logo and its glow, not reproduced.

| region | measured | painted |
|---|---|---|
| green (500-1000, 10-50) | 8.1,65,5.4 | 7,65,7 |
| pocket under the logo (300-330, 100-112) | 0,2,0 | 2,3,1 |
| fill, right (700-900, 100-112) | 5.9,40.1,5.9 | 5.4,39,5.4 |
| rim (500-1000, 120-123) | 2,35,1.9 | 1.9,32.1,1.9 |
| arch over the pocket (150-200, 8-14) | 39.1,49.8,39.1 | 35,46.9,35 |

Covered with the logo's texels out: 4.18 RMS, 90% within 7, worst 37
(column 40, row 78, the left leg).

Reproduce: the fitting and checking scripts (`dumpraw.py`, `button.py`,
`hilite.py`, `chrome.py 9 5`, `footer2.py 60`, `header.py 100`, with
`bandfit.py` and `fitlib.py`; `evallive.ts` and `regions.ts` under bun) read
the decoded textures from `xpr.py`. They are not committed, as they read
retail files.
