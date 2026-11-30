# xdash: the Settings screen measured

Evidence for [xdash.md](../xdash.md), "The Settings screen". Nothing here
states what the code does today; the design page does.

## 2026-11-30: settings3.xip against the capture

Measured at commit e29297a89, from Theseus's `settings3.xip` and the
owner's `x_settings3.xap` (neither in the repo), against the capture
`retail-web-settings.png` (a stock 5960 dashboard, rows Clock, Language,
Audio, Video, Network Settings, Auto Sign-In). The renders are 1288 × 938,
the capture's shape, through `theSettingsViewpoint` with no drift.

### The scene against the capture

The retail meshes, drawn by the replica's engine, against the capture at
50%: the panel, header, brackets, meta tab, pods, wires and pod cluster
coincide. The bars coincide at the bottom; the top bar's lit band is
rows 209-272 on the capture and about 20 px lower on the render, the
gap closing down the panel. The rebuilt level (`settingsParts.ts`) shows
the same gap as the retail meshes, so it is not the rebuild's.

### The text

A threshold box on the green channel, at t = 0. The fit is the factor that
makes the replica's faces match, per Text node:

| Node | Cap × | Width × further | Lift (em) | From |
|---|---|---|---|---|
| S_Home_text_games (title) | 1.27 | 1.18 | 0.41 | cap 58.3 vs 46 px; width 313.8 vs 210 px; baseline ≈ 26 px |
| S_Home_text_01..06 (rows) | 1.10 | 1.29 | 0.15 | N cap 28.5 vs 26 px; "Network Settings" 304.9 vs 215 px; baseline 11 px at 51 px per unit |
| metaPanel | 1.10 | 1.41 | 0 | "12/14/2022 12:19 AM" 334.7 vs 216 px; baseline within 6 px |
| BACK, SELECT | 1 | 1 | 0 | coincide |

51 px per unit at the rows: the bar pitch is 1.427 units (bars 1 and 2,
`default.xap`) over about 73 px. The fitted Body strokes stay heavier than
retail's thin ones.

### The tubes

The traced centrelines first carried radii of 0.12-0.88. The meshes' own
radii, from each ring edge (an edge whose position and normal differences
are parallel, cos > 0.995: radius = |Δp| / |Δn|), are:

| Mesh | Radius (median) | Quartiles | Edges |
|---|---|---|---|
| S_Home_tube_01 | 0.1181 | 0.1164-0.1202 | 2420 |
| S_Home_tube_02 | 0.0597 | 0.0583-0.0616 | 1632 |
| S_Home_tube_03 | 0.1179 | 0.1169-0.1192 | 1241 |
| S_Home_tube_04 | 0.0596 | 0.0587-0.0605 | 1089 |

### Culling

`materials_retail.inl` marks Tubes and TubesFade MATINFO_CULL_NONE and
not FlatSurfaces, FlatSrfc/PodParts, Cell_Light (line 132, PodParts'
colours) or CellEgg/Parts. Drawn two-sided, the arms and the glass ball
read heavier than the retail meshes' render; drawn one-sided as the table
says, they match it.

### The panel backing's mask

`settings_home_bgpanel`, 512 × 512 DXT3, peak 238, on
`S_Home_panel_backing` (`default.xap:2160`). Its 50% contour is 32
points; the feather is 11-23 texels (0.3-1.7 units) round most of it and
77 texels (4.8 units) on the lower-left lobe's long side, under the meta
tab.

Reproduce with the xdash reference kit's `tools/maskpoly.py`, its archive
path (`X`) set to `xips-extra/settings3.xip`:

```
python3 -I tools/maskpoly.py settings_home_bgpanel S_Home_panel_backing
```

The stills: `web/xdash.html?screen=settings&ref=retail-web-settings.png&split=0.5`.
