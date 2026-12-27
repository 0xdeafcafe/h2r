# The game view: the game's picture inside Studio

Status: Partly built. The frame feed (`render.picture`, GV1), the Game panel (GV2: the ring's picture of the session's game, `game.status`, `game.snapshot`), the editor-mode game (GV3, below: the flag, the hidden-window picture, the suppressed pause menu, `game.start`, `game.stop`, F5 through `game.play`), the one session resolver ("The one session"), the cameras (GV5, `game.camera`: Player, Free and Editor on `render.view`) and the editor-mode overlays (`debug.view` and the selection's `editor.marks`, below) are built. F5 and `game.start` start the editor-mode game and the panel shows its picture. A game over `tcp://` has no picture in Studio yet: the JPEG stream is not decoded. Editing in the panel is built (PM5: click to select, the gizmo over the picture; "Editing in the panel"). Input capture is built (GV4: Play captures keyboard, mouse and gamepad as `input.pad`; Escape releases; "Input"). Bots are built (PM3: `--bots N`, `bots.add`, `bots.remove`; "Bots"). Pop out is built: the panel moves into Studio's Game window and snaps back (`game.placement`; "Pop out").
Code: built in `crates/extensions/agent/src/picture.rs`, `crates/extensions/agent-proto/src/picture.rs` and `picture_surface.rs` (the frame feed, `render.picture`, and its shared surfaces), `crates/apps/app/src/picture.rs` and `crates/platform/gfx/src/surface.rs` (the game's surface copy, `SharedSurface`) and in Studio's `crates/apps/studio/src/play/picture.rs` (the surface and ring reader), `src/viewport/picture_marks.rs` (the captions over the picture), `src/app/game_window.rs`, `src/ui/game_window.rs` and `src/main.rs` (`GameWin`: the Game window), `src/ui/game_view.rs` (the panel's texture), `src/play/recovery.rs`, `src/play/run.rs`, `src/play/crash_report.rs` and `src/ui/play/recovery.rs` (the World's loading and recovery screen), `src/play/session.rs` (the session resolver), `src/api/game.rs` (`game.status`, `game.snapshot`, `game.start`, `game.stop`, `game.camera`) and `src/api/game_link.rs` (`game.list`, `game.connect`, `game.disconnect`, `game.play`, `game.edit`, `game.control`, `game.settings`); and, for GV3, `crates/apps/cli/src/play_cmd/editor.rs` (the flag, its refusals and `NoStart`), `crates/apps/app` (`AppConfig::hidden`), Studio's `play/launch.rs` (`Launch::editor`), `play.rs` (`start_own`, `OwnGame`) and `play/pair.rs` (`Request::StartOwn`); for GV5, Studio's `play/camera.rs` (`Sync`, the policy; `Play::drive_camera`, once a frame), the Game panel's camera picker in `ui/play.rs` and `game.camera` in `api/game.rs`; for the overlays, Studio's `play/overlays.rs` (`Sync`; `Play::drive_overlays`, once a frame), the panel's overlay menu in `ui/play.rs`, and the game's views in `crates/extensions/agent/src/debug_views/debug_static.rs`; for input (GV4), Studio's `play/input.rs`. Tests: `studio::play::session::tests` (the resolver), `studio::play::tests::a_second_game_never_replaces_the_live_session`, `studio::play::tests::a_reconnect_to_another_process_ends_the_session_and_its_pending_writes`, `studio::play::tests::the_one_running_game_is_offered_and_never_connected_on_its_own`, `studio::api::tests::game_tests` (session status, stop refused when not owned, start and stop), `studio::play::camera::tests`, `studio::play::overlays::tests`, `agent::debug_views::debug_static::tests` (spawn points, netgame flags, nav), `cli::play_cmd::editor::tests` (the Start gate), `cli::play_cmd::tests::play_parses_the_editor_flags`, `studio::play::launch::tests` (with `find_h2_follows_a_symlinked_editor_to_its_build` and `a_level_that_fell_back_to_the_menu_is_said_in_the_editors_words`), `studio::play::tests::a_held_launch_finishes_without_resuming_the_engine`, `game_render::render_agent::picture::tests`, `studio::play::picture::tests`, `headless::tests::the_game_panel_shows_the_picture_and_its_stall`; for Pop out, `studio::app::game_window::tests` (the placement, close as snap back, session.json, the focused surface), `studio::api::tests::game_tests::placement_is_refused_without_a_window` and `studio::api::tests::game_tests::placement_moves_the_picture_and_keeps_its_one_subscription`; editing in the panel in `ui/game_view.rs` (`edit`, the World's backdrop) and `viewport.rs` (`ViewportView::draw`, `pick_click`, `gizmo_action`).
Switch: none.

Studio has a **Game** panel that shows a running game's own frames, live.
Studio holds **one game session** at a time. A session is a game process
Studio acts on, obtained one of two ways: **launched** (Studio starts a
game of its own in editor mode on the map open in Studio) or **connected**
(the game link menu, [Pair over lab](#pair-over-lab) or `game.connect`
attaches Studio to a running game).

The panel, F5, edits, the camera, Stage, the mirror and `vr.*` all use
the same session. The game runs in a separate process.

Studio may stop a game it launched, replace its map and edit it from the
first frame. When someone else started the game, Studio may watch it and
edit it with [pairing consent](../live-mirror/live-mirror.md). Studio
never ends that game. A read-only lab link also blocks control calls on
the host.

**Walk here** and **Launch** ([editor-play.md](editor-play.md), "Walk here and Launch") are the World's two ways to play the level.

## The one session

| Part | Contract |
|---|---|
| Resolver | `play::session::Resolver`, on the app's bridge. One `Session {origin, endpoint, pid, nonce}` or none. `game.start`, `game.connect`, Pair over lab and F5 begin it; a disconnect, a lost link that cannot reconnect or the game's exit end it. Everything that acts on "the game" reads it from here |
| Launch or connect | The scenario viewport starts a held preview once per open level. Walk here mounts it; Launch starts the level afresh as a normal game. An active test keeps running as Studio switches tabs. Launch failures appear alongside the run action. The agent API offers `game.start`, `game.list`, `game.connect`, `game.disconnect` and `game.stop`. |
| Lifecycle rights | `Rights {stop, replace_map, edit_at_start}`: all true for a launched game, all false for a connected one. `game.stop` ends only a launched game. Stage and a map switch use the map authority of a launched game; a connected game keeps its map, and the user opens its map in Studio or ends the connection and starts a managed game. Closing Studio follows the same rule: it stops what it launched and releases what it connected to |
| Instance | the `nonce` names one process lifetime in this Studio. A new link is a new nonce; a reconnect of the dropped link keeps it only when the process behind the socket is the same (`Resolver::same_process`: the pid from `<pid>.sock` or the child Studio holds). A socket answering from another process ends the session |
| Stamps | work queued for a session (a preview job, pending writes) carries a `Stamp {nonce}`; `Resolver::admits` refuses it once the session ended or became another. A reconnect to a different process therefore cannot retarget what was queued for the old one |
| F5 | `Resolver::play_route`: a connected session is focused or resumed; a starting or reconnecting one absorbs the press (a second F5 is refused as "wait for the game link"); with none, this document's game starts |
| Access | a launched game opens in Edit; a connected game opens read-only (View). `game.edit {enabled: true}` grants the solo edit lease once; the document can change locally in View and nothing is sent. Edit starts with the selected draft operation and never drains unrelated pending edits ([realtime-edits.md](realtime-edits.md)) |
| Batch workers | a `playtest.*` worker (`h2 sim batch`) is never the interactive game: `Resolver::mark_worker` names its pid or socket and the finder, `game.list`, F5's pairing step and `game.connect` skip it |
| One picture | the Game panel, `game.snapshot` and the Game window read one `render.picture` ring subscription (`Bridge.picture`). Moving the panel between the dock and the Game window keeps the session, its camera, pause, stream and input capture; only the surface changes ("Pop out") |
| Preview refusals | **Preview in game** says why it cannot run in the window's words, naming the controls a person sees (`App::in_game_off`: Play, the game link menu, Resume, Save and launch); `game.preview` keeps the method names (`App::in_game_available`). Each document kind has its own reason (`App::game_preview`) |

Play, warm previews and simulation resolve the game disc through
`App::play_disc` in `app/halo2_disc.rs`: the visible source's image or
extracted disc, the Halo 2 source retained when opening a loose derived
map, then configured disc discovery. The retained source supplies game
resources; the derived document keeps its own map and launch copy.

World readiness, Play controls and `game.wait_frame {level: true}` use the
same map identity comparison as `game.status.matches`: the document name
or its source cache header name. A renamed loose file can therefore show
the native level it actually contains. Document labels and placement/edit
addresses keep the file identity; `world.get.game.map` keeps the game's
reported identity. Live edit and sample checks still require their source
checksum checks.

`game.status` returns the session with its origin, rights, access, endpoint,
map, tick and placement beside the link and the picture
([agent-api-pairing.md](agent-api/agent-api-pairing.md)).

### Local games

Open the game link menu at the right of the bar. **Local games** lists
games that answered on this computer, with their map and process ID
or socket name. Start `h2` if the list is empty. The finder checks every
second in the background. **Rescan** requests another check.

Click **Connect** beside a game to open it in View mode. **Send edits
to game** is off. **Disconnect game** leaves the game running. The
picker stays hidden while a session is active, starting or reconnecting.
The menu uses `play::pair::Finder` and queues `Request::Pair` only on a
click (`ui::play::lab`).

### Pair over lab

**Pair over lab** pairs the one session with a game on a paired lab Mac, for
working on VR without running the game here (`ui::play::lab`). It is in the
bar's game link menu. The VR workspace uses that same session.
Nothing is paired until **Pair** is clicked.

| Field | Contents |
|---|---|
| Host | The lab host's name; `lab-mac` to begin with |
| Target | **Run job**: a running `run` job, by its number. **Player**: the game the host's player has open, with its process id if wanted |
| Allow player controls | **Player** only, off to begin with: the pairing only reads the game unless it is on |

**Pair** writes the address into `Play::socket_text` and calls
`Play::pair_socket_text`:

| Target | Address |
|---|---|
| Run job | `lab://HOST/0001` |
| Player | `lab://HOST/player` or `lab://HOST/player/PID` |
| Player with controls | either player address with `?act=1` |

Studio opens one [lab relay](../cli/lab-runs.md) per link on macOS.
Install matching `h2-lab` binaries beside Studio and on the host.
If the host lacks the `studio` command, the link reports which binary
needs updating. Pair again once the host supports it.

Run jobs allow controls. The host enforces the player read list and filters
`session.methods`. If the connection ends, pair again to choose the game.

The relay carries JSON calls only. Binary subscriptions and the local
shared-memory Game picture are unavailable.

The headset stays attached to the lab Mac. Enabling USB uses that Mac's
`adb reverse`. Disable removes a route this session made.

The VR workspace saves PNGs up to 16 MiB locally. Its live preview requests at
most 1280 pixels on the long side. Explicit shots and headset video keep
their own resolution.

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

**Game → VR** opens the VR workspace (`ui::play::vr_editor`, the tabs in
`ui::play::vr_inspector` and `ui::play::vr_perf`; the calls in
`play::vr_editor` and `play::vr`, [vr-editor.md](vr-editor.md)). It is one
header, one picture and one inspector, on the one game session.

```text
 VR  Next scene · Content stage…  [Stop]     (● Headset · USB · 72 Hz ▾)  ● Rec ▾  Screenshot ▾
 ───────────────────────────────────────────────────────────────────────────────────────────────────────
 View  Lens | Left eye | Body | Wide         1832 × 1920 each eye │ Performance  Hold  Camera  Controls  Settings
 ┌──────────────────────────────────────────────────────────────┐ │ ─────────────
 │                                                              │ │ Frame rate   Latency   Bitrate
 │            one picture, fitted to the canvas                 │ │ 71.8 fps     38.2 ms   46.0 Mbit/s
 │                                                              │ │ ~~~~~~~~     ~~~~~~~   ~~~~~~~~
 └──────────────────────────────────────────────────────────────┘ │ Where a frame's time goes …
 one muted line: what the picture is, or what is wrong            │ ▸ Test pose
```

| Part | Contract |
|---|---|
| Scene… | the Maps picker's level cards (grouped, searchable; [frame.md](frame.md#opening-a-level)) with **Content stage** at its top right: the stage, the open scenario or a Halo 2 map. Studio remembers the choice in the data root (`studio/vr-scene.json`) and leaves the editor's open scenario in place |
| Start VR test / Stop | The idle canvas starts the chosen scene in VR (`Request::StartVrScene`) or shows the reason it cannot start. The same space shows progress and offers retry on failure. Once connected, the header picker selects the **Next scene** and only Studio's own game offers **Stop** |
| Headset | Offline, **Headset** offers **Check Quest apps** over USB. With a game paired, a hollow dot means VR is off or waiting for a headset. A connected headset shows a green dot, route and refresh rate such as `Headset · USB · 72 Hz`. Amber marks a failed call. The menu holds the connection (route, display rate, picture, pose, port, the game's process, the cable's line) and **Turn VR on**, **Over LAN** or **Turn VR off** (`vr.stream.start` / `vr.stream.stop`; the process, map and session stay, and Disable releases the headset's input). After a USB enable, `adb reverse tcp:8771 tcp:8771` runs off the UI thread; no `adb`, no device or an unauthorised headset is the cable's line and the service stays open |
| ● Rec ▾ | what the game holds of the headset's motion (`vr.record.status`), **Save the last minutes** (`vr.record.save`), the recordings (`vr.recordings`), the speed and **Replay** / **Stop replay** through the game's pose path; after a replay, the hand ray's aim error ([agent-api-input.md](../../extensions/agent/agent-api-input.md#recording-and-replay-the-owners-headset-motion-through-the-real-game-code)) |
| Screenshot ▾ | a wide shot from the head's centre eye (fisheye by default; F12 takes one), both eyes, the left or the right (`vr.capture`); the file's name is the list's last line, and the wide shot's field of view, projection, size, level horizon and HUD are kept below it |
| View | **Lens**: the left eye cut to the lens's centre (the middle 72 %); **Left eye**: the whole eye; **Body**: the third-person orbit; **Wide**: the game's own flat picture. One picture, fitted, never the two eyes side by side. The eye views turn the headset stream on (`vr.capture {view: "eyes"}` at the Studio preview rate) and the others turn it off; **Body** turns the body camera on and the others turn it off |
| Orbit | on **Body**, a drag walks round the player and the wheel comes closer (`vr.bench` orbit, `render.view`) |
| State line | Hidden when idle. During a test a muted line shows launch progress or describes the picture (`The left eye at the lens's centre…`, `Drag to walk round, scroll to come closer · 35° round, 2.5 m away, 1.5 m up`), or the last failure in the editor's words with an amber dot (`play::vr_editor::plain_words`: no method names, no `VR frame:` prefixes). The stream's frames and polls never reach the status bar |
| Inspector | Up to 372 pt on the right, or below the canvas when the workspace is narrower than 580 pt. Sections include **Performance** (the default), **Hold**, **Camera**, **Controls** and **Settings** |
| Hold | the weapon in the hands (a menu of `content/vr/grips`), the hold for its class with sets **A** and **B**, **Copy to** the other set, the support hand, shoulder and steadying as labelled rows, **Better** / **Same** / **Worse**, **Save the hold**; with a grip open, the right hand's contact in centimetres, **Undo** and **Save the grip** ([VR bench](#vr-bench), [the grip edit](#the-grip-edit)) |
| Camera | **Follow the body** (the body camera), **Round**, **Away** and **Eye height** as labelled rows, **Reset camera**; what moves the body: **Live headset**, **Recording** or **Nothing** |
| Controls | a table of Action and Binding. A click on a binding listens (**Press a button…** in the accent) for the first controller input (`vr.hands`); a click again stops. A changed action is bright with an accent dot. **Reset all** and **Save** (`content/vr/bindings.yaml`) |
| Settings | **Pause menu** opens the game's own pause menu (`editor.pause_menu`), followed by the rows of Settings > Video from `settings.list {screen: "video"}` (`play::vr_editor::SettingGroup`): **Picture** (VR resolution, the Studio preview rate), **Comfort** (world scale), **Input** (what a plugged-in headset does) and **Video** (the flat picture's: field of view, lighting, shadows), each set live with `settings.set` |
| Test pose | a fold at the inspector's foot, closed at first: **Head turn**, **Head tilt** and **Head height** as labelled rows, **Hands**, **Send pose** (one `vr.pose.set` of head, derived eyes and hands). The game holds a pose for a second, so a pose is sent again to keep it |
| Cable loss | Studio polls `vr.stream.status` once a second. A headset pose that was held and goes away is named released on the state line; the service stays open for the headset to return |

Every value is a labelled row with its number beside the bar
(`controls::value_row`), a switch, a segmented control or a menu
([design-standards.md](design-standards.md#rule-1-no-number-boxes)). The
frame shots draw the workspace at 1600 x 1000, one shot per view and tab
(`headless::frame_shots::the_vr_workspace_shots`, `vr-*.png` in
`<temp>/studio-frame-shots/`).

`game.vr {op}` drives it for agents: `enable {lan?}`, `disable`, `pose
{yaw_deg?, pitch_deg?, head?, hands?}`, `capture {view?, fov_deg?, projection?, size?, level?, hud?}` (`view` is `eyes`, `left`, `right` or `wide`; a wide setting left out is the default, not the menu's), `recordings`, `replay {file}`, `replay_stop`, `perf` and `status`
([agent-api-pairing.md](agent-api/agent-api-pairing.md)).

#### Performance

The **Performance** tab (`ui::play::vr_perf`, data in `play::vr_perf`)
charts the game's `vr.stream.status` `perf` block and `timing`
([vr-head-look.md, "Performance profile"](../../extensions/game/vr-head-look.md#performance-profile)).

| Part | Contract |
|---|---|
| Frame rates | **Game** (the stereo draw feeding the stream), **Stream** (units on the socket) and **Headset** (its receipts, or its own figure), large, each over a sparkline of the last 60 s |
| Latency and bitrate | large, the same way. A line under them says which latency it is: pose to display as the headset measured it, else the estimate (the game's pose-to-socket median plus decode and display), else pose to socket only; the last two are amber. Under them **Drops** and **Jitter**, smaller. A cell's tooltip has now, mean and max |
| Stages | one stacked bar of the seven stage medians (Draw, Record, GPU, Read back, Copy, Encode, Send), then a row per stage with its median bar, a tick at its p95 and both numbers. Under Encode, indented and not counted again, its **Queue** (waiting for the encoder's submit) and **Work** |
| Slowest | the stage with the largest median, named with it |
| From the Mac to the eyes | **One way**, **Decoder queue**, **Decode** and **Display** with p50 and p95, from the eye wire's reports. One way starts at the frame's send, so it overlaps Send and none of these is stacked on the stages. Then measured pose to display (p50/p95) and the estimate, and over the window the frames lost (Mac and headset), pictures superseded before display and recoveries (and how many asked for a key) |
| Details | a fold: the picture's codec and size, target bitrate, keyframes, frame gaps, ack round trip, backlog and stalls, encoder queue depth, skips and drops, the headset's newest decode and display, CPU by part, the GPU stage |
| Foot | CPU, memory and the USB or LAN rate; **Record numbers** writes each sample as one JSON line `{t_ms, status}` to `<data root>/studio/vr-perf/vr-perf-<unix seconds>.jsonl` until **Stop recording numbers**; **Copy summary** puts now/mean/min/max/p95 of the rates and counters, the stage, encode and headset-link p50/p95 lines, pose to display, the wire's counts and the bottleneck on the clipboard |

The poll is once a second. While the tab is drawn, or a record runs, or an
agent read `perf` in the last 30 s, it is twice a second and each reply is
kept in a 60 s window; with none of those nothing is kept.
`game.vr {op: "perf"}` answers the window:

| Field | Contents |
|---|---|
| `series` | a value per sample, `null` where not reported: `game_fps`, `stream_fps`, `headset_fps`; `latency_ms` (the best of the three), `pose_to_display_measured_ms`, `pose_to_display_measured_p95_ms`, `pose_to_display_estimate_ms`; `encode_queue_ms`, `encode_work_ms`, `one_way_ms`, `one_way_p95_ms`, `app_queue_ms`, `decode_ms`, `decode_p95_ms`, `display_ms`, `display_p95_ms`; `mbps`, `drops_per_s`, `jitter_stddev_ms`, `ack_rtt_ms`, `cpu_percent`, `backlog_kb`; `wire_lost`, `wire_superseded`, `wire_recoveries` (counted since the sample before) |
| `stats` | latest, mean, min, max, p95 of each series but the three wire counts |
| `latency` | `{ms, source}` of the newest sample, `source` being `measured`, `estimate` or `game` |
| `wire` | `window` (counted across the window, surviving reconnects) and `connection` (the headset's current totals): `lost`, `dropped_mac`, `dropped_headset`, `superseded`, `recoveries`, `keys_asked`; `null` with no wire |
| also | `window_s`, `samples`, `t_ms`, `latest` (the newest `perf`, `timing`, `stream`), `bottleneck`, `recording` |

A series without `p95` in its name holds each window's median.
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
| Hold | Labelled rows, each number beside its bar, for the support hand's reach (`hand_aim.fore_grip_in_m`, `fore_grip_out_m`), the shoulder (`arm_ik.shoulder_in_head`) and the aim filter (`hand_aim.min_cutoff`, `beta`). Each change is `vr.tuning.set` of the whole tuning: the one the game held when the bench first read it (`vr.tuning`) with these five fields replaced. A value the game cannot run on (`in` above `out`, a cutoff of 0) is refused in the section before it is sent |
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

The hidden editor game publishes frames without acquiring a drawable. Its presenter
(`app::GuestHost::presenter`) submits the current frame, then waits for
the previous frame’s GPU completion before drawing another. This keeps
at most two frames in flight in normal operation.

The picture worker can copy a recent frame while the presenter waits
with the handoff lock free. A two-second timeout reports a stalled GPU
and lets the render thread service shutdown.

The World, game window and film stage mark their feed visible while drawing.
A new frame wakes one draw. User input keeps its own full-rate interval.

A hidden pane stops requesting redraws after the visibility grace period.
On disconnect or a transport change, `GameViewUi::retain_feed` releases
obsolete texture registrations.

The game publishes its presented frame through a new host method group,
`render.picture`, fed from the frame source the window shell and
`host.screenshot` already read (`crates/apps/app/src/frame.rs`,
`FrameSource`), or from the headless GPU target on a game with no
window.

- **Frame rate.** The picture is the game's display frames, not its
  scenes: the editor game runs `graphics.fps` 120 and the render thread
  draws the newest scene at every display slot while the editor camera is
  live, so the World moves at the display rate with the simulation
  unmounted and while it plays. The game's tick (30 Hz) and vblank are
  untouched. The camera reaches the render thread as `render.view.live`
  (answered on the connection, never waiting for a guest frame), on a
  connection of its own; the first pose of a game and a pose after a
  refusal go by `render.view` on the pairing's link
  (`play::camera::Sync::step`,
  [Live camera and latency](#live-camera-and-latency)). The frame-scene design is
  [frame-scene.md](../../engine/frame-scene/frame-scene.md), section 7,
  "The live camera".
- **Local on a Mac: shared GPU surfaces.** Studio asks first for
  `render.picture.open {transport: "surface"}`. The game copies each
  presented frame on the GPU into one of three IOSurfaces at the frame's
  own size and answers with the path of a small block they agree through
  (the pair's ids and generation, a sequence per surface, the newest
  frame, Studio's holds). Studio opens the same surfaces by id and draws
  the newest as a texture, with no readback, no CPU copy and no upload,
  at every frame the game presents (up to 240 a second). The block's
  protocol is in [agent-api-render.md](../../extensions/agent/agent-api-render.md#picture-feed-renderpicture).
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
- **The surfaces, frame by frame.**

  ```
   game (agent-picture worker)              Studio (main thread)
   claim the free slot (seq odd) ─┐         take newest: hold slot, seq even?
   GPU copy frame → surface[slot] │         draw surface[slot] as the World
   wait for the copy              │         submit the frame
   publish: seq even, newest ─────┘──────>  after_submit: release the old slot
                                            once the GPU is done with it
  ```

  The game never writes a slot Studio holds, and Studio never takes a slot
  being written. Studio holds at most two slots: the one it shows, and the
  one its GPU is finishing with (released in a GPU-done callback, which wgpu
  runs only when the device is polled, so Studio polls its device every loop
  turn while a surface picture is open: `Picture::releases_pending`,
  `main.rs`). The third surface is the game's, so it writes a frame at
  every present and never over a frame Studio has not taken (it overwrites
  the unread newest only when the other two are held).

  A frame taken but replaced before any GPU submission drew it (a covered window, a hidden
  pane) is released at once (`Surfaces::show`); a drawn slot no GPU
  submission released (a headless run) after 100 ms (`play::picture`,
  `RELEASE_AFTER`). A covered window takes frames every 4 ms while its pane
  was shown in the last half second, then the game's copier idles; the
  camera is pushed from a drawn frame, so a covered Studio sends none.
- **Dropped.** `dropped` (`game.status`' `picture`, `view.stats`'
  `render_view`) counts the frame numbers the game published that Studio
  never took: Studio took a newer one first (the game presents faster than
  Studio takes) or the game overwrote an unread frame. It is not a count of
  frames the game failed to draw. Frames the game skipped because Studio
  held every surface are not published, so they are not counted (the game's
  `render.picture.status` `frames` and `surface_copies` say how many it
  wrote). With three surfaces and Studio looping at its display rate it
  stays near zero.
- **Falling back to the ring.** A game that refuses the surface (an older
  game, a device that is not Metal with unified memory) is asked for the
  ring on the same connection. Surfaces Studio cannot open
  (`IOSurfaceLookup` refuses the id) or Metal will not wrap as a texture
  give the ring too, once per picture, with one stderr line; the last
  frame stays on show until the ring's first. `game.status`'s `picture`
  and `view.stats`' `render_view` say which (`transport`, `source`) and
  why (`fell_back`). The surfaces are global IOSurfaces: Apple has
  deprecated those for a Mach port handed over a Mach or XPC channel,
  which Studio and the game do not have; a macOS that stops looking them
  up gives the ring, not a broken picture.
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
| Dock | none: `AppConfig::tool_owned` sets the macOS activation policy before the event loop starts (`shell::owned_policy`): Prohibited for a hidden window, Accessory with `--window`. The game never shows in the Dock or the app switcher, has no menu bar, sets no Dock icon and does not activate itself on launch; a `--window` game still takes focus when Studio asks (`editor.focus`). That needs an `h2` built with it: `launch::find_h2` takes the `h2` beside the file a symlinked editor points to before the one beside the link, so `~/.cargo/bin/h2studio` into a checkout runs that checkout's `h2`, not a dangling link's fallback (an older lab copy, which shows in the Dock) |
| Owner | the game is Studio's. Studio passes its pid as `H2_EDITOR_PID` (`Launch::command`); the game checks every 500 ms that Studio is still its parent (or, run by hand, still alive) and ends itself as on SIGTERM once it is gone (`play_cmd/editor.rs`, `watch_parent`). Studio holds the child as `launch::OwnedChild`, which kills and reaps it when dropped; a new launch stops the old game first (`Play::run_preview` calls `stop_game`), and a reconnect only opens a new link to the same socket, never a second game |
| Window | none by default: `AppConfig::hidden` creates the window invisible and the picture goes to the ring. `--window` shows it as well. A hidden window, not `h2 serve --level` (which takes no level) or a window-less GPU target (not built), because the ring reads the frame handoff the guest fills, which the guest's own pacer drives whether or not the window is drawn ([agent-api.md](../../extensions/agent/agent-api-render.md#picture-feed-renderpicture)) |
| Session | a local game; Live, System Link, film and input recording are off, so every edit method is allowed. With `--bots N`, a System Link lobby on loopback XNet that only this Mac's phantoms join ([Bots](#bots)) |
| Edits | the pairing starts in Edit, as a game Studio launches does |
| Socket | the private socket Studio names (`H2_AGENT=<cache>/editor-<pid>-<n>.sock`), which other clients do not discover as the shared game |
| Audio | An editor launch passes `--no-audio` unless the Game menu's **Game audio** is on (`Bridge::game_audio`, off by default, saved in the layout's `[Studio][Game]` section, `game.settings {game_audio}`). The meters still read. Changing it restarts a game at rest. A playing game keeps its sound until its next start. |
| Size | `--editor-size WxH` sizes the hidden window to the World picture in physical pixels, excluding the strip and footer and including any [overscan](#the-pictures-size) (`Launch::command`, `Play::world_size`). |
| Loading screen | none, and Studio shows none of the load ([No loading screens](#no-loading-screens)) |
| During the load | the game's status says it is loading, with the stage (`session.status`'s `load`, [agent-api-session.md](../../extensions/agent/agent-api-session.md#during-a-map-load)). The canvas shows the current stage and percentage from the game. Studio sends no `render.view`, `editor.link`, `editor.marks` or `edit.map` while `load` is set (`Play::game_load`), keeps quiet about `LOADING` refusals and the timeout of a call queued as the load began (`Play::quiet_refusal`), and sends the camera, the presence and the tag-index read once a status has no `load`. The camera waits for the game to name its map too; a refused `render.view` is sent again at most once a second (`camera::RETRY`), with one console line for a run of refusals |
| Hold | `--editor-hold` (editor only): the level's load unmounts the simulation (`game_core::sim_mount`, set by `boot` as `level_boot::set_holder`) instead of pausing the game. The frame runs and draws every frame at the game's rate; only the tick count is answered 0 (a before-hook on `GAME_UPDATE_TICKS`, ordered last, as Theater's pause answers it), so no AI, physics, script or clock moves. The agent is told (`Agent::set_unmounted`): it serves game methods between frames as it does paused, and reports no load. `sim.mount {mounted: true}` runs the sim; `sim.mount {mounted: false}` puts it at rest again ([The game at rest](#the-game-at-rest)) |
| Frame rate | For this launch, `launch::editor_fps` selects 60 on displays up to 60 Hz and 120 for faster displays or an unknown rate. The player's saved setting stays intact. |
| Pause | paused when Studio says so (or held, above); never by a focus change of its own |
| Menus | the in-game pause menu is suppressed: `editor::NoStart`, a pad gate added after the debug menu's, clears Start on every pad (the window's Escape and `input.pad` too), so the guest never sees it; Start goes to Studio. One press passes: a request for the pause menu (`editor.pause_menu`, Studio's **Pause menu** button, the Quest app's Game menu row as `POST /app {op: menu}`) holds Start down on the first pad for a few polls (`agent_proto::editor::pause_menu`) |
| Code | the fast tier ([cranelift-tier.md](../../recompiler/clif/cranelift-tier.md)), or clang's module when it is current. It never builds one |

#### Held until Full

With Live World on, the Studio window keeps a [warm game](loading.md#the-world-while-a-level-loads)
ready before map selection. Opening a supported level gives that process
the map and leaves it at rest (`Play::drive_rest`, `--editor-hold`).

The World shows one quiet line after the read until the game presents the
level. With Live World off, the World offers to enable it.

**Walk here** resumes a held game (`Play::walk_here`). **Launch** starts the game
unheld (`Request::Launch`). The launch's own finish
(`Play::finish_playtest`) resumes only a launch that is not held: a held
multiplayer level resumed there played its round to the end, and the engine
went to its main menu.

An initial socket retry preserves an owned launch's readiness wait even
when the level provides its spawn and no editor placement is pending.
The link still needs fresh capabilities and status to finish the launch;
an interrupted dispatched move is not replayed.

View and lighting changes leave it held. Active tests keep running while
a script or another editor is in front.

The held game draws its first level frame from the launch pose. Studio
waits for an in-level status before sending the latest camera over
`render.view`. The game can report its map name before activation clears
private views. A new connection starts with no camera retry delay.

#### Follow the open map

The live view shows the open map, and only it. Studio's own engine on its
main menu (`phase` `menu`) is handled at the status poll that shows it
(`Play::follow_open_map`):

| Before the menu | What Studio does |
|---|---|
| It had been in its level (a round that ended, a test that finished) | starts the live view of the open map again, held (`App::world_live_restart`; only a live view the owner switched on), once; that start must reach its level before another follow |
| It never reached its level | the start failed: `<level> did not open in the live view: <reason>`, the reason read from the engine's log (`launch::menu_reason`, the level boot's `not the requested level` line, [level-boot.md](../app/level-boot.md#what-a-run-says)). The engine is alive on its menu, so the World says `The level didn't load` (phase `load_failed`, not `exited`) with **Reload level** and **Stop** on ([the status screen](#the-worlds-loading-and-recovery-screen)). A level that comes up after all clears it |
| A `--bots` start (its lobby is on the main menu) | waits: the menu before the level is the lobby |
| A start on `mainmenu` (`launch::is_main_menu`, the menu's flythrough) | nothing: its menu is its level (`world_cut::Cut::reached`, `world_cut::on_main_menu`), the World cuts to it, and no player is placed |

The live view follows the open **document** too: a game Studio started for
a document ends, in any state, when another document opens
(`Play::follow_document`, which also drops a spawn wait left from the old
level). The next frame starts the new level at rest from its pinned store
layout or private copy (`drive_rest`). Studio keeps one game on the open level.

A game booted at rest (held) waits for
no spawn: its launch is done when the level is up. A spawn wait that times
out leaves the game running and its boot over, never `booting`.

No failure starts the live view again on its own; **Reload level** or
**Restart game** is the owner's ([design-standards.md](design-standards.md#editor-words)). A start
that dies before its link says `The live view closed before it showed
<level> (<exit>)`; the command line and the log path are in the Log.

`play::launch::Launch::editor` adds `--editor`; `game.start` sets it, and so does F5 (`Play::launch_copy` is `start_own`). The header's **In game** on a variant uses the same launch with its current record. On a script it reloads the own game, starting it if needed. The map is the open project's last
build ([tag-workspace.md](../../tools/workspace/tag-workspace.md), "Projects"): a package by its
id, or a pinned store layout or play copy for a disc level.

**Which level the game opens.** `launch::write_launch_copy` resolves the
open document against the disc's levels and the installed campaigns
(`level_boot::resolve_in`); a disc that cannot be read, or lists no campaign
or multiplayer map, is an error that names the disc path. A level that is
neither (a map made in Studio, a derived package's sources, a loose
scenario) starts from its tags as they are (`launch::tags_launch`): the
play copy, unsaved edits included, is written under the document's own name
in the map override folder, and the game resolves that name from the copy's
header (`level_boot::tags_request`, which also resolves a map of the tag
store by its manifest).

No package is made and no build step is asked for;
the panel shows "Preparing the live view of <level>…" while the level loads, and never again once the live picture is up on that level (`play::world_cut`). The level boots
straight in (no main menu, attract or sign-in, above). The game's agent
`game.load` resolves names the same way.

**Starting from the store.** For a clean Map native document backed by
the store, `Play::store_preview` passes the level name, source kind and
recorded file hash to the game. The game pins that layout for live edits
([Map overrides](../../runtime/vfs/storage.md#map-overrides)). A package,
a changed document, custom variant or loadout, or sky tags to install
requires a play copy.

**Preparing the play copy.** When the automatic start needs a copy,
Studio captures the document's edits and area record in a
`scenario_edit::save::PreviewSnapshot`. A worker opens the source map and
writes the private copy while the editor stays usable (`play::warm_copy`).

Studio checks the open document, source and edits again before publishing
the result. A changed document gets a fresh copy. Switching maps, attaching
a game or launching manually supersedes the pending start.

Explicit launches and reloads write their copies through
`scenario_edit::save::save_preview` (`launch::write_copy`). Both paths use
the same checksums and atomic rename as Save. Only a map the user keeps
waits for a disk sync. A foreign sandbox built by the game skips the copy.

**Cameras.** Outside Play (the simulation unmounted) there is one
camera, the editor camera, flown over the picture with the editor's
controls (right mouse and WASD, Alt + left orbit, middle pan, wheel), and
it drives the game's `render.view` every frame it moves. Choosing Render,
Stop and a game at rest leave any other camera for it
(`Sync::editor_at_rest`), and a connected game's follow mode goes back to
free flight. The Camera menu offers no choice then. During Play its
**Play** row offers two (`play::camera::Mode::PLAY`), **Spartan** being
the default:

| In the menu | `game.camera` mode | What the game draws |
|---|---|---|
| **Spartan** | `player` | the game's own first-person view, with the HUD and the game's own lens |
| **Free cam** | `editor` | the editor camera, flown with the editor's controls while the simulation runs |

A third mode, `free`, is for the API and the cinematics alone (below).

**Out of his head.** The frame the World stops showing the Spartan's view
(Stop, Free cam picked while playing), the editor
camera is put in his eye with his lens, and flies back and up to a spot
3 m behind and 1.5 m above, looking at him, brought in short of the
first surface between (`play::fly_out`, `Play::drive_fly_out`):

| t | Eye | Lens |
|---|---|---|
| 0 | the Spartan's (the game's first view of the first player, else the unit's eye along its aim) | his |
| 0 to 1 over 0.6 s, eased | straight back and up, only away from him | blended |
| 1 | behind and above, looking at him | the editor's (70 by default) |

The game goes on drawing the frozen Spartan with his gun
([editor-play.md](editor-play.md), "The Spartan stays"), so the camera is
never left in his head, where the gun is across the whole picture:

- The flight is stepped by Studio's update, not by the viewport, so it
  lands under `h2studio --serve` too.
- Camera input ends the flight where it is, or 1.1 m out of him
  (`fly_out::OUT`) when it is nearer.
- With a wall at his back the spot is beside him or before him.
- A camera placed by something else (`view.camera`, a framing) ends the
  flight and stays.

The camera ends there, so the Draft and the game at rest both start from
it; the flight back into his eye is not drawn.
- `free`: a private world view (`render.view`,
  [content-stage.md](content-stage.md), S4), placed once at the viewport's
  eye, or at the `eye` `game.camera` gives, or at a cinematic's camera
  (look-through), and left there; it takes the editor's lens when that
  changes. Placed at a pose it stays outside Play; with no pose it gives
  way to the editor camera there. It is never offered in the UI.
- `editor` (Free cam): the view driven by Studio's viewport camera every
  frame, so the viewport and the Game panel show the same eye. The eye
  is sent at most once a frame, and only when it changed. Choosing
  Spartan resets `render.view`. A new game is told the camera again. In
  Play the editor camera flies over the game's picture
  itself (`Viewport::camera_input`, called from `game_view::edit`).

`free` and `editor` send the editor lens with every pose (`fov`): the
Camera menu's **Field of view**, 70 degrees by default (30 to 110,
`camera::DEFAULT_FOV`, `view.camera {fov}`), in the game's measure,
horizontal degrees across a 4:3 picture. The game is Hor+ down to 4:3, so
a wider pane shows more at the sides at the same vertical lens, and Studio's
own frame uses the same vertical lens (`camera::vertical_of`, `Pose::of`). A
pane narrower than 4:3 is the game's other half of the rule
(`canvas_fit::Lens::for_window`): it keeps the 4:3 horizontal lens and grows
the vertical one. `Pose::of` sends the smaller 4:3 lens whose drawn vertical
field is the viewport's, and `Pose::camera` rebuilds the field the game draws
(`camera::lens_vertical_for`, `camera::drawn_vertical`), so Edit, Render and
the overlays agree at any aspect.
The pose last sent (`Sync::drawn`) is then the whole camera the picture
was drawn from, which editing in the panel needs.

**Overlays.** In editor mode the game can draw its debug views into its own
picture. The picture starts clean, with the selection's marks alone:
**Controls → Overlays** in the game picture turns each one on or off, and
[Show](#whose-marks-draw) keeps Studio's own markers and volumes drawn.

| Overlay | Drawn by | On at start |
|---|---|---|
| Selection | `editor.marks` (`play::presence`) | yes |
| Trigger volumes, kill volumes, invisible barriers | `debug.view` | no |
| Spawn points, netgame flags, nav | `debug.view` | no |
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

The World waits for a frame of the level on every launch and reload.
It skips menus, movies and the game's loading screens; until the frame
it shows Studio's one quiet line ([loading.md](loading.md), "The World
while a level loads").

```text
World:  one quiet line                                        ──► the game's render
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

On Studio's side the World shows its line until the game's first
frame in the level (`play::world_cut::Cut`). A game names its level's map
as soon as the cache is read, before the level is drawn, so the map alone
is not the cut.

Each polled `session.status` feeds `Cut::observe`: the
first status with phase `gameplay` or `cinematic` and mode `campaign` or
`multiplayer` records its present count, and the World shows the ring's
frame only once that frame's present count is higher
(`PlayUi::show_engine_picture`). A load, the main menu, a lobby or a
reload Studio asked for (`reload_copy`) starts the wait over; so does
every new pairing. While it waits, the canvas shows a spinner and the launch or connection
status at the bottom left (`PlayUi::world_note`, `toasts::loading`).

A reload keeps the editor's view. The load releases the game's
`render.view`, so the reloaded level's first frames are drawn from the
game's own camera. When Studio places the view (the editor or free
camera, `Play::places_view`), a reload's cut (`Cut::reload`) also waits
for the eye:

```text
reload asked ─► level up (status) ─► render.view placed again ─► its answer ─► next status N ─► frame N+1
                 view.forget()         (the editor camera)         Cut::eye_placed                ▲ the cut
```

A placement that never answers holds the picture `EYE_WAIT_FRAMES` (90)
frames past the level's first at most. Playing as the Spartan, the
level's first frame shows. The selection and the editor camera are
Studio's, and a reload leaves both as they were. Tests:
`studio::play::world_cut::tests::a_reload_is_first_seen_from_the_editor_camera`,
`studio::play::tests::a_reload_names_its_edit_and_comes_back_at_the_editor_camera`,
`studio::play::stress_tests::an_edit_that_loads_the_level_again_does_not_start_play`,
`studio::play::stress_tests::a_refused_load_at_rest_starts_the_level_again_at_rest`.

### Menu work at launch

An editor boot into a level still has a main menu to go to (a round ends, or
the pause menu quits), and the level and the session use much of what the menu
does. It skips the campaign level pictures alone
(`crates/apps/boot/src/menu_work.rs`, `campaign_pictures`):

| Launch step | Editor boot into a level | Why |
|---|---|---|
| Campaign level pictures: reading the cards, the game picker's art, `campaign-cards` on mainmenu and their 4x copies | skipped | only the level select draws them. A menu reached from such a game is served mainmenu without them |
| Map list install (`new_maps::install_at_boot`) | runs | registers the paths of store and package levels, Halo 1 and Halo 3 ones too, and mounts packages |
| Map select (`map_select::prepare_at_boot`) | runs | `game.load` of a Firefight kit, `maps.list` and the publishing of packages written while the game runs read its catalogue |
| Campaign records (`campaigns::boot_state`) | runs | a campaign level loads with them |
| Map list growth, button icons and weapon glyphs (`workspace::KitInputs`) | runs | the fonts draw the HUD |

A boot with no level, `--bots N` (its lobby is on the main menu) and every
player's boot make the pictures. An editor boot does not set
`Host::levels_only`, which also drops the map select and every kit input.

### The game at rest

Opening a map starts its game in the background, once per map, with the
simulation unmounted. Direct disc and store opens can overlap renderer
startup with [the scenario read](loading.md#the-world-while-a-level-loads).
Studio pairs the game after installing the document (`Play::drive_rest`, `Request::StartAtRest`,
`--editor-hold`). The game draws the World through the editor camera.
`Play::live_pump` sends Environment and Lighting changes as they happen.

After Stop, an unmounted game keeps receiving live edits. Changes that
require a layout reload wait for Play. A game with only session pause
also waits for Play to receive edits. In a game at rest since its start,
an edit that needs a layout reload reloads the level at once and ends at
rest (`Play::reload_at_rest`): only Play mounts the simulation. When the
game refuses the reload, the one started in its place is at rest too.

| Step | What happens |
|---|---|
| Open a map | The renderer's own process draws the World while the game starts at rest behind it, then the game does ([level-view.md](level-view.md)) |
| The game is set to start on Play, or never | The renderer's picture stays. With none, **Enable Live World** sets the game to start in the background and starts the open level at rest. The note is a solid card over the World (`controls::empty_card`), so the marks under it never show through its text |
| The game cannot start | The empty World shows the reason and **Restart game** (`Play::retry_rest`) |
| The level falls back to the game's menu | The game is alive: the World says `The level didn't load` with **Reload level** (`Play::reload_world`, which ends that game and its link and starts the level again) and **Stop** |
| The game exits | started again once, at rest, after 2 s; a second exit in a row stops with the reason and **Restart game** ([When the game exits](#when-the-game-exits)) |
| **Play** | `sim.mount {mounted: true}` and the player at the editor camera, in the same game: no second boot; the World shows the game's picture |
| **Play** with no Spartan | the first row: Walk here at the camera's position |
| **Edit** (F6, the bar's Edit button, `game.mode {mode: "edit"}`) | the Spartan is read (`sim.objects`), then `sim.mount {mounted: false}`; the picture stays live on the free editor camera, flown out of his head; **Play** (F6 again) mounts it from the same tick with the same Spartan; Shift+F6 or Shift+click is Spartan to camera, a Walk here that replaces him ([editor-play.md](editor-play.md), "Edit and Play") |
| **Stop** (Shift+F5, the session menu's End) | the Spartan is read the same way and stays in the game in his pose; `sim.mount {mounted: false}`, and the state is `warm` |

The start is short because the held game does only what a held game
needs ([the boot timeline](notes/2026-12-07-game-boot-timeline.md)): it
boots straight into the level (no intro or menu), with no audio device, no
Live, no Theater film and no telemetry, on the pinned store level or play
copy (`H2_MAP_DIR`), and without the bots' nav worker. `--editor-hold` with no
`--bots` leaves that worker for the first mount: `sim.mount {mounted: true}`
starts it for the level (`sim_mount::defers_bot_nav`, `on_next_mount`).

Its visibility grids were the single largest cost of the level's load, and
a game at rest runs no bot. The background lighting rebuild (the scan and
the bakes, `auto_rebake::wait_for_play`) waits for the same first mount, as
it competes with the first frames and nothing at rest reads its bakes.

An editor game imports nothing, whatever the store holds: no Halo 2, Map
Pack, Halo 1 or Halo 3 import, no "Finishing" step (store levels, nav
meshes, variant port) and no built-in Firefight kit build run before the
boot (`play_cmd::editor::boot_work`). It plays the store as it is. A store
the current converter would call stale (a new converter version, a missing
sheet) still boots.

Studio qualifies disc filenames such as
`halo2/zanzibar` while keeping `zanzibar` for the map override.
Imported documents keep the game's prefix, such as `halo3_zanzibar`.
An editor launch reports the resolver's actual reason for a failure.

Studio opening a disc or map starts no import either: its content scan and
tag extraction run on workers and an install is a job the owner starts.
Theater's film, Live, telemetry and the host lobby start nothing in an
editor game (`editor mode records no film`, the Live flags refused, no
upload config); Forge's and Firefight's hooks are in the hook plan, which
is built once, and start work only when a Forge session or a Firefight
round does. `load.timeline`'s `launch` reads the boot phase
by phase, up to `first level frame`.

**Start the game** in the Game menu, or `game.settings {game_start}`, turns
the start at rest off ([level-view.md](level-view.md#starting-the-game);
off under tests). A game that does not offer `sim.mount` plays and stops
as a paused warm game does ([Play and the warm game](#play-and-the-warm-game)).

The picture reaches Studio through the game's shared GPU surfaces, drawn
with no copy at the game's own size and rate, else through the
shared-memory ring, one CPU copy a frame ([Frames](#frames)).
`view.stats`' `render_view` reads which, the game's and Studio's frames a second, and the input-to-photon estimate.

### When the game exits

An own game that exits without Studio ending it (`Play::child_exited`,
`play/exit.rs`):

```
exit ─> Exited {code, signal, why, tail, log} ─> the Log and session.log
  at rest or played, not restarted yet ─> at rest again after 2 s (restarts = 1)
  restarted already                    ─> stop: the reason and Restart game
  a start for Play, its level not up   ─> stop: the reason and Restart game
```

| Part | What |
|---|---|
| The Log | an error line, `The game was stopped by signal 11 (SIGSEGV): <last log line>` or `The game exited with code <n>: ...`, then the game log's last 20 lines and its path. `session.log` reads the same lines. A crash report found later adds `the game's crash report: <path>` |
| The World | the renderer's picture with the reason and **Restart game** under it ([level-view.md](level-view.md#who-draws)). With no such picture, and under its **Details**, the loading and recovery screen ([below](#the-worlds-loading-and-recovery-screen)): the restart due with its count and backoff, `The last game stopped: <reason>` on the new start until its picture shows (`recovery.after`), then, when that one ends too, the crash with its log, its crash report and **Restart game** |
| The restart | once in a row (`exit::MAX_RESTARTS`), after `exit::BACKOFF` (2 s). A game that ran 60 s or more before it exited has its restart owed again (`exit::STEADY`). **Restart game** clears the count. A game that was played comes back at rest, not in Play. A film, a stage and a package preview are not started again |
| Another level | an exit belongs to its level (`Play::exited_on`): while another level loads the old one's game is not started, and the next level's first start waits for nothing and owes its own restart |
| A stop meanwhile | `game.stop` and the screen's **Stop** call off a restart that is due and a start still being prepared, with no process to end yet (`LinkView::start_due`) |
| The crash report | for a game stopped by a signal, the newest `~/Library/Logs/DiagnosticReports/h2-*.ips` written since it started, of its pid (never Studio's `h2studio-*`), looked for once a second for 20 s after the exit (ReportCrash writes it a moment later; `play/crash_report.rs`, `Play::look_for_crash_report`). Its crashed thread's top 12 frames and exception are kept |
| The game's log | everything the game printed, in `<data>/logs/preview/<unix>-<pid>-<n>.log` (`launch::log_file`: when this Studio first started a game, its pid, and the launch's number), beside the `logs/play` of a windowed `h2 play`. It stays after Studio closes. The newest 20 are kept (`launch::LOGS_KEPT`, pruned at each start). The crash screen and `game.status` (`exited.log`, `recovery.log`, `world.run.log`) name the path |
| The answers | `game.status` and `view.stats`' `world` give `exited {code, signal, why, log, restarts, pid, report}` and `restarts`; `game.status` gives `recovery` |

### A link lost to a game that ended

A broken link (`Broken pipe`, a closed socket) is checked against the own
game before the World says it reconnects (`Play::on_event`, `Event::Lost`):

| The own game | What the World shows |
|---|---|
| its process has exited (`Play::reap_child`, asked on the loss, not at the next frame) | the exit, as [above](#when-the-game-exits): its code or signal, the log's last lines and its path |
| its process runs, and its log says the game in it stopped (`app: guest thread exited: …`, the window kept open with `The game crashed`; `exit::guest_stopped` over the log's last 64 KiB) | the same exit, `The game stopped inside its window (<how>); Studio ended its process`: Studio ends the process, whose game answers nothing. Read on the loss and once a second while the link is down (`Play::look_for_guest_stop`, `exit::GUEST_LOOK_EVERY`); an F5 start again after the line (`play: starting the game again`) is a running game |
| it runs | `reconnecting`, `Studio's game is still running` |

### The World's loading and recovery screen

(Also the World's status screen: [Phases](#the-worlds-phases), [Runs and the first failure](#runs-and-the-first-failure).)

While the World asks for the game and has no picture of the level, it
draws one screen over itself for the state the game is in
(`play/recovery.rs`, `recovery::state`, a pure function of what `Play`
holds; `Play::publish` keeps it in `app.pairing.recovery` once a frame,
`ui/play/recovery.rs` draws it from `PlayUi::world_note`). No toast says
the link was lost or is back: the screen does, and the Log keeps one line
of each.

```
stopped on purpose, no game     ─> stopped
restart due (rest_due)          ─> restarting
exited, no game, not paired     ─> crashed
start failed, own game still up ─> load_failed (the level fell back to the menu)
start failed, no game           ─> failed
link retried                    ─> reconnecting
link given up                   ─> lost
retry asked, no game spawned    ─> retrying
own game up, no picture yet     ─> starting
otherwise                       ─> none (the picture, or the idle card)
```

| State | The screen |
|---|---|
| starting | `Starting the live view of <level>`, the time so far and the steps (Start the game, Connect to the game, Load the level with the game's load line, First picture), done, under way or to come. After 8 s (`recovery::SLOW`): `This is taking longer than usual: waiting for <what the step waits on>`. A reload Studio asked for (`Play::reload_why`) is titled `Reloading because you changed <what>…` (`Reloading the level…` with nothing pending), counts from the ask, and carries the not-answering line when the game holds a request ([A slow game is waited for](#a-slow-game-is-waited-for)) |
| restarting | `The game stopped. Restarting…`, why it ended, `Restart <n> of <exit::MAX_RESTARTS>, <exit::BACKOFF> after the exit; starting in <t>` |
| reconnecting | `The link to the game dropped`, why (`Broken pipe`), what is known of the game (`Studio's game is still running` with its own process up and its game not stopped, else `The game may still be running`; the process is asked on the loss itself, [below](#a-link-lost-to-a-game-that-ended)), how long the link has been retried and when Studio gives up (30 s with no answer, `link_watch::gives_up`) |
| waiting | `Waiting for the gameâ¦`, why the link dropped, the game's load line when it loads, how long it has waited and `the live view resumes by itself`: the new link answers, the game is busy ([A slow game is waited for](#a-slow-game-is-waited-for)) |
| lost | `The live view was lost`, why, and what is known of the game |
| stopped | `The live view is stopped`; it stays stopped until **Start live view** |
| crashed | `The game crashed` (a signal) or `The game stopped` (a code), the reason with the exit's own words taken off (`crash_reason`), then `Stopped by signal 11 (SIGSEGV)` or `Exited with code 101` and the restarts spent on one dim line |
| failed | `Live World couldn't start` and why |
| load_failed | `The level didn't load`, why, and that the game is still running on its menu |
| retrying | `Starting the live view again…` and `Last attempt: <the last reason>` until a game is spawned (`Play::retrying`, cleared by the spawn or a new failure); after 8 s with nothing started, `Nothing has started after <t>` and **Try again** |
| any, the reason an `h2` older than Studio ([below](#an-h2-older-than-studio)) | `Live World couldn't start`, the one sentence (`This h2 is older than ick: it doesn't know the setting game.sandbox.`) and how to rebuild it (`h2_settings::REBUILD`) |

The screen is one card, drawn once, centred in the World (`recovery::body`, `card`): a 1 pt border, 6 pt corners and a dialog body's 16 × 14 pt inset (8 × 6 in a short pane), a little above the middle (`card_top`), as wide as the column (`column`, at most 620 pt).

```
╭──────────────────────────────────────────────╮
│ The game stopped                    (title)  │
│ the reason: one line, cut at 200 characters  │
│ Exited with code 1 · restarted 1 of 1 times  │
│ [ primary action ]  [ Stop ]  [ More ▾ ]     │
│ Exited · b20_the_occupation · attempt 2 · mac│
│ ▸ Technical details                          │
╰──────────────────────────────────────────────╯
```

The reason shows its first line, cut at a word before 200 characters (`clip_reason`). Under the actions one dim line says the phase, the map, the attempt and the host (`context_line`: `Waiting for the map · ascension · attempt 2 · mac`). **Technical details**, folded, holds the rest: the whole reason when the card cut it, the first failure when it is not the reason shown (`First failure (run 1): ...`), the log's last 10 lines (the crash's, else the first failure's), the crash report's name, exception and top 8 frames, and where the log is. A start under way has none.

The card sits in a pane of exactly the World's rectangle that scrolls when the card is taller (`recovery::draw`), so no action or diagnostic is drawn outside the World at any size, from the smallest floating World (240 × 160) up. The actions come straight after the title and reason, before any detail, and wrap at the card's edge (`controls::action_group`). Every line wraps at the card's edge too. Below 260 points of height the card starts near the top, the reason is one line (all of it on hover) and a start shows only its step under way and the time so far.

```
[ primary action ]  [ Stop ]  [ More ▾ ]
                               ├ the other way out (a dropped link: Restart game)
                               ├ Copy details
                               ├ Open log · Copy log path
                               └ Open crash report · Copy crash report path
```

Each phase has one primary action (`primary`), **Stop** while something runs, and **More** for the rest (`alternatives`):

| Phase | Primary | Does |
|---|---|---|
| reconnecting, link lost | **Reconnect now** | `Play::reconnect_now`: opens the link again with a fresh clock; the game process is left alone. With Studio's own game up, More offers **Restart game** (`Play::reload_world`) |
| load_failed | **Reload level** | `Play::reload_world`: ends Studio's own game, alive on its menu, and its link, then starts the open level at rest. The automatic start refuses while that game or link is up, so a plain retry could not leave this state. Off while the session may not replace the map |
| exited | **Restart game** | `Play::retry_world`: clears the count and the exit (`Play::retry_rest`) and starts the open level at rest. `retry_off` turns it off while the session may not start or replace the map |
| retry due | **Restart now** | the same, without waiting for the backoff |
| stopped, no game | **Start live view** | the same, and ends a stop |
| stalled (a retry that spawned no game after 8 s) | **Try again** | the same, once more, keeping the last reason with a fresh clock. A stall is no start under way: nothing runs, so it is on unless `retry_off` refuses the start. The title reads "The live view didn't start" |
| starting, waiting for the map | none | **Stop** is beside the steps |
| exited, retry due, stopped or stalled, the reason no `h2` binary (`launch::NO_H2`, `names_no_h2`) or an `h2` older than Studio (`h2_settings::OLDER_MARK`, `names_older_h2`) | **Locate h2…** | picks the `h2` binary with the file chooser into the Game panel's h2 path (Advanced), then `Play::retry_world`. A retry would run the same `h2` |

| Button | On in | Does |
|---|---|---|
| **Stop** | starting, stalled, waiting for the map, load_failed, reconnecting, link lost, retry due | `Play::stop_world`: ends the own game and the link, cancels a due restart, and stays stopped |
| More → **Copy details** | always | the phase line, the reason, the run, its log path, the first failure with its tail and, for a crash, the log's tail and report frames (`console::copy_text`) |
| More → **Open log** | a run has a log, on macOS | the run's or the crash's log, with the opener's answer awaited (`open`, `opener_answer`) |
| More → **Open crash report** | a crash with a report, on macOS | the `.ips` file, the same way |
| More → **Copy log path**, **Copy crash report path** | the file is known, on any platform | its path on the clipboard |
| More → **Copy build command**, **Copy install command** | the reason no `h2` binary, or an `h2` older than Studio | the whole command (`launch::H2_BUILD`, `launch::H2_INSTALL`) on the clipboard: the reason itself is one plain sentence (`launch::NO_H2`) |

An open that fails (the file gone since the menu drew, an opener that does not run, or one that refuses) says why under the actions while that file is the one the screen shows: `Could not open <path>: <why>`, with **Copy file path** and **Dismiss** (`open_failed`). An open that works drops it.

A retry keeps the last attempt's reason: `Play::retry_rest` moves `start_failure` (else the exit's reason) to `Play::retrying`, the screen reads `retrying` with it until `run_prepared` spawns a game, and a new failure replaces it (`drive_rest` drops `retrying` when one arrives).

A deliberate **Stop** is held in `run::Record::stopped` for that map: `drive_rest` starts nothing while it holds, and the screen reads `stopped` whatever an earlier exit or failure said. **Start live view**, a new start (`game.start`, Play) or another map ends it. The screen replaces the picture until the level's own frame shows (`world_cut`, which also starts over when the link drops), so no frame of an earlier map or game is drawn behind it.

`game.status`' `recovery` is the same state:
`{state: none|starting|retrying|restarting|reconnecting|waiting|lost|crashed|failed|load_failed|stopped, ...}`
with `starting {level, step, steps, elapsed_ms, slow, load, reload, after}` (`reload`: what a reload is for, `null` for a first start; `after`: why the last game stopped, on the start after it), `retrying {why,
elapsed_ms, slow}`, `restarting {why, restarts, max_restarts, backoff_ms,
due_in_ms}`, `reconnecting {why, elapsed_ms, gives_up_in_ms}`, `waiting {why, elapsed_ms, load}`, `lost`,
`failed` and `load_failed` `{why}`, `crashed {why, code, signal, restarts,
max_restarts, gave_up, log, tail, report}`. Tests:
`studio::play::recovery::tests`, `studio::play::crash_report::tests`,
`studio::ui::play::recovery::tests` (each phase's actions, `a_stalled_retry_with_no_game_draws_try_again_enabled` clicking the drawn Try again, and
`the_actions_stay_inside_the_world_with_a_long_error` at 240 × 160,
380 × 480 and 1440 × 900, `a_failure_draws_one_card_centred_in_the_world`),
`studio::play::warm_tests::a_failed_level_load_is_reloaded_and_keeps_its_reason_until_the_new_start`,
`studio::play::warm_tests::stop_ends_a_game_whose_level_failed_to_load`,
`studio::api::tests::game_tests::status_reports_the_worlds_recovery_screen`,
`studio::play::feedback::tests::link_loss_and_return_raise_no_toast_and_the_world_says_it_is_reconnecting`.

### The stress tests

`studio::play::stress_tests` goes through a level as a person does, by the
methods an agent calls, on invented games behind an `h2` that is a shell
script. No disc or game is needed. After every frame `game.status` is
read: the World may be loading or reconnecting, and never says a game
exited, was lost or is being started again. After every step the open
level's picture shows with nothing over it, and its game holds every edit.

| Test | The steps |
|---|---|
| `rounds_of_editing_and_playing_keep_the_one_game` | camera, delete, add, move, undo, redo, lighting, Play, pause, resume, Edit, a dropped link, twice: one process throughout |
| `switching_levels_runs_one_game_on_the_open_one` | three levels in turn and back, then three opened over each other, `game.stop`, `game.start`: one process at a time, the open level's |
| `an_edit_that_loads_the_level_again_does_not_start_play` | an edit at rest that needs a layout reload |
| `a_refused_load_at_rest_starts_the_level_again_at_rest` | the same, on a game that refuses `map.reload` |

They do not cover what only a real game shows: its load times, its
picture and its snapshots.

### An h2 older than Studio

Studio starts its game with `--set` for settings of its own (`launch::Launch::command`: `game.sandbox`, `graphics.fps`). An `h2` built before one of them refuses the start with `Error: no setting "game.sandbox"; there are <every setting>` and exits with code 1. Studio handles it in two places (`play/h2_settings.rs`):

```text
spawn ─> known(h2)   h2 settings list --all, once per binary (path, size, mtime), on its own thread
       ─> fit(args)  a --set it doesn't know:
                       optional (graphics.fps, game.sandbox=native) ─> left out; the start goes on
                       else (another game's sandbox)                ─> refused: older(key)
exit  ─> older_reason(the log's last line) ─> the one sentence, not the list
```

| Where | What happens |
|---|---|
| Before the start (`Launch::spawn_inner`) | waits at most 1.5 s (`PROBE_WAIT`) for the probe. A `--set` the `h2` doesn't know is left out when the start can go without it: the play log's first line and the Log say `This h2 is older than ick: it doesn't know the setting game.sandbox. It starts without game.sandbox=native; rebuild h2 to have it.` One it needs is refused with the sentence. A probe that has not answered, or an `h2` with no `settings list`, leaves the arguments as they are |
| After an exit (`exit::Exited::new`) | the refusal as the log's last line becomes the reason `This h2 is older than ick: it doesn't know the setting game.sandbox.`; the raw line stays in the tail, under **Technical details** and in Copy details |
| On the World | `Live World couldn't start`, the sentence, that it can be rebuilt or reinstalled (`h2_settings::REBUILD`) and **Locate h2…** as the one action (`names_older_h2`); More copies the build and install commands. The idle card with a start failure offers the same |

The game at rest restarts once after an exit (`exit::after`); by then the probe has answered, so an `h2` that only lacks an optional setting starts on the second attempt. Tests: `studio::play::h2_settings::tests`, `studio::ui::play::recovery::tests::an_old_h2_reads_as_one_sentence_with_locate_h2`.

### The World's phases

The World's phase is read from three separate facts, not from one
flag: the game process (`Play::child`), the link (`Conn`) and the
picture (`world_cut`). `recovery::phase` derives it (`play/recovery.rs`;
`Play::publish` keeps it in `app.pairing.phase`).

| Phase | Facts |
|---|---|
| `idle` | no game, none asked for |
| `starting` | the process runs; its agent socket does not answer yet |
| `stalled` | a retry was asked and after 8 s no process has started for it; Try again is on |
| `waiting_for_map` | connected; the level's first frame has not come |
| `live` | connected and the level's own frame shows |
| `reconnecting` | the link dropped; the game may still run; Studio retries while the game answers, and for 30 s after its last answer (a waiting link is this phase too) |
| `lost` | the link was given up |
| `exited` | the process ended, or the start failed with no game left |
| `load_failed` | the start failed while the game runs on: the level fell back to its menu |
| `retry_due` | the process ended at rest and its one restart is due |
| `stopped` | the World was stopped on purpose |

`Broken pipe` is link loss: the phase is `reconnecting`, never `exited`,
while the game runs, with one
Log line when it starts and one when the link is back (`The live view is
back`) and no toast. `game.debug.drop_link` drops the link without
touching the game, so a gate test can walk `live`, `reconnecting`, `live`.
A mirror worker that panics (`play/stream.rs`) is link loss too: its lock
is recovered, its panic becomes the stream's error, and `Play::mirror_died`
ends the link, so the World says `reconnecting` and the new link opens a
new mirror.
`game.status`' `world` gives `{phase, map, attempt, host, reason, stopped,
run, first_failure, busy}` (`busy`: `{method, elapsed_ms, why}` while the
game holds a request, [A slow game is waited for](#a-slow-game-is-waited-for)).

### Runs and the first failure

Every launch of the own game is a run (`play/run.rs`): `{id, host, pid,
build, map, log, attempt}`. `id` numbers the launch and ends its log's
name (`logs/preview/<unix>-<pid>-<id>.log`), `host` is this Mac, `build` the `h2` that was started and
when it was built, `attempt` counts the starts since the game was last
live or the map changed. `run::Record` (`app.pairing.run`) keeps the
current run, the first failure `{run, why, tail, log}` and the stop.

The first failure of an episode is kept with the log's tail from that
moment: a retry, the game's own restart and a second crash leave it, and
the Log prints `first failure of this start: <run>`. A live game or another
map forgets it. `game.status`' `world.run` and `world.first_failure` report
both.

Tests: `studio::play::run::tests`, `studio::play::recovery::tests`,
`studio::ui::play::recovery::tests` and `studio::play::feedback::tests`
(`the_drop_link_fault_is_reconnecting_not_exited_and_comes_back_without_a_toast`,
`a_mirror_worker_that_panicked_is_a_lost_link_not_a_crash`,
`a_deliberate_stop_stays_stopped_and_retry_ends_it`). Studio Gate 1 runs the whole path as API calls in `studio::api::tests::gate1_tests`: a tool opened from the World, a string draft, `game.debug.drop_link`, the return to the same scenario, tabs and draft with no crash notice and no start queued, the draft saved; and a Stop that nothing restarts.

### Play and the warm game

`play.state` reads where Studio's own game is: `idle`, `booting`,
`playing` or `warm`. With `keep_game_loaded` (the default) Stop keeps
the game: at rest when it offers `sim.mount` ([The game at
rest](#the-game-at-rest)), else paused. The next Play resumes the same
game. `game.stop` ends it.

A session pause must end before the spawn wait so the game can
tick and move the player. A game at rest can move the player on a
zero-tick frame before mounting the simulation.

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

The **Launch round** dialog and the Game panel's **Bots** section pick the
count (None, 1 to 15) and the difficulty, each from a list, and
`game.start {bots, bot_difficulty}` sets the same choice (`Play::bots`).
Every later start passes it (`Launch::bots`) until it is changed, a Forge
start included. Without bots the game is the level boot's local game.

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
| Start | **Start in Forge** in the Forge variant window, **Forge** in the Launch round dialog (both `Request::StartOwnForge`) or `game.start {forge: true}`: the own-game launch with `Launch::forge` (`--forge`) |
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
own asks for the shared surfaces, else the ring ([Frames](#frames)). The
panel polls once a frame while it is drawn, takes the newest frame, draws
its surface or uploads it to a texture (`ui::game_view`), above the
session controls, under the game's map, phase and the link plate's state.

Under it, the size, rate, dropped frames and the frame's tick; a picture
that has published nothing for two seconds says how long, and keeps the
last frame. A hidden panel does
not read, and the game stops copying frames a second after the newest one
went unread; a shown one is read every event-loop turn (`Picture::pump`),
so it never idles out.

See [Snappy World](notes/2026-12-08-snappy-world.md). A game over `tcp://` has no ring and the panel says why
(the stream's JPEG frames are not decoded yet). The picture ends with the
session and is opened again after the game closed it.

An independently launched game keeps its own window and its own input.
Studio does not load
maps into it; what F5 may do to a foreign game is unchanged
([editor.md](editor.md#play-and-pair)).

Studio holds one link. A launch while connected, and a connect while
launched, are refused rather than switching: the agent ends the session
first (`game.disconnect`, `game.stop`).

### The picture's size

Neither picture is ever stretched or boxed: each fills the World pane at
its pixels (its points times the display scale) with square pixels. A
game frame of another shape (the one on show while the game resizes)
fills the pane with its centre cut to the pane's aspect
(`play::pane_size::cover`); no bars and no frame are drawn round it.

| Picture | Drawn at | Lens |
|---|---|---|
| Studio's frame | the pane's pixels, every frame (`viewport::target_px`) | the editor's vertical lens kept, wider panes show more at the sides (`level_frame::fit_aspect`) |
| The game's frame (Play) | the pane's pixels once they have held 300 ms: `Play::drive_pane_size` sends `host.window.resize {width, height}` (clamped to 64..16384) once per size and game (`Pairing.pane`, `play::pane_size::Fit`); until a frame of the new size arrives the old one fills the pane cropped | the game is Hor+ at 4:3 and wider (the same vertical lens), and keeps the horizontal lens in a narrower pane (`canvas_fit::Lens::for_window`); `Pose::of` sends the lens that draws the viewport's vertical field at the frame's aspect |

Studio measures below the toolbar and above the footer for both launch
and resize. The game takes the initial size in physical pixels. If the
first frame already fits, Studio skips the initial resize request.

The docked World on a Mac asks its own editor game for overscan when
using shared surfaces. The held launch and settled resize reserve a
margin on each side (`play/pane_size.rs`, `padded`). The window takes
even dimensions up to 8192 on each axis. Player, pinned shots, the
separate Game window and captured input use the ordinary lens.

`view.stats`' `picture` gives the pane's pixels against the frame's
(`pane`, `frame`, `shown` (the part of the frame on show), both aspects
and `cropped`;
`pane_size::Drawn`). Both windows keep the picture quiet while the game
is held, paused or warm. The two-second stall timer excludes that time.

While the game reports a map load, the line gives its stage and percentage.
If load updates stop for two seconds the pane can warn again. The transport
age in `game.status` always measures the actual frame age
(`ui::game_view::FrameWait`).

### Live camera and latency

The editor camera feels local: Studio moves the view at once, the game's
picture catches up, and a slow game makes frames late but never piles up
input.

```
 Studio (UI thread)                        game
 fly input â> session camera ââ¬â Sync::step â latest slot â> camera thread
                              â                (newest wins)   render.view.live
                              â                                (connection read,
                              â                                 answered at once)
                              ââ World draw: newest frame, warped from the
                                 frame's camera to the camera now
                                 (play::predict)  <ââ surface/ring <ââ present
```

| Piece | Rule | Code |
|---|---|---|
| Camera moves | `render.view.live` goes on a connection of its own, one move in flight; a move not yet sent is replaced by the newer, never queued (`play::latest::Latest`). The placement (`render.view`) stays on the pairing's link, and the moves wait on the link until the game has answered it (`LiveCamera::placed`), so a move never reaches a game before its view. A refused move (no placed view: a map change released it) places the view again. A broken connection is opened again after 1 s. | `play/camera_link.rs` |
| Pad | `input.pad` by `Link::call_latest`: one waiting, the newest | `play/input.rs` |
| Frames | the newest published frame, always (`take_newest`); frames skipped are counted, never queued | `play/picture.rs` |
| Prediction | until the game's frame of the new pose comes, the newest frame is redrawn as seen from the camera now: a 12 Ã 12 grid over the pane, each point sampled along the new camera's ray at an assumed depth of 16 wu in the frame that was drawn (`PictureCamera` in every frame). A turn is exact; a move is right at that depth. Not guessed: Spartan, captured input, a frame with no camera, a move over 8 wu or a turn over 1.2 rad. The lens stays the frame's (a lens change waits for the game's frame). The overlays and the tools draw and pick with the camera now. | `play/predict.rs`, `ui/game_view.rs` `draw_picture` |

The viewport reads mouse navigation after the regular Play update.
It sends a changed pose before submitting that UI frame. The next
update skips a pose already sent. Camera motion and timing reads
leave the package cache intact so the footer can reuse its patch count.

Studio starts at 1.10× the pane size. `play/pane_size/margin.rs` matches
the camera in the newest shared frame against the last 64 sent poses.
It averages the delay of displayed moves, ignoring stalls of 500 ms or
more.

Studio smooths the turn rate over 100 ms and multiplies it by up to
100 ms of the measured delay. Straight flight uses the base margin.
The grid still accounts for travel at its assumed depth of 16 wu.

For half-field h and angle a, the margin factor is tan(h + a) / tan(h).
Studio takes the larger of the two axes and scales both the frame and
the tangent of the lens half-angle in tenths from 1.10× to 1.30×.
A turn beyond the margin can still stretch the outermost pixels.

Studio widens the margin when demand exceeds the current factor by
more than 0.04. It narrows the margin when a smaller size covers a
full second of motion or rest. Changes are at least three seconds
apart and follow the pane's 300 ms settling rule.

`pane_size::crop` centres the editor view inside the aspect crop using
the lens carried by the displayed frame, even during a resize.
The grid samples that rectangle in the new pose and projects into the
full old frame. `picture_camera` takes the same rectangle for overlay
projection and local pick rays. Only the calls to `world.pick` and
`render.pick` convert pane positions to fractions of the full frame.

`game.status` reads the timing:

| Field | Says |
|---|---|
| `picture.input_to_frame_ms` | the newest camera or input send to the first frame taken that the game drew after it |
| `picture.hitches`, `picture.hitch_max_ms` | gaps of 250 ms or more between frames taken while the camera or input was being sent (`picture::HITCH`), since the pane came back on screen, and the longest |
| `picture.gap_ms` | the gap before the newest frame taken |
| `live.camera` | `connection` (`own`, `placing` until the placement is answered, `reopening`, `link` with no own game), `sent`, `superseded` (moves replaced before they went), `refused`, `timeouts` (no answer in 2 s), `rtt_ms`, `rtt_max_ms`, `failed`, `predicted_draws` (World frames drawn warped) |
| `live.link` | `waiting`, `answer_age_ms` (since the link last answered), `reconnects`, `waits`, `given_up`, `picture_reopens` |

`view.stats`' `render_view` has the same `hitches`, `hitch_max_ms` and
`gap_ms`. Tests: `studio::play::latest::tests`,
`studio::play::camera_link::tests`, `studio::play::predict::tests`.

#### Measure a moving World

On a quiet Mac, build the host and the Studio tests in the same checkout
with Cargo's [release profile](../../dev/build-speed.md#playing-a-fix-quickly).
The `play` profile splits the work into 256 units for quick rebuilds.
The `xtask` profile sets nextest's time limits and reports.

Run the test executable directly for player timings. `cargo xtask test`
sets `H2_GAPS=panic`, which can stop a load at a material that uses baked
vertex colour under Dynamic lighting. With `H2_GAPS` unset the game logs
the gap and draws that material with its vertex light.

From the checkout root, with `jq` and a matching clang image, use the
disc image and the release host below. The test creates a fresh data
root under the temporary directory and passes it to the child with
`--data`. It checks for another game, disables discovery and closes its
own hidden editor game after the sweep.

```sh
set -eo pipefail
unset H2_GAPS H2_DATA
export H2_DISC=/path/to/halo2.iso H2_BIN="$PWD/target/release/h2"
export H2_IMAGE=/Volumes/Builds/h2recomp/image H2_TIER=clang H2_OPT=2
export H2_OBJ_CACHE="$HOME/Library/Caches/h2recomp/obj"
export CARGO_INCREMENTAL=0 RUST_MIN_STACK=33554432
scripts/agent-build --status
scripts/agent-build cargo build --locked --release -p cli --bin h2
studio_test=$(scripts/agent-build cargo build --locked --release -p studio --tests \
  --message-format=json-render-diagnostics | jq -er '
  select(.target.name == "studio" and .profile.test and .executable) | .executable')
export H2_BENCH_WORLD_MAP=lockout
out=$(mktemp -d "${RUSH_KEEP:-$TMPDIR}/world.XXXXXX")
for run in fixes-1 capped-1 capped-2 fixes-2 fixes-3 capped-3; do
  export H2_BENCH_WORLD="$out/$run" H2_BENCH_WORLD_VARIANT="${run%-*}"
  "$studio_test" --exact headless::world_latency::world_camera_latency --nocapture
  cat "$H2_BENCH_WORLD/timings.txt"
done
```

The `fixes` runs use the ordinary pane and lens. The `capped` runs use
adaptive overscan in the same binary. Lockout is the default. To use
another retail map, set `H2_BENCH_WORLD_MAP` to its file stem, such as
`beavercreek`, and repeat all six runs.

`headless/world_latency.rs` draws a 1280 × 800 Studio at up to 120 Hz.
After 180 warm frames, 360 `view.camera` calls turn the eye at up to
1.2 rad/s (200 points/s at `camera::LOOK`). `moving.png` is the submitted
Studio frame during the turn. `status.json` holds the final `game.status`.

The clip count tests the projected grid before clamping. One point
outside the source counts the draw once. For each variant divide the
sum of clipped draws by the sum of predicted draws. The mean source
pixel count weights each frame by the number of draws that show it.

For each interval compare the median of the three run p50s and the
median of the three p95s, in milliseconds. Keep the sample counts
alongside them. Check the map, variant, host path and draws by size in
each `timings.txt`.

| Interval in `timings.txt` | Endpoints |
|---|---|
| send | Start of the camera action to Studio queuing the pose |
| game | Queue to the picture worker starting its copy of a frame with that forward vector, including transport, scheduling and render submission |
| publish | Copy start to Studio's receipt of the picture event, including queued GPU work and event delivery |
| take | Event receipt to Studio taking the same frame |
| draw | Take to submission of the Studio UI |
| total | Action to submission, counting the first displayed match per pose. Skipped poses have no sample |
| game_and_publish | Queue to event receipt, entirely on Studio's clock |

The worker's clock starts when it sends the open reply. The test uses
receipt as its estimate of that instant. The event follows publication
and can reach the reader after the surface does. The middle three
intervals are estimates and can include a negative take.

Total uses Studio's clock throughout and excludes scanout. Camera RPC round trip
overlaps the game interval. The `input_to_frame` counter is based on
frame numbers, so it can include a different pose.

### A slow game is waited for

A world reload or a level load can hold the game for many seconds. The
link survives it (`play/link_watch.rs`):

| Event | The link |
|---|---|
| one call with no answer in 10 s | that call fails alone; the connection stays (`link::CALL_TIMEOUT`). It is no error: no toast and no red line, one debug line in the Log for the whole wait (`Play::not_answered`). The camera is placed again a second later, `session.methods` and `edit.map` are asked again, and the status poll comes round by itself |
| a map reload with no answer | the link reconnects to check the map's identity |
| reconnecting, the new link answers (its status, a refusal while it loads) | `waiting`: `Waiting for the gameâ¦`, never given up while it answers; paired again by itself once the load ends and `edit.map` answers |
| reconnecting, no answer for 30 s | given up: `lost` (`link_watch::gives_up`, from the later of the drop and the last answer) |
| the picture's open unanswered (10 s), refused while loading, or the picture closed | opened again 1 s after it died while the link is up and the game is out of its load, surface first (`Play::drive_picture`); a timeout is not a refusal of the surface |

The link's `state` is `waiting` (`LinkState::Waiting`) and the World's
`recovery` is `waiting {why, elapsed_ms, load}`. Tests:
`studio::play::link_watch::tests`.

**A game that stops answering says so.** The link's thread makes one
request at a time, its status polls included, so a game that holds one
(a level load, a structure activation for a collision commit, an edit
waiting for a tick) leaves the World's picture still. The request in the
socket and its start are `Link::unanswered`. Held for 2 s
(`recovery::UNANSWERED`), the World says so (`recovery::busy`). A call that
timed out keeps the wait's clock running into the next one, so the line stays
until the game answers anything (`Play::unanswered_at`). Red is for a game
that has ended or whose link is given up:

| Where | What it shows |
|---|---|
| over the live picture | one line along its top, `The game hasn't answered for 4 s: <why>` (`ui::play::recovery::busy`) |
| on the reload card | `The game hasn't answered for 4 s` under the steps, the title already saying why (`Busy::short`, `Screen::busy`) |
| `game.status` | `world.busy {method, elapsed_ms, why}` |

| The game is doing | `why` |
|---|---|
| a reload Studio asked for | `it is reloading the level because you changed <what>` |
| a level load (its status said so) | `it is loading the level (<load line>)` |
| `map.reload` | `it is reloading the level` |
| `edit.collision.commit` | `it is rebuilding the level's collision for your edit (a structure activation)` |
| `edit.batch`, `world.placement.edit` | `its game thread has not reached a tick to apply your edit (<method>)` |
| `session.status` | `it does not answer its status: its game thread may be stalled` |
| any other | `it is still working on <method>` |

Tests: `studio::play::link::tests::a_request_the_game_holds_is_unanswered_until_it_answers`,
`studio::play::recovery::tests::a_request_left_unanswered_says_the_game_is_busy_and_why`,
`studio::ui::play::recovery::tests::the_reload_card_and_the_busy_line_fit_the_world`
(1440 × 900 and 1100 × 760; with `H2_STUDIO_SHOT_DIR` set it writes each
as a PNG through `Headless::shot`).

### Input

Input goes to a launched game only, and only while the panel holds it.

- A click on the picture while the camera is Spartan (which has no pose
  to edit from), or **Take control** in the popped-out Game window,
  captures the keyboard, the mouse and the gamepad. Escape, a lost
  focus, a hidden panel and a lost game release. While captured, Studio's
  shortcuts are off (`Studio::shortcuts` returns at once) and the Camera
  menu's Play row is disabled.
- The camera goes to Spartan on capture and back to the mode it was in
  on release, so the game's own view is played from. While released,
  Free cam edits in the picture as
  [Editing in the panel](#editing-in-the-panel) says.
- `play::input` (`Capture`) turns the captured devices into the game's
  pad with the game window's bindings: the same
  `input::bindings::Bindings` table and `KeyboardMouse` backend the window
  plays by, so a key, a mouse button and a mouse move make the pad state
  the window makes (mouse movement is look, with the window's rate rule).
  A physical gamepad adds to the keyboard: the buttons together, the larger
  stick and pull, each as far over as it is held. `pads::held` asks for it
  and `Pads::hold` reads it before the next frame, while the main window or
  the Game window has the keyboard. The game's own process reads the same
  controller, and `input.pad` merges the two the same way, so a stick counts
  once. A changed state is sent as `input.pad` (one step, held
  until the next) at most once per game tick (30 Hz); an unchanged one is
  not sent, and one not yet sent is replaced by the newer
  (`Link::call_latest`: a busy game never gets a backlog of held keys) ([agent-api.md](../../extensions/agent/agent-api-input.md#input-act-like-a-player)).
  The click that captures is not a shot: mouse buttons count once all
  have been up.
- Release sends one neutral pad, so no key is left held in the game.
  While released nothing is sent. Capture is refused, with a message in
  the status line, when the session is not a launched game (or it does not offer
  `input.pad`).
- **Who has the controller.** The game's own process reads the controllers of
  this machine, so it has them while it is played, but for the Free cam in
  Studio's window: there a controller flies the camera
  ([component kit](component-kit.md#a-controller)) until it is handed over
  (`pads::Hands`).

  | Camera | Controller |
  |---|---|
  | Spartan, captured or not; following a player | the game's |
  | Free cam, Studio in front | the camera's, or the game's once handed over |
  | Free cam, another window in front, or no picture of Studio's to fly | the game's |

  Start (Menu, Options) hands it over and takes it back: the one button an
  editor-mode game never gets, where Back shows the scores. So do **Controller
  flies the camera** and **Controller plays the game** in the View list over
  the picture, and **Hand over the controller** in the command pane. The choice
  is forgotten when the camera changes. The card at the picture's bottom right
  says who has it, and `game.status` reports it as `controller`.

  Studio tells the game with `editor.controller`
  ([agent-api-edit.md](../../extensions/agent/agent-api-edit.md#editor-a-paired-editor)),
  once a second while the camera has it (`Play::drive_hands`). Whoever it goes
  to starts with all of it let go (`input::LetGo`): a stick held at the
  hand-over stays held in neither. A game that refuses keeps it.
- Escape is Studio's: it releases and never reaches the game's pad, where
  it would be Start.
- A connected game takes no input from Studio. A user who wants to
  drive it uses its window.

### Editing in the panel

The game's picture is the World ([frame.md](frame.md#one-world)), and it
is edited through the World's one draw path: `GameViewUi::draw` draws the
frame as the picture's item, and with a pose Studio sent (the Free cam or
the Placed cam) `game_view::edit` hands it to `ViewportView::draw` with
the camera the game drew it from (`viewport::World`). Every overlay and
tool of the World runs there.

```
 game frame ─> draw_picture (the item) ─┐
 Sync::drawn ─> Pose::camera ───────────┼─> viewport::World ─> ViewportView::draw
                                        │      overlays: picture_marks (+ picture_depth), layers, gizmo, palette, daylight
                                        │      input: drop, G/R/S, menus, block-out, encounters, place tools, picks, tool_input
                                        └─> actions ─> document ─> play::sync ─> edit.batch
```

| Part | How |
|---|---|
| Camera | `ui::game_view::picture_camera` uses the frame’s own pose, lens and crop to place the gizmo and unproject clicks. On older feeds it reconstructs the camera from the last pose sent. |
| Toolbar | The scenario toolbar (`ui/toolbar.rs`) serves both pictures. **Camera** holds framing, fly speed, the lens and, in Play, Spartan or Free cam. **Show** holds whose markers stay drawn. **View** holds the view, Shading and layer visibility; lighting and the bake are in the Light tool. The strip under it holds only **Walk here** and **Launch**; the game's details (start mode, the game's own overlays, session, bots, player, VR bench) are in the Jobs drawer's **Game** fold (`PlayUi::game_details`). **More** holds secondary tools and controls that do not fit on the rail. Captured play disables the row. |
| Tools | `viewport::tools`: each surface turns its mouse into a `Pointer` (its camera and the ray under the cursor) and a `Press`, and `ViewportView::tool_input` does the armed tool: place an entry where the ray meets the level (`PlaceAt`, on the grid when snapping), place a ground label facing the picture's yaw (`PlaceLabelAt`), draw a trigger volume, or select through `viewport::pick_click` (a live object first, else a placement, volume, nav piece or surface; Ctrl/Cmd adds to or takes from the selection). Escape disarms |
| Volumes | **Draw trigger volume**: press on the level for one corner, release on the same surface for the other. `tools::drawn_volume` makes the upright box between them (a click without a drag makes a 2 by 2 square), 2 units tall over the lower corner, added and selected with `AddVolume`. The gizmo's Scale resizes it |
| Gizmo | `ViewportView::gizmo` runs the gizmo with its operation, axes and snapping, and the game draws its handles ([The gizmo is the game's](#the-gizmo-is-the-games)); G, R and S run the modal grab, rotate and scale (`viewport/modal.rs`) |
| Modeling | with a Modeling target in edit mode, `tool_input` hands the same `Pointer` and `Press` to `ViewportView::mesh_input` (`viewport/mesh_tool.rs`): click, box and loop selection of its vertices, edges and faces, the component gizmo and the overlay over the picture ([modeling.md](../../tools/mesh-edit/modeling.md), "The tools in the window") |
| Edits | every tool dispatches the viewport's actions, so it is the same document edit and `play::sync` carries it to the game. There is no game method of its own |
| Input | captured play keeps priority: while the game holds the input the toolbar is off and no press reaches the tools (`game_view::editable`) |

In Player, and for a connected game, Studio sends no pose, so the
picture is only shown and its toolbar is off. Only the Free cam flies
(`World::steer`): the Placed cam stays where it was put.

### The gizmo is the game's

Studio keeps the gizmo's hit-testing and its drag: ImGuizmo runs on the
picture with the camera the game drew it from, so the pointer, the
snapping and the actions are Studio's. The handles are the game's. Each
frame the viewport records the placement's or volume's gizmo
(`ViewportView::decorate` leaves a `GizmoMark` in `Published`,
`viewport/gizmo_mark.rs`): the matrix's origin, the world's axes (or the
matrix's, in local mode), the tool (translate, rotate or scale), the length of
an axis in world units (`GIZMO_POINTS` over the points one unit spans at the
centre, so it keeps its size on screen), the handle under the pointer (`hot`)
and the one a drag holds (`active`), and the one handle an operation has
(a facing-only placement turns about z, a uniform scale is one cube).
`play::presence` puts it last in the `editor.marks` set as a `gizmo` mark
([agent-api-edit.md](../../extensions/agent/agent-api-edit.md#the-gizmo-mark)),
so the game draws it in world space, on top of the level, in the same present
as the frame the picture shows.

```
 ImGuizmo (hit-test, drag) ─> decorate ─> GizmoMark ─> Published
 Published ─> play::presence ─> editor.marks {gizmo} ─> game: world lines, same present
 drag ─> Action::GestureSet ─> play::sync ─> edit.batch + world.object.set (every MOVE_EVERY)
```

While a drag runs the object and the gizmo both move through the game: the
drag's pose goes out as `world.object.set` on the live object path
(`play::objects`, one call per `MOVE_EVERY`), and the gizmo's next
`editor.marks` follows on the same connection, a call at a time (a set goes
out only when the last one was answered).

The panel stops drawing the handles once the game has taken the gizmo: the
first reply to a set with a gizmo that is drawn, or that waits for the frame
it will be drawn in, makes `Published::drawn_by_game` true, and
`world_gizmo_begin` then clears ImGuizmo's colours (`gizmo_look::hide`). Studio
still draws what is not the handles: the hover name, the drag's readout
and the selection's label. The game's drawing is the panel's again when:

| Case | Why |
|---|---|
| no paired game, or the game is not on this level | no `editor.marks` set is sent |
| the Selection overlay is off | the set is not sent |
| the host has no window, or draws no marks | the reply is `drawn: false` with a reason other than waiting |
| the game refuses the set (an older game that does not know `gizmo`) | `gizmo_off`: no gizmo is sent again to this game, and the set goes again without it |

The game draws the free-move handle as a small cross and has no view ring:
the rotate view ring and the translate free-move ring need the camera, which
the mark does not carry. They stay Studio's hit areas with no drawing.

### Studio's marks over the picture

With the Free or Editor camera Studio draws its own marks over the
game's picture, with the camera the game drew it from (`Pose::camera`:
the editor camera and its lens, 70 degrees by default, `view.camera
{fov}`). The game draws its own marks into the picture (the selection's
`editor.marks`, the `debug.view` lines: [Follow the open map](#follow-the-open-map),
"Overlays").

| Mark | Drawn | Depth |
|---|---|---|
| Placement markers and volumes (spawns, netgame flags, objects' glyphs, trigger and kill volumes) | the game, as an `editor.marks` entry ([The placements' markers are the game's](#the-placements-markers-are-the-games)). Only where the game does not (no paired game, an older game, a host without a window) the Draft's gameplay batches for the picture's camera (`Projected::batches`), projected to screen triangles and lines on the CPU and drawn through the draw list (`picture_marks::project_batches`): the same marks, clusters and counts as Studio's own frame | the game's: depth-tested against the scene, wires faded behind it. The fallback: a glyph whose centre, a fill's corners and a 12-point piece of wire the level stands in front of are left out (`picture_depth::Depth`) |
| Placement captions | the Draft's (`mirror::label_sources`), made on the CPU (`viewport::picture_marks`): the selection's, map annotations' and the one under the pointer only, unless the View menu asks for all labels, which adds every drawn marker's (`mirror::update_picture_labels`) | in the fallback, the level hides captions behind it (`picture_depth::Depth`). When the game draws markers, captions stay on top. |
| The layer overlays' marks that stand at a place: the Live layer's crosses (sound scenery and other objects with no model), links, view frustums and recording path; the cinematic cameras, path and actors; decals; readiness findings; Bot spots; encounters; Firefight and Siege; the place tools' area, points and arc | the game, in the placements' entry ([The overlays' marks are the game's](#the-overlays-marks-are-the-games)). Only where the game does not, each overlay's own draw-list code with the picture's camera (`ViewportView::draw`) | the game's: depth-tested against the scene. The fallback: none, over the picture |
| The overlays' captions, handles and screen-space shapes: names, chips, bars over a player, the players' aim lines, the plan sketch's picture, the face handles, the landing marker and apex handle, the box a pointer drags | each overlay (`ViewportView::draw`), with the picture's camera | none: over the picture |
| Block-out's grid, the built structure's edges, gauges, cuts, brushes and plan lines | the game, in the placements' entry; `blockout::overlay` draws them only as the fallback | the game's |
| The gizmo of a placement or a trigger volume | the game, as an `editor.marks` entry ([The gizmo is the game's](#the-gizmo-is-the-games)); `ViewportView::gizmo` draws it itself only where the game does not (no paired game, an older game, a host without a window) | over everything |
| The gizmo of the camera point, an encounter's spawn, the area handles, the whole-BSP and Edit-mode gizmos | `ViewportView::gizmo` and the tools' own overlays | over everything |
| The selection's bracket and label | `ViewportView::selection_widget` | over everything |
| Edit mode's wire, selection, normals and the area outlines | the game, in the placements' entry; `ViewportView::mesh_overlay` and `area_overlay` draw them only as the fallback (the area's outline is its bounding box in the game, its screen-space hull in the fallback) | the game's |

The fallback's markers and volumes are made again only when the camera, the
picture's size or the placements change (`PictureMarks::refresh`), and
cost no GPU resource: the draw list takes them as points. `WorldView::overlays`
is true for Render and Edit alike.

#### Whose marks draw

The World opens on the game's own picture. A marker draws only while someone
asks for it (`PictureMarks::asked_for`):

| Asked for by | Draws |
|---|---|
| The selection | its marker, in the selected look |
| The pointer | the one marker it is over, in the hover look, with its caption |
| The Outliner | the kind whose group row was picked last, by a click or the arrows, while the group is open; **AI and objectives** counts as the netgame flags, and the **Volumes** row shows all three kinds of volume |
| An armed tool | the kind it places: Place, a ground label, the Forge palette, Scatter, **Draw trigger volume** |
| **Show**, beside **View** | each kind that is switched on, whatever else is going on |

Every other kind is quiet (`Layers::marked` is false): no shape, dot, count or
caption, and nothing of it in the entry the game is sent. A quiet marker is still
hovered and picked with a click as near as a drawn one is
(`Projected::keep_targets`, 48 units). A kind hidden by its eye in the Outliner
or its row in **View** is neither drawn nor picked. Volumes have no quiet
state: they are hidden until they are shown.

**Show** has a switch for each kind of placement, for the live objects (their
crosses, links, players' names and views) and for each kind of volume
(`ui::layers::show_menu`). The presets **Gameplay**, **Function** and
**Everything** switch every kind on, and the others switch them off. The choice
is kept in `<data root>/studio/world-show.json` (`app::world_show`) and is
there at the next start, with whether the areas draw simple; Solo is not part of it.


### The overlays' marks are the game's

Every overlay mark that stands at a place in the level has a world form in
the placements' vertex format (`viewport/world_marks.rs`: `Marks`, with
`line`, `ring`, `dot`, `diamond`, `cross`, `pyramid`, `camera`, `wire_box` and
`aabb`). Each overlay module has a `world` function beside its `overlay`;
`world_marks::collect` runs them all and packs the result once per frame.
`PictureMarks::set_extras` keeps the packed marks, and when they differ from
the last ones the placements' entry gets a new revision and the merged
geometry (`placements::merge`: the placements' geometry, then the overlays',
cut to the counts the game accepts). A camera move changes nothing in them.
The live scene's part is made again only when `SceneCache` says the scene
changed.

How each draws in the game's frame:

| Overlay | In the game |
|---|---|
| Live layer | an object with no model (sound scenery) a three-axis cross, accent when selected, dim otherwise; a placement's link to its live object a line; a game view's frustum a pyramid with a faint far face, a player's only (a game view of no player, player byte 255, is the eye an editor game's picture is seen from and gets none, `mirror::SceneCache`); a recording's path a line |
| Cinematics | each camera point a small frustum (the look line is its axis, 60 degrees, 16:9, with a tick over the top edge so a roll reads) and a dot, the picked one white, the visited ones accent, the rest dim; the path accent lines; the playhead camera a longer green frustum; set-piece actors diamonds |
| Decals | the square across the facing and the facing line |
| Readiness | a dot for each finding in its kind's colour, the picked one larger with a ring |
| Bot spots | the posts, strips and lips. The 70-unit reach of the 2D version belongs to the camera and is not in the marks; the game's depth hides what the level covers |
| Encounters | the hulls and positions, the order's lines and rings, spawns as dots with their facing line, the checks' rings, the live actors |
| Firefight, Siege | drops and sites rings, defend points and spawns dots in their team's colour, crates boxes, gates posts; a phase that is not shown is faint |
| Place tools | the scatter's area outline, a dot and facing line for each point, the launcher's arc (red from where it hits the level) and its blocked ring |
| Block-out | the grid at its finest spacing (the Draft thins it with distance; a camera is not in the marks), creases, gauges, the plan layer's lines, cuts, picked brush and group, the brushes a drag makes |
| Areas | the selected, hovered and previewed area as the box round it |
| Edit mode | the wire, dots, selected vertices, edges and faces, normals, seal edges, snipped instances and the copy's ghost |

Studio still draws, over the picture and with the camera, what is text or
a pointer's handle: the names and behaviours (cinematic points, actors,
encounters' squads and actors, Firefight and Siege captions), readiness'
picked-finding line, the block-out's gauge labels, plan labels, face handles
and sketch picture, the plan tool's handles, the place tools' landing marker
and apex handle and chips, the players' aim lines, names and bars, Edit
mode's box drag, hint and label, and the area chips. While the game draws the
marks (`Published::drawn_by_game`) each overlay's `overlay` takes `by_game` and
skips only its lines, rings, dots and fills; the Game panel's spots layer
(`picture_spots`) is a picture of its own and stays 2D.

Everything above rides in the placements' entry, so it is sent only while the
placements are (a paired game on this level, the Selection overlay on). An
overlay mark that changes often (a game view's frustum while the Spartan
moves, the block-out's gauges under the pointer, Edit mode's drag) sends the
whole geometry again each time it changes.

### The placements' markers are the game's

The markers' glyphs, fills,
wires and the areas' strips are packed once in world space with no camera in them
(`gameplay_view::pack_selection`, `picture_marks::PictureMarks::refresh`;
`viewport/placed.rs`: wires grouped by look, triangles as ten
numbers a vertex, an area's strip as one triangle strip), under a revision that changes only when the placements,
the layers, the selection, the palette or the map's tags do. The viewport
leaves them in `Published` each frame; `play::presence` puts them in the
`editor.marks` set as a `placements` entry
([agent-api-edit.md](../../extensions/agent/agent-api-edit.md#the-placements-mark))
before the gizmo, with the geometry the first time and the revision alone
after, until the game answers that it holds it. The game draws them in world
space in the native renderer's frame graph, in the marker stage after the
post passes and before the HUD (`frame_graph/markers.rs`,
`markers::Editor`), with each drawn view's camera and against the scene's
W-buffer: they cannot lag or swim against the picture, the level hides them,
and a camera move sends nothing.

```
 viewport: pack_selection ─> Placed {rev, geometry} ─> Published
 Published ─> play::presence ─> editor.marks {placements: rev (+ geometry)} ─> game: tris + lines + strips, same present
 game refuses "revision N is not held" ─> the next set carries the geometry again
```

A hill, a goal, a territory or a zone is sent as its boundary's strip
(`PlacementGeometry::strips`) with its ground glow and edge, and the game draws
the strip with the hill shader and bitmap of the map it runs, in the pass its
own walls use (`editor_glue::Converted`, `markers_world::publish_editor_strips`,
`Batch::hill`). A map with no hill shader has an upright glow there. The
panel's fallback over the picture has the glow too, since ImGui's draw list
binds no shader ([gametype-marker-forms.md](../../formats/game-markers/gametype-marker-forms.md),
"Boundaries as in the game").

While the game draws them (`Published::drawn_by_game`, true on a reply that
is drawn or waits for its frame, as the gizmo's) the viewport stops making
screen shapes, skips packing draw batches and stops rasterising the level's depth on each camera move
(`PictureMarks::set_game_draws`). It keeps `Projected` (clusters, dots and the
glyphs' hit shapes: hover and pick), and the captions, with the selection's
own caption. With no depth made, the captions are not hidden behind the level.

The overlay above is the panel's again when:

| Case | Why |
|---|---|
| no paired game, or the game is not on this level | no `editor.marks` set is sent |
| the Selection overlay is off | the set is not sent |
| the host has no window, or draws no marks | the reply is `drawn: false` with a reason other than waiting |
| the native renderer is off | the frame graph does not run: the game's window draws them over the picture with no depth (the reply is still drawn), so they show through the level |
| the game refuses the set (an older game that does not know `placements`) | `placements_off`: no markers are sent again to this game, and the set goes again without them |
| the set with this revision's geometry is a request line over the game's 1 MiB (`agent_proto::MAX_REQUEST_LINE`, measured once a revision by `agent_proto::request_line_len`; `Presence::fit_placements`) | the set goes without them, and the pill menu says how large they are. The game would read 1 MiB, close the connection and drop the link with `Broken pipe` while the set was still being written, then again on each reconnect, which sends the geometry again. A later revision that fits goes to the game |

The game draws the whole level's markers at their full look, so the far
tiers of the Draft (the counted clusters and dots) are the overlay's only. A
wire is a screen-space quad at its `width` (pixels at 1080p; crosses,
frustums, links and wires 2, the selected one 3 in
`viewport/world_marks.rs`), scaled by the view's height over 1080 (never
below 1) and anti-aliased over one pixel at its edge. It fades to a quarter
of its alpha behind the level; faces and glyphs are hidden by it.

Glyphs and wires meet the depth a little towards the eye (`markers::EDITOR_DEPTH_BIAS`).
The gizmo stays over everything.

**Depth.** The fallback's: the level's own triangles (the Structure layer, `Session::world`)
are rasterised on the CPU from the picture's camera into a buffer 320
cells wide at the picture's aspect, holding the nearest view depth per
cell (`viewport/picture_depth.rs`), made again only when the camera, the
picture's size or the level changes. A point is hidden when it lies past
the farthest of its 3 by 3 cells by more than 2% and 0.35 units, so a
mark on a floor or against a wall stays. It does not see objects that
move (bipeds, vehicles): a mark behind one still shows.

### In the viewport

Walk here and Launch show the game in the World's own surface, where
the map is: Studio owns the game process and embeds its picture, so there
is no game window, Dock icon, menu bar, loading screen or Game panel to go
to. Until the game's first frame in the level the World is an empty pane
under a quiet line (`Starting the game...`, "No loading screens").

| Rule | Where |
|---|---|
| The game is Studio's: it ends when Studio is dropped, quits or crashes. A game that sees its editor gone closes itself, and is ended outright 5 s later if the close never comes | `launch::OwnedChild`, `play_cmd/editor.rs` (`watch_parent`, `PARENT_GRACE`) |
| It never attaches to a stranger's game: a start with a connected game refuses | `Resolver::may_launch`; test `run_mission_never_attaches_to_a_strangers_game` |
| No window, Dock icon or menu bar | `AppConfig::hidden`, `shell::owned_policy`; tests `an_embedded_launch_has_no_window_and_boots_the_level`, `an_embedded_game_has_no_dock_icon_and_no_menu`; the pad gate `NoStart` hides Start |
| Its picture is the World's | `PlayUi::show_engine_picture`; test `the_game_picture_fills_the_world_and_stop_returns_the_map` |
| Stop returns the World to editing over the game's picture, and the input to Studio | `Play::back_to_map`; test `stop_returns_the_world_to_the_map` |
| Input goes to the game while the viewport holds it; Escape gives it back | ["Input"](#input) |

### Pop out

Once World shows the game, open the session menu at the top right and
choose **Move game to window**. The same picture moves into Studio's
**Game window**. Choose **Snap back** in either window or close the Game
window to return the picture to World. The agent equivalents are
`game.placement {to: "window"}` and `game.placement {to: "docked"}`.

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
| Mechanism | a second winit window Studio owns (`main.rs`, `GameWin`, a `side_window.rs` `SideWindow`) with its own wgpu surface on the main window's instance and device, and its own Dear ImGui context, `WinitPlatform` and `WgpuRenderer`. Only one context is current at a time: `side_window::with_ctx` suspends Studio's around the Game window's events and frame. Dear ImGui's multi-viewport mode (dear-imgui-rs 0.23, `multi-viewport-winit`) was not used: it hands the renderer to a `WinitViewportRoute` and changes every texture registration (`Gpu.renderer`), applies to every popup and tooltip that leaves the main window, and needs a platform backend the headless frames do not have |
| The window | `ui::game_window::GameWindowUi`: a bar (Snap back; in Play, Spartan and Free cam; Take control or Release; Pause or Resume) over the picture, fitted to its aspect, and the panel's status line. It uses plain widgets, since the theme's helpers push the main context's fonts (`theme::load_body_font`). Editing in the picture stays in the dock |
| Picture | the same `Bridge.picture`; the Game window uploads it to a texture of its own renderer. No second `render.picture.open` is made (`game.status.picture.stream` stays the same) |
| Dock | while the picture is in the Game window, World offers **Snap back** (`PlayUi::show_engine_picture`) |
| Input | `app::game_window::GameWindow::feeds`: the docked panel feeds the capture while docked; the Game window feeds it while popped out and only while it has the focus. It plays by the panel's own `game_view::play_input` (click a Player picture or Take control to capture, Escape releases). Losing the focus releases |
| Frames | the Game window draws right after the main window's frame, so the capture fed there is sent at the next frame's `Play::drive_input`. While the main window draws nothing (minimised or covered) for 250 ms, the Game window's own redraw runs the game link first and draws alone (`Win::redraw_game_alone`) |
| F5 and Play | go to the surface showing the picture: popped out, each Play request (`Play::take_requests`) and `PlayUi::focus_level_game` raise the Game window, and the dock keeps its viewport. F5 in the Game window plays and Shift+F5 stops, unless the game holds the keys |
| Remembered | the window's last frame (logical position and size) and the placement go in `session.json` (`game_window`). Studio closed with the window open opens it again at start |
| Headless | `h2studio --serve` and the headless frames host no window: `game.placement {to: "window"}` is `REFUSED` (`game_window::NO_WINDOW`) and the command is gone.

### Render passes

**Level tools → Render passes** (`ui::render_passes`) shows what the paired
game drew. The Session and Render panes show the link state until the
game is ready. Render checks for support and reads `render.passes` once
a second while open. The tree lists pass groups, then each view with its slots and ops in the frame's order, then the
graph's own commands ([render pass tree](../../extensions/agent/agent-api-render-passes.md)).

Each pass and each op has Off and Solo (a button of the mode in force
releases it). An active override shows a count and **Reset all**, which
sends `render.pass.reset`. A mandatory op has no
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
| Evolve | the same with `dynamic`, live |

The choice starts as the game's own (`Engine::lighting` is `None`, shown as
`Lighting::game_default`, which reads what the game reads at launch:
Retail), so a fresh game is sent no lighting. A choice is the session's
(`Engine::choose_lighting`) and applies to each game Studio starts: the pump sends a live choice once per
launch (`Play::engine_pump`, `engine::lighting_params`), Dynamic included. A change that needs the live sun
(the time of day, the sun, a Dynamic term view) chooses Evolve.

A game Studio did not start is sent nothing until the next own start. With no
game the choice waits too. `world.lighting {mode?}` does the same for agents
([agent API](agent-api/agent-api-workspace.md), "One World"); it is not
`view.lighting`, the Draft's own view.

#### Sun

The map's time of day is set first on the level viewport's time-of-day bar,
shown with the Light and Sky tools,
and by dragging the sun's handle in its sky ([light-lens.md](light-lens.md),
"Time of day"); a paired game follows each frame. The Sun strip below is
the game's live sun for a look that is not saved with the map. Under
Dynamic, once the strip is set, Studio's own drawing takes the same sun
(its time, or its yaw and pitch, and its strength) in place of the bar's
(`app::environment::level_inputs`, `level_frame::Look::sun_scale`), so the
Draft and the game stand under one clock.

Dynamic draws the live sun and the sky term at once; it never waits on a bake.

Studio's own background bake of the level
([light-bake-background.md](light-bake-background.md)) is unaffected; a
finished bake still swaps in.

The sun is the **Sky** tool's ([light-lens.md](light-lens.md#sun)); the viewport's menus hold none of it.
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
| `game.start {variant?, script?, mode?, forge?, bots?, bot_difficulty?, walkthrough?}`, `game.stop` | act | launch the game on the open document, or stop a launched game (`REFUSED` for a connected one). Both leave a request for the window and answer `{requested}` (built). `variant` (a `.h2variant` path), `script` (a built-in script or game type key, or a `.rules` path) or `mode` (`default`, `firefight`) start in that mode and the document keeps it; with none, the Game panel's mode picker decides ([editor-play.md](editor-play.md), "Game variants"); `forge: true` starts it in Forge ("Forge in the own game"); `bots` seats that many bots at `bot_difficulty` ("Bots") |
| `game.play`, `game.edit`, `game.control`, `game.settings` | act | F5 and its prompt answers, the edit lease, pause, step and resume, spawn and pause-on-focus (built) |
| `game.preview`, `game.audio`, `game.result` | act, read | content shown in the session's game, bound to its instance ([agent-api-pairing.md](agent-api/agent-api-pairing.md), "Previewing in the session") |
| `forge.variant.place`, `forge.variant.move`, `forge.variant.delete` | act | a Forge document edit, sent to the launched game in Forge as `forge.propose` ([agent-api-workspace.md](agent-api/agent-api-workspace.md)) (built) |
| `game.camera {mode: player \| free \| editor, eye?, yaw?, pitch?}` | act | the launched game's camera; `eye` (with optional `yaw`, `pitch`) places a free view; refused unless the session is a launched game (built) |
| `game.snapshot {out}` | act | the panel's newest frame as a PNG, refused in a Git checkout (built) |
| `game.wait_frame {timeout_ms, level?, after_frames?, min_tick?}` | read | wait for the first frame or a later frame at the requested tick or beyond |

`game.play` and F5 start the launched game as `game.start` does (`Play::start_own`) when there is no session.

## Rules and limits

- One session per Studio. A headless Studio (`h2studio --serve`) has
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
- [Measure a moving World](#measure-a-moving-world) covers camera latency
  over shared surfaces. [The note](notes/game-view.md) covers ring readback.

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

GV1 needs nothing. GV2 and GV3 need GV1. GV4 needs GV3.

GV5 needs GV3 and the stage's S4. GV6 needs GV3 and the workspace's W5.

## Related

- [editor.md](editor.md#play-and-pair): starting and pairing a game
- [live-mirror.md](../live-mirror/live-mirror.md): the pairing, View and Edit, the world stream
- [live-editors.md](live-editors.md): how each kind of edit reaches the game
- [content-stage.md](content-stage.md): the stage, which runs on the own game
- [tag-workspace.md](../../tools/workspace/tag-workspace.md): the builds the own game loads
