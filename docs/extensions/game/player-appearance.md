# Player appearance

Status: Partly built. The settings, the menu page, `player.appearance` and the tick that writes and publishes the profile slot are tested offline; the change on a living player, with a slot or on a level boot with none, is not seen in a run yet ("Not verified").
Code: `crates/extensions/game-core/src/appearance.rs` (`Shared::tick`, `step`, `install`), `appearance/method.rs` (`player.appearance`), `crates/extensions/debug-menu/src/sources/appearance.rs` (the menu page). Tests: `appearance/tests.rs`, `sources/appearance.rs`.
Switch: settings `appearance.*` (`settings.toml` `[appearance]`, default 0 each) and feature id `appearance` (`H2_FEATURES=-appearance`), listed in [switches.md](../../runtime/switches.md).

The local player's Halo 2 appearance, as a retail profile holds it: the
model, the primary and secondary player colours, the emblem's two colours,
its foreground and its background. Each is a setting with retail's choices
and names, so it survives a restart and the debug menu's rows come from the
settings store. The rule: the game only ever gets a look its own check
passes, through its own publish path.

| Setting | Retail label | Choices | Byte | Shows on the player |
|---|---|---|---|---|
| `appearance.model` | `Player Model` | 2 (Spartan, Covenant Elite) | 4 | at the next spawn |
| `appearance.primary` | `Primary Player Color` | 18 colours | 0 | at once; a team game puts the team colour here |
| `appearance.secondary` | `Secondary Player Color` | 18 colours | 1 | at once |
| `appearance.emblem_primary` | `Primary Emblem Color` | 18 colours | 2 | at once |
| `appearance.emblem_secondary` | `Secondary Emblem Color` | 18 colours | 3 | at once |
| `appearance.emblem_foreground` | `Emblem Foreground` | 64 | 5 | at once |
| `appearance.emblem_background` | `Emblem Background` | 32 | 6 | at once |

Byte 7 is the emblem's flags; the feature keeps it as the profile has it.

## How it works

```mermaid
flowchart LR
  row[menu row / settings.set / player.appearance] --> store[(settings store)]
  store --> tick[tick before: Shared::tick]
  slot[profile slot +0x130] --> tick
  tick -->|differs| write[write slot, call 0x18fe9e]
  write --> cfg[player configuration]
  cfg -->|0x14be90, 0x14bfc0| unit[unit colours and emblem]
  noslot[no slot: living player +0x84] --> tick
  tick -->|no slot: write +0xd4, call 0x14be90| cfg
  cfg -->|next spawn, 0x14f040| model[model]
  tick -->|profile values for unset keys| store
```

Each tick, a `before` row on the game tick (`Appearance`, ordered inside
every other answering row of its class) reads the slot of local user 0 and
runs `step`:

