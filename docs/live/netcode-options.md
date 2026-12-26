# Netcode

Status: In progress. Option (b), a native replication layer, built in option (c)'s steps. Step 1 (the datagram path) is built. Step 2 is built to the point of a running layer over the `World`'s objects and players: the kernels, every codec, the entity client's fill, the entity table, a view per machine, packets with acknowledgements, events and the bridge from the stores, each kernel proved against the lifted body. The control client (retail's 32-slot client) and the unit parent-id gate are built. It does not carry play: the control producer and the state record's gate are built and not connected, and the receive side for creations, the correction appliers, the budget's driver, the session messages, retail's events client and the paired packet bytes are named gaps, so the lifted distributed server still carries every mode.
Code: `crates/engine/sim-net` (the layer), `crates/engine/sim-bridge/src/net_diff.rs` (the proof), `crates/live/live-proto/src/tunnel.rs`, `crates/live/live-hle/src/tunnel_host.rs`, `tunnel_client.rs` (the datagram path).
Switch: `H2_TUNNEL_UDP_LISTEN`, `H2_TUNNEL_UDP_PUBLIC` ([switches.md](../runtime/switches.md)); `sim_net::HostSettings`, all off.

A Rust layer replaces retail's distributed server: views, relevance and the priority scheduler, field codecs and events, over the `World`'s object, unit and player stores ([sim-world-design.md](../engine/sim-world/sim-world-design.md)). Retail's rules are the default profile and are proved against the lifted host; every improvement is a host setting a playlist turns on. The evidence for retail's behaviour is in [the netcode map](notes/2026-11-29-netcode-map.md).

| Option | What it is | Status |
|---|---|---|
| (a) Datagram tunnel | Unreliable datagrams end to end; WebSocket as the fallback | Built as step 1 |
| (b) Native replication layer | Rust over the `World`'s stores, retail's rules as the default profile | Chosen; being built |
| (c) Hybrid | (a) first, (b) beside the lifted group, modes switched one at a time | The order (b) is built in |

## Steps

| Step | Do | State |
|---|---|---|
| 1 | Datagram path beside the WebSocket tunnel | Built |
| 2 | The layer as a `sim-world` slice; the wire carries ticks, input numbers and acks | Built and proved piece by piece; the gaps below keep it from carrying play |
| 3 | Switch modes over, co-op first; delete the lifted distributed server group | The switch is `net_world::require_built`, which names what each mode lacks; no entry is deleted until a mode runs |

## The datagram path

