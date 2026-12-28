# Play in Studio's page

Status: Partly built. Bots, Forge's own tools, the game's own time held at the first tick, live edits while it plays, and Drive, Fire and Damage are not here ("Rules and limits"). It has not been run in a browser ("Not verified").
Code: `crates/tools/page-play/src/lib.rs` (`Game`), `crates/apps/studio/src/play/browser_game.rs`, `src/web/shell/play.rs` (the bar, the keys, the asks), `src/web/run/game.rs` (`GamePicture`), `src/ui/screens/world/page_game.rs`; `web/src/halo2/studio/play.ts` (`StudioPlay`, `Ready`), `web/src/halo2/studio/host.ts` (`startPlay`), `web/src/halo2/studioPlay.ts`, `web/src/halo2/gameSound.ts`, `web/src/halo2/gameWorker.ts`; `crates/apps/web-runtime/src/play.rs`. Tests: `crates/tools/page-play/src/tests.rs`, `crates/apps/web-runtime/src/play.rs`, `web/test/halo2/studioPlay.test.ts`.
Switch: none.

A person opens a level in the browser, presses Play and is in it as the Spartan, in the World. The game is the site's own ([web-runtime.md](../web-runtime/web-runtime.md)) in a worker beside Studio, on the disc Studio has open. It plays what is open: the disc's level, the level with its edits, or a map made here. Nothing of the disc leaves the tab.

## How it works

```
 Studio (page's thread)              host.ts / play.ts               gameWorker.ts
 page_play::Game  -- Ask --> Request::Play, Game --> StudioPlay ----> web-runtime
        ^                                               |                 |
        +------ GameSays <-- play* events <-------------+<-- agent API ---+
 GamePicture <-- h2rStudioHost.frame() <-- newest ImageBitmap <-- frames -+
```

1. **Made ready.** When a disc image opens, `Ready` starts a worker that lifts the game from it and keeps the module in this browser (`liftCache.ts`). The status bar says how far it is. The worker ends after it, and the lift's memory goes with it.
2. **Play.** `WebStudio::ask_start` makes the open map's changes as **Save patched copy** has them, saved or not, and hands them over. With none, and no saved geometry laid, the game opens the disc's own level (`play=<name>`). Otherwise the disc worker writes the whole map (`doc.save`) and the game reads it as the file handle `PLAY_MAP`, in the place of the disc's.
3. **Walk here.** The Spartan is put at the camera by `sim.state.set` once he is there: it is asked again every half second, for thirty.
4. **The picture** stands in the World in place of the level's.
5. **Stop** ends the worker. All the memory the game had goes with it.

### The picture

The game draws into an `OffscreenCanvas` of the World's own size in pixels. After each frame its worker hands the picture over (`transferToImageBitmap`, no copy), the host keeps only the newest, and Studio copies it on the GPU into a texture the World shows. It is one display frame behind at most and is never stretched. A canvas laid under Studio's would need a hole in every window over it, and menus and tooltips could not be drawn on it.

Studio does not draw the level itself while the game's picture shows. Through the Spartan's eyes the picture is all there is. From the free camera the World's tools stay over it, and `render.view.live` follows the camera.

### The keys

A press on the picture, or **Take controls**, gives the game the keyboard, the mouse and the pads. Escape gives them back, and so does leaving the tab. F5 plays, Shift+F5 stops, F6 pauses or goes on, and Shift+F6 goes on with the Spartan at the camera.

## Interfaces

| Ask | Call to the game |
|---|---|
| Pause, Resume | `sim.mount {mounted}` |
| Walk here | `render.view {reset}`, `sim.state.set {player, pos, yaw, pitch}` |
| Free camera | `render.view`, then `render.view.live` |
| Time of day | `render.sun {time}`, from the World's own hour |

The calls go over a link inside the page (`pageLink`), by the agent API the desktop's game answers ([agent-api-wire.md](../../extensions/agent/agent-api-wire.md#the-browser-game)). No socket is opened.

## Rules and limits

- One game at a time. Opening another map stops it.
- The game keeps nothing: the person's saves and settings are neither read nor written.
- A game folder and loose maps cannot be played: the game needs the disc image. Play says so.
- Play is off, with the reason, in a browser without WebGPU.
- **Bots** join a game through System Link, which reserves UDP sockets (`Network::reserve`). A page has none, and the game's network has no loopback of its own.
- An edit made while the game plays is in it after **Restart**.
- **Run the level** leaves the free camera; the game still puts a Spartan at a spawn.
- A sun dragged off the day's path is not sent: the game keeps the map's.
- Studio keeps its own picture of the level in memory while the game plays.

### A Forge map

A variant plays as Slayer on the disc's level, built with the open variant before it starts (`crates/apps/h2-web/src/forge_variant.rs`, [web-editor.md](web-editor.md#a-forge-map)). Nothing is placed or saved from inside the game.

## Not verified

- Everything in a browser: the start, the picture, its colours, the sound, the keys, the memory it takes and the time a first start takes.
- A Forge map played.
- A made map or an edited level opened by the browser's game.

## Related

- [web-editor.md](web-editor.md), [web-runtime.md](../web-runtime/web-runtime.md), [frame.md](../studio/frame.md)
