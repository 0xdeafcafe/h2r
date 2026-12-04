# Theater design: the state track and its playback

Status: Partly built. The film file, the game start, the recorder, the stats container, the camera rig, the library and the exact-replay machinery (start state, update stream, session ring, digests) are built. The full-fidelity state track (`SPEC`) and the state playback that draws from it are design, being built by a lane.
Code: `crates/extensions/game-theater/src/theater.rs` (`Session`), `crates/extensions/game-theater/src/theater/record.rs` (the recorder's tick), `crates/extensions/game-theater/src/theater/actions.rs` (the update hook), `crates/extensions/game-theater/src/theater/film_play.rs` and `watch.rs` (exact replay), `crates/extensions/game-theater/src/theater/pacing.rs`, `crates/extensions/game-theater/src/theater/camera.rs` (the rig), `crates/live/film/src/file.rs` (the film file), `crates/live/film/src/columns.rs` (the chunk codec), `crates/extensions/game-theater/src/theater/start_point_state.rs` (arena state). Tests: `crates/extensions/game-theater/src/theater/tests.rs`, `crates/extensions/game-theater/src/theater/film_play/tests.rs`, `crates/extensions/game-theater/src/theater/watch/tests.rs`, `crates/live/film/src/file/tests.rs`.
Switch: [the film player's `H2_THEATER_*`](../../runtime/switches.md).

Theater plays a film in the running game: pause, rewind, jump, change speed, fly a camera, follow any player, take screenshots and clips, and share a film through Live ([theater.md](theater.md)). It plays from recorded state and sim events, with no simulation running. The rule that must hold: playback reads the film and nothing else, so a film plays the same on any machine and any display rate.

```text
 recording                                   playback
 game sim ──► recorder ──► .h2film            .h2film ──► seek: keyframe ≤ T, deltas forward
              │            ├ start                          │
              │            ├ SPEC state track               ▼
              │            └ digests (test)            FrameScene ──► native renderer
              └──► .h2stats  events, scores, poses
                       └──► Viewer (browser), same clock and events
```

Evidence labels: **Code** (read in this repository, path given), **Test** (a named test), **E** (read from the retail XBE, as recorded in the linked page), **Run** (seen in a running game, with the note), **S** (supposed, with what would verify it), **Estimate** (arithmetic from cited numbers), **Design** (our choice).

## Stats and film

Two files per game. The film is what Theater plays; the stats stream is what the Viewer and Live read. They share one game clock and one event model.

| | Stats stream (`<id>.h2stats`) | Film (`<id>.h2film`) |
|---|---|---|
| Answers | what happened | what the game looked like, tick by tick |
| Holds | events (kills, medals, scores, joins, objectives), the scoreboard and carnage report, the spectator track's poses | the game start, the state track, a digest per tick for the determinism test |
| Read by | Live, the web, the stats ledger, on any build | Theater, on any build that reads the track's format |
| Quality | low fidelity, for a browser | full fidelity, 30 Hz |

The stats stream is the `H2BLAM3!` container of [film-format-container.md](../film/film-format-container.md#unified-container-version-3). The Viewer draws it in the browser ([web-viewer.md](../web/web-viewer.md)); no engine runs.

## What the player gets

| Feature | Behaviour |
|---|---|
| Play a film | From the main menu's Theater, a film page's **Watch**, or a link. Leaving returns to the film page. |
| Pause | Holds the playback clock. The camera, HUD toggle and screenshots keep working while paused. |
| Speed | 0.25×, 0.5×, 1×, 2×, 4×. |
| Rewind and jump | Tap for 5 s, hold for 30 s, or pick a point on the timeline. Every jump is a keyframe load and a forward run of deltas. |
| Step | One tick forward while paused. One tick back is a jump to the tick before. |
| Cameras | Free camera and any player's third person; first person is the recording player's, any player's after the seats port (S1). |
| HUD | Game HUD on or off; Theater's own bar on or off. |
| Screenshot | A clean frame without Theater's bar, at the window's internal resolution or a multiple of it. |
| Clip | Mark in and out. A clip is a range of the film; **Export** renders it to a video file. |
| Share | **Share** uploads the film and its stats stream once and gives a link. The link opens the Viewer; **Open in Halo 2** opens the film in the game. |

## The state track

Status: design, being built.

The track is a 30 Hz record of everything a frame draws and plays. It is stored as `SPEC` blocks of the film file (chunk kind 7, `film::state`), one zstd frame each, 150 ticks (`BLOCK_TICKS`) a block, a keyframe first and deltas after. A film holding the track sets `FLAG_STATE` in its header. `theater_state::capture` makes the frames at tick end from the sim-state views; `GameFiles::record_state` (`theater/record.rs`) writes them; the agent method `theater.state_track` reports the track.

| Part | Holds |
|---|---|
| Objects | for every object: transform, kind, tag, parent, animation channels |
| Players | seat, name, team, colour, the unit each controls, the recording player's view |
| Sim events | kills, damage, pickups, deaths, objective changes, in tick order |
| Effects and sounds | every start, with its seed and inputs (tag, object, position, direction). An effect on no object takes its place from its first world-space location in the effect locations' array `[0x4ea938]` (`theater_state::locations`) |

- **Keyframe, then deltas.** A keyframe holds the whole scene at one tick. Each following tick stores only what changed. A reader decodes from the nearest keyframe at or before the target, the same shape as the spectator track's `FrameChunk` ([replay-fidelity-spectator.md](../web/replay-fidelity-spectator.md)).
- **The spectator track is its low-fidelity form.** The Viewer's track keeps fewer objects at lower rates; the state track keeps every object every tick. Both key their events on the game clock ([replay-fidelity.md](../web/replay-fidelity.md#viewer-and-theater)).
- **Exactness.** Objects and events stay exact across builds, because the film stores them. Cosmetics (particles, decals, sparks) stay exact until the particle code changes.
- **Compatibility.** A film plays when the build reads its track format and has the film's map. The simulation contract and hook digest do not gate it; they gate the determinism test only ([film-format-container.md](../film/film-format-container.md#determinism-and-verification)).
- **Size.** The track's size per minute is not measured; the lane sets a budget against the Viewer's targets ([replay-fidelity-spectator.md](../web/replay-fidelity-spectator.md#compression-decided-the-work-goes-here)).

## The film

| Part | Holds | Source |
|---|---|---|
| **Stamp** | the XBE digest, the simulation contract and hook digest, the build | `theater/compatibility.rs` |
| **Game start** | the game options block by value, the two shared random words, the map's identity and digest, the simulation-scope settings, the arena hash before the first update | the active options at `GAME_ACTIVATE`; "The start state" |
| **State track** | the 30 Hz scene, in keyframes and deltas (design) | the recorder's tick; "The state track" |
| **Update stream** | one record per simulation update, and 16 bits of the gameplay digest after its tick | `SIM_UPDATE_APPLY`; "The update stream" |
| **Start point**, only in a film that begins mid-game | the game-state arena and extension records at the tick before the first update | `theater/start_point.rs`; "Films that begin mid-game" |

The game start, the update stream and the start point serve the determinism test. The state track serves Theater.

## Recording

`h2 play` records every game into the film library ([film-format.md](../film/film-format.md#recording-every-game)). The recorder opens at `GAME_ACTIVATE`, writes the game start at the first update, and each tick appends the tick's state (design), the update, the digest and the stats records. Steps and sealing are in [theater-design-recording-playback.md](theater-design-recording-playback.md#recording). A machine records its own game, so a client of a game another machine hosts records the state it sees; the host's film is the authoritative one.

## Playback

Playback builds each frame's `FrameScene` ([framescene.md](../../rewrites/frame-scene/frame-scene.md)) from the track and hands it to the native renderer. No simulation steps, no guest game tick runs.

```mermaid
flowchart LR
  T[target tick T] --> K[nearest keyframe at or before T]
  K --> D[apply deltas forward to T]
  D --> S[FrameScene]
  E[effect and sound starts, with seeds] --> P[particles stepped at 30 Hz by sim_effects::particle::Stepper]
  S --> R[native renderer]
  P --> R
  C[camera rig] --> R
```

| Property | How it holds |
|---|---|
| Any display rate | particles step at the fixed 30 Hz tick; a seed gives the same sparks at 60, 120 or 144 Hz; objects interpolate between ticks |
| Seeking | the same keyframe-then-forward shape as the Viewer's; a jump never simulates |
| Events | the scrubber, kill marks and killcam read the sim events on the shared game clock |
| Sound | a recorded start plays its tag at its place with its inputs |
| Build changes | objects and events replay exactly; a changed particle code changes the sparks only |

### Starting a film in the running game

Watch queues the film's map in the running game, as the game's own menus start a game, and returns to the film page at End Film ([theater-design-recording-playback.md](theater-design-recording-playback.md#starting-a-film-in-the-running-game)). The built path feeds the film's updates into a local game (exact replay); state playback loads the map for its assets and drives the scene from the track.

### Pause, speed and step

The player answers once a frame how many ticks to advance: none while paused, one for a step, the count the speed and the frame's time give at 0.25× to 4×, and as many as fit in a frame's budget while it runs to a jump's target. The renderer keeps drawing while the count is zero, so the camera and screenshots work in a pause. The built hook is `theater/pacing.rs` ([theater-design-recording-playback.md](theater-design-recording-playback.md#pause-speed-and-step)).

### The session ring

The ring is the exact replay's seek aid: game-state snapshots taken as a film plays ([theater-design-recording-playback.md](theater-design-recording-playback.md#the-session-ring)). State playback needs none, because the film holds its keyframes.

### Cameras

One rig (`theater::ReplayCamera`) draws every film. Free camera and any player's third person need only the scene. First person is the recording player's view. First person of any player needs a playback-only function that builds that seat's view from the track; it waits on the seats port (S1).

## Exact replay (determinism test)

Exact input replay stays as a test that the simulation is deterministic, not as a Theater format. A film's game start and update stream replay in a local game, and every tick's digest must match. [input-film.md](../film/input-film.md) is the encoding of its tick chunks. The rule that must hold: nothing reaches the replayed simulation but the film's start state and its updates, and every tick proves it with the film's digest.

| Piece | Page |
|---|---|
| Start state, update stream, start points | below |
| Seek by ring, forward and start routes | [recording and playback](theater-design-recording-playback.md#seek) |
| Digests per tick and per chunk | [film-format-container.md](../film/film-format-container.md#determinism-and-verification) |
| Client machine tape (`NETR`, `RAND`, call tape) | [film-format.md](../film/film-format.md#the-machine-tape) |
| Procedure to record and replay | [recording and playback](theater-design-recording-playback.md#determinism-test-procedure) |

### The start state

The start state is the engine's own game options and nothing from disk.

- **The options block** is the block every game starts from: `OPTIONS_NEW`
  clears and defaults it, the menu's campaign start or the session's game
  start fills it, and `GAME_ACTIVATE` copies it into the game globals
  (**E**: [level-boot.md](../../apps/app/level-boot.md#how-the-game-starts-its-first-map),
  [live-gamestate.md](../../retail/live-gamestate.md)). It holds the scenario
  kind and simulation mode, the campaign and map ids and scenario path,
  the campaign difficulty, the tick rate, the seed words, the whole game
  variant by value, and the player block with its 16 player entries. The
  recorder copies the active block whole when `GAME_ACTIVATE` returns
  success (`metadata::active_options`).
- **Players** are the block's player entries, by value: each player's
  name, appearance, team and controller, as the menu or the session wrote
  them from the profiles at game start (**E**: level-boot.md, the menu
  campaign start and `OPTIONS_PLAYERS`). The film reads no profile, and a
  profile saved or deleted after the game changes nothing.
  **S**: the entry holds everything of a profile the simulation reads;
  the start hash on a machine with another profile verifies it.
- **The random words** are the two shared seeds
  (`sim_glue::RANDOM_SEED_PTR`), read at the first update and written back
  there in playback.
- **The map** is named by its scenario path and identified by the SHA-256
  of its bytes (`film::blam::MapIdentity`). A disc map, a converted Halo 1
  level, a mod map and a Forge map are all a digest; the player's own
  library supplies the bytes, and Live serves a map it hosts by digest
  ([maps.md](../../formats/content/maps.md)). The film holds no map bytes.
- **The game variant** is in the options by value. A portable variant
  record with a rules script, and a Forge map variant, travel by value in
  their own sections ([film-format.md](../film/film-format.md#the-film-file)).
- **Simulation-scope settings** are the values of every setting whose
  scope is `Sim` (skulls, co-op options) and the feature switch spec, by
  value. Playback applies them for the film's game and puts the viewer's
  back after.
- **The start hash** is `lockstep::hash_gameplay(SimRegion::HALO2)` at
  entry to the first update: the arena and the extension records' digest,
  with the arena's render-side data arrays (`particles`, `particle_*`,
  `effect`, `effect location`, `lights`, `decals`, `cached object render
  states`, `object looping sounds`, `cloth`, `liquid`; `lockstep::gameplay`)
  the free slots of every data array (`datum_delete` clears an element's
  salt and nothing else, so a free slot holds what an earlier game left)
  two words the simulation does not read (`+0x28d8`, `+0x28f8` of the
  arena: the time globals' neighbours) and a 45 KB buffer at `+0x3ea000`
  (2872 records of three floats and a packed word, written as a game
  plays, in the pool of the last array; its owner is not identified)
  zeroed first. The per-tick digest of
  a campaign, which is the whole arena's hash, has the same coverage. The
  hash is also of a game that starts from what a fresh process has: before
  every `GAME_ACTIVATE` the salt counter of each data array is set to what
  `data_delete_all` seeds it with (`data_salts`, feature `data-salts`),
  because an array a map load empties one datum at a time keeps the salts
  it had reached, and every handle a game stores carries one. The object
  memory pool (the `loopobjects` header after the `object` array) is not
  zeroed when objects are freed either, so before `GAME_ACTIVATE` it is
  zeroed when no object is live (`object-pool-clear`), past its first block
  header (the pool is a chain of blocks, each a 0x20-byte header and a body,
  and the chain cannot be walked after games have been through it); with live objects it is left, counted and logged
  once. The object globals just past the pool (its end `+0x28` to `+0x80`:
  the next object sequence number, which every object's body stores, and
  the placement scratch after it) are zeroed with it, because a map load
  does not reset them. Twelve bytes in the pool of the `noncollideable
  object cluster refs` array and a word after the `flocks` array's bitmap
  are stale slack in a game after another and are masked
  (`lockstep::gameplay::SLACK`). Playback compares it before it applies the first
  record and refuses a film whose start it did not reproduce.

### The update stream

`game_tick` builds one simulation update for every tick of every game,
local games included, and `SIM_UPDATE_APPLY` applies it. It is the record
the engine's synchronous protocol sends whole to a client, which then
simulates from nothing else (**E**:
[live-coop.md](../coop/live-coop-lockstep.md#13-the-synchronous-machinery)). Co-op
over Live runs campaign on that path (**Run**: live-coop.md, the status
at its head). The film stores that record, as Halo 3's film does.

| Part of the update | Holds | In the film |
|---|---|---|
| Head | the update number | not stored; the record's index is the update |
| Action block | a mask of player slots and each one's action, after pads, remote arrivals and phantom actions are resolved | stored, as columns ([input-film.md](../film/input-film.md#the-encoding)) |
| Player entries, the player-set change, the event list, the save flag | players whose properties change, a join or leave with its identifiers, queued simulation events, "save the game state on this tick" | stored, as the bytes that differ from the update before |
| Stamp | the tick count and the game's random word | the tick is checked, not stored; the random word is covered by the digest |

- **The recorder** reads the tick input (`TickInput`: the action block as its entries and mask, and the apply part as the body, `ApplyInput::encode`) at entry
  to `SIM_UPDATE_APPLY`
  (`actions.rs`, `capture`, `capture_body`), once
  for each application, and never writes the head or the stamp. A game
  tick that applies two updates, as a synchronous client catching up
  does, gives two records, each a film tick (`record.rs`,
  `Session::record_update`); the game tick's digest and events sit on the
  last of them. The chunk stores a body as the bytes that differ from the
  record before it, zeros for a chunk's first
  ([input-film.md](../film/input-film.md#layout)). The recorder requires each
  update's tick stamp (`capture_stamp`) to be the tick of the update
  before, the next, or an earlier one (a revert puts the clock back)
  (`stamp_follows`), and seals the game's film at the tick before an
  update that is further on: that update and every after it in the game
  are not kept.
- **The player** runs the film's game as a local game and writes the
  recorded action block and body over the ones the engine built, at the
  same hook (`actions.rs`, `apply`, `apply_body`). The engine's own apply
  then adds and removes players, applies property changes and events, and
  runs the tick. Each application takes the next film tick, so a game
  tick that applies the update twice covers two, and the digest that is
  checked is the one of the film tick the game tick ends on
  (`film_play.rs`, `tick_done`); a game tick with no application covers
  one film tick that must hold no action.
- **A film is recorded by a machine that simulates the whole game**: a
  local game, either side of a synchronous game, or the host of a
  distributed game. A client of a distributed game is sent state, not
  updates, so its machine records no film; its film is the host's
  ("Kinds of game").
- **Extension records.** A feature of ours that changes the simulation
  from outside the update writes its input into the film on the tick it
  applied it: the film file's extension blocks, tagged by feature
  ([film-format.md](../film/film-format.md#the-film-file)). A shared Forge
  session's welcome and edits are the first user (`FRGE`); Firefight's
  host log and a rules script reload have tags and are not wired. The
  recorder writes a game tick's records before its first film tick; the
  player hands them to their feature when the tick before ends, and the
  feature applies them in the game tick that follows
  (`theater/extension.rs`). The Forge monitor looks and poses are
  presentation, not outside input: they stay in the stats container, and
  the player hands them to `theater::forge_film` as each game tick ends
  (`film_play::Looks`), counted in game ticks because the container holds
  one tick for each game tick. A film whose stats container is not on
  this machine plays without them. A change with no record (an editor write, an
  agent API write) ends the film at the tick before it and keeps it to
  there (`Session::outside_change`). A film with records of a feature
  this build does not have does not open.

### Films that begin mid-game

A film begins at a start point when its first update is not the game's
first: a campaign mission resumed from a saved checkpoint, a player who
joined a running synchronous game, a recording started during a game. The
start point is the game-state arena and the extension records at the tick
before, compressed, with the arena hash
([input-film.md](../film/input-film.md#start-points); `theater/start_point.rs`,
`start_play.rs`). The player loads the map from the game options, loads
the arena, checks the hash and continues from the next update. Halo 3
does the same for a clip that starts mid-game.

A campaign revert inside a film needs none: the checkpoint it returns to
was saved by an earlier update of the same film, and playback saves and
reverts as the recording did.

### What a film does not hold

| Not in a film | Why it is not needed |
|---|---|
| The guest disk, the profile, saved games | the options carry the players by value; a resumed mission carries a start point |
| Menus, the lobby, boot | the film starts when the map is activated and ends when the game does |
| Controller reads, keyboard input | the update's actions are what the pads became |
| Network packets, Live service answers | remote players' actions are in the update |
| Guest RAM, device state | the player makes its own snapshots as it plays ("The session ring") |
| Poses, events, scores | the state track and the stats stream |

### Size

**Estimate** ([input-film.md](../film/input-film.md#size-step-by-step)): 2,700 to
7,700 bytes per player-minute of actions and 3,650 bytes a minute of
digests; the game start is a few kilobytes compressed, most of it the
variant and the player entries. A 10-minute game is about 0.12 MB for
one player and 0.5 MB for 16. The bytes of the update beyond the actions
are not measured. Halo 3 stores 45,000 to 63,000 bytes per player-minute
([notes/halo3-film.md](../film/notes/halo3-film.md)).


## Numbers

| Quantity | Value | Source |
|---|---|---|
| Tick rate | 30 Hz | [high-framerate.md](../../extensions/game/high-framerate.md) |
| State track size | not measured | the lane sets it against the Viewer's budgets |
| Game options block | one block, a few kilobytes compressed | **E**: [live-gamestate.md](../../retail/live-gamestate.md) |
| Game-state arena | 4,186,112 bytes | **Code**: `crates/platform/xapi/tests/checkpoints.rs` |
| Exact film bytes | about 0.12 MB (one player) to 0.5 MB (16) for 10 minutes | **Estimate**: [input-film.md](../film/input-film.md#size-step-by-step) |
| Ring entry | about 0.26 MB; one every 150 ticks; cap 256 MiB (`H2_THEATER_RING_MIB`) | **Estimate**, **Design** |
| Simulation cost | 14.12 ms a tick on the heaviest profiled case | [sim-budget.md](../sim-bench/sim-budget.md) |

### Determinism checks

| Check | When | On failure |
|---|---|---|
| Start hash | before the first update | the film does not start; the reason names it |
| Tick stamp | each update: the engine's tick count equals the record's index plus the film's first tick | playback stops at that tick |
| Gameplay digest, 16 bits in the film | every tick | playback stops with "film diverged at mm:ss" |
| Gameplay digest, 64 bits | the last digested tick of every chunk (256 ticks) | the same |
| Arena hash of a ring entry | after its load | the ring is dropped and turned off for the film |

## Interfaces

### Agent API

`crates/extensions/agent-proto/src/theater.rs`, documented in [agent-api.md](../../extensions/agent/agent-api-modes.md#theater-transport).

| Method | Parameters | Result |
|---|---|---|
| `theater.watch` | `{id \| path, tick?, seat?, camera?}` | queues the film in the running game; `{id, length_ticks, queued}`. The transport answers once the film's game has activated |
| `theater.state` | `{}` | `tick`, `length`, `paused`, `speed`, `speed_reached`, `seek` (`{target, from_tick, source: "forward" \| "ring" \| "start", requested?: "boot", remaining_ticks, restore_ms}` or null), `verified_through`, `divergence` (`{tick, kind}` or null), `camera_pose`, `hud`, `bar` |
| `theater.play`, `theater.pause`, `theater.speed`, `theater.step` | `{}`, `{}`, `{speed}`, `{ticks}` | transport state |
| `theater.seek` | `{tick, source?: "start"}` or `{cancel: true}` | transport state |
| `theater.end` | `{}` | queues the main menu; the film page opens when it loads |
| `theater.keyframes` | `{}` | `{ring: [tick], ring_bytes, ring_cap, off?}`; `off` says why the ring is off for the film |
| `theater.verify` | `{id \| path, from?, to?, ring?: true}` | plays the range unrendered in a second game process and returns `{ticks, digests_checked, arena_hashes_checked, first_divergence}` |
| `theater.start_point.capture`, `theater.start_point.load` | a path and a key | a start point of the running game, and its load with `matches` |
| `theater.camera`, `theater.hud`, `theater.screenshot`, `theater.clip.mark`, `theater.clip.export`, `theater.compat`, `theater.share`, `theater.open` | as agent-api.md lists | |

The state playback keeps these methods; `seek.source` gains a keyframe route when it lands.

### Live API

[live-api-theater-stats.md](../live-server/api/live-api-theater-stats.md#theater).

| Method and path | Token scope | Result |
|---|---|---|
| `POST /v1/films`, `PUT /v1/films/{film}?object=film\|stats&part=<n>` | `films.write` | Upload a film and its stats stream. At most 256 MiB a film and 1 GB an account. |
| `GET /v1/films/{film}` | by visibility | The listing row, with `compat` from the film's stamp. |
| `GET /v1/films/{film}/film` | by visibility | With a range, the stats stream's public ranges. Without one, the film, to a signed-in account. |
| `PUT /v1/films/{film}/visibility`, `DELETE /v1/films/{film}` | `films.write`, the uploader | |

A film of a Live game keeps its game id as its film id.

## Slices

| # | Slice | State |
|---|---|---|
| 1a | the game start in the film (`film::start::GameStart`) | built |
| 1b | play from the game start, in a game started from the options alone | built |
| 2 | the whole update: body as changes against the update before; the tick-stamp check | built |
| 3 | pacing in the game (`GAME_UPDATE_TICKS`) | built |
| 4 | the storage guard: guest writes go to a scratch the film drops | built |
| 5 | Watch in the running game; no second process | built |
| 6 | one film for each game; recovery to the last checkpoint | built |
| 7a | the machine film deleted from Theater and the film crate | built |
| 7b | the host and local call tape deleted from Theater and the stats container; a client film keeps its machine tape (block kind 6) | built |
| 8 | the session ring and the Forge monitors kept with each entry | built; its run, the after-restore step and the timeline's covered stretch are not made |
| 9 | the recorded look in first person (`coop_look::follow_film`) | built |
| 10 | films that begin mid-game: start points | built |
| 11 | extension records, the shared Forge session's edits first | built |
| 12 | host films and Live: upload, share, a participant's Watch | built; the run of a host film's arena hashes on a local playback is not made |
| 15 | start point capture and load by agent method (`start_point_agent.rs`) | built |
| T1 | the state track recorder: the `SPEC` chunk, keyframes and deltas, every effect and sound start with its seed | design, being built |
| T2 | state playback: the `FrameScene` from the track, the keyframe-then-forward seek, particles at 30 Hz | design, being built |
| T3 | first person of any player: a playback-only function | design, after S1 |

## Rules and limits

- A film starts when its map is activated. Nothing a session did before the game is in it.
- Theater plays only from the film: the state track and sim events. It never runs the simulation to draw a frame.
- The film holds no disk file, no profile, no controller read, no packet and no guest RAM.
- Both products share one game clock, one event model and keyframe-then-forward seeking.
- Theater input never reaches the game. The camera changes only the view and the private random stream.
- A film never writes the player's profile or saves.
- A jump while a jump is running replaces its target. The player never queues jumps. Reverse play is not offered; rewind is a jump back.
- A film from before the game start was recorded does not open.
- The exact-replay start point is the arena and extension state, at most 1 MiB stored, refused unless its hash matches. The ring holds game state only and is never written to disk.
- Clip export needs the user's own ffmpeg for MP4; PNG needs nothing.

## Evidence

- **E**: every tick of every game runs from the simulation update that `game_tick` builds; a synchronous client simulates from received updates alone ([live-coop.md](../coop/live-coop-lockstep.md#13-the-synchronous-machinery)).
- **E**: every game starts from one options block that holds the variant and the players by value ([level-boot.md](../../apps/app/level-boot.md#how-the-game-starts-its-first-map)).
- **Code**: the action block is captured and applied at `SIM_UPDATE_APPLY` for every slot in its mask (`theater/actions.rs`).
- **Code**: a running game queues new options and loads them at its next transition (`game_load.rs`, `agent::sim::calls::Call::QueueGame`, [test-maps.md](../../tools/scenario-edit/test-maps.md)).
- **Code**: the arena and extension records are captured from and loaded into a running game (`theater/start_point_state.rs`).
- **Code**: the film file holds action columns in chunks with a 16-bit digest a tick and reads a tick's actions in any order (`crates/live/film/src/file.rs`, `FilmActions`).
- **Code**: a world frame's draws use a private random stream (`render_rng.rs`).
- **Code**: the spectator track is a keyframe-and-delta chunk stream by game tick ([replay-fidelity-spectator.md](../web/replay-fidelity-spectator.md)).

## Not verified

- That the state track holds everything a frame draws: attachments, damage states, animation overlays and device travel are derived from the object record.
- That an effect's seed and inputs reproduce its particles at any display rate.
- The track's size per minute, and the recorder's cost on a tick.
- That first person of another seat can be built from the track alone.
- That a game started from the recorded options, in a session with another history and profile, has the arena the start hash names (the determinism test; a kind of game that fails begins at a start point).
- That writing the arena and running the engine's after-restore step restores a running game exactly (slice 8's run).
- That the facing in the action is enough for the recorded first-person view, zoom included.
- How the app bundle receives a URL while a game is running, on each host OS.

## Risks

1. **The track misses state a frame reads.** A frame draws something the track does not hold, so playback shows a gap. The determinism test and a render comparison against a recorded frame name it.
2. **Track size.** Every object every tick may be large. Deltas, quantisation and the Viewer's compression work ([replay-fidelity-spectator.md](../web/replay-fidelity-spectator.md#compression-decided-the-work-goes-here)) bound it.
3. **Cosmetics drift.** A change to the particle code changes the sparks of an old film. Accepted; objects and events stay exact.
4. **A client's film is what the client saw.** It carries the client's replicated state, prediction included; the host's film is authoritative.
5. **The simulation contract churns during the sim rewrite.** It gates the determinism test only; Theater does not wait on it.
6. **A `h2recomp://` link is input from the web.** The parser, the server match and the press-to-play rule are the whole defence, and each has a test.

## Related

- [theater.md](theater.md): the library, controls, bar and pause menu
- [theater-design-recording-playback.md](theater-design-recording-playback.md): recording steps, the built watch path, sharing and the library
- [film-format.md](../film/film-format.md): the film file, the stats container, recording every game
- [input-film.md](../film/input-film.md): the tick chunk's encoding, sizes and memory, start points
- [notes/halo3-film.md](../film/notes/halo3-film.md): the Halo 3 reference; [theater-research.md](theater-research.md): the retail engine facts
- [live-coop.md](../coop/live-coop.md), [level-boot.md](../../apps/app/level-boot.md), [checkpoints.md](../../runtime/checkpoints.md)
- [agent-api.md](../../extensions/agent/agent-api-modes.md#theater-transport), [live-api.md](../live-server/api/live-api-theater-stats.md#theater)
- [web-viewer.md](../web/web-viewer.md): the Viewer
