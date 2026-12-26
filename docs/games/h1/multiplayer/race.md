# Halo 1 race

Status: Partly built. A converted level's race track flags are race checkpoints and Race plays Halo 1's three race types, with its touch test on foot and in a vehicle and each player's best lap.
Code: `crates/games/h1-convert/src/placements.rs` (`H2Flag::RaceCheckpoint`), `crates/games/h1-convert/src/race_variants.rs`, `content/modes/rules/race.rules`, `crates/formats/forge-doc/src/labels.rs` (`flag_label`), `crates/extensions/game-rules/src/rules/world/zones.rs` (`default_area`). Tests: `crates/games/h1-convert/src/tests.rs`, `race_variants.rs`, `crates/formats/rules/tests/modes.rs` (Race), `crates/formats/forge-doc/src/tests/labels.rs`, `zones.rs`.
Switch: none.

Halo 1's race game type plays on a converted Halo 1 level through our Race script: the converter writes each race track flag as a race checkpoint, and the import writes Halo 1's race variants as Race variants with the matching options. Race reads a map's race checkpoints where it has any and its King of the Hill hills where it has none, so a hill never stands in for a checkpoint on a converted level.

```mermaid
flowchart LR
  F["Halo 1 race track flag<br/>(kind 3, index in team)"] --> C["netgame flag type 6<br/>team = index"]
  C --> L["label race_checkpoint<br/>number = index"]
  L --> Z["zone: Halo 1's touch test<br/>round the flag"]
  Z --> R["race.rules<br/>label checkpoint"]
  H["hill_corner flags"] -. no race checkpoint .-> R
  V["Halo 1 race variants"] --> B["Halo 1 &lt;name&gt;.h2variant<br/>Race + options"]
  B --> R
```

## How it works

