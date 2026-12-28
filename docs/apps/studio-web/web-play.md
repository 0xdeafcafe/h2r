# Play in Studio's page

Status: Partly built. A match of bots alone, one step of the game's time, the Profiler, Running game and Level checks are not here ("Rules and limits"). It has not been run in a browser ("Not verified").
Code: `crates/tools/page-play/src/lib.rs` (`Game`), `src/trial.rs` (what is tried), `crates/apps/studio/src/play/browser_game.rs`, `src/web/shell/play.rs` (the bar, the keys, the asks), `src/web/run/game.rs` (`GamePicture`), `src/ui/screens/world/page_game.rs`, `src/play/page_sync.rs` (the edits), `src/play/try_it/page.rs`, `src/ui/screens/tag/page_trial.rs`, `src/ui/shell/page_facts.rs` (Changes), `src/ui/console/game.rs` with `game/page_wire.rs` (Console); `web/src/halo2/studio/play.ts` (`StudioPlay`, `Ready`), `web/src/halo2/studio/host.ts` (`startPlay`), `web/src/halo2/studioPlay.ts`, `web/src/halo2/gameSound.ts`, `web/src/halo2/gameWorker.ts`; `crates/apps/web-runtime/src/play.rs`. Tests: `crates/tools/page-play/src/tests.rs`, `crates/apps/web-runtime/src/play.rs`, `web/test/halo2/studioPlay.test.ts`, `web/test/halo2/folderImage.test.ts`.
Switch: none.

A person opens a level in the browser, presses Play and is in it as the Spartan, in the World. The game is the site's own ([web-runtime.md](../web-runtime/web-runtime.md)) in a worker beside Studio, on the disc image or game folder Studio has open. It plays what is open: the disc's level, the level with its edits, or a map made here. Nothing of the disc leaves the tab.

## How it works

```
 Studio (page's thread)              host.ts / play.ts               gameWorker.ts
 page_play::Game  -- Ask --> Request::Play, Game --> StudioPlay ----> web-runtime
        ^                                               |                 |
        +------ GameSays <-- play* events <-------------+<-- agent API ---+
 GamePicture <-- h2rStudioHost.frame() <-- newest ImageBitmap <-- frames -+
```

1. **Made ready.** When a disc image or a whole game folder opens, `Ready` starts a worker that lifts the game from it and keeps the module in this browser (`liftCache.ts`). The status bar says how far it is. The worker ends after it, and the lift's memory goes with it.
2. **Play.** `WebStudio::ask_start` makes the open map's changes as **Save patched copy** has them, saved or not, and hands them over. With none, and no saved geometry laid, the game opens the disc's own level (`play=<name>`). Otherwise the disc worker writes the whole map (`doc.save`) and the game reads it as the file handle `PLAY_MAP`, in the place of the disc's.
3. **The Spartan is put** where the way to play wants him, by `sim.state.set` once he is there: it is asked again every half second, for thirty.
4. **The picture** stands in the World in place of the level's.
5. **Stop** ends the worker. All the memory the game had goes with it.

### The ways to play