Game datagrams go over UDP beside the authenticated WebSocket, so one lost
segment no longer stalls every later one. The wire and timings are in
[dedicated-host-ops.md](live-server/dedicated-host/dedicated-host-ops.md#datagram-path).

```
  client                                   host
    | WS hello  -------------------------->  |
    | <-------- hello + offer (ip, port, 16-byte token)
    | UDP token|probe ---------------------> |   binds the source to the peer
    | UDP token|datagram <================> |   game channels
    | WS control, actor, QoS <-----------> |   and every datagram when UDP is down
```

## The layer

```
  World stores ──> Target, ViewerPlayer ──> relevance ──> priority ──┐
                                            0xaa4d0       0xabac0    │
  NetTuning::RETAIL (0x678d0 defaults) ───────────────────────────── View::fill ──> envelope + streams
  NetLimits::RETAIL (rows, slot widths)          rate 0x78090/0x78150 ┘   budget
```

| Piece | Retail | Code | Proof |
|---|---|---|---|
| `NetTuning::RETAIL` | The network configuration defaults `0x678d0` (with `0x66db0`, `0x67090`, `0x67200`): 341 words from `0x4cece8`; entity rows at `0x4cef78 + type * 0x4c`; aim cone `0x4cece8` | `tuning.rs`, `retail_block.rs` | The lifted defaults write every word of the table |
| Relevance | `0xaa4d0`: 1 for the viewer's own unit; else `(range - nearest) / range`; a biped or vehicle in a player's aim cone (dot 0.994, zoomed 0.999) gets at least 0.95 (zoomed 1.0) | `relevance.rs` | 600 random cases, bit for bit, the type virtual and the position callee stubbed |
| Priority and period | `0xabac0`: fixed priority types; the own or marked unit; period between the type's two by relevance; three bands by time since the last send; a driven vehicle's bonus | `priority.rs` | 600 random cases: priority, relevance and period |
| Packet rate | `0x78090`: the highest ladder step a target-sized packet (payload + 45 bytes) fills; `0x78150`: the bits a rate takes | `rate.rs` | 400 random cases |
| View | A row per entity slot: created, flags, last sent; a packet takes entities by priority till full | `view.rs` | Unit tests; tie and misfit order is **S** until the packet differential |
| Correction | `0xa9f70` decides keep, set or blend from the position error: wide margin 3 (a vehicle 8) on the local pass, 2 (5) on the remote pass; tight margin 0.2, or 1.5 or 0.8 for a unit driven here. `0xaa260` mode 2 drops a blend part under a dead band (position 0.06, velocity 0.01, squared lengths) | `correction.rs` | 800 random cases against the lifted `0xa9f70` in session mode 4; the ray test it ends with is the bridge's `blocked` closure and is unit-tested only |
| Budget split | `0x78e60`: the ceiling is the link's upstream times 3/4 (large) or 1/2, capped, lifted to a share each inside the grace window; a sum over it scales every active stream by `(max(sum, ceiling) - even share) / sum`, floored | `budget.rs` | 600 random cases against the lifted body, its per-stream callee and rate stubbed to capture the shares |
| Bit stream | `0x1957d0`, `0x1959c0`, `0x195820` read; `0x194830`, `0x195720`, `0x1955d0` write; `0x194710` ends a marked span, keeping it or clearing back to its start. Least significant bit first; past the end nothing moves but the position | `stream.rs` | 300 random sequences of reads and writes, running off the end, against the lifted primitives; unit tests for spans |
| Type 6 fields (`game-engine-player`) | Decode `0x9b710`, encode `0x9b240` (vtable `0x4514e8`, slots 15 and 14): eleven fields, each a presence bit and a body; a requested field is written only if the packet keeps room for the presence bits after it, else it is taken back and its presence bit stays 0. Shows the frame (`0xb56e0` begin, `0xb5760` end) every type's encoder uses | `player.rs`, `frame.rs` | 500 decodes (encoded, noise and cut-short input) and 800 encodes (tight packets, extra reserve) against the lifted bodies |
| Type 7 fields (`game-engine-statborg`) | Encode `0x9bbf0`, decode `0x9bd40` (vtable `0x4516a8`): a field per player (16) and per team (8), each nine 16-bit words behind a presence bit; the update mask has a bit per row | `statborg.rs` (row counts a `Shape`) | Unit tests; **no differential yet** |
| Engine-globals fields, slayer and oddball (types 0 and 2) | Encode `0xa4ab0`, decode `0xa4e20` through wrappers `0x9a200`, `0x9a230`: five fields; the first is a set of 8 and 9-bit masks and nine 4-bit entries the decode checks | `globals.rs` | Unit tests; **no differential yet** |
| Tag writers | `0x984d0` picks by tag: 1 create `0x98620`, 2 delete `0x986d0`, 3 create with parents `0x98750`, 4 delete with parents `0x988f0`, 5 update `0x989f0`. Each opens a span, writes a 3-bit tag and 14-bit ids (`0xb5650`), tags 1, 3 and 5 a body from the entity manager (slot +0 creation, +0x14 update), and keeps the span only if the packet keeps `reserve` bits free. Parent chains write n-2 in 2 bits. The client bookkeeping (`0x98ac0`, `0x98b60`, `0x98bf0`) comes back as `Effect`s; the row state machine `0x99690` is not ported | `tags.rs` | Unit tests from the disassembly's field order; **no differential yet**; delete as the name of tag 2 is judged (**S**) |
| Game-type globals, ctf, king, territories, juggernaut (types 1, 3, 4, 5) | Encode `0x999f0`, `0x9a3a0`, `0x9a6e0`, `0x9aad0`, decode `0x99e10`, `0x9a530`, `0x9a8d0`, `0x9ac00`: the shared globals codec on the low five mask bits (extra plus the type's field count), then 6, 2, 17 and 1 own fields from mask bit 5; the decode is good when the shared one was (ctf also checks its f5 is -1 or 0 to 7) | `modes.rs` | Unit tests from the disassembly's field order and widths; **no differential yet**; fields are named by offset until their apply side is read |
| Unit fields (table entry 12), encode `0x9dfc0`, decode `0x9e520` | `unit.rs`, on `object.rs`. It runs the shared object encode `0xa69a0` (reserve `extra + 14`), then 14 own fields from mask bit 10: f10 two optional 4-bit values (`+0x90`, `+0x92`); f11 an entity id (`+0x94`, gated by `0x99640` when the caller passes a manager) and a 5-bit value (`+0x98`); f12 a unit vector in 17 bits (`+0x9c`, `0x194bc0` through the cube-face quantizer `0x24f590`, tables `0x47534c`, `0x475480`); f13 5, 3 and 3 bits, each value + 1 (`+0xa8`, `+0xaa`, `+0xab`); f14 to f17 four of (`0xaa8e0` 9-bit id code of `+0xac + 0x10 i`, 4 bits of the word at `+0xb0 + 0x10 i`, value + 1); f18 to f21 four of (8 bits at `+0xb2 + 0x10 i`, 11 bits at `+0xb4 + 0x10 i`, a float times `[0x45e268]` in 7 bits at `+0xb8 + 0x10 i`); f22 16 raw bits (`+0xec`); f23 a flag bit (`+0xee`) and two floats times 63 in 6 bits (`+0xf0`, `+0xf4`). The base's snap flag is the caller's, since the unit's vtable slot 33 (`0x9bed0`) returns 0. Slot ids are found by `bsearch` in the sorted id list at `[0x4e0350]`. A field the codec marks skipped (`0x9e1c3`) is taken back without a dropped mark (`Frame::skip`). | Unit tests from the field order and widths; `the_unit_encode_matches_the_lifted_one` and `the_unit_decode_matches_the_lifted_one` in `net_diff.rs`, floats within a few ulp |
| Direction code (`0x24f590` encode, `0x24f6b0` decode, `0x194bc0` write) | A unit vector in 17 bits: face (20 dodecahedron faces, picked by octant and the table at `0x475a70`) in the top 5, then two 6-bit plane coordinates; the face tables are at `0x475340` and `0x475480`. The octant bit is `!(x > 0)`. Decode normalizes through `0x30bf0`; a face of 20 or more is refused | `quantize.rs`, `quantize_tables.rs` | Unit tests; `the_direction_code_matches_the_lifted_one` and `the_direction_decode_matches_the_lifted_one` (all 20 x 4096 codes) |
| Shared object fields (`0xa69a0`, `0xa6d50`) | Ten fields: f0 a bit (`+0x4d`); f1 position, 3 x 16 bits on the BSP-leaf grid (`0x86d20`, snap tries 14 neighbour cells at `0x47fe88`); f2 up (default bit or a 17-bit direction) and forward's roll in 8 bits; f3 to f5 magnitude-and-direction vectors (7 bits; log scale 10 bits; 8 bits); f6 and f7 8-bit scaled values and a bit; f8 4 bits and 16 x 3 bits; f9 a 5-bit count and two words. The decode is good when the position is finite, forward and up are orthonormal to 1e-3 and the counts are 16 or less | `object.rs`, `space.rs`, `vector.rs` | Unit tests; `the_object_encode_matches_the_lifted_one` and `the_object_decode_matches_the_lifted_one`, forward, velocity and angular within a few ulp (host `sin`, `cos`, `atan2` and `exp2` against the FPU) |
| Generic, vehicle, turret; item; projectile; weapon | The type table at `0x4797b0` has 46 entries; each vtable's slot 0 returns the type number, slot 1 the name, slots 14 and 15 encode and decode, slot 33 the position-snap flag. Generic (`0x452030`), vehicle (`0x4520f0`) and turret (`0x452788`) share encode `0xa3cd0` and decode `0xa0960`: the object fields on the low ten mask bits and nothing else, snap only if the caller says (slot 33 `0x9bed0` is false). Item (`0x451f68`, encode `0xa04f0` through core `0xa0540`, decode `0xa0520` through `0xa0640`) and projectile (`0x452210`, `0xa1250`, `0xa1350`, the same code inline) add f10 at mask bit 10, a bit at `+0x90`, and always snap (slot 33 `0x24dc40` is true). Weapon (`0x452568`, `0xa2470`, `0xa26d0`) is the item's fields, then f11 4 bits at `+0x94`, f12 5 bits of the word + 1 at `+0x96`, f13 an 8-bit and an 11-bit word and a float times 126 in 7 bits at `+0x98`, `+0x9a`, `+0x9c`; its decode is good only with f12 at -1 or 0 to 8. Each adds its field count to the caller's reserve | `kinds.rs` | Unit tests; `net_diff.rs` runs the lifted encode and decode of generic (all three vtables), item, projectile and weapon |
| Aim code (`0xab5e0` encode, `0xab700` decode) | A present bit, two 4-bit strengths (`max(v, 0) * 15`), a 14-bit entity id and an optional 5-bit value; absent it is one 0 bit. Its callers are `0xa29e4` and `0xab21c` | `aim.rs` | Unit tests; `the_aim_encode_matches_the_lifted_one` and `the_aim_decode_matches_the_lifted_one` |
| Device (type 16), `0xa41b0` encode, `0xa4320` decode | `device.rs`, on `object.rs`. The object fields on the low ten mask bits (reserve `extra + 2`, snap only if the caller says: slot 33 is `0x9bed0`, false), then f10 and f11 of mask bits 10 and 11, each a float times 16383 in 14 bits (`+0x90`, `+0x94`); read back as `v / 16383`, 0 as 0 and 16383 as 1. The decode is good when the object part was and the stream did not overrun | `device.rs` | Unit tests; `the_device_encode_matches_the_lifted_one` and `the_device_decode_matches_the_lifted_one` |
| Breakable surface group (type 8), `0x9cef0` encode, `0x9cfa0` decode | One field, mask bit 0: 32 raw bits from the record's first word. The decode is always good and does not look at the stream | `device.rs` | Unit tests; `the_breakable_encode_matches_the_lifted_one` and `the_breakable_decode_matches_the_lifted_one` |
| Range errors | A value past its field's width is logged and its low bits go out (`0xb66f0` formats, `0x195720` keeps the low `n`); retail compares unsigned, so a negative one is past it. The layer logs each field once. This holds for the weapon, the aim code and every event codec; the player, globals, object and unit codecs still refuse such a value with a named `FieldRange` | `range.rs` | `the_weapon_encode_matches_the_lifted_one` runs values past their widths against the lifted body |
| Events, the 26 types' payload codecs (slots 9 and 10 of each definition; the table in [ai-networking.md](actor-net/notes/ai-networking.md)) | `events.rs`. Every field goes out, with no mask: widths from 1 to 32 bits, entity ids as the 9-bit position in the sorted id list plus one (`0xaa8e0`), positions on the BSP-leaf grid (`0x86d20`, 12, 13 or 16 bits, snapped for the projectile, impact and weapon effects) or on a fixed 10-either-way grid for the muzzle (`0x86f10`), directions in 17 bits, raw 16 and 64-bit blocks, quantized fractions (decode `v * k / top`, the top value being `k`). 22 distinct pairs serve the 26 types: the three vehicle-seat events share one, put away and drop share one, and reload, flip and device touch write and read nothing. Verdicts: weapon effect, grenade throw, melee start (1 or 2), weapon pickup, put away or drop, weapon fire (also its aim) and grenade release judge their values; the rest accept anything. A direction naming a face of 20 or more, which retail decodes from whatever follows its table and accepts, is flagged `bad_face`; the decode reads on and the caller refuses the event | `events.rs` | Unit tests; `net_diff/events.rs` runs the encode and the decode of every pair on the lifted body |
| Packet selection | `0x97ab0`: each of the view's three clients with pending rows fills 20-byte candidates (at most 2000), `qsort` (`0x321460`) by priority descending (`0x97a80`), the first 256 tried: one whose estimate exceeds the bits left is passed over, the writer takes the rest and the count it really wrote is subtracted; it ends at zero | `candidate.rs`, `View::fill` | Unit tests; the sort is Microsoft's quicksort written from its algorithm (**S**): ties need a paired run |
| Control client (view `+0x14`, vtable `0x450c94`) | 32 slots a machine, each with a pending bit and a send time for a control record (`0x34` bytes: yaw 13 bits, pitch 12, two 5-bit axes, counts, flags, an aim code) and a unit state record (`0x40`: id, position on the 16-bit grid, orientation, velocity clamped to 350, angular velocity clamped to 30). Gather `0x8b890` (priority from the age: past `0x4cf47c` the stale priority, else a line in the manager's relevance by whether the slot is past the manager's age; estimate `8 [+ 0x32] [+ 0x71]` bits), write `0x8b9e0` (1, the slot in 5 bits, a bit and the control record, a bit and the state record; taken back when fewer than the reserve is left, else the pending bits cleared and the time stamped), read `0x8bbd0`, the records' writers `0xaaef0`, `0xab7f0`, readers `0xab2f0`, `0xab960` and their validators `0xab510`, `0xab9f0` (with `0xa74c0`) | `control.rs`; the packet builder writes a slot behind tag 7 ([`TAG_CONTROL`](#not-verified)) | Unit tests; `net_diff/control.rs` runs each against the lifted body (written, not yet run) |
| Control producer (`0x69a00`, `0x69b50`) | After each tick the host packs every player's tick record (an entry of `0x5c` bytes, a control of `0x7c`) into a `0x34`-byte forwarded record and stores it in the area of every client peer (kind 4): entries for the slot's index, from every machine but the player's own and only for a player with a unit; controls at the index plus `0x10`. The packers: `0x823d0` takes the four floats, four button bits, the unit's weapon words (`+0x210`, `+0x240` of its object) and whether it moves; `0x824d0` takes the facing from the vector as `atan2` (a negative yaw gets a turn), the axes, the flags and the weapon words. `0x84990` finds the machine's peer (by address, or the first host peer in network modes 3 and 5), takes its received record (bit in the area's `+0x14` mask), unpacks it (`0x825e0` over `0x14d040`, the tied handle through `0xa58d0`) and stamps the tick; the entry stands as the answer while the stamp is under 2 s old and `0x14d0a0` finds its floats finite, its fractions and axes in range, its weapon indices in range and its trigger values in `0..=1` The receive side takes the state records the area holds beside the controls (mask `+0x71c`, `0x40` bytes a slot from `+0x720`): the local controls' phase `0x69110` takes each one for a slot of kind 4 whose peer (`0x6ad40`, by address) has it, clears its bit, and when `0xab9f0` accepts it hands it to `0x82980`. That gate finds the object by the tied lookup `0xa58d0`, needs a type of 0 or 1 that is the player's own (its `+0x13c`, and bit 2 of `+0x10a` clear) or sits in a unit that is (`+0x248`), with no parent; it then decides with `0xa9f70` (the pass 2) and applies with `0xaa260` | `producer.rs`: `close_entries`, `close_controls`, `pack_entry`, `pack_control`, `unpack`, `valid`, `newest`, over `Entry`, `Control`, `Forwarded` as retail's bytes; `apply.rs`: `apply_states`, `apply_state`, `gate`, `by_address`, over `Area`'s `states_received` and `states`. The world answers both through `net_world::WorldUnits` (`Units`: the weapon words, `0x1a1d55`, `0x82d20`, the player's unit, `0xa58d0`) and `WorldReceiver` (`Receiver`: the object's facts, the tied lookup, the decision's facts), over the objects and players stores | Unit tests; `net_diff/producer.rs` runs each against the lifted body, `WorldUnits::{tail, moving}` against `0x82d20` and `0x1a1d55` on one forest of objects and the state loop against `0x69110` and the gate against `0x82980` (written, not yet run); the facing's angles are compared within 4 ulps, the host's `atan2` beside the x87 |
| Envelope | Retail's channel has a sequence and an ack mask (`0x95e40`, `0x96360`) | `wire.rs`: sequence, ack, 32-bit mask, tick, input number; slot widths from `NetLimits` | Unit tests |
| Entities fill | `0x98150`: a row in state 1 makes tag 1, or tag 3 with the chain `0x89d20` when the table flag 8 is set; a live row the machine's delete word covers makes tag 2 (tag 4 with a chain); any other live row with a dirty mask makes tag 5; each stands only if its priority (every member's, for a chain) is over 0; bits are `14 n + 2 [n over 1] + the bodies + 3`; the array stops at `max` | `fill.rs`, behind the `Manager` trait (slots 3, 8 and 9 of the entity manager, `0x89d20`) | `the_entity_fill_matches_the_lifted_one`: 500 scripted row sets, the manager and chain stubbed, client, priority, bits, tag and row of every candidate |
| Event priority | `0x8b2a0` (rows `0x4ced60`, stride `0x14`: fixed priority, an interval, the range, the priority at relevance 0 and at 1): a fixed row takes it; else `relevance * (high - low) + low`, or `low` when the span is not over 0; not ready means not sent | `event.rs`, `NetTuning::events` | Unit tests; **no differential yet**; the readiness checks are the caller's (**S**) |
| Replicator | The entity table (rows with salted ids: 10 bits of row and 4 of salt on the retail table's wire, as many row bits as the table needs on a wider one, `tags::IdWire`), groups (`create_group`: a head created by tag 3 and deleted by tag 4 with every member, the members left out of the fill, retail's table flags 8 and 0x10), a view per machine with a row state (absent, creating, live, deleting), dirty and in-flight masks, the machine's players, an event queue and a packet counter; `step` gathers, orders (`candidate::select`), writes (`tags::write`) and stamps the header; `receive` settles what each packet carried: acknowledged creations go live, a packet passed over by a newer acknowledgement is lost and its rows and events go back | `replicate.rs` | Unit tests: create, ack, update, delete and free, loss and resend, a tight packet, a parent created with its child, an event, the wire round trip, limits and settings by name |
| Bridge | `Target` and `ViewerPlayer` from the `World`'s stores: an object is an entity by `entity_type` (the jump table at `0xb5990`: biped 9; vehicle 12, or turret 15 as a child; weapon 14, none when carried; equipment and garbage 10; projectile 13; scenery whose definition says so and crates 11; machines and controls 16), its bound centre the place, a vehicle's driver the `driven` flag, its parent the entity parent; a changed body marks the shared fields dirty, and a capture of the unit, item, weapon or projectile marks the own fields that moved (`net_world/capture.rs`); a gone object is deleted; every other entity type has a writer too: a device's fractions `set_device`, and `NetWorld::attach` overrides the mapping, and the engine globals, game-engine player, statborg and breakable group from a `Record` the owner of that state gives (`set_record`, `net_world/records.rs`), so no registered type panics at the body; a remote machine's players are its viewers, the host's own are not a view | `sim-bridge/src/net_world.rs` | Unit tests over a synthetic objects table and players pool; the captures' field rules from the disassembly of `0x9d450`, `0xa02e0`, `0xa1f70`, `0xa0be0`, **no paired run yet** |

The differentials need the base XBE (`H2_XBE`) and pass without it
(`crates/engine/sim-bridge/src/net_diff.rs`, the pattern of
`lifted_diff.rs` for pure kernels).

### Not built, by name

| Gap | Retail | Needed for |
|---|---|---|
| Receiving creation and deletion | `0x8a460`; the writers are built (`tags.rs`) | Join and relevance in and out |
| Events client | Retail's events client (the 26 types' definitions, queue `0x8b4d0`, per-machine mask dispatch `0x89e70`, priority `0x8b2a0`, writer `0xb5a70`) is not the 32-slot client: those slots are the control client above. The layer's event record (a 3-bit tag 6, the type in 5 bits, the payload), its resend on a passed-over acknowledgement and its 10 s expiry are our design until the events client's writer, its reader and the apply routines (slot 11 of each definition) are ported, with the readiness checks of `0x8b2d6` | Fire, damage, melee, pickups |
| Control producer | The forwarding, the packers, the unpack, the newest control and the receive side's gate for a state record are built (`producer.rs`, `apply.rs`), and the world answers the packers' callees (`net_world::WorldUnits`) and the gate's (`WorldReceiver`). What the stores do not hold is a `UnitEnv` or `ReceiveEnv` the caller gives, each answer a `logging::gap!` in `NoUnitEnv` and `NoReceiveEnv`: a weapon definition's trigger and magazine records, a rigid body's velocity (`0x1d09d0`), the moving test's two thresholds, the entity rows' flag byte, the network mode, `0xaa970` (a controller drives the object here), the session byte `0x4e6948 + 0xc`. The applier `0xaa260` for a set or a blend (`0xaab40`, `0xaaca0`) and the decision's ray test are not ported: a kept transform needs nothing, any other mode is a named gap and the update is dropped | Remote players |
| Budget's driver | The per-machine pass `0x78ac0` (every `config + 0x148` ms): for each of 15 machine records (stride `0x528` from `session + 0x534`, each with a connection record of `0xf8` bytes from `[0x4d87d4]`) it refreshes the stream's open and large-link flags, calls `0x78e60` when a stream is closed, tests the channels' queues, then sorts the machines by a score `0x7a2a0` through `0x13de30` and sets each stream (`0x79600`, `0x79c00`); the stream ladder's source (`config + 0x9c`). Read from the first 0x3a0 bytes; not ported, because it is built on the session's connection records, which this layer does not own | Rates per view |
| Correction's appliers (the blend `0xaaca0`, the set `0xaab40`, the ray test at the end of `0xa9f70`) | Retail applies the decision through object methods | Prediction |
| Session messages | 45 types, `0xac800` to `0xb2cc0` | Connect, join, host election |
| Shared leftovers | The shared record's region and constraint states and the two vitality bits are sent as zeros. The weapon definition facts (`+0x290`, `+0x2c0`, `+0x2c4`) are a `Definitions` the caller gives; without it a weapon capture panics by name. (The unit's parent id is gated per machine as retail's `0x99640` does: the row must hold the id and, allocated (table flag 4, set by `0x89cc0`), be live on the machine (state 3) and not marked for deletion (flag 2); `replicate::row_gate` passes it to `Bodies::create_body_gated` and `update_body_gated`.) | Bipeds in vehicles, weapons, equipment, projectiles |
| Manager's own priority calls | Slots 3, 8 and 9 of the entity manager (creation relevance `0x8a460`); the layer answers them with `0xabac0` on the entity's last place (**S**) | Exact creation and deletion order |
| Which creations are groups | Retail makes a chain when a creation names several entities at once (`0x894c0`: head flag 8, the rest flag 0x10, links in `+0x48`); the layer does it for `create_group` and sends tag 4 for the head's deletion. The bridge creates every entity alone (an attachment is the layer's parent link, which creates the parent first and is deleted by tag 2), because which retail creations make chains is not read | A weapon or rider created with its carrier |
| Packet bytes against the lifted host | The whole of `0x97ab0` and the tag writers `0x984d0` on lifted memory with the real manager and chain; the fill and the pieces under it are paired, the writers are unit-tested only. Retail writes each client's records as a stream of its own; the layer writes one stream, a 3-bit tag in front of each record (1 to 5 the entity writers, 6 an event, 7 a control slot), so the bytes are not retail's until the streams are split and paired | Proof that the layer's packets equal retail's |

