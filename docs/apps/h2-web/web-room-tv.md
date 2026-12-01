# The room's TV: the game from the couch and the handover through the glass

Status: Built. Not yet seen with the game itself or in a browser (see "Not verified").
Code: `web/src/halo2/Home.tsx` (`switchView`, `watchWheel`, `toWatch`, `toFull`, `seat`, `stepSeat`, `whenCovered`, `pickOnTv`), `room.ts` (`feed`, `couch`, `cover`, `flatten`, `INTO`), `viewSwap.ts` (`feeding`, `drawsSmall`, `roomCovered`, `tubeCrop`, `whenReady`, `Cover`, `WARM_CAP`), `dashboard.ts` (`tvLens`, `lens`, `replica`), `web/src/dash/messageDialog.ts`, `LiftedGame.tsx` (`tube`, `small`, `onPicture`, `onSized`, `viewTaken`, `bind`), `gameWorker.ts` (`picture`, `sized`), `pageInput.ts` (`VIEW_KEYS`, `viewButtons`, `playStation`), `placeHint.ts` (`createPlaceHint`, `hintText`, `HINT`), `web/src/dash/XdashMenu.tsx`, `web/src/halo2/tubeLight.ts` (`createTubeLight`, `meanLight`, `TUBE_LIGHT`). Tests: `web/test/halo2/couchView.test.ts`, `viewSwap.test.ts`, `placeHint.test.ts`, `tubeLight.test.ts`.
Switch: none.

The game plays on the room's TV from three places: in it, the camera gone
into the glass and the game filling the window; or watching it, its
picture on the tube, from the TV's glass or from the couch. The site's
dashboard and the TV's picture of it hand over through the same glass. The
rule that must hold: at a handover, the part of the glass that fills the
window shows what the site's page shows, in the same place.
The room itself is [web-room.md](web-room.md).

## In the game and watching it

| Place | The camera | The game's picture |
|---|---|---|
| in the game (`full`) | in the glass ([web-room.md](web-room.md), "The pointer") | the game's own canvas, filling the window |
| watching at the TV (`tv`) | at the TV's glass, the close view | on the tube, through the CRT's material (`Room.feed`) |
| watching from the couch (`couch`) | on the couch, the `menu` pose (`Room.couch`) | on the tube |

While the game runs, one control steps out of the game to watch it, where
it was last watched from (the TV at first), and back in (`switchView`):

| Input | The control |
|---|---|
| Keys | the key left of 1 (`` ` `` / `~`), `VIEW_KEYS` |
| Any pad | its home button, Xbox or PS, standard mapping button 16 (`viewButtons`) |
| A PlayStation pad | also the touchpad's click, button 17 (a PlayStation pad by its name, as the runtime's `pad_kind` tells one) |

None is a control of the game's, so the game keeps every key and button it
has: Tab stays its Back on the keyboard, and Back its Back on any pad. A
listener in the capture phase takes the key before any other handler of the
page, and `LiftedGame` (`viewTaken`) skips it. Some browsers keep the home
button for the system and never report it; there the touchpad, the key or
the pointer switch.

Watching, the wheel moves the camera (`watchWheel`): turned out at the TV
it goes back to the couch; turned in, from the couch to the TV and from the
TV into the game. In the game the wheel is the game's.

### The hint

The first time the game fills the window, one line along its foot says how
to step out (`placeHint.ts`, `hintText`, by the device last used): "Press `
to step out and watch on the TV", or the pad's button. Watching, it says
what the wheel and the key do there. It fades after `HINT.show` (8 s) and
goes for good once the visitor has changed place. It comes back, at most
`HINT.reshows` (2) more times, when `HINT.stuck` (3) inputs that did
nothing land within `HINT.within` (6 s): Escape, Backspace or b while the
game is up, or the wheel turned out on the couch. What it has learned stays
in this browser's localStorage (`h2r.placeHint`); nothing is sent. The
counts and times are by-eye.

Every launch brings the camera to the TV (inside its glass from the site's
Games screen) while the game comes up
([web-room-install.md](web-room-install.md), "Every way in"). Until the
game's picture arrives the same control steps the camera to the couch and
back (`seat`), and the game then starts in the view in force: from the
couch it plays on the tube; at the TV or in the glass it glides into the
glass and fills the window.

At the TV there is no Back button. Until the game launches, Escape,
Backspace, b, a pad's B or the wheel turned out goes back to the room
(`mayGoBack`, `goBack` in `Home.tsx`). From the launch on (the intro, then
the game) the view control and the wheel above are the only page controls,
and the game's own main menu is the
way to quit: signing out there ends the game and leaves the camera at the
TV on the dashboard's main menu ([web-room-install.md](web-room-install.md),
"Quitting"). Only the PC's editor keeps a Back button, top left.

