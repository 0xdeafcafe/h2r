# The site's Xbox room

Status: Partly built. The room, its TV, the dashboard picture, the sound and the fallback stills are built; the console is a stand-in of the right size until its model is imported ("The console").
Code: `play/src/room.ts` (`startRoom`), `roomState.ts`, `dashboard.ts`, `crt.ts`, `roomPost.ts`, `roomGrade.ts`, `crtAudio.ts`, `roomLayout.json`, `roomCredits.json`; `play/scripts/room.py`, `room_kit.py`, `room_cover.py`, `room_look.py`, `room-pack.mjs`, `room-build.mjs`, `xbox_placeholder.py`, `xbox_import.py`, `room-shots.mjs`. Tests: `play/test/roomState.test.ts`, `roomGrade.test.ts`.
Switch: none. The address takes `?tier=high|medium|low`; a dev server also takes `?room=<phase>`.

| Piece | File | What it is |
|---|---|---|
| The room | `play/public/room/room.glb` | A living room by lamplight around a CRT on a walnut bench, with a beige PC on a desk, its light baked into textures |
| The console | `play/public/room/xbox.glb` | The Xbox, with the tray, eject button, power button, ring and jewel as nodes of their own |
| What the console reflects | `play/public/room/env.webp` | A panorama of the room from the console's place |
| The game case's cover | `play/public/room/cover.webp` | Our drawing of a Halo 2 cover, or the owner's own picture, 540 by 760, for the dashboard's picture orb |
| The picture | `play/src/dashboard.ts` | Our drawing of an Xbox dashboard, 640 by 480, redrawn every frame |
| The tube | `play/src/crt.ts` | The material that shows the picture on the TV's glass |
| The stills | `docs/images/web-room/still-*.webp` | Four rendered frames: the page's first paint and its fallback without WebGL |

The home page of live.forbes.red/halo2/ is a room in the evening, lit by one table
lamp, with an original Xbox on a TV bench. `play/src/Home.tsx` owns the page's state and its controls;
`startRoom` draws that state. The page's menu is the dashboard on the TV,
and a line under the room names the selected row. Every control stays a DOM
button, so the keyboard, a gamepad and a screen reader work the same with or
without the room.

## States

| Phase | The page | Tray | Eject light | Camera | The picture |
|---|---|---|---|---|---|
| `title` | before Start | out | amber | `title`: the whole corner | Home, dimmed: one orb, press start |
| `nodisc` | menu, no disc | out | amber | `menu`: TV and console | Home: an orb each for open a disc image, open a game folder, editor |
| `reading` | reading a disc | shut | green and amber in turn | `menu` | The wait: reading disc, with how far it has got |
| `disc` | a disc is open | shut | green | `menu` | The Games list: Halo 2, Memory, Music, Xbox Live, Settings |
| `boot` | the boot load | shut | green | `boot`: the tube fills the view | The wait: loading, with the boot's progress |

`phaseOf` in `roomState.ts` derives the phase from four of `Home.tsx`'s
signals (started, busy, a disc opened, booting). `Home.tsx` passes it to
`Room.set` with the rows, the selected row, the heading and the progress.
The disc's rows map to the page's actions in `DISC_ROWS`: Halo 2 plays,
Memory opens the tag browser, Music toggles the menu score, Xbox Live opens
live.forbes.red, Settings opens another disc.

| A click on | `title` | `nodisc` | `disc` |
|---|---|---|---|
| the console, the game case | Start | open a disc image | nothing |
| the tray, the eject button | Start | open a disc image | eject: forget the open disc |
| a row on the TV | Start | that row | that row |

`actFor` holds that table. `room.ts` raycasts the pointer against the
console's parts, the case and the screen; a hit on the screen becomes a row
through `rowAtPoint`. The room reports `pick`, `hover` and `act`, and
`Home.tsx` runs the same functions its buttons run.

The camera has three views a shape, in `roomLayout.json`: `views` for a wide
window and `portrait` for one narrower than 4:5. It travels
between them in `ATTENTION.travelTime`, sways by `BOB`, and leans toward
what the pointer is over, pulling focus to it. With reduced motion it cuts
between views, holds still, and draws only when something changes.

## The room