| Way | Starts | You are |
|---|---|---|
| **Walk here** | the level, with no game type | at the camera |
| **Play in Forge**, in place of Walk here on a [Forge map](#a-forge-map) | the game's own Forge on that map | at the camera |
| **Play a round**, **Play the mission** | the game type picked, or the mission | at **Spawn**: the level's own, the editor's camera or the placement that is picked |
| **Run the level** | the level, which never ends | out of it: 200 units over the camera, unseen, unhurt, with no HUD (`cheat.set`), as the game always makes one Spartan |

### Bots

A round takes 1 to 15 bots and their skill. They are peers inside the game's own process (`crates/live/bots/src/phantom.rs`), as in Studio's own game with bots, so they need no sockets: the runtime hosts the level as a System Link lobby on its in-memory sockets ([web-network.md](../web-runtime/web-network.md#sockets)) and they join it there. Where they can walk is built once for a level, in the game's memory, and the page's game stands still while it is. `Game` asks `session.status` until the round is in play, for up to 240 seconds, and says so when it is not.

### The picture

The game draws into an `OffscreenCanvas` of the World's own size in pixels. After each frame its worker hands the picture over (`transferToImageBitmap`, no copy), the host keeps only the newest, and Studio copies it on the GPU into a texture the World shows. It is one display frame behind at most and is never stretched. A canvas laid under Studio's would need a hole in every window over it, and menus and tooltips could not be drawn on it.

Studio does not draw the level itself while the game's picture shows. Through the Spartan's eyes the picture is all there is. From the free camera the World's tools stay over it, and `render.view.live` follows the camera.

### The keys

A press on the picture, or **Take controls**, gives the game the keyboard, the mouse and the pads. Escape gives them back, and so does leaving the tab. F5 plays, Shift+F5 stops, F6 pauses or goes on, and Shift+F6 goes on with the Spartan at the camera.

## Edits while it plays

What the open level and its tags have that the game has not goes to it, one call at a time (`page_sync::follow`, once a frame). The difference is worked out as the desktop does (`play/sync.rs`, `play/tag_diff.rs`), against what the game was started with and has taken since.

| Edit | Call |
|---|---|
| Things of a kind added or taken away | `world.placement.edit` |
| Rows of a tag's list | `edit.batch`, `moves` |
| Fields of tags and of placed things | `edit.batch`, `writes` |
| A placed thing whose record changed | `world.object.respawn`, so its object is made again |

- `edit.map` gives the epoch every call names. A game that is on another map refuses it.
- What only a start brings (new shapes, a structure's own data) waits, and is listed as **Next load**.
- **Changes** lists what was changed while the game ran, and keeps it or puts it back ([play-changes.md](../../tools/play-changes/play-changes.md)). Beside each it says what the game has: live, next load, or refused and why. **Restart** there starts the game with the level as it is edited.

## Trying a tag

**Drive**, **Fire** and **Damage** on a tag's page start the game in the grid room, a map the disc worker makes over the open level with its edits (`try.range`, [try-range.md](../../tools/try-range/try-range.md)). `page_play::Trial` makes the thing there and hands it to the Spartan, one call at a time. The picture stands in the tag's own pane.

- **Start over**, **Upright** and the parts of the stage are the desktop's own row (`trial_tools.rs`).
- The place is always the range. Standing it in the open level, and the effects on the ground and on the Chief, are the desktop's.
- A change to the tag is in the trial once it is ended and started again. The page says so.

## The console

**Console** at the foot runs HaloScript in the game that plays (`hs.eval`), with its names filled in (`hs.builtins`). It is the **Game** tab of the desktop's Console: `ui/console/game.rs` draws both, and what it reaches a game by is `game/wire.rs` there and `game/page_wire.rs` here. An answer is taken by its call's number, and a game that is started again begins an empty conversation.

## Interfaces

| Ask | Call to the game |
|---|---|
| Pause, Resume | `sim.mount {mounted}` |
| Walk here, Spawn | `render.view {reset}`, `sim.state.set {player, pos, yaw, pitch}` |
| Run the level | `sim.state.set {exact}`, `cheat.set` |
| Free camera | `render.view`, then `render.view.live` |
| Time of day | `render.sun {time}`, from the World's own hour |
| Anything of a screen's own | `Game::call_apart`, answered by `Game::answer` |

The calls go over a link inside the page (`pageLink`), by the agent API the desktop's game answers ([agent-api-wire.md](../../extensions/agent/agent-api-wire.md#the-browser-game)). No socket is opened.

## Rules and limits

- One game at a time. Opening another map stops it.
- The game keeps nothing: the person's saves and settings are neither read nor written.
- Loose maps, or a folder without `default.xbe` beside its `maps`, cannot be played: the game is made from it. Play says so.
- Play is off, with the reason, in a browser without WebGPU.
- **Level checks** start games of their own, and **Running game** and the **Profiler** read a game through the desktop's pairing (`play/pair.rs`), which holds a socket and a thread. They are not in the page.
- **Spawn** has no "Where I was": the page does not keep the Spartan's last place.
- A sun dragged off the day's path is not sent: the game keeps the map's.
- Studio keeps its own picture of the level in memory while the game plays.

### A Forge map

With a [Forge map](web-editor.md#a-forge-map) open, Play plays it in place of the level (`WebStudio::ask_start`).

| Way | How it starts |
|---|---|
| **Play in Forge** | `PlaySetup.forge`, with the variant's text as `forgeMap`. The game makes the disc's level with Forge's kit and opens the variant on it, as the desktop's `--forge --map-variant` does ([web-forge.md](../web-runtime/web-forge.md#a-start-in-forge)). A built map is never handed over for this: Forge would take it for a level of its own, and what is saved on it would be no map of the disc's |
| **Play a round**, **Run the level** | the variant is built into the disc's level for the game type (`crates/apps/h2-web/src/forge_variant.rs`) and handed over as a changed level is |

- What is saved in Forge is kept at once, and goes to ick.
- An edit made in ick while the game runs is in it after **Restart**.
- The wheel is the game's while it has the mouse: Forge's tools use it (`Held.wheel`).

## Not verified

- Everything in a browser: the start, the picture, its colours, the sound, the keys, the memory it takes and the time a first start takes.
- A made map, an edited level or the grid room opened by the browser's game.
- A round with bots, how long they take to find their way, and an edit taken while it plays.
- A Forge map opened in Forge, saved there and back in ick, and one played as a round.

## Related

- [web-editor.md](web-editor.md), [web-runtime.md](../web-runtime/web-runtime.md), [frame.md](../studio/frame.md)
