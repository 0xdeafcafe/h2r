# Game setup in Studio: skulls, campaigns, game variants, Firefight and Siege

Status: Partly built. Studio edits and saves all four; the game does not yet read a skull set, honour a campaign's per-mission settings or list a campaign saved in a package.
Code: `crates/apps/studio/src/app/game_setup.rs` and `app/game_setup/` (state and edits; `game_variants.rs` is the Game variants page; `MapMode` and the modes' availability), `app/game_setup/game_content.rs` and `game_type.rs` (Game content and the game type page), `ui/game_setup.rs` (pages, Game content, the lenses and the map editors), `ui/game_script.rs` (the game type page and the script editor), `app/commands/catalogue.rs` (the Content rows and command bar rows), `viewport/game_setup.rs` (overlays), `api/game_setup.rs` (methods). Tests: `app/game_setup.rs`, `app/game_setup/*.rs`, `app/commands/menu_bar.rs`, `api/tests/game_setup_tests.rs`, `crates/formats/content/src/skull_set.rs`, `content/src/campaign_list/tests.rs`.
Switch: none.

**Content > Game content** opens one searchable list of every game type,
rules script, game variant, Forge map variant and film. A row shows its
source, settings, checks and usage, and its actions: **Edit script**,
**Edit variants**, **Map setup**, **Playtest**, or **Open** for a map
variant or film. The editing actions open the row's game type page, where
the script, the variants and the map setup are three lenses that each
save on their own. The rest of **Content > Game content** opens game
variants, playlists, skulls and campaigns; the command bar's **Rules
script editor**, **Firefight** and **Siege** rows open the current script
and the map editors, or Game content on the mode when the map cannot take
one. **Content > Forge** edits the objects placed on a map.

Every Game content entry is a tab of its own, drawn over the Engine bench as
the game type script is ([frame.md](frame.md#pages-and-focus)): **Game
content** (`Doc::GameContent`, key `game-content`), the game type page
(`Doc::Rules`, key `game-type:<game type>`), **Skulls** (skull sets,
`Doc::Skulls`), **Campaigns** (ordered missions of any game,
`Doc::Campaigns`) and **Playlists**. Content > Game variants opens Game
content showing its variants (`game-content:variant`); the **Game
variants** form (`Doc::GameVariants`, key `game-variants`) is the
Variants lens's, and opens on its own for a variant with no script.

A tab that holds unsaved edits asks Cancel, Discard or Save and close in the
pending-edits list before it closes. **Firefight** and **Siege** are
editors of the Map home, next to Encounters. Each one saves to the edit target as content.

A skull set and a campaign are `data` items. A Firefight or Siege setup is a map variant
of the open map. Every control sends one `Action::GameSetup(SetupAction)`,
and the agent API's methods make the same edits through the same
functions.

```
Game content                                     Game type page: Firefight
+------------------------------------------+     +--------------------------------+
| Search  [All|Game types|Scripts|...]     |     | [Script | Variants | Map setup] |
| Firefight   built-in  12 settings  ok    |     |  Script: the rules editor      |
| Slayer Pro  saved     uses: 2 playlists  |     |  Variants: this type's saved   |
| Ascension   Forge map variant            |     |   variants, form, Save         |
| Lockout 2   film                         |     |  Map setup: Firefight / Siege  |
|------------------------------------------|     |  each lens: own Save, own dirty|
| source, settings, checks, usage          |     +--------------------------------+
| Edit script  Edit variants  Map setup    |
| Playtest                                 |
+------------------------------------------+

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
index 15 (`content::skull_set::KEYS`).

A card paints the skull in its
tier's colour, gold or silver. The cards share the pane's width (at
least 150 points each, no empty strip after the last column), and a
name takes two lines before it is cut.

Single-click selects a card, which keeps an accent outline whether it is
on or off: it is the one the inspector changes. Double-click turns it on
or off.

The inspector shows the selected skull:
its switch, what it does, its tier, whether a multiplayer game may name it
(`live_proto::skulls::MULTIPLAYER`) and the level that stocks it. For our
skulls it also shows the effect's dials as value bars. A dial's default is
the effect's constant (`game_core::skulls_custom`).

Edit > Undo and Redo, and Cmd+Z, while the page is in front take the
set's own history (`SkullsPage::steps`): a switch is a step, the letters of
the name or one dial moved in one go one step. With the history spent they
reach an editor behind the page, name it and bring it forward
([studio-flow.md](studio-flow.md#undo-and-unsaved-changes)).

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

#### Where a set or a campaign saves

The Skulls and Campaigns pages show under **Save** the file it writes and
the package (`App::skulls_destination`, `App::campaign_destination`).
Save overwrites only the set or campaign opened from, or last saved to,
that file in that package. Two names can give one skull set file
(`Winter Storm` and `Winter-Storm`), and a new campaign can reuse a saved
one's key. When the file holds a different one, **Save** is off and the
page offers **Save as** a copy under a free name (`Winter-Storm 2`, key
`tour_2`) or **Replace** naming the one it overwrites (`SaveAs`).
`skulls.save` and `campaign.save` refuse with that name, unless
`replace` makes the page's choice: `true` is Replace, `false` the copy.

Each page's left pane heads its form with **Skull set** or **Campaign**
and, while it has unsaved edits, **Unsaved changes** beside the heading;
**New** and **Save** keep a row of their own. Every field keeps its
label (Name, Key) above it at any width. With nothing saved, **Saved
sets** and **Saved campaigns** carry a one-line note rather than a
prompt of their own.

New and a saved row never drop a changed set or campaign: each waits on
**Save**, **Discard** or **Cancel** (`Replace`, `skulls.pending`,
`campaign.pending`). Cancel keeps the draft and its selection. While
Save cannot work (a campaign with no mission, or no package to save in:
`App::setup_save_refusal`, the page's own reason), the question says why
and offers no Save: its first choice goes back to the page with the draft
kept (**Return to add a mission**, else **Keep editing**), beside
**Discard**. Clicking the row that is open does nothing.

### Game variants

A game variant is a `.h2variant` file: a game type's settings (score to
win, time limit, respawn, weapons, teams and the rest) over the engine's
built-in script. The page is the library's `variants::VariantEditor` over the
setting definitions of the open disc's `mainmenu` map (the built-in model
without a disc, where each setting is a number rather than a menu of the
values the game offers).

| Area | Holds |
|---|---|
| List | three groups of rows, each with its game type's glyph: **New**, a row per game type and a few words of how it plays; **Built-in**, **Start from a built-in variant...**, a searchable dialog over the disc's own variants, which opens a copy to edit; **Saved**, the `game-variants` folder |
| Form | the name and what the variant is (`Slayer · rules script`, with **Open script** to show a built-in script in the Game types editor), then the settings of the game type by page (`Schema::pages_for`): a switch for a setting whose two values are Off and On (No and Yes, Disabled and Enabled), a menu of the values the game offers for the rest, a number field without the disc |
| Inspector | **Save**, Undo, Redo, Revert, Close; what the game would reject; **Use it**: **Save and launch in the open level**, and **Give to entry** for the entry picked in a dialog of the open playlist file's entries (**Pick an entry...**, disabled with its reason while no playlist file is open) |

With no variant open the form is the page's one prompt, with **New
Slayer variant** (`ui::game_setup::NEW_VARIANT`; on the game type page's
Variants lens it points at the list's own **New**); the inspector is
away and the form takes its rail (`ui::game_setup::variant_open`), and an
empty **Saved** group is a one-line note. How the settings were read (no
disc, no `default.xbe`) is an amber line under **Built-in**, the choice it
bears on (`editor_core::variant_sources::NO_DISC`).

A number field keeps what is typed, one draft per setting
(`VariantsPage::drafts`), and commits it on Enter, Tab or a click
elsewhere; Escape puts back the value and drops the draft. Beside the
field it says the values the setting holds (`0 or 1`, `0 to 255`, from
the record's field, `game_variants::setting_bounds`). Save, **Save and
launch** and **Give to entry** commit every draft first
(`App::variants_flush`). Text that is not a whole number, or a number
outside those values, stays at its own field with why, and blocks them
until corrected: editing another setting never drops it. **Revert** is
on while a draft is held.

Without the disc's definitions, settings no source names (the built-in
model's `Setting <n>`) sit under **Advanced > Unidentified settings**,
folded, with a note that a name needs the disc's definitions.

Every discard of a changed variant (Close page's **Discard and close**,
the exit's **Discard**, the Pending edits list) runs
`App::variants_discard`: the drafts, a waiting question and the edits go
together, so a discarded variant is clean and no exit asks about it.

The picked entry is held by its identity, not its row: each playlist
entry has a key of its own (`EditRecord::key`), kept through moves, edits,
undo and save, and new for an added or copied entry. **Give to entry**
gives the variant to that entry wherever moves have put it
(`App::variants_target`). The picker names the playlist, row, map and the
variant the entry carries, and the file. Another file open, or the entry
removed (its playlist cleared or remade), needs a fresh pick.

The variant's Undo and Redo are Edit > Undo and Redo, and Cmd+Z, while
its form is in front (the tab or the Variants lens); with no step they are
off, never a step of a document behind ([native-menu.md](native-menu.md#frame-protocol)).

A new variant nobody has changed is clean: the tab, **Unsaved changes** and **Revert** show an edit only after one (`VariantEditor::has_changes`). The two dialogs are `variants.picker` (`which` builtin or entry), the entry pick is `variants.target`.

**Save** writes `<data root>/game-variants/<name>.h2variant`, which Custom
Games lists, Launch takes as `variant`, and a playlist entry takes as its
record. It refuses a name that is empty and a setting the game's clean-up
rejects. A new variant of a type carries that engine's built-in script; a
script's options are edited in the Game type script editor, not here.

The inspector shows where Save writes (`App::variants_destination`).
The file name comes from the variant's name, so two names can share one
(`A:B` and `A?B` both give `A_B.h2variant`). When that file exists and is
not the open one, the inspector warns, wrapped, one file a line
(`Destination::copy_words`): the file kept, then what **Save a copy**
writes. The Save button reads **Save a copy** then, and it (and **Save
and launch**, which saves first) writes a copy under a free name instead
(`Slayer Pro 2`, renaming the variant to match). A name at the 31-unit
limit is shortened on a character boundary to leave the number room, and
a copy name the record refuses writes nothing; the open variant is then
the copy, so the next Save rewrites it. **Replace <file>...** is the
only way to overwrite the other file (`SaveAs::Replace`), and it asks
first, naming the exact path.

New, Open, a built-in, a saved row, another game type or Close never
drops a changed variant. Each asks **Save**, **Discard** or **Cancel**
first (`VariantsPage::pending`, `variants_apply`); a save that fails
keeps the changed variant open. Closing the Game content tab only hides
it, so the draft stays.

### Campaigns

A campaign lists its missions in play order. Each mission is a level of
Halo 1, 2 or 3 that `levels.list` finds (`App::campaign_levels`). **Add
mission...** picks one, grouped by game. Drag a row to reorder.

With no mission the centre is the page's one prompt: pick a level under
**Add mission**, or, with no campaign level installed, **Open a disc or
scenario...**; the inspector is away and the centre takes its rail until
there is a mission to select (`Studio::game_setup_windows`).

The inspector sets the mission's difficulty, co-op seats, skulls, starting
location and end trigger volume. **Open level** opens the mission's
level; once it is open the button is **Start level with defaults**, which
asks for the editor's own game on it (`App::campaign_play`). Neither sends
the mission's settings, and the tooltip says so
(`campaign::MISSION_SETTINGS_NOT_SENT`).

**Remove** keeps the whole mission: **Undo Remove** and `campaign.edit`'s
`undo_remove` put it back in its place with its settings and the
selection it had (`CampaignEditor::removed`). Edit > Undo and Redo while
the page is in front take the campaign's own history
(`CampaignEditor::steps`): every change is a step, the letters typed
into one field one step, a Remove among them. A
new campaign nobody has touched is clean: no unsaved mark, nothing to ask
on close.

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

### Game content

**Content > Game content** (`SetupAction::Hub`) shows the list in its own
tab (`Doc::GameContent`, titled Game content, with no Save and no dirty
mark of its own; `App::game_content_rows`, cached until a save or a films
rescan).

| Row | From | Actions |
|---|---|---|
| Game type | a retail type's script (`Mode::catalogue`) | Edit script, Edit variants, Map setup (Firefight, Siege), Playtest |
| Script | a built-in, an example or a package's `rules` item, compiled for its prefix | Edit script, Edit variants |
| Game variant | the `game-variants` folder, under its game type (scriptless for a retail type) | Edit variants (opens that file), Playtest |
| Map variant | Forge's packaged and saved map variants | Open (in Forge) |
| Film | the films folder | Open (in the player) |
| Clip | a film's saved range (`films.clips`) | Open (in the player, at its in) |

Search matches every column; the kind filter narrows to one kind. The
detail pane shows source, settings, checks and usage (playlist entries,
the open variant), and each action greyed with its reason
(`App::game_content_refusal`). The detail follows the rows shown
(`App::game_content_selected`): a selected row the search or the kind
hides has no detail and no actions until it shows again. The detail says
why once (`App::game_content_pick_hidden`): the kind shown leaves it out
(naming its kind), or the search does; with no result at all it says
nothing, and the list's one line, "Nothing matches “...”", carries
**Clear search**. While searching, the count under the search and each
kind's count read "n of all" (`App::game_content_matches`). With the kind
narrowed to game variants, **New game variant...** heads the list, empty
or not, and opens the Game variants page with its New rows.

### Game type page

**Edit script**, **Edit variants** and **Map setup** open one game type
(`App::game_type_open`) in the rules editor's document (`Doc::Rules`),
seen through three lenses:

| Lens | Shows | Save writes |
|---|---|---|
| Script | the rules script editor | the script, to the edit target |
| Variants | the variants that play this type, and the form | the variant, to `game-variants` |
| Map setup | the open map's Firefight or Siege editor | the map variant of the open map |

Each lens has its own dirty mark and its own Save (`App::game_type_save`).
There is no save of all three.

A built-in or example script opens clean:
it is dirty only once edited, so closing or quitting over an untouched one
asks nothing. Until it is saved its Save reads **Save a copy** and writes
it into the edit target (`RulesEditor::is_starter`). Opening another game type, or a new or
opened script (New, Open, a starter), over a changed script asks
**Save**, **Discard** or **Cancel** first (`App::rules_replace`,
`RulesEditor::replacing`); the changed script comes forward to ask,
reopened when its tab was closed, and stays open until the next one
loads; a failed save keeps it. The request waits whole
(`game_type::Held`): its lens and the variant file **Edit variants**
named open only once the script is replaced, and Cancel puts back the
page and lens it came from.

The open variant stays open when the page switches game type. The
Variants lens of a type it does not play shows no form, Save or Use it
for it: it names the variant and its type, keeps its edits, and offers
**Back to** its type (`App::variants_elsewhere`,
`SetupAction::OpenGameType`) or the lens's own New. `game_type.save`
refuses the lens then, with the same words.

The Script lens's header shows where Save writes (`App::rules_save_place`):
the opened file when it is in the edit target, else **Opened from** the
file read and **Save copy to** `rules/<name>` in the target.

### Game types & modes

Firefight uses the director in `content/modes/rules/firefight.rules`.
The editable starter includes the default wave set's tables in place
of its module import (`firefight::script::editable_source`). The built-in
launch uses the wave-set record so the game can supply the AI host.

Firefight and Siege have extra placement tools (`app::game_setup::MapMode`).
Their Game content rows have **Map setup**, where you can edit and test
placements on an open multiplayer map. **Open multiplayer map** opens the
scenario picker. You can edit the script with no map open.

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

The `game_content.*`, `game_type.*`, `skulls.*`, `campaign.*`, `variants.*`, `firefight.*` and `siege.*` methods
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
  items, and it ignores the per-mission fields. **Start level with
  defaults** sends none of the mission's difficulty, skulls or seats to
  the game.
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
