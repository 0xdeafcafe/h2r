# The install on the room's TV

Status: Partly built. The install shows on the TV's CD player, with Halo 2's box art in its orb and failures as TellUser; the build's middle stages are not reported.
Code: `web/src/halo2/installState.ts` (`createInstall`, `InstallSnapshot`, `shareOf`, `detailOf`, `INSTALL_STEPS`, `BUILD_STAGES`); on the TV: `web/src/halo2/dashboard.ts` (`tvScreen`, `coverArt`), `Home.tsx` (`cdView`, `fail`, `FAILED`); its inputs: `web/src/halo2/gameWorker.ts` (`download`, the `build` posts), `LiftedGame.tsx` (`onInstall`, `onError`), `Home.tsx` (`install`). Tests: `web/test/halo2/installState.test.ts`, `web/test/halo2/liftedRun.test.ts`, `web/test/halo2/roomState.test.ts`.
Switch: none.

Halo 2's install shows on the TV as retail's Audio CD player
([cd-player.md](../../live/web/xdash/cd-player.md)): the four steps as the
disc's tracks, the one under way lit, each step's time, and one bar, on
the knob and as a percentage, that only goes forward. `installState.ts`
turns where the install has got to into the player's view; it holds no
signals and draws nothing.

## The steps and the bar

| Step | Row | Share of the bar | The lit row's detail |
|---|---|---|---|
| Read the disc | 1. Reading the disc | 0 to 40%: maps read / maps (disc.ts `Progress`) | Reading map 6 of 13 |
| Download the game | 2. Downloading the game | 40 to 50%: bytes / Content-Length; the browser's cache goes to 50% | Downloading 18.6 of 31.0 MB, or From this browser's cache |
| Build for this browser | 3. Building for this browser | 50 to 90%: a quarter per stage, analyse 50, lift 60, plan 70, lower 80, done 90; the browser's cache goes to 90% | Building: stage 3 of 4, or From this browser's cache |
| Start Halo 2 | 4. Starting Halo 2 | the boot 95%, the first picture 100% | Starting Halo 2 |

The words and weights are the owner's (boot-design-2, answers 6 and 7);
the weights are to be re-weighted from timings. The count reads "4 Steps"
and the time box the percentage, rounded down. While the build runs, the
sixth and seventh rows, under a clear one, read "How long this takes" and
"depends on your computer" (one row is too narrow for the line).

## Where the numbers come from

- The read: `disc.ts`'s `Progress` as the page opens the disc.
- The download: the game worker reads the runtime's module and the lifter
  through counted streams and posts the bytes read against their
  Content-Lengths together (`download`), unknown when one is missing or
  compressed.
- The build: the worker posts `analyse` as the lift begins, `done` as it
  ends and `cached` when this browser kept the module (`liftCache.ts`). The
  lift is one call into the lifter (`h2lift_run`), so `lift`, `plan` and
  `lower` are not seen: the bar sits at 50% through the lift and goes to
  90% at its end.
- The start: LiftedGame's stages, `boot` and `picture`.

`Home.tsx` (`install`) gathers them, and `cdView` turns them into the
player's view, its clock ticked every half second while the install shows.

## On the TV

`Room.set` carries the view (`RoomState.cd`) whenever the phase is not the
room's (`reading`, `disc`, `boot`); the TV's replica then flies to the CD
player (`goTo("cd")`, the 1 s level change) from the level it is on, and
back to the main menu when the view goes. A level change waits while a
message is shown.

The title is the XBE's `title_name`, "Halo 2" until the
disc is read. The orb shows Halo 2's box art: the room's `cover.webp`
cropped to `BOX_ART_CROP` (`web/src/dash/boxArt.ts`), as the Games
screen's pod shows it. The room's replica makes the CD player and compiles
its shaders in idle time after it starts; the site's (`Xdash.warm`)
compiles it with the Games screen and the List.

A failed step (the read, a disc that can't boot, the worker's error)
keeps the disc in (`phaseOf`'s `failed`, phase `disc`) and shows retail's
TellUser over the CD player ([web-room-tv.md](web-room-tv.md), "The
replica's messages"). OK leaves the failed step lit with its clock
stopped; Back gives the room back and resets the install. Without the
room, the failure's words are the page's hint line.

## How it works

`InstallSnapshot` is the page's signals at a moment: the read's
`Progress`, whether the disc is open, the download's bytes or `"cached"`,
the build's stage, `"done"` or `"cached"`, the start's stage, and the step
that failed. `stepOf` is the step under way: the furthest one with
anything. `shareOf` is its place on the bar.

`createInstall(title)` keeps what a snapshot cannot: `view(snapshot, now)`
holds the bar at its best so far, so a step reported again from earlier
never moves the knob back, and times each step from the first snapshot
that reached it to the first that passed it. A done step shows its length
(mm:ss), the lit one counts, the rest are blank. A failed step stays lit
under its name, its clock stopped. `reset()` starts again.

## Rules and limits

- The bar never goes back within one install; only `reset` returns it to
  0.
- A step skipped (a snapshot that jumps two steps) is timed 00:00.

## Related

- [web-room.md](web-room.md): the room and its phases.
- [cd-player.md](../../live/web/xdash/cd-player.md): the level that shows the view.
