# xdash: the wait cursor measured

Evidence for [overlays.md](../xdash/overlays.md), "Overlays". Nothing here states what
the code does today; the design page does.

## 2026-11-30: waitcursor.xip and the retail capture

Measured at commit e29297a89 from the owner's `waitcursor.xip` and
`default.xap` (not in the repo), with the xdash reference kit's
`tools/mesh.py waitcursor.xip Tube02 --verts`.

The scene (`waitcursor.xip`'s `default.xap`): a Transform at scale 0.0055
and (0.4, −1.4, 0), a Spinner at 25 rpm about (0, 0, −1), and `Anim_wait`
at scale (1, 1, 0.5952) and (−0.01142, −0.08242, 0.02312) holding
`Tube02` to `Tube08` then `Tube01`. Each Tube has its own rotation and a
translation of 5.77 from the axis at z −9.541.

The eight meshes are one mesh: 104 vertices, 116 triangles, FVF 0x12,
bounds x −15.45..0.5227, y 0..19.08, z −21.85..−2.342. In its xz plane:

| edge | points |
|---|---|
| outer, radius 21.85, 225° to 270° | (−15.45, −15.45), (−12.14, −18.17), (−8.363, −20.19), (−4.263, −21.43), (0, −21.85) |
| inner | (−3.068, −2.342), (−2.069, −3.097), (−1.425, −3.441), (−0.7266, −3.653), (0.5227, −3.874) |

The inner points between the ends sit on radius 3.72; the end points lie
off it, so both end walls are off-radial by about 0.63 and the segments
leave gaps. Carried through each Tube's transform, every segment's
extrusion axis lands on +z, its vertices between radius 9.26 and 27.61 of
the spinner's axis, and the eight outer arcs start 45° apart.

The materials, `materials_retail.inl:82-85`, all MK_SOLID:

| material | colour | Tubes |
|---|---|---|
| solid green 1 | 17, 255, 34, 255 | 02, 06 |
| solid green2 | 18, 193, 10, 255 | 03, 07 |
| solid green 3 | 10, 117, 28, 255 | 04, 08 |
| solid green 4 | 18, 55, 0, 255 | 05, 01 |

The layer, `default.xap:2848-2884`: fade 0.1, transparency 1, viewpoint
fov 0.6024, orientation (0, −1, 0, −0.003534), position (0.4247, 0, 6.052).
`ShowWaitCursor` writes transparency 0.25 (line 2878) and `HideWaitCursor`
1 (line 2883).

## The still against the capture

`spinner-retail.png` (the account design's mocks, 1288 × 942) against the
replica's dev page at the same size, `xdash.html?overlay=wait&still=1`,
rendered at 3 s, both scaled to 1288 × 942. The ring is the pixels with
green above 45, more than 2.2 times red and blue, and 35 over red, in the
box (560..730, 740..910):

| picture | x | y | centre |
|---|---|---|---|
| retail | 609..677 (69) | 782..861 (80) | (643.0, 821.5) |
| ours over the main menu | 609..677 (69) | 782..860 (79) | (643.0, 821.0) |
| ours over the Games screen | 609..677 (69) | 782..861 (80) | (643.0, 821.5) |

The four commonest colours in that box, to 4 levels, are the table's
greens in both: (16, 252, 32), (16, 192, 8), (8, 116, 28), (16, 52, 0).

Reproduce: start the dev server, open the dev page above at 1288 × 942,
call `renderAt(3)` and screenshot; decode with `sips -s format bmp` and
count the pixels as above.
