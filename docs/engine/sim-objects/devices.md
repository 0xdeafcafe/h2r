# Devices: one native system for Halo 1, 2 and 3

Status: Design; slices 1 (the tag side), 2 (the script leaves), 3 (the type slots) and 4 (use) are written and wait for their first compile and disc run. The device update, the machine update, the script leaves, the type slots (new, delete, placement, wake, sleep) and the use routines (round reset, control use, the interaction test, notify) are native Rust over Halo 2's retail layout; the rest of the Halo 2 device code still runs as lifted guest code.
Code: `crates/engine/sim-objects/src/device.rs` and `machine.rs` (the system; new files beside them for the rest), `crates/formats/tag-defs-data/defs/devi.txt` (`mach`, `ctrl` and their extension), `crates/engine/sim-tags/src/device.rs` (the reader), `crates/games/h3-map/src/defs/mach.txt`, `ctrl.txt`, `crates/games/h3-convert/src/devices.rs` and `objects.rs` (the converter). Tests: `crates/engine/sim-tags/src/device_tests.rs`, `crates/games/h3-convert/src/devices_tests.rs`, `objects_tests.rs`, `crates/formats/tags/src/defs/tests.rs`. Slice 2: `crates/engine/engine/src/hs_runtime/host/leaves.rs` (the leaves), `hs_runtime/device_steps.rs` (the triggers' guest calls), tests `hs_runtime/host/leaves/device_leaf_tests.rs` and `crates/engine/sim-bridge/src/sim_native/hs_differential/builtins/device_cases.rs`. Slice 3: `crates/engine/sim-objects/src/device_slots.rs` and `machine_slots.rs` (the kernels, with their `fake.rs` host and tests), `crates/engine/sim-bridge/src/sim_device_slots.rs` (the live host and the entries), the points `DEVICE_NEW` to `MACHINE_SLEEP` in `crates/hooking/guest-layout/src/points.rs`. Slice 4: `crates/engine/sim-objects/src/device_use.rs` (the kernels, with `device_use/fake.rs` and `tests.rs`), `crates/engine/sim-bridge/src/sim_device_use.rs` (the live host and the entries), the points `DEVICE_ROUND_RESET` to `DEVICE_NOTIFY`, `DEVICE_GROUP_SET`, `DEVICE_OVERLAY_POSITION` and `DEVICE_OVERLAY_POWER`, and for slice 7 `DEVICE_NETWORK_APPLY` and `CONTROL_PROMPT`. The differentials against the lifted group set and overlay selects: `crates/engine/sim-bridge/src/sim_device_use/tests.rs`, `sim_device_slots/tests.rs`.
Switch: none. The tag's format marker (`mach·h3`, `mach·h1`) picks the behaviour that differs.
Research: [notes/2026-12-06-device-system-research.md](notes/2026-12-06-device-system-research.md).

```text
 halo3.iso / halo1 maps           tag store                              sim tick, 30 Hz
 ───────────────────────          ─────────                              ───────────────
 mach, ctrl (H3) ──┐              mach / ctrl, Halo 2's layout           sim_objects::device
 mach, ctrl (H1) ──┼─ convert ──►   header: format marker ·h1 / ·h3  ──►   ├─ shared path (rates, groups, doors,
 term (H3)  ───────┘              extension past the retail root          │    controls, sounds): no marker test
 Halo 2 disc: mach, ctrl (retail) ► marker Halo 2 (none)                    ├─ ·h3 only: door obstacle test,
                                  term: new group, new object type 13       │    pathfinding-mobile class
                                                                            ├─ ·h1 only: per-tick values
 hs builtins, AI, player use,                                               └─ terminal: its own object and screen
 HUD, network, damage ───────────────────────────────────────► device API (never the body bytes)
```

One `sim_objects::device` system owns every device of every game. It reads
one in-memory definition, the tag in Halo 2's layout, and tests the tag's
format marker once, at object creation, to pick the few behaviours that
differ. Everything the three games share runs one code path with no marker
check.

## Decisions

The owner's choices on the open questions of
[the research note](notes/2026-12-06-device-system-research.md#open-choices-for-the-owner):

| # | Choice | Decision |
|---|---|---|
| 1 | Halo 3 data | **1a**: Halo 2's `mach` and `ctrl` layout, plus an end-byte extension for `·h3` tags; the converter writes Halo 3 devices in that layout |
| 2 | Halo 3's new machine flag bits | **2b**: bits 3 to 5 ride in Halo 2's flag word (`mach +0x11e`), named `h3_*` in the definition and documented as Halo 3's |
| 3 | Halo 3's door obstacle and mobility rules | **3a**: only on `·h3` machines; Halo 2 machines keep Halo 2's behaviour |
| 4 | Terminals | **Native port**: a new object type, tag group and screen. Its text content is decided later: it ships neutral placeholder text, never Halo 3's terminal text |
| 5 | Port order of the guest pieces | **5a**: by reach, the script leaves and the `0x107980` gap first |
| 6 | Halo 1's cached per-tick values | **6a**: kept on `·h1` tags, for exact Halo 1 rounding |
| 7 | Type numbering | **7a**: Halo 3's object types are renumbered at conversion; the terminal is a new type |

## Data

Every Halo 3 device field maps onto a Halo 2 byte of the same meaning and
units ([research, section 1](notes/2026-12-06-device-system-research.md#1-halo-3-device-layer-and-groups-against-halo-2s)).
`h3_convert::devices` writes each number to its retail byte and Halo 3's
device flags to the extension.

| Halo 3 `mach` / `ctrl` | Halo 2 | Notes |
|---|---|---|
| `+0xf8` device flags | `devi +0xbc` bit 0; the whole word in the extension | bit 2 (allow interpolation) is Halo 3's alone, its read untraced (**S**) |
| `+0xfc..+0x110` six rates | `devi +0xc0..+0xd4` | per second; 900 in an acceleration slot means at once |
| `+0x114` lightmap flags | `devi +0xd8` | |
| `+0x178` delay time, `+0x18c` activation radius | `devi +0x10c`, `+0x118` | |
| `+0x118..+0x168` open to repowered, `+0x17c` delay effect | `devi +0xdc..+0x104`, `+0x110` | a `snd!` or `effe`, converted by name ([Slice 5](#slice-5-placements)); a reference of another group is a named loss |
| `mach +0x190` type, `+0x194` open time, `+0x198` occlusion bounds, `+0x1a0` collision response, `+0x1a2` elevator node, `+0x1a4` pathfinding policy | `mach +0x11c`, `+0x120`, `+0x124`, `+0x12c`, `+0x12e`, `+0x130` | |
| `mach +0x192` flags, bits 0 to 5 | `mach +0x11e` | bits 0 to 2 are Halo 2's; 3 to 5 Halo 3's (below) |
| `ctrl +0x190` type, `+0x192` trigger, `+0x194` call value, `+0x198` action string | `ctrl +0x11c`, `+0x11e`, `+0x120`, `+0x124` | the string by name |
| `ctrl +0x19c`, `+0x1ac`, `+0x1bc` on, off, deny | `ctrl +0x128`, `+0x130`, `+0x138` | the same, a `snd!` or `effe` each |
| `term` (`0x2d0`) | none | the terminal slice |

| Machine flag bit | Meaning | Format | Read |
|---|---|---|---|
| 0 pathfinding obstacle | the pathfinding build, and Halo 3's AI obstacle pass (`0x82197140`) | both | Halo 2 at the build only; the Halo 3 test `h3_sim::machine::door_obstacle` (slice 6) |
| 1 but not when open | with bit 0 | both | as bit 0 |
| 2 elevator | object flags `0x1000`, `0x2000` (`0x00115190`, `0x82348abc`) | both | at creation |
| 3 `h3_portal_blocker` | consumed with the structure's portals at build or load (**S**) | `·h3` | not by the device system; carried |
| 4 `h3_not_pathfinding_mobile` | an object is pathfinding-mobile when a crate or giant, or a machine that is not a door and lacks this bit (`0x8250c9fc`) | `·h3` | `h3_sim::machine::pathfinding_mobile` (slice 6) |
| 5 `h3_default_occlusion_bounds` | no direct read found (**S**) | `·h3` | carried |

`sim_tags::device::Machine::h3_flags` returns bits 3 to 5 only for a tag in
Halo 3's format, whatever the word holds, so no Halo 2 or Halo 1 tag can
switch a Halo 3 rule on.

## Object types

`objects::halo2_object_type` maps Halo 3's list into Halo 2's (decision 7a):

| Halo 3 | Halo 2 |
|---|---|
| 0 to 3 (biped, vehicle, weapon, equipment) | same |
| 4 terminal | 13, the new `term` type after creature 12 |
| 5 to 8 (projectile, scenery, machine, control) | same |
| 9 sound scenery, 10 crate, 11 creature | 10, 11, 12 |
| 12 giant, 13 effect scenery | none |

## The extension bytes

`mach` and `ctrl` end in an engine extension, the scheme `vehi` uses
([tag-definitions.md](../../formats/tags/tag-definitions.md), "Engine
extensions"; `retail=` on the group line, `beside=` per field). A Halo 3
tag always has the whole root; any other tag keeps the retail root, and a
retail device round-trips byte for byte.

| Group | Retail root | Extension | Fields | Shown beside |
|---|---|---|---|---|
| `mach` | `0x134` | `0x134..0x178` | `extension_signature`, `h3_device_flags` (Halo 3's `+0xf8`, whole), the water values from `0x13c` ([objects.md](../../games/h3/objects.md), "Buoyancy") | `machine_flags` |
| `ctrl` | `0x140` | `0x140..0x148` | `extension_signature`, `h3_device_flags` | `control_trigger` |

Halo 1's per-tick values (decision 6a, slice 8) go in a Halo 1 area on the
group line (`h1=`), after Halo 3's: a group carries one extension per
source format, and a tag reads only its own format's
([tag-definitions.md](../../formats/tags/tag-definitions.md), "Engine
extensions"; `jpt!` has both). Today the area is Halo 3's.

## How it works

| Step | What happens | Where |
|---|---|---|
| Convert | a Halo 3 `mach` is read through `h3-map`'s typed layout and written as a Halo 2 `mach` in Halo 3's format; a `ctrl` is written directly as a Halo 2 `ctrl` with the Halo 3 extension | `h3_convert::devices::read`, `apply`; `objects::device_root`, `convert_object` |
| Store | `defs::to_built_as(.., Halo3)` writes the whole root and the signature; the store refuses a shorter one | `tags::defs`, `h1_store::Store::marked` |
| Load | the image's format table marks the tag; `sim_tags::device::Machine::read` and `Control::read` read the retail fields and, for a marked tag, the extension | `sim-tags/src/device.rs` |
| Create | `machine_new` reads the format of the machine's definition once and keeps its code in the machine word, bits 8 and 9 (0 for Halo 2's own tags); later rules read the code, not the tag | `sim_objects::machine_slots::machine_new`, [Slice 3](#slice-3-the-type-slots) |
| Tick | the shared update (power, position, groups, door, gear, platform); `·h3` adds the door obstacle test and mobility class; `·h1` the per-tick values | `sim_objects::device`, `machine` |
| Callers | scripts, AI, player use, HUD, network, damage call the device API | slices 2 to 7 |

The control palette names the converted `ctrl` directly. Control placements
(`scnr +0xb8`, `0x44`, palette `+0xc0`) share the machine placement's head
and device fields ([Slice 5](#slice-5-placements)).

## What stays Halo 2's

| Part | Owner |
|---|---|
| effects at markers, sound, animation, Havok bodies, object sleep and wake | their own systems; the device system calls them |
| device pose and the track steps (`0x107ed0`, `0x108530`, `0x1420f0`) | animation |
| the pathfinding object references (`0x2101d0..0x210770`) | `sim-ai/src/path/refs.rs`, done |

## Tests

| Test | Proves | Tier |
|---|---|---|
| `defs/tests.rs`: `the_device_extensions_are_past_every_retail_byte`, `a_halo3_built_root_always_has_its_extension` | extension offsets, `beside=`, retail round trip, named flag bits, `to_built_as` | unit |
| `sim-tags/src/device_tests.rs` | both formats read; no extension and no Halo 3 bit read for another format; the offsets are the definitions' | unit |
| `h3-convert/src/devices_tests.rs` | every written byte of a machine and a control; the group check; renumbering; losses named | unit |
| `h3-map/src/tag_tests.rs`: `disc_deadlock_and_zanzibar_devices_read_and_write_back_to_their_bytes` | the typed layouts on Deadlock's and Zanzibar's devices | disc |
| `h3-convert/src/objects_tests.rs`: `disc_deadlock_and_zanzibar_devices_convert_to_halo_2_layout_with_the_extension` | conversion against the typed read, `to_store` | disc |
| `engine` `hs_runtime/host/leaves/device_leaf_tests.rs` | slice 2: each script leaf on hand-worked values (notify walk, group clamps, immediate sets, the automatic bits, the move block `0x107ab0`), the walk's hand-off to the driver, the driver's effect and sound callouts | unit |
| `sim-bridge` `hs_differential` builtins (`generated_cases.rs`, `device_cases.rs`) | slice 2: the eight builtins and `device_group_set`, `device_set_position` over a world with a machine and a control, against the lifted evaluators, value and world bytes | disc |
| `sim-objects` `device_use/tests.rs` | slice 4: each routine on hand-worked values through a recording host: the round reset's scan (bit set words, the count, a negative salt, the flag clear), the control types and the trigger each moved/not-moved and above/below one half answer (NaN included), usable's group and flag cases with its `eax`, the side test's marker count, dot sign and single-precision sum order, the interaction test's exits, notify's walk | unit |
| `sim-objects` `device_slots/tests.rs`, `machine_slots/tests.rs` | slice 3: every slot on hand-worked bytes through a recording host: the writes of new, which bytes it leaves alone, the groups delete frees, the lookup's range and salt, the placement's group values and flag bits, the policy switch and each early exit of the reference link, the format code in the word, the door range, wake and sleep's sequence of guest calls and returns | unit |
| Slice tests (below) | each ported routine against its retail routine's behaviour | unit, run |

Guardian holds no device tag, so the disc tests use Deadlock (two machines,
two controls) and Zanzibar (three machines, one control).

## Risks

| Risk | Handling |
|---|---|
| A converted door now has its real type; Halo 2's machine update runs the door timer for it (it was a platform) | its placement has no power group, so it stays shut; play-check Isolation's `flood_door`, Deadlock's gate, Zanzibar's barricade and gate |
| `mach` and `ctrl` have no `h1=` area yet | slice 8 adds one (the scheme is per-format, as `jpt!`'s) before `·h1` devices carry an extension |
| Halo 3's obstacle test is traced to `0x82197140` but its caller, the AI's pass, is only partly read | slice 6 traced the door part (below); the rest of the pass is the AI's and stays named gaps |
| Bit 2 of Halo 3's device flags and bits 3 and 5 of the machine flags have no traced reader | carried, not acted on, until a reader is found (**S**: a data breakpoint on a running Halo 3 door) |
| Halo 2's flag bits 0 and 1 and the collision response have no runtime read found | the shared path ignores them, as Halo 2's update does |
| String IDs of a control's action are re-mapped by name | the Halo 2 table interns them; a missing string shows as an empty prompt |
| Terminal text | placeholder text only; never Halo 3's strings or audio |

## Slices

Port order by reach (decision 5a): 14 of 15 campaign maps call
`device_set_position`. Each slice is one lane. Sizes are Rust lines with
tests.

| # | Slice | Ports and accept | Needs | Size |
|---|---|---|---|---|
| 1 | Tag side | this page's code: definitions, reader, converter, tests, `CONVERTER` bump | - | ~700 |
| 2 | Script leaves (**written**, untested: no compile, no disc run yet) | `0x107190`, `0x107370`, `0x107430`, `0x107590`, `0x1075e0`, `0x107630`, `0x108600`, `0x108670` and the trigger `0x107980` of the group walk; formula tests, a differential test each, a campaign script run (still to do) | - | ~500 |
| 3 | Type slots (**written**, untested: no compile, no disc run yet) | device new, delete, placement (`0x106510`, `0x106680`, `0x1076e0`, `0x1070d0`), machine placement, new and delete (`0x115020`, `0x115190`, `0x115220`), wake and sleep (`0x115b10`, `0x115c70`); the marker read at creation | 1 | ~600 |
| 4 | Use (**written**, untested: no compile, no disc run yet) | round reset (`0x1073c0`), control press and use (`0x107840`, `0x11b9d0`, `0x11ba50`), the interaction test (`0x1516c0`, `0x107870`, `0x1078f0`), notify (`0x107520`); formula tests per routine | 3 | ~450 |
| 5 | Placements (**written**, untested: no compile, no disc run yet) | device groups, control placements and the machine and control placement flags converted, `ctrl` placed; the `+0x228` mapping settled; the device and control sounds and effects converted into the slots of the same meaning | 1, 3 | ~600 |
| 6 | `·h3` rules (**written**, untested: no compile, no disc run yet) | the door obstacle test, the pathfinding-mobile class (bit 4), formula tests per branch; the seam `sim_objects::machine_rules`, Halo 3's side `h3_sim::machine` | 3 | ~350 |
| 7 | Network and damage (**partly written**, untested: no compile) | network apply `0xa3fd0` and the HUD prompt read `0x11ba10` native; `0xa3eb0`, `0xa3f70`, `0xa4540` and the damage reset `0xcfc90` still guest ([Slice 7](#slice-7-network-and-damage)) | 4 | ~350 |
| 8 | `·h1` values | the extension generalised per group and format; Halo 1's per-tick inverses, delay and door ticks (`+0x274..+0x28c`, `+0x320`) written by `h1_objects::rebuild::device` and read by the shared update where Halo 1 rounds differently; a run against a Halo 1 door | 1, 3 | ~500 |
| 9 | Terminals | object type 13, the `term` group and definition, the screen, the converter's layout; neutral placeholder text | 3, 5 | ~900 |

## Slice 2: the script leaves

The generated builtin bodies (`sim_script::natives::generated`) call named
ports in `hs_runtime/host/leaves.rs`. Each port's `HS leaf` signature records
the retail address. For example, `device_set_position` calls
`leaf_device_set_desired_position` (`0x107140`), while the immediate setter
calls `leaf_device_set_actual_position` (`0x107370`).
`0x107520` (notify) and `0x107ab0` (the move
block of `device_animate_position` and `_overlay`) are Rust beside them.
Each leaf stores what the retail code stores, in its order and with its
float order (single-precision SSE, the two threshold tests of `0x107ab0` on
the x87).

| Leaf | Does |
|---|---|
| `0x107190` set power | notify, store the value (`+0x134`), mark, set the power group (`+0x130`) |
| `0x107370` set position immediate | the position group (`+0x13c`) set at once, flag `0x80`, mark |
| `0x107430` group set immediate | the group's value, each member told, given the value and no rate, marked |
| `0x107590`, `0x1075e0` automatic flags | bit 0 or 1 of the machine word `+0x1cc`, a true flag clearing it |
| `0x107630` change only once more | the group flag byte's bit 0 by the flag, bit 1 cleared, members marked |
| `0x108600`, `0x108670` animate | flag bit 3 (position) or 4 (overlay) required, flag bit 5 or 6 cleared, the move block `0x14c` or `0x16c` set up |
| `0x107980` trigger | `device_group_set`'s walk starts the definition's effect (`0x176780`) or sound (`0x189060`) |

A body runs inside one memory segment and cannot make a guest call, so a
group walk is a list of steps (`DeviceStep`: trigger, effect flag, mark) in
retail's order. The leaf runs them until a trigger of an effect or a sound,
then records the rest (`device_steps::request`) and stops; the driver runs
the rest, the two callouts included, and resumes the script with the
builtin's answer. A walk with no such trigger runs whole in the leaf.

No format marker is read: the leaves write live body fields only. The
Halo 1 per-tick values (decision 6a) are slice 8's.

Two copies of the trigger exist: `sim_bridge::sim_device`'s (the device
update's own) and `device_steps::trigger` (the script's). They make the same
two calls with the same registers; `sim-bridge` depends on `engine`, so the
update cannot call the script's, and moving both to one crate comes with
slice 3.

## Slice 3: the type slots

Each slot is a typed kernel over a host trait (`device_slots::SlotHost`,
`machine_slots::MachineSlotHost`); `sim_bridge::sim_device_slots` answers
the trait from the guest and registers the ten entries
(`replaces_guest`). The two updates still call `0x115b10` and `0x115c70` as
guest calls, which now reach these entries. Every address is the Halo 2
Xbox XBE, read with `h2 disasm`.

| Slot | Reads | Writes |
|---|---|---|
| device new `0x106510` | the object's body | the device fields `+0x130..+0x1c8` to the empty state: groups none, no animation or overlay, the two rates' scales at 1.0; not the flag word, values or rates |
| device delete `0x106680` | the two group datums | frees each group whose record has flag bit 2 (made by the placement); the datums none, the floats zero |
| device placement `0x1076e0` | placement `+0x34` power group, `+0x36` position group, `+0x38` flags | each group looked up (`0x1070d0`) or, at index -1, made (`0x16b840`) with value 1.0 (power; 0.0 when "initially off", bit 1) or 0.0 (position; 1.0 when "initially open", bit 0) and a record flag word of 4 (private) plus, for the position group, 1 when "change only once" (bit 2) is set; the values copied to `+0x134`, `+0x140`; flag word bits 0 and 1 from bits 3 and 4; the two overlay selects (`0x1086e0`, `0x1087c0`, run as Rust); bit 7 |
| overlay selects `0x1086e0`, `0x1087c0` | `eax` the name; stack: object (`ret 4`); the channel record body `+0x18c` (`0x1086e0`) or `+0x1ac` (`0x1087c0`), the animation block at the body's signed word `+0x12a` | none for no object or no block (`eax` the name, `al` 0); else the channel keeps the name when `0x1cb4c0` says so, or the graph (block `+0x68`) finds the overlay (`0x1dbc80`, into the word under the return address) and `0x1c6470` starts it; `0xb7360` marks the object; `al` 1 when kept or started |
| group lookup `0x1070d0` | the scenario's group count (`[scnr+0xa0]`), the group array | the datum with the array's salt; -1 for an index outside the blocks or a group a device made |
| machine placement `0x115020` | placement `+0x3c` flags, `+0x40` references block | the flags to the machine word `+0x1cc` (bits 0, 5, 1, 4, 2, 3 to 0, 1, 2, 3, 4, 5); the object flags' bits 22 and 23 cleared; with the definition's policy word `+0x130` equal to 1 (`sectors`), the loaded structure BSP's reference becomes `+0x1d4` and, when the pathfinding data's record has bit 0, `0x2101d0` links it; policy 0 ends without setting bit 23; every other path sets it; then `0xb8b70` |
| machine new `0x115190` | the definition's flags `+0x11e` bit 2 | object flags bit 11, and `0x1000`, `0x2000` by the elevator bit; the door range `+0x1da` -1, `+0x1dc` 0; the format code |
| machine delete `0x115220` | the door range, the entry table | each entry's bit set in the bit set `[4f93a4]`, its word in `[4ed288]` zeroed |
| machine wake `0x115b10` | `eax` object, the flag byte; the machine's physics component | the pose block (`0x20a9a0`), each rigid body of type 6 with nodes: with the flag, synced (`0x1d0dd0`, `0x1d0e50`) and placed (`0x1d0c20`); without, placed (`0x1d0ee0`, which takes the body index in `edi` and the component in `esi`, as the wake leaves them); word bit `0x40` cleared (flag) or set |
| machine sleep `0x115c70` | the word's bit `0x40` and the component | each rigid body of type 6 synced; bit `0x40` cleared |

The `eax` each slot leaves is kept: retail's callers read it (the device
update takes the wake's `eax` high bytes), so a kernel returns the value
retail leaves, not just `al`.

**The marker.** The machine word `+0x1cc` holds placement bits, and bit
`0x40` (awake). Its bits 8 and 9 hold the format code
(`machine_slots::FORMAT_SHIFT`, `FORMAT_MASK`), written at `machine_new`
from `sim_tags::formats::of`: 0 Halo 2 (the word is retail's), 1 and 2 the
other two formats (`tags::repo::TagFormat::code`). The guest tests none of
the bits above bit 6. The shared path never reads the code; slice 6 (the
door obstacle and the mobility class) and slice 8 read it, and tests
`TagFormat::from_code`, so the engine code names no game.

**Names.** The first group of a device (`+0x130`, value `+0x134`, rate
`+0x138`) is its power group; the second (`+0x13c`, value `+0x140`, rate
`+0x144`) is its position group. The placement's flags settle it: "initially
off" starts the first group at 0.0, "initially open" the second at 1.0
(`0x1076e0`). `device::DeviceBody`, `device::at`, `device::flags` and
`machine::MachineState` carry the same names: the half that steps with
`0x107cc0` (flag bits 3 and 5, the block `+0x14c`, animation record `+0x18c`)
is the position, and the rates of the definition at `+0xc8..+0xd4` are the
position's, blended by the power. The machine update's component, cycle and
door code reads the power at `+0x134` and the position at `+0x140`.

**Not in this slice.** The other slots of the two descriptors: the device
slots `0x106460`, `0x106490`, `0x1064e0`, `0x106500` and the `0x106780`
alias of delete (a jump to `0x106680`, kept by the guest), the machine slots
`0x115a40` (slot `+48`) and `0x115d10..0x115d80`, and the control's own
slots.

**The pathfinding policy.** The word at `mach +0x130` is `discs` 0, `sectors`
1, `cut_out` 2, `none` 3 (the definition's order, Halo 3's the same). The
placement (`0x115020`) maps it through a switch to the scenario's own
enumeration (0 cut out, 1 static, 2 dynamic, 3 none), and acts on the mapped
value: 1 (the tag's `sectors`) links the structure BSP's reference
(`0x2101d0`, EAX the validated pathfinding data pointer and EDX the object);
2 (`discs`) ends the placement without setting object flag
`0x800000`; 0 (`cut_out`) and 3 (`none`) set it with no link.
`machine_slots::machine_placement` follows the code, and the research
note's table says the same.

## Slice 4: use

Each routine is a typed kernel over `device_use::UseHost`;
`sim_bridge::sim_device_use` answers the trait from the guest and registers
its entries (`replaces_guest`). Every address is the Halo 2 Xbox XBE,
read with `h2 disasm`. A control's group is its position group (`+0x13c`).

| Routine | Registers | Does |
|---|---|---|
| round reset `0x1073c0` | none | each group in use (the array's bit set at `+0x48`, count `+0x38`), in index order, is set at once to its second float (`+8`) by `0x107430`, then loses flag bit 1 |
| control press `0x107840` | `eax` object | an object of type 8 is touched; any other leaves its datum |
| control touch `0x11b9d0` | `eax` object | a control whose `ctrl +0x11e` is 0 ("touched by player"; 1 is "destroyed") is used |
| control use `0x11ba50` | `edi` object | the group is set (`0x1071e0`) to the value the type gives (`ctrl +0x11c`: toggle sends 0 when the group is above 0.5 and 1 otherwise, on 1, off 0, call `+0x120`); it triggers the on tag (`+0x12c`) when it moved and the value is above 0.5, the off tag (`+0x134`) when it moved and is not, the deny tag (`+0x13c`) when it did not move |
| usable `0x107870` | `eax` object | the position group exists, is not both "change only once" (group flag bit 0) and already set (bit 1), the device's flag bit 1 (`+0x12c`) is clear, and the power group's value is exactly 1.0 |
| usable from a side `0x1078f0` | `esi` object, `edi` facing | a control without its own flag bit 0 (`+0x1cc`) is refused when its front marker (string `0x500008f`, `0xb8d30`) is found once and the facing's dot with its forward is above 0; anything else is usable |
| interaction test `0x1516c0` | `eax` candidate; stack: player, best record | the player's view point (`0xcafc0`), the ray along the unit's facing (`+0x168`) past the candidate's sphere (`0x11e5e0`), usable from the side and usable; then the candidate (kind 3) is offered to the best record (`0x151320`) |
| notify `0x107520` | stack: object | a device (type 7 to 9) takes flag 4 of `+0x12c` and is marked (`0xb7360`); each child (`+0x10`, next `+0x0c`) is told the same, depth first |
| group set `0x1071e0` | stack: group, value (`ret 8`) | the value clamped to 0 to 1 (stored over its argument; a NaN stays); no group, a group at the value or one both "change only once" and set answers 0; else the group takes flag bit 1 and the value, and the object iterator (`0xbaeb0`, 16 bytes under the return address, mask `0x380`) walks the devices: one whose power group is the group triggers its definition's increasing (`+0x108`, value above 0) or decreasing (`+0x100`) tag (`0x107980`) and is marked; one whose position group is the group flags its effect (`+0xd4`) `0x800` (`0xb58c0`) and is marked; `al` 1 |

The kernels return the `eax` retail leaves where a caller can read it: each
failing test of the interaction test leaves its callee's, usable keeps the
group array's high word and the compare's `lahf` flags above `al`, and
notify answers the last child's body. The type word of a control outside 0
to 3 indexes retail's jump table out of range; the kernel does nothing for
it, as for a control with no group.

**The group set.** `device_use::group_set` is the one Rust body of
`0x1071e0`: the control use, the network apply and the machine update
(`sim_machine`, through `UseCalls::below`, its frame under the machine's)
call it directly. The script leaf `leaf_device_group_set_desired_value` in
`hs_runtime/host/leaves.rs` walks the group in steps for the script host.
Both use `device_use::power_trigger_field` to select the repowered datum
for a positive value and the depowered datum otherwise.

**Left as guest calls.** `0x107430` (the group set at once; the lifted
`0x107370` still calls it, and the script leaves have a Rust twin),
`0xb7360`, `0xbaeb0`, `0xb58c0`, `0xb8d30`, `0xcafc0`, `0x11e5e0` and
`0x151320`. The trigger `0x107980` is the update's own Rust
(`sim_device::DeviceCalls::trigger_eax`), at `0x28` under the group set's
entry when the group set calls it.

**Live-in table.** The callouts `0xcafc0`, `0x151320`, `0x107430` and
`0xbaeb0` are in `guest-layout`'s live-in table, `0x1071e0` and the overlay
selects `0x1086e0`, `0x1087c0` are not (Rust), and the overlay selects'
callees `0x1cb4c0`, `0x1dbc80`, `0x1c6470` are; regenerate it
(`H2_UPDATE_LIVE_IN=1 cargo xtask test -p boot --disc -E 'binary(guest_call_live_in)'`).
No script native changes.

## Slice 5: placements

`h3_convert::scenario` writes, besides the object blocks:

| Halo 2 | Stride | From |
|---|---|---|
| device groups `+0xa0` | `0x28` | each Halo 3 group: name, initial value, flags bit 0 (change only once) |
| machine placement `+0xa8` | `0x48` | `+0x34` power group, `+0x36` position group (-1 when the scenario holds no such group), `+0x38` device flags bits 0 to 4, `+0x3c` machine flags bits 0 to 5 |
| control placement `+0xb8`, palette `+0xc0` | `0x44`, `0x28` | the same head and fields on the `ctrl` tag; `+0x3c` control flags bit 0 (usable from both sides) |

Meanings agree bit for bit (V: Halo 2's device placement `0x1076e0` reads
bits 0 to 4 as initially open, initially off, change only once, position
reversed and the use refusal; the machine placement `0x115020` maps the six
flags, in Halo 3's order, to the machine word). Dropped, named on the
placement: machine flag bit 6 (ignores player, Halo 3's alone) and any device
flag above bit 4. The control placement's `+0x40` (a custom name index in
Halo 3) is left zero as Halo 1's writer leaves it.

**The `+0x228` mapping (slice 6's open item).** `h3_sim::machine::door_flags_of_word`
maps Halo 2's machine word to Halo 3's door word: word bit 0 ("does not
operate automatically") is `+0x228` bit 0 (the crossing question's refusal);
bits 2, 3 and 7 are never set. They are the crossing question's blocking
and holder rules, and no Halo 3 placement flag or Halo 2 word bit is shown
to equal them, so aliasing one would give a field a meaning it does not
have. A door therefore never blocks a crosser by those rules; this is the
close-enough answer, and a trace of Halo 3's machine placement (the writer
of `+0x228`) would settle it (**S**).

**Sounds and effects.** Each reference a Halo 3 device sets (`open`,
`close`, `opened`, `closed`, `depowered`, `repowered`, `delay_effect`; a
control's `on`, `off`, `deny`) goes to the Halo 2 slot of the same name
(`devi +0xdc..+0x104`, `+0x110`; `ctrl +0x128`, `+0x130`, `+0x138`), whose
meaning is the same: the sound or effect that starts when the device opens,
closes, finishes opening or closing, loses or regains power, and when the
delayed effect fires, and the control's use feedback.

A `snd!` is stored as
an item's sounds are (`h3_store_level::ItemSounds`) and an `effe` converts
by `effects::convert`, both through `arsenal::convert_refs`
(`objects::convert_level_object`). A reference that does not convert leaves
its slot empty and is named, and a reference of any other group is a named
loss (`devices::Source::losses`). Halo 3's effect parts that Halo 2 cannot
play are the effect conversion's losses. Device group names are kept to 31
bytes.

Tests: `devices_tests.rs` (`converted_sounds_are_written_at_the_slots_bytes`,
`a_slot_goes_to_the_halo_2_field_of_its_name`),
`scenario_tests.rs` (`machines_are_placed_with_their_groups_and_flags`,
`controls_are_placed_on_their_ctrl_tag_with_the_device_groups`,
`a_group_the_scenario_does_not_hold_is_none_and_named`),
`h3-sim/src/machine_tests.rs`. The disc test for Guardian, Valhalla and
Isolation, which should also count the device sounds that converted, is
still to write. `CONVERTER` 72.

## Slice 6: the `·h3` rules

Owner pick 3a: the two Halo 3 rules apply to a machine whose definition is
in Halo 3's format, and to no other. The seam is
`sim_objects::machine_rules`: a `MachineRules` a game registers, found from
the machine word's format code (`machine_slots::format_code`, written at
machine new, slice 3) by `MachineRulesSet::for_word`. Code 0, Halo 2's, has
no rules, so a Halo 2 machine keeps Halo 2's behaviour; the engine names no
game.

Halo 3's side is `h3_sim::machine`, registered with the other seams
(`h3_sim::register`). Nothing in the engine calls the questions yet: the AI
pass that asks them is not a Rust system, so the first caller is its port.
Every address is the Halo 3 XEX.

| Rule | Address | Port | Branches (each a formula test) |
|---|---|---|---|
| door test | `0x82197140..0x82197208` | `door_obstacle` | bit 0 clear: skip the machine; bit 1 clear or not a door: leave the flag; position exactly 0.0: blocks; else, with placement bit 0 clear, power above 0.0 and a mover near: the crossing answer; else leave the flag |
| sphere gate | `0x82197208..0x82197260` | `in_reach` | squared distance (the x and y terms fused onto the z product) at most the squared sum of the radii |
| surface filter | `0x821979d4..0x82197a14` | `surface_considered` | blocking: only surfaces whose flag bit 0 is set |
| crossing question | `0x82348ca0` | `crossing` | types 0, 1, 12 only; a vehicle needs its definition bit; body bit 2 or definition bit 14 refuses; a closed door that blocks drops a crosser in front of the plane; bit 7 drops a holder; any left is true |
| pathfinding-mobile | `0x8250c9fc..0x8250ca5c` | `pathfinding_mobile` | crate: mobile; machine with bit 4 clear: mobile unless a door; bit 4 set and every other type: no answer |

The marker check is the one slice 3 wrote: the format code in the machine
word, from `sim_tags::formats::of` at machine new. Bits 3 to 5 of the flag
word ride in `mach +0x11e` (pick 2b) and are read only for a `·h3` tag
(`Machine::h3_flags`).

**Named gaps** (constants in `h3_sim::machine`, never guessed):

| Gap | Why |
|---|---|
| the blocking flag's value when the door test leaves it | `r17` is the caller's; its initialisation is in a part of `0x82196b98` the bytes traced do not show |
| the mobility answer for bit 4 and other types | the routine is a fragment: it returns the caller's `r3`, and its caller is untraced |
| the door's plane | the marker (string id `0x2a2`) or the door's basis (`0x820a1b48`) is the host's |
| the placement bits (`+0x228`, bits 2, 3, 7) | no Halo 2 meaning traced; never set ([Slice 5](#slice-5-placements)) |
| giants | no Halo 2 object type; conversion drops them |
| the fusing of the plane dot | not traced; one ulp at the sign boundary |

## Slice 7: network and damage

Typed kernels in `sim_objects::device_use`, entries in
`sim_bridge::sim_device_use` (`replaces_guest`), addresses read with
`h2 disasm`.

| Routine | Registers | Does |
|---|---|---|
| network apply `0xa3fd0` | `eax` object, `xmm0` the position; stack: immediate, has position, has target, the target (`ret 16`) | a position in 0 to 1 (a NaN passes, `comiss` takes neither branch) goes to the body (`+0x140`, `+0x144` cleared), the device is notified (`0x107520`) and the position group's value (record `+4`) takes it; a target in 0 to 1 for a device with a position group is set at once as `0x107370` does (`0x107430`, flag bit 7 of `+0x12c`, the mark `0xb7360`) or moves (`0x1071e0`) |
| HUD prompt read `0x11ba10` | `eax` object -> `eax` | the control definition's action string id (`ctrl +0x124`) |

Tests: `device_use/tests.rs` (`a_network_*`, `the_prompt_is_the_definitions_action_string`).

**Left guest.** `0xa3eb0` and `0xa3f70` (the callers that unpack a peer's
state and call `0xa3fd0`), `0xa4540` (the device-touch event: it resolves two
network ids through `0xa58d0`, tests the device and unit types and the
definition's bit, then calls `0x107840`; needs `0xa58d0` as a callout) and
the damage reset `0xcfc90` (inside the larger damage port). The call into
`0xa3fd0` keeps `eax` as the entry's; its callers read none.

**Live-in table.** No new callout: the entry reuses `0x107430` and
`0xb7360`; the group set `0x1071e0` is Rust (`device_use::group_set`). `0xa4540` will need `0xa58d0`.

## Related

- [object-update.md](object-update.md) ("Slice 11: small types"), [object-update-bodies-types.md](object-update-bodies-types.md)
- [h3-bipeds.md](../../games/h3/bipeds.md) (the same marker route for bipeds), [h1-physics.md](../../games/h1/physics.md)
- [objects.md](../../games/h3/objects.md), [rebuild.md](../../games/h1/objects/rebuild.md), [objects.md](../../formats/tags/objects.md) ("Engine extension: mach and ctrl")
- [source-formats.md](../../formats/tags/source-formats.md), [tag-definitions.md](../../formats/tags/tag-definitions.md)
