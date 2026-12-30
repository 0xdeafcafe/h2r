# Agent API: audio, HaloScript, input and snapshots

Status: Built. Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.

## `audio`: voice routing

`h2 agent audio.listeners` takes no parameters. At a game boundary it reads
the guest's active world-sound listeners. Each row in `listeners` reports
the local `user` index, its salted `player_datum` (null for an unmapped
slot), whether the mapped player is a `phantom` (null without a resolved
player), and the listener's world-space `position` as `[x, y, z]`.
With one human and a roster of Clankers, only the human's slot
appears. Splitscreen reports each active human slot. The method returns
`UNAVAILABLE` if the game listener state is uninitialized or unreadable.

`h2 agent audio.voices` takes no parameters and is registered with
DirectSound (`crates/extensions/game-core/src/dsound_glue.rs`). The result has
`distance_reverb` (host enhancement enabled), `reverb_active` (audible
environment configured), `objects` and `voices`. `objects` has one entry
per spatial-object slot, the mix-in `id` on it or null; it is empty on a
stereo output ([audio.md](../../platform/audio/spatial-output.md)). Each playing buffer, queued
unpaused stream and playing mix-in has a mixer `id`, `kind`, `volume_mb`
and `distance_units` (listener-relative world units, null for an
unpositioned voice). `sends_to` lists the ids of the playing mix-ins the
voice's bins reach: a Halo stream in a submix names its emitter there. A
submix's `input_bin` is a host bin (`0x100` and up), which only its own
streams carry. The guest sees bin `0x1f` in their place
([dsound.md](../../platform/dsound/dsound.md#positioned-sound)).

A voice the sound table feeds (a one-shot's buffer, a loop's track stream,
a codec (WMA) one-shot's stream, or a one-shot a stream plays because its
clip decoded late) lists `sounds`: each table sound it plays, with its
`handle`, `tag` datum, `name` (the tag's path in the loaded map, null when
the map does not name it), the `range` and `permutation` the table drew,
`plays` (`buffer`, `stream`), `output` (`main`, `both` or `side`: the speaker the sound plays on; [playstation-audio.md](../../platform/audio/playstation-audio.md#table-sounds-class-and-owner)), `silent` and, for a loop's sound, its `loop`
handle and `track` index (both null for a one-shot). `silent` is null for
a sound the feed plays at its level, else why its voice sits at -10000 mB:
`"no level"` (the frame gave no channel gain: the sound system is off, or
a level read faulted, `sound.refused_unreadable`), `"no listener"` (a
world sound nobody hears) or `"faded"` (a stop's fade ran out). Any other
voice has an empty list. Two streams for one `loop` with different
`track` values are a loop's two tracks; two loops of one `tag` are a
restart that left the old sounds playing out. `pending_sounds` lists the
table sounds whose ADPCM clip is still decoding (`plays: "waiting"`),
which have no voice yet; the next frame after the decode starts them
([sound-instances.md](../../engine/sim-sound/sound-instances.md#mixer-feed)).

`starts` follows a sound from its request to the mixer, counted since the
process started (`sim_bridge::sim_sound::entries::start_path`): `requested`
(starts that reached the start path `0x21d110`), `refused` by step
(`sound_off`, the gate's `gate_off`, `gate_skipped`, `gate_no_listener` and
`gate_inaudible`, the `rule` and `promotion`, then the bridge's
`unreadable`, `unknown_tag`, `unknown_owner`, `no_level` and `choose`),
the admission's `admitted`, `rejected_silent` (under the -64 dB floor) and
`rejected_full`, the admissions with `no_length` or `zero_length` (both
end on their first step), the sounds `playing` in the table now, `ended`
by reason (`played_out`, `owner_gone`, `faded`, `cleared`, `superseded`),
`loops` (`live`, `0x21a250`'s `calls` and `started`, `freed_stale` by
`0x21b0e0` because no owner reached them, `deleted` by a dispose), the
`service_events` handed to the host, `host_connected` (false: boot gave
the table no mixer, so nothing it plays is heard), and `host`, the mixer
feed's `feed.*` counters without the prefix (`started`, `culled`,
`clip_pending_dropped`, `clip_refused`, `clip_failed`, ...). Sounds
`admitted` with `playing` at 0 are read from `ended`: the reason that
climbs with `admitted` is the end that empties the table. Retail drops a refused
start with no trace; these are the `sound.start.*` and `sound.*` counters
of `sim.ledger`
([sound-instances.md](../../engine/sim-sound/sound-instances.md#counters)).
A script's sound that `hs.calls` lists but no voice plays shows here as
the step whose count climbs with it. Each `recent_ends` entry (the last 48
finishes) has its `tag` datum, `name`, `owner` kind, `object`, `reason`,
`tick`, `ran` and `length`.

### `audio.requests`

`h2 agent audio.requests` takes `since_tick` (only requests on that sound
tick or later) and `max` (the newest `max` of them), both optional. It lists
the sound start requests the start path saw, oldest first, from a ring of
the last 256 (`kept`, `capacity`). Each has `tick`, `tag` (datum), `name`
(the tag's path in the loaded map, from `sim_bridge::tag_names`, which every
game start and snapshot load fills from the map's served bytes, a store
level's image included; null when the map names none), `owner` kind
(`none`, `unit`, `script_line`, `loop`, `start`, `started`, or `unknown` and
`unreadable` for a record the table could not classify), `object` (null
without one) and `outcome`: `admitted`, or the step that refused it, named
as `starts.refused` in `audio.voices` (`sound_off`, `gate_off`,
`gate_skipped`, `gate_no_listener`, `gate_inaudible`, `rule`, `promotion`,
`unreadable`, `unknown_tag`, `unknown_owner`, `no_level`, `choose`) or by
the admission (`rejected_silent`, `rejected_full`). Each request is noted
where the `starts` counter for its outcome rises
(`sim_bridge::sim_sound::entries::start_layer::gate_and_admit`), so it
answers which sound a run asked for and what happened to it; `admitted`
means the table took it, and `audio.voices` shows whether a voice plays it.

`spatial` is null for a 2D voice. For a positioned one it gives the
DirectSound 3D terms the mixer applies against the listener:
`position` as the game set it, `relative` to the listener, `min_distance`
and `max_distance` (null when not finite), `rolloff` (listener times
source), `distance_gain` and `cone_gain` (linear), their product `gain`,
`pan` (left and right gains), `front` (the front crosstalk share) and
`pitch` (the Doppler ratio). `applied_gain` is `direct_gain` times that
`gain`: the level the voice's direct path leaves with, before bin volumes
and pan. Halo's submixes have `FLT_MAX` distances and rolloff 0, so their
`distance_gain` is 1. The game's distance attenuation is the gain on the
stream's bin into the submix, so one emitter's level at a distance is that
bin `gain` times the submix's `applied_gain`.

`direct_gain` and `room_gain` are linear low-frequency gains including
voice volume and headroom. `direct_hf_db` and `room_hf_db` give the
additional loss at `reference_hz`. Each ordered entry in `bins` has its
raw `bin`, `volume_mb` and its linear `gain` including that pair's volume
and path gain. These are routing settings before spatial panning, master
gain and the reverb return. A disabled environment or unconnected bus can
have a configured send gain and deliver silence. Plain stereo routing has
`bins: null`.

### `audio.loops`

`h2 agent audio.loops` takes no parameters. It reports the sound table's
looping sounds (`Sounds::loops`) and the host's playout health.
Each row in `loops` gives the salted `loop_datum`, `tag_datum`, resolved
`tag_name` when the map names the tag, zero-based `track`, `segment`,
`sound_instance` and `sound_datum`. `segment` is `in`, `loop`, `out`, `alt`,
`alt_in`, `alt_transition_out`, `alt_out` or `unknown`. Overlapping instances
of a track get separate rows. `pitch_range`, `permutation` and `chunk` come
from the sound's selection in the table. The table can select the next
segment while PCM from its predecessor is still queued.

`transitions` keeps the last 64 changes in starts, stops, segments and
permutation selection, sampled after the sound frame service. A null
`from` denotes a start and a null `to` denotes a stop. The stamp includes
the retail `tick` when available, the guest `present` counter,
`logical_100ns` and `elapsed_us`. The last field uses a monotonic wall clock
from audio-output creation. History starts over with a new map or a
rewound guest clock. `records_transitions` says whether the observer runs.

In the main menu, `menu` gives `ui_ms`, `idle_ms`, the music gate and
requested and applied music state, the attract timeout, the music stop
threshold from the current map, and whether a movie is active.
`menu_changes` keeps the last 64 changes in the gate, music state, movie
state or timer reset. The threshold applies on the screens eligible for
the attract movie. See [the attract timer](../../platform/bink-hle/bink-hle.md#attract-timer).

`output` reports cumulative sink underruns and silent frames, playout
starves, dropped frames and mixer stream starves. Their last-change times
use the same `elapsed_us` clock as the transitions. The output thread
samples the sink counters as it services the device. Stream starves are
counted when a dry stream receives data again. Optional WMA counters show
codec restarts, errors and dropped partials. The playout fill and target
give the approximate delay between the mixer and the device.

`output.timing` splits the output thread's host calls into
`lock_wait_us` (waiting for the guest memory, DirectSound and arena
locks), `prepare_us` (holding them) and `completion_us` (after release:
event delivery and callbacks). Each is `{count, p50, p95, max}` in
microseconds over the last 1024 calls, about 5 s; reading does not reset
it. Only the `dsound-output` thread's calls are timed
([dsound.md](../../platform/dsound/dsound.md#output-thread-timing)).

Sample the main menu before and after an audible change. Compare present
numbers in `transitions` and `menu_changes` with the output counters and
their last-change times to identify the selection change, idle-triggered
restart or gap at the device.

### `audio.meter`

The level of the host mixer's output bus: the stereo samples
DirectSound's output renders, before the device, so a run with no audio
device meters the same samples
([audio.md](../../platform/audio/audio.md#metering-the-mixer)). A game method in
`crates/extensions/game/src/mixer_meter.rs`; types in
`crates/extensions/agent-proto/src/audio.rs`.

```sh
h2 agent audio.meter '{"window_ms": 1000}'
h2 agent audio.meter '{"play": "pogo/spring"}'
```

| Params | Result |
|---|---|
| `{window_ms?}`: 50 to 5000, default 1000 | `{window_ms, frames, rate, channels, peak_dbfs, rms_dbfs, lufs, max_momentary_lufs, clipped}` |
| `{play}`: a host clip | the same, with `play: {clip, duration_ms}` |

- **A window.** Meters the latest `window_ms` of output. The capture
  starts with the first request and keeps 10 seconds, so the first call
  answers once that much has been rendered.
- **`play`.** Starts a host clip in the mixer as the game plays it:
  `pogo/compress`, `pogo/spring`, `pogo/settle` or `announcer/<medal id>`
  (an unknown name's error lists them). It answers when the clip has
  played, metering from the call to its end plus 20 ms, with anything
  else the game played meanwhile. `window_ms` is that span. The clip is
  removed from the mixer when the method answers or times out.
- **Levels.** Peak and RMS in dBFS, integrated loudness and the loudest
  400 ms block in LUFS (ITU-R BS.1770-4, the meter Studio's
  `sound.measure` uses), each to 0.1 dB; silence reads -120. `clipped`
  counts samples at or past full scale.
- **Errors.** A clock-only run (a light host or sim) renders no samples:
  `UNAVAILABLE`. So is a clip still a Git LFS pointer, or one over
  5 seconds. Bad params and unknown clips are `INVALID_PARAMS`. Audio
  time is logical, so a paused game does not answer until it runs.

### `audio.pcm`

Read the stereo game mix before the device queue, including host clips.
Claim control first. The output can include other players' voices.
This uses the same ten-second buffer as [audio.meter](#audiometer).

Send `{}` to arm capture and get the current frame cursor. Send
`{"from":0}` with the returned `next` value in place of 0 to read up to
4096 frames.

Each response contains `{rate, channels, from, next, end,
samples}`. The signed 16-bit samples alternate left and right from frame
`from` up to but excluding `next`. The sample rate is in Hz.

Read again from `next` while it is below `end`. Each reader keeps its own
cursor. Reads return immediately, even on pause. For stepped video, use
[logical audio time](../../runtime/switches.md) and read between steps.

An expired or future cursor returns `INVALID_PARAMS` with the retained
range. Clock-only games return `UNAVAILABLE`.

### `audio.play`

Starts a sound tag at a player's unit, so a sound can be heard and read
back (`audio.voices`, `audio.meter`) without the game having a reason to
play it. A game method of the sim provider
(`crates/extensions/agent/src/sim/mod.rs`, `Sim::audio_play`; types in
`crates/extensions/agent-proto/src/sim/mod.rs`).

```sh
h2 agent audio.play '{"sound": "sound\\pogo\\spring"}'
```

| Params | Result |
|---|---|
| `{sound, player?}`: a `snd!` tag by datum or name (as `edit.tags` lists them); `player.<n>` or `sim.<n>`, default `player.0` | `{player, sound: {tag, group, name}, instance}` |
| `{sound, pos: [x, y, z]}`: at a point of the world, so it is as loud as it is from there | `{pos, sound, instance}` |

- **The call.** The game's own `sound_start_at_marker`
  (`SOUND_START_AT_MARKER`, `0x1891d0`) with the unit's head marker, the
  call a dialogue line starts with, made at the start of the next tick
  like `sim.give` ([`sim`](agent-api-sim.md#sim-simulated-players-and-direct-state)).
  Presentation only: nothing is filed, sent or recorded, so a co-op
  session may ask. `instance` is the sound instance the game made.
- **At a point.** `sound_start_at_point` (`SOUND_START_AT_POINT`,
  `0x1895f0`), the call a breaking pane makes and the rules' `sound_at`
  ([rules](../../formats/rules/rules-world-api.md#audio)). The game starts
  none for a point too far from every player to hear.
- **Errors.** A tag that is not a `snd!` or is not found is
  `INVALID_PARAMS`; a player with no unit is `GONE`; a sound the game
  starts no instance for (a tag with no permutation, or a full sound
  table) is `UNAVAILABLE` with the game's reason. Audio time is logical,
  so a paused game answers when it runs.

### `effect.play`

Starts an effect tag (`effe`) at a point of the world, so a changed effect
can be seen without waiting for the level to fire it. A game method of the
sim provider (`Sim::effect_play`; the call is
`crates/extensions/agent/src/sim/calls/effect_at.rs`).

```sh
h2 agent effect.play '{"effect": "effects\\bang", "at": [80, -110, 1]}'
```

| Params | Result |
|---|---|
| `{effect, at: [x, y, z], forward?}`: an `effe` tag by datum or name (as `edit.tags` lists them), the point, and where it points (default straight up) | `{effect: {tag, group, name}, at, forward}` |

- **The call.** The six locations of `0x1763a0` and the spawn `0x175fa0`
  from a descriptor, as a projectile's burst makes its own, at the start
  of the next tick like `sim.give`. The game answers nothing that names the
  effect: read [`world.effect_systems`](agent-api-world.md#worldeffect_systems)
  for its `tag_name` on the ticks after, or `audio.requests` for its sound.
- **Host only.** An effect can make an object or do damage, so it is
  refused where `sim.spawn` is.
- **Errors.** A tag that is not an `effe` or is not found, a point that is
  not finite and a `forward` of no length are `INVALID_PARAMS`.
- It plays the effect once. It has no loop and no stop.

### `world.object.animate`

Plays a named animation of an object's own graph, so an animation can be
seen on the object without a gameplay reason to start it. A game method
of the sim provider (`crates/extensions/agent/src/sim/mod.rs`,
`Sim::object_animate`; the write in `crates/extensions/agent/src/probe/animation.rs`,
`start`; types in `crates/extensions/agent-proto/src/sim/mod.rs`).

```sh
h2 agent world.object.animate '{"id": "scenery.12340000", "animation": "idle"}'
```

| Params | Result |
|---|---|
| `{id, animation}`: an object id as `world.object` spells it, or the bare `0x` handle `sim.objects` gives (not a player); the animation's name in the graph the object's manager holds | `{object, graph, animation, index, frames, frame, session}` |

- **The call.** The name becomes a string ID of the loaded map; the
  graph's animation block (`jmad` `+0x2c`) is searched for it, and the
  object's first channel (the manager's own `+0x0`) is pointed at the
  entry: the animation word at `+4` (graph -1, the channel's own, and the
  index), the frame at `+0x1c` set to 0 and the rate at `+0x18` to 1.
  It is made at the start of the next tick, like `sim.give`
  ([`sim`](agent-api-sim.md#sim-simulated-players-and-direct-state)). The animation is
  the graph's own: an inherited one is not found.
- **Host only.** An object's pose is simulation state, so a co-op
  (synchronous) session refuses it as `sim.spawn` is refused.
- **Errors.** A bad or player id, the handle of a player's own body or of a
  held item, or a name the map has no string ID for, is `INVALID_PARAMS`;
  an id that no longer names the object is `GONE`; a
  graph with no such animation is `INVALID_PARAMS`; an object with no
  animation manager or no loaded graph is `UNAVAILABLE`.
- **Not yet confirmed in a running game.** The channel's fields are the
  ones the engine's channel set and frame setter read and write
  (`live-telemetry` `layout`), but a biped's own animation state restarts
  its channel as its names change, so the method is for scenery, machines,
  crates, creatures and vehicles; the answer's `frame` and a later
  `anim`/`world.object` read are how a run checks it plays.

### `recording.play`

Plays one of the loaded scenario's recorded animations on a player's
unit, as the script call `recording_play` does: the unit's control
follows the recording's stream. The editor's Recordings section calls it
([rich-editors.md](../../apps/studio/rich-editors.md), "Recordings"). A game
method of the sim provider (`crates/extensions/agent/src/sim/mod.rs`,
`Sim::recording_play`, the block read in `sim/recording.rs`; types in
`crates/extensions/agent-proto/src/sim/mod.rs`).

```sh
h2 agent recording.play '{"recording": "arrive", "mode": "hover"}'
```

| Params | Result |
|---|---|
| `{recording, player?, mode?}`: a name in the scenario's recorded animations (without case); `player.<n>` or `sim.<n>`, default `player.0`; `play` (default), `delete` or `hover` | `{player, recording, index, unit}` |

- **The call.** The recording player (`0x1fb360`; EAX the unit, CX the
  recording's index, the play flags as its one stack argument, `ret 4`,
  AL 0 when it starts nothing), made at the start of the next tick like
  `sim.give` ([`sim`](agent-api-sim.md#sim-simulated-players-and-direct-state)). The
  flags are the ones the three evaluators push (`0x2a2d1a`, `0x2a2d7a`,
  `0x2a2dda`): 0 for `play`, 8 for `delete`
  (`recording_play_and_delete`), `0x10` for `hover`
  (`recording_play_and_hover`). The unit moves, so a co-op session may
  not ask (`INVALID_REQUEST`, as for `sim.give`).
- **Errors.** A name the scenario lacks, or a mode that is none, is
  `INVALID_PARAMS` (the first lists the names the scenario has); a
  player with no unit is `GONE`; a recording the player starts nothing
  for (the unit already plays one, or no free slot) is `UNAVAILABLE`.
  A disc multiplayer map has no recordings. A paused game answers when
  it runs.

## `cinematic`: play a cutscene

| Method | Access | Params | Result |
|---|---|---|---|
| `cinematic.list` | read | none | `{cinematics: [{name, script, kind, ticks, open, events, camera_points, titles, state, wake?}], camera_points: [{index, name, position, orientation}], flags: [{index, name, position, facing}], scripts, tick?}` |
| `cinematic.play` | act | `{name}` | `{name, script, kind, slot, tick?}` |
| `cinematic.stop` | act | `{name?}` | `{stopped: [name], note}` |
| `cinematic.skip` | act | none | `{skipped, why, tick?}` |
| `cinematic.point.set` | act | `{index or name, position?, orientation?}` | the point as the scenario then holds it |
| `cinematic.seek` | act | `{name?, tick?, from?}` | `{name?, tick, target?, left, running, held}` |
| `cinematic.pause` | act | `{on?}` | the same |
| `cinematic.step` | act | `{ticks?}` | the same |
| `cinematic.restore` | act | `{loaded?}` | `{stopped: [name], was_scrubbing}` |

```sh
h2 agent cinematic.list
h2 agent cinematic.play '{"name": "intro"}'
h2 agent cinematic.stop
h2 agent cinematic.skip
h2 agent cinematic.seek '{"name": "intro", "tick": 90}'
h2 agent cinematic.seek
h2 agent cinematic.step '{"ticks": 3}'
```

Game methods of `crates/extensions/agent/src/cinematic.rs` (`install`,
called by the sim provider; wire types in
`crates/extensions/agent-proto/src/cinematic.rs`). Studio's Cinematics
panel calls them ([cinematics.md](../../apps/studio/cinematics.md)).

- **Scrub.** `cinematic.seek {name, tick, from?}` holds the simulation and
  runs the ticks in bursts (up to 60 a frame). `tick` and `running` count
  ticks the loop has finished, not ticks a frame took. `from` > 0 goes on
  from a checkpoint the caller loaded and needs a held game; a seek from 0
  whose script will not play leaves the game as it was. `cinematic.step` is
  refused while a burst runs or when the game runs. Mounting the game
  cancels the burst. `cinematic.restore {loaded: true}` ends the scrub
  after the caller's `state.load` and stops no script; without it the
  scrubbed script's thread alone ends.
- **What a cutscene is.** A script of the loaded map whose own source
  takes the camera or frames a cinematic (`hs::cinematic`). `events` is
  its timeline: each call with the tick its literal sleeps place it at.
  `open` counts the waits and branches that could not be timed; `ticks`
  is then a lower bound. `state` is the script's thread: `idle`,
  `running`, `sleeping` (to `wake`) or `dormant`.
- **Play.** `hs::vm::Vm::play_script` through
  `engine::hs_runtime::play_script`: the script runs from its top on a
  thread of its own from the next update. A script that has a thread
  starts again on it. Any script of the map plays, not only the listed
  ones.
- **Stop.** `hs::vm::Vm::stop_script`: the named script's thread, or
  every played static script's, ends where it stands. The script's own
  `cinematic_stop` and `camera_control` do not run; `note` says the camera
  and letterbox stay as it left them.
- **Skip.** What a player's press of A does to a skippable cutscene
  (`engine::cinematic_skip`, `crates/engine/engine/src/cinematic_skip.rs`).
  Use it, or the `game.skip_cutscenes` setting below, to get past a
  level's intro before a gameplay check; `cinematic.stop` does not skip
  (the map's own scripts carry on). `skipped` true means the skip was
  asked; the next main-loop pass reverts to the cutscene's checkpoint and
  the cutscene's script passes it over, so the phase leaves `cinematic`
  when that script reaches its `cinematic_stop` (a level that opens
  another cutscene at once stays in `cinematic`: skip again). `skipped`
  false gives `why`: no game, no skippable cutscene (the skip byte is
  clear: not every cutscene is skippable), its checkpoint still being
  written (ask again a tick later: a press then would cancel it and go
  back to the checkpoint before), or a skip already asked. With the outro
  playing `skipped` is true and retail's check decides.

  The retail path, read with `h2 disasm` (no other sources):

  | Step | Guest | What |
  |---|---|---|
  | Arm | `0x2a9780` | `cinematic_skip_start_internal` sets the skip byte `[0x510c50]+6`; the map's `cinematic_skip_start` then asks for the level-4 save (`0x2ac3a0`) and sleeps until it is written |
  | Press | `0x218420`, `0x186996` | the accept action is slot 14 of the controls record `0x51ea18`, A in every layout; on the press's first tick the action builder sets the action entry's `+0x1d` bit 0 |
  | Ask | `0x14d722`..`0x14d759` (`players_before`, Rust in `sim_players::system::before`) | a player whose unit has body bit `+0x134` 0 and that bit, with the skip byte set and the outro byte `+0x22` clear or `0x163b60` false: `[0x547f73]` and `[0x547f70]` cleared, `[0x547f72]` set |
  | Check | `0x12b48c` then `0x12bad0` (main loop) | the same gate again; `[0x547f72]` cleared, and when it holds `[0x547f6f]` (revert now) and `[0x547f74]` set, `[0x547f75]` cleared |
  | Revert | `0x12b499` then `0x12ba30` | back to the level-4 save; `game_reverted` is true on that tick, so the script passes the cutscene over and `cinematic_skip_stop` reverts no more |

  `cinematic.skip` is the Ask step without the pad and the unit; the
  Check and Revert steps are the game's own.
- **Skip every cutscene.** The setting `game.skip_cutscenes` (off;
  `H2_SKIP_CUTSCENES=1`, `h2 play --set game.skip_cutscenes=true`, the same
  for `h2 vr`, and `h2 lab run --env H2_SKIP_CUTSCENES=1` or
  `-- --set game.skip_cutscenes=true`) asks for the skip after each tick's
  scripts, once a skippable cutscene's checkpoint is written and not on
  the tick of a revert (`cinematic_skip::after_scripts`, from
  `engine::hs_update`). `h2 run` and `h2 serve` read the variable when
  they have no `--settings`. It is a sim setting, so a film keeps it.
- **Seek, pause, step, restore.** Scrubbing a cutscene in a game whose
  simulation is held (`sim.mount`; `crates/extensions/agent/src/cinematic/scrub.rs`,
  the gate in `game_core::sim_mount`). `cinematic.seek {name, tick, from}`
  holds the simulation, plays `name` from its top when `from` is 0 or
  absent, and has the frame loop run `tick - from` ticks, up to 60 a frame
  and unpaced, then hold; it answers at once with `running: true`, and
  `cinematic.seek {}` reads where it is (poll until `running` is false;
  `tick` is `from` plus the ticks run since). A later `from` is for a
  machine the caller has put at that cutscene tick (`state.load` of a
  checkpoint saved there, or the place it already is): no script is
  played. `tick` before `from` is `INVALID_PARAMS`; a run over 54000 ticks
  too. `cinematic.pause {on: true}` holds, `{on: false}` runs in real time
  (the scrub's place is then the count of ticks run), `{}` reads.
  `cinematic.step {ticks}` (1 to 600, default 1) runs a held simulation and
  holds; a running one is `INVALID_REQUEST`. `cinematic.restore` ends the
  scrub: stops played scripts, forgets the seek and holds; it takes no
  snapshot, so the camera and letterbox are put back by the caller's
  `state.load` of the machine before the first seek (Studio does both,
  [cinematics.md](../../apps/studio/cinematics.md#seek-in-the-game)).
  Saving and loading are the caller's: they run between slices on the
  connection's job, which a game method cannot wait for. Seek, step,
  restore and pause with `on` are refused where a host write is
  (`SimHandle::writable_session`), a co-op session included; a game with no
  `sim.mount` answers `UNAVAILABLE`.
- **Point set.** Writes the position and the orientation (yaw, pitch,
  roll, radians) of one camera point of the loaded scenario, in memory.
  The map file is not touched; Studio saves the same edit to the map.
- **Who may ask.** The four acts follow the host-write rule
  (`SimHandle::writable_session`): a co-op session, or one another
  machine hosts, is refused (`INVALID_REQUEST`).
- **Errors.** No map's scripts loaded is `UNAVAILABLE`; a name or a point
  the map lacks, or a value that is not finite, is `INVALID_PARAMS`.

## `unit`: possess and capture

| Method | Access | Params | Result |
|---|---|---|---|
| `unit.targets` | read | `{player?}` | `{targets: [{unit, name, team, distance, abilities}], possessed, abilities}` |
| `unit.ability` | act | `{id, unit?}` | `{unit, id}` |
| `unit.possess` | act | `{name or unit, player?}` | `{player, unit, own, actor?}` |
| `unit.release` | act | `{player?}` | `{player, unit, released}` |
| `unit.capture.start` | act | `{name?, unit?, player?}` | `{unit, first_tick}` |
| `unit.capture.stop` | act | none | `{unit, first_tick, samples: [{throttle, flags, facing, aiming, looking, weapon, second_weapon}], stopped?}` |
| `unit.capture.status` | read | none | `{possessed?, capturing?, samples}` |

```sh
h2 agent unit.possess '{"name": "chief"}'
h2 agent unit.capture.start
h2 agent unit.capture.stop
h2 agent unit.release
```

Game methods of `crates/extensions/agent/src/sim/possess.rs` (`install`,
called by the sim provider; wire types in
`crates/extensions/agent-proto/src/possess.rs`). Studio's Cinematics panel
possesses a cutscene's actor and records a take with them
([cinematics.md](../../apps/studio/cinematics.md#possess-and-record)).

- **Name.** `name` is a scenario object name, as a script names an actor:
  its index in the scenario's object names block (`scnr +0x48`), then the
  engine's object name table (`[0x4de2d0]`). `unit` is a handle, eight hex
  digits. Either must be a live biped or vehicle.
- **Targets.** Read the nearest live AI bipeds first, including actors without
  a scenario name. Distance is in world units. The list excludes players,
  seated units and depleted bodies. The active unit has its own list of
  abilities. Each entry contains an `id` and a `label`.
- **Abilities.** Pass a current ability ID and the expected unit handle.
  The game checks the player, actor and unit again when the command runs.
  Camouflage and berserk read back as their opposite actions while active.
  Movement uses local forward, left and up velocity in world units per second.
  Flight recovers after six ticks, dodges and retreats after fifteen, and
  charges and leaps after thirty. Unknown bipeds keep normal player controls.
  See `crates/extensions/agent/src/sim/possess/abilities.rs`.
- **Possess.** Only a local player can take control. The engine runs
  `player_set_unit_index`
  (`0x14cad0`, `sim::calls::Call::Possess`), at the start of the next
  tick. The answer waits for it. From then the player's input drives the
  unit and the player camera follows it. The player's own unit stays where
  it stands, unowned (`own`). A second possession keeps that `own`.
  `actor` is the unit's AI actor, which the possession does not detach.
- **Release.** The same handoff back to `own`. `GONE` when `own` died
  meanwhile: the player keeps the possessed unit.
- **Capture.** Capture stops at a map change, even when the new map reuses
  the handle. A ticker samples the unit after every tick: throttle
  (`+0x1b0`), control flags (`+0x148`), facing, aiming and looking vectors
  (`+0x150`, `+0x15c`, `+0x180`) and the weapon indices (`+0x212`,
  `+0x213`). Without `name` or `unit` it captures the possessed unit, else
  the player's own. It stops by itself (`stopped` says why) when the unit
  goes or after 18000 samples. `hs::recording_capture::encode` turns the
  samples into a recorded animation's stream.
- **Who may ask.** Possession, abilities and release require Play and follow the host-write rule
  (`SimHandle::writable_session`) and need the agent-calls feature
  (`UNAVAILABLE` without it). A name the map lacks lists a few it has
  (`INVALID_PARAMS`); a unit that is not a biped or vehicle is
  `INVALID_PARAMS`; the player's own unit is `INVALID_REQUEST`.

## HaloScript state

Three game methods with an empty parameter object (`crates/extensions/agent/src/hs_state.rs`)
that sample guest state at a tick boundary. Each answers `UNAVAILABLE` if
its backing state is unreadable or uninitialized.

- `hs.threads` returns a `threads` array of live slots. Each row has
  `slot`, numeric thread `category` and signed `wake` tick. Scenario script
  threads also have their definition's `script` name and `kind`; both are
  null for transient evaluation threads. `at` is the innermost call the
  thread waits in (for `(sleep_until (or ..) 5)`, the `sleep_until`; after a
  `sleep`, the `sleep`), as `{token, line, within}`: the call's name is atom
  `token` of the body of script `within`, on `line` of its decompiled text
  ([hs_vm.md](../../formats/hs/hs_vm.md#places-in-source)). It is null for a
  finished or dormant thread and for one with no such place. `held` says a
  stop or step holds the thread before that call.
- `hs.globals` returns a `globals` array in scenario declaration order.
  Each row has `name`, `type`, `type_index` and `value.bits`; scalar types
  also have `boolean`, `real` or signed `number`. Scenario declarations
  start after the interpreter's external-global cells.
- `hs.player_actions` returns three unsigned masks from local player
  control. `latched` records inputs seen since the script's last
  action-test reset; `capture` identifies inputs claimed by script tests;
  `until_release` retains suppression through button-up after a reset. Bit
  0 of each mask denotes the mapped action/reload button. The state is
  shared by local controls, so the method takes no player index.

### `hs.faults`

`hs.faults {}` reads the current VM's retained errors in occurrence order
without clearing them. It returns `{"faults":[],"next":0}` for a clean VM and
`UNAVAILABLE` when no map's scripts are loaded. Pass `{"script":"bridge"}`
to match the thread's script name exactly, ignoring ASCII case. Pass an
earlier answer's `next` as `since` to read only what stopped after it. `next`
counts every error of the VM and starts again with the next map.

Each row has the thread slot `thread` at failure, the scenario definition's
`script` name and `script_index`, the current frame's `expression` datum
in hex and the VM's `error` message. The script fields are null for a
global initializer or transient evaluation. A missing expression is null.

`at` is where the expression is in the text the game writes of its scripts:
`{"token","line","within"}`, the atom from 0, the line from 1 and the script
whose text it is, which can be a static one the thread's script called. It is
null when no script has the expression. `builtin` names the function the error
is about, or is null.

Slots can be reused after a thread stops. The response's `at` stamp
identifies the read boundary. The VM stores no tick for individual faults.

### `hs.calls`

`hs.calls {since?, limit?, script?, builtin?}` answers the builtin calls
the live game's scripts made, oldest first, and `next`, the `seq` to pass
as `since` on the next poll. The VM reports each call to the engine
(`hs::vm::Engine::traced`): every engine-facing builtin once its
arguments are in, and `wake` and `sleep_forever` with the script they
name; the VM reports the value once the call returns
(`Engine::traced_result`), and the ring sets it on the call's record. The running game keeps the last 4,096 in a ring
(`crates/engine/engine/src/hs_runtime/calls.rs`) that a checkpoint
revert leaves alone, so a cutscene's calls stay readable after the revert
that ends it; a new map empties it.

| Field | Meaning |
|---|---|
| `seq` | the call's place in the map's calls, from 0 |
| `tick` | game tick (`[[0x510c54] + 8]`); a revert puts it back |
| `thread`, `script` | thread slot and its script (null for a console thread) |
| `within` | the innermost static script the call is in, or null |
| `builtin`, `index` | the name the map's tokens give it, and its index in the builtin table |
| `args` | each argument in words: a number, `true`, `none`, a script or string, or hex bits |
| `result` | what the builtin returned, `{type, value}`: `type` is `boolean`, `short`, `long`, `real`, `string` or `object`; an object's `value` is its handle in hex, null for none. Null while the call is in flight (a builtin the engine answers later), for a void builtin, for `wake` and `sleep_forever`, and for a call that failed |

- **`since`** keeps calls with `seq` at or after it (default 0).
- **`limit`** keeps the newest that many of those that match (1 to 4,096,
  default 256).
- **`script`** keeps calls whose `script` or `within` is that name, and
  **`builtin`** calls of that builtin (both without case).

```sh
h2 agent hs.calls '{"script":"x05_01_setup"}'
h2 agent hs.calls '{"builtin":"sound_impulse_start","since":120}'
```

### `hs.builtins`

`hs.builtins {}` reads the same live tables and map names as `hs.eval`.
Each named entry in `builtins` has `name`, `call`, `returns`, `parameters`,
`usage` and `own_arguments`. When the last flag is true the command
parses its own arguments. `globals` lists each scenario global's name and
return type. A function can be known to the game and still need services
unavailable in the snapshot evaluator.

### `hs.eval`

`hs.eval {expression, type?}` compiles one HaloScript expression against
the loaded map's scripts and answers its value (`crates/extensions/agent/src/hs_eval.rs`).
It runs at the tick boundary the request is served at, over a snapshot:
the scenario's tables (`hs::Scenario::read_memory`), the builtin table
from the running image (`hs::Catalog::from_memory`, named by the map's own
calls) and the live cell of each scenario global. The text is wrapped in
a static script of a copy of the tables (`hs::compile`) and run on
`hs::vm`, the native evaluator ([hs_vm.md](../../formats/hs/hs_vm.md)); nothing
is written back to the game, so a `set` of a global changes the snapshot
only. Control flow, arithmetic, comparison and reads of the map's globals
run. A builtin that needs the game's objects, AI or sound is refused by
name until the guest-backed engine exists, and an expression that sleeps
is refused: the answer comes at one boundary.

- **`type`** names the result's type (`real`, `short`, `boolean`, ...).
  Without it the expression's own is used where it is fixed: a call of a
  builtin or script that returns a plain value, or a bare global's name.
  A `begin`, an `if` or a literal needs it.
- **Result.** `{type, type_index, value, bits}`: `value` is a boolean, a
  number, the string's text, or the raw bits of a handle or index, and
  `null` for void.
- **Errors.** Problems in the text are `INVALID_PARAMS` with the compiler's
  sentence and `data.problems: [{line, column, code, text}]`, counted in the
  expression (a `(` it never closes is named at its own place). An unknown
  `type` is `INVALID_PARAMS`. The evaluator's refusal (an engine builtin,
  a sleeping expression, a thread that faults) and unreadable or
  uninitialized scripts and globals are `UNAVAILABLE`.

```sh
h2 agent hs.eval '{"expression":"my_global"}'
h2 agent hs.eval '{"expression":"(begin (set counter 3) counter)","type":"short"}'
```

### `hs.swap`

`hs.swap` puts changed scripts into the running level at a tick boundary,
without loading it
([script-swap.md](../../formats/hs/script-swap.md);
`crates/extensions/agent/src/hot/script_swap.rs`). It is an act method, gated
as the tag writes are.

| Param | Is |
|---|---|
| `source` | The changed scripts and globals. One the level has already as it is changes nothing, unless `run_finished` |
| `threads` | `start_again` (the default) or `finish`: what a thread inside a changed script does |
| `run_finished` | Run the scripts in `source` once more: a changed one that had run to its end, and one the level has as it is |
| `check` | Say what it would do, and change nothing |
| `names` | `[{type, name, value}]`: names the level's own scripts do not use yet, as the caller's level has them |
| `builtins` | `{index: name}`: builtins the level's scripts do not call |
| `epoch`, `confirm_peers` | As the tag writes take them |

The answer is `{applied, tick, scripts, globals, unchanged, nodes, free_nodes,
moved, line}`. Each of `scripts` has its `name`, `added`, `inside` and how it
`stands`: `when_called`, `starts_again`, `finishing`, `asleep`, `finished` or
`starts`. `line` says it in a sentence.

Problems in the text are `INVALID_PARAMS` with `data.problems`, as `hs.eval`'s.
A change the running level cannot take is `REFUSED` with `data {why, reload:
true}`: load the level again with the script.

```sh
h2 agent hs.swap '{"source":"(script startup waits (begin (sleep 30) (log 1)))"}'
```

### `hs.stops` and `hs.step`

`hs.stops {"stops":[{"script":"mission","token":4}]}` replaces the whole set
of stops; an empty list clears it. `token` counts the atoms of the script's
body as [places in source](../../formats/hs/hs_vm.md#places-in-source) do,
and the atom must be a call's name. It answers
`{"set":[{script, token, line}], "refused":[{script, token, why}]}`
(`crates/extensions/agent/src/hs_stops.rs`, types in
`crates/extensions/agent-proto/src/hs.rs`).

A thread that reaches a stop is held before the call runs, and the game
pauses at that tick's boundary, as `session.pause` does.

`hs.step {"how":"on"|"over"|"in"|"out", "thread":slot?}` lets the thread in
`slot`, or every held thread, go and resumes the game. A `thread` that is
not held is `INVALID_PARAMS`. It answers `{"held":[...]}`, the rows of
`hs.threads` still held at that moment; the stepped thread shows in a later
`hs.threads`.

| `how` | Holds again at |
|---|---|
| `on` | the next stop |
| `over` | the next call no deeper: the next statement |
| `in` | the very next call |
| `out` | the calling frame's next call, after the enclosing call returns |

Stops apply to map and command script threads, not to console evaluations or
global initialisers. They survive `hs.swap` and a checkpoint revert, and a
new map clears them. After `hs.swap`, send `hs.stops` again: a stop names a
call of the text it was set in. Clearing the stops leaves held threads held.
`session.resume` runs the game while they stay held. Both are act methods.

```sh
h2 agent hs.stops '{"stops":[{"script":"mission","token":4}]}'
h2 agent hs.step '{"how":"over"}'
```

## `pointer`: the menu pointer

These four drive the same `input::pointer` slots a mouse or a VR hand does,
so the pointer tap ([ui-screens.md](../game/ui-screens.md#pointer)) hit-tests
the guest's widgets and presses the pad at the game's own pad reads. They
need the process's XAPI input tap, as `ui.press` does. `pointer` is `mouse`
(the default), `hand0` or `hand1`. `pos` is `[u, v]` from 0 to 1 over the
presented frame, top-left origin; outside that is `INVALID_PARAMS`.

| Method | Params | Result |
|---|---|---|
| `pointer.set` | `{pointer?, pos}`, `pos` null to take it off the screen | `{under}` |
| `pointer.click` | `{pointer?, button, pos?}`, `button` is `primary` (A) or `secondary` (B) | `{delivered, button, pointer, target, widget, row}` |
| `pointer.scroll` | `{pointer?, notches}` | `{pointer, notches}` |
| `pointer.state` | `{pos?}` | `{menu_up, active, pointers, under, focus, pending}` |

`under` is `null` or `{target, screen, widget, kind, list, row, rect}`:
`target` is the `ui.audit` token of the screen that owns the pad, `kind` is
`row`, `button` or `tabs`, and `rect` is `[x0, y0, x1, y1]` on the 640x480
canvas. `pointer.set` moves the pointer; the hover walk then follows at the
next pad reads, so read `pointer.state` and `ui.audit` to see the focus
arrive.

On a Forge panel, `under` uses the panel's visible rows. A footer
command reports `kind: "button"`, the owning screen's widget and a null
row. A primary click on that command sends Select, Back, Left or Right.

`pointer.click` waits for the tap to walk the focus to the widget and send
the press. Each focus step has 500 ms to complete. A screen change after
the first pad read releases the button and counts as delivery.

If the tap gives up before sending the press, `delivered` is false and
`reason` explains why. Check `ui.audit` to see the resulting selection.
The call returns
`GONE` when nothing is under the pointer (`primary`), `UNAVAILABLE` when no
menu takes the pad or the game is paused, `BUSY` while an earlier pointer
action is still in flight, and `INVALID_PARAMS` for `primary` with no `pos`
and no position set. A `secondary` click needs a menu but no widget.

`pointer.scroll` adds wheel notches (positive away from the user, one step
each) to the active pointer; `UNAVAILABLE` with no menu up, or when `pointer`
is not the active one (set or click it first). It answers at once.

`pointer.state` lists each pointer's `pos` and held buttons, the active one,
`menu_up`, the `focus` (`{target, screen, widget, list, row}`) and
`pending` (a walk or pulse is in flight). With `pos` it is a pure hit test of
that point and moves nothing; without it, `under` is the active pointer's.

```sh
h2 agent pointer.set '{"pos":[0.5,0.4]}'
h2 agent pointer.click '{"button":"primary"}'
h2 agent pointer.state '{"pos":[0.9,0.9]}'
```

Source: [`pointer_agent.rs`](../../../crates/extensions/game-core/src/pointer_agent.rs).

## `input`: act like a player

Input goes through the normal pad path, so the game cannot tell an agent
from a person. The agent's tap is an `xapi::tap::InputTap` (the layer
`H2_INPUT_RECORD` and `H2_INPUT_REPLAY` use, `crates/extensions/agent/src/tap.rs`
over `input::backend::remote`'s step queue): it sees each
`XInputGetState` result just before the guest gets it. Every host that
runs the game through boot's XAPI has it: `h2 serve` (headless pad),
`h2 play` and the Xbox app. It wraps the tap those variables set: a replay
runs first (it stands in for the pad) and agent steps go on top; a
recording runs last, so it logs agent steps too. Taps are told which port
each handle opened on (`InputTap::opened`), which is how a step for
`player` 1 finds controller port 1. Without XAPI input there is no tap and
the input methods are not listed.

```sh
h2 agent press a                                # A for 150 ms
h2 agent pad '{"player":1,"at_tick":900,"steps":[{"buttons":["rt"],"ticks":30}]}'
h2 agent pad '{"steps":[{"left":[0,1],"ticks":90},{"buttons":["a"],"reads":2}]}'
h2 agent padstate                               # every port, open ports, mode
h2 agent record courtyard                       # ...play or pad...
h2 agent stop                                   # writes inputs/courtyard.input
h2 agent replay courtyard
printf 'claim\npress start\nwait {"ticks":30}\ncapture 300\n' | h2 agent -
```

- **`input.pad {player, at_tick, steps, append}`.** Each step is
  `{buttons, left, right, lt, rt, ms, ticks, reads}`. `player` is the
  controller port (0 to 3, default 0); each port has a queue of steps. A
  step holds for `ms` of wall time, `ticks` of game time (the stamp's
  `tick`, the same on every run), or both, and until the game has read the
  pad `reads` times (default once), so a short press is never lost to a
  slow frame; with neither `ms` nor `ticks` it holds until replaced.
  `at_tick` (a tick, or `"now"`, the default) holds the first step back
  until the game's tick reaches it. `append` adds to the queue, otherwise
  it replaces it. A step merges over what the read returns
  (`input::backend::fallback::merge`): buttons are or'd, a stick or trigger
  the step moves wins. Buttons are `a b x y black white lt rt` (analog,
  fully pressed), `up down left right start back ls rs`; sticks `[x, y]`
  from -1 to 1 (up is +y); triggers 0 to 1. The packet number moves
  whenever the pad the game gets changes; until the first step, reads pass
  untouched, so a run with the agent on and no steps is byte for byte the
  same input. Queues outlive the connection that filled them (so a
  one-shot `h2 agent press` works) and are emptied when the map changes,
  since the tick starts again. The reply says `open: false` when the game
  has not opened that controller: the steps are kept, but nothing reads
  them. `h2 play --players N` opens ports 1 to N - 1 on neutral pads
  ([input.md](../../platform/input/input.md#neutral-pads)).
- **`input.release {player}`** empties one port's queue, or all of them.
- **`input.state`** gives `pad` (player one), `pads` (every port: `active`,
  `queued`, `done`, what is held), `open` ports, `tick`, and the recording
  or replay. It needs no claim while nobody holds control.
- **`input.record {name, replace}`** logs every read (status, handle, the
  22 bytes, the game tick) to `inputs/<name>.input` under the
  [agent output root](../../runtime/switches.md#tools). This is the `xapi::tap` text format
  that `H2_INPUT_RECORD` writes. The log is saved at `input.stop` or when
  the game exits. Names use 1 to 64 letters, digits, `.`, `_` or `-`
  and may not start with a dot. An existing log is kept unless `replace`
  is true. A [lab job](../../apps/cli/lab.md#runs) stores these logs in its run directory.
- **`input.list`** returns `{names}`, the sorted names of saved input logs
  without their `.input` suffix.
- **`input.log.read {name, offset?, limit?}`** returns `{text, next}` from
  a saved log. Use the same name as for `input.record`. The first offset
  defaults to 0. Pass `next` as the offset for the next page and stop at
  `null`. The limit is in bytes (default 16384, maximum 65536).
  Concatenate the text pages to reconstruct the log. Both file methods
  are read-only and require no claim.
- **`input.replay {name}`** answers reads from a log read for read (keyed
  by read index, as `H2_INPUT_REPLAY`). `input.state` and `input.stop` give
  its counts: `reads` in the log, `replayed`, `matched` (same handle as
  recorded), `handle_mismatches` (the runs have parted) and `past_end`
  (left live). One recording or replay at a time. A replay reproduces a
  run only from the same starting state: the same boot, or the same
  [snapshot](#state-machine-snapshots). Recording and playback exclude
  map reloads. A pending reload also prevents starting a recording or replay.
  After the transition completes a new input log can start in the loaded map.

#### Routes

`input.route {player?, legs, timeout_ticks?}` starts a sequence on a local
controller port (0 to 3, default 0). The timeout covers the whole route
and defaults to 1800 simulation ticks. The route uses the Clankers' path
search and movement on the game thread and feeds ordinary pad input
through the same tap as `input.pad`. It uses the default stick and button
layout and requires a living local player on foot. The route loads the
active BSP's bot nav mesh from the game's `bots` data directory, even
with no Clankers in the game. If the mesh is missing or stale, use
`h2 bots nav <map>`. See [Clankers' navigation](../../live/bots/bots.md#32-navigation).

Each route controls its port's full pad report while active. Starting a
route on a port that already has a route or queued pad steps returns
`BUSY`. `input.pad` also returns `BUSY` while the port runs a route.

| Leg | What the controller does |
|---|---|
| `{"move_to":[x,y,z],"crouch":false,"tolerance":0.1,"speed":1}` | Follow the bot nav mesh with the left stick and turn with the right stick. Stop within `tolerance` of the goal (default 0.1 map units). `speed` limits stick magnitude from 0 to 1 (default 1). `crouch: false` keeps the crouch button released. |
| `{"face":yaw_deg}` or `{"face":[x,y]}` | Turn in place to a world yaw in degrees from +x toward +y, or toward a world point. |
| `{"jump":{"from":[x,y,z],"land":[x,y,z]}}` | Use the bot jump arc to plan a run-up, press A at takeoff and steer toward the landing. The leg succeeds within 0.15 map units of `land` and reports the observed points and speeds. |
| `{"crouch_into":[x,y,z],"hold_ticks":N,"exit_face":yaw_deg}` | Hold the left-stick click and creep toward the point until movement stalls. Release the click, keeping pressure into the ceiling for `hold_ticks`, then turn toward `exit_face` with the stick forward until the player stands. |
| `{"wait":ticks}` | Leave the pad idle for the given number of game ticks. |

`input.route.status {player?}` returns `player`, `state` (`idle`,
`running`, `completed`, `failed` or `stopped`), elapsed `ticks`, the
current zero-based `leg` (or null) and `legs`. Each leg reports
`{ok, ticks, reason}`. `ok` is null while the leg is pending or running.
After a failure or stop, legs the route never started get `ok: false`
and `reason: "not_run"`. A jump leg includes its available `takeoff`,
`apex` and `landing` samples in `jump`, each with `position`, `velocity`
and `speed` in map units per second. The landing position comes from
the contact tick, or the last descending tick on an immediate rebound.
The landing velocity is the last observed incoming velocity.

Use `input.route.stop {player?}` to stop the route and release its port.
`input.release` also stops routes on the ports it releases. The final
status stays available until a new route starts on that port. The `route`
short form takes the array of legs. Use the full method to pick the
port or set the timeout.

```sh
h2 agent route '[{"move_to":[1,2,3],"crouch":false},{"wait":30}]'
h2 agent route-status
h2 agent input.route.stop
```

**Ascension superbounce setup.** Begin at approximately `(−10.85, 1.16)`
next to the low lip on Ascension. Face −120.7° for the crouch entry. The
route releases the button while pushing into the lip, turns to −66° to
exit, then walks to the upper ledge and jumps toward the floor seam.

```sh
h2 agent route '[
  {"face":-120.7},
  {"crouch_into":[-10.91,0.72,-1.16],"hold_ticks":15,"exit_face":-66},
  {"move_to":[-8.0,2.2,-0.7],"crouch":false},
  {"jump":{"from":[-8.42,2.51,-0.76],"land":[-10.39,4.00,-3.19]}}
]'
```

Compare the recorded jump with the reference takeoff heading `(-0.8, 0.6)`
at about 1.6 horizontal units/s and the landing's incoming vertical
velocity of about −5.4 units/s. See [Superbounce](../../live/superbounce/superbounce.md) for the traces and
collision geometry.

#### `input.host`: the host controllers

`input.host` (`h2 agent hostpads`, read-only, no params) shows the
controllers the host's input layer has, before the game sees anything.
Use it when a pad, a button or the touchpad does not do what it should. It
answers from the last input sync (`syncs` counts them), which runs
whenever the game reads its pads. Boot adds it wherever the game has XAPI
input (`crates/extensions/game-core/src/debug_menu_glue.rs`, `crates/extensions/agent/src/hostpads.rs`).

- `devices`: each controller as its own backend reads it, before any
  merging (`input::HostBackend::devices`). From Apple GameController:
  `backend` (`game-controller`), `id`, `name` (the vendor name), `profile`
  (the extended profile's class: `dualsense`, `dualshock4`, `extended`, or
  `micro` for an Apple TV remote), `category` (the framework's product
  category), and the state below. Other backends do not describe their
  pads yet; theirs show under `pads`.
- `pads`: each pad the input manager polled, as the debug menu's gate is
  handed it: `backend` (the top-level one, such as `keyboard-fallback`),
  `key` (backend index and id, the gate's key), `name`, `physical`, `port`
  (0 to 3, or null) and the state. With the keyboard on, player one is a
  single pad that merges the first controller with the keyboard.
- The state, in both lists: `touchpad` (null without one, else `click`,
  and `primary` and `secondary` as `[x, y]` from -1 to 1 with +y up, or
  null for a lifted finger), `buttons` (`south east west north
  left_bumper right_bumper back start left_stick right_stick dpad_up
  dpad_down dpad_left dpad_right`; GameController's menu button is
  `start`, Options is `back`), `left_stick`, `right_stick`, `triggers`.
- `gate`: null with no debug menu, else `open`, `syncs`, and per pad `key`,
  `touchpad`, `click`, `chord` (click and Start together), `chord_pending`
  (Start held back waiting for the click), `opened_by_press` (the click
  that opened the menu is still down) and `latched` (buttons hidden until
  let go) ([debug-menu.md](../debug-menu/debug-menu.md)).
- `notes`: where a touchpad goes missing, in words: a plain `extended`
  profile, a DualShock 4 profile without touchpad elements, a touchpad
  under `devices` but on no pad the gate sees, no debug menu.

```sh
H2_AGENT=/tmp/h2-play.sock h2 play           # then, holding the touchpad down:
h2 agent --socket /tmp/h2-play.sock hostpads
```

#### `vr.hands` and `vr.hands.set`: the headset's controllers

`vr.hands` (read-only, no params) answers what the game holds of a headset's
Touch controllers ([vr-head-look.md, "Hands and pad"](../game/vr-head-look.md#hands-and-pad)):
`live` and `hands_age_ms`; `hands`, the newest grip and aim poses of both
hands (left first) in the recentred frame, each `{grip:{q,p}, aim:{q,p}, v, w, ok}`,
null when silent for a second; `extrapolated`, the same carried forward to now
by `v` and `w` (age capped at 50 ms); `pad` (the newest posted pad: `b`, `edge`,
`lx ly rx ry`, `lt rt`, `lg rg`, `touch`: the fingers resting on controls, `input::backend::headset::touch`), `pad_age_ms`, `pad_live`; and `rumble`, the
motors `[left, right]` the game last set, the right one raised for a few ticks
by a hand pulse (a Grunt grab or release, `Headset::pulse_right`).

`pad_read_age_ms` is the time since the input manager acknowledged a guest
read on the headset pad. It is null before the first acknowledgement or
after a clear. The next input sync acknowledges the read. Pair this age
with `pad_age_ms` to see whether the game is reading the headset pad and
whether fresh samples are arriving.

The Quest poster carries up to eight coalesced hand samples from the preceding
100 ms with the newest pose. The server validates their ordering and admits
them with that pose in one batch for gesture detection; only the newest hand
and pad state remains held. A new connection and a recentre discard old motion.

`gesture_counts` holds the number of admitted ticks detecting melee and reload,
in that order, since clear. It counts detector output, not guest actions or
reads of the resulting button pulse; multiple detections in one tick count once.

`vr.hands.set` injects `{hands, pad}` as if the headset had posted them, in the
recentred frame, arriving now: either or both. `{clear: true}` forgets both and
takes nothing else. A hand with `ok` 0 is untracked whatever numbers it carries (`input_hands::hands::untracked_if_absent`), so one tracked and one absent hand inject together. A hand claiming a valid part with a non-finite number or a zero quaternion, a
non-finite pad number, an empty request or `clear` with other params gives
`INVALID_PARAMS` and changes nothing. A hand's `ok` defaults to 3. Injected
hands go silent after a second like a headset's, so a check re-sends them. The sim admits an injected sample on its next tick, keyed after everything posted so far (`input_hands::hand_admit::submit_next`); `hands::at` and the gun's drawn placement read the latch as before, and `clear` also empties the admission inbox. Hands silent for 30 ticks read gone to the aim.
Types `VrHandsReply`, `VrHandsSetParams` in
`crates/extensions/agent-proto-vr/src/vr.rs`; the methods in
`crates/extensions/game-vr/src/head_look_glue.rs`.

#### `vr.pose.set`, `vr.capture` and `vr.rig`: the rig without a headset

An agent poses the headset rig, sees both eyes and reads what hand aim decided,
with no headset. The game needs a GPU run (`H2_BOOT_GFX`, or a window) so the
eyes draw; hand aim needs the player on foot with a unit.

`vr.pose.set` posts one whole sample through `head_pose_server::apply_immersive`,
as the headset's own post lands, in the LOCAL frame (OpenXR: +x right, +y up,
-z forward, metres, quaternions `[x, y, z, w]`). Params: `head {q, p}`
(required unless `clear`), `eyes [{q, p, fov} x2]` (else derived: each `ipd / 2`,
default 0.064 m, off the head along its right, the head's orientation, `fov`),
`fov [left, right, up, down]` radians (default `[-0.92, 0.92, 0.85, -0.85]`),
`extent [w, h]` per-eye pixels (default 1032x1104), `hands` and `pad` as in
`vr.hands.set`. The reply is `{took, epoch, id}`: the sample carries an epoch one
above the held one and a rising id, so it lands over whatever is held.
`{clear: true}` forgets the pose, the hands and the pad and takes nothing else.
A non-finite number, a zero quaternion or a fov that is not left < right and
down < up gives `INVALID_PARAMS` and changes nothing. A pose and hands go silent
after a second and the pad adjust after 250 ms, so a bench re-posts before each
`session.step`.

`vr.capture {view, out?, max_px?}` writes the eye targets as a PNG at their own size:
`view` is `eyes` (both side by side, the default), `left` or `right`, or `wide` (below). `out` is
the path (default `frames/vr-<pid>-<n>.png` in the agent cache). `max_px`
shrinks it by the least whole factor (each pixel the mean of its block,
`vr_capture::shrink`) that brings its longer side to at most that many pixels,
for a capture fetched from a lab run. The reply is
`{path, size, view, present, epoch, pose_id}`: the present the eyes were read
from and the pose that draw used. It is `UNAVAILABLE` with no pose held, and
after 15 s (`vr_capture::WAIT`) with no eye frame read. Unlike `render.capture`
it is not the window: the two eyes are not squeezed into halves. A frame the
GPU's cap of eye frames in flight skipped leaves the capture armed for the next
drawn frame, and only the 15 s timeout fails it, naming the skip. The read is a
third asker of the frame's eye read (`frame_writer::readback_for`,
`vr_capture`).

| A frame's read answers | The capture |
|---|---|
| the rows | writes the PNG and replies |
| a full ring of reads in flight, a draw that was not the immersive one, or a frame a newer one overtook before it was presented | waits for a later frame, until its 15 s are up; then `UNAVAILABLE` with that reason |
| overtaken by a newer picture | waits for a later frame, at most `MAX_TRIES` (8) times |
| anything else | `UNAVAILABLE` with the reason |

The reply comes by 15 s whatever became of the ask (`vr_capture::poll`): an
ask still armed, put back, or in a read that never answers (an eye stream that
reconnected while it was read) is forgotten then, and an ask past its 15 s is
answered by the next frame that meets it rather than read. Neither keeps a
later capture out.

**`view: "wide"`** is one wide picture from the head, for sharing: no two eyes
and no headset lens. The game draws a cube from the middle of the eyes and
remaps it to a projection, so the picture is not an eye of the headset.

| Param | Meaning |
|---|---|
| `fov_deg` | the angle across the picture's width, 90 to 200 (default 150); at most 170 for `panini` and `rectilinear`, which stretch without bound toward 180 |
| `projection` | `fisheye` (equisolid, `sin(theta / 2)`; the default), `stereographic` (`tan(theta / 2)`), `panini` (distance 1) or `rectilinear` |
| `size` | `[width, height]`, each side 16 to 8192 and at most 2^25 pixels in all (default `[2560, 1440]`) |
| `level` | default true: the head's roll is taken out and the horizon is level; false keeps the roll |
| `hud` | default false: the HUD's world panel is left out; true draws it |
| `out` | the path, as for the eye views. `max_px` is for the eye views and is refused here |

The wide params on an eye view are refused by name
(`VrCaptureParams::wide`). The reply adds `fov_deg` and `projection` to the
eye views' fields, with `present` 0 and the `epoch` and `pose_id` of the pose
the cube was drawn from. The method is `UNAVAILABLE` with no pose held and,
named, in a build whose renderer has installed no cube drawer (a build with no
GPU renderer).

| Step | Where |
|---|---|
| Faces to draw: those the picture reaches (`wide::faces_needed`), each `wide::face_edge` texels square so the picture's middle is not blurred | `crates/extensions/game-vr/src/vr_wide.rs`, `crates/extensions/agent-proto-vr/src/wide.rs` |
| Draw: each needed face is one immersive frame whose two eyes are the face's camera (`HeadAxes::face` at the centre eye, `wide::quat_of_axes`, a 90 degree square lens, no pitch limit, the head's own view in a cutscene), claimed on one scene in turn ([`wide_face`](../../engine/native-render/world/wide-shot.md)); the renderer drawer is `vr_wide::NativeFaces`, installed with the VR methods (`vr_wide::install_native`) | `crates/engine/native-render/src/wide_face.rs`, `crates/engine/render-bridge/src/scene_step.rs`, `crates/extensions/game-vr/src/frame_writer.rs` |
| Remap each pixel to its direction (`Lens::unproject`), sample the cube with a bilinear read (`CubeFaces::sample`), write the PNG | a thread of its own, `vr_wide::arm` |
| One shot at a time; the reply comes by 30 s (`vr_wide::WAIT`) | `vr_wide::poll` |

The directions are in the head's frame (x right, y up, z forward); a picture's
plane has the horizontal edge at 1 and the same scale vertically, so a pixel
`(i, j)` of `w` by `h` is `((i + 0.5 - w/2) / (w/2), (h/2 - j - 0.5) / (w/2))`.
The tests in `wide.rs` check each projection's edges against the field,
direction to pixel and back, and the cube's seams.

`vr.rig {bones?}` (read) answers what hand aim decided on its newest tick and
how the frame was drawn. World units unless named `_m`.

| Field | Meaning |
|---|---|
| `tick`, `age_ms`, `live`, `gates {headset, hand, on_foot, chase, cinematic, look_locked}` | hand aim's tick count (a paused game holds it), its age, whether it drove the look, and each gate; `live` is every gate open |
| `rig_yaw`, `asked {yaw, pitch}`, `aim {yaw, pitch}`, `pitch_limits` | the rig heading; what the hand asked; what was written after the unit's pitch clamp (`asked` differs from `aim` when clamped) |
| `camera`, `unit_eye` | the retail camera and the unit's eye (the shot's origin) |
| `hand` | `grip_local_m` and `aim_local_m` (tracked trigger grip and convergence-ray origin in LOCAL metres), `aim_q`, `grip_offset` (the tracked grip through rig yaw; for a shouldered launcher see `gun.placed_grip_world` for the drawn contact), `ray_origin`, `ray_dir` (the hand ray), `grip_world` (camera plus `grip_offset`), `grip_from_unit_eye_m` (that minus the unit's eye, metres, +z up: a gun below the player reads negative z) |
| `hit_distance`, `converged_distance` | the hand ray's first hit (null for a miss); the convergence distance hand aim aimed at |
| `aim_point {origin, dir, distance, source}` | where the reticle stands; `source` is `hit`, `assist` (the shot assist bent the direction), `reach` (a miss) or `stub` (no sim point: a fixed distance on the camera's ray) |
| `shot_origin`, `shot_dir`, `shot_assisted` | the shot the unit fires next |
| `left_shot_origin`, `left_shot_dir` | the latest predicted left aim point's origin and direction, or null when unavailable |
| `gun {camera, x, grip_in_camera, from_weapon, retail_grip_world, placed_grip_world}` | the retail camera frame the first person was composed in, the transform `X` the extract applied, the retail grip `R` in that camera frame, whether the grip comes from the right weapon’s posed root and contact offset (false uses `GRIP_IN_CAMERA`), and where the retail grip stood and where `X` put it (the second is `grip_world` when the gun lands on the hand) |
| `eyes [{position, forward, up, fov, near, far, reticle_ndc}]` | the cameras of the newest immersive draw, left first, and the reticle in each eye's clip space |
| `pickup {object, kind, world, prompt, occluded, hidden, bracket_ndc, label}` | the item the retail interaction names while its prompt shows ([the pickup cue](../game/vr-head-look.md#the-pickup-cue)): its datum, the record's kind (1 or 7), its world point, the prompt's text, whether a cast from the unit's eye hits a wall first, why the newest walk drew no bracket (`ui`, `fade`, `zoom`, `occluded`, `behind`; null: drawn), where each eye stood it in clip space and the label under it while a hand is near (`Take X`, `Swap Y for X`; null: the prompt is the label). Null with no candidate |
| `interact {tick, owners, marked, pick_ticks, toss_ticks, hold_pickup, hold_fire, label, last}` | the hands' pickup ([hand pickup](../game/vr-head-look.md#hand-pickup)): what each hand holds (`free`, `reload`, `biped`, `shield`, `swap`; left first), the weapon the retail pickup would take, ticks since the grab and since the old gun was taken in the right hand, whether retail's X is held for the grab this tick, whether the right trigger is held off for the toss (`hold_fire`), the bracket's label while a hand is near (`label`), and the newest authority record. Null while off or with no headset view |
| `scale`, `unit_m` | the world scale |
| `first_person [{object, definition, at_hand, sphere, nodes}]` | with `bones: true`: the first person's instances and node frames after `X`, from the next extract (empty after 3 s if none came) |

The fields before a tick has run, or while a gate is shut, are null. Types
`VrPoseSetParams`, `VrCaptureParams`, `VrRigReply` in
`crates/extensions/agent-proto-vr/src/vr.rs`; the methods in
`crates/extensions/game-vr/src/head_look_glue.rs`, the reply in
`crates/extensions/game-vr/src/vr_rig.rs`.

```sh
h2 agent vr.pose.set '{"head":{"q":[0,0,0,1],"p":[0,0,0]},"hands":[{"grip":{"q":[0,0,0,1],"p":[-0.2,-0.25,-0.35]},"aim":{"q":[0,0,0,1],"p":[-0.2,-0.25,-0.35]}},{"grip":{"q":[0,0,0,1],"p":[0.2,-0.25,-0.35]},"aim":{"q":[0,0,0,1],"p":[0.2,-0.25,-0.35]}}]}'
h2 agent session.step '{"ticks":2}'
h2 agent vr.rig
h2 agent vr.capture '{"view":"left","out":"/tmp/left.png"}'
h2 agent vr.capture '{"view":"wide","fov_deg":150,"projection":"fisheye","out":"/tmp/wide.png"}'
```

#### `vr.body`: the own body as the extract posed it

`vr.body` (read, no params) answers how the newest first-person extract
posed and drew the VR own body
([The own body](../game/vr-head-look.md#the-own-body)). The extract keeps the
record (`native_render::hand_pose::body::report`); the method reads it. World
units.

| Field | Meaning |
|---|---|
| `seen` | false before any first-person extract (the rest is empty) |
| `outcome`, `detail` | `drawn`, or why no body drew: `off` (`own_body.enabled` false), `no_row` (the unit has no render model, no nodes, a node count other than its model's, or more than 64), `no_set` (no first-person set loaded yet), `unloaded` (the model is being loaded; `load` says how far), `no_rig` (the model has no head or neck node), `refused` (it failed a view this load), `no_hand` (the gun is not at the hand: retail's viewmodel draws, the model loaded and reported), `no_anchor` (no headset heading), `node_count`, `not_posed` (`detail` says why, e.g. `NoHeading`), `no_row_left`, `error` (a guest read failed; `detail` names it) |
| `row`, `row_index` | where `own_body::write_row` put the body's row this frame: `replaced` (over the look-down row retail's pose gather wrote) or `own` (after the rows), and its index |
| `model`, `model_nodes`, `rig_nodes`, `unit_nodes`, `unit_flags` | the row's model datum (the unit's own render model, its `hlmt +4`), its node count (`mode +0x48`), the loaded rig's node count, how many matrices the unit's pose block holds (`body +0x114 / 0x34`), and the unit's body flags (`+4`; bit 30 set with bit 29 clear: its pose waits to be evaluated, so the block may be stale) |
| `facing`, `eye`, `heading`, `neck_pivot` | the unit's forward (`body +0x70`), the headset's eye, the body heading, and the neck pivot the head turns on (world, before the drop) |
| `eye_from_neck`, `camera_height`, `neck_pivot_eye` | the eye's offset from the neck pivot, `[forward, up]` in the head's frame (from the biped's standing camera height, else the tuning's `eye_forward`, `eye_above`), that camera height (`bipd +0x218`, world units over the unit's origin; null: the tuning's), and the pivot in eye space (forward, left, up): its forward is always below 0, behind the eye along the view |
| `shoulders`, `shoulder_sources` | the first-person arms' roots this extract (right, left; world; null for an arm the IK did not pose) and each one's source: `body` (the own body's shoulder socket) or `head` (`arm_ik.shoulder_in_head` at the eye) |
| `torso_back`, `torso_down` | the tuning's `own_body.torso_back` and `torso_down` the body hung by: world units behind the neck pivot along the body's yaw, and below it |
| `chest_cut`, `draw_arms_tp`, `upper_arm` | the live look-down knobs as read this extract: `own_body.chest_cut`, `own_body.draw_arms_tp`, `arm_ik.upper_arm` ([vr-head-look](../game/vr-head-look.md)) |
| `sternum_eye`, `sternum_angle` | the sternum (of the drawn vertices on the torso above mid-torso, the one farthest along the heading; drawn: of the level of detail the draw picks, `BodyRig::drawn_section`) in eye space, and the angle in degrees from the view direction to it |
| `nearest`, `nearest_drawn`, `clipped` | the nearest skinned vertex to the eye of those that draw, before the near clip; the nearest vertex of the parts drawn (of the drawn level of detail, not folded away) outside `near_eye`, what the clip leaves (0.049 is 0.15 m); and how many triangles the near clip cut (`BodyRig::near_clip`) |
| `moved {forward, left, up, position}` | the rigid move from the unit's pose to the drawn body |
| `nodes [{index, part, parent, folded, unit, unit_scale, drawn}]` | each node of the model: its part (`head`, `neck`, `left_arm`, `right_arm`, `leg`, `torso`, null), parent, whether it is folded away, its world position and scale in the unit's pose (the row as read), and its position as drawn |
| `skin_min`, `skin_max`, `skin_count` | the skinned vertices as drawn, relative to the eye: least and greatest on each axis, and how many |
| `drawn_parts [[section, part]]`, `instance_posed` | what the first-person walk drew of the body's row, and whether its instance took the posed nodes (null with none drawn) |
| `sections` | the model's sections by index, each `region/permutation/lod` (`;` between several uses): which regions `drawn_parts` drew |
| `parts [{section, part, region, permutation, folded, drawn, eye_min, eye_max, vertices, clipped}]` | every drawn-kind part of the model's sections: the region and permutation of its section's first use, whether it is folded away (more than half its skin weight on folded nodes: the helmet, the head, the third-person arms; the walk skips it), whether the walk drew it this extract, and its skin as drawn in eye space (world units along the headset's forward, left and up from the eye; least and greatest on each axis, null with no skin) how many vertices, `clipped`, its triangles the near clip cut, `kept` the triangles left after the clip and `facing` how many of those face the eye (their winding's normal points at it: 0 puts the eye inside the part's shell, seeing only back faces), and `why`, the reason it did not draw (null when drawn): folded, the item walk's reason for the part or its record, its record walked with no item of it, or its section with no record read (another permutation or level of detail of its region, or a record past the 32 read). The drawn ones are the body the player sees: the torso and belt (`up` a little below 0) and the legs (`up` down to the feet) |
| `load {asked, tried, sends, loaded, pending, failed, worker, phase, tag}` | the first-person loader's state for `model` (`native_first_person_glue` `Host::model_load`): asked this map, sent to the load worker and how often, in the live set or built and waiting to swap in, why the worker left it out, whether the worker runs and what it is doing (empty while it sleeps, `lane` while it waits for the models' load lane, `opening`, `loading 0x...`, `stopped: ...`), and, for a model left out, the tag the datum resolved to (`group datum name`); null before the draw asked |

The two eyes each run an extract; the record is the later one's. Types
`VrBodyReply`, `VrBodyNode`, `VrBodyPart`, `VrBodyLoad` in `crates/extensions/agent-proto-vr/src/vr_body.rs`;
the reply in `crates/extensions/game-vr/src/vr_body.rs`; the record filled in
`render-bridge` `native_scene_lists/setup/viewmodels/own_body.rs`.

```sh
# the head 80 degrees down, the hands at grip height (the gun must be at the hand)
h2 agent vr.pose.set '{"head":{"q":[-0.643,0,0,0.766],"p":[0,0,0]},"hands":[{"grip":{"q":[0,0,0,1],"p":[-0.2,-0.25,-0.35]},"aim":{"q":[0,0,0,1],"p":[-0.2,-0.25,-0.35]}},{"grip":{"q":[0,0,0,1],"p":[0.2,-0.25,-0.35]},"aim":{"q":[0,0,0,1],"p":[0.2,-0.25,-0.35]}}]}'
h2 agent session.step '{"ticks":2}'
h2 agent vr.body
```

#### Recording and replay: the owner's headset motion through the real game code

While a headset posts, the pose server keeps every immersive sample it takes
off a POST (head, eyes, both hands, buttons and pad, with the hand-aim tick it
arrived on) in a ring of the last 10 minutes (`vr_record::record`, always on;
a replayed or injected sample is never kept; the Quest poster's coalesced
motion batch is not kept). The ring is written to `vr-recordings/` under the
cache directory when the last posting connection ends (`session-<unix s>.h2vr`,
the newest five kept) and on `vr.record.save`. A file is little-endian binary:
`H2VRREC\n`, a sample count, then one record per sample.

| Method | Params, reply |
|---|---|
| `vr.record.status` (read) | `{recording, samples, span_s, ring_s, tick, dir, replay}`; `replay` is the replay's `{playing, file, posted, total, dropped, aim}` |
| `vr.record.save {name?}` (act) | writes the ring; `{name, path, bytes, samples, span_s}`; `INVALID_PARAMS` with nothing recorded or a bad name |
| `vr.recordings` (read) | `{dir, files}`, newest first, each `{name, path, bytes, samples, span_s}` |
| `vr.replay {file, from_s?, to_s?, speed?}` (act) | posts the file's samples (a name from `vr.recordings`, or a path) through `head_pose_server::apply_immersive` at their recorded pace over `speed` (default 1), from a thread; `{file, samples, span_s, speed}`. One replay at a time. Epochs are rebased one above the held pose's, so the first sample lands over it; a live headset posting meanwhile fights it, so replay with the headset off |
| `vr.replay.stop` (act) | ends the replay (or reads a finished one): the status above plus `samples`, every measured tick |

Aim error: after each replayed sample the thread reads `vr.rig`'s record
(`vr_rig::reply`) and, once per hand-aim tick, takes the angle between the hand
ray (`hand.ray_dir`) and the reticle's ray (`aim_point.dir`) in degrees, and
when both met something the metres between the ray's hit (`hit_distance`) and
the reticle's point (`aim_point.distance`; null for a miss). Each tick is
`{sample, tick, t_s, error_deg, gap_m, source}`; `aim` is `{n, mean_deg, max_deg,
mean_gap_m, max_gap_m}`. Without a unit on foot there is no hand ray and no
ticks are measured.

Types in `crates/extensions/agent-proto-vr/src/vr_record.rs`; the file, ring and
replay in `crates/extensions/game-vr/src/vr_record.rs`. Studio's Game panel
drives them ([game-view.md](../../apps/studio/game-view.md#enable-vr)).

#### `vr.cull_snapshot`: the eyes, the cull camera and the counts of one draw

`vr.cull_snapshot {frames?, count?}` (read) answers the newest two-eye draws
from a ring of the last 120 (`native_render::cull_snapshot`, written by
`frame_graph::walk_eyes` for every stereo and headset draw), newest first,
so a call just after a glitch still holds it. `frames` is how many (default
8). `count: true` turns on the per-eye object counts for the draws that
follow, `false` turns them off, absent leaves them; draws made before
counting began carry no counts. Without counting, a draw costs the ring's
copy of a few cameras and nothing more. The reply is `{counting, held,
capacity, frames}`; each frame holds, for one draw:

| field | meaning |
|---|---|
| `seq`, `map_epoch`, `frame`, `tick` | draw number since start; the scene's id (`frame` is the presents before it) |
| `pose_epoch`, `pose_id`, `pose_time`, `head_q`, `head_p` | the headset pose drawn (null in a stereo draw derived from the camera) |
| `eyes[0..2]` | left, right: `camera` (position, forward, up, vertical `fov`, near, far), `xr_fov` (the headset's `[left, right, up, down]`), `counts` |
| `scene_camera`, `sealed_camera` | the camera the eyes stand on; the one the scene was sealed with |
| `gather_eyes` | the eyes the scene's gather was made from, when it carries them |
| `cull_camera`, `cull_is_cover` | the camera every frustum test of the draw read; the cover of both eyes, widened by the reprojection margin, in a headset draw |
| `margin_rad`, `head_speed_rad_s` | the reprojection margin the cover was widened by and the head speed it came from (0 in a stereo draw) |
| `visibility` | `rust` or `guest`: who made the gather's lists |

`counts` is a CPU recount over the view's instances: `objects` the scene
carries, `in_eye` the eye's own frustum sees, `kept` the cull camera keeps
(`culled` is the rest), `in_margin` those the eye shows or the headset's reprojection may reveal
(the eye turned by up to `margin_rad`), `wrongly_culled` the ones of
`in_margin` the cull camera dropped (0 when the cull is right), and the view's visible `clusters`
and `gathered_objects`. It is not the GPU's cull (which reads back only by
blocking), so it names an eye/cull-camera mismatch, not the GPU's own
occlusion.

```sh
h2 agent vr.cull_snapshot '{"count":true,"frames":1}'   # turn counting on
h2 agent vr.cull_snapshot '{"frames":20}'               # after the glitch
```

Types `VrCullSnapshotParams`, `VrCullSnapshotReply`, `VrCullFrame` in
`crates/extensions/agent-proto-vr/src/vr.rs`; the method in
`crates/extensions/game-vr/src/head_look_glue.rs`, the wire assembly in
`crates/extensions/game-vr/src/vr_cull_snapshot.rs`.

#### `vr.scale` and `vr.scale.set`: the VR world scale

`vr.scale` (read-only, no params) answers `{scale, unit_m, min, max}`: the
world scale in force (1 is the game's own 3.048 m a world unit; above 1 the
world looks bigger), the metres a world unit stands for now, and the bounds.
`vr.scale.set {scale}` sets it for the run, clamped to 0.5 to 2, and answers
the same; a missing, non-numeric or non-finite `scale` gives `INVALID_PARAMS`.
It takes effect on the next head pose and hand sample, so it can be tuned
while a headset player plays ([vr-head-look.md, "World scale"](../game/vr-head-look.md#world-scale)).
Types `VrScaleReply`, `VrScaleSetParams` in
`crates/extensions/agent-proto-vr/src/vr.rs`; the methods in
`crates/extensions/game-vr/src/head_look_glue.rs`.

#### `vr.stream.start`, `vr.stream.status` and `vr.stream.stop`: the headset service

`vr.stream.start {port?, lan?}` opens the pose server and the stereo eyes in
the running game (default port 8771, loopback; `lan: true` binds every
interface) and answers the status. `vr.stream.stop` closes it, releases the
headset's pose, hands and pad and ends its streams; `vr.stream.status` reads
`{on, opened_by, port, lan, stereo, pose_held, since_ms, pid, stream, timing, perf}`. `pid` is the
game's process id, the same before and after. `stream` is what the eye
stream holds, each queue beside its cap, to watch a long session for
growth: `clients`, `ring_units`/`ring_bytes`/`ring_cap_bytes`,
`pending_records`/`pending_cap`, `latency_stages`/`latency_stages_cap`,
`hud_held`/`hud_held_cap`, `sidecars` and `sessions` (live ffmpeg sidecars
and VideoToolbox sessions: at most one in all while a client is on, none
once the last has left), `encoder_slot_replaced`, `inbox_bytes`, and what each bounded queue dropped at its cap (`dropped_ring`, `dropped_pending`, `dropped_hud`, `dropped_landed`; the memory watchdog reads the same queues as `vr.eyes_*`). `timing` is where a frame's
time goes over the last completed once-a-second window, in milliseconds
(`p50`/`p95` each), the gaps between one frame's stamps: `draw` (pose receipt
to the renderer's late latch of it), `record` (to the eye passes and the
NV12 conversion all submitted), `gpu` (to the GPU finishing them),
`readback` (to the buffer mapped; 0 on the zero-copy route), `copy` (to the
frame handed to the encoder thread), `encode` (to the encoded unit out;
`encode_queue` to the encoder's submit, then `encode_work`), `send` (to the
unit on the socket) and `total`, with `frames` (the window's frames, about
the stream's rate), `zero_copy_frames` (frames the GPU wrote straight into
the encoder's pool buffer), `window_age_ms`, `encoder_slot_replaced` and
`ring_skipped` (the encoder or the socket falling behind),
`eye_frames_skipped` (eye draws skipped with two eye frames still on the
GPU: the GPU falling behind), and
`client_decode_ms`/`client_display_ms`, the headset's own decode and display
times for its newest frame from the eye wire's `DONE` messages (null
until one arrives). A stage no frame had a
stamp for is null. `perf` is the performance profile of the last window:
`encoding` (codec, per-eye size, target and actual Mbit/s, bytes a frame
p50/p95, keyframes, encoder queue depth), `wire` (the eye wire: protocol,
clock offset and round trip, one-way, app queue, decode, display and
measured pose-to-photon p50/p95, frames in flight and the window, the rate
it set, whether long-term references are on, recoveries, keys asked and
frames dropped on each side), `transport` (bytes a second, `usb` or
`lan` route, send backlog, stalls, receipt round trip, pose-to-photon, the
headset's own decode, display and frame figures), `frames` (game, stream and
headset fps, dropped and skipped a second, the frame interval's stddev and
p99 minus p50) and `process` (CPU total and by thread role, the hot threads,
resident bytes, the GPU stage's median); a figure not measured is null
([vr-head-look.md, "Performance profile"](../game/vr-head-look.md#performance-profile)).
A different port while open,
or a port held by another process, is refused by name
([vr-head-look.md, "Enabling VR on the running game"](../game/vr-head-look.md#enabling-vr-on-the-running-game)).
Types `VrStreamStartParams`, `VrStreamStatus` in
`crates/extensions/agent-proto-vr/src/vr.rs`; the methods in
`crates/extensions/game-vr/src/head_look_glue.rs`.

`vr.stream.frames {since?, limit?}` is read-only and answers each eye frame by
itself, oldest first: its row number `n`, frame and pose ids, `at_ms` (when its
pose came), `key`, `refresh`, `bytes`, the stamps in milliseconds after the pose
from `drawn` to `displayed`, how it `end`ed, `pose_to_photon_ms`, and the
`rate_mbps` and `in_flight` it was sent with. Pass `next` back as `since`;
`missed` counts the rows lost between two reads (2048 are kept). `limit` is 512
unless given, at most 2048. `refresh_hz` and `clock_rtt_ms` are null until the
headset says them ([One frame at a
time](../game/vr-head-look.md#one-frame-at-a-time)).

`vr.stream.measure {seconds?, refresh_hz?, link_ms?, link_mbps?, decode_ms?,
turn_deg?, still?, eye?, stop?}` (act) runs the stream into a stand-in for a headset,
10 seconds unless told, and answers `{running, of, from}`: `from` is its first
row in `vr.stream.frames`. It draws the game's screen for a headset while it
runs. `still` leaves the head to a recording (`vr.replay`). It is refused while
something takes the stream, and `stop: true` ends it
([Measuring without a
headset](../game/vr-head-look.md#measuring-without-a-headset)).

`vr.stream.metrics {limit?}` is read-only; it returns up to 120 once-per-second
completed pose-to-picture windows (30 by default), oldest first. Each row has
its monotonic game-relative time, completed-frame count, newest frame and pose
ids, and per-stage sample count plus p50/p95/latest milliseconds from pose
receipt to `drawn` (the late latch), `eyes_submitted` (the eye passes and NV12 conversion submitted), `gpu_done` (the GPU finished them), `mapped` (the readback buffer's map callback; the GPU's instant on the zero-copy route), `fed`, `encoder_in` (the encoder thread's submit), `encoded` and `sent`, plus encoder-slot replacement,
ring-skip, `eye_frames_skipped` and `zero_copy_frames` counts. A stage's times are null when no frame in that window
has that timestamp; `count` is the number of frames that did. The
reply's `active` says whether an `/eyes` client is attached; an empty
`windows` array means no pose-backed access unit has completed. Increasing
`last_window_age_ms` means no new timing window has completed; it does not
invent a zero-rate sample. The values end at the host's socket write. The Quest measures decode and
texture updates separately. `limit: 0` is treated as
one; values above 120 are capped. Types `VrStreamMetricsParams`,
`VrStreamMetricsReply`, and `VrStreamMetricsWindow` are in
`crates/extensions/agent-proto-vr/src/vr.rs`.

#### `vr.headset`, `vr.headset.answer` and `vr.headset.knock`: the Quest app knocking

| Method | Access | Params | Answers |
|---|---|---|---|
| `vr.headset` | Read | none | `{watching, devices, setting, dialog, switched, last_switch, listening}` |
| `vr.headset.answer` | Act | `{choice}`: `switch`, `always`, `not_now` or `never` | the same as `vr.headset` |
| `vr.headset.knock` | Act | `{serial}` | `ask`, `switch` or `ignore` |

`watching` is whether the adb watcher runs (a windowed player game with
`adb` on the PATH). `listening` is whether the knock listener (port 8772)
is up: a headset is ready on adb and VR is off. `devices` is the last
`adb devices`, each `{serial, state}`. `setting` is `vr.on_headset` (`ask`, `always`, `never`).
`dialog` is `{state, serial, answer}`: `state` `none`, `queued` (waiting
for the menus or a level, or another dialog) or `open`; `answer` the last
question's, `null` while pending or after B. `switched` lists the
headsets switched to this run; `last_switch` the last switch's outcome
line, or why it failed.

`vr.headset.answer` answers a queued or open question as its row would
(the open dialog closes at the next UI update); with none waiting it is
`GONE`. `vr.headset.knock` takes a serial through the same decision the
Quest app's knock (a controller press, `POST /knock` on port 8772) does,
so the dialog can be opened with no headset or app; its `switch` runs adb
for real. Plugging a headset in is not a knock and asks nothing. The answers are in
[vr-head-look.md, "Switching from `h2 play`"](../game/vr-head-look.md#switching-from-h2-play).
Types in `crates/extensions/agent-proto/src/vr_headset.rs`; the methods in
`crates/extensions/game-core/src/vr_headset.rs`.

#### `vr.fit`: the hold moved with the headset on

`vr.fit {on?, since?}` (act) has the player's left hand fit the weapon in the
right one: the left trigger moves the gun, X puts the left hand's place, Y takes
a step back. Ask it again within three seconds or it ends. It is refused with
`lease` as `vr.grip.set` is.

It answers `{on, moving, at, edits, trouble}`; pass `at` back as `since`. Each edit is
`{n, did: right|left|undo, weapon, at}`, `at` in the weapon root's frame in
world units, and the newest 32 are kept. A `right` edit is drawn already, as
`vr.grip.set` would have it; the other two are the client's to act on. Types in
`crates/extensions/agent-proto-vr/src/fit.rs`, the method in
`crates/extensions/game-vr/src/vr_fit.rs`.

#### `vr.grip`, `vr.grip.set` and `vr.grip.reset`: the grip contact, live

| Method | Access | Params |
|---|---|---|
| `vr.grip` | Read | none |
| `vr.grip.set` | Act | `{map, weapon, contact: [x, y, z], datum?, base?}` |
| `vr.grip.reset` | Act | `{map, weapon, datum?, base?}` |

`weapon` is the full `weap` tag path of the weapon in the right hand
(`objects\weapons\rifle\shotgun\shotgun`), `map` the name `session.status`
gives, `contact` the contact point in the weapon root's frame in world units
(centimetres divided by 304.8), `datum` the weapon's tag datum when the caller
knows it and `base` the generation the caller last saw. `set` and `reset`
answer `{generation, map, weapon, datum, contact, stock}`: the generation in
force and the contact the next extract draws (`stock` when it is the measured
grip). `vr.grip` answers `{generation, applied, map, equipped,
equipped_weapon, edit}`: `applied` is the generation the newest first-person
extract drew with, so a change is confirmed by `applied` reaching the reply's
`generation`. `vr.rig`'s `gun.grip_generation` is the same number for the
frame the rig read.

A refusal is `REFUSED` (11) with `data.reason`: `lease` (not a solo game, or a
Live session), `map`, `weapon` (no such weapon in the map),
`datum`, `not_equipped` (the call never equips), `stale_generation` (`data.generation`
is the one in force) or, as `INVALID_PARAMS`, a contact that is not three finite
numbers. A refused call changes nothing. The edit is presentation only: the
shot's ray does not read it ([vr-head-look.md, "Editing the grip live"](../game/vr-head-look.md#editing-the-grip-live)).
Types in `crates/formats/vr-grip/src/lib.rs`, the methods in
`crates/extensions/game-vr/src/vr_grip.rs`, the table in
`crates/engine/native-render/src/hand_pose/edit.rs`.

```sh
h2 agent vr.grip
h2 agent vr.grip.set '{"map":"a30","weapon":"objects\\weapons\\rifle\\shotgun\\shotgun","contact":[-0.12,-0.013,-0.036]}'
h2 agent vr.grip.reset '{"map":"a30","weapon":"objects\\weapons\\rifle\\shotgun\\shotgun"}'
```

#### `vr.tuning` and `vr.tuning.set`: the VR tuning, live

| Method | Access | Params |
|---|---|---|
| `vr.tuning` | Read | none |
| `vr.tuning.set` | Act | `{tuning: {...}}` or `{reset: true}` |

`vr.tuning` answers `{tuning, defaults}`: the `vr_tuning::VrTuning`
in force as JSON, and whether it equals the shipped defaults. `vr.tuning.set`
takes a whole tuning (a section or field left out takes its default, as in the
item's file) or `{reset: true}`, puts it in force at once and answers the same
shape. It is for a solo game that no Live rule refuses (the lease of
`vr.grip.set`); another session is `REFUSED` with `data.reason` `lease`. An
unknown field, a value a reader cannot run on (`VrTuning::check`), or both
`tuning` and `reset` is `INVALID_PARAMS`, and a refused call changes nothing.
The edit is not saved: the `vr-tuning` item of `content/vr` is what the next map
load installs ([vr-head-look.md, "Tuning is content"](../game/vr-head-look.md#tuning-is-content)).
The methods are in `crates/extensions/game-vr/src/vr_tuning.rs`.

```sh
h2 agent vr.tuning
h2 agent vr.tuning.set '{"tuning":{"hand_aim":{"turn_rate":3.0}}}'
h2 agent vr.tuning.set '{"reset":true}'
```

#### `vr.app`: the Quest app's controls on the game

| Method | Access | Params |
|---|---|---|
| `vr.app` | Act | `{op: "pause" \| "resume" \| "quality" \| "flat" \| "menu" \| "status", quality?: "auto" \| "sharp" \| "fast", why?}` |

The Quest app's menu sends the same body as `POST /app` on the pose server
([vr-head-look.md, "The app's own menu"](../game/vr-head-look.md#the-apps-own-menu)).
Every answer is the state after the op: `{paused, held, available, quality, error?}`.
`pause` holds the campaign's pause latch (the pause menu's) and `resume` releases
only the latch this call held; a pause somebody else holds, or no running campaign,
answers with `error` and `held: false`. `quality` puts the preset's `stream` block
in force over the tuning (`vr.tuning.set`'s path, without its solo-game lease);
`flat` closes the headset service; `menu` asks for the game's own pause menu (`editor.pause_menu`'s request, so it also opens in a game Studio holds, where Start is hidden). A bad `op`, a `quality` with the wrong op or an
unknown field is `INVALID_PARAMS`. Code: `crates/extensions/game-vr/src/app_control.rs`.

```sh
h2 agent vr.app '{"op":"pause"}'
h2 agent vr.app '{"op":"quality","quality":"fast"}'
h2 agent vr.app '{"op":"resume"}'
```

#### `vr.projection` live headset projection

| Method | Access | Params |
|---|---|---|
| `vr.projection` | Read | none |
| `vr.projection.set` | Act | `{overscan_degrees}` in the range 0 to 30 or `{reset: true}` |
| `vr.projection.reload` | Act | `{generation}`, a positive local development module generation, on macOS |
| `vr.projection.revert` | Act | `{generation}`, the previous generation or 0 for stock |

All four methods return `overscan_degrees`, `active_generation`,
`previous_generation`, `applied_generation`, `applied_overscan_degrees`,
`last_error` and `reload_enabled`. The applied fields come from the latest
accepted immersive pose and are null before the producer posts a pose.

Use [Live projection](../game/vr-head-look.md#live-projection) to build
and reload a development artifact.

#### `input.lightbar`: PlayStation controller colours

The lightbar methods are available in player runs with XAPI input. They
work without a controller connected. `input.lightbar` is read-only and
takes no params. It returns `enabled` and four `ports`, each with a
zero-based `port`, the last sampled `game_rgb`, the temporary
`override_rgb`, and the desired `rgb`. Each colour is an array of three
integers from 0 to 255, or null. The desired colour uses the override if
set, otherwise the game colour. When the Lightbar setting is Off, desired
`rgb` is null and the game gives up control of the light.

`input.lightbar.set {port, rgb}` sets an override for one port and returns
the same state. A null `rgb` clears the override. The override lasts until
cleared or the run ends. Setting it follows the usual control
ownership rules for actions. The desired colour applies at input sync
when that port has a supported controller. It describes the host request
independently of what the hardware displays.

```sh
h2 agent input.lightbar
h2 agent input.lightbar.set '{"port":0,"rgb":[32,128,224]}'
h2 agent input.lightbar.set '{"port":0,"rgb":null}'
```

See [controller output](../../platform/audio/playstation-audio.md#player-colour-lightbars)
for the guest palettes and macOS lightbar backend. The methods live in
`crates/extensions/agent/src/lightbar.rs`.

## `state`: machine snapshots

`state.save`, `load`, `list`, `drop` and `fork` (types in
`crates/extensions/agent-proto/src/state.rs`, the executor's part in
`crates/extensions/agent/src/exec/snap.rs`, the machine in
`crates/extensions/game-core/src/snapshot_glue.rs`). A snapshot is the whole machine at one
tick boundary, named. What is in it, how a load works and where files live:
[snapshots.md](../../runtime/snapshot/snapshots.md). Snapshots stay in the cache directory, one
directory per build, and never enter the repository: they contain game
data. The game answers `UNAVAILABLE` when it has no snapshot support
installed.

| Method | Params | Does |
|---|---|---|
| `state.save` | `{name, replace?, cow?, max_ticks?}` | guest RAM, the kernel and its threads, D3D, audio, XAPI with the input cursor, every feature's section, and a RAM hash, at the first quiescent slice boundary after a tick. `cow: true` also writes a sparse raw RAM image `<name>.ram` beside it |
| `state.load` | `{name, cow?, max_ticks?}` | back to exactly that tick; the RAM hash (`lockstep::hash_guest`) is checked against the saved one, naming the MiBs that differ. `cow: true` maps that RAM image private copy-on-write in place of decoding RAM in; it is refused, naming the file, when the save wrote no image |
| `state.list`, `state.drop {name}` | | this build's snapshots, answered at once |
| `state.fork` | `{from, name, replace?}` | load `from` and save it again as `name` |

Names are `a-z 0-9 . _ -`, 1 to 64, not starting with a dot. A save or
load waits for the next tick, then retries at each tick while something is
live, for `max_ticks` (default 90, at most 1800), then answers `BUSY` with
the blockers in `data.blockers`. One sent while the game is paused runs at
the end of the held tick's slice and the game holds again at the next tick.
Calls other than `state.list` need control when another connection holds
it. A snapshot is refused while `agent-calls` writes are queued.
A map published into the running game with `map.reload`, or one it is still
preparing, prevents machine snapshots, snapshot-based rewind and film
keyframes until that game exits. An unlinked placement preview prevents them
while it is there. The host keeps neither the published copy nor preview
ownership in a snapshot. A map given at launch (`H2_MAP_DIR`) prevents
nothing: it is part of the boot's DVD mount.

```sh
h2 agent state save NAME [replace]
h2 agent state load NAME
h2 agent state list
h2 agent state drop NAME
h2 agent state fork FROM NAME [replace]
```
