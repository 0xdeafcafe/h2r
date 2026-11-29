# The site's Xbox room

Status: Partly built. The room, its TV, the dashboard picture, the sound and the fallback stills are built; the console is a stand-in of the right size until its model is imported ("The console").
Code: `web/halo2/src/room.ts` (`startRoom`), `roomState.ts`, `roomHover.ts`, `dashboard.ts`, `setonSkin.ts`, `setonLoad.ts`, `crt.ts`, `roomPost.ts`, `roomGrade.ts`, `crtAudio.ts`, `roomLayout.json`, `roomCredits.json`; `web/halo2/scripts/room.py`, `room_kit.py`, `room_art.py`, `room_cover.py`, `room_look.py`, `room-pack.mjs`, `room-build.mjs`, `xbox_placeholder.py`, `xbox_import.py`, `room-shots.mjs`, `seton-plates.mjs`, `seton-plates.ts`. Tests: `web/halo2/test/roomState.test.ts`, `roomGrade.test.ts`.
Switch: none. The address takes `?tier=high|medium|low`; a dev server also takes `?room=<phase>`.

| Piece | File | What it is |
|---|---|---|
| The room | `web/halo2/public/room/room.glb` | A living room by lamplight around a CRT on a walnut bench, with a beige PC on a desk, its light baked into textures |
| The console | `web/halo2/public/room/xbox.glb` | The Xbox, with the tray, eject button, power button, ring and jewel as nodes of their own |
| The console's boot animation | `web/halo2/public/room/xbox-boot.mp4` | The owner's recreated boot animation, the 16:9 original letterboxed to the tube's 640 x 480, played once on the tube as the page loads, its own audio with it |
| The console's sounds | `web/halo2/public/room/sound/` | The owner's recreated sounds: three dashboard ambience beds and the drive's buzz, looped mixed once the console has booted |
| What the console reflects | `web/halo2/public/room/env.webp` | A panorama of the room from the console's place |
| The game case's cover | `web/halo2/public/room/cover.webp` | Our drawing of a Halo 2 cover, or the owner's own picture, 540 by 760, for the dashboard's picture orb |
| The picture | `web/halo2/src/dashboard.ts` | The TV's picture, 640 by 480: the render target, the fades and the picture's light on the room |
| Seton Kim's screens | `web/halo2/src/setonSkin.ts`, `web/halo2/public/room/seton/*.webp` | His dashboard designs, the picture the TV shows |
| The wall art | `web/halo2/scripts/room_art.py` | A framed print of the GitHub mark and a whitewashed plaque over the bench, baked into the room; each is a link |
| The tube | `web/halo2/src/crt.ts` | The material that shows the picture on the TV's glass |
| The stills | `docs/images/web-room/still-*.webp` | Four rendered frames: the page's first paint and its fallback without WebGL |

The home page of live.forbes.red/halo2/ is a room in the evening, lit by one table
lamp, with an original Xbox on a TV bench. `web/halo2/src/Home.tsx` owns the page's state and its controls;
`startRoom` draws that state. The page's menu is the dashboard on the TV,
and a line under the room names the selected row. Every control stays a DOM
button, so the keyboard, a gamepad and a screen reader work the same with or
without the room.

## States

| Phase | The page | Disc | Eject light | Camera | The picture |
|---|---|---|---|---|---|
| `title` | before Start | in its case | amber | `title`: the whole corner | Home, dimmed: one orb, press start |
| `nodisc` | menu, no disc | in its case | amber | `menu`: TV and console | Home: an orb each for open a disc image, open a game folder, editor. The list that asks for a disc, once the pointer is on the TV or the keys move the selection |
| `reading` | reading a disc | on the tray | green and amber in turn | `menu` | The wait: reading disc, with how far it has got |
| `disc` | a disc is open | on the tray | green | `menu` | The Games list: Halo 2, Memory, Music, Xbox Live, Settings |
| `boot` | the boot load | on the tray | green | `boot`: the tube fills the view | The wait: loading, with the boot's progress |

The tray rests shut in every phase and comes out only to take a disc or give
one back ("The pointer").

