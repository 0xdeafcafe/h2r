# Game setup in Studio: skulls, campaigns, game variants, Firefight and Siege

Status: Partly built. Studio edits and saves all four; the game does not yet read a skull set, honour a campaign's per-mission settings or list a campaign saved in a package.
Code: `crates/apps/studio/src/app/game_setup.rs` and `app/game_setup/` (state and edits; `game_variants.rs` is the Game variants page), `ui/game_setup.rs` (pages and panels), `viewport/game_setup.rs` (overlays), `api/game_setup.rs` (methods). Tests: `app/game_setup/*.rs`, `api/tests/game_setup_tests.rs`, `crates/formats/content/src/skull_set.rs`, `content/src/campaign_list/tests.rs`.
Switch: none.

Game setup is five editors. Three are pages of the Game setup document
(`Doc::GameSetup`), which draws over the Engine bench as the game type
script does: **Skulls** (skull sets), **Campaigns** (ordered missions
of any game) and **Game variants** (a game type's settings as a form).
Content > Skulls, Content > Campaigns and Content > Game variants open it
on that page. Two are tools of the Map home, next to Encounters:
**Firefight** and **Siege**. Each one saves to the edit target as content.
A skull set and a campaign are `data` items. A Firefight or Siege setup is
a map variant of the open map. Every control sends one
`Action::GameSetup(SetupAction)`, and the agent API's methods make the
same edits through the same functions.

```
Game setup document                                 Map home tool rail
+-----------+---------------------+-------------+   +---+----------------+
|Skulls|Camp|  Skull cards        |  Inspector  |   |   | Firefight      |
|           |  [skull][skull]...  |  switch     |   | O | Save  Overlay  |
| Campaigns |  Ours               |  effect     |   | S | Places         |
|           |  [skull][skull]...  |  dials      |   | E | Crates         |
| set name  |                     |             |   | F | Team and lives |
| New Save  |                     |             |   | S | Waves (table)  |
| saved sets|                     |             |   | P |                |
+-----------+---------------------+-------------+   +---+----------------+
```

## How it works

### Skulls

The page shows a card for each skull, in the engine's order. The fifteen
retail skulls come from `game_core::skulls::ABOUT`. Our six follow from
index 15 (`content::skull_set::KEYS`). A card paints the skull in its
tier's colour, gold or silver.

Single-click selects a card;
double-click turns it on or off. The inspector shows the selected skull:
its switch, what it does, its tier, whether a multiplayer game may name it
(`live_proto::skulls::MULTIPLAYER`) and the level that stocks it. For our
skulls it also shows the effect's dials as value bars. A dial's default is
the effect's constant (`game_core::skulls_custom`).

A skull set is `skulls/<slug of its name>.skulls.toml`
(`content::skull_set::SkullSet`):

```toml
format = 1
name = "Floaty"
description = "..."          # optional
on = ["iron", "low_gravity"]  # in KEYS order

[tuning.low_gravity]          # our skulls' dials; a default is left out
gravity_scale = 0.3
```

| Skull | Dial | Range | Default |
|---|---|---|---|
| `acrophobia` | `fly_speed` | 1 to 12 | 4 |
| `low_gravity` | `gravity_scale` | 0.1 to 0.9 | 0.5 |
| `fall_damage` | `fall_safe` | 1 to 10 | 3 |
| `fall_damage` | `fall_damage_per_speed` | 0.05 to 2 | 0.3 |
| `unlimited_grenades` | `grenade_cap` | 1 to 8, whole | 4 |

### Game variants

A game variant is a `.h2variant` file: a game type's settings (score to
win, time limit, respawn, weapons, teams and the rest) over the engine's
built-in script. The page is the library's `variants::VariantEditor` over the
setting definitions of the open disc's `mainmenu` map (the built-in model
without a disc, where each setting is a number rather than a menu of the
values the game offers).

| Area | Holds |
|---|---|
| List | three groups of rows, each with its game type's glyph: **New**, a row per game type; **Built-in**, **Start from a built-in variant...**, a searchable dialog over the disc's own variants, which opens a copy to edit; **Saved**, the `game-variants` folder |
| Form | the name and what the variant is (`Slayer · rules script`, with **Open script** to show a built-in script in the Game types editor), then the settings of the game type by page (`Schema::pages_for`): a switch for a setting whose two values are Off and On (No and Yes, Disabled and Enabled), a menu of the values the game offers for the rest |
| Inspector | **Save**, Undo, Redo, Revert, Close; what the game would reject; **Use it**: **Save and launch in the open level**, and **Give to entry** for the entry picked in a dialog of the open playlist file's entries (**Pick an entry...**, disabled with its reason while no playlist file is open) |

A new variant nobody has changed is clean: the tab, **Unsaved changes** and **Revert** show an edit only after one (`VariantEditor::has_changes`). The two dialogs are `variants.picker` (`which` builtin or entry), the entry pick is `variants.target`.

**Save** writes `<data root>/game-variants/<name>.h2variant`, which Custom
Games lists, Launch takes as `variant`, and a playlist entry takes as its
record. It refuses a name that is empty and a setting the game's clean-up
rejects. A new variant of a type carries that engine's built-in script; a
script's options are edited in the Game type script editor, not here.

### Campaigns

