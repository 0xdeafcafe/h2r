# Netcode map: retail's multiplayer networking, ours, and what to modernise

Evidence for [dedicated-host.md](../live-server/dedicated-host/dedicated-host.md), [ai-networking.md](../actor-net/ai-networking.md)
and the "Network and session" group of [lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md#network-and-session).
Nothing here states what our code does today beyond the paths it cites.

## 2026-11-29: static read of the retail netcode, and options for dedicated hosts

Commit `6cbf49469`. Method: `h2 disasm <xbe> <addr> <n>` on the owner's
retail XBE, cross-references scanned from the image, names from
`disc/ghidra/h2-knowledge.json`. No game was run. Labels are the house
ones: **E** read from the XBE, **Code** read from this repository, **S**
supposed, **Design** our choice. To reproduce a row, disassemble the
address it gives.

### The short answer

| Question | Retail Halo 2 multiplayer | Label |
|---|---|---|
| Who is the authority? | One machine, the distributed server. It owns every object, score and damage result | E |
| What does a client run? | The whole simulation every tick, bar AI, from its own input. Host state is laid over it | E |
| What does a client predict? | Its own unit's movement, weapon fire, grenades, melee, reloads, pickups, vehicle entry | E |
| How is prediction corrected? | A position set when the host disagrees by more than a wide margin. No input replay | E |
| Who decides a bullet hit? | The host, in its present world, from the shooter's reported aim. No rewind | E |
| Who decides a melee hit? | The attacking client. The host applies the damage it is told about | E |
| Tick and send rate | 30 Hz tick (25 on 50 Hz video). Packets at the tick rate or a fraction of it, chosen from bandwidth | E |
| Join in progress | None. Joins are accepted in the lobby only | E |
| Host migration | Present, in game: a client promotes its replica world to authority in place | E |
| Does a modern server need the lifted code? | No part of it is to be ported. A native replication layer has to be written whatever we choose | Code |

### Retail: the simulation network model

```
                 distributed session (every shipped game type)

   client A                          host                          client B
 +-----------+   control record   +-----------+   control record   +-----------+
 | full sim  | -----------------> | full sim  | <----------------- | full sim  |
 | no AI     |   client events    | authority |   client events    | no AI     |
 | predicts  | -----------------> | AI, score | <----------------- | predicts  |
 | own unit  |                    | damage    |                    | own unit  |
 |           |   entity updates   |           |   entity updates   |           |
 |           | <----------------- |  one view | -----------------> |           |
 |           |   host events      |  per      |   host events      |           |
 |           | <----------------- |  machine  | -----------------> |           |
 |           |   others' control  |           |   others' control  |           |
 |           | <----------------- |           | -----------------> |           |
 +-----------+                    +-----------+                    +-----------+
```

| Fact | Where | Label |
|---|---|---|
| Two protocols. Synchronous (campaign): the host sends each tick's whole update record and clients tick only from it. Distributed (multiplayer): below | `0x6ec80`, `0x68c00`; [live-coop-lockstep.md](../coop/live-coop-lockstep.md) section 1 | E |
| A distributed client builds its own tick record and runs `game_tick` at its own pace. After a tick it only counts updates; nothing is agreed per tick | `0x682e0`, `0x684e0` | E |
| AI is the one system a distributed client skips | `0x1c83c0` | E |
| A view is the host's stream to one machine. It holds three replication clients: events, entities and player control | `0x85650` (view `+0x5070`, `+0x30`, `+0x5098`) | E |
| After each tick the host copies every player's control into every other machine's view (a `0x34`-byte record, 32 slots: 16 players, 16 more units) | `0x69a00`, `0x69b50`, packers `0x823d0`, `0x824d0` | E |
| The receiver expands that record into an action and keeps driving the unit with it for up to 2 s | `0x8b660`, `0x82740` | E |

Remote players are therefore dead-reckoned: each client simulates them
locally from the last control the host forwarded, and entity updates pull
them back. There is no snapshot interpolation and no buffer of past
states (**S**: no such store was found; a run with injected jitter would
show it).

### Retail: entity and event replication, priority and budget

| Fact | Where | Label |
|---|---|---|
| 17 entity types and 26 event types in one registry | `0x82240`; [notes](../actor-net/notes/ai-networking.md) | E |
| 1,024 entity slots per world. Each view keeps a row per slot for what that machine still lacks | `0x8a030`, `0x8a090`, view init `0x97f60` | E |
| An update is a mask of fields plus the fields. Ten are shared by every object, a unit adds 14 | encoders `0xa69a0`, `0x9dfc0`; apply `0xa6430`, `0x9d950` | E |
| Relevance per viewer: 1.0 for the viewer's own unit; else a linear falloff with distance to the nearest of the viewer's players | `0xaa4d0` | E |
| Aim boost: a biped or vehicle inside the viewer's aim cone gets a high relevance floor. The cone narrows and the floor rises when zoomed | `0xaa4d0` | E |
| Relevance maps to a period per entity type. High relevance sends every packet for units, vehicles and projectiles; low relevance stretches to 0.5 to 1 s. Items, weapons and devices never go below 200 ms | `0xabac0`, tuning rows at `0x4cef68` (stride `0x4c`) | E |
| Priority comes in three bands by how overdue the entity is (not due, due, long overdue), scaled by relevance. The viewer's own unit and a driven vehicle get a bonus | `0xabac0` | E |
| Each event type has its own priority row; an event names up to two entities and takes their relevance | rows from `0x4ced60` (stride `0x14`), `0xa44b0` | E |
| Creation has its own relevance test and is sent before updates can be | `0x8a460`, `0x98620` | E |

```
   per machine, every 2 s:  rank streams, split the budget      0x78ac0
   per stream:              bits/s -> packet rate                0x78e60, 0x78090

   budget = min(share of host's measured upstream, cap)
   rate   = highest of {1, 2/3, 1/2, 1/3, 1/4, 1/5, 1/10} x tick rate
            that the budget can fill with a target-sized packet
   packet = entities and events in priority order until it is full
```

| Budget fact | Value | Where | Label |
|---|---|---|---|
| Packet rate ladder at 30 Hz | 30, 20, 15, 10, 7.5, 6, 3 packets a second | `0x78090` | E |
| Target payload | 64 or 96 bytes, plus 45 bytes of assumed header overhead | `0x78090` | E |
| A stream starts at | about 30 kbit/s | `0x78e60` | E |
| Floor per stream | about 4 kbit/s | `0x78e60` | E |
| Ceiling for the whole host | about 120 kbit/s, or 500 kbit/s under a flag | `0x78e60` | E; the flag's meaning is S (System Link fits) |

The whole scheme is sized for a 2004 console uploading to 15 others. On a
dedicated host the ceiling, not the link, is what lowers the packet rate.

### Retail: player action and input transport

| Fact | Where | Label |
|---|---|---|
| A client's input reaches the host as a quantised action record per player: look angles, throttle, trigger, weapon and grenade selection, button flags | store `0x847d0`, record validated at `0x14d0a0`; [bots-phantom-peers.md](../bots/phantoms/bots-phantom-peers.md) | E |
| The control codec writes 23 fields, about 28 bytes at most | `0x86f90` (write), `0x875fe` (read) | E for the widths; S that this is the client-to-host record |
| The host keeps the latest action per simulation slot and reuses it for up to 2 s when nothing newer arrives | `0x84990`, `0x8b660` | E |
| Discrete acts travel as events from the client: fire, reload, grenade start and release, melee start and damage, weapon pickup, put away and drop, vehicle enter, exit, flip and trick, device touch | generators `0xa7d50`, `0xa8c10` to `0xa9390`, each gated by the local test `0xa76b0` | E |

Input is state, not a stream: the host never sees a numbered run of
ticks, only the newest record. A lost packet costs nothing while the
stick is held and drops a tap that started and ended inside the gap
(**S**: no sequence number or redundancy was found in the record).

### Retail: client-side prediction and correction

```
   host update for an object arrives on a client          0xa6430
        |
        v
   is the object's unit driven by a local player?         0xa76b0
        |
   yes  |                                  no
        v                                  v
   error under ~3 world units          error over ~0.2 world units
   (~8 in a vehicle)?                  (more for an airborne biped)?
     yes: ignore the host's position     yes: set it outright
     no:  set it outright                no:  biped or vehicle: blend
                                              anything else: set it
                                                          0xa9f70, 0xaa260
```

| Fact | Where | Label |
|---|---|---|
| The local test: the unit's player has a controller on this machine, and the game is a distributed client | `0xa76b0`, `0xa7700` | E |
| For a local unit the host's position, orientation and velocities are dropped while the error is inside the margin | `0xa9f70` (mode 0), `0xaa260` | E |
| Outside the margin the transform is set in one step. Nothing replays the inputs sent since | `0xaa260` (mode 1) | E |
| Remote bipeds and vehicles with small errors go through a blend with a dead band | `0xaa260` (mode 2), `0xaaca0` | E for the path; S for how many ticks the blend takes |
| Health, shields, weapon state, grenade counts and camouflage are host fields with no prediction | `0x9d950`, `0xa6430` | E |
| The pending transform is applied in the object update | `0xa9570`; [object-update.md](../../rewrites/sim-objects/object-update.md) | E |

The host runs the same inputs a few ticks later, so the two positions
normally agree and the wide margin hides the rest. When they part (a
collision the host saw differently, a lost input) the player keeps
walking in a place the host does not have him, then teleports.

### Retail: hit registration and lag compensation

| Weapon act | Who decides | How | Where | Label |
|---|---|---|---|---|
| Bullet, plasma, rocket | Host | The client fires at once and sends a fire event: weapon slot, weapon, barrel, its aim, an optional muzzle position relative to a parent's node, an optional tracked target. The host checks slot, weapon and barrel, overwrites the unit's aim with the event's and fires the barrel in its present world | generator `0xa7d50`, encoder `0xa28e0`, apply `0xa2ba0` | E |
| Damage | Host | Damage results leave the host as host-only events and as vitality fields | events 0 and 1 (`0xa80f0`, `0xa8360`), fields in `0xa69a0` | E |
| Melee | Client | The melee damage event is generated only on the attacking client and names the target. The host checks that the attacker is a live biped and the damage effect exists, then applies it | generator `0xa9260`, apply `0x9f880` | E |
| Grenade | Client supplies the throw | The release event carries the throw's data | generator `0xa91c0` | E for the event; S for what the host checks |

The fire event has no tick or time field, and no store of past target
positions was found. So there is **no lag compensation**: a remote
shooter aims where the target will be on the host one latency later, and
the host player does not. Melee is the opposite: the attacker's screen
wins. A dedicated host removes the one privileged player and leaves
every player leading by their own ping.

### Retail: tick rate and update rates

| Rate | Value | Where | Label |
|---|---|---|---|
| Simulation tick | 30 Hz; 25 Hz when the video standard is 50 Hz | `0x78090` and its siblings read the same word | E |
| Packets to one machine | the tick rate times a ladder step, re-chosen every 2 s | `0x78090`, `0x78ac0` | E |
| Entity update | per type and relevance: every packet down to once a second | `0xabac0` | E |
| Others' control | every tick it changed | `0x69a00` | E |
| Client input to host | with each client packet | `0x847d0` | S: the client's send cadence was not read |

### Retail: packet layout and compression

```
   UDP datagram (XNet)                               sendto 0xb5110, recvfrom 0xb5060
   +--------------------------------------------------------------------+
   | channel header: flag, 8-bit sequence, two short counters,          |
   |                 variable-length acknowledgement mask               |  0x95e40 / 0x96360
   +--------------------------------------------------------------------+
   | streams, each read through the channel's client table:             |
   |   entity creations, updates, deletions                             |  0x98620, 0x989f0, 0x986d0
   |   events                                                           |  0x8b4d0
   |   player control                                                   |  0x86f90
   +--------------------------------------------------------------------+
   | optional message block (session, membership, time sync, ...)       |  0x88750
   +--------------------------------------------------------------------+
```

| Fact | Where | Label |
|---|---|---|
| Everything is written through one bit stream: integers of a stated width, booleans, vectors | `0x195720`, `0x194830`, `0x194bc0` | E |
| 45 message types, registered in eight blocks: link probes and broadcast search, connect, join and leave, host and peer handoff and election, time sync, membership and parameters, view establishment, four synchronous messages, game results | `0xac800`, `0xacb10`, `0xadab0`, `0xaf680`, `0xb2220`, `0xb2680`, `0xb2b30`, `0xb2cc0` | E |
| Field masks: an update writes one bit per field, then only the fields present | `0xa69a0`, `0x9dfc0` | E |
| Positions are quantised to a grid inside the map's world bounds, then nudged to a neighbour cell if rounding left the level | `0x86d20` | E; bits per axis not read |
| Velocity is a 10-bit magnitude with a direction; angular velocity 8 bits; vitality 8 bits; aim a unit-vector code | `0xa69a0`, `0x86f10`, `0xab5e0` | E |
| Entities are named by a short index code, weapons by a tag index code | `0xb5650`, `0xaa8e0` | E |
| No general compressor runs on game packets | none found on the send path | S |

Compression is quantisation plus "send only what changed, to whom it
matters". There is no delta against an acknowledged baseline: a field is
sent whole or not at all.

### Retail: join in progress, host migration, loss, jitter and latency

| Topic | Retail behaviour | Where | Label |
|---|---|---|---|
| Join in progress | Refused once the game has started; the session is joinable only in the lobby | `0x62fe0`, `0x63e00` | E |
| Mid-game join, in principle | A new view is filled by creations for every live entity, as at game start | [ai-networking-budgets.md](../actor-net/ai-networking-budgets.md#join-in-progress) | S (probe P6) |
| Host migration | Election and handoff messages pick the new host. The chosen client frees its views, becomes world mode 4 and promotes its entity database, objects and players in place | `0x6aee0`, `0x89a20`; the reverse near `0x6ae66` | E |
| Why migration is possible | Every client already holds every object and runs the full sim, so authority is a mode switch | follows from the model | S: not run |
| Packet loss, state | Sequence numbers and an acknowledgement mask per channel. State fields are idempotent: the newest wins | `0x96360` | E; S that a lost update re-marks its fields |
| Packet loss, input | The host repeats the last action for up to 2 s | `0x84990` | E |
| Jitter | No buffer. Updates apply on arrival; the correction margins absorb it | `0xa6430` | S |
| Latency | Hidden for the local unit by prediction. Not compensated in hit decisions | sections above | E |
| Timeouts | A channel idle past its limit is closed with a reason; the view follows | `0x883c0`, `0x88650` | E |
| Desync | Does not exist in distributed play: nothing is compared. The seed and tick comparison belongs to the synchronous modes | `0x682e0` | E |

### What we have today

```
   player's game                 Live                       dedicated host
 +----------------+       +---------------+            +--------------------+
 | lifted retail  |  WS   | auth, lease,  |    WS      | lifted retail      |
 | client netcode | <---> | tunnel proxy  | <--------> | distributed server |
 | XNet HLE       |       | matchmaking   |            | XNet HLE, no view  |
 +----------------+       +---------------+            | phantom peers      |
        |  UDP (System Link, direct co-op)             | actor channel      |
        +--------------------------------------------- +--------------------+
```

| Piece | What it is | Relation to retail's netcode | Label |
|---|---|---|---|
| XNet and XOnline HLE | `crates/live/live-hle` (`network.rs`, `sessions.rs`, `qos.rs`) | Carries retail's packets unchanged. The game's own channel, scheduler and codecs run as lifted code | Code |
| Host tunnel | `crates/live/live-hle/src/network/tunnel.rs`, `tunnel_host.rs`, `tunnel_client.rs`; [dedicated-host-ops.md](../live-server/dedicated-host/dedicated-host-ops.md#host-tunnel) | Retail datagrams inside WebSocket frames, so over TCP: one lost segment stalls every later datagram | Code |
| Dedicated host | `h2 serve --system-link --host-light`, `h2 host run`; [dedicated-host.md](../live-server/dedicated-host/dedicated-host.md), [host-halving.md](../live-server/dedicated-host/host-halving.md) | Retail's distributed server on a machine with no local player. About 11 ms a tick | Code |
| Phantom peers | `crates/live/bots/src/phantom` | Bots enter as remote machines with no channel; their actions go in through retail's own slot store (`0x847d0`) | Code |
| Replication admission | `crates/extensions/game-core/src/replication_admission.rs` | A version gate added to retail's game description and join request, so mixed builds never exchange entities | Code |
| Actor channel | `crates/live/actor-net`, `crates/extensions/game-rules/src/actor_net` | A second host-to-client stream beside retail's, for what retail never replicates (AI posture, dialogue, mode state), with its own keys, budget and digest | Code |
| Creature entity | [creature-entity.md](../actor-net/notes/creature-entity.md) | Entity type 17 in a spare slot of retail's registry | Code |
| Co-op lockstep | `crates/live/coop`, `crates/extensions/game-core/src/coop_live.rs`, `coop_jip.rs`, `coop_look.rs` | Replaces retail's synchronous transport for campaign: a pad schedule with input delay, tick hashes, join by state transfer, look prediction for the view only | Code |
| Determinism traces | `crates/extensions/lockstep` | Ours. Proves two runs are the same tick by tick | Code |
| Spectator track | [replay-fidelity-spectator.md](../web/replay-fidelity-spectator.md), `crates/live/live-telemetry` | Ours. A keyframe-and-delta stream by game tick for the viewer; not gameplay | Code |
| Region placement | [host-halving.md](../live-server/dedicated-host/host-halving.md#region-placement-by-ping) | Ours. Picks the host region from measured pings | Code |

Three gaps matter for what follows.

- **The lifted netcode has no successor for distributed play.**
  [lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md#network-and-session)
  marks the group "not ported: all of it" and
  [sim-world-design.md](../../rewrites/sim-world/sim-world-design.md) replaces the
  update record with `TickInput`, lockstep and actor-net. Neither page
  says what replicates a 16-player match once the group is gone.
  [sim-rewrite.md](../../rewrites/sim-rewrite.md) still lists the protocol
  as staying in guest code, which the two newer pages contradict.
- **Retail trusts the client** for melee damage, the muzzle position and
  grenade throws. On a player-hosted console that was acceptable. On our
  host it is the main cheating surface.
- **The tunnel is TCP.** Retail's design assumes a datagram that is lost
  alone.

### Modernisation options

Every option keeps one rule: a host with default settings plays as
retail does, and each improvement is a host setting that a playlist can
turn on. `NetTuning::RETAIL` (new) holds retail's numbers the way
`Limits::RETAIL` holds its sizes. The Headroom column names the rows of
[sim-rewrite.md section 1](../../rewrites/sim-rewrite.md#1-goals-non-goals-done).

| # | Option | What changes | Feel and fairness | Cost here | Match the original | Headroom |
|---|---|---|---|---|---|---|
| 1 | Datagram transport | The tunnel carries unreliable datagrams end to end (QUIC datagrams or direct UDP to the host); WebSocket stays as the fallback | Removes stalls and bursts under loss. Nothing else changes | Small. `live-hle` tunnel and the host's listener; **S** that the hosting provider passes UDP | Exact: retail was built for lossy datagrams | None needed |
| 2 | Native server-authoritative replication | A Rust layer over the `World`'s stores replaces the lifted group: views, relevance, scheduler, codecs, events. Retail's rules are its default profile | None by itself. It is what every later row stands on, and what lets the lifted group go | Large. New crate beside `sim-world`; needs object, unit and player stores in Rust first | Default profile reproduces retail's relevance, periods, margins and trust. Prove against the lifted host with paired runs | `Limits` for slots and masks; handle widths internal; bounds from the map; tuning as named values |
| 3 | Host validation of client claims | The host checks reach and facing for melee, muzzle distance for fire, speed for throws, and refuses what cannot be | Closes the cheap cheats. An honest player sees no change | Small once row 2 exists; a hook on three lifted applies before then | Default on for ranked play only if paired runs show no honest refusal | Thresholds are named values |
| 4 | Server-side rewind | Inputs and fire events carry the client's tick. The host keeps a short ring of unit poses and tests the first tick of a shot against where targets were on the shooter's screen, capped (about 200 ms) | The largest fairness win: nobody leads by ping. The target can be hit just after reaching cover | Medium. Pose ring from the Rust unit store; the first-tick test in the projectile kernel | Off by default: retail makes remote shooters lead. A playlist setting | Ring length and cap from `NetTuning`; kernels take a pose slice, not globals |
| 5 | Prediction with reconciliation | Inputs are numbered. The host acknowledges the last one applied; the client rewinds its own unit to the host's state and replays unacknowledged inputs | Ends the wide-margin teleport. The player's screen and the host agree to centimetres | Medium to large. Needs the unit movement kernel callable on one unit without the rest of the tick | Off by default. Retail's margin stays the `RETAIL` value | "Kernels take slices and a context, own no globals" is the requirement |
| 6 | Interpolation buffer | Remote units are drawn a fixed delay behind, between two host snapshots, in place of dead reckoning | Smooth remote motion under jitter. Adds the buffer to what you see, so it needs row 4 to stay fair | Small on the client once snapshots are tick-stamped (row 2) | Off by default: retail extrapolates | Delay is a setting, in ticks |
| 7 | Baseline delta compression | Fields are sent as deltas against the last snapshot the client acknowledged; keyframes recover loss | Less bandwidth per player; room for more entities per packet | Medium. The spectator track's keyframe-and-delta codec is the starting point | Invisible. Retail's "whole field or nothing" stays as the fallback encoding | Field tables come from the typed stores, so a new field is one row |
| 8 | Uncapped send rate | The host's budget ceiling and target packet size become settings; a dedicated host sends at the tick rate always | Fewer stale remote players in busy fights | Trivial in row 2. On the lifted host it is a write to retail's tuning block | A dedicated host already differs from a 2004 uplink; the ladder stays for player hosts | Budget and ladder are `NetTuning` |
| 9 | Higher tick rate | 60 Hz simulation | Halves input-to-photon and hit granularity | Large, and not ours to start: the sim must be rate-clean first ([sim-world-design.md](../../rewrites/sim-world/sim-world-design.md)); host CPU doubles | Off by default. Physics feel changes with rate; needs its own proof | "30 Hz, with the rate a parameter" |
| 10 | Bigger lobbies | More than 16 players and 1,024 entities | New modes | Row 2 with wider `Limits`, row 7 for bandwidth, relevance culling already in retail's design | Not retail by definition; separate playlists | No literal 16, no 16-bit player mask, no 10-bit entity index in the wire |
| 11 | Reconnect and mid-game join | A returning or new machine gets creations for the live world | Dropped players come back; backfill for long matches | Medium in row 2. On the lifted host it depends on probe P6 | Retail refuses; a host setting | Same view code as game start |

Host migration is not on the list. A dedicated host has no successor to
elect, and the lease ends the match if the host dies.

```
   now                 design                      build on the Rust World
 +---------+   +----------------------+   +-----+   +-----+   +-----+   +-------------+
 | 1       |   | 2: wire with ticks,  |   | 3 4 |   | 5   |   | 6 7 |   | 9 10 11     |
 | datagram|-->| input numbers, acks, |-->|     |-->|     |-->| 8   |-->| as the sim  |
 | tunnel  |   | Limits, NetTuning    |   |     |   |     |   |     |   | allows      |
 +---------+   +----------------------+   +-----+   +-----+   +-----+   +-------------+
```

### Recommended order

| Step | Do | Why here |
|---|---|---|
| 0 | Baseline on the lab Mac through `h2 lab` and the agent API's `net.replication`: bytes a second per client, the packet rate retail chooses, correction sets per minute, at 0, 50 and 150 ms | Every later claim needs a number to beat |
| 1 | Row 1, the datagram tunnel | Cheap, changes no game behaviour, and survives every later step |
| 2 | Design row 2 as a `sim-world` slice. Put tick stamps, input numbers and acknowledgements in the wire from the start, unused by the retail profile | The lifted group goes anyway. Rows 4 to 7 are settings on this wire, not rewrites of it |
| 3 | Rows 3 and 4 together: validation, then rewind | The first setting players feel. Both live in the same host-side hit path |
| 4 | Row 5, reconciliation | Needs the movement kernel isolated, which the sim port delivers later than the pose ring |
| 5 | Rows 6, 7 and 8 | Polish and bandwidth; each is small once 2 to 5 exist |
| 6 | Rows 9, 10 and 11 | Gated by the sim (rate-clean, `Limits`), not by the netcode |

Work on the lifted host beyond step 1 is thrown away when the group is
deleted, so rows 3 and 8 wait for row 2 unless a cheat or a bandwidth
complaint forces them earlier.

### Not verified

- Bits per axis of the position grid, and the precision it gives on the
  largest map.
- Whether a lost entity update re-marks its fields from the
  acknowledgement mask, and whether events are resent until acknowledged.
- The client's packet cadence to the host, and whether the control record
  carries any redundancy.
- The blend for remote bipeds and vehicles: its length and curve.
- What the host checks before applying a client's grenade release.
- The flag that raises the host's bandwidth ceiling.
- That in-game host promotion works end to end; it was read, not run.
- Paired runs: prediction margins and hit outcomes at fixed latency on
  the lifted host, which become the tests for the retail profile.

### Sources

Retail disassembly at the addresses given; this repository at the commit
above; the public accounts already cited in
[dedicated-host.md](../live-server/dedicated-host/dedicated-host.md#what-changes-for-the-player). No
leak-derived project was consulted.
