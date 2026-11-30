# The room's TV: the game from the couch and the handover through the glass

Status: Built. Not yet seen with the game itself or in a browser (see "Not verified").
Code: `web/src/halo2/Home.tsx` (`switchView`, `toCouch`, `toFull`, `fromTheCase`, `whenCovered`, `pickOnTv`), `room.ts` (`feed`, `couch`, `flatten`, `INTO`), `dashboard.ts` (`tvLens`, `lens`), `LiftedGame.tsx` (`tube`, `onPicture`, `viewTaken`, `bind`), `gameWorker.ts` (`picture`), `pageInput.ts` (`VIEW_KEYS`, `viewButton`, `playStation`), `web/src/dash/XdashMenu.tsx`. Tests: `web/test/halo2/couchView.test.ts`.
Switch: none.

The game plays on the room's TV two ways: from the couch, its picture on
the tube, or full screen, the camera gone into the glass. The site's
dashboard and the TV's picture of it hand over through the same glass. The
rule that must hold: at a handover, the part of the glass that fills the
window shows what the site's page shows, in the same place.
The room itself is [web-room.md](web-room.md).

## Playing from the couch

| View | The camera | The game's picture |
|---|---|---|
| couch | on the couch, the `menu` pose (`Room.couch`) | on the tube, through the CRT's material (`Room.feed`) |
| full screen | in the glass ([web-room.md](web-room.md), "The pointer") | the game's own canvas, filling the window |

While the game runs, one control switches between them (`switchView`):

| Input | The control |
|---|---|
| Keys | Tab, or the key left of 1 (`` ` `` / `~`), `VIEW_KEYS` |
| A PlayStation pad | the touchpad's click, standard mapping button 17 (`viewButton`; a PlayStation pad by its name, as the runtime's `pad_kind` tells one) |
| Any other pad | View or Back, button 8 |

The game never sees them. A listener in the capture phase takes the keys
before any other handler of the page, `LiftedGame` (`viewTaken`) skips
them, and `portReports` clears Back from a pad whose view button it is.

| Clash | What it costs |
|---|---|
| Tab is the game's Back in the host's default bindings | no Back on the keyboard in the room |
| button 8 is the Xbox pad's Back | no Back on an Xbox pad in the room; a PlayStation pad keeps Share or Create as Back |

| Launched from | Starts in |
|---|---|
| the TV (driving its dashboard, or the site's orb) or the console | full screen, gliding into the glass as before |
| the game case: its click, or Continue in the list (`fromTheCase`) | the couch: the camera stays there while the disc is read and the intro plays |

### The picture on the tube

```mermaid
sequenceDiagram
  participant P as Home.tsx / LiftedGame
  participant W as gameWorker.ts
  participant R as room.ts
  P->>W: { op: "tube", on: true }, size 640 x 480
  loop each step that presents
    W->>W: createImageBitmap(canvas, flipY)
    W->>P: { kind: "picture", frame } (transferred)
    P->>R: feed(frame)
    R->>R: upload into the tube's texture, close the last frame
  end
```

The game draws with WebGPU on an `OffscreenCanvas` in its worker; the room
is WebGL. The worker copies the canvas after each step that presented a
frame, one copy on its way at a time, and the copy stays on the GPU. The
tube shows it in the dashboard's place, and the dashboard is not redrawn
meanwhile. The intro's frames go another way, decoded on the CPU as RGBA
(`Room.film`). Why a bitmap from the worker, and its cost:
[notes/2026-11-30-tv-handover.md](notes/2026-11-30-tv-handover.md).

In the couch view the game's canvas waits under the room (`.land-game-tube`
in `styles.css`). The page's own menu is hidden and its keys paused, and
the room's things answer nothing (the phase is `boot`). Keys and pads reach
the game in both views; a click on the room captures the mouse for it, as
a click on its canvas does full screen (LiftedGame `bind`).

| Switch | What happens |
|---|---|
| couch to full | the camera glides into the glass with the game on the tube (`glide`); once the glass covers the window the game's canvas takes it, over the game's last frame on the tube |
| full to couch | the game's canvas goes under the room and the camera glides out to the couch |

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

Into the glass (`pickOnTv`; `arrive` and `toFull` for the game), the page
hands over when the glass covers the window (`whenCovered`, at most
`TV_GLIDE` or `ARRIVE.into` seconds). The glide aims at `INTO.past` (0.97)
of the distance where the glass just covers the window, so the spring
crosses it in about `INTO.glide`. Out of it (`outOfTheTv`) the camera
starts just covering, so the room's first frame is the site's frame.

Both sides run the replica on the page's clock (`performance.now()`), so
its sway and drift agree at the handover. `couchView.test.ts` checks where
the orb and the bars land on each side; the offsets before and after are
in [notes/2026-11-30-tv-handover.md](notes/2026-11-30-tv-handover.md).

## Not verified

- The couch view with the game itself: its picture on the tube, the room's
  frame cost with it, and the switch both ways (tried with a stand-in
  worker only).
- Either handover in a browser: the offsets are computed from the geometry,
  not read off screenshots.
- `/dash/<item>` from the TV: the site's page there is not the main menu,
  so only the main menu (PLAY MORE) can match.
