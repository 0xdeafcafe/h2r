# Game setup in Studio: skulls, campaigns, game types and presets, Firefight and Siege

Status: Built, tests only for what the game does with a saved skull set and campaign. Studio edits and saves all four; the game plays a package's skull set ([skulls.md](../../extensions/game/skulls.md#skull-sets)) and lists and plays its campaign ([game-campaigns.md](game-campaigns.md#what-a-missions-settings-do)). "Not verified" lists what only a run shows.
Code: `crates/apps/studio/src/app/game_setup.rs` and `app/game_setup/` (state and edits; `MapMode` and the modes' availability), `app/game_setup/game_content.rs`, `game_type.rs` and `presets.rs` (Game content, the game type page and its Presets lens), `ui/screens/game_content/` (Game content), `ui/game_presets.rs` (the Presets lens), `ui/screens/setup/` (Skulls, Campaigns), `ui/screens/world/mode/` (what Firefight and Siege ask of a level), `ui/screens/game_type/` (the game type screen; `map.rs` is its Map setup), `app/commands/catalogue.rs` (the Content rows and command pane rows), `viewport/game_setup.rs` (overlays), `api/game_setup.rs` (methods). Tests: `app/game_setup.rs`, `app/game_setup/*.rs`, `app/commands/menu_bar.rs`, `api/tests/game_setup_tests.rs`, `headless/game_type_shots.rs`, `crates/formats/content/src/skull_set.rs`, `content/src/campaign_list/tests.rs`.
Switch: none.

A game type is one `.rules` file: its rules and its presets, `preset`
blocks of named values ([rules-presets.md](../../formats/rules/rules-presets.md)).
**Game > Game types > Game types** lists every game type, a row per file. A row
opens its game type page, whose lenses are **Rules** (the script),
**Presets** (the file's presets, each a form) and, for Firefight and
Siege, **Map setup** (the open map's layout). Rules and Presets are one file and
save together; Map setup saves the map's own variant. A `.h2variant` file
is an export of a preset (for a playlist or Live) and an import from
Halo 2, not something Studio keeps on its own.

The rest of **Game > Game types** opens skulls and campaigns; its **Rules script**,
**Firefight** and **Siege** rows open the current script and the map
editors, or Game content on the mode when the map cannot take one. **Level > Forge**
edits the objects placed on a map. Playlists are a Live admin's: **Game → Game types → Playlists** and **Playlists** in
**Tools > Live account** show to an admin account only
([editor-play.md](editor-play.md)).

Every Game content entry is a tab of its own, drawn over the Engine bench as
the game type script is ([frame.md](frame.md#pages-and-focus)): **Game
content** (`Doc::GameContent`, key `game-content`, or
`game-content:<origin>` with its filter set), the game type page
(`Doc::Rules`, key `game-type:<game type>`), **Skulls** (skull sets,
`Doc::Skulls`) and **Campaigns** (ordered missions of any game,
`Doc::Campaigns`).

A tab that holds unsaved edits asks Cancel, Discard or Save and close in the
pending-edits list before it closes. **Firefight** and **Siege** are
editors of the Map home, next to Encounters. Each one saves to the edit target as content.

A skull set and a campaign are `data` items. A Firefight or Siege setup is a map variant
of the open map. Every control sends one `Action::GameSetup(SetupAction)`,
and the agent API's methods make the same edits through the same
functions.

```
Game content
+----------------------+---------------------------------------------+-----------------------+
| Game types           | New | Open Play Map | File Refresh  [find ]  | Properties            |
| All               33 | v rules-example                           2 | Slayer                |
| v Yours            2 |  [ Broken rush    ] [ Team Rush           ] | A point for each kill.|
|    Team Rush   rules |  [ Does not build ] [ Teams race to the.. ] | [ Open ]   [ Play ]   |
| v Built in        28 | v Built in                               28 | v Game type           |
|    Assault           |  [ Assault        ] [ Bounce Hunt         ] |   Based on   Slayer   |
|    Bumper Cars       |  [ Carry the bomb ] [ A point for each .. ] | v Presets           7 |
| > Examples         3 |  [ Bumper Cars    ] [ Capture the Flag    ] |   Duel                |
+----------------------+---------------------------------------------+-----------------------+

Game type page: Slayer, Presets lens
+-------------------------------------------------------------------------------+
|                                               [Rules|Presets|Map setup]       |
| Presets 8 ─────────── │ SWAT [All 32|Changed 11] [▶ Playtest] [Export…] [⋯]   |
| ▌SWAT      11 changed │ Shields: None · Starting weapon: Battle Rifle ·      |
|  Duel       5 changed │ Motion sensor off · Score to win: 50 · Time limit…   |
|                       │ Name          [SWAT              ]                    |
| [+ New preset]        │ About         [No shields, no motion sensor…     ]    |
| [Start from…]         │ ⓘ Built-in settings: a disc gives… [Open disc or map…]|
|                       │ ⌄ Match options 5                                      |
|                       │▌Score to win  [50] ················ ↺ Game type: 25  |
|                       │ Time limit (seconds) [480]  8 minutes                  |
|                       │ Lives per round      [0]    Unlimited                  |
+-------------------------------------------------------------------------------+

Firefight (a pane of the World)      Siege (a pane of the World)
+--------------------------------+   +--------------------------------+
| [Save]       [Test my waves]   |   | [Save]       [Walk phases]     |
| where it is saved              |   | where it is saved              |
| Show  [x] Marks in the picture |   | Show  [x] Marks in the picture |
| v What it needs       4 of 5   |   | v What it needs       5 of 6   |
| v Places                       |   | v Phases                       |
| v Crates                       |   | v Phase 1: sites, starts, gates|
| v Waves: a round, its squads   |   | v The last walk                |
| v The whole set: lives, skulls |   |                                |
+--------------------------------+   +--------------------------------+
```

## How it works

### Skulls

The page shows a card for each skull, in the engine's order. The fifteen
retail skulls come from `game_core::skulls::ABOUT`. Our six follow from
index 15 (`content::skull_set::KEYS`).

```
+------------------+--------------------------------------------+----------------------+
| Skull sets       | New                                        | Properties           |
|  Floaty        2 | Halo 2's skulls                            | v Skull set  2 skulls|
|  Winter Storm  1 | [ Anger      [x] ] [ Assassins       [ ] ] |   Name  [Floaty    ] |
|                  | [ Black Eye  [ ] ] [ Blind           [ ] ] |   Saves to  skulls/..|
|                  | This game's skulls                         | v Low gravity        |
|                  | [ Low gravity [x]] [ Fall damage     [ ] ] |   In the set  [x] On |
|                  |                                            | v Effect             |
|                  |                                            |   Gravity  [0.30 x]= |
+------------------+--------------------------------------------+----------------------+
```

A card has the skull's name, what it does, and at its right the box that
says whether the set has it (`Card::member`). A press on the box turns the
skull on or off; a press on the rest of the card picks it, and a double
press does what the box does. The cards share the width of the page.

**Properties** has the set (its name and where it saves) and the skull
picked: its box, what it does, its tier, whether a multiplayer game may
name it (`live_proto::skulls::MULTIPLAYER`) and the level that stocks it.
Our skulls have the effect's dials too, each a number that is dragged or
typed, with the mark that says it was moved and puts it back. A dial's
default is the effect's constant (`game_core::skulls_custom`).

Edit > Undo and Redo, and Cmd+Z, while the page is in front take the
set's own history (`SkullsPage::steps`): a switch is a step, the letters of
the name or one dial moved in one go one step. With the history spent they
reach an editor behind the page, name it and bring it forward
([studio-flow.md](studio-flow.md#shared-patterns)).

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

A player picks one in the game on the Skulls page
([skulls.md](../../extensions/game/skulls.md#skull-sets)). The dials act
in a campaign on one console; co-op keeps the defaults.

#### Where a set or a campaign saves

Each page's **Properties** says under the name which file Save writes and
in which package (`App::skulls_destination`, `App::campaign_destination`),
and the status bar says it too. Why Save can't work is said there in words
(`ui::screens::setup::saves`).
With no edit target Save goes to Unsorted (`scratch`), as every other Save
does (`App::save_package`), and the place names Unsorted.

A page's saved list and where Save writes are read again after a write
(`GameSetup::written`) and when the edit target changes.

Save overwrites only the set or campaign opened from, or last saved to,
that file in that package. Two names can give one skull set file
(`Winter Storm` and `Winter-Storm`), and a new campaign can reuse a saved
one's key. When the file holds a different one, Save refuses and
**Properties** offers **Save as** a copy under a free name (`Winter-Storm 2`, key
`tour_2`) or **Replace** naming the one it overwrites (`SaveAs`).
`skulls.save` and `campaign.save` refuse with that name, unless
`replace` makes the page's choice: `true` is Replace, `false` the copy.

Each page's left pane lists the saved ones, with how many skulls or
missions each has; a press opens one. **New** is in the page's bar, and
Save is the window's own (Cmd+S).

New and a saved row never drop a changed set or campaign: each waits on
**Save**, **Discard** or **Cancel** (`Replace`, `skulls.pending`,
`campaign.pending`). Cancel keeps the draft and its selection. While
Save cannot work (a campaign with no mission: `App::setup_save_refusal`,
the page's own reason), the question says why and offers no Save: its
first choice goes back to the page with the draft kept (**Add a
mission**, else **Go back to it**), beside **Discard**.

With no package chosen yet, the question's Save asks which, as every Save does
(`App::hold_target_save`): the question steps aside for the picker and
runs once a package is picked, or comes back on Cancel. Clicking the
row that is open does nothing.

### Campaigns

The Campaigns page is described in [game-campaigns.md](game-campaigns.md):
the missions, the level states, Add mission and the mission inspector.

### Game content

**Game > Game types > Game types** (`SetupAction::Hub`) shows every game
type there is (`Doc::GameContent`, titled Game content, drawn by
`ui/screens/game_content/`). The page has no Save and no dirty mark of its
own. Its rows are `App::game_content_rows`, kept until a save or **Read them
again**. A row is one `.rules` file:

| Origin | From |
|---|---|
| Built in | the engine's game types and Firefight, Siege and the other built-in scripts (`Mode::catalogue` starters). A built-in preset the catalogue lists as a game of its own (Duel, one of Slayer's) is no row: its file's row lists it |
| Example | the example scripts |
| Package | a package's `rules` item whose source is a `.rules` file (a wave set and a `.h2variant` are not game types) |

| Part | What it has |
|---|---|
| Game types (left) | A tree: All, then Yours, Built in and Examples with their counts, and the game types under each. A press on a place shows its cards alone, a press on a game type picks it, a double click opens it |
| The document | A card for each: the icon of its type, its name and what it is. The cards stand in folding groups, each package by name first, then Built in and Examples. One that does not build says why in place of what it is |
| Properties (right) | The picked one: what it is, why it does not build, Open and Play, the type it is based on, where it is from, its presets (a press opens that one) and the entries of the open playlists that play it |
| The bar | New, Open, Play, Map setup, Show the file, Read them again, and the search |
| Status bar | How many there are, and how many do not build: a press picks the first |

What a game type is comes from its script's `about` line, else from its type
(`says` in `app/game_setup/game_content.rs`), so none is without words.

The search keeps the rows with every word in the title, the source or a
preset's name. A search that finds nothing offers **Clear the search**, or
**Show them** when game types from elsewhere match; **Yours** with none
offers **New game type**. New is the game type page's own dialog, and the
new script opens there.

A double click or Return opens a card on Rules. **Play** runs a map mode's
own test, else launches on the open level, and while it cannot it is off with
the reason (`App::game_content_refusal`). **Map setup** is for Firefight and
Siege, **Show the file** for a package's own. Opening another game type over
a changed script asks first.

### Game type page

A row opens one game type (`App::game_type_open`) in the rules editor's
document (`Doc::Rules`), seen through its lenses. The page shows all
three on every view, so the switch never moves (`LENSES` in `ui/screens/game_type/mod.rs`);
only Firefight and Siege have a map setup (`game_type.status`'s
`map_mode`), and any other game type's **Map setup** says it needs nothing,
with **Open Forge**, where the map's own spawns are set, or **Open a level**
while none is open. A map setup with no multiplayer map open says what to
open, with **Open a level**. With one open, **Show on the map** goes to the
World with the same pane beside the picture (`ui/screens/game_type/map.rs`):

| Lens | Shows | Save writes |
|---|---|---|
| Rules | the script, its options, scenarios and the running game ([Game types](design/game-types.md)) | the file, rules and presets, to the edit target |
| Presets | the file's presets and the selected one's form | the same file |
| Map setup | the open map's Firefight or Siege editor | the map variant of the open map |

Rules and Presets are one file: one dirty mark (Presets adds the numbers
typed and not yet entered) and one Save (`App::game_type_save`), which
commits those numbers first (`App::presets_flush`). Map setup has its own.

A built-in or example script opens clean:
it is dirty only once edited, so closing or quitting over an untouched one
asks nothing. Its first Save writes it into the edit target
(`RulesEditor::is_starter`). Opening another game type, or a new or
opened script (New, Open, a starter), over a changed script asks
**Save**, **Discard** or **Cancel** first (`App::rules_replace`,
`RulesEditor::replacing`); the changed script comes forward to ask,
reopened when its tab was closed, and stays open until the next one
loads; a failed save keeps it. The request waits whole
(`game_type::Held`): its lens opens only once the script is replaced, and
Cancel puts back the page and lens it came from.

The lens switch stands at the right of the screen's bar, and Save is the
window's own. The status bar says where Save writes
(`App::rules_save_place`): **Saves to <file> in <package>** for the opened
file when it is in the edit target, else **Saves a copy to rules/<name> in
<package>**; with no edit target the package is Unsorted (`scratch`). The
package is named as the bar names it (`patch_store::package_label`).

A game type opened from text (`rules.open` with `source`) is named by its
`rules "Name"` line until it has a file (`RulesEditor::display_name`):
its tab reads that name, and its first Save writes `<name>.rules`
(`RulesEditor::save_name`).

### Presets lens

The source is the one truth: the lens reads the presets from the script's
text each time it changes (`presets::parse`), and every change it makes
is written back into that text (`Preset` → `rules::preset::render` →
`rules::preset::splice`), so the Rules lens shows it at once.

| Area | Holds |
|---|---|
| List | a section head **Presets** with the count, then a row each in source order, its name and how many values it changes faint at its right (**11 changed**, counted as **Changed** counts the form's rows: `ui::game_presets::shown_values`; then the values only the Rules lens shows, **11 changed +2**, or **Rules sets 2** for a preset of only those, **No changes** only for one that sets nothing; its about and those values as its tooltip), the shown one selected; **New preset** (a free name, nothing set; off at 32 presets) and **Start from…** under them. A hairline parts it from the form |
| Form | the preset's name, **All** and **Changed** with their counts, **Playtest**, **Export…** and **⋯** (**Duplicate**, **Delete...**, which asks Cancel or Delete); under them what the preset changes, wrapped and never cut (`presets::preset_summary`: **First to 50 · Time limit: 8 minutes · Shields: Overshields · Motion sensor off**, each value named by what it is, so a **None** says what is none); **Name** (Enter renames, at most 280 points) and **About** (at most 560, two lines tall with its words wrapped; Enter commits it, as one line); with no disc one blue line, **Built-in settings: a disc gives the game's own names and ranges**, with **Open disc or map…** beside it; the record's settings in the variant's sections (`Schema::pages_for`), each a fold that opens when it holds a value the preset sets; then **Script options** |

**Changed** shows only the values the preset sets, every section holding
one open, and counts what it shows (`game_presets::shown_values`): a
value set by a line no source names is in neither count, and Changed
says how many such lines there are and that Rules shows them.

A preset that sets nothing shown says so there with **Show all values**. A
number's meaning follows the text as it is typed (600 reads **10
minutes** before Enter). **Start from…** is a menu: **The game type's own values** (New
preset), **A copy of** each preset (`Duplicate` of it), and **A .h2variant
file…** (Import).

Every row of the form stands on one label column, as wide as its widest
label needs and at most 45 % of the form (`controls::section_column`). A
value the preset sets has a 3 pt accent bar left of its label and its
label bright. The values stand on one column, at most 280 points
(`Columns`), and after it, in a column of their own, a value the preset
changes has **↺**, which puts back the game type's own value (the one the
script makes with no preset, `App::preset_defaults`) and so takes the
line out of the preset, and that value faint (**Game type: 25**). A value
the preset leaves has a dim label: it is the game type's own.

A faint dotted leader runs from a short control (a switch, a number) to
**↺**, so the two read as one row.

The form is a `variants::VariantEditor` over the record the preset makes
(`variants::game_type::record_for_preset`, opened with
`VariantEditor::open_record`); a change reads the record back into the
preset's lines (`game_type::preset_of`), refusing a change the preset
cannot hold.

Each setting gets the control its values call for (`game_presets::control_of`):

| Setting | Control | Read from |
|---|---|---|
| two values, off and on | switch | the disc's choices; else `rules::settings::TABLE`'s `Bool`, or bounds `0..=1` |
| named values (shields, vehicle sets, respawn modifier) | menu of the names, at most 280 points | the disc's choices; else the table's `Choice` names, a value it does not name shown as `N (unnamed)` |
| more than 10 named values (the weapons) | a field that opens a picker: a search, **General** (Map Default, None, Random) then the rest **A to Z**, the value held marked; Escape closes it with nothing picked (`game_presets::pick_dialog`) | as above |
| rounds | menu: **1 round**, **2 rounds**, **4 rounds**, **6 rounds**, **First to 2**, **First to 3**, **First to 4** (`presets::ROUNDS`, from the round resolution: [notes/2026-11-27-next-round.md](../../formats/rules/notes/2026-11-27-next-round.md)) | the disc's choices; else this |
| a real number | number field, 96 points, the unit in its label (**Time limit (seconds)**), and faint beside it what the value means (`presets::number_meaning`): **No limit** for a score or time limit of 0, **Unlimited** lives at 0, **Off** for another setting whose 0 is none (a hill that never moves), a time of a minute or more in words (**8 minutes**) | the rest |

A number field keeps what is typed, one draft per setting
(`PresetsPage::drafts`), and commits it on Enter, Tab or a click
elsewhere; Escape puts back the value. It shows no range until it
refuses a value: text outside what the setting holds
(`presets::setting_bounds`) stays at its field, why under it in red, and
blocks Save, Export and Playtest until corrected.

Without the disc's definitions the sections are the built-in model's
(`variants::schema::FALLBACK_SECTIONS`, one per setting:
`fallback_section`), and the settings note says how they were read
(`editor_core::variant_sources::NO_DISC`). A setting no source names
(`Setting <n>`, `presets::unidentified`) has no row: the form leaves its
value as the preset has it, and the Rules lens shows a line that sets one.

Each change is one step of the lens's own history (`PresetsPage::steps`):
Edit > Undo and Redo, and Cmd+Z, while the lens is in front put back the
script's text before it. Typing in the Rules lens ends that history, so
an Undo there is the text's own.

**Playtest** writes the preset as a `.h2variant` to Studio's cache
(`<temp>/h2studio-presets/`) and starts it in Launch on the open level.
**Export** writes the same file where the user picks, the script's
source with it (`game_type::from_preset`). **Import** makes a preset of
this file from a `.h2variant`: the values that differ from the defaults,
under its name or a free one (`game_type::import`); a variant of another
game type is refused.

A source that does not build shows its first error before anything else
(`game_presets::script_error`): a red band, **Line 6: expected `}`, found
the end of the file**, with **Go to line 6**, which puts the Rules lens's
cursor on the error (`RulesEditor::jump`) and shows that lens; under it
the script's lines up to the error's, numbered, in the code font at 15 points
(`EXCERPT_SIZE`), a caret under its column. All of it stands in one
column at most 1200 points wide (`ERROR_W`), so **Go to line** sits
beside the message; a line longer than the well scrolls sideways in it
(`theme::code_pane`), with the caret brought to the middle of the well when it opens,
when the error moves and when the width changes. The lens changes nothing until it builds. A file with
no presets leaves the list quiet (**None yet**) and asks once, in the
form's place: **No presets yet** with **New preset** and **Start from…**.

### Game types & modes

Firefight uses the director in `content/modes/rules/firefight.rules`.
The editable starter includes the default wave set's tables in place
of its module import (`firefight::script::editable_source`). The built-in
launch uses the wave-set record so the game can supply the AI host.

Firefight and Siege have extra placement tools (`app::game_setup::MapMode`).
Their Game content rows have **Map setup**, where you can edit and test
placements on an open multiplayer map. **Open multiplayer map** opens the
scenario picker. You can edit the script with no map open.

Each pane's head has **Save**, its test (**Test my waves** or **Walk
phases**), where the variant is saved, or that it changed since, and
**Marks in the picture**. The test runs the editor's setup as it is now, unsaved edits
included, and is refused for the reason Save is
(`SetupAction::Playtest`, `App::playtest_map_mode`):

| Test | What runs | What it does not do |
|---|---|---|
| Firefight: **Test my waves** (`App::firefight_playtest`) | The map variant Save would write (marks, crates, `ai_ground` recipe, wave set) becomes Forge's open variant, and the map boots as a Forge session with it (`Request::StartOwnForge`, `--map-variant`), as Forge's own Play does. In the game, Forge's **Test waves** (`forge.waves.test`) builds the AI ground when stale and runs this set ([forge-firefight.md](../../extensions/forge/forge-firefight.md#test-waves)) | Studio does not press Test waves: the player starts it in Forge's Waves screen. A test runs at Normal with no skulls, spends no lives and records no score. Refused while Forge is on or while Forge's open variant has unsaved edits, which the boot would replace |
| Siege: **Walk phases** (`siege::walk`) | The `siege` script on the fake game (`rules::scenario`) over this layout (`forge_doc::siege_layout::scenario`), one round: one attacker stands on each phase's first site in turn, then on the goal. The editor shows whether the attackers won, a row a phase (the flag, each side's spawns the script opened against the starts the layout gives it, gates opened) and the script's lines; an edit marks it out of date | No game launches. It checks the script's reading of the labels, not the map's geometry, reach or balance |

Neither test plays a built-in wave set or layout in place of the author's.

Under the head, **What it needs** (`app::game_setup::Check`) marks each
part done, missing (Save waits on it) or worth a look.

### Firefight

| Check | Save waits on it |
|---|---|
| A wave drop | yes |
| A defend point for the home team | no |
| Crates | no, optional |
| The waves' problems against the map | no |
| Saved and up to date | no |

A problem of a round's waves is said under **Waves**, at the round it is
of. The pane has four bands:

- **Places** puts a wave drop (`ff_drop`), a defend point (`ff_base`, for
  the team that has fewer) or cover (`ff_cover`) at the camera's focus. It
  uses `Action::PlaceLabelAt`, as the AI ground's place tools do, so a
  mark is a labelled netgame flag that the gizmo moves and undo takes
  back. The list has the drops in zone order
  (`forge_doc::waves::zone_order`) with the arrivals their squads ask
  for, defend points with their team, and cover; a row selects the flag.
- **Crates** adds a weapon or ammo crate. A crate is a spawner of one of
  the map's item collections, labelled `ff_weapon` or `ff_ammo`.
- **Waves** is a round at a time: its skulls, then its five waves, each
  with the wait before it in seconds and its squads. The picked squad has
  its class, arrival and drop, the count per player, the most and the
  weapon tier under it. A round has five waves, the fifth the boss (the format's rule),
  so waves are not added or removed. `forge_doc::waves::check` checks
  every edit. A refused edit changes nothing.
- **The whole set** sets the home team, the lives, endless play, how much each
  set grows (endless only), the skulls that arrive in sets 2 to 4, and
  **Start over**, which goes back to Holdout. Turning endless off drops the growth and the set's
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

**Lay it out** replaces the layout with what the layout recipe of
`siege.layout` lays out over the open map. **Phases** has a row per phase, the
final stand last, each with what it holds and what it lacks. A click on a
row edits that phase in the band under it. A last row, while there are
fewer than `siege::MAX_PHASES`, starts a phase: take a flag as its site and
the final stand moves after it.

A phase lists its sites, attack spawns, defend spawns and gates, a row
each. A row selects the entry in the World, moves it to another phase or
takes it out. **Add a site** lists the free flags, and a list for each side
gives it another starting location. The final stand picks the goal.
**Make it a gate** adds the selected crate, machine, scenery or
vehicle, from phase 2 on.

**Save** writes `map-variants/<map>/siege.h2mapvariant`. It holds labels
on the map's own entries (`siege_site`, `siege_goal`, `siege_attack`,
`siege_defend`, `siege_barrier`), each numbered by phase and the goal with
the count of site phases, which marks a one-phase layout as phased
([rules-engine-modes.md](../../formats/rules/rules-engine-modes.md#siege-layouts)).

### In the World

While the Firefight or Siege pane is in front and **Marks in the picture**
is on,
`viewport/game_setup.rs` draws the following:

- Firefight: drops as numbered rings, each with the arrivals its squads
  ask for. Defend points in their team's colour, marked home. Cover as a
  square, and crates as boxes.
- Siege: sites as rings with their phase, and the goal as a double ring.
  Spawns as red or blue dots, and gates as bars with the phase they open
  in. The picked phase is drawn at full strength and the others
  faint.

## Interfaces

The `game_content.*`, `game_type.*` (with `game_type.preset.*`), `skulls.*`, `campaign.*`, `firefight.*` and `siege.*` methods
([agent-api-extensions.md](agent-api/agent-api-extensions.md#game-setup)).
A save goes to `package`, or else to the edit target, or else to Unsorted
(`scratch`). Map variants are built by `variant_doc::compose`. It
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

- A preset's exported `.h2variant` has been checked by `game_type.preset.*` tests and the library's own, not played through Custom Games or a playlist from a Studio-made file.

- A saved skull set and campaign have not been played in the game: the
  picker, the settings and the dials are covered by tests on invented
  packages.
- **Start the mission** has not been run against a live game: tests cover the
  request, the file, the command and the settings the level boot keeps.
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
