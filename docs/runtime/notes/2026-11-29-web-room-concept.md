# The Xbox room: the concept beside the built room

Evidence for [web-room.md](../web-room.md).

## 2026-11-29: what made the concept cosier

Read at commit `6b8025c7d`, the built room before this comparison. The
concept is a three.js scene path traced with three-gpu-pathtracer
(Poly Haven furniture, CC0), kept outside the repository; its stills were
re-rendered at 1280 by 720, 200 samples, with the site's own cover on the
game case. The built room's frames came from
`bun play/scripts/room-shots.mjs`. Colours below are display values, 0 to
255, read from those frames.

| | Concept | Built room at `6b8025c7d` |
|---|---|---|
| Key light | a table lamp, `#ffb469`, 22 cd, tone mapped with ACES at exposure 1.4; a 12 nit warm panel behind the viewer | the same lamp at 26 W, a 1.6 W fill; the 9 W blue window as strong as either |
| The wall, behind the console and nearer the lamp | orange: 146, 68, 20 and 187, 102, 36 | a dull grey-brown: 82, 56, 46 and 91, 59, 36; the window's blue and plain AgX cancel the lamp |
| Falloff | a bright pool on the right wall, the left third of the frame near black | even; nothing in the frame is dark |
| The TV's light on the room | a faint green on the set's own face and the bench top | a green wash over the bench and the wall, as bright as the room's own light |
| Furniture | a dark walnut cabinet with slatted doors, a grey 1980s set with a dark face | a pale beech bench with black glass doors, a bright silver set |
| Clutter | plant, armchair, floor cushions, boombox, books by the lamp, framed pictures | plant, armchair, shelf of games and a speaker |
| Camera, menu view | 1.8 m from what it looks at, 0.42 m above the bench top, 40 degrees | 2.1 m, 0.5 m above, 38 degrees |
| Lens | f/1.2, the wall behind the console soft | f/2.2 in the stills; a 0.03 aperture and 1.4% widest blur live |
| Grain and edges | the path tracer's own noise; corners dark from the falloff | clean; a light CSS shade |

What was changed, each in the place [web-room.md](../web-room.md) now
describes:

| Change | Where |
|---|---|
| Lamp 110 W and deeper orange, fill 22 W, window 4 W | `LIGHT`, `play/scripts/room.py` |
| Blender's AgX - Punchy look for the stills, repeated on the page | `LIGHT["look"]`, `play/src/roomGrade.ts`, `play/scripts/room_look.py` |
| Warmer walls, darker floor, walnut for the bench, shelf, table and desk, slatted bench doors, a charcoal face on the set, a brown armchair | `materials`, `bench`, `television` |
| Floor cushions, books by the lamp, a beige PC on a desk | `cushions`, `lamp_and_table`, `computer` |
| The TV's light 0.6 of what it was, and yellower | `lightmap.tvBoost`, `STYLE.light` |
| The menu view 1.95 m away and lower, at 40 degrees; the set turned 0.3 rad to face it; half a stop more exposure | `play/src/roomLayout.json` |
| Aperture 0.045, widest blur 1.8%, film grain 3.5%, f/1.6 stills, a deeper warm shade at the edges | `LENS`, `LIGHT["fstop"]`, `.land-shade` |
| `lightmap.range` 4, so the lamp's pool keeps its gradient | `play/src/roomLayout.json` |

After the change the same two places on the wall read 121, 62, 21 and
135, 70, 27 in the live room's menu view. Before the half stop of exposure
was added, one place on the wall read 98, 49, 17 live and 99, 50, 2 in
Blender's frame of the same view.

The page's tone mapping was fitted to Blender's by
`blender -b --python play/scripts/room_look.py`. Six colours, linear in,
display out, Blender's AgX - Punchy against the page's:

| Linear | Blender | Page (`LOOK`, saturation 1.1) |
|---|---|---|
| 0.15, 0.045, 0.004 | 73, 35, 0 | 80, 28, 0 |
| 0.3, 0.1, 0.01 | 111, 63, 0 | 118, 59, 0 |
| 0.05, 0.015, 0.0015 | 29, 7, 0 | 33, 3, 0 |
| 1.0, 0.3, 0.03 | 185, 112, 36 | 189, 116, 46 |
| 0.6, 0.5, 0.4 | 153, 143, 132 | 154, 143, 131 |
| 0.02, 0.1, 0.01 | 15, 56, 0 | 0, 58, 0 |

`room.glb` is 3,526 KB after the change and was 3,715 KB before.