### The picture on the tube

```mermaid
sequenceDiagram
  participant P as Home.tsx / LiftedGame
  participant W as gameWorker.ts
  participant R as room.ts
  P->>W: { op: "tube", on: true }
  loop each step that presents
    W->>W: createImageBitmap(canvas's middle at 4:3, 640 x 480, flipY)
    W->>P: { kind: "picture", frame } (transferred)
    P->>R: feed(frame)
    R->>R: upload into the tube's texture, close the last frame
  end
```

The game draws with WebGPU on an `OffscreenCanvas` in its worker; the room
is WebGL. The worker copies the canvas after each step that presented a
frame, one copy on its way at a time, and the copy stays on the GPU.

The copy is the canvas's middle at the tube's 4:3 (`tubeCrop`), scaled to 640
x 480, so a frame drawn at the window's size (as a swap makes the next view
ready) lands on the tube unsquashed and the tube's texture keeps one size.

Watching, the game draws at 640 x 480 (`small`); the copies (`tube`) and
the size are asked for apart, so each changes when its view is ready. The
tube shows the copy in the dashboard's place, and the dashboard is not redrawn
meanwhile. The intro's frames go another way, decoded on the CPU as RGBA
(`Room.film`). Why a bitmap from the worker, and its cost:
[notes/2026-11-30-tv-handover.md](notes/2026-11-30-tv-handover.md).

In the couch view the game's canvas waits under the room (`.land-game-tube`
in `styles.css`). The page's own menu is hidden and its keys paused, and
the room's things answer nothing (the phase is `boot`). Keys and pads reach
the game in both views; a click on the room captures the mouse for it, as
a click on its canvas does full screen (LiftedGame `bind`).

### Switching views

Each switch makes the next view's first frame before the swap, and what is
out of sight does no GPU work (`viewSwap.ts`):

| Switch | What happens |
|---|---|
| full to the TV or the couch | the copies come on (`warming` `tube`) while the canvas still fills the window; the first copy goes on the tube, and in that task the room draws a fresh frame (`cover(false)`) and the canvas goes under it; the camera then glides out and the game drops to 640 x 480. A game that sends no copy swaps after `WARM_CAP` (0.5 s) |
| the TV to the couch and back | the camera moves; the game stays on the tube |
| the TV or the couch to full | the camera glides into the glass with the game on the tube (`glide`, at 640 x 480). Once the glass covers the window the game goes back to the window's size (`warming` `full`), its copies still on the tube, and the canvas takes the window when the worker says its first frame at that size is drawn (`sized`), or after `WARM_CAP`, over the game's last frame on the tube |

While the game fills the window (or the disc report covers the room) the
room's frame loop stops outright (`Room.cover`, `Cover`): no updates, no
draws, no submits, no sound updates. The copies for the tube are off, and
the dashboard is not drawn while the game is on the tube. Uncovered, the
room draws one frame at once, in the caller's task, so the page never
shows a stale room. The flat pass's target (`Dashboard.sharp`) is not made
while the game's picture is the tube's: it never shows the game, and
making it as the glide starts stalls the room on the browser's check that
it took it (`fitTarget.ts`), 400 ms on a busy GPU. The numbers:
[notes/2026-12-02-view-swaps.md](notes/2026-12-02-view-swaps.md).