| Case | What happens |
|---|---|
| First look at a slot, or another profile signed in | Each set key is written over the slot; each key never set takes the profile's value. |
| Same profile, the game changed the slot (retail's Appearance screen) | The changed fields go into the settings; nothing is written. |
| Same profile, a set key differs from the slot | Written. |
| No slot (nobody on local user 0, as in a level boot) | The tracker forgets the slot; the living player of local user 0 stands in for it. Its active look (player `+0x84`) is read afresh each tick: each set key that differs is written, each key never set takes the player's value. A look the game's session puts back is written again and never taken into the settings. |
| No slot and no player | Nothing. |

A key is "set" when it came from the file, a flag or the environment, or
was changed in this run by a player (the store's `on_change`, ignoring the
feature's own adoptions). A write goes through `publish_and_tick`. With a
slot: the seven bytes into the slot, `0x18fe9e` with EDI the port (as the
game's slot setters do), then the tick itself. With no slot: the seven
bytes into the player's requested configuration (player `+0xd4`, look at
`+0x40`), then `0x14be90` with EAX that configuration and the player's index
on the stack, which copies it to the active configuration (`+0x44`), runs
the game's own check (`0x14bc80`) and recolours the unit; then the tick.

The model is read from `+0x88` at the next spawn (`0x14f040`). Either way
the look is first checked with `0x153750`'s bounds and is never written when
it fails.

## Interfaces

| Point | What |
|---|---|
| profile `+0x118` | the eight bytes (colours 0 to 3, model, foreground, background, flags) |
| slot `0x54e8e0 + 0xc70 * port` | `+0` flags (bit 4 signed in), `+4` local user, `+0x18` profile (so the look is at `+0x130`), `+0xc1c` name |
| `0x153750` | the range check (`live_proto::PlayerLook::valid`); `0x1a0899` zeroes a block that fails, so 0 is every default |
| `0x18fd94` | builds the configuration; copies slot `+0x130..+0x140` to configuration `+0x40` (`0x18fe17`) |
| `0x18fe9e` | rebuilds port EDI's configuration and hands it to the session (`0x64840`); called by `0x8c5e2`, `0x8c647`, `0x2b4cbe` |
| `0x14be90` | applies a new configuration (EAX; the player's index on the stack) to player `+0xd4` and `+0x44`; with a unit, `0x14bfc0` copies the emblem to the unit and recolours it (`0x15f330`, `0x7f790`, `0xbacc0`); the feature calls it when there is no slot |
| `0x14f040` | the spawn: reads the model (player `+0x88`) |
| globals `+0x160` | the colour block (count, then 12-byte RGB elements, read by `0x1a06a0`); `player.appearance` reads it from the loaded map |

The names come from the disc's string lists under
`ui\screens\game_shell\settings_screen\player_profile\` (`multiplayer_settings`,
`color_picker`, `choose_emblem`, `choose_player_model`); the RGB values are
read at run time and never kept in the repository.

The agent method is [`player.appearance`](../agent/agent-api-sim.md#the-appearance-playerappearance);
the menu page is Player > Appearance ([debug-menu.md](../debug-menu/debug-menu.md#sections)).

## Rules and limits

- A look the game's check refuses is never written; a byte that is none of
  retail's choices is never taken into the settings.
- The settings are global, not per profile: a set key wins over whichever
  profile signs in.
- A co-op session greys the menu rows with the session's reason; the
  feature itself still writes the local slot when a setting changes.
- Inert in Theater playback (planned, so the film's hook digest matches; it never writes and `player.appearance` is not added). Off in a headless run (no settings store).

## Evidence

- **Code:** the addresses above, read with `h2 disasm`; the names with
  `h2-tools strings` on the retail disc.
- **Test:** `the_feature_keeps_the_store_and_the_slot_together`,
  `a_sign_in_puts_the_set_fields_over_the_loaded_profile`,
  `the_games_own_change_is_taken_and_a_setting_change_is_written`,
  `with_no_slot_the_settings_go_to_the_living_player_through_the_apply`,
  `with_no_slot_a_look_the_session_puts_back_is_written_again_not_taken`,
  `with_no_slot_a_look_the_check_refuses_is_never_written`.

## Not verified

- **S:** that `0x18fe9e`'s configuration reaches `0x14be90` in a local
  campaign or multiplayer game (verify: `player.appearance` then `live.look`).
- **S:** that the tick runs at the main menu, so a sign-in there is
  written before the next game.
- **S:** the no-slot path on a level boot (`h2 play --level bloodgulch`):
  that the session does not put the previous look back, and the
  live-in row for `0x14be90` (the generated table lists none; regenerate
  with `H2_UPDATE_LIVE_IN=1`) (verify: `player.appearance {"model":"elite"}`,
  `live.look.model` is `elite`, then the next spawn is the Elite).
- The team colour in a team game; the model at the next spawn.

## Related

- [live-api-social.md](../../live/live-server/api/live-api-social.md): Live carries the same eight bytes (`live_proto::PlayerLook`) as a signed-in profile's `look`.
- [switches.md](../../runtime/switches.md) lists every setting.
