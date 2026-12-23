# Netgame equipment state past retail's 100 entries

Status: Built.
Code: `crates/engine/engine/src/game_shared/netgame.rs` (`initialize`, `clear`, `reset`, `rebind`, `release`), `crates/engine/sim-bridge/src/netgame_equipment.rs` (`NetgameEquipment`), `crates/formats/map/src/limits.rs` (`Limits`). Tests: `crates/engine/engine/src/game_shared/netgame_tests.rs`, `sim_bridge::netgame_equipment::tests`, `map::limits::tests`.
Switch: none.

Each netgame equipment entry (`scnr+0x120`, the item and vehicle spawns)
has 8 bytes of spawner state, and each object it spawns keeps the entry's
index in its byte `+0xaf`. Retail sizes the state for 100 entries and reads
the byte signed. This engine sizes both by `map::limits::Limits::ENGINE`
(255 entries) and reads the byte unsigned, so a converted map with more
spawns (Halo PC's Ice Fields: 130) plays. A map with retail's counts plays
as on retail.

| | Retail | Here |
|---|---|---|
| Entries | 100 (`0x15acf4`) | `Limits::ENGINE.netgame_equipment`, 255 |
| State array | `G+0x7dc`, inside the game engine globals (`G` is `[0x4e9ae8]`) | `G+0xc9c` (`netgame::STATE`), the same allocation grown past retail's `0xc9c` bytes |
| Object byte `+0xaf` | `i8`, -1 none | `u8`, `0xff` none (`guest_layout::object::netgame_entry`) |
| Editors' limit | 100 | `BlockDef::max_count` = `Limits::ENGINE` |

## How it works

```mermaid
flowchart LR
  init["0x157450 globals' allocation<br/>netgame::initialize"] --> nm["0x1574c0 new map (lifted)"]
  nm -->|"esi = G+0x7dc"| clear["0x15ace0<br/>netgame::clear"]
  rr["0x157ae0 round reset (lifted)"] -->|"edi = G+0x7dc"| reset["0x15ad30<br/>netgame::reset"]
  net["0x162060 (lifted)"] -->|"eax = G+0x7dc"| rebind["0x15adb0<br/>netgame::rebind"]
  row6["row 6, game_shared::update"] -->|"stack: G+0xc9c"| upd["0x15ae70 update (lifted)"]
  upd --> spawn["0x15aad0 spawner (lifted)"]
  del["object delete 0xb8540"] -->|"movsx of +0xaf"| rel["0x15b220<br/>netgame::release"]
```

1. `initialize` replaces the game engine row's initialize slot. It takes
   `0xc9c + 8 * entries` bytes of the game-state arena in one allocation,
   feeds that size to the arena's CRC, zeroes it and the side block, and
   sets `[0x4e9ae8]` and `G+0xc14`. The array is game state, so
   checkpoints, snapshots and co-op joins carry it with the globals.
2. `clear`, `reset` and `rebind` replace the three routines whose callers
   (all lifted) pass `G+0x7dc`. Each ignores that argument and works on
   `G+0xc9c`. `release` replaces the one routine that writes `G+0x7dc`
   itself, and takes the entry from the low byte of the sign-extended
   index the delete passes.
3. Row 6 (`game_shared::update`, retail `0x15c184`) passes `G+0xc9c` to
   the lifted update `0x15ae70`. The update hands it to the spawner
   `0x15aad0`, which hands it to its drop `0x15b1e0`. Those three take
   the array as an argument and run their loops to the scenario's count.
4. The spawner writes the index's low byte to the object (`0x15ac15`).
   Every reader of the byte is either replaced here or compares it with
   `0xff` (`0x159bb9`, `0x159f06`, `0x159f1e`), or copies it whole into
   an object's network creation record and back (`0x9d2d3`, `0x9d935`,
   `0xa03b2` to `0xa3f13`).

Behaviour beside retail's:

| Case | Retail | Here |
|---|---|---|
| Slots past the scenario's count after the set-up | handle 0 | handle -1, so an entry added to a running game starts with no object |
| A map with more entries than the limit | the walks write past the array | the update is skipped, named once (`netgame equipment: the map has N entries and the engine holds 255`), no items or vehicles spawn |
| An object whose byte is past the limit | (no such case) | `rebind` sets its byte to `0xff`; `release` writes no slot |

## Interfaces

