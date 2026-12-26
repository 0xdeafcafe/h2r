# The room's game case cover and poster

Status: Built.
Code: `web/scripts/halo2/room_cover.py` (`cover`), `room.py` (`own_cover`, `own_picture`, `cases`, `shell`), `room-build.mjs`; `web/src/halo2/room.ts` (`coverTheDisc`, `discLabel`).
Switch: none. `room.py --cover PICTURE`, `--poster PICTURE` and `--cover-only`.

| Picture | Drawn by default | The owner's own | Shown on |
|---|---|---|---|
| The game case's cover, 540 by 760 | `room_cover.py` | `bun run room:cover PICTURE` | the open case's lid, the disc's face, the wait screen's orb (`public/room/cover.webp`) |
| The framed poster, 512 by 720 | `room.py` (`poster_image`) | `bun run room:poster PICTURE` | the frame left of the TV (`public/halo2/room/poster.webp`, baked only) |

The rest of the room is [web-room.md](web-room.md).

## The cover

`room_cover.py` draws the front of the Halo 2 game case: the case's green
band, a ringed planet against a dusk of blue and amber, and the words
HALO 2 in letters built from the strokes in `GLYPHS`. `PALETTE` holds its
colours. It loads no file: no scan of the game's box, no font, no picture
of the game or its characters. `room.py` bakes it into the `case` atlas and
writes it as `cover.webp`, which the CD player's orb on the TV and the
Games screen's disc tile show.
`room.py --cover-only` writes `cover.webp` alone.

The owner can put a picture of their own on the case instead:

```sh
cd web && bun run room:cover PICTURE
```

`room.py --cover PICTURE` (`own_cover`) reads any picture Blender reads,
scales it to cover 540 by 760 and crops it about its middle. That picture is
baked onto the case and written as `cover.webp`, so the CD player's orb and
the Games screen show it too. `room:cover` runs the whole rebuild with it ([web-room.md](web-room.md),
"Rebuilding the room"). The repository holds no picture for this and downloads none; the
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
`bun scripts/halo2/room-build.mjs --cover A --poster B` in `web/`. A run
with one flag bakes the committed picture for the other
([web-room.md](web-room.md), "Rebuilding the room").

## Related

- [web-room.md](web-room.md): the room these pictures are baked into, and rebuilding it.
