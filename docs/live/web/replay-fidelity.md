# Replay fidelity: the Viewer's track

Status: Partly built. The game clock, the chunked recording, H2AR archives and the Viewer's interpolation are built. The spectator track carries velocity, fire ticks, body and shield, seats, animation projectiles and powerups, with players at 30 Hz, and chunks are coded as codec 2. The campaign size target and the browser's decode target are open.

The Viewer replays the spectator track in the browser: 3D and the 2D map, a scrubber, kill marks and a killcam. The track records what the game looked like at low fidelity, so it plays anywhere. Current recordings use game ticks and independent chunks of up to 150 samples; after archive publication the Viewer seeks into independently decodable H2AR segments. Older one-frame-per-second recordings still read, and the measurements below preserve the baseline that motivated the track. [Capture and packed formats](../live-telemetry/live-telemetry-packed.md#packed-frames)

Theater, in the game, replays the film itself ([theater.md](../theater-state/theater.md)). The two share a clock, an event model and keyframe-then-forward seeking; see [Viewer and Theater](#viewer-and-theater).

## The game clock (built)

The campaign flicker had one cause. A checkpoint revert or a mission
restart continues the same game ([live-telemetry.md](../live-telemetry/live-telemetry.md),
"Campaign"), but it winds the engine's tick back. Frames and events carried
the engine's tick, so a game that reverted had two or more runs over the
same ticks.

The viewer sorted all frames by tick, so the runs interleaved
and a player jumped between them about once a second.

The recordings show it. In `05a_deltaapproach` game `05f93f55…` the ticks go
2, 48 … 230, then 22, 50, then 6, 24 … 958: three runs. Game `3f23bbf0…`
rewinds from 3114 to 12 and from 1342 to 4.

It wasn't a (0, 0, 0) read:
none of the sampled campaign frames have a player at the origin.

Fixed at both ends:

- **Capture** (`live-telemetry/src/session.rs`). After a revert, the
  match adds an even offset to the engine's tick, so the first tick sent
  comes after the last one. Frames, kills, scores and the end all use it.
  Frames stay on even ticks.
- **The origin.** A player whose unit couldn't be read, and who had no
  body or last place (a multiplayer pregame
  player, or a stale unit datum during a load) is left out, not sent at
  (0, 0, 0). A living player whose unit is unreadable for one tick stays where
  that same unit was last seen.
- **Viewer** (`web/src/state/replay.ts`, `GameClock`). Old recordings
  still rewind. The timeline reads frames and events in log order, and
  starts each run just after the one before. Given the events' own
  `GameFrame`s it places every event exactly, and a kill logged before its
  run's first recorded frame starts that run itself. The legacy replay reader fetches
  those frames from `/frames`, so events are placed into the
  frames' runs by their order and ticks (`GameClock.place`), which is
  exact except for an event in the second before a run's first frame. `ReplayTimeline.cuts`
  lists where the runs begin. Players at exactly the origin facing +x (the
  old placeholder) are dropped from recorded and live frames.

The tests are `a_campaign_revert_does_not_wind_the_games_ticks_back` and
`a_player_with_no_known_place_is_left_out_not_sent_at_the_origin` in
session.rs, and "a recording whose ticks run backwards" in
`web/test/replay.test.ts`. Each failed before its fix.

**The rule:** within a game, the *game tick* only goes up. It
is the engine's tick plus the offset for the run it's in. Every later
proposal on this page uses it.

## Current recording and playback

The game sends a frame on even ticks (15 Hz at the retail 30 Hz tick rate).
Each frame also carries where its players on foot were on the odd tick
before it, so players play back at 30 Hz.
[Rate](../live-telemetry/live-telemetry-frames.md#rate-frames-at-15-hz-players-at-30-hz)

New captures keep the samples admitted by the game and server throttle
in chunks. Shots, actions and hits carry timing offsets where available.

Device travel is tracked separately from world poses. A delta omits quiet
devices and a complete machine-aware key seeds their last known travel.

The live wire uses packed version 9 when negotiated. The recorder writes
H2CK chunks of [codec 2](../live-telemetry/live-telemetry-packed.md#runs),
version 9 with one range stream a key. Chunks of codecs 0 and 1 still play,
and the archive reader accepts sources with a mix of codecs and versions.

The same decoded
frames go into H2AR for finished games. A segment's index can seed device
travel at its start even if the first frame is sparse. The viewer holds
known travel between updates and starts fresh across cuts and rewinds.
[Live wire and archive handoff](../live-telemetry/live-telemetry-packed.md#packed-frames) ·
[Archive API](../live-server/api/live-api-details.md#finished-replay-archives)

## The original 1 Hz recording

The first recording sampled game state at 1 Hz. Its stage rates, fields,
sizes and the other findings that motivated the chunked recording are
measured in [the original 1 Hz recording note](notes/2026-11-18-replay-original-1hz.md).

## What the 1 Hz recording looked like

With one sample a second, at uneven times:

- Paths cut corners. A strafe or a circle around a pillar becomes a
  straight line between two points a second apart. Exponential smoothing
  (`smoothPlayers`, rate 18/s) adds a lag on top.
- Short events vanish or move. A jump that takes 0.7 s can fall between
  two samples. Shots, actions and hits are summed over the second and
  drawn at the recorded frame's tick, so a burst shows up as much as a
  second late. A kill is on its own tick, but the victim's last position
  is up to a second older.
- Animation is guesswork. Walk or run comes from speed averaged over a
  second, airborne from a stance that can miss the whole jump, aim from
  one sample.
- Vehicles bank and turn between two orientations a second apart.

No viewer polish fixes this. The track has to get denser first.

## Proposal: the spectator track

Moved to [Replay fidelity: the spectator track](replay-fidelity-spectator.md#proposal-the-spectator-track).

### Principles

### What a sample carries

### Rates

### Recording: chunks in the blob store

### Budget per minute of game

### Compression (decided: the work goes here)

### Chunk container, index and reads

### Interpolation and extrapolation in the viewer

## Animation state (found, static reading)

Every object has an animation manager inside its own data, and the frames
read its first channel. Addresses are guest virtual addresses in the
retail XBE, read with `h2 disasm`; no game was run. The reader is
`memory::animation`, and its fixture test is `unit_motion_fields`.

| what | where | evidence |
|---|---|---|
| manager | `object + i16 [object +0x12a]`, -1 none | `object_new` (`0x000b7b40`) builds it there (`0x000b80e0` into the constructor `0x001cafc0`) and gives it the model's graph (`0x001cb0d0`). The custom animation start (`0x001101e0`, reached from `custom_animation_relative` `0x002a3600` through `0x0011b520`) checks the offset against -1 and works on `object + offset`. 113 instructions read it sign-extended. |
| channels | manager `+0x00`, `+0x20`, `+0x40`, `0x20` bytes each | The constructor sets up three alike. The animation start (`0x001ccae0` into `0x001cb410`) passes the manager's own address to the channel set (`0x001c6470`), so the first channel is the one playing; the other two blend out the animations before it. |
| graph | manager `+0x68`, `jmad` datum | `0x001ccae0` and `0x001cb410` refuse a manager whose `+0x68` is -1 and hand it to the channel. |
| channel graph | channel `+0x00`, `jmad` datum | Written by `0x001c6470`; `0x001c6c80` and `0x001ccb40` refuse -1 and index the tag instances (`[0x004e3b44]`, stride `0x10`, data at `+8`) with it. |
| animation | channel `+0x04`: `i16` graph (-1 the channel's own, else a position in its inheritance list), `i16` index (-1 none) | `0x001c6470` refuses a reference whose high half is -1. `0x001daea0` resolves it (docs/retail/engine-map/README.md, "Animation graphs"). |
| frame | channel `+0x1c`, `f32` | The frame setter `0x001c6560` clamps it to 0..frame count - 1, stores it, and advances it by the tick length times the rate at `+0x18` (1 by default). |

Animations are named on the host from the loaded map's file, as tag names
are: `TagNames` keeps each `jmad`'s animation names (string IDs through
the map's string table) and its inheritance list. The guest is read for
the datum, reference and frame only, at no cost beyond four reads per
unit. Frames carry the result as `anim: {name, frame}`, for example
`{"name": "combat:rifle:any:move_front", "frame": 12.5}` (packed version
4: the name as an interned string, the frame in 1/16).

The viewer's clips
come from the same names (docs/live/live-server/art/live-art.md), so it can play the
game's own animation at the game's own frame instead of guessing from
stance and speed.

Not yet established: what channels 2 and 3 hold during a blend, and how
the unit-level overlay block at `object + i16 [object +0x33e]` (aim and
look overlays, read by `0x0010e530`) is laid out. The first channel alone
gives the base pose. Validate on one game: a standing player should read
an `idle` animation whose frame loops, and a running one a `move_*` one.

## Why bodies floated, and the Viewer (built)

Players and AI hovered above the floor, slid, and floated in mid-air in
and around vehicles. Five causes, each fixed where it starts:

1. **Straight lines between sparse samples.** Recorded frames are about a
   second apart, and the sampler drew a straight line between them. A
   runner over a crest went through the air above it; one going down
   stairs or into a dip hung over it. On a synthetic hill (the fixture in
   `web/test/live-motion.test.ts`) the line is more than 0.15 units off
   the ground. Now, when both samples carry `vel`, the path between them
   is a cubic Hermite curve that leaves and arrives at the game's
   velocities (`frames.ts`, `hermite`; gaps up to 2 s; longer ones, and
   older senders without `vel`, stay straight).
2. **Easing on top.** `smoothPlayers` eased every sample towards the last
   shown place (18/s), so a body walking downhill trailed above its slope.
   A sample with a velocity is already on the game's path: it is taken
   as it is (aim still eased). Older samples keep the easing.
3. **No floor.** Even a good curve between two ground points isn't the
   ground. A biped the game has on its feet (stance `stand` or `crouch`,
   alive, not riding) is put on the level's surface under it when
   there is one between 0.6 below and 0.35 above where the samples have it
   (`viewer/ground.ts`). The probe is a downward ray on the level glb,
   machines left out, once per biped per 0.08 units moved, at most 16 an
   update, the surface's plane used in between. In the air, dead or
   riding, a body stays exactly where the frames put it. On the fixture
   hill the feet are within 0.02 of the ground at every sample.
4. **The model's own origin.** The extractor stands each biped on its
   lowest vertex, but the game draws a model at its origin, which is what
   the frames' position is. Extractor 22 writes how far it lifted the
   model (`asset.extras.lift`) and the viewer lowers the model by as much
   (`prepareBiped`), so the feet are where the game's are, not on top of
   the lowest vertex. Art before 22 has no `lift` and draws as before.
5. **Riders drawn at the vehicle's origin.** A rider's position is the
   vehicle's (the telemetry replaces it), and the viewer hid riders
   behind the vehicle. A rider is drawn at the vehicle model's
   `seat_` node for their seat, turned with the vehicle, in the seat's
   pose (below). The node comes from the seat table (`seats` in the art's
   models table, extractor 22, by the frame's `seat` index), else from the
   animation mode's role (`warthog_d` driver, `_g` gunner, `_p` passenger,
   `scorpion_p_lf` the left-front passenger), else (older senders) a
   mounted turret's rider is its gunner and a vehicle's first rider its
   driver. With no node or no seat pose in the glb (art before 22, a
   Phantom with no seat markers) the rider stays hidden, as before.

**The game's animation.** A frame's `anim` (version 4) names the
animation the game plays, `mode:class:type:action`. The viewer maps it to
the glb's clips (`anim.ts`, `gameAnim`): `idle`, `walk`, `run`, the
strafing and backing-up states `run_left`/`run_right`/`run_back` and
`walk_*`, `crouch` and `crouch_run`/`crouch_left`/`crouch_right`/
`crouch_back`, `airborne`, `land`, `land_hard`, `grenade`, `melee`,
`reload`, `fire`, `switch`, `die`, `dead`, and for a rider `seat_<mode>`.
It plays that clip **at the game's frame**: the clip time is
`frame / 30` (a frame a tick), wrapped for loops and held at the end
otherwise, and the clip doesn't run on by itself, so it keeps the game's
pace and stops with the replay (`BipedAnimator.setLoopAt`).

Between
samples the frame is interpolated when one animation runs on at about the
game's pace, else carried on from the nearer sample a frame a tick
(`blendAnim`). A strafe or a backward run plays its own clip with the
legs facing the aim; art before extractor 22 falls back to `run`/`walk`
with the legs turned to the movement as before. Without `anim` (older
senders, or a name with no clip state) the stance-and-speed guess stays.

Speed and leg heading come from `vel` when the frames have it.

**Shots on their tick.** A frame with a `fire` mask has its shots drawn
as the clock passes each one's tick (`fireTicks`, `ShotQueue`), the fire
clip with them, instead of the whole frame's count at the frame's tick.
Older frames keep the count.

What the viewer doesn't use yet: `body`/`shield`, `actions_ago` and hits'
`ago`, and live extrapolation past the newest frame.

## Viewer and Theater

| | Viewer | Theater |
|---|---|---|
| Where | the browser | the game |
| Reads | the spectator track: sampled state, by game tick | the film's state track: every object every tick, as `SPEC` keyframes and deltas |
| Drawn by | the web level renderer | the native renderer |
| Fidelity | low: players at 30 Hz, other objects less often, effects derived | full: every object's transform, kind, tag, parent and animation channels, sim events, every effect and sound start with its seed |
| Runs a simulation | no | no |

The spectator track is the low-fidelity form of the state track ([theater-design.md](../theater-state/theater-design.md#the-state-track), design, being built). Theater plays recorded state and sim events and never re-runs the simulation. Exact input replay (`NETR`, `RAND`, `HASH`) stays as a determinism test only.

What the two products share:

| shared | how |
|---|---|
| **The game clock** | One clock per game: the engine tick plus a per-run offset, cut at each revert, with the cut's engine tick recorded. Both products key their streams by it, so a Viewer replay and a Theater film of one game land on the same moment. |
| **The event model** | `PlayerKilled`, `ScoreChanged`, `GameEnded`, plus the cut, on the game clock. Theater uses them as the timeline's marks and bookmarks; the Viewer uses them for the scrubber and the killcam. |
| **Keyframe, then forward** | The state track and the spectator `FrameChunk` both mean "keyframe, then forward". Seeking is the nearest keyframe at or before the target, then decode forward, in both. |
| **The readers** | The telemetry memory readers (`memory.rs`) are the roster and match-facts source for both. |
| **The transport** | The Viewer's scrubber, cuts, kill marks and speeds, and its camera ideas (follow, first person from aim, killcam), are the model for Theater's bar. |

The Viewer's free camera looks at reconstructed models in the web level renderer; Theater's looks at the native renderer's scene.

## The viewer: what "the best representation" needs

In order of what it would change for someone watching. Items 1–3 need the
denser track; the rest don't.

1. **Motion you can trust.** 30 Hz players with Hermite interpolation and
   no smoothing lag. Animations driven by the real animation state, and
   jumps and lands on their real ticks.
2. **Firing as it happened.** Each shot at its tick with the right
   tracer, slow projectiles flying their real path, grenades arcing, hits
   flashing on the victim when they land, and a health/shield bar over
   each player.
3. **Vehicles that drive.** Orientation at 15–30 Hz, players sitting in
   their seat (driver, gunner, passenger), turrets aiming from their own
   `aim`.
4. **A first-person camera.** Through the followed player's eyes, from
   their aim (pitch included, already captured), with their weapon. Halo
   is a first-person game, and an orbit or chase view doesn't show what
   the player saw.
5. **A killcam and a director.** "Watch kill": jump to 5 s before, from
   the killer's view, at 0.5×. An auto camera that cuts to whoever is
   fighting (hits and kills in the last seconds), for watching without
   steering.
6. **A timeline that tells the story.** Marks for kills, deaths, the
   followed player's deaths, multi-kills, zone (BSP) changes and revert
   cuts (`ReplayTimeline.cuts`, shown as a seam). Hovering shows a
   preview. Frame-step keys (`,` `.`), J/K/L, 0.25×, and jump to the next
   or previous event.
7. **Load once, play at once.** Stop fetching every frame twice (read the
   chunk track, or for old games one of `/frames` or the `GameFrame`
   events, not both). Start playing when the first chunk arrives, and fetch
   the rest around the playhead.
8. **The 2D map as an analyst's view.** Trails (the last 5 s of each
   path), kill lines from killer to victim, a heat map of time spent,
   sightlines from aim.
9. **Say what's missing.** When a game has only 1 Hz data, say "low
   detail recording" in the corner. A debug toggle that draws the raw
   samples as dots shows how much of the motion is interpolated.

## Decisions

- **Retention:** keep every game at full detail. Put the effort into
  compression ([Compression](replay-fidelity-spectator.md#compression-decided-the-work-goes-here)),
  with byte and decode-time targets proved by benches.
- **Legacy `/frames`:** the viewer uses chunks or H2AR for newer recordings.
  The legacy endpoint serves older games in packed or JSON form.
- **Chunk visibility:** chunks are read through the API with the same
  check as `/frames` (friends-only co-op games stay private), never from a
  public bucket URL.
- **Animation state:** find the reader, as research beside step 3.
