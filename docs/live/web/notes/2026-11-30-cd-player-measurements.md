# xdash: the Audio CD player measured

Evidence for [cd-player.md](../xdash/cd-player.md). Nothing here states
what the code does today; the design page does.

## 2026-11-30: music_playedit2.xip in play mode

Measured at commit 74297f3cb, before `cdPlayerParts.ts` and
`cdPlayerLayout.ts`, from the owner's `music_playedit2.xip` and the
retail `default.xbe`'s `music2.xap` (neither in the repo). The tools are
the boot-design kit's, kept outside the repo with the xdash reference kit
(`boot-build/tools`): `cdscene.py` parses the scene into a tree, applies
the play-mode overrides and rasterises it; `cdparts.py` fits each mesh to
one of the engine's part kinds; `same.py` finds meshes that are
vertex-identical to ones already measured; `maskpoly.py` measures a
mask's contour and feathers, as for the Games screen
([2026-11-30-games-backing-masks.md](2026-11-30-games-backing-masks.md)).

### The play-mode scene

`StartMusicPlayer` (`music2.xap:1257-1268`) moves four nodes before the
level shows: back1 to (-47.34, 52.81, -204.3) turned (0, -1, 0, -0.3403),
select1 to (-43.54, 52.74, -204.8) turned (-0.01482, 0.9701, -0.2423,
-0.1439), theMenuArm turned (0, 1, 0, 2), and audio_panel to (-45.55,
55.07, -204.5) turned (1, 0, 0, -0.02618). `UpdateTransportIndicators`
(`music2.xap:1055-1126`) in Play shows `panel_playicon` and
`play_icon_pause` and hides `MU_L3_icon_play`. Play mode hides CD_STACK,
buttons_copy, buttons_edit, the equalizer backing and the More arrows.

Rasterised through musicPlayerViewpoint (fov 1.316, `music2.xap:1136-1142`)
at the capture's 4:3 picture, the scene lies on
`retail-web-music.png` (the owner's capture, not in the repo) across: the
B pod spans x 0.203-0.263 of the width, the A pod 0.712-0.766, the track
list 0.364-0.869, each matching the capture. Down, the pods, the button
row and the panel's bottom lie on it, but the panel's top edge is about 20
px of 736 (3%) under the capture's, and the list's eight lines are 38 px
apart where the capture's are 40. The orientation's angle has to be
negated in the rasteriser to match three.js (`rast.py set_cam`).

The level drawn by the engine (`xdash.html?screen=cd&still=1`, the clock
held at 0 so the camera has no drift) gives the same picture as the
rasteriser, the same 20 px included. Its words sit where the capture's do
inside the panel: measured down from the header's top edge at 1472 px,
the count's baseline is 45 px (capture) and 50 (ours), the title's 110 and
115, the list's top 150 and 150, the first row's baseline 205 and 210.
Turning the panel's 1.5-degree tilt the other way (+0.02618) moves its top
by under 5 px, so the sign of `StartMusicPlayer`'s rotation is not the
cause.

To reproduce: `python3 cdscene.py render out.png 1011 736` (the xip and
xap paths are set at the top of the script), then `python3 overlay.py
out.png retail-web-music.png over.png` (a 50% blend).

### The parts

| Kind | How it is fitted | Pieces |
|---|---|---|
| plate | the union of the mesh's triangles on its flat axes (shapely), simplified by Douglas-Peucker at 0.6% of its size; the third axis its thickness; a mesh in several pieces gives `name_1`, `name_2` | panels, supports, buttons, icons, time displays, arms |
| lathe | the largest radius at each height | arm01_03, the pod socket |
| shell | radius, latitude, and the azimuth range by the widest gap | the three pod shells |
| tube | the vertices run in one spiral: the centroid of each window of 24, every fourth kept, radius 0.05 (the length settles at windows of 24 and more) | MU_L3_tube_01 |
| quad | its four corners | the visualizer quad |

`same.py` finds these identical to measured parts and reuses them:
MU_L3_arm01_01 the crescent, arm01_02 armPin, arm01_05 pin,
podsupport_04 podSupport, MOrbCell OrbCell, MU_back_* and MU_select_* the
files screen's pods.

### The masks and lines

plate2b.xbx (512 x 512 DXT3, peak 255) lies on MU_L3_panel_backing and
MU_L3_Line01: 32-point contours with a feather per edge, in `CD_MASKS`.
tracklist_lines.xbx (512 x 512 DXT3) is clear on eight rows of texels,
centred on rows 58, 114, 170, 226, 281, 337, 393 and 449, 5 texels wide
at half its peak. The track list mesh's v runs with its z: v = 0.07046 -
0.08889 z, a fit to its 20 vertices, worst 0.004.

### Materials

From `materials_retail.inl`: GameEgg falloff (243,255,107,178) to
(30,255,0,0); Cell_Light (191,255,107,51) to (0,255,18,0); PanelBacking_01
(4,20,0,255), _03 (4,20,0,240), _04 (14,46,7,255); GameHilite33
(221,208,120,178); NavType (190,250,94,178); Material #133 (0,0,0,192);
Material #1335 (76,162,0,200, line 68); XBOXgreen (140,201,25,255).