`play/scripts/room.py` models the room in Blender from primitives and
procedural materials. Nothing in it is downloaded: its pictures (the rug,
the poster, the game case's cover) are drawn by the scripts. Its frame is the page's:
+X right, +Y up, +Z toward the viewer, the TV wall at z = 0, in metres.
`roomLayout.json` holds the measurements both sides read: where the TV, the
console and the case stand, the screen's size, the camera views and the
lightmap's scales.

| In the room | Built by |
|---|---|
| The walls, the window and its curtains, the laminate floor, the rug, the poster | `shell` |
| The walnut bench: a DVD player and tapes in its open bay, slatted doors on the other | `bench` |
| The CRT, charcoal with a grey shell | `television` |
| The side table, its lamp and three books | `lamp_and_table` |
| The armchair, and two floor cushions on the rug | `armchair`, `cushions` |
| The plant in the corner | `plant` |
| A late-1990s beige PC on a desk between the plant and the bench: tower, monitor, keyboard, mouse, mug | `computer` |
| The shelf of games and a speaker; three games and the Halo 2 case by the console; a controller's lead | `shelf`, `cases`, `lead` |

## The light

`LIGHT` in `room.py` holds the room's own light, and it is warm on purpose:
the lamp does the work and the corners fall away to dark.

| Light | Where | Colour (linear RGB) | Power |
|---|---|---|---|
| `lamp` | the table lamp right of the bench, a point at its bulb | 1.0, 0.52, 0.22 | 110 W |
| `fill` | a shaded lamp behind the viewer, an 0.8 m panel aimed at the bench | 1.0, 0.6, 0.32 | 22 W |
| `window` | the dusk through the window on the left | 0.36, 0.44, 1.0 | 4 W |

The lampshade and the sky in the window glow too (`shade`, `sky`). The TV's
picture is a small light beside these: `lightmap.tvBoost` scales it, and
`STYLE.light` in `dashboard.ts` gives its colour by phase, a yellow-green.

Blender renders the stills through its AgX view with the look in
`LIGHT["look"]`, AgX - Punchy. three.js has an AgX of its own, a little
brighter than Blender's, and no looks. `roomToneMapping` in `roomGrade.ts`
makes the page's tone mapping from three's AgX with one curve (`LOOK`)
applied to the log-encoded colour before the contrast curve, and a little
saturation after it (`SATURATION`), so a grey comes out as Blender shows it
and a lamplit wall within a few steps of 255. `room_look.py` prints `LOOK`
from Blender; run it again when the look or three's AgX changes. If three's
shader no longer has the two places the curve needs, the room falls back to
plain AgX, and `roomGrade.test.ts` fails. `exposure` in `roomLayout.json`,
in stops, lifts both the page and the stills.

`.land-shade` in `play/src/styles.css` darkens the page's edges over the
room and over the still alike.

The light is baked with Cycles into three atlases (`shell`, `furn`, `case`),
each with two layers:

| Layer | Holds | Stored as | Size |
|---|---|---|---|
| `-a` | the room's own light times surface colour | sRGB of value / `lightmap.range` | 2048, 2048, 1024 |
| `-b` | the light of a white TV screen alone | sRGB of value x `lightmap.tvScale` | 1024, 1024, 256 |

The page draws a surface as `A x range + B x tvLight`. `tvLight` follows the
picture's mean colour, so the TV lights the bench and the wall in the
colour it shows, and goes dark with the set. Matt surfaces use a shader that
does only that sum. Satin and gloss surfaces (the TV's shell, the bench's
doors, the game cases) are `MeshStandardMaterial` with the same sum as
emission and `env.webp` as their reflection. `lightmap.range` is 4, so the wall
beside the lamp keeps its gradient. Every material is tone mapped as "The
light" describes.

`room-pack.mjs` packs the bake: gltfpack for meshopt geometry, then KTX2
textures (UASTC for the `-a` layers, ETC1S for `-b`) written with
`KHR_texture_basisu`. The page loads them with three's `GLTFLoader`,
`MeshoptDecoder` and `KTX2Loader`; `play/vite.config.ts` serves the Basis
transcoder at `/basis/`.

## The console

`xbox.glb` holds the nodes `body`, `tray` (with `disc_seat`), `eject`,
`power`, `ring` and `jewel`, at the 2001 console's size, 324 x 100 x 265 mm,
its base on y = 0 and its front toward +Z. `room.ts` slides `tray` by
`xbox.trayTravel`, sets the disc on `disc_seat`, and lights `ring` and
`jewel`.

| Script | Makes |
|---|---|
| `xbox_placeholder.py` | a stand-in modelled from primitives, the console the site ships until a model is imported |
| `xbox_import.py` | the same nodes from a downloaded model |

`xbox_import.py` joins the download, stands it at the console's size, cuts
the parts out by the regions in `xbox_parts.json`, decimates to
`--tris` (60,000), adds the drawer behind the tray, and writes `xbox.glb`
with a preview, `xbox-parts.png`, that colours each part. It tries the four
ways a model can stand and keeps the one with most parts found; `--turn`
and `--flip` choose instead. Given `--title`, `--author`, `--licence` and
`--href` it writes the model's credit into `roomCredits.json`, which the
page's footer lists.

## The cover

`room_cover.py` draws the front of the Halo 2 game case: the case's green
band, a ringed planet against a dusk of blue and amber, and the words
HALO 2 in letters built from the strokes in `GLYPHS`. `PALETTE` holds its
colours. It loads no file: no scan of the game's box, no font, no picture
of the game or its characters. `room.py` bakes it into the `case` atlas and
writes it as `cover.webp`, which the dashboard's picture orb shows.
`room.py --cover-only` writes `cover.webp` alone.

The owner can put a picture of their own on the case instead:

```sh
cd play && bun run room:cover PICTURE
```

`room.py --cover PICTURE` (`own_cover`) reads any picture Blender reads,
scales it to cover 540 by 760 and crops it about its middle. That picture is
baked onto the case and written as `cover.webp`, so the dashboard's orb
shows it too. `room:cover` runs the whole rebuild with it ("Rebuilding the
room"). The repository holds no picture for this and downloads none; the
picture is the owner's to supply and to have the right to publish.

## The picture

`createDashboard` draws an Xbox dashboard into a 640 by 480 render target.
The drawing is ours: no dashboard file is used, and no one else's art.
`screenOf` gives each phase one of three screens:

| Screen | Phases | Shows |
|---|---|---|
| `home` | `title`, `nodisc` | each row as a green glass orb hanging on a filament, its name inside in lower case; the chosen orb swells and lights; the phase's heading and note between the badges |
| `list` | `disc` | a bevelled panel with cut corners, a header tab (GAMES), the count of rows, each row a pill and the chosen one lit yellow-green; beside it a glass orb holding the game case's cover; under that a plate with the disc's name and note |
| `wait` | `reading`, `boot` | the orb in the middle over a plate with the progress bar; the orb holds the cover once a disc is open |

Round **a select** and **b back** badges sit in the bottom corners. The
ground is a shader (`GROUND_FRAG`): near-black green with slow tendrils, a
faint web and a swirl. Each orb is one shader (`ORB_FRAG`). The words, the
filaments, the panel, the pills and the badges are one canvas layer, redrawn
when the state changes.

`STYLE` in `dashboard.ts` is the whole look: the colours (`lime`, `green`,
`pale`, the ground's), where home's orbs hang, the panel's box and cuts, the
rows, the picture orb, the plates, the badges and the type sizes. `orbSpot`
places a home orb, `rowBox` a list row and `panelBox` the panel around them;
`rowAtPoint` finds the row under a point on a screen, so the picture and the
pointer agree. `glow` is the picture's light on the room, by phase
(`STYLE.light`).

The orb's picture is always `cover.webp`. The disc report
(`play/src/report.ts`) carries the executable's title name and no title
image, so there is no picture of the visitor's own disc to show.

## The tube

`createTube` builds the screen's material. `CRT` in `crt.ts` holds its
numbers: the bow of the glass, scan lines, the aperture grille (which fades
as the screen gets small in the view), bleed from a blurred copy of the
picture, the corners' vignette, flicker, the line that opens when the set
is switched on (`warmUp`), and the glass's reflection of the room.
`screen.gain` in the layout sets the picture's brightness against the baked
room.

## Depth of field

The `high` tier draws the room to a half-float target with a depth texture,
and `roomPost.ts` blurs it by each pixel's distance from the focus, about 50
taps on a spiral. `LENS` holds the aperture, the widest blur and the film
grain the same pass lays over the tone-mapped frame, strongest in the mid
tones and new each frame (held still with reduced motion). The focus
follows what the pointer is over, or the phase's resting subject (`restOn`).
The stills are rendered at f/1.6 (`LIGHT["fstop"]`).

| Tier | Pixel ratio, at most | Depth of field | The picture redrawn | Chosen for |
|---|---|---|---|---|
| `high` | 2 | yes | every frame | a desktop with float render targets |
| `medium` | 1.5 | no (MSAA instead) | every frame | a touch device, or no float targets |
| `low` | 1 | no | every third frame | 4 cores or fewer, or 4 GB or less |

`pickTier` chooses; `?tier=` overrides. When more than half of 120 frames
take over 24 ms, the room first lowers its pixel ratio, then its tier.

## Sound

`crtAudio.ts` synthesises the set with Web Audio; no sound file is loaded.
`SOUND` holds the levels: a 60 Hz hum with two harmonics, the 15,734 Hz
line whine, hiss, the thump at switch-on, the tray's motor, and a tick for
moving and choosing a row.

The PC on the desk is room tone under the set's hum (`SOUND.pc`), and it
runs whether the set is on or off:

| Part | Made from |
|---|---|
| The case fan | low-passed noise, and a blade tone at 52 Hz with its second harmonic, wandering by 1.6 Hz every 7.3 s |
| The power supply's fan | noise in a band about 2.6 kHz |
| The disk's spindle | two faint tones at 5,400 Hz, 2.7 Hz apart, so the whine beats |
| The disk seeking | every 10 to 40 s, 3 to 9 short clicks of band-passed noise |

All of the room's sound starts with the visitor's first key or
click and stops while the tab is hidden. The footer's **TV sound** button mutes all of it and the choice is kept in
`localStorage` under `h2r-room-sound`. The menu score is separate
([web-play.md](web-play.md), "Menu music").

## The stills

| File | Shows |
|---|---|
| `still-nodisc-wide.webp`, `still-nodisc-tall.webp` | the title view, tray out |
| `still-disc-wide.webp`, `still-disc-tall.webp` | the title view, a disc in |

`room.py --stills` renders them in Cycles from the title views, with the
dashboard's own picture on the screen. `play/src/styles.css` shows one
behind the page (`.land::before`), the tall pair below 4:5, the disc pair
once a disc is open. The canvas fades in over it when the room's first
frame is drawn.

If WebGL is unavailable, or a file fails to load, `startRoom` reports
`failed`. The still stays, the page shows its DOM menu over it, and the
footer says the 3D room is unavailable.

## Rebuilding the room

Blender 4.5 and bun. One command runs every step below, in order, with the
intermediates in `DIR` (the system's temporary folder if not given):

```sh
cd play && bun run room -- --dir DIR
```

`room-build.mjs` finds Blender at `--blender`, `$BLENDER` or
`/Applications/Blender.app`. It builds the console's stand-in unless
`--xbox FILE.glb` names a model, leaves `public/room/xbox.glb` as it is,
and skips the stills, saying so, if `room-shots.mjs` cannot run.
`--no-stills` skips them, `--samples` sets the bake's samples, and
`--cover PICTURE` is `bun run room:cover`.

The steps by hand. The intermediates are large; keep `DIR` outside the
repository.

```sh
blender -b --python play/scripts/xbox_placeholder.py -- --out DIR
blender -b --python play/scripts/room.py -- --out DIR --xbox DIR/xbox.glb --bake --samples 96
bun play/scripts/room-pack.mjs --room DIR --xbox DIR/xbox.glb
blender -b --python play/scripts/room.py -- --out DIR --xbox DIR/xbox.glb \
    --stills --screen-nodisc picture-nodisc.png --screen-disc picture-disc.png
```

- One `--bake` run bakes every atlas. The UV packing differs between runs,
  so the layers and the mesh of one run go together.
- `--look title,menu` writes quick frames for tuning the lights.
- The stills' screen pictures come from the page: `room-shots.mjs` writes
  `picture-<phase>.png`.
- The game case's cover takes no file: `room_cover.py` draws it during the
  bake, and the pack copies `cover.webp` beside the room. With `--cover`,
  give it to both `room.py` runs.
- A bake at 96 samples takes about three minutes on an M-series Mac, and
  the four stills about three more.
- The stills go to `docs/images/web-room/`, the pack to `play/public/room/`.
  `.gitattributes` keeps both in Git LFS.

## Looking at a phase

On a dev server, `?room=title|nodisc|reading|disc|boot` holds the page in
that phase with a stand-in disc (`roomDemo.ts`), and `window.h2rRoom` is the
running `Room`. `bun play/scripts/room-shots.mjs --out DIR` starts a dev
server and captures every phase in headless Chrome, wide and tall, the
dashboard's picture alone, and the fallback with WebGL off. It needs
`puppeteer-core` (`bun add --no-save puppeteer-core`) and a local Chrome.

## Rules and limits

- The room draws state and reports intent. It holds no page state, and no
  action exists only in the room.
- The dashboard is drawn by this project. Dashboard files, fonts and sounds
  from the console are not used.
- The game case's cover is drawn by this project, or is a picture the owner
  supplies with `--cover`. The game's box art, and any picture of its
  characters, is not in the repository, and no script fetches one.
- The footer carries Microsoft's Game Content Usage Rules notice and the
  credits in `roomCredits.json`. A CC BY model is credited there before it
  ships.
- The room pauses while the tab is hidden, and while the report, the scene
  or the lifted game covers it.

## Not verified

- The frame-time rule and the tier choice on a phone or an integrated GPU.
- The sound on Safari and on iOS.
- The PC's sound by ear: its levels are set by arithmetic against the hum's.
- `xbox_import.py` on the chosen model; it has run only on a stand-in.

## Related

- [web-play.md](web-play.md): the page, its screens and the deploy.
- [web-scene.md](web-scene.md): the game's own menu scene, drawn after the boot load.
- [notes/2026-11-29-web-room-concept.md](notes/2026-11-29-web-room-concept.md): the path-traced concept beside the built room, and what was changed to match its feel.