A campaign lists its missions in play order. Each mission is a level of
Halo 1, 2 or 3 that `levels.list` finds (`App::campaign_levels`). **Add
mission...** picks one, grouped by game. Drag a row to reorder.

The inspector sets the mission's difficulty, co-op seats, skulls, starting
location and end trigger volume. **Play from here** opens the mission's
level. Once it is open, it asks for the editor's own game on it
(`App::campaign_play`).

The campaign is the manifest the game's picker
reads ([campaign-picker.md](../../games/h1-runtime/campaign-picker.md)),
saved at `campaigns/<key>/campaign.toml`. A mission's settings are
optional `[[level]]` fields (`LevelInfo::check_setup`):

| Field | Value |
|---|---|
| `game` | `halo1`, `halo2` or `halo3` |
| `difficulty` | `easy`, `normal`, `heroic` or `legendary`; none: the player's |
| `skulls` | skull keys, each once |
| `coop` | 1 to 4 seats |
| `start` | a starting location index |
| `end` | a trigger volume name, up to 31 bytes |

### Firefight

The tool works on the open map:

- **Places** puts a wave drop (`ff_drop`), a defend point (`ff_base`, for
  the team that has fewer) or cover (`ff_cover`) at the camera's focus. It
  uses `Action::PlaceLabelAt`, as the AI ground's place tools do, so a
  mark is a labelled netgame flag that the gizmo moves and undo takes
  back. Drops are numbered in zone order (`forge_doc::waves::zone_order`).
- **Crates** adds a weapon or ammo crate. A crate is a spawner of one of
  the map's item collections, labelled `ff_weapon` or `ff_ammo`.
- **Team and lives** sets the home team and the lives pool.
- **Waves** is the wave table. Pick a round to see its skulls, the set's
  skulls, and each wave's squads in rows: class, arrival (auto, foot,
  ship or pod), drop, the count per player, the most, and the weapon
  tier. `forge_doc::waves::check` checks every edit. A refused edit
  changes nothing.

**Save** writes `map-variants/<map>/firefight.h2mapvariant`. It contains
the marks, the crates, the `ai_ground` recipe (`home`, the classes) and
the wave set. Its base hash is the hash of the map file on disk, so the
lobby lists it for that map. The tool reads the variant back when the map
opens.

### Siege

**Plan from map** runs the layout recipe of `siege.layout` over the open
map. The phase strip then shows one column per phase, with the final
assault last. Each column counts its sites, attack and defend spawns and
gates.

Picking a phase lists the map's flags as site chips, or in the
final assault the goal picker. It also lists the starting locations as
attack and defend chips, and the gates that open in that phase.

**Selection as a gate** adds the selected crate, machine, scenery or vehicle.
**Save** writes `map-variants/<map>/siege.h2mapvariant`. It holds labels
on the map's own entries (`siege_site`, `siege_goal`, `siege_attack`,
`siege_defend`, `siege_barrier`, each numbered by phase), as the built-in
layouts do
([rules-engine-modes.md](../../formats/rules/rules-engine-modes.md#siege-layouts)).

### In the World

While the Firefight or Siege tool is open and its Overlay is on,
`viewport/game_setup.rs` draws the following:

- Firefight: drops as numbered rings, each with the arrivals its squads
  ask for. Defend points in their team's colour, marked home. Cover as a
  square, and crates as boxes.
- Siege: sites as rings with their phase, and the goal as a double ring.
  Spawns as red or blue dots, and gates as bars with the phase they open
  in. The phase the strip shows is drawn at full strength and the others
  faint.

## Interfaces

The `skulls.*`, `campaign.*`, `variants.*`, `firefight.*` and `siege.*` methods
([agent-api-extensions.md](agent-api/agent-api-extensions.md#game-setup)).
A save goes to `package`, or else to the edit target (`NO_TARGET` when
there is neither). Map variants are built by `variant_doc::compose`. It
writes marks as `forge::Session::place_marker` does and crates as Forge's
palette does (`forge_variants::spawner_add`), so the game, the lobby and
the ground build read a Studio variant the same way as one made in Forge.

## Rules and limits

- A skull set's `on` keys are known and listed once; its dials stay in
  range (`SkullSet::validate`).
- A campaign has 1 to 20 missions, and a level appears in it once.
- A Firefight variant needs a wave drop. A Siege layout needs a site in
  every phase before the last, and a goal. A gate must be solid.
- The Siege tool's edits name the map's own entries. An index the map
  lacks is refused.

## Not verified

- A saved game variant has been checked by `variants.*` tests and the library's own, not played through Custom Games from a Studio-made file.

- The game does not read a skull set: neither its `on` list nor its
  dials.
- The game's picker reads `<data>/campaigns/`, not a package's `data`
  items, and it ignores the per-mission fields. **Play from here** sends
  none of the mission's difficulty, skulls or seats to the game.
- Crates are placed at the camera's focus. The viewport has no
  click-to-place for them, and no gizmo for them.
- A Firefight variant made here has not yet been played through the
  lobby.

## Related

- [encounters.md](encounters.md): the other Map home tool with an overlay.
- [firefight.md](../../formats/firefight/firefight.md): the wave set and the kit.
- [campaign-picker.md](../../games/h1-runtime/campaign-picker.md): the campaign manifest.
