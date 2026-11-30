# The site's Xbox room

Status: Partly built. The room, its TV, the dashboard picture, the sound, the imported console and the fallback stills are built.
Code: `web/src/halo2/room.ts` (`startRoom`), `roomState.ts`, `roomHover.ts`, `bios.ts`, `dashboard.ts`, `crt.ts`, `roomPost.ts`, `roomGrade.ts`, `crtAudio.ts`, `intro.ts`, `introState.ts`, `roomLayout.json`, `roomCredits.json`; `web/scripts/halo2/room.py`, `room_kit.py`, `room_art.py`, `room_cover.py`, `room_look.py`, `room-pack.mjs`, `room-build.mjs`, `xbox_placeholder.py`, `xbox_import.py`, `room-shots.mjs`. Tests: `web/test/halo2/roomState.test.ts`, `roomGrade.test.ts`, `introState.test.ts`, `pageInput.test.ts` (the prompts).
Switch: none. The address takes `?tier=high|medium|low`; a dev server also takes `?room=<phase>`.

| Piece | File | What it is |
|---|---|---|
| The room | `web/public/halo2/room/room.glb` | A living room by lamplight around a CRT on a walnut bench, with a beige PC on a desk, its light baked into textures |
| The console | `web/public/halo2/room/xbox.glb` | The Xbox, from Marsoft's CC BY model through `xbox_import.py`, with the tray, eject button, power button, ring and jewel as nodes of their own |
| The console's boot animation | `web/public/halo2/room/xbox-boot.mp4` | The owner's recreated boot animation, the 16:9 original letterboxed to the tube's 640 x 480, played once on the tube as the page loads, its own audio with it |
| The console's sounds | `web/public/halo2/room/sound/` | The owner's recreated sounds: three dashboard ambience beds and the drive's buzz, looped mixed once the console has booted |
| What the console reflects | `web/public/halo2/room/env.webp` | A panorama of the room from the console's place |
| The game case's cover | `web/public/halo2/room/cover.webp` | The case's cover: the owner's own picture (the game's box art at present), 540 by 760, for the case, the disc's face and the wait screen's orb |
| The poster's picture | `web/public/halo2/room/poster.webp` | The owner's own picture for the framed poster left of the TV, which every rebuild bakes ("Rebuilding the room"); the page does not load it |
| The picture | `web/src/halo2/dashboard.ts` | The TV's picture, 640 by 480: this project's own drawing of the retail dashboard's look |
| The wall art | `web/scripts/halo2/room_art.py` | A framed print of the GitHub mark and a whitewashed plaque over the bench, baked into the room; each is a link |
| The tube | `web/src/halo2/crt.ts` | The material that shows the picture on the TV's glass |
| The stills | `docs/images/web-room/still-*.webp` | Four rendered frames: the page's first paint and its fallback without WebGL |

live.forbes.red/couch (or /sofa) is a room in the evening, lit by one table
lamp, with an original Xbox on a TV bench. `web/src/halo2/Home.tsx` owns the page's state and its controls;
`startRoom` draws that state. The room is the menu: the Xbox, the case, the
TV and the PC are what a visitor clicks, or lights with the keys or a pad.
Every control stays a DOM
button, so the keyboard, a gamepad and a screen reader work the same with or
without the room.

## States

| Phase | The page | Disc | Eject light | Camera | The picture |
|---|---|---|---|---|---|
| `title` | the room left alone `IDLE_SECONDS` (30 s); the line asks for start in the words of the input used last ([web-intro.md](web-intro.md), "Prompts") | none | amber | `title`: the whole corner | Home, dimmed |
| `nodisc` | the room in use, no disc | none | amber | `menu`: TV and console | Home: the site's main menu |
| `reading` | reading a disc | on the tray | green and amber in turn | `tv`: the TV's glass | The setup: the cover's orb over a plate, reading disc, with how far it has got |
| `disc` | a disc is open | on the tray | green | `tv` | The setup, the step under way |
| `boot` | the boot load | on the tray | green | `tv` | The setup: loading, with the boot's progress |
| `editor` | the PC starting the editor | none | amber | `pc`: the monitor's glass | Home |

