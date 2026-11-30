# The install on the room's TV

Status: Partly built. The install's model and its inputs; the TV's setup screen shows the detail and the bar while the game comes up, not the CD player yet; the build's middle stages are not reported.
Code: `web/src/halo2/installState.ts` (`createInstall`, `InstallSnapshot`, `shareOf`, `detailOf`, `INSTALL_STEPS`, `BUILD_STAGES`); its inputs: `web/src/halo2/gameWorker.ts` (`download`, the `build` posts), `LiftedGame.tsx` (`onInstall`, `onError`), `Home.tsx` (`install`). Tests: `web/test/halo2/installState.test.ts`, `web/test/halo2/liftedRun.test.ts`.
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
sixth row, under a clear one, reads "How long this takes depends on your
computer".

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

`Home.tsx` (`install`) gathers them; while the game comes up the TV's
setup screen shows the lit step's detail as its note and the share as its
bar.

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
