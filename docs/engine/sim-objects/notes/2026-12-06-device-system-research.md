# Devices across Halo 1, 2 and 3: research for one native device system

Supports [object-update.md](../object-update.md) ("Slice 11: small types")
and the Halo 3 import's devices ([objects.md](../../../games/h3/objects.md)):
what Halo 3's and Halo 1's device tags hold next to Halo 2's, which Halo 2
code that touches devices still runs as lifted guest code, and the choices
a single Rust device system leaves to the owner.

## 2026-12-06: tags, executables, guest inventory

Commit: the one that adds this note (base `b409cf3fec`).

Method. Halo 3 tags: every `mach`, `ctrl`, `term` and `bloc` tag of the 25
maps in `maps/` on the owner's `halo3.iso`, read by a scratch Python mirror
of `h3-map`'s reader (`disc.rs`, `header.rs`, `map.rs`) at the offsets of
Assembly's retail Halo 3 plugins (permitted as layout source, each offset
checked against the values below). Halo 3 code: `default.xex` in the Ghidra
project `h3` (`disc/ghidra/h3`), its `.text` and `.pdata` read through the
running ghidra-cli bridge (read-only) and scanned by a scratch PowerPC
decoder for `lfs`/`lhz` displacements. Halo 2 code: `disc/default.xbe` and
the `knowledge` Ghidra project (`disc/ghidra/knowledge`, names from
`h2 ghidra build`), cross-references and decompiles through ghidra-cli;
displacement and immediate scans of the XBE's `.text`. Halo 1: the
repository's readers (`crates/games/h1-objects/src/h1.rs`) and the Halo 1
retail plugin layout. No Rust was built or run. No summers-aaron/halo-3 or
blam-tags code was read.

Reproduce: the tag reads by `cargo xtask test --disc -p h3-map` once
`mach`, `ctrl` and `term` definitions exist (they do not yet: `crates/games/h3-map/src/defs/`
has none); the code reads by the addresses named, with `scripts/ghidra`
on `h2` and `h3`.

### What the Halo 3 disc holds

| Group | Unique tags | Maps |
|---|---|---|
| `mach` | 88 | ten campaign maps, `cyberdyne`, `deadlock`, `isolation`, `mainmenu`, `shrine`, `snowbound`, `zanzibar` |
| `ctrl` | 19 | campaign maps, `deadlock`, `zanzibar` |
| `term` | 7 | `070_waste`, `100_citadel`, `120_halo` (terminals 1 to 7) |
| `bloc` | many (crates and garbage) | all; not a device (see below) |

No `devi`, `lifi` or argument-device group exists in Halo 3; the object
type list is biped 0, vehicle 1, weapon 2, equipment 3, **terminal 4**,
projectile 5, scenery 6, machine 7, control 8, sound scenery 9, crate 10,
creature 11, giant 12, effect scenery 13. Halo 2's list has light fixture 9
and no terminal, so sound scenery, crate and creature sit one higher in
Halo 2. `guardian`, `riverworld`, `salvation`, `chill` and `construct` hold no
device tags; Valhalla's man cannons are not devices.

### 1. Halo 3 device layer and groups against Halo 2's

Halo 2 offsets and engine reads from `crates/formats/tag-defs-data/defs/devi.txt`
(**E** addresses there) and this pass. Halo 3's object header is `0xf8`
bytes against Halo 2's `0xbc`; the device layer starts there. Halo 3
tag references are 16 bytes, Halo 2's 8, so offsets drift from the first
reference on.

Verdicts: **same** (same meaning and units), **units** (same meaning,
different units), **new** (behaviour Halo 2 does not have).