| Step | What | Code |
|---|---|---|
| Convert | a race track flag (Halo 1 kind 3) becomes a Halo 2 netgame flag of type 6 with Halo 1's index in its team field; an index of 32 or more is dropped and reported | `placements::h2_flags`, `spawn_points_and_flags`, `RACE_CHECKPOINTS` |
| Label | a type 6 flag's built-in label is `race_checkpoint`, numbered by its team field, with no team | `forge_doc::flag_label`, `flag_team` |
| Zone | each race checkpoint is its own zone, tested as [below](#the-touch-test); checkpoints sharing a number are never grouped as a hill's corners | `zones::default_area`, `Zones::new`, `checkpoint_touched` |
| Read | Race's `label checkpoint: zones numbered at least 3 at most 64 = "race_checkpoint"` reads the map's `hill_corner` flags when it has no race checkpoint | `rules::labels::fallback`, `reads` |
| Variants | `h2 import halo1` (and the import before `h2 play`) writes Halo 1's race variants into `<data>/game-variants` as `Halo 1 <name>.h2variant`, each the Race script with its options; Halo 1's Race is Race's own defaults and is not written | `race_variants::write`, `h1_import::import::import` |

Type 6 is Halo 2's race checkpoint in its public tag definitions (**S**). No retail map places one and no Halo 2 engine reads it, so a race checkpoint never clashes with a hill (11 to 18) or another flag.

### The touch test

| Player | Tested at | In reach |
|---|---|---|
| On foot | the middle of the player | within 1.5 of the flag (`RACE_CHECKPOINT_RADIUS`), and no more than 0.6 over or under it (`RACE_CHECKPOINT_HEIGHT`) |
| In a vehicle, in any seat | the middle of the vehicle | within 2.5 of the flag (`RACE_CHECKPOINT_VEHICLE_RADIUS`), at any height in that ball |

A middle is the centre of the object's bounding sphere (`Object::BOUND_CENTER`). A checkpoint given an area of its own in Forge uses that area instead, as every zone does, tested at the player's position or the vehicle's.

### Lap times

A lap is timed from the player's start to its end, and the next begins there (`race.rules`, `since`). Each player's best of the round (`best`) is said with each lap, `Lap 2 of 3, best 0:48`, and with the win. A rally has no laps, so no times.

### Race's options

| Option | Values | Halo 1 field |
|---|---|---|
| `laps` | 1 to 32, default 3; in a rally, checkpoints to score | variant `+0x40` |
| `order` | `in_order` (default), `any_order`, `rally` | race type, `+0x4c`: normal, any order, rally |
| `team_scoring` | `minimum` (default), `maximum`, `sum` | team scoring, `+0x50` |

| Order | A lap |
|---|---|
| `in_order` | the checkpoints by number from the lowest, and back to the lowest; a number the map skips is no checkpoint |
| `any_order` | every checkpoint once in any order, then back to the player's start: the first checkpoint the player touched in the round |
| `rally` | one checkpoint in play for everyone; the first there scores, and the next is drawn from the others, never the same one twice running |

A lap (a rally checkpoint) is a point. A player who has run `laps` races no more. Free for all, the first to `laps` wins; in a team game a team wins when its laps reach `laps`, its laps being its slowest player's, its fastest player's or all its players' together. Team laps are summed and rally draws made in `on tick`, after the tick's entries, so an entry costs no loop.

### Halo 1's built-in race variants

| Variant | Teams | `order` | `team_scoring` | `laps` | Written |
|---|---|---|---|---|---|
| Race | no | `in_order` | `minimum` | 3 | no: Race itself |
| Rally | no | `rally` | `minimum` | 15 | `Halo 1 Rally.h2variant` |
| Team Race | yes | `in_order` | `minimum` | 3 | `Halo 1 Team Race.h2variant` |
| Team Rally | yes | `rally` | `minimum` | 5 | `Halo 1 Team Rally.h2variant` |

`RaceVariant::read` reads the same fields from any Halo 1 variant record, so a saved Halo 1 race variant maps the same way once something reads one.

## Rules and limits

- Any order and rally race the checkpoint numbers 0 to 30 (`pow` in `race.rules`, one bit a number in a 32-bit int); Halo 1 also races 31. In order has no such limit.
- A rally draw is even over the checkpoint numbers; Halo 1 counts numbers but walks flags, so a number placed twice is a little likelier there.
- Best laps are said in whole seconds and last a round. They are not on the scoreboard.
- Halo 1's lap sounds are not played.
- The drawn checkpoint and `rules.zones` show the ball of 1.5, not the vehicle's reach.
- `laps` above 32 is held to 32 when a Halo 1 variant is read.

## Evidence

Halo 1 XBE, **E**:

| Fact | Address |
|---|---|
| Race engine table entry (engine 5) | `0x0022ede8` |
| Race start: race flags of kind 3 with an index under 32, one mask bit each; the lowest index is a normal race's start; a rally draws its first checkpoint | `0x000fc450` |
| Which checkpoint is next for a player: none past `laps`; the rally checkpoint; the start once all are touched; else in order the lowest untouched, any order any untouched | `0x000fc240` |
| A touch: an any-order start is the first checkpoint touched; a rally scores and draws again; back at the start with all touched is a lap | `0x000fc8a0` |
| Rally draw: never the previous checkpoint | `0x000fc190` |
| Touch test: radius 1.5 and height 0.6 on foot, radius 2.5 in a vehicle | `0x000fc960` (`0x000fca07` on foot, `0x000fc9ed` in a vehicle), flag query `0x00103390` |
| A player's best lap | player `+0xc4` |
| Team laps: minimum, maximum or sum of the team's players' laps | `0x000fc810` |
| Built-in race variants | builders `0x00100740`, `0x001006a0`, `0x00100600`, `0x00100560` of the table at `0x001f65e8` |

## Not verified

- Race on a converted Halo 1 level in a running game: the zones, on foot and in a vehicle, the checkpoints' numbers and the written variants in Custom Games' list.
- That Halo 2's bounding sphere sits where Halo 1's middle does. The spheres are Halo 2's, of its own bipeds and vehicles, so the 0.6 may be a little easier or harder to meet.
- Halo 1's names for the four built-in variants: the builders are told apart by their team byte and race type, and named Race, Rally, Team Race and Team Rally by that.

## Related

- [multiplayer.md](multiplayer.md), [multiplayer-vehicles.md](multiplayer-vehicles.md) (what the converter places).
- [rules-engine-ports.md](../../../formats/rules/rules-engine-ports.md) (Race), [game-types-without-carriers.md](../../../formats/rules/game-types-without-carriers.md) ("Maps for scripted games").