| Point | Address | Signature | Body |
|---|---|---|---|
| `GAME_ENGINE_INITIALIZE` | `0x157450` | `fn() ret 0` | `netgame::initialize` |
| `NETGAME_STATE_CLEAR` | `0x15ace0` | `fn(state: esi) ret 0` | `netgame::clear_entry` |
| `NETGAME_STATE_RESET` | `0x15ad30` | `fn(state: edi) ret 0` | `netgame::reset` |
| `NETGAME_STATE_REBIND` | `0x15adb0` | `fn(state: eax) ret 0` | `netgame::rebind_entry` |
| `NETGAME_ITEM_RELEASE` | `0x15b220` | `fn(object: eax, index: stack 0) ret 4` | `netgame::release_entry` |

All five are `replaces_guest`, so the lift prunes their bodies. Their guest
call: the object delete `0xb8540` (`OBJECT_DELETE`). The arena's size
CRC `0x163ba0` is Rust (`guest_layout::game_state::allocate_record`, [game-state.md](../../hooking/guest-layout/game-state.md)). Rust readers of the array go through
`netgame::state_array`: Forge's spare clips and place at start
(`agent::forge::spare_clips::state`), the bots' pickup and clock reads
(`bots::guest::intel`).

## Rules and limits

- `Limits::ENGINE.netgame_equipment` is at most
  `map::limits::NETGAME_EQUIPMENT_MAX` (255): the object byte names
  entries 0 to 254 and `0xff` is none. More needs a wider field on the
  object, which every reader above would have to follow.
- The arena check in `initialize` is a panic: the arena (`0x3fe000`
  bytes, `0x123b63`) running out at start-up is a broken invariant.
- `h2 import halo1` (`convert::halo1::spawn_room`) and `Scenario::add`
  refuse an entry past `Limits::ENGINE`, naming the block and the limit.

## Evidence

| Fact | Label | Source |
|---|---|---|
| The globals are `0xc9c` bytes of the arena, size fed to `[0x4e608c]`, side block `0x27` dwords at `0x502258` | **E** | `0x157450` to `0x1574b0` |
| The set-up zeroes `0xc8` dwords, then sets -1 for the scenario's count; nothing on a client | **E** | `0x15ace0` to `0x15ad26` |
| The reset's gates, delete, handle -1, countdown 1, abandons 0 | **E** | `0x15ad30` to `0x15ada4` |
| The rebind walks mask `0x1e`, reads `+0xaf` with `movsx`, bounds `jl`/`jge` by the count | **E** | `0x15adb0` to `0x15ae6d` |
| The release writes `[0x4e9ae8]+0x7dc+8*index` outside a client and `0xff` to the byte | **E** | `0x15b220` to `0x15b267` |
| The only callers pass `G+0x7dc` | **E** | `0x1575a2`, `0x157b3e`, `0x16206c`, `0x15c184`; the release from `0x0b85d3` |
| No other code addresses `G+0x7dc` | **E** | the image's `dc 07 00 00` displacements: the rest are stack frames and the dialogue stride |
| The update, spawner and drop take the array as an argument | **E** | `0x15ae70` (`[esp+2Ch]`), `0x15aad0` (`ebp`), `0x15b1e0` (stack) |
| Readers of `+0xaf` compare with `0xff` or copy the byte | **E** | `0x159bb9`, `0x159f06`, `0x159f1e`; `0x9d2d3`, `0x9d935`, `0xa03b2`, `0xa074d`, `0xa085c`, `0xa0b50`, `0xa0d23`, `0xa1ef3`, `0xa39d7`, `0xa3d98`, `0xa3f13` |

## Not verified

- How the network creation record's byte (`+8`, copied from `+0xaf`) is
  encoded on the wire. A client only compares the byte with `0xff`, so an
  encoding that keeps 8 bits, or any that does not turn an index into
  `0xff`, leaves clients right. A client seeing a host's item past entry
  127 would show it.
- Ice Fields in a running game: every item and vehicle past entry 100
  spawns and respawns.

## Related

- [forge-spawner-rows note](../../extensions/forge/notes/2026-11-27-forge-spawner-rows.md): the update, the state's fields, the reset.
- [scenario-editor.md](../../tools/scenario-edit/scenario-editor.md): the editors' entry limits.
- [multiplayer.md](../../games/h1/multiplayer/multiplayer.md): Halo 1 spawns onto the netgame equipment block.
- [sim-rewrite.md](../sim-rewrite.md): "Headroom", the `Limits` rule.
