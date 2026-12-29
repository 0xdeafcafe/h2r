# The editor's agent API: the game session and previews

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

One game session per Studio instance, launched or connected locally or through a paired lab Mac ([game-view.md](../game-view.md), "The one session"): playtest, live tag editing, the mirror, viewport layers, volumes, collision, navigation, renders, and content previews in the session's game. The index is [agent-api.md](agent-api.md).

  is full and the map editor can't grow it safely (the same
  `GROWTH_REFUSAL` the window shows; `data` has the count and capacity);
  `.delete` where something refers to entries by index. A new entry goes
  to `position`, else the camera focus, in one undo step.
- **Session.** Studio holds one game session. It is obtained by launching
  (`game.start`, F5) or connecting through the game link menu, the VR
  headset list or `game.connect`. [Play and pair](../editor-play.md#play-and-pair)
  `game.list` looks at the games now: the sockets in the agents directory
  where `h2 play` listens by default (`agent_proto::discover`), plus the
  default and `$H2_AGENT` sockets and Play's own, and never a batch
  playtest worker. Each entry has its `socket`, `pid`, `map`, `phase`,
  `paused`, `tick`, whether its map is the open one (`matches`: `same`,
  `different`, `unknown`) and whether it is the `session`; a socket nothing
  answers on is removed from the agents directory. It works headless.
  `game.connect {socket?}` takes the one game running (or the socket
  given) in View mode, and `game.disconnect` releases it, leaving the game
  running (`api/game_link.rs`, through `play::pair::Bridge` on the app).
  `game.connect` is `REFUSED` while another session is live (disconnect it,
  or `game.stop` Studio's own, first), for a batch playtest worker, and
  with none or several games running when no `socket` is given.
  The window runs it each frame and `h2studio --serve` between requests
  (`Api::serve_once`); an `Api` with neither answers REFUSED.
  `game.connect` answers before the editor has connected: poll
  `game.status` for `state: "connected"`.
  `game.status.session` is `null`, or `{instance, origin, endpoint, pid,
  rights, access, state, map, tick, placement}`: `instance` names one
  process lifetime (a reconnect to the same process keeps it, another
  process at the same socket gets a new one), `origin` is `launched` (Studio
  started it) or `connected`, `rights` is `{stop, replace_map,
  edit_at_start}` (all true for `launched`, all false for `connected`),
  `access` is `edit` or `view`, and `placement` is `docked` or `window`
  (the Game window, `game.placement`). Process origin
  decides what Studio may do to the game: `game.stop` is `REFUSED` for a
  connected game, and Stage and `game.start` are `REFUSED` while Studio is
  connected to a game it did not start.
  The `link` object in `game.status` contains `state`, the pill's
  `text` and its `why` tooltip (string or null). Its states are
  `no_game`, `found`, `connecting`, `reconnecting`, `waiting` (the link
  dropped and the new one answers while the game is busy: never given up
  while it answers, [game-view.md](../game-view.md#a-slow-game-is-waited-for)),
  `viewing`, `editing`, `blocked`, `other_map` and `lost`. The top-level `state` continues to report the
  socket connection. When a game omits an optional method, `link.unavailable`
  lists the affected features and methods. `link.issues` is an array of
  `{kind,text,target}` rows. The kinds are `waiting`, `reload`,
  `refused` and `mismatch`. Pass a row's `target` directly to `nav.go`
  to inspect the field, placement, tag or Pending tab. A refused player
  move has a target that opens Pending and stays active for up to four seconds.
  A successful move or a change of scope clears the issue.
  A clear link reports
  an empty array. The pill shows the largest count. During reconnect, `link.elapsed_ms` counts from the drop.
- **Pair over lab.** Use `game.connect {"socket":"lab://lab-mac/0001"}` for
  a running job. `lab://lab-mac/player` selects the sole player game and
  `lab://lab-mac/player/4321` selects a specific process. Player sessions
  only read unless the address ends in `?act=1`. The relay allows controls
  on run jobs. A dropped link needs a fresh connection.
  `game.status` exposes `link.lab_read_only`. When true, `game.vr` refuses
  enable, disable, pose and replay controls with `REFUSED` before queuing.
  Status, performance, recordings and captures remain available.
  [Pair over lab](../game-view.md#pair-over-lab) covers the relay and VR captures.
- **Walk here and Launch.** `game.play {mode: "walk", at?: [x,y,z],
  superbounce?: bool}` is
  **Walk here**: the Spartan in the game at rest at `at` (default the
  camera's position), facing the camera, the simulation mounted.
  `superbounce: true` forces the game's Superbounce mode on there
  (`superbounce.set`: its assist, readout and guide), `false` leaves it to
  the game type; absent, the Play bar's **Superbounce** switch decides,
  and the reply's `superbounce` says what the walk used. It is
  `REFUSED` until the game at rest is on this level. `game.play {mode:
  "launch", variant?}` is **Launch**: a fresh start as a normal game. A
  campaign mission takes no `variant`; any other level takes a game type's
  or script's key or a `.h2variant` path (`superbounce` starts the
  Superbounce game type), default the last chosen, else Slayer. Both reply `{mode, requested}`, walk with `at` and launch with
  the mode id in `variant` ([editor-play.md](../editor-play.md), "Walk here
  and Launch").
- **With the package.** `game.play` (walk, launch and F5 alike) and
  `game.start` build what the package in front has for the level into the
  play copy first ([editor-play.md](../editor-play.md#with-the-package)).
  `package: false` starts without it and `true` with it again, kept for the
  level; `true` is `REFUSED` when no package that is on changes the level.
  The reply's `package` is the name of the one that goes in, left out when
  none does.
  `game.status`' `package {id, name, on, in_game, due, building_ms, failed}`
  follows it: `in_game` once the running game has it as it is, `failed` why
  it cannot be built in.
- **Playtest.** `game.play {}` queues F5 and reports the step for the
  window's published state: `launch`, `pair` (use the game running),
  `resume`, `reload` or `ask`. With a connected or reconnecting session F5
  never opens a second one: a press while the link is starting is
  `REFUSED`, and a connected session is resumed. A reload or launch using the saved player place includes
  `place: {pos, yaw, pitch}` (angles in degrees). An unavailable reload
  reports the manual-load instruction in `why`. An `ask` includes its
  integer `prompt` ID. Echo that ID with `confirm` to answer the same
  prompt. Closing it, changing its operation or editing the document
  expires the ID. A bare `confirm` answers the prompt open at the time
  of the call. For `ask: "send"` choose `"send"` or `"cancel"`. For
  `ask: "load"` choose `"load"`, `"open"` (open the game's map here)
  or `"cancel"`. An open or cancel reply carries the choice in `answer`.
  After connecting, poll `game.status.ask` and `game.status.prompt`
  for the follow-up prompt. A stale offer or mismatched map identity
  returns `REFUSED` with the reason.
- **Play setup.** `game.settings` accepts a `sandbox` ID and a multiplayer
  `loadout` with optional `primary`, `secondary` and `grenades`. Read the
  available sandbox sources in `sandbox_sources`. Each entry gives its ID,
  label, available player modes and the axes it can supply. Use
  `native` for the map's own sandbox, or an installed preset such as
  `halo1`, `halo2` or `halo3`. A mixed ID has six required keys
  (`hud`, `weapons`, `vehicles`, `bipeds`, `gameplay`, `campaign`)
  and optional keys for the per-mode cast and campaign overrides
  (`multiplayer_characters`, `characters`, `campaign_hud`,
  `campaign_weapons`, `campaign_vehicles`, `campaign_bipeds`,
  `campaign_gameplay`) and for `physics`, which follows `gameplay` when it is
  left out. It is read and returned in the format used by
  `vfs::level_map::Mix`.

  ```json
  {"sandbox":"mix:hud=halo1,weapons=native,vehicles=native,bipeds=native,gameplay=native,campaign=native,campaign_hud=halo3"}
  ```

  This example uses the Halo HUD in multiplayer and the Halo 3 HUD in
  campaign. The other parts follow the map. A mix that needs a different
  level image requires the imported tag store and the level's original
  content. The explicit setup takes precedence over a package or variant's
  saved mix for the open level's session. In Studio, **Try mix** plays
  the draft once and keeps the selected setup for the next regular Play.

  `physics` (`native`, `halo1`, `halo2`, `halo3`) sets the one physics of the
  whole match on whatever `sandbox` is chosen, and the answer has it
  ([physics.md](../../../games/h1/physics.md#one-physics-for-the-match)).

  Read the allowed loadout ID and label pairs from `loadout_choices`.
  A null slot restores the mode default and a null loadout resets all
  three. Stop playing before changing setup through the API. Applying
  a change ends the open map's held game so
  [Play and Playtest](../playtest.md#play-setup) use the new choices.
- **Session settings.** `game.settings` reads or sets `pause_while_editing` (default false),
  `keep_game_loaded` (default true: Stop keeps Studio's own game, at rest or
  paused, for the next Play), `game_start` (`auto`, the default: when something needs the game;
  `background`: opening a map boots its game at rest; `play`: when Play is
  asked for; `never`, [level-view.md](../level-view.md#starting-the-game)),
  `warm_up` (default true: under `auto` the game also starts when the machine
  is quiet), `live_world` (whether `game_start` is `background`, as a switch),
  `game_audio` (default false: the own game opens its audio device; a game
  at rest starts again with the change), and `spawn` (`auto`, `level`, `resume`, `camera` or
  `selection`). `play.state` reads where Studio's own game is: `idle`,
  `booting`, `playing` or `warm` ([game-view.md](../game-view.md), "Play and
  the warm game"). A loaded preview held at tick zero reports `warm` until
  Play releases it. `game.stop` ends the game even when it would be kept.
  `play.state` also reports `paused` (the game frozen, by `game.pause` or
  the game's own pause) and `figure`: the Spartan Stop or Pause left standing
  (`tick`, `unit`, `definition`, `position`, `forward`, `up`, `scale`,
  `animation {graph, index, frame}`, `weapon`), `null` when none.
- **Pause and resume.** `game.pause {}` freezes the playing own game in place
  (`sim.mount {mounted: false}`: no ticks, the picture held live), keeps the
  Spartan and puts the World on the free editor camera, flown out of his head.
  `game.resume {}` mounts it again from the same tick with the player's view
  back. Both need the window or `--serve`, and return `REFUSED` unless the
  game Studio started is playing and in the other state. `game.control`'s
  `pause` is the game's own `session.pause` and does not move the camera.
- **Simulate.** `game.mode {"mode":"play","free_camera":true}` runs the held
  level from its current tick with the editor camera. The whole simulation
  runs, including AI and machinery. The player stays at the game's position.
  Use `game.mode {"mode":"edit"}` to freeze the level. Asking for both
  `here` and `free_camera` is invalid.
- **Edit and Play.** `game.mode {mode: "edit"|"play", here?: bool}` is the
  Play bar's Edit/Play button and `F6`, over the same pause and resume path
  (same tick, same Spartan, no relaunch). `edit` freezes the Spartan in place.
  `play` resumes a frozen Spartan or the game's own session pause (which
  moves nothing), else stands him at the camera's position (Walk here, so
  the game at rest must be ready; `here: true` asks for it explicitly and
  replaces him). A Walk is checked whole before the camera, the mount or the
  view change: the pairing, the session's writes (co-op and client refuse),
  the open map, the local unit and its latest sample; a refusal emits
  nothing, and a Walk from the game kept after Stop ends in `play.state`
  `playing` like any start. It answers `{mode, requested}` with the mode
  asked for, and is refused as `game.pause` is when no game of Studio's can
  switch. `play.state` reports the result. `game.stop` ends the game; the Play
  bar has no Stop.
- **Game controls.** `game.play` queues the same action as F5. `game.stop` stops
  the game this editor launched, including a tracked child still starting
  or lost before its agent socket connects. It cancels automatic restarts
  until the next start or Retry. A foreign connected game remains refused.
  `game.control` accepts `pause`, `resume` or
  `step` as `action`. Step accepts 1 to 600 `ticks` (default 1).
  It returns `via` as `cinematic.step` in Studio's held game or
  `session.step` for a game paused through the session.
- **The game when it is needed.** `game.need {"for": "drive"}` starts Studio's
  own game at rest for that need and answers at once: `ready`, and `starting`
  with the reason the user sees. Poll `game.status` until `starting` is null
  and `state` is `connected`. With no `for` it lists the needs, each with
  what it runs: `picture`, `simulation` or `both`. An answer that finds the
  game ready also keeps it for a while.
- **What it costs.** `game.cost` reads the memory of the renderer, the game
  and Studio, and how long each picture took
  ([level-view.md](../level-view.md#what-it-costs)). A number nobody took is
  null.
- **Get in or take over**
  ([editor-play.md](../editor-play.md#get-in-or-take-over)).
  `game.possession {"op":"refresh"}` requests the live
  actor list from Studio’s own game. `{"op":"status"}` reads the last
  result without contacting the game. `{"op":"get_in","block":"vehicles","index":0}`
  gets into a vehicle the level places, and starts the game for it. Each call returns
  `{busy, error, snapshot, vehicle}`. Wait for `busy: false` and check `error`
  before using the snapshot, which is null before a successful refresh.
  `vehicle` is the `{unit, name}` of the one the player was put in, or null.
- The snapshot holds `unit.targets` from the
  [game](../../../extensions/agent/agent-api-input.md#unit-possess-and-capture).
  Each entry in `targets` has an eight-digit hex `unit`, `name`, `team`,
  `distance` in world units and `abilities`. The snapshot’s `possessed`
  names the player and original and current units, or is null.
- `{"op":"possess","unit":"abcd1234"}` takes any live character of the
  level, and puts the player in the driver's seat of a vehicle. The handle is
  a listed one, or an object's of the shown level.
  `{"op":"ability","id":"…"}` uses an id from the snapshot’s current
  `abilities` list. `{"op":"release"}` gets everybody out of the vehicle, or
  returns to the original body.
  A successful action refreshes the snapshot. Edit permits reads.
  Actions require Play in a writable solo session. Resume with
  `game.mode {"mode":"play"}` before acting.
- **Physics.** [Physics inspector](../physics-lab.md) describes `physics.inspect`.
  Use `game.status.step` to follow a held step and read `physics.inspect`
  again for the new tick, tracked body and contacts.
- **Edit lease.** `game.edit {enabled}` grants or releases the solo edit
  lease on the session. A connected game opens read-only (View); Play
  starts its own game in Edit. The calls need the window
  or `--serve`, queue a request on the session and return `{"requested":true}`. Read
  `game.status` for the result in a later frame. A call that needs a
  game, an open map or a pause returns `REFUSED` when that requirement
  is missing. The pill's **Open** action uses the normal map selection
  path (`doc.open {map}` for a map in the source).
- **VR page.** `vr.*` works on the [VR page](../design/vr.md) and what it
  edits, by the state the page draws. The files need no game.

  | Call | Does |
  |---|---|
  | `vr.status` | The view, the weapon, the frames shown in a few numbers, what is unsaved |
  | `vr.look {stand?, heading_deg?, head?, walk?, hands?, rest?, sit?, centre?, shows?, both?, hud?}` | The headset that is not there: moves it, its head and its hands in the open level |
  | `vr.comfort {set?, start?}` | Comfort, the menu, the HUD, the stand-in's lens and the edge detail, with `fixed` reporting movement, turn, arms and centre density. `start` applies a named set. Menu rows include `trigger_press` and `trigger_release`. Use `controls.open {"view":"headset"}` for cursor size |
  | `vr.controls {place?, set?, both?, reset?, listen?, cancel?}` | The buttons on foot, in a vehicle or with two weapons, and the clashes. `listen` needs a game |
  | `vr.trial {stop?}` | Measures what is saved and what is set by one motion, one against the other |
  | `vr.show {view?, see?, weapon?, point?, from?, moves?, place?, run?, against?, frame?, late?, hold?, page?}` | Sets what is shown. A wrong value changes nothing |
  | `vr.watch {seconds}` | Reads the eye frames with no page open, 600 s at most |
  | `vr.frames {limit?, late?}`, `vr.frame {n}` | The frames shown, and one with every hop and why it was late |
  | `vr.measure {seconds?, refresh_hz?, link_ms?, link_mbps?, decode_ms?, turn_deg?, eye?, motion?, stop?}` | Runs the game's stand-in for a headset and keeps what it gives. `motion` is a recording that moves the head |
  | `vr.keep`, `vr.runs`, `vr.rename {run, name}`, `vr.delete {run}`, `vr.compare {run, against}` | The measurements kept |
  | `vr.pacing {set?, usual?}` | The stream's pacing: the page's, the file's and the game's |
  | `vr.hold {weapon?, points?, amounts?, way?, copy_to?, new?, headset?}` | A weapon's points in centimetres, the way it is held and its scope; copies it, begins one, or has the player fit it with the headset on |
  | `vr.setting {key, value}` | A game Video setting. VR Resolution is read-only to preserve centre detail |
  | `vr.undo {redo?, measurement?}`, `vr.save`, `vr.discard` | The page’s steps and files. `measurement` undoes the last keep, rename or delete separately, without redo |

- **VR.** `game.vr {op}` queues one step of the link to the headset
  ([game-view.md](../game-view.md#enable-vr)): `enable {lan?}` and `disable`
  (`vr.stream.start`/`stop`), `pose {yaw_deg?, pitch_deg?, head?: [x, y, z],
  hands?}` (`vr.pose.set`), `capture {view?: eyes|left|right|wide, fov_deg?, projection?, size?, level?, hud?}` (`vr.capture`; the wide settings are
  [`vr.capture`'s](../../../extensions/agent/agent-api-input.md#vrposeset-vrcapture-and-vrrig-the-rig-without-a-headset)),
  `recordings` (`vr.recordings`), `replay {file}` (`vr.replay`), `replay_stop`
  (`vr.replay.stop`), `perf` (Studio's rolling 60 s window of `vr.stream.status` samples: `series`, `stats`, `latest`, `latency`, `wire`, `bottleneck`, `recording`; a read keeps it filling for 30 s, so ask twice; [game-view.md](../game-view.md#performance)) and `status`, which reads `{on, status, line, error, usb, busy, pose,
  recordings, picked, replay, shot, quest}`. Steps answer `{"requested":true}` on a connected session. VR stays available while live tag editing waits for the map identity or checksum.
- **Local Quest apps.** `game.vr {"op":"check_quest"}` queues a read-only
  USB check with or without a game. Lab links return `REFUSED`. Read
  `game.vr {"op":"status"}` at `quest` or `vr.editor.status` at `vr.quest`.
  Both report the same snapshot. Status reads leave USB alone.
  `state` is `idle`, `checking`, `checked` or `failed`. Completed checks give
  `age_s` and either `error` or the booleans `viewer`, `standalone`, `files`,
  the suggested `next` step and an optional `command` to copy.
  `last_launch` is null without a report or `{state, elapsed_ms}` for the
  latest standalone attempt. States are `starting`, `frame` and `failed`.
  Elapsed time starts at local guest startup. A frame means the shell
  presented a game image, excluding its loading screen.
  See [Quest apps on USB](../vr-editor.md#quest-apps-on-usb).
- **Saved performance.** `vr.editor.perf {}` lists Studio's local recordings.
  Pass `{"file":"vr-perf-123.jsonl"}` to analyse the full recording with
  no game connected. See [Saved Performance records](../vr-editor.md#saved-performance-records).
- **VR editor.** `vr.editor.*` drive what is under the VR page
  ([vr-editor.md](../vr-editor.md)) and answer `{"requested":true}`;
  they are `REFUSED` with no game session.
  `graphics {key?, value?}` reads the game's Video settings
  (`settings.list {screen: "video"}`) or sets one (`settings.set`);
  `stream {on?, fps?}` turns the headset stream on and sets 1 to 10 frames a
  second; `orbit {on?, azimuth_deg?, distance_m?, height_m?}` turns the body
  view on and moves its camera round the player; `weapon {weapon}` gives a
  weapon and opens its grip for `game.grip`;
  `record {op: status|save|replay|stop, name?, file?, speed?}` saves the
  game's ring of headset samples and replays one. `status` reads
  `{graphics: {read, reading, rows}, stream: {on, fps, frames}, orbit,
  mirror, weapons, equipped, grip, keys: {listening}, record: {status, last}, vr, line, error}` and needs the window or
  `--serve`.
- **VR bench.** `vr.bench.*` queue one step of the VR bench
  ([game-view.md](../game-view.md#vr-bench)) and answer `{"requested":true}`;
  the controls are `REFUSED` with no game session. `give {weapon}` (a name of
  `weapons` or a `weap` tag path; `sim.give` to `player.0`), `mirror {on}`,
  `source {mode: live|replay|none, file?, speed?}`, `replay {op: play|stop,
  file?, speed?}`, `hold {class?: one_hand|two_hand|shoulder, slot?: a|b,
  support_in_m?, support_out_m?, shoulder?: [f, o, u], damping_cutoff_hz?,
  damping_beta?}` (at least one value; `vr.tuning.set`), `save`, `ab {op:
  toggle|show|copy, slot?, from?, to?}` and `verdict {choice:
  better|same|worse, note?}`. The reads need the window or `--serve`:
  `status` answers `{weapons, equipped, mirror, source: {mode, file, speed,
  playing}, tuning_read, class, active, a, b, in_force, verdicts, line,
  error}` (a hold is `{support_in_m, support_out_m, shoulder,
  damping_cutoff_hz, damping_beta}`), `weapons` answers `{weapons: [{name,
  tag, class}]}` and `verdicts {weapon?, since?, limit?}` reads
  `content/vr/bench/verdicts.jsonl`, oldest first, as `{path, count,
  verdicts: [{weapon, class, a, b, active, choice, note?, recording, t}]}`.
- **Grip inspector.** `game.grip {op}` queues one step of the Game panel's
  Grip section ([game-view.md](../game-view.md#the-grip-edit)): `open {path?}`
  reads a `vr-grip` file (default `content/vr/grips/shotgun.grip.yaml` found
  upward from the working directory), `begin` and `end` bracket a drag (one undo
  step), `drag {contact_cm: [x, y, z]}` shows and sends the newest value
  (`vr.grip.set`, in Edit only), `undo` steps back (`vr.grip.reset` at the stock
  contact), `save` writes the file and `status` reads `{open, path, weapon,
  contact_cm, stock_cm, dirty, generation, undo, sending, outcome}` where
  `outcome.state` is `local` (nothing sent, with `why`), `sent`, `applied`
  (with `generation`) or `refused` (with `why`). Steps answer `{"requested":true}`
  and take effect on the next editor frame.
- **Live tag editing.** Pairing starts in View. Play starts the editor's own
  copy in Edit. `game.edit` returns the requested `mode` or `REFUSED` with
  the reason. The editor checks the loaded file checksum, epoch and session
  from the game's `edit.map`. In Edit, tag fields and placement fields travel
  together in one `edit.batch`, each with its expected `was` value. Tags use
  the `at` form with hex bytes. The optional `known_epoch` on `edit.map`
  refreshes the loaded datum table used to check reference targets. Undo and redo use the same check.
  `mirror.pending` returns `pending` rows with `doc,path,class,effect,text,why` and an optional
  `tag` and `label`: `class` is the change's fan-out class (`field`, `raw`, `shape` or
  `host`, `app::live::Class`, [live-editors.md](../live-editors.md)): `raw` for `geometry`,
  `bitmaps` and `collision` rows, `shape` for a block layout or a new map string, `host`
  for a `host` row (a Host change the game has no reload for, or one an attached game
  in View waits to take, with `host` naming its source), else `field`;
  a `bitmaps` row has `left_bytes`, the painted bytes the game has still to get;
  `effect` is when the change takes effect (`now`, `next_use`,
  `next_spawn`, `reload` or `not_known`, `play::tag_sync::Effect`) and `text` its sentence,
  the game’s existing `journal` from `edit.changes`, and `leaving`.
  A placement block with a different layout revision from the loaded copy
  goes to a game that offers `world.placement.edit` as one transaction in
  Edit; its row is a `now` row while the transaction is out and leaves on
  the receipt. Otherwise, or when the game refuses or its answer is lost,
  the block appears as one `Reload` row with the reason (`refused`, and
  `unknown` for a lost answer), and its fields stay out of the batch until
  a transaction, undo, redo, or loading a Play copy brings the revisions
  into agreement. An entry the game wrote without making its object is a
  `Reload` row of its own (`path` `block[index]`). Rows of this path carry
  `placement_edit: true`.
  A structure's level collision edit is one row with `doc` `collision`,
  `path` `structure_collision:<tag>:0` and `rebuild` (whether the commit
  changes indices). In Edit it goes as `edit.collision.stage`, then
  `edit.collision.commit` (realtime-edits.md, "The editor"); a refusal
  makes it a `reload` row with the game's reason, and a `MISMATCH` marks
  it `conflict` with `resolvable:false` until the documents change or
  the user sends again.
  `mirror.apply {what:"send"}` enters Edit. On MISMATCH, `take` and
  `overwrite` require the row’s numeric `at`. `take` reads the field at the
  current game boundary before applying the bytes to the document and baseline.
  A failed read or a relocated field leaves the conflict pending. A row with
  `resolvable:false` opens Pending and disables both resolutions. Take and
  Overwrite require the tag's field path to resolve to the refused address. On rejoin, `adopt` takes
  the game's current bytes as the baseline and preserves the document.
  `revert` uses the game's reported restored and left-alone bytes as the
  baseline for the next send. A System Link host
  confirms the peer count using `confirm` with `peers`, including when
  another map is loaded. Confirmation applies to the paired host, map epoch
  and peer count. Field writes still require the open map. `reload` writes
  a play copy. In Edit, `respawn` applies acknowledged creation-time
  placement edits through `world.object.respawn`. Moving, deleting and
  undoing placements use the same document actions as the window. The
  game link calls the advertised object methods with the current host
  confirmation. Object rows in `mirror.pending` explain changes that
  need a reload or cannot reach a live object.
  `game.disconnect {leave:"keep"|"restore"}` makes the leave choice over the
  API. During restore, `mirror.pending.leaving` stays true while the editor
  waits for an outstanding batch, reverts the journal, and disconnects on
  acknowledgement. Omitting `leave` opens the prompt in the window. Both `edit.set` and
  `edit.revert` enforce the same game-side session check as `edit.batch`.
- **Game picture.** The Game panel and the World in Play show the
  paired game's own frames, from the game's `render.picture` shared
  surfaces, else its ring ([game-view.md](../game-view.md#frames),
  `play/picture.rs`). `game.status` answers the session (above) with the link fields of
  the published state (`state`, `why`, `socket`, `map`, `phase`, `paused`
  (the game's session pause or a pause in place), `session_paused` (the game's
  own pause alone: an unmounted game still services calls), `stance` (the one
  predicate for an owned, current, ready, writable game: `edit` is unmounted
  and can be seeked, `playing`, `session_paused`, or `foreign` with
  `stance_why`) and `resumable`, `tick`, `matches`, `open_map`, `live_edits`, `edits_blocked`, `games`,
  `ask`, `prompt`, `playtest_busy`, `link`), `camera` (`player`, `free` or
  `editor`, `game.camera`), `placement` (`docked` or `window`, with or
  without a session), `launched` and `picture`. `launched`
  is `{state: "none"}`, or `{state: "starting" | "running", map, socket,
  editor, forge}` for the game this editor started (`running` once its link
  is up; `editor` is whether it was started with `--editor`). `picture` is
  null with no session. Its
  `state` is `connecting`, `open`, `stalled` (no new frame for two
  seconds; `age_ms` says how long), `closed` (the game closed the picture)
  or `failed` (`why`: a game over `tcp://`, whose JPEG stream Studio does
  not decode, a game with no frame source, a lost connection). `transport`
  is `surface` or `ring` (null until the game answered) and `fell_back`
  why the surfaces are not used. It also has
  `size` of the newest frame, `asked_fps` (a surface asks for the
  refresh rate of the window's display, `play::picture::set_display_hz`),
  the frames taken, `dropped` (frames the game published that no poll
  took, since the picture opened), `dropped_per_s` (of those, the ones in
  the last second: the World's line shows this), `measuring` (less than
  a second of frames since the pane came back on screen; the rate windows
  start again then, the frames published while hidden are not drops, and
  the World's line is empty until it clears), `fps` over the last
  second, `age_ms`, the frame's game `tick`, `tick_lag` (the game's tick at
  the link's last poll minus the frame's), `events` (the `picture`
  events the game sent), `stream` (the game's id for the
  subscription; it stays the same when the panel pops out or snaps back),
  `input_to_frame_ms`, `hitches`, `hitch_max_ms` and `gap_ms` (the
  latency counters, [game-view.md](../game-view.md#live-camera-and-latency)).
  `world` has `drawn_by` (`ick` or `game`, whose picture the World shows),
  `camera_age_ms` (0 when ick draws it) and `level_frame_ms` (how long drawing
  the level held the last frame). `live` is `{camera, link}`: the editor camera's own connection (moves
  sent, superseded, refused, round trip) and the
  link's answers, reconnects and waits (same section). Reading it takes the newest frame, so the numbers
  are those of a reader that polls once per call.
  `game.snapshot {out?}` takes the newest frame and writes it as a PNG at
  the size the game published (default under the output directory,
  `game/<map>.png`), answering `{path, width, height, frame, tick}`. It is
  `REFUSED` with no picture, with no frame yet, after a failed or closed
  picture, and for a path inside a Git checkout. The picture is opened when
  the session learns the game offers `render.picture.open`, and again a
  second after it closed or failed while the link is up; it ends with the
  session.
  `game.wait_frame {timeout_ms, level?, after_frames?, min_tick?}` waits for a
  real picture without polling: the first frame (frames taken past 0),
  with `after_frames` (the `frames` of an earlier answer, exclusive) a
  frame taken after that many, and with `min_tick` one the game drew at
  that tick or later (a playing picture). With `level: true` the frame must also pass the World pane’s check for the open scenario, excluding load and menu frames. It answers `{ready, frames,
  frame, present, tick, state, elapsed_ms}`. Compare `frame` with
  `game.snapshot` to check that the capture shows the same frame.
  `present` counts game presents. Both are null before a picture arrives.
  `ready` is false when `timeout_ms` (at most
  120000, `game_wait::MAX_WAIT_MS`) passes first, and `state` is the
  picture's (`none` with no session). From the socket the call is held as
  `review.wait` is (`api::game_wait::Parked`, `Api::settle_waits`): each
  settle, between the window's frames and each turn of `h2studio
  --serve`, marks the picture shown and polls it, so the frame is the one
  the game published whether or not the panel is on screen, and other
  calls go on on another connection. A direct call answers at once.
  `frames` belongs to one picture: a new session or a reopened picture
  counts from 0 again. Agent sessions are not admitted to it.
- **Pogo animation.** `game.pogo {}` reads the paired game's `pogo.state`
  including the current tick, riders, supported tricks and chase camera.
  In Studio's own Superbounce game, equip the stick. While it runs, send
  `game.pogo {"trick":"flair"}` to preview the trick on the local rider.
  The reply gives `player`, `trick` and `name`. Previewing awards no points.

  Choose `game.camera {"mode":"player"}` for the chase view. Pause with
  `game.control {"action":"pause"}` and advance with
  `game.control {"action":"step","ticks":3}`. A pause holds control,
  so resume before requesting another trick.

  Check `game.status.camera` and wait for a fresh picture after changing
  cameras. Compare its tick with `game.pogo.at.tick` before treating the
  two as one sample. The editor camera can show a different view of the
  same tick.

  The procedural pose and stick contacts
  are in the game picture. [Pogo Stick](../../../live/superbounce/pogo-stick.md)
  describes the rider and chase camera.
- **Starting a game.** `game.start` leaves a request for the window (or `h2studio --serve`) to
  start the editor's own game on the open document, as `h2 play --editor`,
  and answers `{requested: true}`; it replaces a game this editor started
  before and is `REFUSED` while Studio is connected to another one. It is `REFUSED` with
  no game link yet, with no map open, or while the link is connecting or a
  playtest runs. `game.start {variant?, script?, mode?}` starts in a
  mode (`play/mode.rs`): `variant` is a `.h2variant` path, `script` a
  built-in script's key (`siege`), a game type's key (`slayer`) or a
  `.rules` path, `mode` is `default` or `firefight`. One of them, or none;
  the document keeps it, and a call with none starts the kept mode, which
  the Game panel's mode picker also sets. Two of them, an unknown script
  or an unknown mode is `INVALID_PARAMS`; a script or variant that does
  not build and a missing file are `REFUSED`. `bots` (0 to 15) and
  `bot_difficulty` (`easy`, `normal`, `heroic`, `legendary` or `mixed`;
  `normal` when left out) seat bots beside the player in any of these
  (`play/start.rs`); every later start keeps them until `bots` is given
  again, 0 for none, and a campaign map is `REFUSED`. `forge: true` starts
  in Forge, with the open Forge document when it is a map variant of the
  open map; a `variant`, `script` or `mode` with it is `INVALID_PARAMS`.
  Example: `{"script": "siege"}`. `game.stop` asks the same for the end of that game
  (`REFUSED` when the session is not a game this editor started). F5 and
  the Play button (`game.play`) go through the same start as `game.start`.
  `game.start {walkthrough: true}` runs the open campaign with mission scripts active and AI and cinematic presentation suppressed. It takes no variant, bots or Forge options. `game.status.launched.walkthrough` reports the preset.
  `game.camera {mode, eye?, yaw?, pitch?}` picks the own game's camera on
  `render.view` (`play/camera.rs`): `player` resets it, `free` places a
  private view once at the viewport's eye (or at `eye`, with `yaw` and
  `pitch` defaulting to the viewport's), and `editor` sends the viewport's
  eye when it changes, at most once a frame. It answers `{mode}` at once
  and the window sends the view at its next frame. `eye`, `yaw` and
  `pitch` are `INVALID_PARAMS` for any mode but `free`, and so is a pitch
  beyond `render.view`'s limit; it is `REFUSED` while the editor has no
  game of its own. `game.status` reports the choice as `camera`, and as
  `controller` who has the controller over the Free cam in Play. Editor
  is the default; outside Play the game at rest takes Player back to
  Editor at the next frame ([game-view.md](../game-view.md), "Cameras").
  `game.placement {to: "docked" | "window"}` pops the Game panel's
  picture out into Studio's Game window or snaps it back
  ([game-view.md](../game-view.md), "Pop out"). It answers
  `{placement, requested}` at once and the window moves it at its next
  frame; `game.status.placement` reports the result. The session, camera,
  pause, picture subscription and input capture stay as they are; closing
  the window snaps back. A wrong `to` is `INVALID_PARAMS`; `window` is
  `REFUSED` in `h2studio --serve`, which has no window. Example:
  `{"to": "window"}`.
- **Live mirror.** The paired editor reads the game's `objects`,
  `players` and `camera` stream. `mirror.status.stream.refused.camera`
  says why a game has no camera layer. `mirror.status` reports the stream state, layers,
  frame rate, presentation delay, dropped and skipped counts, and the
  store's latest, earliest retained and shown ticks. `mirror.objects`
  returns `{tick, objects, truncated}` for the viewport sample.
  `at_tick` selects an exact game sample in the interpolation window
  and answers `REFUSED` when it has expired. Each object has its salted
  `id`, tag group `kind`, definition `tag`, `pos`, basis, scale,
  velocity, flags, parent, vitality, placement and node count. Positions
  of attached objects are relative to their parents. `near` takes
  `{point: [x,y,z], radius}` in world space. Bind-pose objects have no
  streamed nodes. Pairing and presentation are described in [live-mirror.md](../../live-mirror/live-mirror.md).
- **Live selection.** `mirror.pick {"from":"aim"}` uses the local player's
  aim and skips that player's unit and held weapon. A viewport click in
  Player's eyes skips the viewed player's unit and held weapon. Supply
  `{"ray":{"origin":[x,y,z],"dir":[dx,dy,dz]}}` for an unrestricted world ray.
  The first live object in front of the level returns
  `{object, placement, tag, point, distance}`. Handles are hex strings,
  `placement` is a linked `{block,index}` or null, and a miss returns null.
  The link uses the object's kind and placement index in the loaded block
  layout. If a structural edit changes that layout, the object stays
  unlinked until undo or a reload restores matching slots. For a preview, the
  current map’s respawn receipt links its full salted ID to its document
  placement, including after a swap-removal changes the row index.
  Picking over the socket leaves selection alone. Clicking in the viewport
  selects the linked placement or the live object and its available definition.
  `mirror.aim_select {enabled?}` returns `{enabled,candidate}`. The
  candidate has the same shape as a pick. Holding the displayed aim on one
  object for 0.6 seconds selects it. A stream cut restarts the dwell timer.
  In View and Edit the paired window renews its selection and candidate
  marks once a second on the game's display. Unpairing clears the link
  plate and marks. Pairing again to the same endpoint waits for the old
  connection's clear before sending either lease. A dropped connection
  lets the three-second leases expire. `game.status.link.unavailable` reports
  missing presentation methods and the host's display refusal. While the
  game waits for a genuine frame, a `drawn: false` reply keeps the marks
  pending without a warning. Individual refused marks still report their
  indices. A failed clear retries at the renewal interval. The game plate
  shows the largest link issue count, or `Aim select` when aim selection
  is on and the count is zero.
- **Shared camera.** `mirror.camera {mode?,target?,view?}` returns
  `{mode,target}`, with `view` in game mode.
  `free` releases the editor viewport, `follow` keeps the eye's orbit offset
  as the local player moves, `eyes` looks along the player's aim from
  eye height, and `game` takes a game view's camera from the `camera`
  layer exactly (eye, basis with roll, vertical field of view, near and
  far; the editor viewport's aspect). `view` names one as
  `<kind>:<player>:<view>` (`game:0:0`, `first_person:0:0`); without it the
  first `game` view is taken. A stream without the layer, a view the game
  did not draw or a `target` in game mode is refused. Leaving game mode
  keeps the eye and restores the editor's field of view. Every mode but
  `game` draws each game view's frustum. An explicit `player.<index>` keeps the camera on that local
  player across samples. While its unit is missing, the viewport holds its
  pose and resumes following when the unit returns. A map change or unpair
  releases the camera. The free camera reports null. The viewport toolbar
  has the same modes. `mirror.player {to,facing?}` queues a move in Edit
  and returns `{"requested":true}`. Give a world position, `"camera"` for
  the ground under the editor camera's focus, or `"cursor"` for the level under the
  viewport pointer. T uses the cursor. Shift+T or `facing:true` also sends
  the camera's yaw and pitch. A missing destination, current player sample,
  permission or game method returns `REFUSED`, as does a pending reload or
  a playtest transition. The control worker checks the latest exact sample
  for the expected epoch and salted unit immediately before the game call.
- **Mirror controls.** `mirror.control {op, ticks?}` pauses, steps or
  resumes the paired game as `game.control` does (`op` is `pause`,
  `resume` or `step`; `ticks` 1 to 600) and returns
  `{requested, tick}`, `tick` being the store's latest game tick before
  the request. A held step can span several ticks in one frame.
  Read `game.status.step` for its progress.
- **Viewport layers.** `view.layers {}` returns `{layers, solo, function, transparent_geometry, xray, all_labels, areas, filter, diff}`. Each layer
  has a stable `name` for calls, a display `label`, a `group`, the visibility
  switch `on`, `marked` (its markers stay drawn over the clean picture), a `count` and its legend `color` (RGB, each channel 0 to 1).
  Counts include hidden entries. For example,
  `view.layers {"preset":"everything","set":{"fog":false},"xray":true}`
  shows every layer except fog and draws occluded overlays at quarter
  strength. Presets are `art`, `gameplay`, `function`, `collision`, `navigation`,
  `playtest` and `everything`.
  `marks` is the Show menu: `{"marks":{"spawn_points":true}}` keeps a
  kind's markers drawn, and `false` leaves them quiet, still hovered and
  picked ([game-view.md](../game-view.md#whose-marks-draw)). It takes the marker
  and volume rows, and Studio remembers it between runs.
  Individual switches apply after the preset. An invalid name or value
  rejects the entire request. The window and `view.snapshot` share these
  settings. The Function preset exposes available authored details on near
  objects. The reply’s `function` flag identifies that mode. Pass
  `{"solo":"flags"}` to isolate a placement or volume kind, or
  `{"solo":null}` to restore the previous switches. Solo keeps the scene
  models and the layer counts. Switching preset clears Solo.
  The tool options' `transparent_geometry` boolean defaults to true.
  Turning it off hides blended scene geometry and preserves cut-out surfaces
  and structure picking. `all_labels` enables near captions. `areas` is `in_game`, the default (hills, goals, territories and zones in the open map's own materials), or `simple` (plain outlines); a preset leaves it alone and Studio remembers it between runs. `filter` sets the outliner filter; the placements it matches draw in the filtered look.
  The Gameplay rows are `spawn_points`, `flags` and `netgame_items`. Their
  counts cover starting locations, netgame flags and netgame equipment,
  respectively. Each uses its matching placement block switch as well.
  Turn off `markers` to hide annotations, including the flag-type and
  equipment respawn labels. The Art preset keeps equipment models visible.
  The Volumes rows are `trigger_volumes`, `kill_volumes` and
  `bsp_switches`. Every trigger volume is in the first; the other two
  count the distinct volumes a kill trigger or a BSP switch names. They
  start hidden (a map's kill box is often bigger than its level); the
  Gameplay and Function presets show all three and the Collision preset shows
  `kill_volumes`. The Navigation rows are `pathfinding`, `bot_nav` and
  `bot_spots`, counting sectors, bot polygons and spots; the bot rows
  count 0 until the bots' data has loaded (`nav.bots`).
  The Playtest rows are `playtest_kills`, `playtest_deaths`,
  `playtest_spawns`, `playtest_traffic`, `playtest_flow`,
  `playtest_unvisited`, `playtest_sightlines`, `playtest_weapon_use` and
  `playtest_stuck`; they start hidden and the Playtest and Everything
  presets show them. Each `count` is its marks in the result `playtest.*`
  last published (below), 0 with none; a row also has `refused`, the
  measure's refusal text when it had too few events, else null.
  `diff` draws them as differences: `true` compares the shown run with
  its `compare_to`, else the baseline; a run id or `baseline` names the
  other side; `false` draws the result itself. The reply's `diff` is
  `{a, b, game_type}` while one is drawn, else null; each playtest row's
  `count` is then its difference marks and `refused` says why a layer has
  none (the sightlines have no difference layer). With nothing to compare
  (only the baseline is shown, or no run) the call is `REFUSED` and
  changes nothing.
- **Trigger volumes.** `volume.list {}` returns `{volumes, kill_triggers,
  bsp_switches, selected, error}`. Each volume has its `index` in the
  scenario's trigger volume block, `name` (the string ID's text, or null),
  `label`, `kinds` (what it is drawn as, most specific first: `kill`,
  `bsp_switch`, `trigger`), the box as `origin` (a corner), `forward`,
  `up` and full `size` along forward, left and up, its `center`,
  `parent` (an object name index, or null) and `world`, and `named_by`:
  `[{kind: "kill", index}]` and `[{kind: "bsp_switch", index, from, to}]`.
  A volume with a parent object has `world: false` and a null `center`:
  its frame is relative to an object only a running game places, so the
  viewport does not draw or pick it. `{"kind": "kill"}` keeps the
  volumes with that kind. `{"reach": true}` adds `reach: {answer, says}` to
  each: whether a player on foot gets into it from the player starts, over
  the bots' mesh of the level as it was opened. `answer` is `yes`,
  `no_way_found`, `reading` or `cannot_tell`, which `says` gives the reason
  for (ground changed since the level was built, no ground in the box, a
  box that moves with an object). `wait` waits for the mesh. `error` says why the volume blocks did not read;
  the placements still open. `volume.select {"index": 1, "focus": true}`
  selects a volume, clears the placements and frames the box;
  `volume.select {}` clears it.
- **Editing volumes.** `volume.set {index, ...}` gives a trigger volume a
  new box as one undo step and returns its `volume` row: `forward`, `up`
  and `size` over its own (forward and up are made unit and square),
  then the corner `origin`, or the `center` (its own centre when neither
  is given, so a resize or turn keeps it). `volume.add {}` adds a 2-unit
  cube at the camera focus (or the box the same fields give) and selects
  it; `{"kill": true}` also adds a kill trigger naming it, in the same
  undo step, and returns `{index, kill_trigger, volume}`. Adding past a
  block's source size is refused (`REFUSED`, with `{kind, count,
  capacity}`) while growth is off, as `scenario.add` is.
  **Kills on entry** in Volume properties or `volume.link_kill {volume}`
  adds a kill trigger to an existing box in one undo step. It returns the
  kill trigger's `index`, keeps the box and its other uses and refuses a
  second kill trigger on the same box. Untick to remove the link.
  `volume.remove {index}` removes a trigger volume (the last one takes its
  slot, and the kill triggers and BSP switches that named it follow);
  `{"kind": "kill", "index": 0}` removes a kill trigger. A volume a kill
  trigger or BSP switch names is refused with a message naming them and
  `{named_by}`; so is a volume the map came with when it has compiled
  scripts, which name volumes by index. **Link BSPs**, or
  `volume.link_bsp {volume, from, to}`, appends a transition through an
  existing world-space trigger, returning its switch `index`. The two BSP
  indices follow scenario order. The action is undoable and observes the
  block growth setting. The three blocks are the editor's own list (`scenario_edit::volumes::VolumeBlock`),
  not `map::scenario_layout` blocks, so `scenario.*` does not list them.
- **Names scripts use.** `names.list {kind?, query?}` returns `names`:
  each object name, trigger volume, squad, squad group and device group that has a name,
  as `{kind, index, name, of, script_value}`. `of` is the placement an
  object name names (`{block, index}`, null when it names nothing), and
  `script_value` the data word a compiled script holds for it, in hex.
  `names.set {kind, index, name}` names or renames one as one undo step
  and returns its row; an `object` takes `block` too, and its `index` is
  the placement's. `"name": null` takes an object's, a volume's or a device group's name
  off (a squad always has one); leaving `name` out is `INVALID_PARAMS`. A
  name another thing of the kind has is `REFUSED`
  ([scenario-editor.md](../../../tools/scenario-edit/scenario-editor.md),
  "Names"). For a squad or trigger volume, `preview: true` counts references
  in the compiled level scripts, open drafts and open game type script.
  `update_scripts: true` updates those references in the rename's undo step.
  Undo or Redo refuses if another edit changes an affected script before the
  step is taken. `script.compile` finds the names as they are.
- **Level collision.** `collision.surfaces` lists every surface of each
  structure BSP's collision BSP (`scenario_edit::collision_view`) with
  its plane (`[nx, ny, nz, d]`, the flip bit applied), raw `flags`
  (`breakable` is bit 3; the other bits are not named), material, ring
  and `class`: `collision_only` when no drawn triangle of the structure
  or its instances lies on its plane (within 0.01 units, the normal
  within about five degrees either way) over it, else `drawn`, with the
  share `covered`. `{"class": "collision_only"}` lists the invisible
  walls; `offset` and `limit` (200) page the list, `matching` counts it,
  and `errors` names a BSP whose collision did not read.
  The boxes `geometry.collision.add_box` adds come after the file's
  surfaces, as `collision_only` (`App::show_added_collision`).
  `collision.at {origin, dir}` returns the first surface a ray meets and
  `{point}` the one a point lies on (within `within`, 0.05 units), each
  whatever layers are shown; `select` selects it. `collision.select
  {index, focus}` selects a surface and frames it. Each surface row has
  `geometry: "collision"`, and each answer's own `geometry` is
  `collision` while a surface is selected, else null. Instanced geometry's
  collision is in the same list, placed in the world, with the
  placement's index as `instance` (`null` for the structure's own).
  `collision.objects` lists each placed object tag's model, `coll` and
  `phmo` (`models`), and every shape a placement places (`shapes`: a
  `coll` BSP or a `phmo` sphere, pill, box or polyhedron, with the `hlmt`
  node it is posed by, its centre and radius in world space); `block` and
  `index` keep one placement's. Read only: the barrier edits change
  collision. The four collision layers (Level collision, Collision only,
  Instance collision, Object collision) start hidden; the Collision and
  Everything presets show them.
- **Navigation.** (`scenario_edit::nav_view`; docs/apps/studio/editor.md,
  "Navigation".) `nav.pathfinding` reads each structure BSP's own AI
  pathfinding data: per BSP whether it has any (`present`), its sector,
  link, 2D node, vertex and ref counts, `orphan_links` and the sectors
  left out because their ring does not close (`broken`); then the
  drawable `sectors` (`index`, `bsp`, `sector`, `flags`, `hint`, `floor`,
  the ring's `links`, `ring`, `center`), filtered by `bsp` and paged
  with `offset` and `limit` (200). A map with none (retail multiplayer
  maps) answers empty with a `note` saying why. `nav.bots` reports the
  bots' nav mesh and superbounce spots (`studio::app::bot_nav`): it
  starts the load if nothing has, and `wait` blocks until it is done
  (a mesh built in memory on a large map takes a while). `state` is
  `no_map`, `idle`, `loading`, `ready` or `failed` (with `error`);
  `origins` names each BSP's cache file, or `built`; `counts` has the
  polygons, those out of the map (`out_of_map`), links, wall triangles
  and spots; `links_by_kind`,
  `spots_by_kind` (bounce, strip, crouch) and `spots_by_state` (proven,
  failed, dead, learned, training, likely) count them; `notes` says what
  was built or scanned instead of read, and which file did not read.
  `polys`, `links` and `spots` list them, each paged by `offset` and
  `limit`; a polygon row's `out_of_map` is true for one only a glitch
  reaches ([bots.md](../../../live/bots/bots.md) §3.2, "In the map"). `nav.pick {origin, dir}` or `{point, within}` (0.3 units)
  returns what a ray meets or a point names: a bot spot or link first,
  else the nearer bot polygon or pathfinding sector, whatever layers are
  shown unless `shown`; `layer` keeps one layer's. `select` selects it;
  `{kind, index, focus}` selects one directly (`sector`, `poly`, `link`
  or `spot`, indices as the lists give them). The three layers
  (`pathfinding`, `bot_nav`, `bot_spots`) start hidden; the Navigation
  and Everything presets show them.
- **Map Review.** `map.review` starts an offline [review](../playtest.md#map-review)
  on first use. Read again while `busy` or use `wait: true`. The result
  includes `map`, `source`, `stale`, `counts`, `skipped`, `selected` and
  `findings` with severity, kind, message and an optional world position
  `at`. Use `go` with a zero-based finding index to frame its location.
  Set `show` to open or fold the report in the World's Playtest pane.
  Run `refresh: true` separately after edits. A stale report cannot move
  the camera. No game, bake or simulation starts.
- **Playtest's static checks.** (`studio::app::playtest_static`;
  [playtest.md](../playtest.md#static-checks).) `playtest.static` checks the
  open map as edited, saved or not, with no match. It starts the bots'
  mesh load as `nav.bots` does, and `wait` blocks until it is done; `nav`
  is that load's state. `problems` lists each finding as `{kind, text,
  target}`: `no_mesh` (no mesh to check against, and why), `off_mesh` (a
  starting location, netgame item or netgame flag over no polygon, from
  0.1 units under its floor to 1 over it), `unreachable` (a starting
  location the mesh's links do not lead from to another), `island`
  (polygons no starting location reaches, grouped by their links, 1
  square unit or more), `one_way` (a link from the reached mesh into
  polygons with no way back, one per trap) and `in_sight` (two starting
  locations not of one team with a clear line between their eyes, 0.6
  units up and at most 40 apart, through the level collision). A
  `target` is `{block, index}` for `nav.go`, `{kind: "poly", index}` for
  `nav.pick`, or `null`. `ok` is true when there is no problem. `ready`
  has one row per built-in game type (`rules::builtin::ALL`): its
  `game_type`, `engine` and `ok`, and `missing`: the start gate's
  problems with the map's census for teams 0 and 1, two starting
  locations on the mesh, and for Capture the Flag a `ctf_flag_spawn`
  flag per team, for Assault an `assault_bomb_spawn` flag per team (or a
  neutral one) and an `assault_bomb_return` flag per team, and for both a
  starting location each team can use (its own or one with no team).
  Without a map it is `NO_DOCUMENT`.
- **Live Superbounce.** `playtest.simulation` drives the same trials as
  [the Superbounce view](../playtest.md#the-superbounce-simulation) in a window or
  with `--serve`. For example, use
  `{"action":"run","kind":"chains","scope":"all","seats":8,"chain":3,"speed":4}`.
  The default run tests drops on unproven spots at 1x with up to 15 seats.
  Other kinds are `chains`, `monster` and `crouch`. Scope `selected` tests the World
  selection. Speed is 1, 2 or 4, chain length 2–6 and page zero-based.
  Set `page_size` to the number of spots to try per page. For example,
  `{"action":"run","kind":"drops","seats":2,"page_size":2,"speed":4}`
  tries 30 drops. The default and maximum depend on the trials per spot.

  A run is answered at once. While where the bots can walk is still being
  read, `preparing` says so and the state is `waiting`. The run begins
  behind that. A run that never began is `failed`, with why in `status`.
  `"wait": true` reads it before answering.

  Run page 0 to start a fresh list of unproven spots. Later pages keep
  the same order when earlier pages are saved. Out-of-range pages are
  refused. Responses include the run's `page`, `page_size` and total `pages`.

  An empty request reads state, progress, results by spot and the recorded
  highlight. `action: stop` cancels. `action: save` requests a write when
  `can_save` is true. Read `saved` after `busy` clears for the file path.

  A run stays bound to its `game.status` session instance and map.
  During reconnect it stays busy for up to 30 seconds. A failed launch,
  lost session or changed map ends pending work with `state: "failed"`
  and a reason in `status`.
- **Playtest's runs.** (`studio::app::playtest`;
  [playtest.md](../playtest.md#what-a-run-is).) `playtest.run` plays the
  open map through a sim runner: it checks the map as `playtest.static`
  does, builds the project, makes the bots' mesh for the build, writes
  `match.json` and `batch.json` under `<cache>/playtest/<run>/` and
  starts the batch, then answers at once with `{run, build, matches,
  parallel, cached}`. `preset` is `probe` (the default: seeds 1 to 4 of
  the first ready game type, 2 game minutes), `standard` (seeds 1 to 8
  of every ready game type, 5 minutes) or `soak` (seeds 1 to 32 of every
  ready game type, each played twice with the sides swapped, to the
  score limit). `seeds` (1 to 256) replaces the count, `minutes` (1 to
  120) the length, `bots` (2 to 16, default 4) the seats, and
  `game_types` names the ones to play (any name `h2 sim` takes); one
  that is not ready is refused. `script` plays a rules script in place of
  a game type: `open`, a built-in's name or a `.rules` file. A run with the same build, match, seeds,
  bots' version and image as a finished run with no failed match answers
  with that run and `cached: true`, and starts nothing. A newer run
  cancels one still going. With no sim runner connected (none is wired
  to the window yet) it is `REFUSED`; with no game type ready it is
  `FAILED` and says what each lacks; a bad param is `INVALID_PARAMS`.
  `playtest.status` gives `{run, state, preset, build, compare_to, done, total,
  speedup, stale, coarse, failed}`: `state` is `none` (no run yet),
  `running`, `done`, `failed` (every match failed) or `cancelled`;
  `speedup` is game seconds played per wall second; `stale` is true once
  a newer run's build is another build; `coarse` is true under 8 seeds;
  `failed` lists `{game_type, seed, swapped, why}`. `playtest.result`
  answers over the matches that ended so far, for one `game_type` (the
  first played by default): the run's `build`, `map`, `match_file`,
  `seeds` and `game_types`, `traces` and `seconds` counted, `partial`
  while matches are still to come, and `measures`: each of `heat`,
  `spawns`, `flow`, `sight`, `items` and `stuck` as `{ok: true}` or
  `{ok: false, refused: {measure, what, have, need}}` when its events are
  too few. With `measure` it answers that one in full: `ok` and `value`
  (its bins) or `refused`. `playtest.cancel` stops the running run, or
  the one named, and answers `{cancelled}`; what came back stays. `compare_to` on `run` is a run's
  id or `baseline` (the first run of the session with a match that
  ended), kept on the run. `playtest.matches` gives each match that ended
  with its scores, speed and digest, and with `match` that one's players and
  deaths; `now` names those still played that can be watched.
  `playtest.watch` goes over one in the World with no game, with the models
  of all that was in it when it left a film (`films` of `run`), and with
  `pace` re-paces one that is still played. `playtest.level` runs a campaign
  level with no picture, looks at it and puts squads, objects and shots into
  it. `playtest.kinds` lists what runs with no picture
  ([playtest.md](../playtest.md#what-runs-with-no-picture)).
  `playtest.compare` compares two runs over the
  same seeds, length, seats and sides (otherwise `INVALID_PARAMS`): `a`
  defaults to the newest run's `compare_to`, else `baseline`, `b` to the
  newest run, `game_type` to the first both played. It answers `measures`
  (each scalar's `a` and `b` means over seeds, `spread`, `n_a`, `n_b` and
  `changed`, true only when the means differ by more than the spread; the
  spread is null with fewer than two seeds), `changed` (their names),
  `layers` (each difference layer's `marks`, the five biggest as `top`,
  or `refused`) and `static` (`gained` and `lost` problems), or
  `{compared: false, why}` when the newest run is the baseline or no
  match has ended. A call
  names a run by its id (`r1`), or the newest. Each of `run`, `status`,
  `result` and `cancel` publishes the newest run's result (for the
  `game_type` of a `result` call, else the one already shown, else the
  first played) to the viewport's playtest layers and the Playtest view
  (`app::playtest_shown`); `view.layers` counts them and `view.snapshot`
  draws them.
- **Renders.** `ui.render` draws on the CPU (no GPU needed). `view.snapshot`
  with no `camera` of its own, while the World shows the game's picture,
  writes the game's frame the pane shows, at the game's size, with
  `source: game` (the reply of `game.snapshot`, plus the editor
  `camera`). With a `camera`, an ortho `projection` or no game picture
  (`source: studio`) it renders the open map offscreen (wgpu, no window):
  the level through the game's renderer (`viewport::level::LevelView`, the
  same stages, look, time of day and Lighting as the window), the overlays
  over it. It answers `NO_GPU` on a machine without an adapter. It
  answers `renderer` (the viewport's revision, `view::RENDERER`), `sha256` of
  the PNG, the `camera` as resolved and `picture`: `game` (the level came
  from the game's renderer; `false` for a map with no native world),
  `stages` in order, `look` (the Lighting look drawn), `game_world` (the
  worlds drew the game's world programs, [level-world.md](../../../engine/native-render/world/level-world.md)),
  `gaps` (what the game's renderer could not draw), `graph_stages`, `draws`, `passes` and `ms`. Beside the game's own frame at
  the same camera: `game.camera {mode: "editor"}` puts the game's view on
  the editor camera, `game.snapshot {out}` writes its frame
  ([frame.md](../frame.md), "One World"). `projection: "ortho"` draws a
  measuring picture of the level alone (no labels or players):
  `span` (required, world units across the width), `axis` (the direction
  the camera looks along: `+x`, `-x`, `+y`, `-y`, or `top`, the default,
  with image up toward +y), `clip {near, far}` (world units kept toward
  and away from the plane through the camera target, each defaulting to
  the span) and `scale_bar` (`true` for a round length under a quarter of
  the span, or a length in world units: a white bar with a black edge, bottom
  left). It adds `units_per_pixel` (span over width) and `scale_bar
  {length, pixels}`. The camera target is the view's centre; the orbit's
  yaw, pitch and distance are set by the axis. Ortho params with a
  perspective projection are `INVALID_PARAMS`.
- **Gameplay overlay counts.** `view.stats.gameplay_overlay` describes the
  last rendered viewport or snapshot. It is null until a frame is available
  for the current map, placements, editor camera and layer settings.
  `size` and `view_projection` identify the rendered picture, including an
  override camera passed to `view.snapshot`. `tiers` counts near, middle
  and far logical annotations after filtering and projection. `visible` is
  their sum and includes every member of a far-dot cluster. `clusters`
  counts the groups drawn with a number. `classes`, `draws`,
  `fill_vertices`, `wires` (segments) and `glyph_vertices` come from the
  renderer. `uploads`, `uploaded_bytes` and `allocations` are cumulative
  for that viewport. Each snapshot uses its own viewport.
- **Render stats.** `view.stats` (short form `render-stats`) says what the
  viewport draws for the open map, with no GPU: `lightmap_pages`, each
  BSP's `lighting` (`lightmapped`, `no lightmap`, `empty lightmap group`,
  `lightmap of another BSP`, `lightmap does not decode`), the world's
  `triangles` by blend with `solid_triangles` and `lightmapped_triangles`,
  every material (`shader`, `template`, `blend`, `blend_from_passes`,
  `emissive`, `base`, `details`, and `mask`: the coverage mask a
  see-through layer multiplies in, or null), the `sky` drawn (`sky_gap` says why
  none is: each sky and the step it failed at) and the `atmosphere`
  read from it (`sun` direction, colour and power; `fog` colour, density,
  start and opaque distance; `fallback_rgb`). `halo1` lists Halo 1's nine shader
  groups: each one's `tags` in the shown map and its family look (`family`,
  `placeholder`, `slot`, `sort`, `blend`, `fade`, `depth_write`), with the `tags` total and
  those `on_placeholder`. `hill_look` is the areas' retail strip
  ([gametype-marker-forms.md](../../../formats/game-markers/gametype-marker-forms.md),
  "Boundaries as in the game"): the `map` it was read for, `loaded`, the
  `shader` tag, the `error` that left the areas in plain glow, and the
  `strip_vertices` of the last upload; null before the viewport first
  reads it. `{"scene": false}` while
  the viewport shows the grey world (no art built). `native` is the
  level on the native renderer (`scenario_edit::native_view`): the
  `lighting` mode, each BSP's `bsp`, `draws`, `batches`, `materials`,
  `lightmap_pages`, `untextured` (draws left out for a missing picture),
  `pageless` (lit draws drawn with a white page for a page that did not
  decode), `failed_sections`, `lightmap_error`, `parts_refused` (every
  part the GPU sets leave out or the draw skips, as `layer N: material
  M: cause` with how many; filled by the first render), its `gap`
  (why the game's renderer draws nothing of it in the Game look, else
  null), its world `layers` (null
  when not read from the map: `unresolved`, the world materials that
  did not resolve by cause with how many, and `by_layer`, for each of
  layers 1, 3, 5, 7, 8, 15 and 20 the `layer`, the materials whose passes
  `compiled`, those `drawn` and their `parts`, every other material's
  cause with how many, `refused`, as `cause: detail`: `program` for the
  load's refusals, such as a palettized stage bitmap with no stage
  palette, and `animation` or `fog` when the plan cannot supply the pass inputs.
  The `parts_refused` field counts layer 3's parts of a drawn
  material that its pass does not take, by cause with how many; they
  draw in the `game` mode only), `gaps` (every named gap: a BSP the Game
  look cannot draw, the sky model's refusal, the placed objects' lit stage), the `errors` of BSPs that
  did not load, and the placed `objects`: how many object tags have a
  native model (`models`), how many placements draw one (`placed`), and
  each tag that draws no model with why (`errors`, `tag` and
  `error`). What each field means is in [editor.md](../editor.md),
  "What the viewport shows". `render_view` is the World's
  picture of the game, null with no game picture: its `source`
  (`surface`, the game's shared GPU surfaces drawn with no copy, or
  `ring`, one CPU copy a frame; null until the game answered), `state`
  (as `game.status`' picture), `fps` (frames Studio took over the last
  second), `frames`, `dropped`, `size` and `fell_back` (why the surfaces
  are not used: the game's refusal or the surface Studio could not open;
  null on the surfaces) ([game-view.md](../game-view.md#frames)).
  `frame_camera` identifies the frame and gives its eye, forward, up,
  vertical field of view in radians, near and far planes. It is null for
  older feeds and split views. For single-view editing Studio draws
  overlays and picks from this camera, including the centre crop on resize.
  Reading it takes the newest frame, as `game.status` does. `world` is
  the World's `source` (`draft` outside Play and when the game asked
  for in Play failed or exited; `game` in Play), `why` no
  new game frame comes, and `exited {code, signal, why, log, restarts, pid,
  report}` (null until the own game exits without Studio ending it) with
  `restarts`, as `game.status` gives them
  ([game-view.md](../game-view.md#when-the-game-exits)). `game.status`
  also gives `recovery`, the World's loading and recovery screen
  ([game-view.md](../game-view.md#the-worlds-loading-and-recovery-screen)),
  and `world {phase, map, attempt, host, reason, stopped, run,
  first_failure}`, the World's phase read from the process, the link and
  the picture, with the current run and the first failure kept before any
  retry ([game-view.md](../game-view.md#the-worlds-phases)).
  `game.debug.drop_link` is a fault for gate tests: it ends the link to the
  connected game as if its socket broke and leaves the game running;
  `world.phase` goes `reconnecting` and back to `live`. It is refused with
  no connected link. `picture` is the
  World's picture as last drawn, in pixels: the `pane`, the `frame` drawn
  in it (Studio's own target outside Play, the game's frame in Play), the
  `shown` part of the frame, `pane_aspect`, `frame_aspect` and `cropped`
  (a frame of another shape, such as the old size during a resize, fills
  the pane with its centre cut to the pane's shape, never stretched);
  null until a frame is drawn
  ([game-view.md](../game-view.md#the-pictures-size)).
- **Rebuild.** `game.rebuild {target?, profile?, check?}` builds `h2` from the
  checkout and restarts the game Studio started on the same level, edits,
  camera and mode, once the build has worked. `game.rebuild.status` has the
  progress, the compile errors, the times and the pictures from before and
  after; `game.rebuild.cancel` stops the build. `target: "renderer"` builds
  and restarts `level-view` alone and leaves the game as it is
  ([engine-loop.md](../engine-loop.md)).
- **Compare.** `view.compare_renderers {}` compares the open level's picture
  from the renderer alone with the paired game's, from the game's camera, and
  `view.compare_renderers.status` has how many pixels differ, by how much, and
  both pictures and their difference as PNGs
  ([level-view.md](../level-view.md#the-same-picture-checked)).
- **Lighting.** `view.lighting {}` returns `{lit, mode, modes,
  debug_modes}`. `lit` turns light on or off in every 3D view of Studio
  ([level-lights.md](../level-lights.md), "Lit and not lit"); `lit` and
  `mode` together are `INVALID_PARAMS`. `mode` is a view of the renderer, on whichever picture
  the World shows: `game`, `flat` (the base colour, unlit), `lightmap`
  (the lightmap term alone) or `collision` (the collision BSP,
  flat-shaded, in place of the world). What the renderer cannot draw is
  named in `view.stats`' `native.gaps`. `view.lighting {"mode":"flat"}`
  sets it for the window and `view.snapshot`. The World has one view: a
  `view` param, or another mode, is `INVALID_PARAMS`. To check a
  map: `h2 studio open mainmenu`, `h2 studio render-stats`, then
  `h2 studio snapshot` and look at the PNG.
- **An object's light.** `view.object_light {}` returns `{light, brightness,
  brightness_used, lights, waiting}` for Model, Material, Clip and the tag
  Preview pane. Studio comes first, then Daylight and the level's spots.
  A floor gives `page`, `base`, `way` and its measured `bright` where available.
  Studio's floor fields are null. `{"name": "Studio", "brightness": "auto"}`
  sets the light and enables metering. A number from 25 through 400 selects
  manual brightness. A null name restores the backdrop's light. A null
  brightness restores Auto. `brightness_used` is the percentage for the
  full-size preview, or null with the light off. The light and brightness
  mode persist. `waiting` reports why the level's spots are unavailable.
  Hover cards and thumbnails use Studio with Auto brightness.
  [Preview lighting](../level-lights.md#the-light-of-an-objects-picture)
- **What moves in an object's picture.** `view.object_time {}` returns
  `{seconds, running}`: the one clock of the glows and sliding textures in those
  same panes. `{"seconds": 2}` stands it there, `{"running": true}` runs it on
  from where it is, and both together run it from there. A number below 0 is
  `INVALID_PARAMS`. `model.render` and the `anim.*` pictures take `seconds` of
  their own ([level-lights.md](../level-lights.md#what-moves-in-it)).

## Previewing in the session

There is no per-document destination: **In game** (the document header and
the **Preview** menu, Cmd/Ctrl+Enter) previews the front tab in the one
session, or is refused with the reason (`app/preview_switch.rs`,
`api/preview.rs`). `game.preview {doc?}` runs that action on a tab from
`shell.tabs`, or the front tab without `doc`. The document form takes only
`doc`; use the explicit `{what, ...}` form to customize a preview. The
document form maps a kind to its explicit call:

| Document | Call |
|---|---|
| a `weap` tag | `{what: "weapon", target: <tag name>}` |
| a `vehi`, `bipd`, `scen` or `eqip` tag | `{what: "object", target: "<group>:<tag name>"}` |
| a `wgit` or `wgtz` tag, or the screen in the UI Screens tool | `{what: "ui", target: <screen name>}` |
| a `nhdt` tag, or the HUD tool's document | `{what: "hud"}` |
| a `snd!` tag | `{what: "sound", target: <tag name>}` |
| any other tag (`lsnd` and `ugh!` too), the map, a script, a variant or a playlist file | refused, with why |

- A preview answers with its job id and is bound to the session it was
  asked of: if the session changes before its pending edits land, the job
  fails instead of reaching another game. The Game panel shows the state
  and any refusal or warning from `game.result`.
- A variant queues the same own-game launch as `game.start`, on the open
  multiplayer map with the variant's unsaved record. A named rules
  script travels with the record when Studio has its IR.
- A script compiles the open buffer and queues `rules.reload` on Studio's
  own game. If needed, Studio starts an own game on the open multiplayer
  map with a record for the script's carrier. The reload waits for the
  own game's gameplay phase and uses the editor's reload mode.

The variant and script forms answer `{requested: true}`. The Game
panel, `game.status` and `rules.get` show the launch or reload outcome.

`game.preview {as, screen?}` is the World's **Preview as** switch, and takes
no `doc` or `what`: `as: "xbox"` makes the open level's file for the original
Xbox and plays that file with what is ours off, `as: "this"` ends it, and
`screen` draws it at 640 by 480
([xbox-export.md](../xbox-export.md#play-it-as-the-original-has-it)). Answers
`{as, screen, requested}`. `game.status`' `plays_as.runs` is true once the
game plays the file.

```sh
h2 studio game.preview '{}'
```

The tests are `api/preview/tests.rs` on the invented game.

## Trying a tag in the game

`preview.try` drives a vehicle, fires a weapon or shoots at a thing in
Studio's own game (`play/try_it.rs`, `api/try_it.rs`). The **Range** is a
temporary grid map built with the open level's edited tag and its
dependencies. It replaces Studio's own running game and keeps the editor
document open. **Open level** tries the tag in that level itself.
[The tag pane](../design/tags.md#trying-it-in-the-game) uses the same calls.

| Call | Does |
|---|---|
| `preview.try {tag, as?, seat?, place?, effects?}` | Starts a try. `as` is `drive`, `fire` or `damage` and defaults to the first the tag's kind supports. `seat` selects a vehicle seat by label and defaults to the first |
| `preview.do {do, seat?, weapon?}` | `start_over` makes a new subject at the start. For `drive`, use `upright`, `seat`, `start`, `ramp`, `slope` or `drop`. For the others, `hold` hands over the named `weapon` |
| `preview.stop` | Cancels setup, closes the range game or restores the player in the open level |
| `preview.state` | Reads the state without changing the try |

`place` takes `"range"` (the default) or `"level"`. The boolean `effects`
sets **Ground and Chief effects** for the range and defaults to `true`.
An accepted request remembers both choices between sessions. Omit either
to use its saved value. An invalid or refused request keeps both settings.
The open level always uses its own materials.

A live Drive sample includes `speed` in world units per second and
`speed_tick` from the same vehicle in the live stream. Both are null when
the reading is stale, the vehicle is absent or another trial is active.

All four methods answer immediately with state. Read `preview.state`
until `ready` is true before using `preview.do`. Read `why` for an
explanation if a try returns to `still` before it is ready.

| State field | Meaning |
|---|---|
| `place` | The active try's place, or the remembered choice when no try is active |
| `effects` | The remembered range switch, even when the open level is selected |
| `range_effects` | The active or next try uses `full` for armour and contact effects, `glow` for armour and faint marks with reduced motion, or `off` for the open level or a disabled switch |
| `phase` | `still` when idle, `starting` during the wait and setup, `running` once the subject is live, or `stopping` while it is being put away |
| `ready` | Setup or the requested action is complete. If the pane is showing the try, its first frame must also be ready |
| `on`, `as`, `tag` | Whether a try is active, its operation and its tag |
| `busy`, `starting` | What the try is waiting for, where applicable |
| `restart`, `why` | The reason a restart is needed, and the reason a try ended or an action failed. Each is text or `null` |
| `stage`, `thing`, `seats`, `seat`, `holds`, `keys` | Whether the stage is available, the game object, seat labels, current seat, the held weapon and whether the pane has keyboard control |
| `body`, `shield` | Remaining body and shield fractions in the game, or `null` |

A try started by the API stays until stopped. If the tag's Preview pane
is open it selects the trial tab. Leaving it also ends the try.
Use `input.pad` on the game's own
socket to drive it.

```sh
h2 studio preview.try '{"tag":"vehi:objects\\vehicles\\warthog\\warthog","place":"range","effects":true}'
h2 studio preview.state
h2 studio preview.do '{"do":"ramp"}'
h2 studio preview.stop
```

The tests are in `api/try_it.rs`, `play/try_it/tests.rs` and
`play/try_it/effects.rs`. The last reads the packed tags and starting
location from an invented base without a disc.

## Previewing content in the session's game

`game.preview` puts content into the paired game and reads it back, so a
weapon, an object, a menu screen or the HUD is checked in the running game
rather than found in play (`crates/apps/studio/src/api/preview.rs`). It
answers at once with `{id, state}`. `game.result {id?}` reads the job
(the latest one without `id`). One job runs at a time and the last eight
are kept.

| `what` | `target` | The game calls, in order |
|---|---|---|
| `weapon` | a `weap` tag's name or datum (required) | `sim.give` to `player` (default 0; `keep: true` adds it as a spare), `session.wait`, `world.object` for the held weapon, `pogo.state`, `render.scene`, the capture |
| `object` | an object tag's name or datum (required; `vehi:<name>` names the group) | `world.object` for the player, `sim.spawn` at `pos`, else `distance` (default 3) world units in front of the player and facing them, `session.wait`, `world.query` near it, `render.scene`, the capture |
| `animation` | an object tag with its group (required: `scen:<name>`, `vehi:`, `mach:`, `bloc:` or `crea:`), and `animation`, a name in the object's own graph (required) | `world.object` for the player, `sim.spawn` as for `object`, `world.object.animate`, `session.wait`, `world.query` near it, `render.scene`, the capture |
| `ui` | the screen expected (optional) | `ui.audit`, `ui.stack` and `ui.screen` where listed, the capture |
| `hud` | a `<name>.state` method to read with it (optional: `superbounce`, `pogo`) | `cheat.list`, `cheat.set hide_hud false` when it was on, `session.wait`, the state, `render.scene`, the capture, then `hide_hud` back on |
| `backdrop` | the map name (required) | Checks `session.status` and `cheat.list`, sets `hide_hud` if needed, waits two ticks, checks that the HUD is hidden across a fresh `render.capture` and restores the original setting even on failure |
| `sound` | a `snd!` tag's name or datum (required) | `audio.play` to `player`, or with `distance` (0 to 1000 world units) `world.object` for the player and `audio.play` at the point that far in front of them; `audio.voices` every 100 ms for `seconds` (0.1 to 30, default 2), `audio.loops` |

A `backdrop` is the still behind **Now** in HUD Design. It always skips
edits, takes no `ticks` argument and only accepts `view: "render"`. It
fails if the game is outside gameplay, the level or session activation
changes during capture, the HUD cannot be hidden or the picture is black
or unreadable. It never uses the window's previous frame. Its result has
`reads.map` and `reads.hud` with `shown: false`.

An `animation` preview checks the game lists `world.object.animate`
before it spawns anything, and fails the job when it does not. `ticks`
is the wait between the animation's start and the one capture; the
result's `applied` holds the `spawn` and `animate` answers, and `reads`
the object's `world.query` row and the animation's start
([`world.object.animate`](../../../extensions/agent/agent-api-input.md#worldobjectanimate)).

A `sound` preview has no picture. Beside the game's readings (`applied`,
the answer of `audio.play`, and `audio`, as `game.audio` gives it) the
result has `editor`: Studio's own `sound.measure` of the tag (levels and
verdict against the open map's sounds), or `{why}` when the tag is not in
the map the Tags tool shows. A game that does not list `audio.play` fails
the job. The sound starts at the player's unit, or at the point, through the
game's own sound start ([`audio.play`](../../../extensions/agent/agent-api-input.md#audioplay)).

The other params are `ticks` to let run before the reads (0 to 600;
default 30, and 0 for `ui`), `view` for the picture, `out` to copy the
PNG to, and `edits` (`send`, the default, or `skip`). `view` is `render`
(the default: `render.capture`, falling back to `host.screenshot`) or
`screen` (`host.screenshot`, the window's frame as the player sees it).

Pending edits reach the game first, through the pairing's own path. With
edits waiting and the editor in View, the job queues `mirror.apply
send`'s request. It is `sending` until the window has sent every waiting
row (up to 15 s, else `failed`).

A conflict, a refused write or an edit
that needs a reload stays in Pending. The result lists those rows under
`edits.left`, with a warning. A preview of a paused game is `REFUSED`,
except for `ui`.

The game calls run on a thread and a socket connection of their own, so
the window keeps drawing. A method the game does not list is skipped.
A missing method the preview needs (`sim.give`, `sim.spawn`, `ui.audit`
or `ui.stack`) fails the job, and so does a game refusal, with the game's
message in `why`.

`game.result` gives `state` (`sending`, `running`, `done`, `failed`),
`why`, `elapsed_ms`, `steps` (the game calls made so far) and `edits
{pending, sent, left}`. Once the job is done it also gives:

- `applied`: the game's answer to `sim.give` or `sim.spawn`.
- `reads.weapon`: `object`, `tag`, `name`, `held` (the player's held
  weapon's tag is the given one after the wait) and `held_tag`.
- `reads.pogo`, where `pogo.state` is listed: `stick` (the weapon is one
  of the kit's three), `active`, the `rider` holding it and the chase
  `camera` (`on`, `drawn`, `room`, `share`).
- `reads.camera`, where `render.scene` is listed: the last sealed scene's
  `views` (`key`, `instances`, `cut`) and `first_person {views, drawn}`.
  `drawn` is true when a `first_person:` view drew an instance.
- `reads.object`: the spawned object as `world.query` lists it, or null.
- `reads.ui`: `shown` (the names and ids of `ui.audit`'s active surface
  and menu, and `ui.screen`'s class and screen), `matches`, and the raw
  `audit`, `stack` and `screen`.
- `reads.hud {hidden_before, shown}` and `reads.state`.
- `capture`: `path`, `method`, `tick`, `present`, `width`, `height`,
  `mean_luma` (Rec. 709, 0 to 1), `dark_share` (pixels below 4% luma) and
  `black` (a `dark_share` of 98% or more).
- `warnings`: a black frame, a weapon not held, no first-person view
  drawn (except while the Pogo chase camera draws), no rider for a Pogo
  stick, a chase camera asked for and not drawn, a spawned object not
  found, another screen shown, `ui.audit` issues, edits left in Pending.

`game.preview` does not open a menu screen. The game API has no call that
opens a screen by name: the guest opens screens from its own UI code
(`game::ui_kit::dialog_tag::open_over`), and a host call into it would
need a guest call queue like `sim.give`'s. Drive the menu to the screen
with the game's `ui.press`, then preview `ui`.

`game.audio {seconds?, every_ms?, call?}` makes `call` (`{method,
params?}`, a game method that makes the sound, such as `pogo.test`),
samples the game's `audio.voices` every `every_ms` (20 to 1000, default
100) for `seconds` (0.1 to 30, default 3), then reads `audio.loops`.
`game.result` gives `audio`:

- `samples`, `voices` (distinct voice ids) and `most_at_once`.
- `peak_gain` and `peak_db`: the largest `applied_gain`, the level a
  voice's direct path leaves the mixer with, before bin volumes and pan.
- `loudest`: the eight loudest voices, with `id`, `kind`, `peak_gain`,
  `peak_db`, `volume_mb`, `distance_units` and `samples`.
- `loops`: the looping sounds playing, with `tag_name`, `tag_datum` and
  `segment`.

These are mixer gains, not the samples' own level. The game has no output
meter (`H2_AUDIO_STATS` reports playout health, not level), so a sample
that is too loud at full gain shows here only as a voice at 0 dB. A
sound's own level is read in the editor from its tag.

```sh
h2 studio game.preview '{"what":"weapon","target":"objects\\weapons\\multiplayer\\pogo\\unsc\\pogo_unsc","out":"/tmp/pogo.png"}'
h2 studio game.result '{"id":1}'
h2 studio game.audio '{"seconds":3,"call":{"method":"pogo.test","params":{"trick":"backflip"}}}'
h2 studio game.result
```
