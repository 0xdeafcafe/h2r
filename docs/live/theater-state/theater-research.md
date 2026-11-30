# Theater research: Halo 3 and the retail engine

Facts about Halo 3's Theater and the retail Halo 2 engine that Theater's design rests on. Part of [theater.md](theater.md). The design is [theater-design.md](theater-design.md).

Evidence labels:

- **[local]**: read from this repository's docs or code, or from a static reading of the owner's retail XBE with the repo's tools (`h2 disasm`, name tables, cross-references).
- **[community]**: public sources, cited and summarised.
- **[guess]**: inference; needs a check before anyone builds on it.

## Halo 3 (2007)

- **Films record inputs, not video.** Theater records the button inputs of
  players and AI and rebuilds the game by playing them back through the
  engine, which is what makes a free camera possible. Matches are recorded
  automatically; up to 100 films can be kept. [community: [Halopedia,
  Theater](https://www.halopedia.org/Theater)]
- **Films are tiny.** Notes from a Bungie talk put 2.5 hours of saved film
  at about 3 MB, roughly 20 KB a minute. The same notes say films expose
  bugs that go unnoticed in live play. [community, second-hand: reported in
  search results for Bungie talk notes; the original talk wasn't located]
- **Campaign was the weaker case.** Campaign films could be watched, but
  not rewound and not clipped; multiplayer films could do both.
  [community: Halopedia, Theater] My reading of that: rewinding needs
  periodic state snapshots, and a campaign's state is much larger and more
  varied than a multiplayer map's, so campaign films only played forward.
  [guess]
- **Camera.** A free camera that roams like Forge's, bounded by the map,
  and the players' own views. [community: Halopedia, Theater]
- **Versioning.** Theater fixes shipped in Halo 3's first title update.
  [community: [Halopedia, Halo 3 Title
  Updates](https://www.halopedia.org/Halo_3_Title_Updates)] Input-based
  replays in general break when the update loop changes, which is why
  other projects stamp each replay with the build that made it. [community,
  general practice] MCC has Theater for Halo 3, ODST, Reach and Halo 4,
  and for Halo 2 Anniversary multiplayer (a different engine), but not for
  classic Halo 2. [community: Halopedia, Theater]

What a Halo 3-style film needs from an engine, then: a simulation that is
a pure function of its state and per-tick inputs; a way to snapshot and
restore that state; and rendering and camera code that can change without
touching the simulation.

## What Halo 2 has

**A deterministic fixed tick.** [local: engine-map.md, high-framerate.md
section 1] `game_tick` (`0x00137fe0`) runs at a fixed rate from a budget
(`0x00146660`) that turns frame time into whole ticks. Input is polled once
per main-loop iteration, before the ticks. The director (`0x001554b0`) and
observer (`0x0016f280`) run once per frame with a variable time step,
*after* the ticks and outside them.

**One block of simulation state.** [local: engine-map.md, checkpoints.md]
`game_state_arena_initialize` (`0x00123b30`) clears a `0x3fe000`-byte
(about 4 MiB) arena; pools are bump-allocated from it by name
(`0x00123dd0`). Checkpoints copy exactly this block: the writer
(`0x2151f0`), revert to a slot (`0x123f60`) and full restore (`0x124380`)
are exercised byte-exactly by `crates/platform/xapi/tests/checkpoints.rs`. This is
the classic Blam design: the game's state is one relocatable blob that is
saved by copying memory. It's the strongest reason Halo 2 fits a
Halo 3-style Theater.

**Camera state outside that block.** [local: static reading for this page]
The director keeps one record per local player at `0x004E8C44`, stride
`0x140`, with the active camera's update function at `+0xC`. That address
is in the XBE's static `.data`, not in the game-state arena, so a
checkpoint doesn't save it and changing it can't change saved state.
`0x00155760` classifies the active camera by comparing that pointer with
first person (`0x0023c110`), following (`0x0023cbb0`), scripted
(`0x0016c840`) and `0x0023d090`, the last only when the byte at
`0x0051EC10` is set. `0x0023d090` sits in a stretch of the camera family
(`0x0023b060..0x0023ea79`) that the Ghidra project hasn't split into
functions. [guess] It's the flying (debug) camera, gated by a debug flag.

**A director camera name table.** [local] `.rdata` holds pointers at
`0x00468cfc..0x00468d14` to the names following, orbiting, flying, editor,
first person, camera and a sync camera. No code references the table
directly; it's probably for debug output. Its presence says the retail
director still knows the camera kinds a Theater needs. Whether the flying
and orbiting update functions survive intact in retail code is unverified.

**Synchronous and distributed simulation.** [local] The network layer
names its simulation modes in a table at `0x00468c64` (none, local,
sync-client, sync-server, dist-client, dist-server). `0x00081780` creates
two data arrays named "simulation view" and "simulation distributed view".
The message serializer registration near `0x000b2b36..0x000b2c0e` names
synchronous gamestate, join, actions and update messages, and nearby names
cover replication of entities, events and game results, and losing
authority. live-gamestate.md has the mode byte at `G+0x0c`.
[community: [halo.bungie.org network
guide](https://halo.bungie.org/misc/networkguide.html), [Halopedia,
Connection Host](https://www.halopedia.org/Connection_Host), [Slashdot,
Taking Halo 2 to Xbox Live](https://games.slashdot.org/story/04/12/14/189243/taking-halo-2-to-xbox-live)]
Halo 2 multiplayer has one console host the game; clients accept the
host's version of damage and spawns. Community guides describe campaign
and co-op as synchronous lockstep and multiplayer as asynchronous and
distributed. Standby cheating (the host's game runs on while clients see
"reconnecting", other players sliding in straight lines) fits a host with
authority and dead reckoning, not lockstep. Bungie's later Reach talk
traces their model to Tribes-style replication. [community: [GDC 2011, "I
Shot You First"](https://www.youtube.com/watch?v=h47zZrqjgLc)]

So: **lockstep in Halo 2 is the campaign/co-op path; system link and Live
multiplayer use the distributed model.** [community + local names;
runtime confirmation is cheap: read `G+0x0c` in a system link game]

**Film remnants.** [local] Among the session's end reasons (a table at
`0x0046715c`: stopped, reset failed, fatal error, lost connection, out of
sync, film ended), "film ended" sits beside "out of sync". [guess] Halo 2's
simulation layer had, or planned, film playback as a session source: the
model Halo 3 shipped. No other film-related names show up in the XBE. No
code that produces that reason has been located yet; finding it is a
research point, and may show a dormant playback path.

**Input recordings for units.** [local] HaloScript has a type named
"cutscene recording" and a game-state allocation called "recorded
animations" (referenced at `0x001fb30c`). [community, Blam modding
knowledge, guess for Halo 2 specifically] In Blam engines these are
scenario-authored control streams that drive a unit's input, used for
scripted vehicle and character moves. It's more evidence that unit
control is a compact per-tick record that can be fed from data.

**A debug camera.** See the director above. No debug-camera script
functions survive: retail stubbed 306 of 911 HaloScript descriptors and
dropped the builtin names (engine/hs_vm.md).


## What it means for Theater

| Fact | Consequence |
|---|---|
| Halo 3 plays a film by re-simulating updates, so it needs a deterministic engine and snapshots | Theater does not copy that: it plays recorded state and sim events, so a rebuild cannot break a film's objects or events |
| Halo 2's simulation is one fixed 4 MiB arena at a fixed tick | the arena and the per-tick update are the determinism test's inputs |
| The director's camera records are static data outside the arena | camera changes cannot reach the simulation; the native renderer owns the camera in Theater |
| Multiplayer is host-authoritative and distributed; clients are sent state | a client records the state it saw; the host's film is the authoritative one |
| The runtime runs one logical clock | a machine-level tape of every outside input reproduces a client's game exactly, for the determinism test |

## What the recorder captures (machine level)

Everything that reaches the guest from outside its own computation, each keyed by **call index** at its HLE boundary, the way `xapi::tap` keys pad reads. Call indexes make replay independent of when the host pumped anything. This is the client's machine tape, used by the determinism test ([film-format.md](../film/film-format.md#the-machine-tape)).

| source | boundary | state |
|---|---|---|
| pad reads | `XInputGetState` result and status (22-byte `XINPUT_STATE`) | `xapi::tap::Recorder`; a client's film takes them |
| network receives | `recv`/`recvfrom` results (payload, source address, error), `select` and FIONREAD results, `XNetGetConnectStatus`, QoS results | `live_hle::tape`, every Live HLE call by index; a client's film takes them |
| host randomness | `XNetRandom`, `XNetCreateKey` (host OS randomness) | `live_hle::tape`, as calls |
| Live HLE answers | logon, presence, title storage (MOTD and playlists), stats | `live_hle::tape`, as calls, with every guest byte each wrote |

Network sends are not inputs.

## Spectating

| Option | What | State |
|---|---|---|
| Web event view | a live scoreboard, kill feed and top-down map from the live telemetry | built as the Viewer ([web-viewer.md](../web/web-viewer.md)) |
| Live film stream | the host streams its film to the Live server, which relays it to spectators with a 30-120 s delay so a spectator cannot call out positions | later, after the state track lands |
| Spectator seat in the session | Halo 2 has no spectator role; an observer would take a player slot | not recommended |

The retail "observer" (`0x0016f280`) is camera smoothing for the local view, not a spectator mode. **[local]**

## Research points

| address | what | label |
|---|---|---|
| `0x00123b30`, `0x00123dd0` | game-state arena (`0x3fe000`) and named pools | local, confirmed (engine-map.md) |
| `0x2151f0`, `0x123f60`, `0x124380` | checkpoint write, revert to slot, full restore | local, tested (checkpoints.md) |
| `0x00137fe0`, `0x00146660`, game time `+0x0c` | tick, budget, speed | local, confirmed |
| `0x001870a0`, `0x0014d3a0` | player-control preparation; players-before (action consumption) | local, likely; the action record is unfound |
| `0x004E8C44`, stride `0x140`, `+0xC` | director record per local player; camera update function | local, read for this page |
| `0x00155760` | camera kind classifier | local, read for this page |
| `0x0023c110`, `0x0023cbb0`, `0x0016c840` | first-person, following, scripted camera updates | local (engine-map.md); `0x0023cbb0` unverified |
| `0x0023d090`, `0x0051EC10` | candidate flying (debug) camera and its gate flag | guess |
| `0x00155380`, `0x00155d80`, `0x00155dd0` | director functions that install camera kinds | local, unread |
| `0x00468cfc` | director camera kind names | local |
| `0x00468c64`, `G+0x0c` | simulation mode names; mode byte | local |
| `0x00081780` | simulation view and distributed view arrays | local |
| `0x000b2b36..0x000b2c0e` | synchronous message serializers | local |
| `0x0046715c` | session end reasons, including film ended | local; the producer is unfound |
| `0x001fb30c` | "recorded animations" game-state allocation | local |
| `0x0016f280` | observer (camera smoothing) | local, likely |
| `0x0015ce70`, `0x001389c0` | kill and game-end hooks for markers and scoreboards | local, confirmed (live-gamestate.md) |
