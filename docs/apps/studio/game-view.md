# The game view: the game's picture inside Studio

Status: Partly built. The frame feed (`render.picture`, GV1), the Game panel (GV2: the ring's picture of the session's game, `game.status`, `game.snapshot`), the editor-mode game (GV3, below: the flag, the hidden-window picture, the suppressed pause menu, `game.start`, `game.stop`, F5 through `game.play`), the one session resolver ("The one session"), the cameras (GV5, `game.camera`: Player, Free and Editor on `render.view`) and the editor-mode overlays (`debug.view` and the selection's `editor.marks`, below) are built; input is not. F5 and `game.start` start the editor-mode game and the panel shows its picture. A game over `tcp://` has no picture in Studio yet: the JPEG stream is not decoded. Editing in the panel is built (PM5: click to select, the gizmo over the picture; "Editing in the panel"). Input capture is built (GV4: Play captures keyboard, mouse and gamepad as `input.pad`; Escape releases; "Input"). Bots are built (PM3: `--bots N`, `bots.add`, `bots.remove`; "Bots"). Pop out is built: the panel moves into Studio's Game window and snaps back (`game.placement`; "Pop out").
Code: built in `crates/extensions/agent/src/picture.rs` and `crates/extensions/agent-proto/src/picture.rs` (the frame feed, `render.picture`) and in Studio's `crates/apps/studio/src/play/picture.rs` (the ring reader), `src/app/game_window.rs`, `src/ui/game_window.rs` and `src/main.rs` (`GameWin`: the Game window), `src/ui/game_view.rs` (the panel's texture), `src/play/session.rs` (the session resolver), `src/api/game.rs` (`game.status`, `game.snapshot`, `game.start`, `game.stop`, `game.camera`) and `src/api/game_link.rs` (`game.list`, `game.connect`, `game.disconnect`, `game.play`, `game.edit`, `game.control`, `game.settings`); and, for GV3, `crates/apps/cli/src/play_cmd/editor.rs` (the flag, its refusals and `NoStart`), `crates/apps/app` (`AppConfig::hidden`), Studio's `play/launch.rs` (`Launch::editor`), `play.rs` (`start_own`, `OwnGame`) and `play/pair.rs` (`Request::StartOwn`); for GV5, Studio's `play/camera.rs` (`Sync`, the policy; `Play::drive_camera`, once a frame), the Game panel's camera picker in `ui/play.rs` and `game.camera` in `api/game.rs`; for the overlays, Studio's `play/overlays.rs` (`Sync`; `Play::drive_overlays`, once a frame), the panel's overlay menu in `ui/play.rs`, and the game's views in `crates/extensions/agent/src/debug_views/debug_static.rs`; input (GV4) is planned in Studio's `play` and `ui` modules. Tests: `studio::play::session::tests` (the resolver), `studio::play::tests::a_second_game_never_replaces_the_live_session`, `studio::play::tests::a_reconnect_to_another_process_ends_the_session_and_its_pending_writes`, `studio::play::tests::the_one_running_game_is_offered_and_never_connected_on_its_own`, `studio::api::tests::game_tests` (session status, stop refused when not owned, start and stop), `studio::play::camera::tests`, `studio::play::overlays::tests`, `agent::debug_views::debug_static::tests` (spawn points, netgame flags, nav), `cli::play_cmd::editor::tests` (the Start gate), `cli::play_cmd::tests::play_parses_the_editor_flags`, `studio::play::launch::tests` (with `find_h2_follows_a_symlinked_editor_to_its_build` and `a_level_that_fell_back_to_the_menu_is_said_in_the_editors_words`), `studio::play::tests::a_held_launch_finishes_without_resuming_the_engine`, `game_render::render_agent::picture::tests`, `studio::play::picture::tests`, `headless::tests::the_game_panel_shows_the_picture_and_its_stall`; for Pop out, `studio::app::game_window::tests` (the placement, close as snap back, session.json, the focused surface), `studio::api::tests::game_tests::placement_is_refused_without_a_window` and `studio::api::tests::game_tests::placement_moves_the_picture_and_keeps_its_one_subscription`; editing in the panel in `ui/game_view.rs` (`click_picture`, the picture gizmo) and `viewport.rs` (`pick_click`, `gizmo_action`, `ViewportView::picture_gizmo`).
Switch: none.

Studio has a **Game** panel that shows a running game's own frames, live.
Studio holds **one game session** at a time. A session is a game process
Studio acts on, obtained one of two ways: **launched** (Studio starts a
game of its own in editor mode on the map open in Studio) or **connected**
(an agent attaches Studio to a game someone else started, with
`game.connect`: the UI has no control for it). Either way the panel,
F5, edits, the camera, Stage, the mirror and `vr.*` all resolve the same
session. The game is always another process; only its frames and Studio's
input cross. The rule that must hold: process origin decides what Studio
may do to a game. Studio launched it, so Studio may stop it, replace its
map and edit it from the first frame. Someone else started it, so Studio
watches it, edits it only under the pairing's existing consent
([live-mirror.md](../live-mirror/live-mirror.md)) and never ends it.

#On campaign maps, **Test mode** offers **Full mission** and **Campaign walkthrough**. The walkthrough runs mission scripts with AI and cinematic presentation suppressed. A script that waits for those systems may stop advancing.

## The one session

