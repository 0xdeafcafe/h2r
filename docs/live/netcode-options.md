# Netcode options

Status: Design. Options for what carries distributed play once the lifted netcode goes; nothing here is decided.
Code: none yet. Today's carrier is the lifted distributed server over `crates/live/live-hle/src/network/tunnel.rs`.
Switch: none.

Today the lifted retail distributed server runs unchanged over the WebSocket tunnel, and nothing in Rust replaces it. Three routes lead on from that. The rule for all of them: a host with default settings plays as retail does, and each improvement is a host setting a playlist can turn on. The evidence for every row is in [the netcode map](notes/2026-11-29-netcode-map.md).

| Option | What it is | Replaces the lifted group | Cost | Changes for players |
|---|---|---|---|---|
| (a) Datagram tunnel only | Unreliable datagrams end to end (QUIC datagrams or direct UDP to the host); WebSocket stays as the fallback | No | Small | No stalls under loss; nothing else |
| (b) Native replication layer | A Rust layer over the `World`'s stores: views, relevance, scheduler, codecs, events. Retail's rules are the default profile; host settings turn on the rest | Yes | Large | None by default; each setting below is opt-in |
| (c) Hybrid | (a) now; (b) built beside the lifted group and switched on per game type once its profile matches retail | Later, per mode | Large, staged | As (a), then as (b) mode by mode |

## Option (a): datagram tunnel and baseline

The tunnel carries retail's datagrams inside WebSocket frames, so over TCP: one lost segment stalls every later datagram (**Code**: `tunnel.rs`, `tunnel_host.rs`, `tunnel_client.rs`). Retail's channel assumes a datagram that is lost alone (**E**: sequence numbers and an acknowledgement mask, `0x96360`).

| Part | Detail |
|---|---|
| Change | The transport in `crates/live/live-hle` and the host's listener. No game code changes |
| Cost | Small. Whether the hosting provider passes UDP is **S**; a one-host probe settles it |
| Baseline | `h2 lab` with the agent API's `net.replication`: bytes a second per client, the packet rate retail chooses, correction sets per minute, at 0, 50 and 150 ms. Every option needs a number to beat |
| Survives | Every later option: (b) reuses the transport |

## Option (b): native replication layer

A Rust layer replaces views, the relevance and priority scheduler, the field codecs and the events. It stands on object, unit and player stores in Rust ([sim-world-design.md](../engine/sim-world-design.md)), so it follows the sim port. `NetTuning::RETAIL` (new) holds retail's numbers as `Limits::RETAIL` holds its sizes. The wire carries tick stamps, input numbers and acknowledgements from the start, unused by the retail profile, so each setting is a change of settings and not of the wire.

| Setting | What it does | Cost | Match the original | Depends on |
|---|---|---|---|---|
| Host validation | The host checks reach and facing for melee, muzzle distance for fire, speed for throws. Retail trusts the client for all three (**E**) | Small once the layer exists | On for ranked only if paired runs show no honest refusal | Layer |
| Server rewind | Fire events carry the client's tick; the host keeps a short ring of unit poses and tests a shot's first tick against where targets were on the shooter's screen, capped at about 200 ms. Retail has no rewind (**E**) | Medium | Off by default; a playlist setting | Layer, validation |
| Prediction with reconciliation | Inputs are numbered; the host acknowledges the last applied; the client rewinds its unit to the host's state and replays the rest. Retail sets a position past a wide margin and replays nothing (**E**) | Medium to large | Off by default | Movement kernel callable on one unit |
| Interpolation | Remote units are drawn a fixed delay behind, between two tick-stamped snapshots, in place of dead reckoning | Small on the client | Off by default | Layer; rewind, to stay fair |
| Delta compression | Fields as deltas against the last acknowledged snapshot; keyframes recover loss. Retail sends a field whole or not at all (**E**) | Medium; the spectator track's keyframe-and-delta codec is the start | Invisible | Layer |
| Send rate | The host's budget ceiling and target packet size become settings; a dedicated host sends at the tick rate always. Retail's ceiling is about 120 kbit/s for the whole host (**E**) | Trivial in the layer | A dedicated host already differs from a 2004 uplink | Layer |

Higher tick rate, lobbies past 16 players and reconnect are gated by the sim and by `Limits`, not by the netcode; see the map's rows 9 to 11. Work on the lifted host beyond option (a) is thrown away when the group goes, so validation and the send rate wait for the layer unless a cheat or a bandwidth complaint forces them earlier.