Until each is built the lifted group carries play; nothing on the layer
falls back to it.

## Host settings

`sim_net::HostSettings::RETAIL` has every setting off, and default play is
retail's. Each is a seam: the envelope already carries what it reads.
Turning one on panics with its name (`HostSettings::require_built`).

| Setting | What it does | Reads |
|---|---|---|
| `validation` | The host checks melee reach and facing, muzzle distance, throw speed. Retail trusts the client (**E**) | Events |
| `rewind` | A shot is tested against the targets where the shooter saw them, capped at about 200 ms | Tick stamp, a pose ring |
| `reconciliation` | Numbered inputs; the client replays the unacknowledged ones | Input number, acks |
| `interpolation` | Remote units drawn between two tick-stamped snapshots | Tick stamp |
| `delta` | Fields as deltas against the last acknowledged snapshot | Acks |

The send-rate ceiling and target packet size are `NetTuning` values, not
settings. Higher tick rate, lobbies past 16 players and reconnect are
gated by the sim and by `Limits`; the layer takes its sizes from
`NetLimits` (view rows, slot widths) so a wider lobby is a value. An entity
table of up to 2^28 rows is a `NetLimits::entities` value: the id's row field
is `index_bits(entities)` wide on the entity writers (10 for retail's 1,024,
so the retail profile's wire is retail's), and the codecs that name an
entity beside them (events, aim) write retail's 10 bits and panic by name for
a row past 1,023 until they take the width.