When the page loads, the console boots on the tube: the set's switch-on
leads (the warming line and the thump), then the boot animation
(`xbox-boot.mp4`) plays once with its own sound, `ANIM.after` behind the
switch-on; when it ends the dashboard takes the picture and the console's
recorded sound starts ("Sound"). If the file cannot be had in `ANIM.patience`
the console comes on anyway, and reduced motion skips the animation
altogether.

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
| the rest of the TV set | Start | open a disc image | the game's row (Halo 2) |
| the lamp | switch the lamp | switch the lamp | switch the lamp |
| the GitHub print | open the repository | open the repository | open the repository |
| the plaque | open the README | open the README | open the README |

Nothing answers a click in `reading` or `boot`. `actFor` holds that table and
`rowFor` the row a pointer on the TV stands for. `room.ts` raycasts the
pointer against the console's parts, the case, the screen and the room's
click targets; a hit on the screen becomes a row through `rowAtPoint`. The
room reports `pick`, `hover` and `act`, and `Home.tsx` runs the same
functions its buttons run. The lamp and both links are also controls in the
footer.

## The pointer

| What | Where | Does |
|---|---|---|
| The glow | `roomHover.ts`, `createGlow`, `HOVER` | A soft green rim with a slow shimmer around whatever a click would answer. `glowSet` names what lights: the thing itself, and the rest of the console where a click there would do the same |
| The label | `roomHover.ts`, `createTip`; `.room-tip` in `styles.css` | A round A or B badge and a few words beside the pointer, in the dashboard's type: "open your disc", "play Halo 2", "view the code on GitHub". `tipFor` writes it; a row's words come from `Row.tip` |
| The tray and the disc | `room.ts`, `stepTray`; `trayPlan` | With no disc in, a pointer on the console or the case (`invites`) brings the tray out and a disc out of the case, hanging part way to the tray (`DISC_HOLD`). When a disc is opened it lands and the tray shuts; when the pointer leaves, both go back. Eject runs the same path backwards |
| The TV | `dashboard.ts`, `choose` | With no disc in, a pointer on the set swaps home for the list that asks for a disc; with one in, it lights the game's row |
| The lamp | `room.ts`, `roomDimmer`; `LAMP` | The switch turns every baked surface's own light down to `LAMP.off` and back. The bake holds one layer for all the room's lights, so the window's dusk dims with it |

The glow is drawn after the frame: the lit meshes alone into a half-size
mask (`GLOW_LAYER`), blurred, and added outside the mask's edge. It does not
test depth, so it shows around a thing that something else stands in front
of. The pointer is on a finger's last touch on a touch screen, so the label
is not shown there.

A selection moved by the keys or a pad puts the label under the TV with the
chosen row's words, and with no disc in shows the list that asks for one.
Moving the pointer hands both back to it. Reduced motion keeps the glow and
the label, holds the tray shut and sets the disc where it would come to rest.

The camera has four views a shape, in `roomLayout.json`: `views` for a wide
window and `portrait` for one narrower than 4:5. It travels
between them in `ATTENTION.travelTime`, sways by `BOB`, and leans toward
what the pointer is over, pulling focus to it.

A click on the console leans it in on the fourth, `console` (`viewOf`,
`restOn`). A click anywhere else stands it back, on the empty room as on a
thing, and so does a click on the console's body once leaned in (its label
says "sit back"; the tray and the eject button keep their acts). A disc
reading or the boot load takes the view back for their own. With reduced
motion it cuts between views, holds still, and draws only when something
changes.

## The room