| Field | Halo 2 | Halo 3 | Halo 3 retail values | Verdict |
|---|---|---|---|---|
| device flags | `devi +0xbc` u32; bit 0 read by `object_new` (`0x0011bc41`) | `+0xf8` u32: bit 0 position loops, bit 2 allow interpolation | 0 on 78 machines; 1 on 5, 4 on 4, 5 on 1; 0 on every control and terminal | bit 0 **same**; bit 2 set on 5 Halo 3 machines and on no Halo 2 retail device, its read not traced in either executable (**S**) |
| six rates: power, power accel, position, position accel, depowered position, depowered accel | `+0xc0..+0xd4`, per second; the position step blends rate and depowered rate by power, times seconds per tick (`0x00115431`, `0x00115437`) | `+0xfc..+0x110` | 900 in an acceleration slot means at once (62 of 88 machines hold power `(0, 900)`); `door_standard` position 0.667, acceleration 2.857 | **same**. **E** `0x820ec51c..0x820ec550`: `accel = depowered_accel (1 - power) + accel power`, `rate = depowered_rate (1 - power) + rate power`, then a step with the tick's seconds (`lfs f2, 8(r11)`), Halo 2's blend. The plugin's "Transition Time" names are the editor's view; the stored value is a rate |
| lightmap flags | `+0xd8` | `+0x114` | 1 on 4 machines | **same** (lighting bake only) |
| open, close, opened, closed, depowered, repowered | `+0xdc..+0x104`, `snd!` or `effe` | `+0x118..+0x168` | open: `snd!` 18, `effe` 3; close `snd!` 15; opened `snd!` 2; closed `snd!` 1; depowered, repowered none | **same** |
| delay time, delay effect | `+0x10c`, `+0x110` | `+0x178`, `+0x17c` | delay on 9 machines; delay effect on none | **same**. **E** `0x820ec4a4`, `0x820ec590`: compared with zero, converted to ticks into the body's counter (`+0x17c`), as Halo 2's (`0x106d70` reads `+0x10c`) |
| activation radius | `+0x118`, read by the machine update (`MachineDefinition::radius`) | `+0x18c` | set on 28 machines | **same**. Read beside door open time in `0x820ec9a0` (**S**: the machine update; it also reads `+0x190`) |
| machine type | `mach +0x11c`: door, platform, gear (`0x001153ee`) | `+0x190` | door 41, platform 30, gear 17 | **same** |
| machine flags bits 0..2: pathfinding obstacle, but not when open, elevator | `+0x11e`; bit 2 makes object flags `0x1000`, `0x2000` (`0x00115190`); no runtime read of bits 0, 1 found by a displacement scan of the XBE (**S**: compiled into the pathfinding data) | `+0x192` | bit 0 on 21, bit 1 on 10, bit 2 on 5 | bit 2 **same**: **E** `0x82348abc..0x82348b08` sets the same `0x1000`, `0x2000`. Bits 0, 1: **new** at run time. **E** `0x82197140` (in `0x82196b98`, **S**: the AI's obstacle pass): a machine with bit 0 clear is skipped; with bit 0 and bit 1 both set and type 0 (a door) it is tested by its position (`+0x174`: exactly 0.0 blocks) and then, with `+0x228` bit 0 clear, power (`+0x168`) above 0.0 and a mover near, through `0x82348ca0`; no such runtime read in Halo 2 was found. The 2026-12-07 trace of slice 6 corrected this row: bit 1 is set, not clear (`0x82197150..0x82197164`) |
| machine flag bit 3, is portal blocker | none | `+0x192` bit 3 | 2 machines (types door and platform) | **new**. No direct read in the XEX's `.text` (6 `lhz 0x192` sites, none tests bit 3); **S**: consumed with the structure's portals at build or load |
| machine flag bit 4, is not pathfinding mobile | none | `+0x192` bit 4 | 2 machines | **new**. **E** `0x8250c9fc..0x8250ca5c`: an object is pathfinding-mobile when it is a crate (10) or giant (12), or a machine that is not a door and lacks bit 4; a door without the bit answers not mobile, and a machine with the bit set answers nothing (the caller's value stands; the routine is a fragment with no traced caller) |
| machine flag bit 5, uses default occlusion bounds | none | `+0x192` bit 5 | 7 machines | **new**. No direct read found (as bit 3) |
| door open time | `+0x120` s (`0x0011596e`) | `+0x194` | 0 on 66; 0.5 to 20 s on doors | **same** |
| door occlusion bounds | `+0x124` rangef | `+0x198` | (0, 0.6) on 70, (0, 1) on 16, (1, 0) on 2 | **same** layout; the Halo 2 read not traced here |
| collision response: pause until crushed, reverse | `+0x12c` | `+0x1a0` | reverse on 7 | **same** layout; no read in the Halo 2 machine update (`sim_objects::machine` reads none); site open |
| elevator node | `+0x12e`; 1 on Halo 2 lifts | `+0x1a2` | 0 on all 88 | **same** layout; Halo 3 never sets it |
| pathfinding policy: discs, sectors, cut out, none | `+0x130`, read at placement (`0x00115020`, which maps it to the scenario's enumeration through a switch): sectors (1) links the machine's pathfinding object reference (`0x002101d0`, the table at `0x004f93a0`); discs (0) ends the placement before object flag `0x800000` is set; cut out and none set it with no link | `+0x1a4` | discs 65, sectors 19, none 4 | **same**. **E** `0x823489d4` compares it with 1 at machine creation |
| control type: toggle, on, off, call | `ctrl +0x11c` (`0x0011baa3`) | `+0x190` | toggle 18, on button 1 | **same** |
| control trigger: touched by player, destroyed | `+0x11e` (`0x0011b9fd`) | `+0x192` | touched 19 | **same** |
| call value | `+0x120` (`0x0011bace`) | `+0x194` | 0 on all | **same** |
| action string | `+0x124` string ID (`0x0011ba3a`; the HUD prompt `0x0019188c` reads it through `0x0011ba10`) | `+0x198` | `device_door`, `device_elevator`, `zanzibar_gate_action` and 11 more | **same** (string IDs need re-mapping, as every Halo 3 string) |
| on, off, deny | `+0x128`, `+0x130`, `+0x138` | `+0x19c`, `+0x1ac`, `+0x1bc` | on and off on 4 controls, deny on none | **same** |
| terminal `term` (`0x2d0`): `+0x190` u32, action string `+0x194`, terminal number `+0x198`, exposure `+0x19c`, five sounds `+0x1a0..+0x1e0`, per difficulty (easy, normal, heroic, legendary at `+0x1f0`, `+0x228`, `+0x260`, `+0x298`): dummy and real strings, content flags, image frames, error strings | none | | 7 tags: action `device_terminal`, numbers 1 to 7, exposure -1, every sound and string reference set | **new**: a group, object type and screen Halo 2 lacks. Its code is not traced in this pass |
| crate `bloc` (`0x10c`): flags `+0xf8` (does not block area of effect, camera), campaign metagame bucket `+0xfc`, self-destruction timer `+0x108` | `bloc` (`0xc0`): flags `+0xbc` (does not block area of effect) | | flags 0 or 1; timer 0 on every tag read | not a device in either game. Flag bit 0 **same**; bucket and timer **new**, outside the device system |

### 2. Halo 2 code that touches devices and still runs lifted

What is already Rust: the device update `106790` (`sim_objects::device`,
host `crates/engine/sim-bridge/src/sim_device.rs`, with `107cc0`,
`107980` and `11eed0` in Rust), the machine update `1152e0`
(`sim_objects::machine`, `sim_machine.rs`), the device and machine function
imports `106d70`, `11bd60` (`engine::sim_objects::functions`), the device pose
`107000` (`engine::sim_objects::slot_pose`), the script leaves `107140` and
`1071e0` (`engine::hs_runtime::host::leaves`), the network device codec
(`crates/engine/sim-net/src/device.rs`: encode `0xa41b0`, decode
`0xa4320`), the player interaction search `0x151110`
(`engine::sim_seats::interaction`) and the AI's pathfinding object
references (`crates/engine/sim-ai/src/path/refs.rs`: `0x2101d0`,
`0x210280`, `0x2103d0`, `0x2104b0..0x210770`). "Called from Rust" below is
`crates/hooking/guest-layout/src/entry/live_in/table.rs`'s category for the
callee. Sizes are bytes of the guest function.

| Area | XBE address (bytes) | Reads and writes | Called from | Native equivalent | Port size |
|---|---|---|---|---|---|
| Device type slots | new `0x106510` (358), delete `0x106680` (247), placement `0x1076e0` (349) with group lookup `0x1070d0` (103), slots `0x106460`, `0x106490`, `0x1064e0`, `0x106500` (10 to 67) | body `+0x12c..+0x1c8` init; groups `+0x130`, `+0x13c` created from the placement's `+0x34`, `+0x36`, `+0x38` flags and freed at delete; overlay selection `0x1086e0`, `0x1087c0` | the object type table (`devi` descriptor, `0x46824c`) | none | small: about 1.2 KB of straight-line field writes |
| Machine type slots | placement `0x115020` (365), new `0x115190` (143), `0x115220` (188), slot `+48` `0x115a40` (196), `0x115d10..0x115d80` (10 to 64) | placement flags `+0x3c` to body `+0x1cc`; pathfinding policy `+0x130` to the AI reference `0x2101d0`; elevator bit to object flags | the `mach` descriptor (`0x468314`) | `0x2101d0` is Rust in `sim-ai`; the slots are not | small |
| Machine wake and sleep | `0x115b10` (349), `0x115c70` (158) | object sleep, wake through `bd020`, `bba20` | the Rust machine and device updates (guest calls) | none | small |
| Device callouts of the Rust updates | notify `0x107520` (111); effect at marker `0x176780`; sound `0x189060`; animation set and play `0x1c6620`, `0x1c6920`; valid `0xb6760`; component `0x1d24a0`; visit `0xbb050`; marker `0xb8d30`; basis `0xb9fc0`; attach effect `0xb58c0`; reset `0xbd020` | see `sim_device.rs`, `sim_machine.rs` tables | Rust, as guest calls | each belongs to another system (effects, sound, animation, Havok, objects); `0x107520` is device-owned | `0x107520` small; the rest wait on their own systems |
| Script builtins, guest leaves | `device_set_power` `0x107190` (77), `device_set_position_immediate` `0x107370` (65), `device_group_set_immediate` `0x107430` (236), `device_operates_automatically_set` `0x107590` (68), `device_closes_automatically_set` `0x1075e0` (68), `device_group_change_only_once_more_set` `0x107630` (176), `device_animate_position` `0x108600` (105), `device_animate_overlay` `0x108670` (110) | device body `+0x12c` flags, `+0x134`, `+0x140`, group table `[0x4e0328]`, the machine word `+0x1cc` | `crates/engine/sim-script/src/natives/guest_calls.rs`, run between segments | none | small, about 900 bytes |
| Script builtins, Rust with gaps | `device_group_set` `0x1071e0`: per device `0x107980` (166) is a logged gap; `device_set_position_track` `0x107ed0` (1630): pose and animation steps `0x1420f0`, `0x1cbf50`, `0x1cbde0` a gap; `device_set_overlay_track` `0x108530` (205): overlay select `0x1087c0` (209) a gap | as above, and the animation graph | `engine::hs_runtime::host::leaves` | partial | `0x107980` exists as Rust in the device host (`device::trigger_kind`) and can be shared; the track steps belong to animation, medium |
| Round reset | `0x1073c0` (109): every device group in use (the array's bit set), in index order, set immediately to its second float (`0x107430`), then group flag bit 1 cleared | groups | `0x159e20` (624) from `ENGINE_ROUND_RESET` | none (slice 4) | small |
| Control use | `0x107840` (41, type 8 to `0x11b9d0`), `0x11b9d0` (62, trigger word 0 to `0x11ba50`), `0x11ba50` (100: the group set by the control type, then the on, off or deny tag triggered; reads `+0x11c`, `+0x120`, `+0x12c`, `+0x134`, `+0x13c`) | control position group and tags | `PLAYER_PRESS_INTERACT` `0x151c90` (499) from `0x14f820` (2740, a guest tick call); the network event `0xa4540` | none (slice 4) | small |
| Interaction test for devices | `0x1516c0` (180): the view point `0xcafc0`, the aim test `0x11e5e0`, one-sided `0x1078f0` (131: a control without its own `+0x1cc` bit 0 is refused behind its front marker) and usable `0x107870` (127: the power group's value exactly 1.0, the position group not both "once" and set, device flag `+0x12c` bit 1 clear), then the candidate compare `0x151320` | device groups, markers | the Rust search `0x151110` (guest call) | none (slice 4) | small |
| HUD "press to use" | `0x0019188c` (1477, the navpoint and prompt pass) reads the action string through `0x11ba10` (49) | `ctrl +0x124` | render frame (guest) | none for the device part | the prompt text is one read; the pass is HUD work |
| Network apply | `0xa3fd0` (179) from `0xa3eb0` (178), `0xa3f70` (93): power to `+0x140`, the group value, notify `0x107520`, position by `0x107370` or `0x1071e0`; device-touch event apply `0xa4540` (142): a unit uses a device through `0x107840` | body and groups | the network stream (guest) | the codec is Rust (`sim-net`); the apply is not | small |
| Damage from a machine | `0xcfc90` (432) from `0xcf3d0` and `0x9f880`: when the damage source is a machine whose word `+0x1cc` has bit 5, its position is reset at once (`0x107370`) | machine word, damage | unit damage (guest) | none | small inside a larger damage port |
| Pathfinding object references | `0x2101d0` (171), `0x210280` (132), `0x2103d0` (65) and the point transforms `0x2104b0..0x210770` | the 100-entry table `0x4f93a0`, machine body `+0x1d4` | AI | Rust (`sim-ai/src/path/refs.rs`) | done |

Not found in this pass: a runtime read of Halo 2's machine flags bits 0
and 1, of collision response `+0x12c` and of elevator node `+0x12e`
(**S**: the Havok keyframed body and the pathfinding build; verify by a
data breakpoint on `mach +0x12c` in a running lift). AI door opening runs
through the Rust machine update's door visit (activation radius, units
that block), so no separate AI door code turned up.

### 3. Halo 1's devices against Halo 2's

Halo 1 devices (`mach` `0x324`, `ctrl` `0x318`, `lifi` `0x338`), device
layer from `0x17c` (Halo 1's object header is `0x17c` bytes). Read by
`h1_objects::h1::Device`; converted by `h1_objects::rebuild::device`
([rebuild.md](../../../games/h1/objects/rebuild.md), "Devices").

| Field | Halo 1 | Halo 2 | Verdict |
|---|---|---|---|
| device flags | `+0x17c`: bit 0 position loops, bit 1 position not interpolated | `+0xbc` bit 0 | bit 0 **same**; bit 1 has no Halo 2 counterpart (**S**: unused on the disc) |
| six times | `+0x180..+0x194`, seconds, Halo 2's order | rates per second | **units**: rate = 1/time, 0 stays 0, an acceleration slot with 0 becomes 900 (`rebuild::device_rates`) |
| postprocessed inverses | `+0x274..+0x288`, per tick; delay ticks `+0x28c`; door open ticks `+0x320` | none: Halo 2 multiplies per-second rates by the tick each update | Halo 1 caches what Halo 2 computes |
| A, B, C, D in | `+0x198..+0x19e` (power, change in power, position, change in position and the rest of Halo 1's source list) | function imports by name (`DEVICE_FUNCTION_IMPORT` `0x106d70`) | **units**: mapped per input by `h1_objects::functions::input_source` |
| open .. repowered | `+0x1a0..+0x1f0`, 16-byte references | 8-byte | **same** (only `effe`, `snd!` carried) |
| delay time, delay effect | `+0x200`, `+0x20c` | `+0x10c`, `+0x110` | **same** |
| activation radius | `+0x21c` | `+0x118` | **same** |
| lightmap flags | none | `+0xd8` | Halo 2 only |
| machine type, flags, door open time | `+0x290`, `+0x292` (bits 0..2 as Halo 2's), `+0x294` | `+0x11c`, `+0x11e`, `+0x120` | **same** |
| door occlusion bounds, pathfinding policy | none | `+0x124`, `+0x130` | Halo 2 only; converted machines take defaults |
| collision response, elevator node | `+0x2e8`, `+0x2ea` | `+0x12c`, `+0x12e` | **same** |
| control type, trigger, call value | `+0x290`, `+0x292`, `+0x294` | `+0x11c..+0x120` | **same** (all zero on the disc's nine controls) |
| on, off, deny | `+0x2e8`, `+0x2f8`, `+0x308` | `+0x128..+0x138` | **same** |
| action string | none | `+0x124` | Halo 2 only |
| light fixture `lifi` | a device with no fields of its own read | no group on the Halo 2 disc (type 9 exists) | converted to a platform machine with its lights as attachments |

Halo 1's numbers already fit Halo 2's device layer once times become rates:
nothing in a Halo 1 device needs Halo 1 code at run time, unlike its
vehicles and bipeds ([h1-physics.md](../../../games/h1/physics.md)).

### 4. Proposed design

One `sim_objects::device` system owns every device of every game: the
update kernels that exist, plus the guest pieces of section 2 ported
beside them (type slots, script leaves, use and interaction tests, round
reset, network apply, notify), all reading one in-memory device definition.
A per-tag format marker in the definition (the route `h1mv` takes in
[h1-physics.md](../../../games/h1/physics.md)) names the source game; it is read once
at object creation and selects only the behaviour that differs: Halo 3's
runtime door-obstacle test and pathfinding-mobile class, Halo 3 terminals,
Halo 1's cached per-tick inverses if they are kept. Everything the three
games share (rates, groups, doors, controls, sounds) is one code path with
no marker check. Callers outside the system (AI, HUD, scripts, network,
damage) go through its API, never the body bytes.

```text
 tags (store)                       sim_objects::device                         callers
 ───────────                        ───────────────────                         ───────
 mach / ctrl (H2 layout) ──┐        definition (one shape)                      hs builtins ─────┐
 H1 converted to H2 layout ├──────► + format marker: H2 | H1 | H3              AI: path refs ───┤
 H3 converted to H2 layout ┘          │                                        player use ──────┤
 term (H3 only) ──────────────────►   ├─ new / place / delete                  HUD prompt ──────┼─► device API
                                      ├─ update: power, position, groups       network apply ───┤
                                      ├─ machine: door, gear, platform         damage ──────────┘
                                      ├─ control: use, toggle, prompt
                                      ├─ marker-only: H3 obstacle test,
                                      │    pathfinding-mobile, terminal
                                      └─ callouts: effects, sound, animation,
                                           Havok (their own systems)
```

### Open choices for the owner

1. **Marker or plain conversion for Halo 3 devices.** Every Halo 3 device
   field but terminals and machine flag bits 3 to 5 maps onto Halo 2's
   layout with the same units. (a) Convert Halo 3 `mach`/`ctrl` to the
   Halo 2 layout offline and carry the marker only where behaviour
   differs; (b) keep Halo 3's own layout behind the marker and read both.
2. **Where Halo 3's new machine flags live.** Halo 2 reads only bit 2 of
   `mach +0x11e`, so bits 3 to 5 could ride in the same word; or a side
   record next to the marker.
3. **Halo 3's runtime obstacle and mobility rules on Halo 2 maps.** Apply
   them only to marked Halo 3 machines, or to every machine (changes Halo
   2 AI around doors).
4. **Terminals.** A native terminal object and screen (new group, new
   object type, UI), a control that runs a script, or left out by name as
   today's importer does with controls.
5. **Port order of the guest pieces.** By reach (script leaves and the
   `0x107980` gap first: 14 of 15 campaign maps call `device_set_position`),
   or by owner (interaction and HUD with the player work, network apply
   with the network work).
6. **Halo 1's cached inverses.** Keep converting times to Halo 2 rates (no
   Halo 1 code path), or keep Halo 1's per-tick values behind the marker
   for exact Halo 1 rounding.
7. **Type numbering.** Halo 3's crate, creature and sound scenery types are
   one lower than Halo 2's and it has a terminal type 4. Map Halo 3 types
   at conversion (as today), or let the system accept either numbering by
   marker.

## Slice 6 trace (2026-12-07)

Reproduce: Ghidra project `h3` (a copy of `disc/ghidra/h3` in a dot-free
path), `H3Probe` `dec` and `dis` at `0x82197140`, `0x8250c9fc`, `0x82348ca0`.
The crossing question `0x82348ca0` (decompiled): returns 1 when any object
of a list is let through or held by the door; its type gate `0x1003`, the
vehicle bit `def+0x30c` bit 1, refusals `body+0x114` bit 2 and `def+0xf8`
bit 14, the plane test and `+0x228` bits 0, 2, 3, 7 are ported in
`h3_sim::machine::crossing`. Untraced: `r17`'s initial value, the callers of
`0x8250c9fc`, the XEX's fusing of the plane dot, what `+0x228` bits 2, 3, 7
mean as placement flags (devices.md, "Slice 6").