## Online co-op

`net_world::require_built(Mode::Coop)` is the switch: it panics naming what co-op still needs, and nothing falls back to the lifted group.

Co-op is the first mode to move (step 3). Today it is synchronous: every
machine runs scripts, cutscenes, AI and physics from the same input
([live-coop.md](coop/live-coop.md), sections 10 to 14; **Code**:
`crates/live/coop`). Moving it onto the layer is the distributed model on
a campaign level.

| Need | Retail or today | What it takes |
|---|---|---|
| AI replication | A distributed client skips AI (`0x1c83c0`); bodies are unit entities, firing and melee are events. Live adds the actor channel (`crates/live/actor-net`) | Bodies and events through the layer; actor-net beside it |
| Scripts, cutscenes, checkpoints, devices | No replication; every machine runs them | A replication design of their own. The largest gap |
| Host migration | A client promotes its replica world in place (`0x6aee0`, `0x89a20`) | AI and script state must restart from replicated bodies or be replicated whole |
| Late join | Refused once a game starts (`0x62fe0`, `0x63e00`) | Creations for every live entity plus script and checkpoint state (`crates/extensions/game-core/src/coop_jip.rs` does it for lockstep) |

## Switching modes

`net_world::require_built(mode)` is the one place a mode moves onto the layer. Until it returns, the lifted group serves the mode and its entries stay in the image: `boot` refuses to start when a pruned entry has no replacement in the live profile ([lift-pruning.md](../recompiler/emit/lift-pruning.md)), and no hook yet answers them. No entry is marked `replaces_guest()` and no mode is switched, because each named gap above is a path the lifted group still serves and nothing falls back to it: the layer has no receive side for creations (`0x8a460`), no connected control producer or correction appliers, no budget driver, no session messages and no events client, and co-op has no script, cutscene or checkpoint replication.

