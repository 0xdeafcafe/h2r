# Theater: watching a film in the game

Status: Partly built. The film library, the film page, the controls, the playback bar, the pause menu, the recording of every game and the Live film routes are built. The full-fidelity state track is recorded. Watching a film from it is written but not connected (`StateWatch` has no caller), so Watch plays a film by exact replay.
Code: `crates/extensions/game-theater/src/theater.rs` (`Session`), `crates/extensions/game-theater/src/theater_ui/` (the library, film page, bar and pause menu), `crates/extensions/game-theater/src/theater/camera.rs` (the camera rig), `crates/engine/hud-kit-core/src/views/theater.rs` (the bar's HUD). Tests: `crates/extensions/game-theater/src/theater/tests.rs`, `crates/extensions/game-theater/src/theater_ui/`.
Switch: [`H2_THEATER_*` and `film-autorecord`](../../runtime/switches.md).

There are two products. Both read a game that was recorded once, and they share one game clock, one event model and keyframe-then-forward seeking.

| | **Viewer** | **Theater** |
|---|---|---|
| Where | the browser | the game |
| For | stats: players, kills, scrubber, killcam | watching a game back, Halo 3 style |
| Drawn by | the web level renderer | the native renderer |
| Reads | the spectator track (low fidelity) | the film's state track (full fidelity) |
| Camera | orbit, follow, free fly, first person from aim | free camera, any player's third person, the recording player's first person |
| Runs a simulation | no | no |
| Page | [web-viewer.md](../web/web-viewer.md) | this page |

```mermaid
flowchart LR
  G[game being played] --> R[recorder]
  R --> F[".h2film: start, state track (SPEC), digests"]
  R --> S[".h2stats: events, scores, poses"]
  S --> V[Viewer in the browser]
  F --> T[Theater in the game]
  F -. same clock, same events .- S
```

| Part | State |
|---|---|
| Viewer, spectator track (chunks, H2AR archives), the stats stream | built ([replay-fidelity.md](../web/replay-fidelity.md)) |
| Film container (`.h2film`, `.h2stats`), recording every game, Live upload | built ([film-format.md](../film/film-format.md)) |
| Library, film page, controls, bar, pause menu | built (below) |
| Watch in the running game | built, plays by exact replay |
| State track (`SPEC`) | recorded with each film ([theater-design.md](theater-design.md)) |
| State playback | written (`theater/state_watch.rs`), not connected |
| First person of any player | design, after the seats port (S1) lands |

## What Theater plays

Theater plays a film from recorded state and sim events, never by running the simulation again. The recorder writes a 30 Hz state track beside the game start; playback builds each frame's scene from it, and the native renderer draws it ([theater-design.md](theater-design.md)).

| Track holds | Why |
|---|---|
| every object's transform, kind, tag, parent and animation channels | the scene, with no simulation behind it |
| players | the roster, the recording player's view, names and colours |
| sim events | kills, damage, pickups, deaths, objectives |
| every effect and sound start, with its seed and inputs | particles step at the fixed 30 Hz tick, so a seed gives the same sparks at any display rate |

Objects and events stay exact across builds. Cosmetics stay exact until the particle code changes. Exact input replay (`NETR`, `RAND`, `HASH`) is kept as a determinism test only ([film-format.md](../film/film-format.md#determinism-and-verification)).

## Playing the state track

`theater_state::Playback` steps the track's frames at 30 Hz and the particles from each start's seed; `extensions/game-theater/src/theater/state_watch.rs` turns each display frame into the scene the renderer draws.

```
display frame -> Playback::advance -> sample -> Rig::camera -> set_view
                                        |                        |
                                        +-- scene::scene --------+
                                              |  objects: Models, sparks: Particles
                                              v
                       scene_step::publish_with -> renderer
```

| Piece | Where | Reads |
|---|---|---|
| Effect definitions | `theater/effect_defs.rs` (`MapEffects`) | the map's tags in guest memory: the effect's first event, its systems and emitters, through `Tags` as the stepper's `Retail` space |
| Particle inputs 12 and 13 | `Playback::set_view` | the position, forward and up of the `RenderCamera` the last frame drew with |
| Scene submission | `render_bridge::scene_step::publish_with` | nothing of the guest: the caller builds the scene with the step's builder and the step seals and announces it |

Named gaps: the effect's later events (the event clock `0x17add0` times them, so only the first event's systems start), a start's systems are ticked for the first event's run and start at once, without the pause the game draws before it (event `+0x08`/`+0x0c`; the stepper has none; the event time `0x1792b0` and the location walk `0x178c80` are `sim_effects::particle::{stepper, walk}`; the place record `0x178bc0`, the system colour `0x175a80` and the event duration, drawn at the start, are `sim_effects::particle::{walk, colour, stepper}`; a start has the effect's locations placed on the object's node matrices when `EffectDefs::locations` answers them (the effect's marker names found in the object's model, `0x178360`), and otherwise the one location at its place with no marker nodes, so a mode-1 system takes it by a logged gap; `EffectDefs::locations` has no loader yet, and the interface's colour slots are `Env::tint`, which the theater bridge does not answer, so a system keeps its colour), shape 8 particles that need the ground expire (no collision world in playback), child systems' particles are not drawn (they have no looks), and a seek replays its starts with the present view. Birth events and death effects are not started twice: the film records those starts. The watch still plays by exact replay until the object `Models` (the renderer's mounted geometry and part rows) and the level's world view feed this scene; see [sim-effects.md](../../engine/sim-effects/sim-effects.md#emitter-step-and-birth-tail).

## What the recorder adds

The recorder writes three things beside the game's own play, and changes nothing the game does.

| Written | Where | Read by |
|---|---|---|
| the state track, in keyframes and deltas | `SPEC` in the film file (design) | Theater |
| the game start, the per-update actions and a digest per tick | the film file | the determinism test |
| events, scores, poses | the stats container | the Viewer, Live, the stats ledger |

`h2 play` records every game into the library ([film-format.md](../film/film-format.md#recording-every-game)). A film being watched is not recorded.

## In-game Theater

Select **THEATER** between **System Link** and **Settings** on the main menu. The main menu and **Game Setup → Theater** in the post-game party lobby open the same library for the controller that selects it. Left and Right switch between the **Recent**, **Saved** and **Clips** tabs from any row. The active tab and its film count sit above the list and the details pane.

| Part | Behaviour |
|---|---|
| Filters | **Sort**, **Map** and **Game type** are the first rows, each with its value. A opens a picker dialog; Left and Right never change a value. **All** clears a filter. |
| List | 13 rows. Up and Down stop at Sort and at the last film (no wrap). The library opens before its films are read; `list_class::bind_rows` gives new rows to item widgets, and `Rows::wraps` clears the list's wrap flag (`+0x7c`). |
| Row | the level's name as the game shows it and the game type, or the clip's title |
| Details | map picture, date, running time and match information for the highlighted row; an empty library explains how to record, save or mark a clip |
| Geometry | `crates/extensions/game-theater/src/theater_ui/pages.rs`; preview samples include an empty library and a scrolled 25-film list |

| Tab | Holds |
|---|---|
| Recent | the newest 25 unsaved local games plus the signed-in account's unsaved games; `h2 play` records each game as a film of its own |
| Saved | local and account pins; **Save** or **Unsave** moves a film between Recent and Saved |
| Clips | local in/out ranges and clips the account authored |

Local films and authored clips offer **Delete** with a second press to confirm. The selector takes its data from `film::Library` and the Live listing (`game::theater_ui::adapter`); older recordings can leave fields blank.

### The film page

A on a film opens its lobby: actions (Watch, Save, Delete, Share, Copy Link) and facts on the left, the map picture and player list on the right. The list shows the scoreboard, else the film's roster, ten players a page in two columns with team name (else score) beside each name; team games sort by team. Left and Right page. With no players it reads "Player list unavailable."

An unavailable film has no **Watch** action and shows the reason in the status line, including a film an update retired (below). **Watch** appears for playable films and host films awaiting their first download. End Film returns to the film page.

### Films an update retired

A film replays only on the simulation hooks it was recorded with (`compatibility::hook_digest`). A change that adds, removes or reorders a hook on the simulation retires every film recorded before it.

| Step | Where |
|---|---|
| Each game the player starts writes its hook digest to `<data>/films/.simulation-hooks`. Film players, replays and light hosts write none | `boot` after the plan, `film::installed::write_hooks` |
| Theater's list and `theater.compat` mark a film whose digest differs unavailable, with "Recorded before a game update changed how matches play, so this version can't replay it." | `Installation::check`, `LibraryEntry::predates` |
| Studio's Films page shows the same reason in place of **Watch film**, and `film.open` refuses the film | `app::films::retired` |
| A root no game has run on judges no film by its hooks. A film that still reaches a player with other hooks is refused there with the same sentence | `Session::set_simulation_hooks`, `Play::check_build` |

### Controls

Every pad drives the film, including the desktop's player one: the first physical pad merged with the keyboard (`theater_ui::overlay::Gate`). The layout is Halo 3's Theater. Theater's controls are read by the host and never reach the game.

| Pad button | Action | Keyboard and mouse |
|---|---|---|
| A | Play or pause | Space |
| B | Cancel an active jump | Escape |
| X | Mark clip in, then out | X |
| Y | Cycle camera | C |
| LB / RB | Previous / next player | Up / Down |
| LT / RT | Slower / faster (0.25×, 0.5×, 1×, 2×, 4×) | `[` / `]` |
| D-pad Left / Right | Seek back / forward: tap 5 s, hold 30 s | Left / Right, or click the timeline |
| D-pad Down | Step one tick while paused | `.` |
| D-pad Up | Save a screenshot | F12 |
| Back | Toggle transport and scoreboard | H |
| Start | Open the pause menu | Escape |
| Left stick | Fly; forward / back changes orbit radius | W / A / S / D, mouse wheel |
| Right stick | Look in Fly or Orbit | Hold right mouse button and drag |
| L3 / R3 | Fly down / up | Q / E |
| L3 + R3 | Toggle game HUD | J |
| D-pad Up / Down, A, B | Pause menu: move, choose, back | Up / Down, Enter, Escape |

The bar's legend follows the last device used: a key press shows keycaps (`theater_ui::playback_icons`), a pad press the pad's buttons. Skip taps within 250 ms of one another accumulate into one jump. Cancelling a jump returns to its departure tick and holds there. While paused the game runs no tick and keeps drawing frames, so a camera change shows at once.

### Cameras

One camera rig serves every film (`theater::ReplayCamera`): mode, subject seat, pose, orbit radius and field of view. It survives seeks and shows in `theater.state`.

| Mode | Shows | State |
|---|---|---|
| Default | the recorded view | built |
| Fly | a free camera from the first available player | built |
| Orbit | circles the selected player | built |
| Follow | over the selected player's shoulder | built |
| First person | the recording player's own view | built for the recording player |
| First person, any player | a playback-only function that builds another seat's first-person view | design, after S1 |

The camera, its field of view and HUD visibility carry across a seek. Roster controls cycle the available players. Screenshots omit the bar, the menu and the host pages and are written under `<data>/films/screenshots`.

### Who draws what

The host owns the film's controls (`theater_ui::overlay::Session`); what shows them depends on whose picture the film is.

| Screen | Film with the game's picture (recorded with a player) | Film with no game picture, `h2 theater play` |
|---|---|---|
| Film library, film page | game list classes on the `theater.films` and `theater.film` tags (`theater_ui::pages`) | same |
| Playback bar | the game's HUD: HUD kit HUD `theater` (`content/core/huds/theater.hud.yaml`) | host page (`playback_page::bar`) |
| Pause menu | game list class on the `theater.pause-menu` tag (`theater_ui::pause_screen`) | host page (`playback_page::Menu::spec`) |
| Pause menu pickers | the kit's picker dialog (`kit.picker.game`) over the menu | host page |
| Loading panel | host page (`playback_page::loading`) | host page |

The host page is a `ScreenSpec` drawn over the picture by the window (`Theater::host_page`, `app::theater_overlay`). It stays where the game has nothing to draw with: a film player process installs no Theater screens, and a map whose player HUD takes no kit widgets (a campaign map) has no `theater` HUD. `ui.screen` reports the host's model in every case (`Theater::playback_page`).

### The playback HUD

The game's HUD code draws the bar with the disc's HUD font and its battery strip (`hud_kit_core::views::theater`, fed by `theater_ui::hud::publish` from the host's pump, so a paused film's HUD still follows the viewer).

| Element | Kit kind | Shows |
|---|---|---|
| `theater.status` | text | `PLAYING 2:26 / 8:26`, the speed when it is not 1x |
| `theater.rail.0`, `theater.rail.1` | meter | the film's two halves; the gap is its middle |
| `theater.view` | text | camera and subject; a jump's target, the marked range, a divergence or the reason a film cannot play |
| `theater.hints` | prompt | the pad's buttons, or the keys after a key press |
| `theater.notice` | message | a notice (a saved screenshot, a saved film) in the game's notification list |

The rail has no kill or bookmark marks and no shaded clip range (the view line reads `Clip 2:26 - 2:34`). The bar is hidden with the player's HUD (L3 + R3, a dead player). A click on the rail seeks through its two strips (`hud::rail_fraction`). A screenshot holds the bar and the menu off the picture for 400 ms first (`Session::take_screenshot`).

The host's bar shows the current and total time, requested and achieved speed, camera and subject; its timeline uses the adjacent stats file for kills. Without a stats file playback still works and the pause menu says no match stats are available.

- During a jump the rail highlights progress toward the target.
- The marked range is shaded from the in mark to the out mark, or to the playhead until the out is set.
- A completed range is saved to Clips as "Clip N" (N counts the film's clips) and loops when watched (`adapter::Clip::title`).

### The pause menu

The menu offers **Resume**, **Restart Film**, **Change Player**, **Camera**, **Take Screenshot**, **Mark Clip**, **Export Clip**, **Save Film**, **Share** and **End Film**. A or Enter on a row opens its picker; B or Escape closes it and returns to the row. The playback window captures these inputs before the replayed game sees them.

The game's menu mirrors the host's (`playback_page::Menu`): the game reads neutral pads, so no press reaches its screen. Each UI update the driver (`theater-pause-driver`) takes one step toward the host's model: open the screen, move its cursor (`LIST_SET_ROW`), open the kit's picker, move the picker's cursor, or close either (`pause_screen::Mirror::step`). The game's menu lists the rows; the scoreboard beside them is on the host's page only.

### Pages and previews

The library uses the retail settings list beneath a tab strip and preview. The film page uses the pregame lobby's action skin, text and row spacing. Both resolve map art from the multiplayer and campaign UI level lists, and the corners of the preview frame stay visible when a map has no picture. The game and the editor preview use the same page model ([UI builder](../../extensions/game/ui-builder.md), [editor](../../apps/studio/editor.md)).

Offline samples are `theater.films`, `theater.film`, `theater.playback` and `theater.pause-menu` in `h2 ui preview`: jumping, divergence, unavailable, empty and filtered states, a summary with no recording, a roster-only film and a two-page roster. The main-menu selection dialog reports `kit.picker` through `ui.screen`. The menu and playback window use [the Theater agent methods](../../extensions/agent/agent-api-modes.md#theater-transport).

## Playing in Studio

Studio plays a film in its one game session with `h2 theater play <film> --editor [--editor-size <W>x<H>]` (`crates/apps/cli/src/theater_cmd.rs`, Studio's `play::launch::Launch::film`). The player's window is hidden and owned by Studio: it keeps running when it loses focus, opens at the size of Studio's picture, and quits when Studio does (`PARENT_ENV`, `watch_parent`). Studio shows its picture through `render.picture` and drives it with the `theater.*` methods. Like `h2 play`, `h2 theater play` builds the image under `--out` before it starts when none there is current for this `h2` and disc; `theater.speed` takes 0.25 to 8 there as everywhere ([films.md](../../apps/studio/films.md)).

## Sharing and the web

| Action | Result |
|---|---|
| **Share** | uploads the film and its stats stream once and gives a link ([sharing](theater-design-recording-playback.md#sharing-through-live)) |
| A link on the web | opens the Viewer; **Open in Halo 2** opens the film in the game ([the link](theater-design-recording-playback.md#the-link-between-the-web-and-the-game)) |
| Live films | `GET /v1/games/{id}/film` streams the private recording to participants ([Live API](../live-server/api/live-api-theater-stats.md#theater)) |

## Related

- [theater-design.md](theater-design.md): the state track, playback and the determinism test
- [film-format.md](../film/film-format.md): the files; [input-film.md](../film/input-film.md): the exact-replay encoding
- [web-viewer.md](../web/web-viewer.md), [replay-fidelity.md](../web/replay-fidelity.md): the Viewer and its track
- [films.md](../../apps/studio/films.md): Studio's film player and screenshot viewer
- [theater-research.md](theater-research.md): Halo 3 and the retail engine facts the design rests on
