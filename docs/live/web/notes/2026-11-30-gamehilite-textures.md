# xdash: GameHilite's textures measured

Evidence for [engine.md](../xdash/engine.md), "GameHilite". Nothing here states what
the code does today; the design page does.

## 2026-11-30: GameHilite_01, outline and the bar UVs

Measured at commit 1c80a6cd3 with the reference set's `tools/xpr.py`
decoder (DXT1) on `GameHilite_01.xbx` (the main menu's xip) and
`outline.xbx` (`accountselection.xip`, entry 50), and `tools/mesh.py` on
`mainmenu5.xip`. Neither texture's file is in the repo.

### GameHilite_01

512 × 64, opaque (alpha 255 everywhere), blue 0, mean 123,145,0.

| measure | value |
|---|---|
| middle (rows 28-35, columns 64-447) | 95,114,0 |
| green down from row 0 and up from row 62, 0 to 27 rows in (mean over columns 64-447) | 190, 185, 181, 177, 174, 169, 165, 161, 156, 152, 149, 145, 141, 140, 137, 133, 130, 127, 125, 125, 122, 119, 119, 117, 117, 115, 114, 114 |
| row 63, column 0 | darker (160, 161 green): outside the bars' UVs |
| plateau beyond the top-right cut | 177,207,0 (mean of 898 texels), from `x ≥ 479.68 + 0.9677 y`, rows 3 to 33 |
| plateau beyond the bottom-left cut | the same colour, `x < −17.65 + 0.5553 y`, rows 38 to 60 |
| red against green (least squares, every texel) | `r = −2.75 + 0.8688 g`, worst 6 levels (DXT1's 5-bit red) |
| corners not cut (top left, bottom right) | up to 230 green: the glows add |

The painted texture (`hiliteTextures.ts`) takes the edge profile as the glow
of every edge (top, bottom, both ends and both cuts), a column counting as
0.9 rows, the glows combined as a screen `e = a + b − a·b / 110`. The 0.9
and 110 are fitted: a grid search for the least RMS error over the texels
the bars' UVs cover (columns 6-504, rows 2-61). There the painted green is
2.2 levels RMS from the decoded texture, 86% of texels within 2 levels and
98% within 8; the worst, 18 levels, is at the bottom-right corner
(503, 60), where the decoded texture is brighter than the screen gives.

### outline

512 × 64, opaque. Fill 5,34,0 everywhere off the line, beyond the cuts
included.

| measure | value |
|---|---|
| bottom line, rows 56-63 (columns 100-400) | 8,36,0; 8,36,0; 43,79,16; 79,122,32; 80,125,32; 40,72,16; 0,20,0; 0,20,0 |
| right line, columns 504-511 (rows 30-50) | the same profile across |
| top-right cut, line centre | `x = y + 480.5`, rows 1 to 27, core 82,125-129,32 |
| bottom-left cut, line centre | `x = y − 33.5`, rows 37 to 60, core 82,125-133,32 |
| no line | along the top and the left end |

### The main menu bars' UVs

`games_metapanel` (108 triangles, FVF 0x102): `v = 1.3616 + 0.149107 z`
(worst 0.002); `u` is linear between vertices but not overall: 0.0266 a
unit from x 3.142 (u 0.0098) to −13.26 (0.4463), 0.0169 a unit to −43.63
(0.9584), then 0.0266 again to −44.71 (0.9871). `music_metapanel` and
`settings_text_metapanel` share the `u` knots; their `v` lines differ by
under 0.003.

### Against the capture

`xdash.html?w=1477&h=1080&ref=retail-web-mainmenu.png&still=1`, rendered at
0 s (pulse 1, alpha 1), screenshot at device pixel ratio 2, MUSIC selected;
`split=1` for the capture. Pixels down the selected bar at 78% of the
width and along its middle row:

| where | capture | before (shader) | painted texture |
|---|---|---|---|
| middle | 91,115,0 | 95,114,0 | 96,114,0 |
| top edge, first sample | 115,144,0 | 135,159,0 | 126,148,0 |
| bottom edge, last sample | 122,154,0 | 142,167,0 | 131,154,0 |
| far end, top | 168-170,207-209,0 | 176,206,0 (the whole end) | 177,207,0 |
| far end, middle row, 3 px in | 136,166,0 | 176,206,0 | 149,175,0 |

The fill and the edge falloff agree; the light plateau sits at the far
end's top in both. The far end's middle is about 10 levels brighter than
the capture, and the capture's bar has a cut top corner at the far end
that the replica's bar outline (`parts.ts` `bar`) lacks: the outline, not
the texture.

## 2026-11-30: the bar's shape and the far end's brightness

Measured at commit 2e0370bf2 with `tools/mesh.py --verts` on
`mainmenu5.xip`. The three bar meshes have one outline, 14 vertices per
ring in three rings: the back face, the widest ring (0.1 out, 0.25 in
`y`) and the front face. The widest ring:

`(-44.68, z0) (-3.295, -3.352) (-2.083, -3.344) (-1.384, -2.585)
(2.448, -2.59) (3.142, -3.376) (3.142, -7.833) (2.711, -8.35)
(-7.256, -8.354) (-8.031, -8.979) (-12.43, -8.987) (-13.26, -8.179)
(-43.63, -8.238) (-44.71, -7.215)`, with `z0` -3.478 for
`music_metapanel` and -3.409 for the other two.

The mesh's rotation (`0.0025 -0.701 0.7131 -3.149`) sends mesh `z` to world
`-y` and `x` to `-x`, so the cut between the last two points is the far
end's top-right corner on screen. Front minus back is 0.75 everywhere; the
back face fits `y = 0.0371 + 0.00731 x − 0.0016 z` (least squares over its
14 vertices, worst 0.05).

The replica had drawn the bar 1.11 thick, square at the far end, with
notches the mesh lacks, and with GameHilite two-sided. With the measured
outline and thickness alone, the far end still showed a flat band 10 device
pixels wide at green 195-203: the bar's back face and inner end wall, drawn
through the front face, each at the texture's end column. Retail culls them
(`CAppearance::Render`, CULLMODE CCW). With back faces culled, green along
the MUSIC bar's rows from its far edge inward, at 2, 4, 6, 8, 10, 14, 20, 30
and 60 device pixels (`xdash.html?w=1477&h=1080&still=1`, `renderAt(0)`,
device pixel ratio 2; rows paired 10 px apart from the bar's middle):

| row | capture | replica |
|---|---|---|
| upper | 192 187 180 174 169 161 150 137 119 | 193 189 185 181 177 167 155 138 114 |
| middle | 176 172 167 165 159 151 143 131 117 | 182 178 172 169 165 155 145 127 114 |
| lower | 171 166 162 158 155 149 141 129 118 | 173 168 163 160 156 146 134 121 115 |

Two-sided and 1.11 thick, with the measured outline, the same rows held
201-205, 194-196 and 186-187 over the first 10 pixels. The bar still sits 22 CSS pixels lower than the capture's and
ends 6 short; that is placement, not shape.