The camera column names `viewOf`'s views. `title` and `menu` are poses in
`roomLayout.json`; `tv` and `pc` are computed by `room.ts` (`closeUp`) from
the glass's own place.

A key, a click, a pad's button or the wheel turned in takes `title` to
`nodisc`; the pointer only moving doesn't, so it can wander the room from
the wide view. Escape or the wheel turned out takes `nodisc` back to
`title` (`Home.tsx`, `sitBack`).

With no disc the tray rests open, waiting for one. A disc going in lands on
the open tray and the tray shuts on it; Back brings the tray out and the disc
leaves it (`trayPlan`). The game case stands open by the console only while
the page remembers a disc.

When the room opens, the set and the console come on (`switchOn`): the set's
switch-on leads, then the boot animation (`xbox-boot.mp4`) plays on the tube,
`ANIM.after` behind it. It plays muted until the first key or click lets the
page make sound; its sound then joins it where it has got to, and the
console's recorded beds start with it ("Sound"). When the animation ends the
dashboard takes the picture. If the file cannot be had in `ANIM.patience` the
console comes on anyway, and reduced motion skips the animation altogether.

If a disc goes in (or a remembered one is continued) while the animation
plays, `Room.set` calls `cutAnim`: the animation fades out in `INTO.animCut`
seconds, the dashboard takes the tube back and the setup screen comes up.

`phaseOf` in `roomState.ts` derives the phase from five of `Home.tsx`'s
signals (idle, busy, a disc opened, booting, the editor). `Home.tsx` passes it
to `Room.set` with the steps, the step under way, the remembered disc's name,
the disc's title and the progress.

| A click on | `title`, `nodisc` | other phases |
|---|---|---|
| the Xbox: its box, tray, eject and power buttons, jewel | open your Halo 2 ISO | nothing |
| the game case | continue with the remembered disc (nothing without one) | nothing |
| the TV set | use the dashboard: the keys or the pad drive the TV's menu (not while the TV is off) | nothing |
| the TV's power button | switch the TV; the console follows it off 3 seconds later (`POWER_DOWN`), and boots again, animation and all, when the TV next comes on | nothing |
| the TV's first key | mute the room's sound | nothing |
| the PC | open the editor | nothing |
| the lamp | switch the lamp | nothing |
| the GitHub print | open the repository | nothing |
| the plaque | open Cain and Abel on Wikipedia ("learn from the masters") | nothing |
| the poster | open "In the End" on Wikipedia ("in the eeeeeend") | nothing |