| Entries to mark replaced when the layer carries play | Address |
|---|---|
| The update record and its apply | `0x682e0`, `0x683a0`, `0x684e0`, `0x698e0` |
| Network pre and post update | `0x8df50`, `0x8dfc0` |
| Entity creation request, replicated object creation | `0x8a460`, `0xa5a60` |
| Game event send | `0xa7c50` |
| The fill, packet builder and writers | `0x98150`, `0x97ab0`, `0x984d0` |
| Relevance, priority, rate, budget | `0xaa4d0`, `0xabac0`, `0x78090`, `0x78150`, `0x78e60` |

Order: co-op first (the campaign's gaps are the largest), then each distributed game type on the rules engine; the entries go once the last mode runs without them.

## Not verified

- Whether the hosting provider passes UDP.
- Retail's order on equal priorities: it is the C library's `qsort` (`0x321460`), whose algorithm is assumed to be Microsoft's classic quicksort and has not been read.
- The stream ladder's source block and the budget's numbers (`0x78e60`).
- Paired packet runs of a scripted tick sequence on the lifted host: the fill is paired; the tag writers and the packet builder are not, so the order of equal priorities and the bits a writer takes are unproved at packet level.
- The own-field captures (`net_world/capture.rs`) are read from the disassembly and unit-tested; none is paired against the lifted slot 27 yet, and the float step of the unit's desired aim (`0x45dbdc`, 1e-4) and the weapon's `0x100f00` are read, not run.
- The entity manager's three priority calls (slots 3, 8, 9): the layer's `0xabac0` answer is a supposition (**S**).
- The layer's event wire, the resend rule (a packet passed over by a newer acknowledgement is lost) and the expiry of a waiting event (10 s) are our design, not retail's: the events client is not ported.
- `TAG_CONTROL` (7) and the one-stream packet are the layer's: retail writes each client as a stream of its own. A control slot is not resent when its packet is lost (retail clears the pending bit on the write too).
- The control client's manager answers (a slot's relevance and age limit, vtable `+4` of `client + 0xc`) are values the bridge sets (`Machine::control_probe`, default relevance 1 and limit 0); retail's manager is not read.
- `net_diff/control.rs` is written from the disassembly and has not been run: the records, the writer, the gather and the reader against the lifted bodies.
- The meaning of table flags 1 and 2 in `0x99640`: flag 4 is read as "allocated" (`0x89cc0` sets it with the salt bump) and flag 2 as "marked for deletion"; flag 2's setter is not read.

## Related

- [notes/2026-11-29-netcode-map.md](notes/2026-11-29-netcode-map.md): retail's netcode read from the image.
- [dedicated-host.md](live-server/dedicated-host/dedicated-host.md), [dedicated-host-ops.md](live-server/dedicated-host/dedicated-host-ops.md#host-tunnel): the host and its tunnel.
- [live-coop.md](coop/live-coop.md), [live-coop-join.md](coop/live-coop-join.md): campaign co-op as built.
- [ai-networking.md](actor-net/ai-networking.md): host-run AI and its probes.
- [lifted-to-rust-map.md](../engine/sim-bridge/lifted-to-rust-map.md#network-and-session), [sim-rewrite.md](../engine/sim-rewrite.md): where the network group stands.
