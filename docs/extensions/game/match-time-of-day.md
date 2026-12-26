# The time of day a match is played at

Status: Built. No game run has shown it yet.
Code: `crates/extensions/game-core/src/match_sun.rs` (`Clock`, `Driver::step`, `want`), `crates/formats/rules/src/sun.rs` (`Sun`), `crates/formats/variants/src/ext.rs` (`Ext::sun`, `Ext::light`), `crates/formats/variants/src/wire.rs` (`encode_lit`, `decode_lit`). Tests: `match_sun::tests`, `rules::sun::tests`, `variant_ext::tests` (`the_time_of_day_is_the_same_on_the_host_and_every_live_guest`, `system_link_takes_the_time_of_day_and_no_other_option`), `variants::wire::tests`, `rules::record::tests`, `rules/runtime/tests/sun.rs`.
Switch: `match-time-of-day` (on), listed in [switches.md](../../runtime/switches.md). `rules` off leaves System Link with the map's own light.

A game type, or its script while it runs, says what hour a match is lit
for and whether the sun moves. Every machine works the hour out from the
game tick, so a networked game has one sun. The map's own light comes back
when the match ends.

```text
script: set_time_of_day(hour, pace) ── first
variant: time_of_day, day_night, day_length ── next ──> Want ──> Driver ──> sun.time, sun.time.speed
the map's environment ── last                                    (keeps what the map had)
```

## What it takes to see it

| Video → Graphics → Lighting | The level | The 3D sky |
|---|---|---|
| Dynamic | lit for the hour, shadows included | follows the hour |
| Retail | keeps the light baked into it | follows the hour |

Each player's lighting is their own setting, and the match leaves it alone.

## The settings

| Setting | Values | In the block |
|---|---|---|
| `time_of_day` | `map_default`, `dawn` (6), `noon` (12), `dusk` (19), `night` (22), `midnight` (24), or a whole hour from 1 to 24 | `+0x11b` |
| `day_night` | whether the sun moves | flag bit 3 |
| `day_length` | minutes of play a whole day takes, 1 to 240; `map_default` | `+0x11d` |

Together they mean:

| `time_of_day` | `day_night` | `day_length` | The match |
|---|---|---|---|
| map default | off | any | the map's own light |
| map default | on | map default | the [map clock](../../engine/native-render/lighting/day-night.md#map-and-match-defaults) |
| map default | on | set | the map clock at that pace |
| an hour | off | any | that hour, still |
| an hour | on | map default | from that hour, a day in 24 minutes |
| an hour | on | set | from that hour, a day in that many minutes |

They are set in five places, all writing the one block of the variant:

| Place | Rows |
|---|---|
| Game Setup → Quick Options | **Day-night cycle** and **Time of day**, after the script's own rows. Incursion shows only the cycle: its expedition has its own hours |
| The variant editor → More Options | **Time of Day** (every hour) and **Moving Sun** |
| Studio's game type editor | the settings table's three rows |
| A script's `settings` block | `time_of_day = dusk` |
| A script while it runs | [`set_time_of_day`](../../formats/rules/rules-world-api-reference.md#time-of-day) |

A playlist names saved variants, so an entry plays at its variant's hour.

## How it works

`Clock` looks after each tick. It writes the sun only when what is asked
for changes, the map loads, or the tick runs back (a checkpoint, a film). A
sun moved by hand from the debug menu stays where it was put until then.

The first write of a map load keeps what the map had: its hour and pace, or
the angles set over the level's own. When nothing asks any more, or the
match ends, that goes back. A map with a clock gets the hour that clock
would have reached.

The map's own environment goes on first
(`sky_light_package::ensure`, then `match_sun::loaded`), so it never writes
over the match's.

## Who agrees with whom

| Game | Where each machine's hour comes from |
|---|---|
| Alone, split screen | the variant's block |
| Live | the host's block, sent to each guest ([the extension](game-options-extension.md#how-it-reaches-every-player)); a script's clock by its own cue |
| System Link | the same three settings, sent with the variant itself; a script's clock does not travel |

**System Link.** The other options of the block stay off there. These three
change only the picture, so each machine plays them
(`variant_ext::Decision::Light`). They go to the guests in the message that
carries the variant (`rules::record`, `variants::wire::encode_lit`):

```text
the game's own    | index 4 | flags, name, settings ... |
with a time of day | 15 | index 4 | flags, name, settings ... | hour 5 | moves 1 | day length 8 |
```

- A variant that sets none is sent as the game sends it, bit for bit.
- 15 is no game type's index. A machine that does not know it refuses the
  variant and cannot join, so every machine needs a build with this.
- A variant whose name is 30 or 31 characters is sent without its time of
  day, and the guests keep the map's light: the message is never longer than
  the game's longest.
- The next variant the host picks takes the hour with it: one with no time of
  day leaves none on the guests.

`Sun` counts from a tick in 16.16 fixed point, so a machine that joins
late is at the same hour as the rest. A guest on a build without the
option keeps the map's light.

## Rules and limits

- The simulation reads none of this. AI sight, spawns and scores are the
  same at any hour.
- A map on a fixed world (its sun does not follow a clock) keeps its tag's
  sun.
- The fastest pace is 60 clock hours a minute of play, a day in 24 seconds.
- An hour or a length out of range makes the whole block ignored, as every
  other field does.
- On System Link a script's `set_time_of_day` lights the host alone. The cues
  that carry it ride the Live tunnel
  ([rules-world-api.md](../../formats/rules/rules-world-api.md), "The show
  channel").

## Not verified

- A match seen at a chosen hour, on a host and a guest together.
- Two machines on System Link: that the message with a time of day is taken,
  and that the record's spare bytes reach the match on the guest.
- The hand-back at the end of a match on a map whose environment has a
  cycle of its own.

## Related

- [Day and night under Lighting Dynamic](../../engine/native-render/lighting/day-night.md)
- [Game options: the extension](game-options-extension.md)
- [Set the time of day in Studio](../../apps/studio/time-of-day.md)