## Option (c): hybrid

| Step | Do |
|---|---|
| 1 | Option (a), with the baseline |
| 2 | Design the layer as a `sim-world` slice with the wire above; run it against the lifted host in paired runs at fixed latency until the retail profile gives the same margins and hit outcomes |
| 3 | Switch game types over one at a time; the lifted group serves the rest |
| 4 | Delete the lifted group when the last mode is across |

The cost is two netcodes alive at once, and a session is one or the other for its whole life. The gain is that no mode waits on another.

## Online co-op

Campaign co-op with AI on the host matters most to the owner. It needs the distributed model on a campaign level, which no option above provides by itself. Campaign co-op today is synchronous: every machine runs scripts, cutscenes, AI and physics from the same input ([live-coop.md](live-coop.md), sections 10 to 14; **Code**: `crates/live/coop`). Distributed multiplayer is the other model ([ai-networking.md](../game/ai-networking.md)).

| Need | Retail or today | What it takes | Label |
|---|---|---|---|
| AI replication | A distributed client skips AI (`0x1c83c0`); a biped body is a unit entity, firing and melee are events (**E**). Live adds the actor channel for posture and dialogue (`crates/live/actor-net`) | Bodies and events through the layer; actor-net kept beside it. Creatures use entity type 17 in a spare registry slot. Whether a host-made biped with no player reaches a client is probe P1; whether a client can show an actor's fire is P3 | E, Code, S |
| Scripts, cutscenes, checkpoints, devices | No replication; every machine must run them (live-coop.md section 3) | A replication layer of their own, or the host running them and clients applying results. Neither exists. This is the largest gap | Design |
| Players and prediction | A client predicts its own unit and takes the host's state past a margin (**E**) | Unchanged under the retail profile; reconciliation matters more here because AI shoves players | E |
| Host migration | Retail promotes a client's replica world to authority in place: free its views, world mode 4, promote the entity database, objects and players (`0x6aee0`, `0x89a20`) | Works only because every client already holds every object. A promoted client has no AI state, since clients skip AI, so AI must restart from replicated bodies or be replicated whole. Script state has the same question. In-game promotion was read, not run | E, S |
| Late join | Refused once a game has started (`0x62fe0`, `0x63e00`). A new view is filled by creations for every live entity (probe P6) | Creations for every live entity plus script and checkpoint state. Synchronous co-op already joins by state transfer (`crates/extensions/game/src/coop_jip.rs`); a distributed campaign needs the same transfer of script state | E, S, Code |
| Dedicated host | The host has no local player; the lease ends the match if it dies, so no successor is elected | Migration only matters for a player-hosted campaign | Design |

Which options serve co-op:

| Option | Co-op effect |
|---|---|
| (a) | Helps both models; no new capability |
| (b) | Required for AI replication to scale beyond retail's 16 players and 1,024 entities; the place migration and late join are written once, over the `World` |
| (c) | Co-op can move to the layer before multiplayer game types, or after; the choice is open |

The open question under all of this is whether campaign co-op stays synchronous (cheap, proven, every client pays the AI cost, one slow machine gates every tick) or moves to the distributed model (AI cost only on the host, but scripts need a replication design first). [ai-networking.md](../game/ai-networking.md) states why synchronous holds for campaign today.

## Not verified

- Whether the hosting provider passes UDP.
- Bits per axis of the position grid, and the precision it gives on the largest map.
- Whether a lost entity update re-marks its fields from the acknowledgement mask.
- What the host checks before applying a client's grenade release.
- That in-game host promotion works end to end.
- Whether a distributed client can run campaign scripts from host results.
- Paired runs at fixed latency on the lifted host, which become the tests for the retail profile.

## Related

- [notes/2026-11-29-netcode-map.md](notes/2026-11-29-netcode-map.md): retail's netcode read from the image, and the rows these options come from.
- [dedicated-host.md](dedicated-host.md), [dedicated-host-ops.md](dedicated-host-ops.md#host-tunnel): the host and its tunnel.
- [live-coop.md](live-coop.md), [live-coop-join.md](live-coop-join.md): campaign co-op as built.
- [ai-networking.md](../game/ai-networking.md), [ai-networking-budgets.md](../game/ai-networking-budgets.md): host-run AI and its probes.
- [lifted-to-rust-map.md](../engine/lifted-to-rust-map.md#network-and-session), [sim-rewrite.md](../engine/sim-rewrite.md): where the network group stands.
