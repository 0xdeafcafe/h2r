# The install on the room's TV

Status: Partly built. The install shows on the TV's CD player, with Halo 2's box art in its orb and failures as TellUser.
Code: `web/src/halo2/installState.ts` (`createInstall`, `InstallSnapshot`, `stepsOf`, `shareOf`, `detailOf`, `INSTALL_STEPS`, `ImportStep`, `BUILD_STAGES`); on the TV: `web/src/halo2/dashboard.ts` (`tvScreen`, `coverArt`), `Home.tsx` (`cdView`, `fail`, `FAILED`, `resume`, `answered`, `seat`), `roomState.ts` (`wheelStep`, `viewSeat`); its inputs: `web/src/halo2/gameWorker.ts` (`download`, the `build` and `import` posts, `import_progress`), `extraDiscs.ts` (`importPlan`), `crates/apps/lift-web/src/lib.rs` (`h2lift_stage`), `LiftedGame.tsx` (`onInstall`, `onError`), `Home.tsx` (`install`). Tests: `web/test/halo2/installState.test.ts`, `web/test/halo2/liftedRun.test.ts`, `web/test/halo2/roomState.test.ts`.
Switch: none.

Halo 2's install shows on the TV as retail's Audio CD player
([cd-player.md](../../live/web/xdash/cd-player.md)): the steps as the
disc's tracks, the one under way lit, each step's time, and one bar, on
the knob and as a percentage, that only goes forward. `installState.ts`
turns where the install has got to into the player's view; it holds no
signals and draws nothing.

## The steps and the bar

| Step | Row | Share of the bar | The lit row's detail |
|---|---|---|---|
| Read the disc | 1. Reading the disc | 0 to 40%: maps read / maps (disc.ts `Progress`) | Reading map 6 of 13 |
| Load the recompiler | 2. Loading the recompiler | 40 to 50%: bytes / Content-Length; the browser's cache goes to 50% | Loading 18.6 of 31.0 MB, or From this browser's cache |
| Build for this browser | 3. Building for this browser | 50 to 90%: a quarter per stage, analyse 50, lift 60, plan 70, lower 80, done 90; the browser's cache goes to 90% | Building: stage 3 of 4, or From this browser's cache |
| Start Halo 2 | 4. Starting Halo 2 | the boot 95%, the first picture 100% | Starting Halo 2 |

