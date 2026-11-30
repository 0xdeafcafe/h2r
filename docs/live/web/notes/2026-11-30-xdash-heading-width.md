# xdash: the Heading face's width

Evidence for [type.md](../xdash/type.md), "The type". Nothing here states what
the code does today; the design page does.

## 2026-11-30: measured on four retail captures

Measured at commit 148a638c1, before the face was refitted (`CAP.heading`
0.54, proportional glyphs 0.67 to 0.78 cap wide, M and W 1.17, gap 0.15,
stroke 0.167). The captures are in the gitignored `web/public/_ref/` and
the owner's account captures in the session's keep folder.

### Method

Each word's ink is thresholded at half way between the box's 10th and 99th
luma percentiles. Column runs give each glyph's left and right edge, rows
its cap. The advance is the mean step between glyph starts, which blur
does not move.

Perspective is taken out per capture:

- **Main menu and Games**: the replica's own render of the same text node
  (its xap transform and level viewpoint) at the same picture size. Our
  render's pixels per grid unit give the plane's horizontal scale at that
  word, and our cap's pixels the vertical, so a retail pixel width converts
  to node units, then to retail caps. The main menu's text plane shows
  0.935 of its width to the camera; the Games header 0.96.
- **Create**: the panel plane yawed 9.7° (`account-design` `plane.py`: the
  fitted vanishing point, fov 1.287, the photo's x stretch of 1.336 taken
  out). Widths are in plane units.
- **Account recovery**: no model of its plane; the raw ratios are given.
  Its letters grow 37 to 42 px left to right while the cap stays 40 to
  41 px, so the raw ratios read low on the left.

### Cap height

| capture | retail cap px | ours at 0.54, same scale | retail cap, node units |
|---|---|---|---|
| `retail-web-mainmenu.png`, 2026 × 1482, MEMORY / MUSIC / XBOX LIVE / SETTINGS | 35.7 / 36 / 36.1 / 36.9 | 31.4 / 32.5 / 32.9 / 33.0 | 0.602 (mean) |
| `video/f071-35.0s.jpg`, 960 × 540, the header | 19 | 16.8 | 0.611 |

The select pod's A (a Heading node at scale 15) is 37 × 43 px in retail and
37.5 × 43 px in ours at 0.605.

### Widths, in retail cap heights

| capture | word | width | letter | advance | gap | space, letter to letter |
|---|---|---|---|---|---|---|
| main menu | MEMORY | 6.69 | 0.96 | 1.14 | 0.18 | |
| main menu | MUSIC | 5.70 | 0.97 | | | |
| main menu | XBOX LIVE | 9.97 | 0.97 | | | 0.78 |
| main menu | SETTINGS | 9.11 | 0.96 | | | |
| Games f071 (also f070, f072) | XBOX HARD DISK | 14.2 | 0.93 | 1.14 | 0.22 | 0.74 |
| create (photo) | GAMERTAG | 9.48 | 1.02 | 1.21 | 0.19 | |
| create (photo) | CREATE ACCOUNT? | | 1.0 | 1.18 | | 0.8 |
| account recovery, raw | GAMERTAG | 9.2 | 0.98 | 1.15 to 1.2 | | |
| account recovery, raw | CARDHOLDER NAME | | 0.95 to 1.03 | 1.18 to 1.25 | | 0.74 |

Every capture shows a monospaced face: M, I, S, X and L are one width
(main menu 32 to 34 px each at a 36 px cap). The replica's face was
proportional, so MEMORY (two M's) matched and the rest were 12% to 20%
narrow, and its cap was 11% short.

The stroke on the main menu: stems 6.2 px (0.185 cap), bars 7 to 7.5 px
(0.19 to 0.20 cap, antialiasing included).

### Why the captures differ

They agree to about 4%. The main menu's advance is 1.14 to 1.17 cap
(depending on whether each word's own cap or the mean is used), the
Games header's 1.14 (its 19 px cap on a JPEG frame), the create photo's
1.18 to 1.21.

The create figure rests on the photo's stretch factor and
the fitted vanishing point; a 4% error in either covers the gap. The
main menu's text nodes are uniform (`s` 7 0 7, the 0 flattening the
node's thickness), and no Text node in the main menu or the Games scene
scales x apart from y, so nothing in the data makes one screen's face
wider than another's. The face takes the main menu's numbers, the
sharpest capture.

### The fit

`CAP.heading` 0.605; letter 0.97, stroke 0.19, gap 0.19 (advance 1.16),
space 0.77 letter to letter. Against the captures:

| word | ours | retail |
|---|---|---|
| MEMORY, main menu | 226.8 px | 226 px |
| MUSIC | 188.4 px | 189 px |
| XBOX LIVE | 326.5 px | 327 px |
| SETTINGS | 306.4 px | 306 px |
| main menu cap | 36.6 px | 36.3 px |
| Games header advance (HALO 2 against XBOX HARD DISK) | 20.9 px | 20.67 px |
| Games header cap | 19 px | 19 px |
| GAMERTAG, caps | 9.09 | 9.48 (create photo) |

Ours at 2215 × 1620 scaled by 2026 / 2215. The Games letters are 17.6 px
wide against retail's 16.75; the frame's blur at a 19 px cap.

Reproduce: `xdash.html?w=1477&h=1080` (main menu) and
`xdash.html?w=1920&h=1080&screen=games`. Read the canvas with
`renderAt(12)` (or 20 for Games) then `toDataURL`. Convert it and the
captures to BMP with `sips -s format bmp`.

Run the session's
`heading-width/tools/ink.py <bmp> 0.5 x0,y0,x1,y1` over each word (`--inv`
for MUSIC, dark on its lit bar). For the create photo, run
`account-design/proto-tools/sheet12/cols.py` and `capv.py` on the plane.