## The aspect's morph

| Camera | The TV's menu lens |
|---|---|
| out of `flatten`'s stretch | the TV's own: aspect 1.5 across the 4:3 picture |
| in the stretch | the tangents of its half fields going straight from the TV's to the site's |
| the glass just covering the window, or nearer | the site's page's lens, spread over the glass so the part in the window is the site's frame |

The replica's lens is a fixed shape whatever its picture's (1.5; the site's
page uses 1.875 in a window 1.6 wide per unit high or wider,
[xdash.md](../../live/web/xdash.md)). So the same menu stands differently on
the 4:3 tube and in a 16:9 window. `flatten` (`room.ts`) eases the glass's
bow flat over the last of the glide and, by the same distance (the glide's
eye from the glass), sets the lens's share (`Dashboard.lens`, `tvLens`).
The picture is redrawn every frame of the stretch, whatever the tier.

The TV words the escape item PLAY MORE and the site LIFE'S SHORT
(`menuWords`). The TV's replica holds both words (`setItems`'s `others`),
and over the lens's share from 0.1 to 0.6 (`WORDS_SWAP`, `dashboard.ts`;
by eye) the TV's word crossfades into the site's (`blendWords`, the
menu's `blend`). That is while the camera moves and the whole menu
reshapes, and it is done before the glass covers the window, so the last
room frame going in and the first coming out carry the site's word.

Into the glass (`pickOnTv`; `arrive` and `toFull` for the game), the page
hands over when the glass covers the window (`whenCovered`, at most
`TV_GLIDE` or `ARRIVE.into` seconds). The glide aims at `INTO.past` (0.97)
of the distance where the glass just covers the window, so the spring
crosses it in about `INTO.glide`. Out of it (`outOfTheTv`) the camera
starts just covering, so the room's first frame is the site's frame.

Over the last 0.7 of the glide's distance a flat pass (`flatten`'s
`share`, `frame`) lays the site's own picture on the glass: the replica
drawn again at the window's size and pixel ratio (`Dashboard.sharp`),
inside the tube's raster (`crt.ts`, `TUBE_RASTER`), after the room's tone
mapping, depth of field and grain, so it reaches the window as the site
draws it. Its share is `--tv-flat` on the room's surface, which fades the
page's shade (`.land-shade`) with it. Its target and program are made
while the TV is driven, so the morph starts without a stall; with the
game on the tube there is none.

The handover
waits for the share to reach 1 (`Room.whenInside`, at most 0.6 s), then
`outOfTheRoom` (`RoomDoor.tsx`) holds the room's last frame in a view
transition until the site's first frame (`dashShown`), and crossfades two
pictures that are the same.

