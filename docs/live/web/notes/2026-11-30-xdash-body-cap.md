# xdash: the Body face's cap height

Evidence for [type.md](../xdash/type.md), "The type". Nothing here states what
the code does today; the design page does.

## 2026-11-30: measured on the retail captures

Measured at commit 81b4cfa58 (before `BODY_CAP`) by row and column
profiles of the text's pixels (a glyph's top row to its baseline row). The
captures are in the gitignored `web/public/_ref/`.

| use | capture | measure | cap, node units |
|---|---|---|---|
| Message text (BlockUser, wrapped) | `video/f069-34.0s.jpg`, 960 × 540 | cap 15 to 16 px, line pitch 27.5 px; a wrap is one line | 0.55 to 0.58 |
| Games meta lines (`metaTextLine1..4`, s 0.0534 / 0.0514, 0.06 apart) | `video/f071-35.0s.jpg`, 960 × 540 | cap 14 to 15 px, pitch 29 px = 0.06 world | 0.54 to 0.60 |
| Games meta line 1, against the replica at `DATA_CAP` 0.7 | the same, split with `xdash.html?screen=games` at 1920 × 1080 | retail 58.5 px, ours 70 px; our pitch 0.953 of retail's | 0.56 |
| Main menu SELECT (`Main_select_text_select`, s [10, 12, 0], stroked body face at `CAP.body` 0.74) | `retail-web-mainmenu.png`, 2026 × 1482, against `xdash.html` at 1477 × 1080 | retail 34 to 35 px (49.6 to 51 px at our size), ours 59.5 to 60.5 px; the pods are the same size | 0.62 |

The f069 text's newline ("accounts..." to "Please wait.") drops the same
27.5 px as its wrap, so a newline is 1.0 line, not TX's 1.5.

At `BODY_CAP` 0.58 the replica's Games meta line 1 measures 58 px against
retail's 58.5 px.

The main menu's SELECT measures 0.62, which differs from the data face's
0.58 by more than the 3% this capture's resolution allows, so the stroked
face keeps its own cap (`CAP.body`, set to the 0.62 measured here).

Reproduce: `xdash.html?w=1920&h=1080&screen=games&ref=video/f071-35.0s.jpg&split=0.5`
and `xdash.html?w=1477&h=1080&ref=retail-web-mainmenu.png&split=0.5`,
screenshot at device pixel ratio 2 after the camera settles, and count the
rows whose red (or, for SELECT, green) channel passes 120 to 170 over each
word.