With imports (the folder's other games the visitor kept on, [web-play.md](web-play.md), "A disc folder"), each is a step between the build and the start, map by map:

| Step | Row | Share of the bar | The lit row's detail |
|---|---|---|---|
| Read, load, build | 1 to 3 | 0 to 20%, 20 to 25%, 25 to 45% | as above |
| Each import, in `importPlan` order | 4. Extracting Halo 2's tags, 5. Converting Halo 1, 6. Converting Halo 3 | 45 to 95% split evenly: maps done / maps | Converting Halo 1: a30 (5 of 18) |
| Start Halo 2 | last | 95 to 100% | Starting Halo 2 |

A skipped game has no step. A failed import ends its step with what it said on the hint line; Halo 2 still starts.

The words and weights are the owner's (boot-design-2, answers 6 and 7);
the weights are to be re-weighted from timings. The count reads "4 Steps" ("6 Steps" with two imports)
and the time box the percentage, rounded down. While the build runs, the
sixth to ninth rows, under a clear one, read "How long this takes",
"depends on your computer", "The next boot is" and "much quicker" (one
row is too narrow for a line). The page downloads only h2r's own runtime
and lifter, never the game: the game comes from the visitor's disc.

## Where the numbers come from

- The read: `disc.ts`'s `Progress` as the page opens the disc.
- The download: the game worker reads the runtime's module and the lifter
  through counted streams and posts the bytes read against their
  Content-Lengths together (`download`), unknown when one is missing or
  compressed.
- The build: the lifter calls the worker's `env.h2lift_stage(n)` as each
  stage of `h2lift_run` starts (`wasmgen::LiftStage`, 1 analyse to 4
  lower), and the worker posts it (`liftStage`), then `done` as the lift
  ends, or `cached` when this browser kept the module (`liftCache.ts`).
- The imports: the worker posts every planned step as `waiting`, then runs each with the runtime's `h2rt_import` before `h2rt_init`; the runtime calls the worker's `import_progress` as each map starts, and the worker posts it, then `done` or `failed` with the step's line.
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

The compiled module (LiftedGame's `boot`) lights the start step. When the
runtime has taken the boot (LiftedGame's `run`, `h2rt_init` returned 0)
and the install has shown on the CD player for `CD_HOLD` (1.5 s, by-eye),
it launches (`web/src/halo2/bootFlow.ts` `launches`); a retry of a disc
whose last boot broke launches only with the game's picture, the CD player
staying until then ([web-play.md](web-play.md), "A disc that broke"):
`RoomState.launching` takes the replica from the CD player to the
launcher's black ([cd-player.md](../../live/web/xdash/cd-player.md), "The
launch"), which the intro's first frame or the game's picture then takes
([web-intro.md](web-intro.md)). The 95% and 100% marks are left to the
line under the intro. Through the launch and the intro, `, the touchpad
and the pad's home button still step the camera to the couch and back,
and the wheel in and out of the glass, until the game's picture arrives;
Back to the room no longer does anything: from the launch the way out is
the game's own menu ([web-room-tv.md](web-room-tv.md)).

A failed step (the read, a disc that can't boot, the runtime refusing the
boot, the worker's error, a trap before the picture) keeps the disc in
(`phaseOf`'s `failed`, phase `disc`), ends the launch and cuts the intro,
and shows retail's TellUser over the CD player
([web-room-tv.md](web-room-tv.md), "The replica's messages"). OK on it
goes Back, as Escape does: the room back, the install reset, the list
offering the disc again. With the message gone, B, Escape, a click or a
tap do the same (`bootFlow.ts` `failureLeaves`). Without the
room, the failure's words are the page's hint line.

## Every way in

Every launch ends at the TV with the install on its CD player.

| Entry | The camera | The TV's dashboard |
|---|---|---|
| The case, the console or its tray, a dropped file, the page's Continue | glides from the room's view to the TV | flies from the level it is on to the CD player `FOCUS_GLIDE` (1.6 s, by-eye) later, once the camera is there |
| The site's Games screen, PLAY or OPEN ISO (`throughTheTv` to `/couch/halo2`) | stays inside the TV's glass, the CD player filling the window (the owner's answer 4) | starts on the Games screen (`Room.tvStartsOn`) and flies to the CD player |
| `/couch/halo2`, `/sofa/halo2`, a reload | at the TV | flies to the CD player, at 0% |

A page opened at the game's address holds the disc's phase from its first
frame (`coming` in `Home.tsx`) while the remembered disc is looked up and
reopened, so the room starts with the camera at the TV rather than in its
own view, gliding over once the disc is back. No disc remembered at the
game's address: the room, as without one.

While the game comes up the camera is the visitor's to step (`seat`,
`wheelStep`, `viewSeat` in `roomState.ts`):

- The wheel turned out steps out of the glass to the TV; at the TV it is
  Back to the room (`mayGoBack`). Turned in at the TV, it steps into the
  glass. One step a turn: the rest of the turn is held (`WHEEL_HOLD`, 0.7 s).
- `, the DS4 touchpad or the pad's home button steps to the couch and
  back to the view it left.
- Until the launch, Escape, Backspace, b and a pad's B go Back to the
  room from any of them.

The game's picture arrives in the view in force: on the tube from the
couch, filling the window from the TV or the glass.

### The permission

A remembered disc needs the browser's permission again after a page load,
and asking for it needs a gesture. `resume` asks at once (`reopen`), so a
click on the case or the Games screen's A is the gesture; where that fails
(a pad's A, a page load) the disc waits (`waiting`, the phase held at
`disc`) and the TV shows retail's AskQuestion over the CD player at 0%, no
step lit or timed: "Halo 2 plays from halo2.iso on this computer." and "Let
the browser read it again?", with "Press Enter or click YES." when the pad
moved last.

Its YES is the page's own button (`.land-tv-dialog`), so its
click or Enter is the gesture: `resume` runs again inside it. A refusal
asks again. NO goes back, as B does (`answered`), so the player is never
left at 0% with nothing to answer; starting the disc again asks again. A
disc no longer where it was fails the read (TellUser) instead. `?room=ask`
in development shows it with a stand-in disc that is never granted.

The TV's messages wait for its flight to the CD player
(`LEVEL_MOVE.seconds` after it starts), as a shown message holds the
replica's level change.

### Quitting

Halo 2 quits from its own main menu: Back, then sign out. The runtime's
launch to the dashboard ends the machine, and `LiftedGame` calls `onQuit`
(`quit` in `Home.tsx`; the owner's answer 5a, boot-design-2), as a real
console goes back to its dashboard:

- The game ends as Back ends it (`leave`): the player and its worker
  stop, and the intro and the install are cleared. The remembered disc
  stays, so the case and Continue still offer it.
- The camera stays at the TV, out of the glass if the game filled the
  window, and the TV's dashboard is driven, so B, Escape or the wheel
  turned out goes to the couch (`leaveTv`).
- With no install and no launch, the replica flies back to its main menu
  (`tvScreen`).
- The address leaves `<room>/halo2` for the room's as Back's does
  (`leaveBy` in `roomState.ts`): through the browser's history when the
  game added it this visit, otherwise replaced.

`?room=quit` in development shows it: the launch with a stand-in disc and
the camera inside the glass, then the quit `DEMO_QUIT` (8) seconds after
the room is ready.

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