`actFor` holds that table. Using the dashboard (`drive` in `Home.tsx`,
`Room.drive`) takes the camera to the TV's close-up; up and down move the
TV's menu (`Room.menuMove`), A or Enter glides into the glass and opens the
item on the site (`/dash/<item>`), ESCAPE or B gives the room back. `room.ts` raycasts the pointer against the
console's parts, the case, the screen and the room's click targets, and
reports `act`; `Home.tsx` runs the same functions its buttons run ("Open your
Halo 2 ISO", "Continue with ...", "Open the editor"). The lamp and both links
are also controls in the footer. Nothing on the TV's picture is clickable.

## The pointer

| What | Where | Does |
|---|---|---|
| The glow | `roomHover.ts`, `createGlow`, `HOVER` | A soft green rim with a slow shimmer around whatever a click would answer. `glowSet` names what lights: the thing itself, and the rest of the console where a click there would do the same |
| The label | `roomHover.ts`, `createTip`; `.room-tip` in `styles.css` | A round A or B badge and a few words beside the pointer, in the dashboard's type: "open your disc", "play Halo 2", "view the code on GitHub". `tipFor` writes it; a row's words come from `Row.tip` |
| The tray and the disc | `room.ts`, `stepTray`; `trayPlan` | The tray rests open. With a remembered disc, a pointer on the console, the case or the TV (`invites`) lifts the disc part way out of its case toward the tray (`DISC_HOLD`); when the pointer leaves it goes back. A disc opened lands on the tray and the tray shuts |
| The lamp | `room.ts`, `roomDimmer`; `LAMP` | The switch turns every baked surface's own light down to `LAMP.off` and back. The bake holds one layer for all the room's lights, so the window's dusk dims with it |

The glow is drawn after the frame: the lit meshes alone into a half-size
mask (`GLOW_LAYER`), blurred, and added outside the mask's edge. It does not
test depth, so it shows around a thing that something else stands in front
of. The pointer is on a finger's last touch on a touch screen, so the label
is not shown there.

In the room the keys and a pad move through the room's things as the
pointer would: the arrow keys (or WASD, the d-pad, the left stick) light
the thing a click would answer that lies nearest in that direction on the
screen, from the lit one, or from the screen's middle when nothing is lit
(so the TV, in the middle, is neither left nor right of it). It lies ahead
and no more than twice as far aside as ahead, and only what is on the
screen counts (`nearestIn` in `roomState.ts`, `Room.aim`): from the PC, up
is the poster and right is the TV. Its label shows beside it, and Enter,
Space or A acts on it (`Room.choose`; `keyStops` has one stop per action,
`nav.ts`'s `steer` hands the input to the room). Moving the pointer hands
the highlight back to it. Reduced motion keeps the glow and the label and
sets the tray and disc where they would come to rest.

The camera has two sets of views, in `roomLayout.json`: `views` for a wide
window and `portrait` for one narrower than 4:5, each with `title` and
`menu`. `title` takes in the whole corner, the window to the lamp; `menu` is
closer, with the PC, the TV, the console and the case in frame. `place`
moves the camera between views on a critically damped spring
(`ATTENTION.travelTime`), sways it by `BOB`, and leans the aim toward what
the pointer is over, pulling focus to it. The pointer also turns the view to
look round the room (`lookOf`): a little anywhere, and up to about 15°
across and 7° up as it nears the window's edge (`ATTENTION.look`, from
`lookFrom` of the way out), settling back when it leaves the window. A
close-up on a screen holds still.

Going into the TV, after Halo 2's intro has played on it ([web-intro.md](web-intro.md)): the game's picture fades in on the glass (`Home.tsx`,
`arrive`), then the camera glides into the glass (`Room.into`, `INTO.glide`)
until the glass covers the window, the picture growing with it, and then the
picture is the window's. Back brings the camera out (`into(null)`). In a
close view (`tv`, `pc`) the camera takes the slower `ATTENTION.glideTime`,
keeps `ATTENTION.closeSway` of its sway, and the lens focuses on the glass.
With reduced motion it cuts between views, holds still, and draws only when
something changes.

## The room

`web/scripts/halo2/room.py` models the room in Blender from primitives and
procedural materials. Nothing in it is downloaded: its pictures (the rug,
the poster, the game case's cover, the wall art) are drawn by the scripts. Its frame is the page's:
+X right, +Y up, +Z toward the viewer, the TV wall at z = 0, in metres.
`roomLayout.json` holds the measurements both sides read: where the TV, the
console, the case, the lamp and the wall art are, the screen's size, the
PC monitor's glass (`pc`), the camera views and the lightmap's scales.

| In the room | Built by |
|---|---|
| The walls, the window and its curtains, the laminate floor, the rug, the poster | `shell` |
| The walnut bench: a DVD player and tapes in its open bay, slatted doors on the other | `bench` |
| The CRT, charcoal with a grey shell | `television` |
| The side table, its lamp and three books | `lamp_and_table` |
| The armchair, and two floor cushions on the rug | `armchair`, `cushions` |
| The plant in the corner | `plant` |
| A late-1990s beige PC on a desk between the plant and the bench: tower, monitor, keyboard, mouse, mug; the monitor's glass is `pc_screen` ("The PC's screen") | `computer` |
| The shelf of games and a speaker; three games and the open Halo 2 case by the console; a controller's lead, clearing the bench | `shelf`, `cases`, `lead` |
| The GitHub print and the plaque over the bench; the click targets | `room_art.py` ("The wall art") |

The bench's top is 0.5 m from the floor (`BENCH_TOP` in `room.py`); the TV,
the console, the case and the game stack stand on it.

### The PC's screen

`computer` puts a sheet named `pc_screen`, material `pc_screen`, over the
monitor's tube, just proud of the glass and filling the bezel's opening,
275 by 207 mm. Its UVs run 0 to 1 across the glass, u to the right and v
up, as the TV's `screen` does. The bake leaves it dark glass; the export
keeps it out of the atlases with its own material, and `room-pack.mjs`
passes that material through, so the page gives it a material of its own
as it does the TV's `screen`.

`pc` in `roomLayout.json` says where it is, for a camera aimed straight
into it: `centre`, the glass's middle in the room; `size`, its width and
height in metres; `turn`, its turn about +Y, so it faces (sin turn, 0,
cos turn) as the TV and the console do. `room.py` checks the entry against
the sheet it builds and stops, printing the right numbers, when they
differ. The TV's glass faces `tv.turn` the same way; its middle is
`screen.centre` carried through the TV's place and turn (`tube_at`).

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

`.land-shade` in `web/src/halo2/styles.css` darkens the page's edges over the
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
`MeshoptDecoder` and `KTX2Loader`; `web/vite.config.ts` serves the Basis
transcoder at `/halo2/basis/`.

## The wall art

`room_art.py` hangs two pieces on the TV wall over the bench, at the places
in `roomLayout.json` (`art`), and bakes them into the `art` atlas.

| Piece | Drawn from | A click opens |
|---|---|---|
| A black-framed print of the GitHub mark, black on white | the mark's outline in `MARK`, filled and rasterised by the script | `https://github.com/0xdeafcafe/h2r` |
| A whitewashed plaque of three boards, in script: "Live · Laugh · Langswitch" over "slide your own disc in, we'll do the rest" (`PLAQUE`) | Great Vibes (`web/scripts/halo2/fonts/`, SIL Open Font License 1.1), set by Blender and rasterised into the plaque's picture | `https://en.wikipedia.org/wiki/Cain_and_Abel_(software)` |

Both are pictures on a flat sheet, so no glyph outline ships in the room's
mesh. The poster left of the TV is a link too: `room_art.py` gives it a
click target from `art.poster`, and `room.ts` builds the same box when the
room was baked without one. GitHub's logo guidelines permit the mark as a link to GitHub.

The room's click targets are five hulls named `hit_tv`, `hit_pc`,
`hit_lamp`, `hit_github` and `hit_plaque`, exported with the room and never
rendered. `room.ts` (`adoptHit`) keeps them off the camera's layer,
raycasts them, and draws the glow in their shape, so each follows its
thing's silhouette. `room.py` builds `hit_tv` and `hit_pc` beside the parts
they follow, with the same sizes, bevels and tapers, and `room_art.py`
(`hull`) joins each into one mesh: `hit_tv` is the bezel's block, the
tapered shell and the plinth; `hit_pc` is the tower, the monitor (the
bezel's block, the tapered shell, the neck and the foot) and the keyboard.
`room_art.py` (`targets`) makes the other three. The console's parts and
the game case are their own meshes and need none.

## The console

`xbox.glb` holds the nodes `body`, `tray` (with `disc_seat`), `eject`,
`power`, `ring` and `jewel`, at the 2001 console's size, 324 x 100 x 265 mm,
its base on y = 0 and its front toward +Z. It is Marsoft's "XBOX (first
generation)" model under CC BY 4.0, through `xbox_import.py`
(THIRD_PARTIES.md). `room.ts` slides `tray` by `xbox.trayTravel`, sets the
disc on `disc_seat`, and lights `ring` and `jewel`. The console's parts are
click targets together ("States"): a click on any of them opens the visitor's
ISO.

| Script | Makes |
|---|---|
| `xbox_placeholder.py` | a stand-in modelled from primitives, for trying the room without a model |
| `xbox_import.py` | the same nodes from a downloaded model |

`xbox_import.py` joins the download, stands it at the console's full size,
each axis its own, cuts the parts out by the regions in `xbox_parts.json`,
decimates to `--tris` (60,000), adds the drawer behind the tray and, where
the model has its buttons moulded into the body with no geometry of their
own, a plain eject and power button and the ring (`buttons`), and writes
`xbox.glb` with a preview, `xbox-parts.png`, that colours each part. A cut
of fewer than eight faces is a sliver and is not kept. It tries the four
ways a model can stand and keeps the one with most parts found; `--turn`
and `--flip` choose instead. Given `--title`, `--author`, `--licence` and
`--href` it writes the model's credit into `roomCredits.json`.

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

The case stands open: `room.py` (`cases`) hinges its lid on the spine, the
case's upright left edge, and swings it 165 degrees about that edge, a
little toward the viewer, with the tray the DVD sits on inside. Open, the
lid shows its inside, so the cover's picture is on that face, turned to
read the right way up from the room: its left edge at the lid's free edge,
its top up. The disc rests
visible in it (`case.disc` in `roomLayout.json` says where; `room.ts`
`stepTray` stands it in the case's own lean) rather than vanishing, flying
from there to the tray when the console asks for a disc.

The framed poster left of the TV takes a picture the same way:

```sh
cd web && bun run room:poster PICTURE
```

`room.py --poster PICTURE` (`own_picture`, which `own_cover` also uses)
scales it to cover 512 by 720, crops it about its middle and bakes it into
the poster's frame in place of our drawing; the "H2R" under our drawing is
left off. To set both in one rebuild, pass both flags:
`bun scripts/halo2/room-build.mjs --cover A --poster B` in `web/`. Each run starts from the
drawn defaults, so a run with only one flag puts the other back.

## The picture

`createDashboard` (`web/src/halo2/dashboard.ts`) draws the TV's picture into
a 640 by 480 render target in the Live dashboard's own design
(`web/src/dash`, `web/src/styles/dash*.css`), so the TV looks like
live.forbes.red: the same orb, jelly pods, menu bars, plates, palette and
type, drawn with shaders and canvas paths, with no file of Microsoft's and
no one else's art. Nothing on the picture is clickable. `screenOf` gives
each phase one of two screens; a change of screen fades through black
(`STYLE.fade`), and `glow` is the picture's light on the room, by phase in
`STYLE.light`.

| Screen | Phases | Shows |
|---|---|---|
| `home` | `title`, `nodisc`, `editor` | the site's main menu itself: the replica of the original dashboard (`createXdashScene`, [xdash.md](../../live/web/xdash.md)) drawn into a target of its own and laid on the picture, with the site's items (`menuWords`) and the item the site left selected (`keptMenu`), which `Home.tsx` passes through `Room.menu`; with a disc remembered, the orb holds its cover while GAMES is selected, as on the site. `title` dims it |
| `setup` | `reading`, `disc`, `boot` | a header plate with the game's title in capitals (`heading`'s `caps`; every other heading is lower case, as on live.forbes.red) and "LOADING · STEP 3 OF 4"; the big glass pod holding the case's cover (a turning wire sphere while the disc is read); a "now" plate with the step under way, the note and the progress bar; a "steps" plate with a round tile per step, each with its glyph and short label: finished ones ticked, the current one lit with a breathing ring, later ones dim |

The ground is a shader (`GROUND_FRAG`) after the site's `.dx-bg`: a dark
well lit from the orb, soft bands, a faint mesh and a vignette, dimmed off
the menu as the site dims it. The orb and the pod are one shader
(`ORB_FRAG`, its `pod` uniform picks which). The bars, pods, plates, tiles
and words are one canvas layer, redrawn when the state changes; the current
tile's ring and the progress bar's fill are meshes moved each frame, and
reduced motion holds them still.

`STYLE` is the whole look: the site's tokens (`colour`, `font`), the menu's
stage scale and items (`home`), the setup's plates and tiles (`setup`).
The menu reuses the site's ring, `ringPlace` from `web/src/dash/shape.ts`,
imported; the colours, the step glyphs (`parts.tsx` `GLYPHS`) and the
stage's orb position (`Dashboard.tsx`) are copied, each naming its source.
The type is the site's Orbitron and Barlow Condensed, loaded from
`web/src/dash/fonts`. `homeBar`, `homeOrb`, `tileSpot` and `tileLabel`
place the pieces; `stepWords` gives a step's glyph, tile label and what the
screen says while it runs ("lifting default.xbe").

The setup pod's picture is always `cover.webp`. The disc report
(`web/src/halo2/report.ts`) carries the executable's title name and no title
image, so there is no picture of the visitor's own disc to show.

## The PC

The PC is silent and dark until clicked. Its click is the `editor` act, and
`Home.tsx` (`startEditor`) runs the sequence through `Room.pc(true)`:

1. `sound.pcPower(true)` switches the PC on: its fans run up over
   `SOUND.pcSpin.fanUp` seconds and its idle disk seeks begin.
2. The monitor warms (`sound.pcWarm`: the degauss thump, the mains buzz and
   the flyback's whine), and the BIOS screen fades up over `WARM`.
3. The self-test types out (`bios.ts`, the `POST` timeline, `BIOS_SECONDS` in
   all) with the speaker's beep.
4. The disk spins up (`sound.pcSpin`, `SPIN` seconds) while the primary master
   is detected, then seeks (`sound.pcSeek`) while it boots.
5. The page lays a box over the monitor's glass and goes to the editor, which
   grows out of the glass as a view transition named `monitor`
   (`styles.css`, `editor/index.html`); Back shrinks it again.

The camera glides to the monitor (`viewOf` gives `pc`) while this runs. The
BIOS canvas is drawn at `SHARP` times its 640 by 480, so the type stays
crisp with the camera close in. Back, or returning to the page, runs
`Room.pc(false)` and the screen goes dark.

## The tube

`createTube` builds the screen's material. `CRT` in `crt.ts` holds its
numbers: the bow of the glass (`bow`: each axis pushed out by the other's
square, so lines curve toward the edges, with the raster's rounded
`corner`s), scan lines, the aperture grille (which fades as the screen gets
small in the view), bleed from a blurred copy of the picture, the punch (a
set in a dark room is contrasty: the lit parts burn brighter with a tight
glow of only themselves, and the darks sink), the moire (from the couch, where the
grille and the lines are too fine to see, they beat into soft curved bands,
`moire`), the corners' vignette, flicker, the line that opens when the set is
switched on (`warmUp`), and the glass's reflection of the room. The room
eases the bow to flat over the last of the glide into the glass
(`flatten` in `room.ts`), so the picture that fills the window, and hands
over to the site's, has no curve.
`screen.gain` in the layout sets the picture's brightness against the baked
room.

The console's boot animation plays once through the tube as the room opens:
`room.ts` swaps the material's `picture` for the video's texture
(`xbox-boot.mp4`, the 16:9 original letterboxed to the 4:3 picture when it
was imported) once the set's switch-on has led by `ANIM.after`, lights the
room with `ANIM.light` while it plays, and gives the tube back to the
dashboard's render target when it ends or a disc cuts it short ("States").

## Into the room from the dashboard

The TV shows the dashboard, so the way into the room from the rest of the
app is out of the TV. `RoomDoor` (`web/src/RoomDoor.tsx`, in the router's
root) takes a same-origin link click into the room (`intoRoom`) and runs
the move in a view transition: the dashboard stays on screen while the
room loads, up to `HOLD` seconds, and is let go when the room is loaded and
its camera is in place (`roomShown`, on the room's `loaded` event); the
browser then crossfades the dashboard into the room's first frame. Back or
Forward into the room from outside it starts there too, without the
crossfade. Reduced motion, or a browser without view transitions, gets a
plain move.

The room starts inside the TV when `takeThroughTv` says so (`Home.tsx`,
`startRoom`'s `from`): `outOfTheTv` in `room.ts` puts the camera at the
TV's close-up with the set already on and the boot animation passed, holds
it `OUT.hold` seconds, then glides out to the room's rest over `OUT.glide`,
keeping the focus on the glass. The page's still and its fade are off for
that load (`.land-tv`, `styles.css`), so the first frame is the room's
own. The tube's reflection fades with the eye's distance from the glass
(`crt.ts`), so the close-up shows the picture alone.

Once the dashboard has shown in this tab's session (`keptMenu` in
`web/src/dash/menu.ts`, which keeps the main menu's item in
`sessionStorage`), the console has booted: a room opened any other way
(a reload, a typed address) gets `from: "on"`, the set on at once and the
boot animation passed. The dashboard reads the same key, so coming back to
it (Back, a reload) lands on the main menu where it was left, with no
boot.

## Depth of field

The `high` tier draws the room to a half-float target with a depth texture,
and `roomPost.ts` blurs it by each pixel's distance from the focus, about 50
taps on a spiral, in a pass at half the picture's size. That pass also
writes how far blur reaches each pixel, its own or a blurred neighbour's
spreading over it.

A last pass at full size keeps the sharp scene where no
blur reaches and the half-size blur where it does, tone maps, and lays film
grain over the frame. `LENS` holds the aperture, the widest blur and the
grain, which is strongest in the mid tones and new each frame (held still
with reduced motion). The focus
follows what the pointer is over, or the phase's resting subject (`restOn`).
The stills are rendered at f/1.6 (`LIGHT["fstop"]`).

| Tier | Pixel ratio, at most | Depth of field | The picture redrawn | Chosen for |
|---|---|---|---|---|
| `high` | 2 | yes | every frame | a desktop with float render targets |
| `medium` | 1.5 | no (MSAA instead) | every frame | a touch device, or no float targets |
| `low` | 1 | no | every third frame | 4 cores or fewer, or 4 GB or less |

`pickTier` chooses; `?tier=` overrides. When more than a quarter of 60
frames take over 18 ms (`SLOW` in `room.ts`), the room first lowers its
pixel ratio, then its tier.

## Sound

`crtAudio.ts` synthesises the set with Web Audio; the console's own sound
("The console's mix" below) is the one thing loaded as files. `SOUND` holds
the levels: a 60 Hz hum with two harmonics, the 15,734 Hz
line whine, hiss, the thump at switch-on, the tray's motor, and a tick for
moving and choosing a row.

The PC on the desk is room tone under the set's hum (`SOUND.pc`). It is
silent until the PC is clicked on (`pcPower`), and runs while it is on:

| Part | Made from |
|---|---|
| The case fan | low-passed noise, and a blade tone at 52 Hz with its second harmonic, wandering by 1.6 Hz every 7.3 s |
| The power supply's fan | noise in a band about 2.6 kHz |
| The disk's spindle | two faint tones at 5,400 Hz, 2.7 Hz apart, so the whine beats |
| The disk seeking | every 10 to 40 s, 3 to 9 short clicks of band-passed noise |

### The console's mix

The console's own sound is the owner's recreated recordings (`SOUND.mix`,
`web/public/halo2/room/sound/`), the one sound the room loads as files: the
dashboard's three ambience beds, looped and played mixed, and the drive's
buzz beneath them. Each file's level in `SOUND.mix.files` is set against
its measured loudness, so the three beds land about equal and the buzz sits
under. The mix starts when the console has booted, at the boot animation's
end, and runs from then on, the console never being switched off.

The mix rises with attention: from `SOUND.mix.rest` toward
`SOUND.mix.focus` as the camera's line comes within about 25 degrees of the
console, fullest within 4 (`SPEAKERS` in `room.ts`), and fully while the
pointer is on it. `room.ts` calls `listen` from `attend` each frame with that
nearness and with where each source sits between the speakers: the set, the
console and the PC (`PC_AT`) are each projected through the camera and
panned left or right by a `StereoPannerNode` (`SOUND.pan` smooths it). The
set's hum, whine, hiss, thump, the menu's cues and the boot animation's
audio come from the set; the beds and the tray's motor from the console;
the fans, spindle and seeks from the PC.

The dashboard's sounds wait for the boot: the beds start at the animation's
end, and the menu's move and select cues are silent until then. Once the
video plays, the boot ends when it does; `ANIM.patience` only gives up on a
video that never starts. The animation plays muted from the start; at the
first key or click (`room.ts`, `onGesture` calls `wake`) its sound joins the
room's master (`play`), where it has got to, so the mute button holds it too,
and the beds start if the console has booted by then.

The room makes no sound before that first gesture, and plays on while the tab
is hidden. The footer's **TV sound** button mutes all of it and the choice is kept in
`localStorage` under `h2r-room-sound`.

## The stills

| File | Shows |
|---|---|
| `still-nodisc-wide.webp`, `still-nodisc-tall.webp` | the title view, no disc: the eject light amber |
| `still-disc-wide.webp`, `still-disc-tall.webp` | the title view, a disc in: the eject light green |

`room.py --stills` renders them in Cycles from the title views, with the
dashboard's own picture on the screen. `web/src/halo2/styles.css` shows one
behind the page (`.land::before`), the tall pair below 4:5, the disc pair
once a disc is open. The canvas fades in over it when the room's first
frame is drawn.

If WebGL is unavailable, or a file fails to load, `startRoom` reports
`failed`. The still stays, the page shows its DOM menu over it, and the
footer says the 3D room is unavailable.

## Rebuilding the room

Blender 4.5 and bun: `cd web && bun run room -- --dir DIR` models, bakes,
packs and photographs the room, keeping the owner's cover and poster.
The steps and their flags: [web-room-build.md](web-room-build.md).

## Looking at a phase

On a dev server, `?room=title|nodisc|reading|disc|boot` holds the page in
that phase with a stand-in disc (`roomDemo.ts`), and `window.h2rRoom` is the
running `Room`. `bun web/scripts/halo2/room-shots.mjs --out DIR` starts a dev
server and captures every phase in headless Chrome, wide and tall, the
dashboard's picture alone, the pointer resting on each thing in the room
(`Room.where` says where it is), and the fallback with WebGL off. It needs
`puppeteer-core` (`bun add --no-save puppeteer-core`) and a local Chrome.

## Rules and limits

- The room draws state and reports intent. It holds no page state, and no
  action exists only in the room.
- Dashboard files and fonts from the console are not used. The dashboard is
  this project's own drawing of the retail look, with no one else's art in
  it. The console's own sound and boot animation
  (`public/halo2/room/sound/`, `public/halo2/room/xbox-boot.mp4`) are the owner's
  recreated recordings, supplied the way `--cover`'s picture is: the
  owner's to supply and to have the right to publish.
- The console model is Marsoft's under CC BY 4.0, credited in
  `roomCredits.json` and THIRD_PARTIES.md before it ships.
- The game case's cover is whatever the owner last built it as with
  `--cover`: the game's box art at present, shown on the case, the disc's
  face and the dashboard's orb. No script fetches a picture; it is the
  owner's to supply and to have the right to publish. What ships is listed
  in THIRD_PARTIES.md.
- The footer asks for the visitor's own disc or points to the repository to
  download h2r; it shows no credits and no notice. `roomCredits.json`
  remains what the build scripts write a model's credit into, and the record
  of what the room's files contain.
- The room stops drawing while the tab is hidden, and while the report, the
  scene or the lifted game covers it; its sound plays on.

## Credits

`web/src/halo2/roomCredits.json` is the record of what the room's files
contain. The footer shows none of it, asking instead for the visitor's own
disc or pointing at the repository, but the scripts write to it
(`xbox_import.py` adds a model's credit) and it says what ships. The
repo-wide list, including the game's media and the recreated console media,
is [`THIRD_PARTIES.md`](../../../THIRD_PARTIES.md).

| What | Whose | Terms |
|---|---|---|
| The console model | Marsoft (https://sketchfab.com/bear59814) | CC BY 4.0 |
| Michroma, the dashboard's type | Vernon Adams | SIL Open Font License 1.1 |
| Great Vibes, the plaque's script | the Great Vibes Pro Project Authors | SIL Open Font License 1.1; `web/scripts/halo2/fonts/GreatVibes-OFL.txt` |
| The GitHub mark, on the print | GitHub | GitHub's logo guidelines (https://github.com/logos): the mark may link to GitHub |

## Not verified

- The glow's cost on the `medium` and `low` tiers.
- The frame-time rule and the tier choice on a phone or an integrated GPU.
- The sound on Safari and on iOS.
- The PC's sound by ear: its levels are set by arithmetic against the hum's.
- The console's mix by ear: the beds' levels are set by measured loudness,
  and the lean from `rest` to `focus` by feel.
- The dashboard's drawing against the retail screens, side by side.

## Related

- [web-play.md](web-play.md): the page, its screens and the deploy.
- [web-scene.md](../play-web/web-scene.md): the game's own menu scene, drawn after the boot load.
- [notes/2026-11-29-web-room-concept.md](notes/2026-11-29-web-room-concept.md): the path-traced concept beside the built room, and what was changed to match its feel.