Every item goes in to the site's main menu, turned to that item. GAMES
goes to `/dash/games`, where the replica flies on to the Games screen; any
other item but PLAY MORE is handed over (`outOfTheRoom`'s `open`,
`takeOpening`) and the site opens it from its main menu as its own A
does (signed in, FRIENDS and MESSAGES fly on to the Live Today level,
`replicaRoute` in `web/src/dash/menu.ts`; the TV itself shows only the main
menu, the CD player and the launcher, `tvScreen`), once the room's picture has crossfaded into its own
([xdash.md](../../live/web/xdash.md), "Into and out of the TV"). Back
there returns to the main menu, and B on the main menu (or PLAY MORE, or
the browser's Back) goes out through the glass and stops on the TV,
driven, as it was gone into (`takeAtTv`, `Home.tsx`).

A click on a bar on the TV while it is driven
picks that item (`barUnder`, through the glass's bow, `bowedAt`); the
pointer shows over a bar. With reduced motion, or without view
transitions, the page navigates straight.

Both sides run the replica on the page's clock (`performance.now()`), so
its sway and drift agree at the handover. `couchView.test.ts` checks where
the orb and the bars land on each side; the offsets before and after are
in [notes/2026-11-30-tv-handover.md](notes/2026-11-30-tv-handover.md).

## The replica's messages

The replica on the tube has its overlay layers too, drawn over its level
into the same target (`layers.draw`, at the lens's `tall`). `Home.tsx`
shows retail's TellUser there when an install fails, OK lit, over the CD
player: line 1 "Halo 2 can't start from this disc." for the read, "Halo 2
couldn't be built for this browser." for a failed download or build, "Halo 2 failed to start." for a refused boot or a stop before the first picture, "Halo 2 stopped." after it (`bootFlow.ts` `failureHead`); line 2 the report's
first problem or the error's own words. OK (Enter, a click, A or B) closes
it with the failed step left lit; Back then gives the room back.

The page's buttons for a message (`mountMessageDialog`, its alertdialog
with an unseen button over each of the replica's) sit in `.land-tv-dialog`,
a box laid on the TV's glass (`Room.screenRect`) each frame a message
shows, so the buttons follow the camera and the lens; the replica's
`TvReplica` gives the dialog its message, aspect, `tall` and clock. While a
message shows it has the input: the page's list is paused, Back does
nothing, a pad's A, B, left and right go to it, and the room's things
neither light under the pointer nor take a click (`room.ts` `asked`).

## The TV's light

The TV lights the room with what it shows. `tubeLight.ts` (`createTubeLight`)
reads the mean colour of the tube's `picture`, whichever texture it is: the
boot animation, the dashboard's render target, or the game. Every
`TUBE_LIGHT.every` (0.1 s) it draws the picture into a 16 x 12 target, each
texel the mean of 4 x 4 taps, stores it curved (a power of 1/2.2) in 8 bits
so dark pictures keep their steps, and reads it back with
`readRenderTargetPixelsAsync` (a pixel buffer and a fence, so the frame never
waits on the GPU). `meanLight` averages the texels as light, and the result
times `TUBE_LIGHT.gain` (2.5) is eased in over `TUBE_LIGHT.ease` (0.25 s), so a
cut or a fade on the picture moves the room's light without a flicker. A
film keeps its own mean, of each frame's pixels as they arrive
(`filmGlow` in `room.ts`).

`room.ts` scales that colour by the tube's warm-up squared and its `gain`
uniform (which the boot animation's cut fades), then by `lightmap.tvBoost`
over `lightmap.tvScale`, into `tvLight`; the point light at the glass
(`tubeLamp`) takes the same colour. A set switched off reads nothing and
throws no light. With reduced motion the room rests between frames, so a
read that moves the light wakes it for one more.

`TUBE_LIGHT.gain` is set by measurement: at 2.5 the main menu and the
no-disc screen light the room as brightly as the hand-set colour per phase
they replace, within a few percent. Brighter screens (the disc's steps) light
it more, the animation's dark opening less and its white logo far more
([notes/2026-11-30-tv-light.md](notes/2026-11-30-tv-light.md)).

## Not verified

- The couch view with the game itself: its picture on the tube, the room's
  frame cost with it, and the switch both ways (tried with a stand-in
  worker only).
- The handovers' offsets: computed from the geometry. Into the glass, GAMES
  was checked frame by frame in Chrome; SIGN IN, FRIENDS and PLAY MORE, and
  B out to the TV, were checked in Chrome by stills, not frame by frame.
  Reduced motion was not.
- The words' crossfade mid-way: the stills caught the ends (PLAY MORE on
  the set, LIFE'S SHORT inside the glass), not a frame with both.
- The TV's light from the game's picture and from a film: the light was
  checked in Chrome with the boot animation, the main menu, the no-disc
  screen and the disc screen only.
