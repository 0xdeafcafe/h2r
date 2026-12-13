# Game setup in Studio: skulls, campaigns, game variants, Firefight and Siege

Status: Partly built. Studio edits and saves all four; the game does not yet read a skull set, honour a campaign's per-mission settings or list a campaign saved in a package.
Code: `crates/apps/studio/src/app/game_setup.rs` and `app/game_setup/` (state and edits; `game_variants.rs` is the Game variants page; `MapMode` and the modes' availability), `ui/game_setup.rs` (pages, the Game types & modes window and the map editors), `ui/bar.rs` and `app/commands/menu_bar.rs` (the Content menu), `viewport/game_setup.rs` (overlays), `api/game_setup.rs` (methods). Tests: `app/game_setup.rs`, `app/game_setup/*.rs`, `app/commands/menu_bar.rs`, `api/tests/game_setup_tests.rs`, `crates/formats/content/src/skull_set.rs`, `content/src/campaign_list/tests.rs`.
Switch: none.

Game setup is five editors and one way in. **Content > Game types &
modes...** opens a window that lists every one: the modes made on a map
(Firefight and Siege, then Forge), the shared rules (the game type
scripts) and the variants and lists (game variants, playlists, skulls,
campaigns). Content > Firefight and Content > Siege are always listed.

Three editors are pages of the Game setup document (`Doc::GameSetup`),
which draws over the Engine bench as the game type script does:
**Skulls** (skull sets), **Campaigns** (ordered missions of any game) and
**Game variants** (a game type's settings as a form). Content > Skulls,
Content > Campaigns and Content > Game variants open it on that page.
Two are editors of the Map home, next to Encounters: **Firefight** and
**Siege**. Each one saves to the edit target as content. A skull set and
a campaign are `data` items. A Firefight or Siege setup is a map variant
of the open map. Every control sends one `Action::GameSetup(SetupAction)`,
and the agent API's methods make the same edits through the same
functions.

```
Content menu                       Game types & modes window
+------------------------------+   +----------------------------------+
| Game types & modes           |   | Modes made on a map              |
|   Game types & modes...      |   |  Firefight  [Ready on this map]  |
|   Firefight                  |   |   Open editor   Playtest         |
|   Siege                      |   |  Siege [Needs a multiplayer map] |
|   Forge                      |   |   why + Open a map...            |
| Rules & variants             |   |  Forge                           |
|   Game type scripts          |   | Shared rules: any map            |
|   Game variants  Playlists   |   |  Game type scripts               |
|   Skulls  Campaigns          |   | Variants and lists: any map      |
+------------------------------+   +----------------------------------+

Firefight editor (Map home)          Siege editor (Map home)
+--------------------------------+   +--------------------------------+
| Save  Playtest  Overlay        |   | Save  Playtest  Overlay        |
| saved path / Unsaved changes   |   | Plan from map                  |
| readiness list, problems       |   | readiness list                 |
| [Map | Waves | Rules]          |   | [P1][P2][Final][+ Phase] strip |
|  marks table, crates           |   |  sites, attack, defend, gates: |
|  round, gaps, squad rows       |   |  select / phase / take out     |
|  team, lives, sets, Holdout    |   |                                |
+--------------------------------+   +--------------------------------+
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

### Game types & modes

`app::game_setup::MapMode` names the two modes made on a map. Each needs
a Halo 2 multiplayer map: `App::open_level` reads the open map's header
once (a map Studio made, with no file yet, counts as multiplayer), and
`game_setup::mode_blocker` says why another level cannot take one and
where to open one that can (Content > Scenarios). With such a level, or
none, Content > Firefight and Content > Siege still run: they open the
Game types & modes window pointing at the mode, with that reason and
**Open a map...**. On a multiplayer map they open the editor.

Each editor's head has **Save**, its test (**Test my waves** or **Walk
phases**) and **Overlay**, then where the variant is saved or "Unsaved
changes". The test runs the editor's setup as it is now, unsaved edits
included, and is refused for the reason Save is
(`SetupAction::Playtest`, `App::playtest_map_mode`):

| Test | What runs | What it does not do |
|---|---|---|
| Firefight: **Test my waves** (`App::firefight_playtest`) | The map variant Save would write (marks, crates, `ai_ground` recipe, wave set) becomes Forge's open variant, and the map boots as a Forge session with it (`Request::StartOwnForge`, `--map-variant`), as Forge's own Play does. In the game, Forge's **Test waves** (`forge.waves.test`) builds the AI ground when stale and runs this set ([forge-firefight.md](../../extensions/forge/forge-firefight.md#test-waves)) | Studio does not press Test waves: the player starts it in Forge's Waves screen. A test runs at Normal with no skulls, spends no lives and records no score. Refused while Forge is on or while Forge's open variant has unsaved edits, which the boot would replace |
| Siege: **Walk phases** (`siege::walk`) | The `siege` script on the fake game (`rules::scenario`) over this layout (`forge_doc::siege_layout::scenario`), one round: one attacker stands on each phase's first site in turn, then on the goal. The editor shows whether the attackers won, a row a phase (the flag, each side's spawns the script opened against the starts the layout gives it, gates opened) and the script's lines; an edit marks it out of date | No game launches. It checks the script's reading of the labels, not the map's geometry, reach or balance |

Neither test plays a built-in wave set or layout in place of the author's.

Under the head, a readiness list (`app::game_setup::Check`) marks each
part done, missing (Save waits on it) or worth a look.

### Firefight

| Check | Save waits on it |
|---|---|
| A wave drop | yes |
| A defend point for the home team | no |
| Crates | no, optional |
| The waves' problems against the map | no |
| Saved and up to date | no |

Each problem below the list is a row: a click shows its round on the
Waves page. The editor has three pages:

- **Map** puts a wave drop (`ff_drop`), a defend point (`ff_base`, for
  the team that has fewer) or cover (`ff_cover`) at the camera's focus. It
  uses `Action::PlaceLabelAt`, as the AI ground's place tools do, so a
  mark is a labelled netgame flag that the gizmo moves and undo takes
  back. The marks table lists drops in zone order
  (`forge_doc::waves::zone_order`) with the arrivals their squads ask
  for, defend points with their team, and cover; a row selects the flag.
  **Crates** adds a weapon or ammo crate. A crate is a spawner of one of
  the map's item collections, labelled `ff_weapon` or `ff_ammo`.
- **Waves** is the wave table: the round, its skulls, then its five
  waves, each with the gap before it in seconds and its squads. A squad
  is two rows: class, arrival and drop, then the count per player, the
  most and the weapon tier. A squad with a problem has its number in
  amber. A round has five waves, the fifth the boss (the format's rule),
  so waves are not added or removed. `forge_doc::waves::check` checks
  every edit. A refused edit changes nothing.
- **Rules** sets the home team, the lives, endless play, how much each
  set grows (endless only), the skulls that arrive in sets 2 to 4, and
  **Back to Holdout**. Turning endless off drops the growth and the set's
  skulls, which need it.

A squad's arrival is one of:

| Arrival | Word | How it comes |
|---|---|---|
| Auto (by faction) | `auto` | Covenant by ship, Flood or human by pod |
| On foot | `foot` | placed standing at the drop |
| Faction's ship | `ship` | the ship its faction rides |
| Drop pod | `pod` | a pod |
| Phantom | `phantom` | a Phantom, whatever the faction |
| Pelican | `pelican` | a Pelican, whatever the faction |

A round's allied squads always arrive on foot; the editor counts them and
`firefight.waves` edits them. Which drops a ship or pod can reach is the
kit's to find when it builds; Studio does not preview it.

**Save** writes `map-variants/<map>/firefight.h2mapvariant`. It contains
the marks, the crates, the `ai_ground` recipe (`home`, the classes) and
the wave set. Its base hash is the hash of the map file on disk, so the
lobby lists it for that map. The editor reads the variant back when the
map opens.

### Siege

| Check | Save waits on it |
|---|---|
| A site in every phase before the final stand | yes |
| The final stand's goal flag | yes |
| Attack spawns in every phase | no |
| Defend spawns in every phase | no |
| Gates | no, optional |
| Saved and up to date | no |

**Plan from map** replaces the layout with what the layout recipe of
`siege.layout` lays out over the open map. The phase strip shows a column
per phase, the final stand last, each with its sites (or goal), attack and
defend spawns and gates, a missing part in amber. A click on a column
edits that phase. A last **+ Phase** column, while there are fewer than
`siege::MAX_PHASES`, starts a phase: take a flag as its site and the final
stand moves after it.

A phase lists its sites, attack spawns, defend spawns and gates, a row
each. A row selects the entry in the World, moves it to another phase or
takes it out. Free flags are chips that make a site; **Add a start...**
gives a side another starting location. The final stand picks the goal.
**Selection as a gate** adds the selected crate, machine, scenery or
vehicle, from phase 2 on.

**Save** writes `map-variants/<map>/siege.h2mapvariant`. It holds labels
on the map's own entries (`siege_site`, `siege_goal`, `siege_attack`,
`siege_defend`, `siege_barrier`), each numbered by phase and the goal with
the count of site phases, which marks a one-phase layout as phased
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
- A Firefight round has five waves, the fifth its boss; a gap is at most
  9,000 ticks; growth and set skulls need an endless set of one team and
  three rounds.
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
- A Firefight or Siege variant made here has not yet been played through
  the lobby.
- **Test my waves** has not been run against a live game from this
  editor: the boot is Forge's Play path with this document, and the tests
  stop at the queued request.
- No route launches a Siege game with a Studio layout: a launch takes a
  game variant or, in Forge, a map variant, not both
  (`play::launch::Launch`). **Walk phases** is the check until one does.

## Related

- [encounters.md](encounters.md): the other Map home tool with an overlay.
- [firefight.md](../../formats/firefight/firefight.md): the wave set and the kit.
- [campaign-picker.md](../../games/h1-runtime/campaign-picker.md): the campaign manifest.