`web/halo2/scripts/room.py` models the room in Blender from primitives and
procedural materials. Nothing in it is downloaded: its pictures (the rug,
the poster, the game case's cover, the wall art) are drawn by the scripts. Its frame is the page's:
+X right, +Y up, +Z toward the viewer, the TV wall at z = 0, in metres.
`roomLayout.json` holds the measurements both sides read: where the TV, the
console, the case, the lamp and the wall art are, the screen's size, the
camera views and the lightmap's scales.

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
| The GitHub print and the plaque over the bench; the click targets | `room_art.py` ("The wall art") |

## The light

`LIGHT` in `room.py` holds the room's own light, and it is warm on purpose:
the lamp does the work and the corners fall away to dark.

| Light | Where | Colour (linear RGB) | Power |
|---|---|---|---|
| `lamp` | the table lamp right of the bench, a point at its bulb (`lamp.at` and `lamp.bulb` in `roomLayout.json`) | 1.0, 0.52, 0.22 | 110 W |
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

`.land-shade` in `web/halo2/src/styles.css` darkens the page's edges over the
room and over the still alike.

The light is baked with Cycles into four atlases (`shell`, `furn`, `case`,
`art`), each with two layers:

| Layer | Holds | Stored as | Size |
|---|---|---|---|
| `-a` | the room's own light times surface colour | sRGB of value / `lightmap.range` | 2048, 2048, 1024, 1024 |
| `-b` | the light of a white TV screen alone | sRGB of value x `lightmap.tvScale` | 1024, 1024, 256, 256 |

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
`MeshoptDecoder` and `KTX2Loader`; `web/halo2/vite.config.ts` serves the Basis
transcoder at `basis/` under the base path.

## The wall art

`room_art.py` hangs two pieces on the TV wall over the bench, at the places
in `roomLayout.json` (`art`), and bakes them into the `art` atlas.

| Piece | Drawn from | A click opens |
|---|---|---|
| A black-framed print of the GitHub mark, black on white | the mark's outline in `MARK`, filled and rasterised by the script | `https://github.com/0xdeafcafe/h2r` |
| A whitewashed plaque of three boards, in script: "Live · Laugh · Lockout" over "slide your own disc in, we'll do the rest" (`PLAQUE`) | Great Vibes (`web/halo2/scripts/fonts/`, SIL Open Font License 1.1), set by Blender and rasterised into the plaque's picture | the repository's README |

Both are pictures on a flat sheet, so no glyph outline ships in the room's
mesh. GitHub's logo guidelines permit the mark as a link to GitHub.

`room_art.py` (`targets`) also adds the room's click targets: four hulls
named `hit_tv`, `hit_lamp`, `hit_github` and `hit_plaque`, exported with the
room and never rendered. `room.ts` (`adoptHit`) keeps them off the camera's
layer, raycasts them, and draws the glow in their shape. The console's parts
and the game case are their own meshes and need none.

## The console

`xbox.glb` holds the nodes `body`, `tray` (with `disc_seat`), `eject`,
`power`, `ring` and `jewel`, at the 2001 console's size, 324 x 100 x 265 mm,
its base on y = 0 and its front toward +Z. `room.ts` slides `tray` by
`xbox.trayTravel`, sets the disc on `disc_seat`, and lights `ring` and
`jewel`. A click on any of the console's parts leans the camera in on it
(the `console` view; "The pointer"), on top of whatever the click does.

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
cd web && bun run room:cover PICTURE
```

`room.py --cover PICTURE` (`own_cover`) reads any picture Blender reads,
scales it to cover 540 by 760 and crops it about its middle. That picture is
baked onto the case and written as `cover.webp`, so the dashboard's orb
shows it too. `room:cover` runs the whole rebuild with it ("Rebuilding the
room"). The repository holds no picture for this and downloads none; the
picture is the owner's to supply and to have the right to publish. The cover
the site ships is such a picture, the game's box art, and it is what the
disc's face and the orb carry (THIRD_PARTIES.md).

The game disc's printed face is the same cover: `room.ts` (`coverTheDisc`)
centre-crops the square of its middle onto the disc's circle and lays it
over a little of its own light, so it reads in the dim room and leaned in
close. The drawn print (`discLabel`) shows until it loads.

The framed poster left of the TV takes a picture the same way:

```sh
cd web && bun run room:poster PICTURE
```

`room.py --poster PICTURE` (`own_picture`, which `own_cover` also uses)
scales it to cover 512 by 720, crops it about its middle and bakes it into
the poster's frame in place of our drawing; the "H2R" under our drawing is
left off. To set both in one rebuild, pass both flags:
`bun halo2/scripts/room-build.mjs --cover A --poster B` in `web/`. Each run starts from the
drawn defaults, so a run with only one flag puts the other back.

## The picture

`createDashboard` draws the TV's picture into a 640 by 480 render target.
`screenOf` gives each phase one of three screens, and a `Skin` paints them:
something that paints the whole picture on the canvas layer and answers
`rowAt` for it. `room.ts` passes Seton Kim's screens (`loadSeton`; "Seton
Kim's screens"), so those are what the TV shows. The screen stays dark until
the skin's files are in. The phases, the fades, `choose` and the picture's
light on the room (`glow`, by phase in `STYLE.light`) are the dashboard's
whatever paints it.

If the skin's files fail to load, `createDashboard` draws a dashboard of its
own, after his designs and with no dashboard file:

| Screen | Phases | Shows |
|---|---|---|
| `home` | `title`, `nodisc` | each row as a green glass orb hanging on a filament, its name inside in lower case; the chosen orb swells and lights; the phase's heading and note between the badges |
| `list` | `disc`; `nodisc` once `choose` is on | a bevelled panel with cut corners, a header tab (GAMES, or CHOOSE YOUR DISC with no disc in), the count of rows, each row a pill and the chosen one lit yellow-green; beside it a glass orb holding the game case's cover; under that a plate with the disc's name and note, or the chosen row's hint |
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
pointer agree.

The orb's picture is always `cover.webp`, on his screens and on ours. The
disc report (`web/halo2/src/report.ts`) carries the executable's title name and
no title image, so there is no picture of the visitor's own disc to show.

## Seton Kim's screens

`setonSkin.ts` is the `Skin` the site runs: Seton Kim's own dashboard designs
(https://setonkim.com/xboxdashboard), used with his permission ("Credits").
Each screen is one of his 640 by 480 pictures, a plate in
`web/halo2/public/room/seton/`, with our rows, our cover and our words painted on
it.

| Screen | Plate | Painted on it |
|---|---|---|
| `home` | `home.webp`, his home screen | nothing in `title`, where it is dimmed; a slow glow on the games orb in `nodisc` |
| `list`, no disc | `games.webp`, his games list | the page's rows on his bars, our cover in the picture orb, and on the text plate what the visitor is asked for and the chosen row's hint |
| `list`, a disc in | `saved.webp`, his saved game screen | the page's own names for the five rows (Play, Browse tags, ...), our cover in the orb, and the game, its source and its contents on the details plate |
| `wait` | `memory.webp`, his memory screen | what is happening, the disc's name, the read's step and a progress bar on the plate under the console's orb |

His mock-ups hold other people's work that his permission does not cover: a
game character's portrait, other games' names, saved games and scores.
`web/halo2/scripts/seton-plates.mjs` makes the plates from his pictures and paints
those parts out (`seton-plates.ts`, `CLEAN`): empty rows over his, bare glass
where the portrait was, and the plate's own colour over the words. The
plates the page ships hold his design and nothing else. `PLATES` in
`setonSkin.ts` holds where the rows, the orb and the words sit on each
plate. The lists are set in Share Tech Mono
(`web/halo2/public/room/seton/ShareTechMono-Regular.ttf`, SIL Open Font License
1.1).

`loadSeton` in `setonLoad.ts` fetches the four plates, the font and the
cover through `siteUrl`, so on live.forbes.red the plates are blobs like the
room's other files ([web-play.md](web-play.md), "Heavy files"). Every build
has the screens and no switch turns them off. The footer says "Dashboard
design by Seton Kim, used with his permission", linked to his site, and the
credits list him first.

## The tube

`createTube` builds the screen's material. `CRT` in `crt.ts` holds its
numbers: the bow of the glass, scan lines, the aperture grille (which fades
as the screen gets small in the view), bleed from a blurred copy of the
picture, the corners' vignette, flicker, the line that opens when the set
is switched on (`warmUp`), and the glass's reflection of the room.
`screen.gain` in the layout sets the picture's brightness against the baked
room.

The console's boot animation plays once through the tube as the page loads:
`room.ts` swaps the material's `picture` for the video's texture
(`xbox-boot.mp4`, the 16:9 original letterboxed to the 4:3 picture when it
was imported) once the set's switch-on has led by `ANIM.after`, lights the
room with `ANIM.light` while it plays, and gives the tube back to the
dashboard's render target when it ends ("States").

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

`crtAudio.ts` synthesises the set with Web Audio; the console's own sound
("The console's mix" below) is the one thing loaded as files. `SOUND` holds
the levels: a 60 Hz hum with two harmonics, the 15,734 Hz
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

### The console's mix

The console's own sound is the owner's recreated recordings (`SOUND.mix`,
`web/halo2/public/room/sound/`), the one sound the room loads as files: the
dashboard's three ambience beds, looped and played mixed, and the drive's
buzz beneath them. Each file's level in `SOUND.mix.files` is set against
its measured loudness, so the three beds land about equal and the buzz sits
under. The mix starts when the console has booted, at the boot animation's
end, and runs from then on, the console never being switched off.

The mix leans in: from `SOUND.mix.rest` up to `SOUND.mix.focus` over about
half a second while the pointer is on the console (`room.ts` calls `focus`
from `attend`). The boot animation's own audio joins through the room's
master (`play`), so the mute button and the tab's pause hold it too.

The switch-on's thump lands as the picture warms and the animation starts;
a first key or click while the set is still coming on gets it as well
(`room.ts`, `onGesture`), since nothing plays before that first gesture.

All of the room's sound starts with the visitor's first key or
click and stops while the tab is hidden. The footer's **TV sound** button mutes all of it and the choice is kept in
`localStorage` under `h2r-room-sound`. The menu score is separate
([web-play.md](web-play.md), "Menu music").

## The stills

| File | Shows |
|---|---|
| `still-nodisc-wide.webp`, `still-nodisc-tall.webp` | the title view, no disc: the eject light amber |
| `still-disc-wide.webp`, `still-disc-tall.webp` | the title view, a disc in: the eject light green |

`room.py --stills` renders them in Cycles from the title views, with the
dashboard's own picture on the screen. `web/halo2/src/styles.css` shows one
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
cd web && bun run room -- --dir DIR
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
blender -b --python web/halo2/scripts/xbox_placeholder.py -- --out DIR
blender -b --python web/halo2/scripts/room.py -- --out DIR --xbox DIR/xbox.glb --bake --samples 96
bun web/halo2/scripts/room-pack.mjs --room DIR --xbox DIR/xbox.glb
blender -b --python web/halo2/scripts/room.py -- --out DIR --xbox DIR/xbox.glb \
    --stills --screen-nodisc picture-nodisc.png --screen-disc picture-disc.png
```

- One `--bake` run bakes every atlas, the wall art's with them, and exports
  the click targets. The UV packing differs between runs, so the layers and
  the mesh of one run go together.
- `--look title,menu` writes quick frames for tuning the lights.
- The stills' screen pictures come from the page: `room-shots.mjs` writes
  `picture-<phase>.png`.
- The game case's cover takes no file: `room_cover.py` draws it during the
  bake, and the pack copies `cover.webp` beside the room. With `--cover`,
  give it to both `room.py` runs.
- A bake at 96 samples takes about three minutes on an M-series Mac, and
  the four stills about three more.
- The stills go to `docs/images/web-room/`, the pack to `web/halo2/public/room/`.
  `.gitattributes` keeps both in Git LFS.

The plates for Seton Kim's screens are made from four of his pictures,
fetched from his site and not kept in the repository:

```sh
bun web/halo2/scripts/seton-plates.mjs --home HOME.jpg --games GAMES.jpg --saved SAVED.jpg --memory MEMORY.jpg \
    --preview DIR
```

It writes `web/halo2/public/room/seton/<name>.webp` and, with `--preview`, a
finished PNG of each screen. It needs `puppeteer-core` and a local Chrome,
as `room-shots.mjs` does.

## Looking at a phase

On a dev server, `?room=title|nodisc|reading|disc|boot` holds the page in
that phase with a stand-in disc (`roomDemo.ts`), and `window.h2rRoom` is the
running `Room`. `bun web/halo2/scripts/room-shots.mjs --out DIR` starts a dev
server and captures every phase in headless Chrome, wide and tall, the
dashboard's picture alone, the pointer resting on each thing in the room
(`Room.where` says where it is), and the fallback with WebGL off. It needs
`puppeteer-core` (`bun add --no-save puppeteer-core`) and a local Chrome.

## Rules and limits

- The room draws state and reports intent. It holds no page state, and no
  action exists only in the room.
- Dashboard files and fonts from the console are not used. The dashboard is
  Seton Kim's designs under his permission, with our drawing as its
  fallback. The console's own sound and boot animation
  (`public/room/sound/`, `public/room/xbox-boot.mp4`) are the owner's
  recreated recordings, supplied the way `--cover`'s picture is: the
  owner's to supply and to have the right to publish.
- Seton Kim's screens are used non-commercially, with his credit and link
  in the footer, and come out if he asks ("Credits"). Nothing of anyone
  else's that his mock-ups show is shipped: no portrait, no other game's
  name, no film still, no album or track name.
- The game case's cover is whatever the owner last built it as with
  `--cover`: the game's box art at present, shown on the case, the disc's
  face and the dashboard's orb. No script fetches a picture; it is the
  owner's to supply and to have the right to publish. What ships is listed
  in THIRD_PARTIES.md.
- The footer asks for the visitor's own disc or points to the repository to
  download h2r; it shows no credits and no notice. `roomCredits.json`
  remains what the build scripts write a model's credit into, and the record
  of what the room's files contain.
- The room pauses while the tab is hidden, and while the report, the scene
  or the lifted game covers it.

## Credits

`web/halo2/src/roomCredits.json` is the record of what the room's files
contain. The footer shows none of it, asking instead for the visitor's own
disc or pointing at the repository, but the scripts write to it
(`xbox_import.py` adds a model's credit) and it says what ships. The
repo-wide list, including the game's media and the recreated console media,
is [`THIRD_PARTIES.md`](../../THIRD_PARTIES.md).

| What | Whose | Terms |
|---|---|---|
| The Xbox dashboard's design: `setonSkin.ts` shows his screens themselves, and our fallback drawing follows them | Seton Kim, https://setonkim.com/xboxdashboard | His written permission to the project's owner, on these conditions: he is credited with a link to his site; the use is non-commercial; he may review it; he may ask for its removal at any time |
| Michroma, the dashboard's type | Vernon Adams | SIL Open Font License 1.1 |
| Share Tech Mono, the type of the lists on his screens | Carrois Type Design | SIL Open Font License 1.1; `web/halo2/public/room/seton/ShareTechMono-OFL.txt` |
| Great Vibes, the plaque's script | the Great Vibes Pro Project Authors | SIL Open Font License 1.1; `web/halo2/scripts/fonts/GreatVibes-OFL.txt` |
| The GitHub mark, on the print | GitHub | GitHub's logo guidelines (https://github.com/logos): the mark may link to GitHub |

His permission covers his designs. It does not cover the film stills, game
portraits, actors' names and album or track names in his mock-ups, which is
why the plates are cleaned ("Seton Kim's screens").

To honour a request to remove his work:

1. Delete `web/halo2/public/room/seton/`, `web/halo2/src/setonSkin.ts`,
   `web/halo2/src/setonLoad.ts` and the two `seton-plates` scripts
   (`web/halo2/scripts/seton-plates.mjs` and `seton-plates.ts`).
2. In `room.ts`, drop the `loadSeton` import and the third argument to
   `createDashboard`. The TV then shows the dashboard's own drawing.
3. Take the Share Tech Mono row out of `roomCredits.json`. His row there
   stays as long as the fallback drawing follows his designs, unless he asks
   for that to go too.
4. Run `bun run room` so the stills show the new picture, and deploy.

## Not verified

- Seton Kim's review of the screens as built.
- The glow's cost on the `medium` and `low` tiers.
- The frame-time rule and the tier choice on a phone or an integrated GPU.
- The sound on Safari and on iOS.
- The PC's sound by ear: its levels are set by arithmetic against the hum's.
- The console's mix by ear: the beds' levels are set by measured loudness,
  and the lean from `rest` to `focus` by feel.
- `xbox_import.py` on the chosen model; it has run only on a stand-in.

## Related

- [web-play.md](web-play.md): the page, its screens and the deploy.
- [web-scene.md](web-scene.md): the game's own menu scene, drawn after the boot load.
- [notes/2026-11-29-web-room-concept.md](notes/2026-11-29-web-room-concept.md): the path-traced concept beside the built room, and what was changed to match its feel.