| Part | Contract |
|---|---|
| Resolver | `play::session::Resolver`, on the app's bridge. One `Session {origin, endpoint, pid, nonce}` or none. `game.start`, `game.connect` (agents only) and F5 begin it; a disconnect, a lost link that cannot reconnect or the game's exit end it. Everything that acts on "the game" reads it from here |
| Launch or connect | Nothing starts a game for the map view: Play (F5, Run mission, Start round) is the only way in, and boots the game on the open level the first time ([Play and the warm game](#play-and-the-warm-game)). An active test keeps running as Studio switches tabs. Launch failures appear alongside the run action. The agent API offers `game.start`, `game.list`, `game.connect`, `game.disconnect` and `game.stop`. |
| Lifecycle rights | `Rights {stop, replace_map, edit_at_start}`: all true for a launched game, all false for a connected one. `game.stop` ends only a launched game. Stage and a map switch use the map authority of a launched game; a connected game keeps its map, and the user opens its map in Studio or ends the connection and starts a managed game. Closing Studio follows the same rule: it stops what it launched and releases what it connected to |
| Instance | the `nonce` names one process lifetime in this Studio. A new link is a new nonce; a reconnect of the dropped link keeps it only when the process behind the socket is the same (`Resolver::same_process`: the pid from `<pid>.sock` or the child Studio holds). A socket answering from another process ends the session |
| Stamps | work queued for a session (a preview job, pending writes) carries a `Stamp {nonce}`; `Resolver::admits` refuses it once the session ended or became another. A reconnect to a different process therefore cannot retarget what was queued for the old one |
| F5 | `Resolver::play_route`: a connected session is focused or resumed; a starting or reconnecting one absorbs the press (a second F5 is refused as "wait for the game link"); with none, this document's game starts |
| Access | a launched game opens in Edit; a connected game opens read-only (View). `game.edit {enabled: true}` grants the solo edit lease once; the document can change locally in View and nothing is sent. Edit starts with the selected draft operation and never drains unrelated pending edits ([realtime-edits.md](realtime-edits.md)) |
| Batch workers | a `playtest.*` worker (`h2 sim batch`) is never the interactive game: `Resolver::mark_worker` names its pid or socket and the finder, `game.list`, F5's pairing step and `game.connect` skip it |
| One picture | the Game panel, `game.snapshot` and the Game window read one `render.picture` ring subscription (`Bridge.picture`). Moving the panel between the dock and the Game window keeps the session, its camera, pause, stream and input capture; only the surface changes ("Pop out") |

`game.status` returns the session with its origin, rights, access, endpoint,
map, tick and placement beside the link and the picture
([agent-api-pairing.md](agent-api/agent-api-pairing.md)).

### The grip edit

The Game panel's **Grip** section edits the contact of the weapon in the right
hand in a running game, with no rebuild (`play::grip`, `game.grip`). It opens
`content/vr/grips/shotgun.grip.yaml`, a `vr-grip` item
([vr-head-look.md](../../extensions/game/vr-head-look.md#editing-the-grip-live)).

| Part | Contract |
|---|---|
| Lease | A drag sends `vr.grip.set` through the one session only in Edit (`game.edit {enabled: true}`). In View it moves the shown value and sends nothing. It never equips, never flushes Pending and never turns View into Edit |
| Drag | One call in flight. Further motion replaces the queued value; the newest is sent on the answer, and the release sends the final value. The calls name the map, the weapon's full path and the generation the last answer gave (`base`) |
| Undo | One drag is one step. Returning to the item's stock contact sends `vr.grip.reset`; any other step sends `vr.grip.set`. Undo is local in View |
| Refusal | `stale_generation` adopts the game's generation and sends the newest value once more. Any other refusal stops the queue and shows its reason; the game keeps its last good grip |
| Save | Writes the package file, keeping its leading comment. It never touches the game; the game's stock stays the measured table until the packaged table is read in a later change |

`game.grip {op}` drives it for agents: `open {path?}`, `begin`, `drag
{contact_cm: [x, y, z]}`, `end`, `undo`, `save` and `status` ([agent-api-pairing.md](agent-api/agent-api-pairing.md)).

### Enable VR

**Engine → VR** opens the VR editor ([vr-editor.md](vr-editor.md)): graphics, the headset stream, the body view, the weapon hold, keys and record, with the controls below folded under **Session and rig**. Choose the content stage or
a Halo 2 scenario in **Test scene**, then start the test. Studio remembers
the selected scene in the active data root and leaves the editor's open
scenario in place.


The Game panel's **VR** section turns the one game's headset service on and
off without a restart (`play::vr`, `game.vr`).

| Part | Contract |
|---|---|
| Enable / Disable | `vr.stream.start` / `vr.stream.stop` through the one session. The process, map and session stay; the section shows the game's pid, port and whether a pose is held. Disable also releases the headset's input |
| First USB pairing | After Enable, `adb reverse tcp:8771 tcp:8771` runs off the UI thread. No `adb` on the PATH, no device, an unauthorised headset or a mapped port is a named line and the service stays open (`lan: true` skips adb) |
| Rig controls | Head yaw, pitch and height and a hands toggle post one `vr.pose.set` (head, derived eyes, both hands). The game holds a pose for a second, so a rig is re-sent to keep it. A recordings picker (`vr.recordings`) and **Replay** / **Stop replay** feed one of the owner's recorded headset sessions through the game's pose path (`vr.replay`, `vr.replay.stop`); after Stop the section shows the hand ray's aim error against the reticle ([agent-api-input.md](../../extensions/agent/agent-api-input.md#recording-and-replay-the-owners-headset-motion-through-the-real-game-code)) |
| Screenshot | The **Screenshot** menu takes **Wide shot** (a picture from the head's centre eye that is not VR: one image, no lens split, a 150 degree fisheye by default), or **Eyes**, **Left** or **Right** as the headset draws them. Each is one `vr.capture` ([the wide view](../../extensions/agent/agent-api-input.md#vrposeset-vrcapture-and-vrrig-the-rig-without-a-headset)), and the PNG shows in the section with **Reveal in Finder** (`open -R`) and **Copy** (the picture on the clipboard, macOS) under it. **F12** takes a wide shot while the Game panel has focus. The menu's **Wide shot settings** are a field of view (90 to 200 degrees, 170 for panini and rectilinear), a projection (fisheye, stereographic, panini, rectilinear), a size and two switches (level horizon, HUD in the picture); they are kept in `studio/vr-wide.json` in the agent cache (`play::vr::shot`). A game whose renderer draws no cube faces answers the wide shot with a named refusal |
| Cable loss | The section polls `vr.stream.status` once a second. A headset pose that was held and goes away is named released; the game side releases it when the last posting connection closes. The service stays open for the headset to return |

`game.vr {op}` drives it for agents: `enable {lan?}`, `disable`, `pose
{yaw_deg?, pitch_deg?, head?, hands?}`, `capture {view?, fov_deg?, projection?, size?, level?, hud?}` (`view` is `eyes`, `left`, `right` or `wide`; a wide setting left out is the default, not the menu's), `recordings`, `replay {file}`, `replay_stop`, `perf` and `status`
([agent-api-pairing.md](agent-api/agent-api-pairing.md)). The section is part
of the Game panel, so it is drawn under the panel's four gate fixtures
([ui-quality-gate.md](ui-quality-gate.md)); it shows only while paired.

#### Performance

With VR on, the section's **Performance** fold (`ui::play::vr_perf`, data in
`play::vr_perf`) charts the game's `vr.stream.status` `perf` block and
`timing` ([vr-head-look.md, "Performance profile"](../../extensions/game/vr-head-look.md#performance-profile)).

| Part | Contract |
|---|---|
| Headline | fps, latency (pose to photon when the headset reports its times, else the game's pose-to-socket median), Mbit/s, drops a second; codec, per-eye size, target rate, route, keyframes |
| Charts | a sparkline per metric over the last 60 s (game and headset fps, latency, bitrate, drops, jitter, ack round trip, game CPU, send backlog) with its latest, mean and max; a metric nobody reports is listed as not reported |
| Stages | one stacked bar of the six stage medians (`draw`, `gpu`, `readback`, `copy`, `encode`, `send`), then a row per stage with its median bar and a tick at its p95 |
| Bottleneck | the stage with the largest median, named with it |
| Counters | inbox replaced, ring skipped, eye frames skipped, queue drops, send stalls, backlog, encoder queue, frame interval p50/p99, process CPU by thread role, resident memory, headset decode and display |
| Record / Copy summary | **Record** writes each sample as one JSON line `{t_ms, status}` (the whole status) to `<data root>/studio/vr-perf/vr-perf-<unix seconds>.jsonl` until **Stop record**; **Copy summary** puts per-metric now/mean/min/max/p95, the stage table and the bottleneck on the clipboard |

The poll is once a second as before. While the fold is drawn, or a record
runs, or an agent read `perf` in the last 30 s, it is twice a second and each
reply is kept in a 60 s window; with none of those nothing is kept.
`game.vr {op: "perf"}` answers the window: `series` (a value per sample,
`null` where not reported, per metric key: `fps`, `headset_fps`,
`latency_ms`, `mbps`, `drops_per_s`, `jitter_stddev_ms`, `ack_rtt_ms`,
`cpu_percent`, `backlog_kb`), `stats` (latest, mean, min, max, p95), `t_ms`,
`latest` (the newest `perf`, `timing`, `stream`), `bottleneck` and `recording`.
The first read arms the window, so ask twice.

### VR bench

The Game panel's **VR bench** section tunes how a weapon is held while the
screen shows the body holding it, with no test cycle (`play::vr_bench`,
`vr.bench.*`). It shows while paired, under **Player**. It sends through the
one session and never builds anything.

| Part | Contract |
|---|---|
| Weapon | A picker of the weapons in `content/vr/grips` (the item's file name, with its class: one hand, two hands, or shoulder when its grip has a shoulder contact). A pick is `sim.give` to `player.0`; the pick's class is the class every hold below applies to |
| Mirror camera | A switch. On, a `render.view` follows the player's unit, 2.5 m away and 35 degrees left of where the player faces, 1.5 m up, looking at the chest, so the picture shows the body and both hands on the gun. It is re-sent at most every 50 ms and only when the player moved. While it is on the panel's own camera sends nothing. Off sends `render.view {reset: true}` |
| Motion | Live headset, Recording (`replay` on the wire) or None. A recording is picked from `vr.recordings`, with a speed (0.1 to 8) and **Play recording** and **Stop recording** (`vr.replay {file, speed}`, `vr.replay.stop`). Leaving Replay stops a running one |
| Hold | Sliders for the support hand's reach (`hand_aim.fore_grip_in_m`, `fore_grip_out_m`), the shoulder (`arm_ik.shoulder_in_head`) and the aim filter (`hand_aim.min_cutoff`, `beta`). Each change is `vr.tuning.set` of the whole tuning: the one the game held when the bench first read it (`vr.tuning`) with these five fields replaced. A value the game cannot run on (`in` above `out`, a cutoff of 0) is refused in the section before it is sent |
| Save | Writes the set in force into `content/vr/tuning.vr.yaml` (`workspace::vr_tuning::set_fields`): the five values change, every other line and comment stays, and the result must still read as a `vr-tuning`. The item holds one set, so saving another class replaces these values |
| A/B | Each class keeps two sets, **A** and **B**, both starting as the game's tuning, and one is in force. The A/B control puts one in force and sends it; **Copy to the other set** makes B a copy of A or the reverse. The sliders edit the set in force |
| Verdict | **Better**, **Same** and **Worse** judge the set in force against the other. Each appends one line to `content/vr/bench/verdicts.jsonl`: `{weapon, class, a, b, active, choice, note?, recording, t}`, `a` and `b` the two sets, `recording` the replayed file or null, `t` milliseconds since the epoch |

The hold is global in the game: the tuning has no weapon-class field, so the
bench keeps one pair of sets per class and sends the equipped class's
whenever the weapon or the set changes. The grip item's own support palm,
shoulder contact and settle time (`vr-grip`) are not live and are not on the
bench.

`vr.bench.*` drives it for agents ([agent-api-pairing.md](agent-api/agent-api-pairing.md)):
`status`, `weapons`, `give`, `mirror`, `source`, `replay`, `hold`, `save`,
`ab`, `verdict` and `verdicts`. An agent runs a round with `hold {slot: "b",
...}`, `ab {op: "toggle"}`, a `replay {op: "play"}` and `verdict`, and reads the
outcome from `verdicts`.

On a level, use **Viewport** or **Game** above the same picture area.
**Game** has the camera and Play controls and a **Controls ▾** menu for the
session. The synthetic rig and eye captures are the **VR poses** lens of a
weapon's Bench ([frame.md](frame.md#controls)). A preview
in game opens the Game view for the level.

**Compare** draws the editor world through the game picture's sampled
camera. Drag the divider to reveal the viewport on the left or the game
on the right. The sample must match the frame's tick and the open map and
provide a single full-frame game camera with the picture's aspect. While
waiting for a match, Studio shows the game picture and the reason.

## How it works

### Frames

The game publishes its presented frame through a new host method group,
`render.picture`, fed from the frame source the window shell and
`host.screenshot` already read (`crates/apps/app/src/frame.rs`,
`FrameSource`), or from the headless GPU target on a game with no
window.

- **Local: a shared-memory ring.** `render.picture.open {width?, fps?}`
  answers with the path of a memory-mapped file under the cache
  directory, mode 0600: a header (size, format, the newest slot, a
  sequence number per slot) and three RGBA slots. The game reads each
  presented frame back, scaled to the asked size, into the slot after
  the newest and then publishes it. Studio maps the file, takes the
  newest slot whose sequence is even and unchanged across its copy, and
  uploads it to the panel's texture. No frame bytes travel over the
  socket; the socket carries `open`, `close` and a `picture` event per
  frame with its tick, present number and time.
- **Remote: frames on the socket.** A game reached over `tcp://` (the
  other Mac through the lab, the Xbox app) cannot share memory.
  `render.picture.open {transport: "stream"}` switches its connection
  to binary frames, as `live.subscribe` does, and sends each frame there
  as a JPEG, at the asked rate and size (default 15 a second at
  640 wide).
- **Why not a shared GPU surface.** An IOSurface shared between the two
  processes' Metal devices avoids the readback and the upload, but it
  needs raw Metal under `wgpu` on both sides and exists on one
  platform. The ring is measured first; the surface is a later change
  behind the same `open` if a 60 Hz view costs the game too much.
- **Cost.** A reader that stops reading costs the game nothing: the
  game skips the readback while the newest slot is unread for a second,
  and stops when the client closes or drops.

`render.capture` stays the way to take a still for a check: it is a
sealed scene at a tick, not whatever was last presented.

### Own mode: the game in editor mode

`h2 play --editor` and `h2 serve --editor` (one flag, read in
`play_cmd.rs` and `boot`) start a game for a tool to hold:

| Part | Editor mode |
|---|---|
| Flag | `h2 play --editor [--window]` needs `--level` and refuses the Live flags, `--film` (and `H2_FILM_OUT`) and `--input-timeline`, before the disc is read (`play_cmd/editor.rs`). Only `h2 play` has it; `h2 serve` takes no level |
| Start | the level boot straight into `--level`, a disc level or an installed package, with one default player; no attract film, no main menu, no sign-in ([level-boot.md](../app/level-boot.md)) |
| Dock | none: `AppConfig::tool_owned` sets the macOS activation policy before the event loop starts (`shell::owned_policy`): Prohibited for a hidden window, Accessory with `--window`. The game never shows in the Dock or the app switcher, has no menu bar, sets no Dock icon and does not activate itself on launch; a `--window` game still takes focus when Studio asks (`editor.focus`). That needs an `h2` built with it: `launch::find_h2` takes the `h2` beside the file a symlinked editor points to before the one beside the link, so `~/.cargo/bin/h2-editor` into a checkout runs that checkout's `h2`, not a dangling link's fallback (an older lab copy, which shows in the Dock) |
| Owner | the game is Studio's. Studio passes its pid as `H2_EDITOR_PID` (`Launch::command`); the game checks every 500 ms that Studio is still its parent (or, run by hand, still alive) and ends itself as on SIGTERM once it is gone (`play_cmd/editor.rs`, `watch_parent`). Studio holds the child as `launch::OwnedChild`, which kills and reaps it when dropped; a new launch stops the old game first (`Play::run_preview` calls `stop_game`), and a reconnect only opens a new link to the same socket, never a second game |
| Window | none by default: `AppConfig::hidden` creates the window invisible and the picture goes to the ring. `--window` shows it as well. A hidden window, not `h2 serve --level` (which takes no level) or a window-less GPU target (not built), because the ring reads the frame handoff the guest fills, which the guest's own pacer drives whether or not the window is drawn ([agent-api.md](../../extensions/agent/agent-api-render.md#picture-feed-renderpicture)) |
| Session | a local game; Live, System Link, film and input recording are off, so every edit method is allowed. With `--bots N`, a System Link lobby on loopback XNet that only this Mac's phantoms join ([Bots](#bots)) |
| Edits | the pairing starts in Edit, as a game Studio launches does |
| Socket | the private socket Studio names (`H2_AGENT=<cache>/editor-<pid>-<n>.sock`), which other clients do not discover as the shared game |
| Light | an editor launch passes `--no-audio` (no output device; the meters still read) and `--editor-size WxH`, the World view's size in points, so the hidden window and the picture are that size and no larger (`Launch::command`, `Play::world_size`) |
| Loading screen | none, and Studio shows none of the load ([No loading screens](#no-loading-screens)) |
| During the load | the game's status says it is loading, with the stage (`session.status`'s `load`, [agent-api-session.md](../../extensions/agent/agent-api-session.md#during-a-map-load)). The canvas reads the one quiet line `Preparing the live view of <level>…`, with no stage or percentage ([design-standards.md](design-standards.md#editor-words)). Studio sends no `render.view`, `editor.link`, `editor.marks` or `edit.map` while `load` is set (`Play::game_load`), keeps quiet about `LOADING` refusals and the timeout of a call queued as the load began (`Play::quiet_refusal`), and sends the camera, the presence and the tag-index read once a status has no `load`. The camera waits for the game to name its map too; a refused `render.view` is sent again at most once a second (`camera::RETRY`), with one console line for a run of refusals |
| Hold | `--editor-hold` (editor only): the level's load pauses the game through the agent's pause (`Agent::hold`, set by `boot` as `level_boot::set_holder`), with no client and no time limit but a day's. The pause lands at the next game tick, so the level is drawn and its camera is Studio's, with the sim stopped after that one tick. `session.resume` runs it ([Run the preview](#held-until-full)) |
| Pause | paused when Studio says so (or held, above); never by a focus change of its own |
| Menus | the in-game pause menu is suppressed: `editor::NoStart`, a pad gate added after the debug menu's, clears Start on every pad (the window's Escape and `input.pad` too), so the guest never sees it; Start goes to Studio |
| Code | the fast tier ([cranelift-tier.md](../../recompiler/clif/cranelift-tier.md)), or clang's module when it is current. It never builds one |

#### Play and the warm game

Studio starts no game to show the open map: the World draws it with Studio's
own render (the preview, Draft) from the moment a map opens, and opening a
map or changing tabs queues no start. Play is the only way in. Studio's own
game is in one state (`play::warm::PlayState`, `play.state`, held on
`Bridge.play_state`):

```text
Idle --Play--> Booting --level up--> Playing --Stop--> Warm --Play--> Playing
```

| State | The World | The game |
|---|---|---|
| `idle` | the preview | none |
| `booting` | the preview and a thin progress line (`Preparing the live view of <level>…`, no loading screen) | starting on the open level, the player at the editor camera |
| `playing` | the game's picture | running |
| `warm` | the preview, at once | loaded and paused: not ticking, no frame read back from its ring (the ring is polled only while the picture is shown), near-zero CPU |

| Event | What happens |
|---|---|
| First Play | `Request::Play` launches the game on the open level (`Play::launch_copy`), the player at the editor camera (`Play::play_destination`: the ground under the camera, or the spawn the owner chose) |
| Stop | `Play::stop_request`: the World returns to the preview and the input to Studio at once. With "Keep the game loaded after Stop" on (default; the Controls menu, `game.settings {keep_game_loaded}`) the game is paused and kept. A boot under way, a game Studio did not start, or the setting off ends it |
| Next Play | the edits made since go through the existing link (`Play::playtest`: object set, delete and respawn as a send, `map.reload` only when geometry or a tag needing a reload changed), the player moves to the editor camera while still paused (`Play::finish_playtest`), then the game resumes. While warm, edits are held and not sent as they are made (`Play::update_at`) |
| Map switch, a closed map | the warm game ends (`Play::warm_upkeep`); the next Play boots fresh |
| The game exits or crashes | `Play::child_gone`: idle; the next Play boots fresh |
| Memory pressure | a warm game ends when macOS reports a warning level or worse (`warm::memory_pressure`, looked at every 10 s) |
| The round ends | the engine on its main menu after its level is over: the game ends and the World shows the preview (`Play::follow_open_map`) |
| Studio quits | the child is killed (`launch::OwnedChild`'s drop) |
| `game.stop`, **Restart game** | `Request::EndGame`: end the game now, kept or not |

A warm pause is asked for again before the agent's 10-minute limit
(`warm::KEEP_PAUSED_EVERY`) so it never resumes by itself.

Tests: `play::warm::tests` (the transitions), `play::warm_tests` (Stop keeps
the game paused and returns the preview, Play unpauses at the camera, edits
queued while warm are sent on Play, a map switch, the game exiting and the
setting turned off), `play::tests::stop_returns_the_world_to_the_map`.

#### Follow the open map

The World shows the open map, and only it. Studio's own engine on its
main menu (`phase` `menu`) is handled at the status poll that shows it
(`Play::follow_open_map`):

| Before the menu | What Studio does |
|---|---|
| It had been in its level (a round that ended, a test that finished) | ends the game and shows the preview; the next Play boots fresh |
| It never reached its level | the start failed: `<level> did not open in the live view: <reason>`, the reason read from the engine's log (`launch::menu_reason`, the level boot's `not the requested level` line, [level-boot.md](../app/level-boot.md#what-a-run-says)), and **Start again**. A level that comes up after all clears it |
| A `--bots` start (its lobby is on the main menu) | waits: the menu before the level is the lobby |

No failure starts a game again on its own; **Start again** is the
owner's ([design-standards.md](design-standards.md#editor-words)). A start
that dies before its link says `The live view closed before it showed
<level> (<exit>)`; the command line and the log path are in the Log.

`play::launch::Launch::editor` adds `--editor`; `game.start` sets it, and so does F5 (`Play::launch_copy` is `start_own`). The header's **In game** on a variant uses the same launch with its current record. On a script it reloads the own game, starting it if needed. The map is the open project's last
build ([tag-workspace.md](../../tools/workspace/tag-workspace.md), "Projects"): a package by its
id, or a play copy for a disc level, as Play does now.

**Which level the game opens.** `launch::write_launch_copy` resolves the
open document against the disc's levels and the installed campaigns
(`level_boot::resolve_in`); a disc that cannot be read, or lists no campaign
or multiplayer map, is an error that names the disc path. A level that is
neither (a map made in Studio, a derived package's sources, a loose
scenario) starts from its tags as they are (`launch::tags_launch`): the
play copy, unsaved edits included, is written under the document's own name
in the map override folder, and the game resolves that name from the copy's
header (`level_boot::tags_request`, which also resolves a map of the tag
store by its manifest). No package is made and no build step is asked for;
the panel shows "Preparing the live view of <level>…" while the level loads. The level boots
straight in (no main menu, attract or sign-in, above). The game's agent
`game.load` resolves names the same way.

**Cameras.** The panel's toolbar picks one:

- **Player**: the game's own first-person view, with the HUD.
- **Free**: a private world view (`render.view`,
  [content-stage.md](content-stage.md), S4), placed once at the viewport's
  eye, or at the `eye` `game.camera` gives, and left there. The player
  stays where it is. Captured input does not fly it: capture switches the camera to Player ([Input](#input)).
- **Editor**: the free view driven by Studio's viewport camera every
  frame, so the viewport and the Game panel show the same eye, one
  drawn by Studio's renderer and one by the game's. The eye is sent at
  most once a frame, and only when it changed. Choosing Player resets
  `render.view`. A new game is told the camera again.

Free and Editor send a lens with every pose (`fov`, horizontal degrees):
the viewport's vertical lens widened to the picture's aspect
(`Pose::of`). The pose last sent (`Sync::drawn`) is then the whole
camera the picture was drawn from, which editing in the panel needs.

**Overlays.** In editor mode the game draws the editor's marks into
its own picture. **Controls → Overlays** in the game picture turns each one off or on.

| Overlay | Drawn by | On at start |
|---|---|---|
| Selection | `editor.marks` (`play::presence`) | yes |
| Trigger volumes, kill volumes, invisible barriers | `debug.view` | yes |
| Spawn points, netgame flags, nav | `debug.view` | yes |
| Geometry edges, collision geometry, hitboxes, traces | `debug.view` | no |

The `debug.view` kinds are the game's world debug views
([debug-menu.md](../../extensions/debug-menu/debug-menu.md#debug-views)), drawn as world
lines with no pipeline of their own. A new game, or the same game paired
again, is sent `{range: 512}` and every kind that is on; after that a
toggle is one `debug.view` call. The lines come from the map file, so a
spawn or flag moved live shows at its new place after the next reload.
Nav is the BSP's AI pathfinding: the multiplayer maps have none, so it
draws nothing there and `debug.views` gives the reason.

**Edits.** Every edit made in any Studio tool reaches the own game by
the route [live-editors.md](live-editors.md) gives its kind: fields at
the next tick, pixels and vertices at the next frame, and a structural
change by a build and a reload that Studio starts itself, restoring the
player's place (`play::playtest`, which does this for F5 today). In own
mode nothing waits in Pending for a click.

#### No loading screens

A Studio start goes from Studio's own frame of the level straight to the
game's render, in every mode: Player, **Run
mission**, **Start round**, a script mode, the walkthrough, Forge, bots,
a package preview and a map reload. No Halo 2 menu, movie or loading
screen is drawn in the World.

```text
World:  Studio's frame + "Preparing the live view of <level>…" ──► the game's render
Game:   boot ─► load (map named) ─► level up at present N ─► frame N+1
                                                           ▲ the cut
```

Every Studio launch is `h2 play --editor` (`Play::prepare_launch` has no
other kind), and the game skips each screen on its side:

| Screen | Where it comes from | How an editor-mode game skips it |
|---|---|---|
| Intro movies, attract film | `movies_glue`, the attract install in `boot` | a `--level` boot plays no movies unless `--movies DIR` is given, which Studio never passes (`movies_glue::why_off`); no attract film in editor mode |
| Press start, main menu, sign-in | the shell's first `request_mainmenu` | replaced by the level request (`level_boot::MenuRequest`); the main-menu map is not loaded |
| Campaign loading widget (screen `0xd1`, the wordmark and bands) | `loading_widget::CampaignWidget` on the main-menu map | not installed: `loading_widget::eligible` is false in editor mode |
| Loading draw (`0x289e0`) and the cache-copy "Loading N%" line (`0x2233a0`) | `native_hud::loading_lifecycle` | skipped: `level_boot::set_editor` sets `render_bridge::loading_share::set_quiet`, and both hooks draw nothing while it is on. A player's game never sets it |
| The bots path's lobby and its load | `editor_bots::host`, a System Link lobby on the main-menu map | drawn by the game, never shown: the World waits for the level (below) |
| A level's own opening fade or cutscene | the level's scripts | kept: it is the level's render |

On Studio's side the World keeps its own frame until the game's first
frame in the level (`play::world_cut::Cut`). A game names its level's map
as soon as the cache is read, before the level is drawn, so the map alone
is not the cut.

Each polled `session.status` feeds `Cut::observe`: the
first status with phase `gameplay` or `cinematic` and mode `campaign` or
`multiplayer` records its present count, and the World shows the ring's
frame only once that frame's present count is higher
(`PlayUi::show_engine_picture`). A load, the main menu, a lobby or a
reload Studio asked for (`reload_copy`) starts the wait over; so does
every new pairing. While it waits, the canvas draws Studio's own frame
with a pill at its bottom left, a spinner and `Preparing the live view of <level>…`
(`PlayUi::world_loading`, `toasts::loading`).

### Bots

`h2 play --editor --bots N [--bot-difficulty easy|normal|heroic|legendary|mixed]`
starts the editor-mode game with N Clankers (1 to 15, Normal by default).
Each is a phantom peer ([bots.md](../../live/bots/bots.md#1-decision)), so the game
must host a session they can join:

```mermaid
flowchart LR
  F["--editor --bots N"] --> R["loopback XNet port block"]
  R --> M["main menu"] --> P["controller 0 signs in a profile"]
  P --> C["System Link Create: squad, map, variant"]
  C --> J["N phantoms join the pregame lobby"] --> S["start"] --> G["the level, hosted"]
```

| Part | With bots |
|---|---|
| Flags | `--bots` needs `--editor` and a multiplayer `--level`; `--bot-difficulty` needs `--bots` (`play_cmd/editor.rs`, `bots`, `bots_level`) |
| Network | the loopback port block `h2 sim`'s host reserves (`sim_glue::hosted::Network`): no other machine can see or join the lobby |
| Lobby | `editor_bots::host::EditorHost` follows the System Link browser's Create Game path (`host_lobby::retail::Machine::seated`): the level's map, its `--game-variant` record or retail's Slayer, room for 16 |
| Bots | `editor_bots::Seater`: names from the host's roster draw, personality from the name's hash, skill from the difficulty; host-made xuids apart from the Clankers page's |
| Player | controller 0, signed in before Create (`editor_bots::profile`) with the profile UI's own calls: its last profile, else the first saved profile in the data dir, else a new saved profile named "Studio". The session seats it beside the bots, the round starts with one local player and N phantoms, and the Player camera and Studio's input drive it |
| Later | `bots.add` and `bots.remove` change a running game's bots ([agent-api-sim.md](../../extensions/agent/agent-api-sim.md#seating-bots)) |

The Game panel's **Bots** section picks the count (None, 1 to 15) and the
difficulty, each from a list; `Launch::bots` passes them at the next
start. Without bots the game is the level boot's local game.

### Forge in the own game

The own game can start in Forge, and the open Forge map variant
document then drives it (`play/forge.rs`):

```text
Forge document edit ──► the document's op ──► forge.propose {op} ──► own game
       (place, move, delete)                        │
                                                    ▼
             the window's live line ◄── forge.things (after every answer)
```

| Part | What |
|---|---|
| Start | **Start in Forge** in the Forge variant window (`Request::StartOwnForge`) or `game.start {forge: true}`: the own-game launch with `Launch::forge` (`--forge`) |
| Variant | the open Forge document, when its map is the level's, is written as `forge.h2mapvariant` in the launch scratch and passed as `--map-variant`; another map's is left out and the log says so ([forge-editing.md](../../extensions/forge/forge-editing.md#starting-in-forge)) |
| Edits | **Place** (an add op: palette index and position), **Move** (an entry op setting the position; the position box in the window while the game is in Forge) and **Delete** (an entry op removing the entry) append one op each to the document and send that op as `forge.propose`. A base entry is named with its print, from the document's own entry ops or the game's `forge.things` |
| List | each `forge.propose` answer, accepted or refused, asks `forge.things` again; the window's line shows its things and how many the session changes (`LiveThings`). A refusal's sentence stays under it |
| Without a game | the edits stay in the document and nothing is sent; `forge.propose` and `forge.things` are refused while the launched game is not running in Forge, or when the session is a connected game |

A field edit (`forge.variant.set`), an undo and a redo change the
document only: they are not sent.

### The connected game's picture

A game an agent connected is the session like any other. When it offers
`render.picture.open`, the session opens its
picture (`Bridge.picture`, `play::picture::Picture`): a connection of its
own asks for the ring, and the panel maps it. The panel polls the ring once
a frame while it is drawn, takes the newest frame, uploads it to a texture
(`ui::game_view`) and draws it above the session controls, under the
game's map, phase and the link plate's state. Under it, the size, rate,
dropped frames and the frame's tick; a ring that has published nothing for
two seconds says how long, and keeps the last frame. A hidden panel does
not poll, and the game stops reading frames back a second after the newest
one went unread. A game over `tcp://` has no ring and the panel says why
(the stream's JPEG frames are not decoded yet). The picture ends with the
session and is opened again after the game closed it. An independently
launched game keeps its own window and its own input. Studio does not load
maps into it; what F5 may do to a foreign game is unchanged
([editor.md](editor.md#play-and-pair)).

Studio holds one link. A launch while connected, and a connect while
launched, are refused rather than switching: the agent ends the session
first (`game.disconnect`, `game.stop`).

### The picture's size

The panel never stretches the picture: it draws the newest frame at the
frame's own aspect, letterboxed in the pane (`play::pane_size::letterbox`).
For a game Studio started, the game renders at the pane's pixel size. The
panel reports the pixels it has each frame (`Pairing.pane`,
`play::pane_size::Fit`); once the size has held for 300 ms, `Play::drive_pane_size`
sends `host.window.resize {width, height}` (clamped to 64..16384), once per
size and game. Until a frame of the new size arrives, the old one stays
letterboxed. A paused game, or one kept warm, shows its last frame with no
line under it: no size, no rate, no "no new frame" (`ui::game_view::line`,
`still`).

### Input

Input goes to a launched game only, and only while the panel holds it.

- **Take control** in the viewport (or a click on the picture
  while the camera is Player, which has no pose to edit from) captures the
  keyboard, the mouse and the gamepad; the button reads **Release**.
  Escape, the button, a lost focus, a hidden panel and a lost game
  release. While captured, Studio's shortcuts are off (`Studio::shortcuts`
  returns at once) and the camera picker is disabled.
- The camera goes to **Player** on capture and back to the mode it was in
  on release, so the game's own view is played from. While released, the
  Free and Editor cameras edit in the picture as
  [Editing in the panel](#editing-in-the-panel) says.
- `play::input` (`Capture`) turns the captured devices into the game's
  pad with the game window's bindings: the same
  `input::bindings::Bindings` table and `KeyboardMouse` backend the window
  plays by, so a key, a mouse button and a mouse move make the pad state
  the window makes (mouse movement is look, with the window's rate rule).
  A physical gamepad (imgui's gamepad keys, so its sticks and triggers
  are digital) adds to the keyboard: the buttons together, the larger
  stick and pull. A changed state is sent as `input.pad` (one step, held
  until the next) at most once per game tick (30 Hz); an unchanged one is
  not sent ([agent-api.md](../../extensions/agent/agent-api-input.md#input-act-like-a-player)).
  The click that captures is not a shot: mouse buttons count once all
  have been up.
- Release sends one neutral pad, so no key is left held in the game.
  While released nothing is sent. Capture is refused, with a message in
  the status line, when the session is not a launched game (or it does not offer
  `input.pad`).
- Escape is Studio's: it releases and never reaches the game's pad, where
  it would be Start.
- A connected game takes no input from Studio. A user who wants to
  drive it uses its window.

### Editing in the panel

The own game plays inside the level's viewport. A new game or pairing
switches the surface to **Game**. Use **Viewport** or **Game** on the
surface to switch views (`ui/play.rs`, `level_view_switch`).

With the Free or Editor camera, the picture is edited like the
viewport: the viewport's toolbar sits over it, and its tools take the
picture's presses through the viewport's own code.

```
 viewport pixel ─uv─> session camera ─┐
                                      ├─> Pointer {camera, ray, uv} + Press ─> ViewportView::tool_input ─> actions ─> document ─> play::sync ─> edit.batch
 panel pixel ────uv─> Pose::camera ───┘
 gizmo drag (either surface) ─> gizmo_action ─> document
```

| Part | How |
|---|---|
| Camera | `Pose::camera` rebuilds the camera of the pose last sent (`Sync::drawn`) at the picture's aspect: its ray unprojects a pixel, its view and projection place the gizmo |
| Toolbar | The scenario toolbar (`ui/toolbar.rs`) serves both pictures. **Camera** holds framing, fly speed and camera modes. **View** holds shading and layer visibility. The game picture has its own **Render mode** for inspecting geometry and lighting. **More** holds secondary tools and controls that do not fit on the rail. Captured play disables the row. |
| Tools | `viewport::tools`: each surface turns its mouse into a `Pointer` (its camera and the ray under the cursor) and a `Press`, and `ViewportView::tool_input` does the armed tool: place an entry where the ray meets the level (`PlaceAt`, on the grid when snapping), place a ground label facing the picture's yaw (`PlaceLabelAt`), draw a trigger volume, or select through `viewport::pick_click` (a live object first, else a placement, volume, nav piece or surface; Ctrl/Cmd adds to or takes from the selection). Escape disarms |
| Volumes | **Draw trigger volume**: press on the level for one corner, release on the same surface for the other. `tools::drawn_volume` makes the upright box between them (a click without a drag makes a 2 by 2 square), 2 units tall over the lower corner, added and selected with `AddVolume`. The gizmo's Scale resizes it |
| Gizmo | `ViewportView::picture_gizmo` draws the viewport's gizmo over the picture, with its operation, axes and snapping. Each surface has its own ImGuizmo id, and the gesture ends when neither holds a drag |
| Modeling | with a Modeling target in edit mode, `tool_input` hands the same `Pointer` and `Press` to `ViewportView::mesh_input` (`viewport/mesh_tool.rs`): click, box and loop selection of its vertices, edges and faces, the component gizmo and the overlay over the picture ([modeling.md](../../tools/mesh-edit/modeling.md), "The tools in the window") |
| Edits | every tool dispatches the viewport's actions, so it is the same document edit and `play::sync` carries it to the game. There is no game method of its own |
| Input | captured play keeps priority: while the game holds the input the toolbar is off and no press reaches the tools (`game_view::editable`) |

In Player, and for a connected game, Studio sends no pose, so the
picture is only shown and its toolbar is off.

### In the viewport

Run mission and Start round show the game in the World's own surface, where
the map is: Studio owns the game process and embeds its picture, so there
is no game window, Dock icon, menu bar, loading screen or Game panel to go
to. Until the game's first frame in the level the World keeps Studio's frame
and a quiet line (`Preparing the live view of <level>…`, "No loading screens").

| Rule | Where |
|---|---|
| The game is Studio's: it ends when Studio is dropped, quits or crashes. A game that sees its editor gone closes itself, and is ended outright 5 s later if the close never comes | `launch::OwnedChild`, `play_cmd/editor.rs` (`watch_parent`, `PARENT_GRACE`) |
| It never attaches to a stranger's game: a start with a connected game refuses | `Resolver::may_launch`; test `run_mission_never_attaches_to_a_strangers_game` |
| No window, Dock icon or menu bar | `AppConfig::hidden`, `shell::owned_policy`; tests `an_embedded_launch_has_no_window_and_boots_the_level`, `an_embedded_game_has_no_dock_icon_and_no_menu`; the pad gate `NoStart` hides Start |
| Its picture is the World's | `PlayUi::show_engine_picture`; test `the_game_picture_fills_the_world_and_stop_returns_the_map` |
| **End test** and Stop return the World to the map, and the input to Studio, even with no game of Studio's to stop; so does the game ending on its own. The game stays loaded, paused ("Play and the warm game") | `Play::back_to_map`; test `stop_returns_the_world_to_the_map` |
| Input goes to the game while the viewport holds it; Escape gives it back | ["Input"](#input) |

The World's bar has no **Pop out**. The Game window below is reached only
by `game.placement`, for agents.

### Pop out

`game.placement {to: "window"}` moves the picture into Studio's
**Game window**, an OS window of its own, and `{to: "docked"}` or the window's
close button bring it back. No Studio control opens it: the View menu has no entry for it.

```text
 game.placement ─> app.game_window.request
        │
        ▼  main.rs, about_to_wait: take_request
 GameWin::open (winit window + wgpu surface + own Dear ImGui context)
        │                                       closed by Snap back,
        ▼  each main frame, after it             the API or its close button
 ui::game_window: bar + picture + input ──────> GameWin::close ─> docked
        │
        └─ reads Bridge.picture (the one ring) and feeds play::input::Capture
```

| Part | How |
|---|---|
| Mechanism | a second winit window Studio owns (`main.rs`, `GameWin`) with its own wgpu surface on the main window's instance and device, and its own Dear ImGui context, `WinitPlatform` and `WgpuRenderer`. Only one context is current at a time: `with_game_ctx` suspends Studio's around the Game window's events and frame. Dear ImGui's multi-viewport mode (dear-imgui-rs 0.23, `multi-viewport-winit`) was not used: it hands the renderer to a `WinitViewportRoute` and changes every texture registration (`Gpu.renderer`), applies to every popup and tooltip that leaves the main window, and needs a platform backend the headless frames do not have |
| The window | `ui::game_window::GameWindowUi`: a bar (Snap back; Player, Free, Editor; Take control or Release; Pause or Resume) over the picture, fitted to its aspect, and the panel's status line. It uses plain widgets, since the theme's helpers push the main context's fonts (`theme::load_body_font`). Editing in the picture stays in the dock |
| Picture | the same `Bridge.picture`; the Game window uploads it to a texture of its own renderer. No second `render.picture.open` is made (`game.status.picture.stream` stays the same) |
| Dock | while popped out the level's surface shows the viewport (`PlayUi::show_engine_picture`) |
| Input | `app::game_window::GameWindow::feeds`: the docked panel feeds the capture while docked; the Game window feeds it while popped out and only while it has the focus. It plays by the panel's own `game_view::play_input` (click a Player picture or Take control to capture, Escape releases). Losing the focus releases |
| Frames | the Game window draws right after the main window's frame, so the capture fed there is sent at the next frame's `Play::drive_input`. While the main window draws nothing (minimised or covered) for 250 ms, the Game window's own redraw runs the game link first and draws alone (`Win::redraw_game_alone`) |
| F5 and Play | go to the surface showing the picture: popped out, each Play request (`Play::take_requests`) and `PlayUi::focus_level_game` raise the Game window, and the dock keeps its viewport. F5 in the Game window plays and Shift+F5 stops, unless the game holds the keys |
| Remembered | the window's last frame (logical position and size) and the placement go in `session.json` (`game_window`). Studio closed with the window open opens it again at start |
| Headless | `h2-editor --serve` and the headless frames host no window: `game.placement {to: "window"}` is `REFUSED` (`game_window::NO_WINDOW`) and the command is gone.

### Render passes

**Level tools → Render passes** (`ui::render_passes`) shows what the paired
game drew. It
reads `render.passes` once a second while it is drawn and lists the pass
groups, then each view with its slots and ops in the frame's order, then the
graph's own commands ([render pass tree](../../extensions/agent/agent-api-render-passes.md)).
Each pass and each op has Off and Solo (a button of the mode in force
releases it); Reset all sends `render.pass.reset`. A mandatory op has no
buttons and says "mandatory"; a skipped op is drawn in the warning colour
with its reason in the tooltip; an op run for an eye says which. A refused
switch shows the game's words under the buttons.

The switches are the game's private view overrides (`play::render_passes`):
they skip passes of the drawn frame and edit no package, tag or sim state.
The panel's state is the Game panel's (stale without a paired game) and it
declares the four UI quality-gate fixtures like every panel
([ui-quality-gate.md](ui-quality-gate.md)).

### Lighting

The World's head has a **Lighting** menu beside the `Preview | Lighting & art
| Full` switch (`ui::play::lighting_menu`), shown whenever the World draws the
Game. It lists the game's lighting modes, each with one line
([graphics options](../../engine/native-render/post/graphics-options.md),
row "Lighting"):

| Choice | Reaches the game as |
|---|---|
| Retail | `settings.set {"key":"graphics.lighting","value":"retail"}`, live |
| Evolved | the same with `evolved`, live |
| Dynamic | the same with `dynamic`, live |

The choice starts at Dynamic (`App::new`), is the session's
(`Engine::lighting`, `Engine::choose_lighting`) and applies to each game Studio starts: the pump sends a live choice once per
launch (`Play::engine_pump`, `engine::lighting_params`), Dynamic included. A game
Studio did not start is sent nothing until the next own start. With no
game the choice waits too. `world.lighting {mode?}` does the same for agents
([agent API](agent-api/agent-api-workspace.md), "One World"); it is not
`view.lighting`, the Draft's own view.

#### Sun

The map's time of day is set first on the level viewport's time-of-day bar
and by dragging the sun's handle in its sky ([light-lens.md](light-lens.md),
"Time of day"); a paired game follows each frame. The Sun strip below is
the game's live sun for a look that is not saved with the map.

Dynamic draws its no-bake live sun at once; the bake only adds bounce
light. With Dynamic selected, the menu and the Environment tool carry a
line from `lighting.state`'s `dynamic.path` (`Engine::dynamic_line`):
"Bounce light baking · 40%" while a bake runs, nothing when none does or
when the bounce is blending in or ready, and "Bounce light bake failed:
<reason>" with **Retry** (`lighting.rebake`) and **Log** (the bake's last
output lines, `rebake.log_tail`) when it failed. The game starts the bake
itself.

With Dynamic selected, the viewport's **Lighting** menu shows **Sun**
(`ui::play::sun_strip`); the map's time of day is the viewport's time bar
and the **Environment** tool ([light-lens.md](light-lens.md)).
The controls drive the game's live sun through
[`render.sun`](../../extensions/agent/agent-api-render-passes.md#the-live-sun).
The settings apply to the current editor session. Each value is dragged
([design-standards.md](design-standards.md), "Visual tools"):

```text
 ┌ night ░▒▓ day ──☀── day ▓▒░ night ┐   sky bar: drag the sun for the time
 └────────────────────────────────────┘
  ◉ ball    [Strength ▓▓▓░░]
            (⟳) [30 s|2 min|10 min]
            ↺
```

| Control | Kind | Does |
|---|---|---|
| Time | sky bar | the time of day, midnight to midnight with noon in the middle; sends `time` in clock hours (`sun::time_to_hours`), and the game puts the sun, and the moon at night, where the map's world has it ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Day and night"). The ball then shows the game's answer |
| Ball | drag the sun round the sky seen from above | the sun's direction by hand (pitch -90 to 90; past the rim the sun is below the horizon, where it sets and the moon takes over); sends `yaw` and `pitch`, which stops the time |
| Strength | bar, 0 to 2 | the direct light's multiplier; sends `scale` |
| Sweep | icon switch | advances the time each frame, wrapping at midnight; a drag on the ball stops it |
| A day | segments | how long a sweep's day takes: 30 s, 2 min or 10 min |
| Reset | icon | the sky tag's sun at strength 1 (`render.sun` `reset`) |

The ball starts from the tag's sun: each new game is asked `render.sun`
once, and its `tag` fills the yaw and pitch until one is set here. A frame's
changes go as one `render.sun` call (`Play::sun_pump`, `engine::sun_params`),
however many controls moved. What was set here is sent again to each game
Studio starts. It is a private render override: no package, tag or sim state
changes. `world.sun {time?, yaw?, pitch?, scale?, sweep?, reset?}` does the same for
agents ([agent API](agent-api/agent-api-workspace.md), "One World").

## Interfaces

The game ([agent-api.md](../../extensions/agent/agent-api.md)):

| Method | Access | Params | Result |
|---|---|---|---|
| `render.picture.open` | read | `{width?, fps?, transport?}` | `{id, transport, path?, size, format, fps}`; then `picture` events |
| `render.picture.close` | read | `{id}` | `{closed}` |
| `render.passes`, `render.pass.set`, `render.pass.reset` | read, act, act | none, `{id, mode}`, none | the pass tree and its overrides ([agent-api-render-passes.md](../../extensions/agent/agent-api-render-passes.md)) |

Studio ([agent-api.md](agent-api/agent-api.md)):

| Method | Access | Does |
|---|---|---|
| `game.status` | read | the one session (`null`, or instance, origin, rights, access, endpoint, map, tick, placement), the link's state and edit permissions, the launched game (`none`, `starting`, `running`), the camera, `placement` (`docked` or `window`), the picture's state, rate, age, drops, tick lag and `stream` id (built) |
| `game.placement {to: docked \| window}` | act | pop the picture out into the Game window or snap it back; the window does it at its next frame and answers `{placement, requested}`. `REFUSED` with no Studio window (`--serve`) (built) |
| `game.list`, `game.connect {socket?}`, `game.disconnect {leave?}` | read, act | find games (never a batch worker), connect to one in View mode, release the link leaving the game running (built) |
| `game.start {variant?, script?, mode?, forge?, walkthrough?}`, `game.stop` | act | launch the game on the open document, or stop a launched game (`REFUSED` for a connected one). Both leave a request for the window and answer `{requested}` (built). `variant` (a `.h2variant` path), `script` (a built-in script or game type key, or a `.rules` path) or `mode` (`default`, `firefight`) start in that mode and the document keeps it; with none, the Game panel's mode picker decides ([editor-play.md](editor-play.md), "Game variants"); `forge: true` starts it in Forge ("Forge in the own game") |
| `game.play`, `game.edit`, `game.control`, `game.settings` | act | F5 and its prompt answers, the edit lease, pause, step and resume, spawn and pause-on-focus (built) |
| `game.preview`, `game.audio`, `game.result` | act, read | content shown in the session's game, bound to its instance ([agent-api-pairing.md](agent-api/agent-api-pairing.md), "Previewing in the session") |
| `forge.variant.place`, `forge.variant.move`, `forge.variant.delete` | act | a Forge document edit, sent to the launched game in Forge as `forge.propose` ([agent-api-workspace.md](agent-api/agent-api-workspace.md)) (built) |
| `game.camera {mode: player \| free \| editor, eye?, yaw?, pitch?}` | act | the launched game's camera; `eye` (with optional `yaw`, `pitch`) places a free view; refused unless the session is a launched game (built) |
| `game.snapshot {out}` | act | the panel's newest frame as a PNG, refused in a Git checkout (built) |

`game.play` and F5 start the launched game as `game.start` does (`Play::start_own`) when there is no session.

## Rules and limits

- One session per Studio. A headless Studio (`h2-editor --serve`) has
  one too, with no panel: `stage.*` and `game.snapshot` use it.
- Studio's tools and agents load maps only into a launched game. The
  shared `h2 serve` a user started is never taken over, stopped or given
  a new map.
- Studio passes its environment to the game it launches. Set `H2_IMAGE`
  when launching Studio to reuse a built game image for Playtest. Otherwise
  the game uses its default image directory.
- The ring's file holds frames of the user's game and lives under the
  cache directory, never in a Git checkout.
- Editor mode is a start-up flag. A game not started with it is never
  switched into it.

## Evidence

- The window shell reads its newest published frame back for
  `host.screenshot` (**Code**, `crates/apps/app/src/shell.rs`), and the
  same handoff feeds `render.picture` (**Code**, `crates/apps/app/src/picture.rs`).
- The ring's torn-slot guard, the idle skip, the file's removal on close
  and on a dropped connection, and the stream's JPEG frames are tested
  over a synthetic frame source (**Code**,
  `crates/extensions/agent/src/picture/tests.rs`,
  `crates/extensions/agent/src/exec/picture.rs`); `h2 agent picture` is the
  client ([agent-api.md](../../extensions/agent/agent-api-render.md#picture-feed-renderpicture)).
- Studio starts `h2 play --level` with a private agent socket and a
  play copy, and restores the player's place after a reload (**Code**,
  `crates/apps/studio/src/play/launch.rs`, `play/playtest.rs`).
- `input.pad` drives a player on a headless or windowed game (**Code**,
  [agent-api.md](../../extensions/agent/agent-api-input.md#input-act-like-a-player)).
- The panel reads the ring, counts its frames and drops, and shows a
  stall, over an invented ring (**Code**,
  `crates/apps/studio/src/play/picture/tests.rs`,
  `crates/apps/studio/src/api/tests/game_tests.rs`, `headless.rs`).
- The readback's cost at 60 Hz, and the panel's latency, are not
  measured; [the note](notes/game-view.md) says how.

## Not verified

- That a hidden window (`AppConfig::hidden`, `with_visible(false)`) keeps the guest producing frames for the handoff and the ring on every platform (the window's own present is not what feeds them); a game with no window at all (a headless GPU target) is not built.
- That no other route opens the in-game pause menu in editor mode than the Start button (the gate is tested over fake pads, not a running game).
- That the level boot starts an installed multiplayer package by name through `--editor`.
- The game's frame time with the ring open at full rate.
- That a headless GPU game presents at the display rate with no window.
- Mouse look through `input.pad` at the window's feel.
- The Game window on a running Studio: opening, drawing, input and the
  two Dear ImGui contexts are not exercised by a test (they need a
  window); the coordinator's windowed check covers them.

## Build slices

| # | Slice | Owns | Tests | Accepted when |
|---|---|---|---|---|
| GV1 | `render.picture`: the ring, the stream, the events, the idle skip | `crates/extensions/agent/src/picture.rs`, `agent-proto/src/picture.rs`, boot's frame glue, [agent-api.md](../../extensions/agent/agent-api.md) | a synthetic frame source: a reader never sees a torn slot; an unread ring stops readbacks; close and drop free the file; the stream's frames decode | a client program shows a running game's picture |
| GV2 | The Game panel on the session's game: map the ring, upload, mode and status, `game.status`, `game.snapshot`, the measured cost | `studio/src/play/picture.rs`, `studio/src/ui/game_view.rs`, `studio/src/api/game.rs`, `docs/apps/studio/notes/game-view.md` | a fake ring drives the panel in the headless window; a stalled ring shows its age | the panel shows the paired game; the note has the cost and latency |
| GV3 | Editor mode and the own game: the flag, the headless picture, the level boot of a package, `game.start` and `game.stop`, F5 through them | `crates/apps/cli/src/play_cmd.rs`, `crates/apps/boot` (the mode), `crates/extensions/game-core/src/level_boot`, `studio/src/play/launch.rs`, [switches.md](../../runtime/switches.md), [editor.md](editor.md) | the launch line; the mode's refusals (Live, recording); a package level resolves | `game.start` on the stage shows it in the panel with no menu on the way |
| GV4 | Input: capture and release, the shared bindings, `input.pad` at tick rate | `studio/src/play/input.rs`, `studio/src/ui/game_view.rs`, `studio/src/ui/play.rs`; the bindings are `crates/platform/input`'s, which the game window already uses | captured keys make the pad states the window makes; release sends a neutral pad; nothing is sent while released; capture is refused with no own game (built, `play::input::tests`) | the own game is played from the panel |
| GV5 | Cameras: free and editor-synced, on `render.view` | `studio/src/play/camera.rs`, the panel's toolbar, `game.camera` | the viewport's eye reaches the game each frame it changes and not otherwise; switching to Player resets the view (built, `play::camera::tests`) | the viewport and the panel show the same eye |
| GV6 | Own-game edits without Pending: structural changes build and reload on their own | `studio/src/play/{sync.rs, playtest.rs}` | on the fake game: a structural edit queues one build and one reload, debounced, and restores the place | a placement added in Studio is in the panel seconds later with no click |

GV1 needs nothing. GV2 and GV3 need GV1. GV4 needs GV3. GV5 needs GV3
and the stage's S4. GV6 needs GV3 and the workspace's W5.

## Related

- [editor.md](editor.md#play-and-pair): starting and pairing a game
- [live-mirror.md](../live-mirror/live-mirror.md): the pairing, View and Edit, the world stream
- [live-editors.md](live-editors.md): how each kind of edit reaches the game
- [content-stage.md](content-stage.md): the stage, which runs on the own game
- [tag-workspace.md](../../tools/workspace/tag-workspace.md): the builds the own game loads
