# xdash: the Games screen's backing masks measured

Evidence for [games.md](../xdash/games.md), "The Games screen". Nothing here
states what the code does today; the design page does.

## 2026-11-30: memory_files2.xip's masks and row panels

Measured at commit b7422415c, before `MASKS`, from the owner's
`memory_files2.xip` (not in the repo). The tools are the xdash reference
kit's: `xpr.py` decodes a texture, `maskshape.py` finds a mask's 50%
contour and simplifies it to 2 texels, and `maskpoly.py` takes each edge's
feather and carries both into the mesh's x and z.

`maskpoly.py` measures each edge's feather along the edge's normal at a
quarter, a half and three quarters of its length, and keeps the median. It
maps UV to x and z barycentrically in the mesh triangle holding the point,
and outside the mesh's UVs by the nearest triangle's map.

Which mask is on which mesh is data: `default.xap:1266-1284` and
`1392-1410`. Both use PanelBacking_01 (4,20,0,255, `materials_retail.inl:152`).

| mask | mesh | size, kind | peak | 50% contour | feather 10%→90% |
|---|---|---|---|---|---|
| NamePanel_Backing | MEM_L2_header_backing (header) | 512 × 128 DXT3 | 255 | 25 points, in `MASKS` | 22-35 texels (1.0-1.8 units) round most of it; 101-141 texels (4.2-5.6 units) down the open end, u 0.58-0.83 |
| MemMetaBacking2 | MEM_L2_meta_backinga (meta panel) | 512 × 512 DXT3 | 238 | 15 points: the texture's edge less a notch at the bottom right | 1-2 texels at the texture's edge (outside the mesh's UVs); 31-111 texels (0.5-1.7 units) at the notch |

The alpha profiles, every 16 texels across, behind the contours:

- **NamePanel_Backing.** Row 64 runs 0 at x 0, 153 at x 16, 238 at x 32,
  then 255 to x 272. It falls through 238 and 204 to 153 at x 416, 85 at
  x 448 and 17 at x 496. The rows' means rise 0, 29, 70, 118, 161, 184, 194
  to 202 mid-height, then fall to 13.
- **MemMetaBacking2.** Row 0 is 204 and rows 32 to 448 are 238, then row
  480 is 119-136. The right column falls 153, 51 at rows 416 to 448.

The rest of the scene's masks, for the screens that use them. Neither is
on the Games screen.

| mask | mesh (node) | peak | 50% contour | feather |
|---|---|---|---|---|
| MemMetaBacking | MEM_L2_meta_backing01 (`copyto_panel`, `default.xap:2901`), MEM_L2_meta_backing (`game_panel`, `:3559`) | 255 | 33 points, centre uv (0.511, 0.536) | 31-97 texels; rows' means 9 at the top, 233 at the peak, 134 at the bottom |
| ModeBacking | MEM_L3_mode_backing (`:3318`) | 255 | 24 points, a rounded box u 0.11-0.88, v 0.09-0.92 | 67-97 texels; mid row 196 |

## The row panels

The row meshes (`MEM_L2_sc_panel_savedgames_00`, `_01`, `_02`,
`MEM_L2_hk_panel_savedgames`) have FVF 0x20000002: a position and a packed
normal, with no colour and no UVs. Their material is FlatSurfacesMemory
(`default.xap:867-912`), a falloff with no texture, so they have no fade of
their own. `firstMURow` is translation (2.8, 0.1, 0.18) with no scale
(`default.xap:867-878`).

## The disc row header's leg

`MEM_L2_sc_panel_header01` spans x −2.362 to 12.12 and z −1.978 to 3.186.
Its bar is at z −1.95 to −0.75. Its leg runs from x −2.05 to −0.41, down to
z 3.16, beside the pod (centre x −4.2, sphere radius 2.5).

`savegame_grid.cpp` `RenderLoop` (5960 at 0x48910) draws a title's pod,
picture and ring first, then the header and name, then the first row. The
first row is 0.0092 lower in the grid, so 0.155 units down in z.

Its panel's
left edge, in the header's frame, is at x −0.721 above z 1.67 and −0.355
below. The leg's right edge is at −0.941 above z 1.04 and −0.555 from 1.47
to 2.73. The panel steps in round the leg, 0.2 units clear, and nothing
drawn after the header covers it.

Reproduce:

```
X=memory_files2.xip
python3 -I tools/masks.py $X NamePanel_Backing.xbx
python3 -I tools/maskpoly.py NamePanel_Backing MEM_L2_header_backing
python3 -I tools/maskpoly.py MemMetaBacking2 MEM_L2_meta_backinga
```
