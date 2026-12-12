# Halo 1's global sounds in a store build

Status: Partly built. Water, grenades, falling damage, the announcer and the unit HUD alarms are Halo 1's; flashlight, melee material and co-op teleport sounds stay Halo 2's.
Code: `crates/games/h1-objects/src/globals_sheet.rs` (`to_store`), `crates/tools/workspace/src/sandbox_globals.rs` (`copy_globals`, `copy_events`, `copy_cues`), `crates/tools/workspace/src/sandbox_source.rs` (`globals_sheet`, `announcer`, `alarms`), offsets in `crates/games/h1-convert/src/globals.rs` (`sounds`). Tests: `crates/games/h1-objects/src/globals_sheet_tests.rs`, `crates/tools/workspace/src/sandbox_globals_tests.rs`, `crates/tools/workspace/src/sandbox_tests.rs`.
Switch: none. The `halo1` sandbox's `globals` and `player.alarms` rows turn it on.

A store build of a Halo 1 level takes its globals (`matg`), multiplayer
globals (`mulg`) and HUD globals (`hudg`) from Halo 2's `shared` map. The
import stores Halo 1's own values for those as sheets, and the build copies
them over Halo 2's fields as it reads each tag. No slot keeps a Halo 2 sound:
a Halo 1 key the store lacks leaves the slot empty and is logged once by name.

## How it works

```
h2 import halo1 (objects step)
  globals_sheet::to_store
    Halo 1 matg ─► converts grenade effe/eqip/proj, falling jpt!
               ─► halo1\globals\globals.matg      (globals sheet)
    each unhi  ─► halo1\<unhi path>.hudg          (alarms sheet)

build on load (SandboxSource::read)
  matg  ─► swap_globals ─► globals_sheet ─► copy_globals
  mulg  ─► swap_lists   ─► announcer     ─► copy_events
  hudg named by matg +0x110 [0] +0x30 ─► alarms ─► copy_cues
```

A sheet is a loose tree in Halo 2's layout holding only the fields the
build copies. The alarms sheet the build uses follows the level's mode:
`player.alarms.multiplayer` for scenario type 1, `campaign` for 0.

| Build tag | Field (Halo 2) | Halo 1 source |
|---|---|---|
| `matg` | sounds `+0xe0` (`0x10`): entering and leaving water | `matg +0xf8` |
| `matg` | grenades `+0x100` (`0x2c`): maximum `+0`, throwing effect `+0x4`, equipment `+0x1c`, projectile `+0x24` | grenades `+0x128` (`0x44`): `+0`, `+0x4`, `+0x24`, `+0x34` |
| `matg` | falling `+0x140` (`0x68`): harmful `+0x8`, maximum `+0x20`, damage `jpt!` `+0x10`, `+0x24`..`+0x44` | falling `+0x188` (`0x98`): harmful `+0x8`, maximum `+0x28`, `jpt!` at `+0x10`, `+0x2c`..`+0x6c` |
| `matg` | fall speeds `+0x5c` | recomputed: `sqrt(2 g d)` with the build's own gravity (`fall_speeds`) |
| `mulg` | each event response's nine sounds (runtime `+0x98`..`+0xe8`, `0xa8` per response, sounds `+0x44`) | multiplayer info `+0x164`, sounds `+0x5c`: the line `EVENTS` names, in all nine slots; none if Halo 1 has no line |
| `hudg` | sound cues `+0x418` (`0x18`): Spartan `+0`, latched `+0x8`, scale `+0xc`, Elite `+0x10` | `unhi` warning sounds `+0x3c0` (`0x38`): sound `+0`, latched `+0x10`, scale `+0x14`; the whole list is replaced |

The announcer rows (`h1_convert::globals::sounds::EVENTS`, 32 of them):

| Halo 2 block | Events given Halo 1's line |
|---|---|
| general | game over, one minute and thirty seconds to win (both teams), respawn countdown, respawn, teleporter |
| flavor | double, triple and killtacular, killing spree, running riot |
| slayer, ctf, oddball, king | each game's name; oddball's play ball; hill controlled, contested and moved |
| ctf, assault | the flag failure, countdown timer and hill move effects |

Every other Halo 2 event plays nothing, as in Halo 1.

## Rules and limits

- No quiet fallback: a sheet the store lacks is logged once (target `h1_sounds`) and the level's own fields stay; a key a sheet names that the store lacks nulls its slot, is logged once and is listed in `Applied::missing`.
- Copies leave no unreachable node in the tree (`sandbox_globals::prune`).
- A fall-speed recompute that has no answer leaves Halo 2's speeds and logs a note.
- The sheets are stored by `h1-objects` `CONVERTER` 15; the build is `SANDBOX_BUILD_VERSION` 5.

## Evidence

- Halo 1 offsets: read from Blood Gulch's `globals\globals` and `ui\hud\cyborg_mp`. The `cyborg_mp` cues are shield hit `2`, shield charge `1`, shield low `4`, shield depleted `8`, low health heartbeat `0x10`.
- Halo 2 offsets: `shared.map`'s `globals\globals`, `multiplayer\multiplayer_globals` and `ui\hud\default`. Retail Halo 2's global sounds are both null and its multiplayer info's sounds block is empty.
- Halo 2's fall speeds (9.478, 6.205, 8.010) equal `sqrt(2 g d)` for its distances 6, 10 and 14 under `g = 3.208`, which is why they are recomputed rather than copied.
- Neither game's falling `jpt!` names a sound; landing sounds come from the biped's `foot`, already converted.

## Not verified

- That the announcer, alarms, water and grenade sounds play in a run on Blood Gulch. The announcer's start reads as the `Announcer` owner (`audio.requests` outcome `admitted`, owner `announcer`); that it is heard is unchecked.
- That Halo 2's engine reads `matg +0xe0` for water.

## What's left

| Item | State | Where |
|---|---|---|
| Flashlight and night vision | Halo 1's player info names an `effe`; Halo 2's slots are `snd!` | `globals_sheet` |
| Melee sounds of Halo 1's materials | not copied | `globals_sheet` |
| Co-op teleport effect | not copied | `globals_sheet` |
| Team-coloured announcer lines (red, blue, team names, race, vehicles, hill occupied, countdown end) | no Halo 2 event takes them | `EVENTS` |
| Grenade HUD (`grhi`) in the grenade rows | Halo 2's slot untouched | `copy_globals` |
| Player damage scales | Loose campaign and multiplayer levels have no pinned globals. The assembled game uses its existing table. | `h1_objects::convert::Tree::install_tags` |

## Related

- [sounds.md](sounds.md): how each `snd!` converts.
- [asset-store.md](../asset-store.md): the sandbox table and build on load.
- [census](notes/2026-12-06-bloodgulch-store-sounds.md): Blood Gulch's built sounds.
