# xdash: the account List measured

Evidence for [accounts.md](../xdash/accounts.md). Nothing here states what
the code does today; the design page does.

## 2026-11-30: accountselection.xip, passcodeverify.xip and the account capture

Measured on master after commit 47a6f42a8 from the owner's
`accountselection.xip`, `passcodeverify.xip` and `x_AccountSelection.xap`
(not in the repo), with the xdash reference kit's `tools/mesh.py`,
`verts.py`, `outline.py` and `masks.py`.

| Mesh | How measured | Result |
|---|---|---|
| menubutton_01..04 | face ring; UVs at all 12 distinct vertices | one shape, 6 points, y 0..0.2; u = 0.08543 x + 0.7457, v = 0.7925 z + 0.552 |
| panel_header | face ring at y 0 and −0.75 | 11 points; the bounds sit 0.14 outside it (the rounded edge) |
| panel_support_02, _03 | face ring at y 0 and −1.05; holes as the mean radius of their 28 points | 9 and 8 points, two holes each, r 0.257-0.301 |
| arrow_up, arrow_down | face ring | 6 points, zero thickness |
| panel_backing | the one face's 17 vertices | x −3.427..9.193, z −1.588..16.8 |
| panel_select (mask) | 50% contour carried from UV to x, z through the mesh | 24 points, feather 0.70-1.06, peak 255 |
| Icon_live | rings | outer r 0.2749, inner r 0.2438, a triangle and a dot r 0.054 |
| gamepod | median distance from the axis per ring | a 48-side lathe about (0.395, −0.395) |
| pod_shell_01 | the sphere through its outer edge | r 10.15, latitude 43.07, azimuth 180-270 |
| pod_backing | every vertex | radius 10.30, y 0..1 |
| pod_support_01..04, Arm_01..06 | mid-height cross-section, simplified within 0.6% | two support shapes (03 is 01 negated); Arm_04 = Arm_05 |
| tube_01..04 | centroids of the 16-vertex rings | radius 0.118 and 0.06 |
| podsocket_outer, _inner | vertex for vertex | mainmenu5.xip's Main_memory_podsocket_*02 |

### The passcode cluster

`passcodeverify.xip`'s `S_Home_*` meshes, vertex for vertex against the
account ones: videopod, Arm_01..05 and GameModule_140..144 are the account
meshes with x, y and z negated; videopod_backing has y negated;
pod_shell_01 has x and z negated; pod_support_01..04 are unchanged (01/02
and 03/04 swapped); the sockets have y negated. Its tubes take other routes
and need measuring.

### Stills

`web/xdash.html?screen=accounts&accounts=MasterChief,Arbiter` and `/dash/signin`
at 1288 x 942, beside the signed-off mock (`sheet-1-account.webp`) and the
owner's `account-retail.png`:

| Check | Result |
|---|---|
| panel, bars and pod place | within 10-20 px (1-2%) of the mock |
| Body words | about 23% narrower than the capture's (the data face) |
| bracket and support side walls | a little brighter than the capture |
| scrolled list | both arrows shown, the end bar's lit |
