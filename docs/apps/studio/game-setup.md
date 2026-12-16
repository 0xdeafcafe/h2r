# Game setup in Studio: skulls, campaigns, game types and presets, Firefight and Siege

Status: Partly built. Studio edits and saves all four; the game does not yet read a skull set, honour a campaign's per-mission settings or list a campaign saved in a package.
Code: `crates/apps/studio/src/app/game_setup.rs` and `app/game_setup/` (state and edits; `MapMode` and the modes' availability), `app/game_setup/game_content.rs`, `game_type.rs` and `presets.rs` (Game content, the game type page and its Presets lens), `ui/game_content.rs` (Game content), `ui/game_presets.rs` (the Presets lens), `ui/game_setup.rs` (Skulls, Campaigns, the Map setup lens and the map editors), `ui/game_script.rs` (the game type page and the script editor), `app/commands/catalogue.rs` (the Content rows and command bar rows), `viewport/game_setup.rs` (overlays), `api/game_setup.rs` (methods). Tests: `app/game_setup.rs`, `app/game_setup/*.rs`, `app/commands/menu_bar.rs`, `api/tests/game_setup_tests.rs`, `headless/game_type_shots.rs`, `crates/formats/content/src/skull_set.rs`, `content/src/campaign_list/tests.rs`.
Switch: none.

A game type is one `.rules` file: its rules and its presets, `preset`
blocks of named values ([rules-presets.md](../../formats/rules/rules-presets.md)).
**Content > Game content** lists every game type, a row per file. A row
opens its game type page, whose lenses are **Rules** (the script),
**Presets** (the file's presets, each a form) and, for Firefight and
Siege, **Map setup** (the open map's layout). Rules and Presets are one file and
save together; Map setup saves the map's own variant. A `.h2variant` file
is an export of a preset (for a playlist or Live) and an import from
Halo 2, not something Studio keeps on its own.

The rest of **Content >
Game content** opens skulls and campaigns; **Game variants** opens Game
content. The command bar's **Rules script editor**, **Firefight** and
**Siege** rows open the current script and the map editors, or Game
content on the mode when the map cannot take one. **Content > Forge**
edits the objects placed on a map. Playlists are a Live admin's: the
bar's Live menu shows **Playlists...** to an admin account only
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
Game content (the whole bench; head and list in one column, 1600 at most)
+-------------------------------------------------------------------------------+
| ⚔ Game content  Game types  [All 30|Built in 25|Examples 2|Packages 3] [⌕] ↻ |
| 30 game types · 13 presets · 1 doesn't build                                  |
| Name                  From           Presets or description                   |
| In your packages 3 ────────────────────────────────────────────────────────── |
| Broken rush [Doesn't build] rules-x  —                                        |
|▌Team Rush             rules-x        Rush, Long rush, Practice          ▢ ▶ ⋯ |
| Built in 25 ───────────────────────────────────────────────────────────────── |
| Bumper Cars                          No weapons at all, only Warthogs and    |
|                                      Ghosts. Splatter everyone else. Try C…  |
| Slayer                               SWAT, Duel, Tower of Power +4            |
+-------------------------------------------------------------------------------+

Game type page: Slayer, Presets lens
+-------------------------------------------------------------------------------+
| ⚔ Slayer  Built-in game type                  [Rules|Presets]  [Save a copy]  |
| Unsaved changes · Saves a copy to rules/slayer.rules in Local scratch         |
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

Over the cards a stat line counts the skulls on (**None on**, **3 on**)
and the skulls there are. The cards come under **Halo 2 skulls** and
**Custom skulls**. A card has its on box at its top left, its tier
(**Gold**, **Silver**, **Custom**) faint at its top right, the skull in
its tier's colour, bright while it is on, and its name at its foot. The
cards share the pane's width (at least 124 points each, 92 high, no empty
strip after the last column), and a name takes two lines before it is
cut.

The on box turns the skull on or off; a click anywhere else on the card
selects it, apart from whether it is on (`ui::game_setup::skull_card`).
The selected card keeps an accent outline whether it is on or off: it is
the one the inspector changes. Double-click also turns it on or off.

The inspector shows the selected skull:
its switch, what it does, its tier, whether a multiplayer game may name it
(`live_proto::skulls::MULTIPLAYER`) and the level that stocks it. For our
skulls it also shows the effect's dials as value bars. A dial's default is
the effect's constant (`game_core::skulls_custom`).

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

#### Where a set or a campaign saves

The Skulls and Campaigns pages show under **Save** the file it writes and
the package (`App::skulls_destination`, `App::campaign_destination`).
Why Save is off is said under it in words (`ui::game_setup::save_reason`).
With no edit target Save stays on and asks which package first, as every
other Save does (`App::hold_target_save`), from the page, Map setup and
the Presets shortcut alike (`SetupAction::SaveLens`); **Choose
package…** under it picks one now (`Action::PickEditTarget`).

A page's saved list and where Save writes are read again after a write
(`GameSetup::written`) and when the edit target changes.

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
label (Name; a campaign's key as **Folder**, its folder in the package)
above it at any width. With nothing saved, **Saved sets** and **Saved
campaigns** carry the one line **None in your packages yet** rather than
a prompt of their own.

New and a saved row never drop a changed set or campaign: each waits on
**Save**, **Discard** or **Cancel** (`Replace`, `skulls.pending`,
`campaign.pending`). Cancel keeps the draft and its selection. While
Save cannot work (a campaign with no mission: `App::setup_save_refusal`,
the page's own reason), the question says why and offers no Save: its
first choice goes back to the page with the draft kept (**Return to add a
mission**, else **Keep editing**), beside **Discard**. With no package
chosen yet, its Save asks which, as every Save does
(`App::hold_target_save`): the question steps aside for the picker and
runs once a package is picked, or comes back on Cancel. Clicking the
row that is open does nothing.

### Campaigns

A campaign lists its missions in play order. Each mission is a level of
Halo 1, 2 or 3 from the level catalogue the play path opens from
(`App::campaign_levels`, `App::level_catalog`): the scanned sources and
the disc or map opened by hand. A level is in one of three states
(`campaign::LevelState`, `campaign.levels`' `state`):

| State | Meaning | Action offered |
|---|---|---|
| ready | it opens | **Open level** |
| needs import | its source is not imported yet | **Imports** |
| missing | no game file Studio has holds it | **Open disc or map…** |

**Add mission…** opens a picker (`ui::game_setup::add_mission_dialog`):
a search over the level's name, map and game, then the levels to add
grouped by game (**Halo 1 to add**), each with its map faint and
**needs import** where so, then **In the campaign**, the missions already
in it, off, each marked **missing** or **needs import** where so.

A level is in a campaign once, by its map name: the picker and
`CampaignEdit::Add` share the check (`campaign::mission_taken`). The
levels are read again when a source opens or closes, when the content
folder is read again (a disc or map added, a level imported) and when an
import starts or ends. With no level to add the picker says so in place
of the search (**No levels to add**, or **No more levels to add** when
every level is in the campaign) and offers **Open disc or map…** and
**Imports**, the page where Halo 1 and Halo 3 maps are brought in. Drag
a row to reorder. A mission whose level does not open is marked
**Needs import** or **Missing** in the list, in amber, with why as its
tooltip; the row measures that mark before it fits the name.

With no mission the centre is the page's one prompt: pick a level under
**Add mission**, or, with no campaign level installed, **Open a disc or
scenario...**; the inspector is away and the centre takes its rail until
there is a mission to select (`Studio::game_setup_windows`).

The inspector heads with **Open level** and **Remove**, then sets the
mission's difficulty, co-op seats, skulls, **Starting location** and
**Ends at trigger volume** (empty: the level's own end). For a mission
whose level does not open, one line says which state, with why as its
tooltip, **Open level** is off with the same reason, and the state's
action sits beside it. The skulls are one line, how many are on and
which, and **Choose skulls…**, a picker of all of them under **Gold**
and **Silver**, ticked while on (`ui::game_setup::mission_skulls_dialog`).
**Open level** opens the mission's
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

**Content > Game content** (`SetupAction::Hub`) shows every game type over
the whole bench (`Doc::GameContent`, titled Game content, with no Save and
no dirty mark of its own; `App::game_content_rows`, cached until a save or
**Refresh**). A row is one `.rules` file:

| Origin | From |
|---|---|
| Built in | the engine's game types and Firefight, Siege and the other built-in scripts (`Mode::catalogue` starters). A built-in preset the catalogue lists as a game of its own (Duel, one of Slayer's) is no row: its file's row lists it |
| Example | the example scripts |
| Package | a package's `rules` item whose source is a `.rules` file (a wave set and a `.h2variant` are not game types) |

The page head (`ui::game_content::head`) carries the filter, **All**,
**Built in**, **Examples** and **Packages** with their counts
(`SetupAction::ContentOrigin`), the search and **Refresh**; the stat line
under it counts the game types, their presets, those in playlists and
those that don't build. Under a filter or a search it counts what is
shown: **0 of 3 in your packages**, or **0 of 30 game types** while a
search narrows **All**, then the shown rows' presets and marks, no
presets for none. The head and the list share one column, at most 1600
points wide (`COLUMN_W`; the head a `controls::page_column`, the list a
`theme::fixed_pane` of the same width), so the commands end where the
data does. Under **All** the rows are grouped by where they
come from, the author's first: **In your packages**, **Built in**,
**Examples**, each a section head with its count; a filter shows its
rows alone. The columns:

| Column | Shows |
|---|---|
| Name | the game type's title, cut in the middle at word edges to its column (names that share a start keep the ends that tell them apart; `theme::fit_middle_words`) with the whole as its tooltip; under **All** a package's row adds its package faint where the whole name fits beside it; **Doesn't build** in red after it, the first error with its line as the mark's tooltip |
| From | only under the **Packages** filter: the package's id. Elsewhere a group's heading or the filter says where a row is from |
| Presets or description | as many of the presets' names as fit, then how many more (`SWAT, Duel, Tower of Power +4`), all of them as its tooltip; with no presets the script's `about` line, dim (`Row::about`), on two lines when one is too narrow for it (measured against the column's width before the table is drawn: `ui::game_content::about_width`), the second cut, the whole as its tooltip where either is; a dash for neither |
| In playlists | only while the open playlist file names a preset of one of them: the entries that do, the first and how many more; a dash for none |
| (unnamed) | the row's commands, in a column of their own so they never cover text |

The search keeps rows with every word in the title, source or a preset's
name. A click selects a row (`GameSetup::content_selected`); a double
click, or Enter while no field takes the keys, opens its game type page
on Rules. The list scrolls in its own pane under the head and the stat
line, which stay in sight. The selected row keeps its
commands shown and the row under the mouse shows them too: **Open**, **Playtest** (a map
mode's own test, else Launch on the open level, greyed with its reason
while it cannot run: `App::game_content_refusal`) and **⋯**, a menu of
**Map setup** (Firefight and Siege) and **Reveal file** (a package's
file). Opening another game type over a changed script asks first (the
row's tooltip says so: `App::game_content_replaces`). No result is the
page's one state with **Clear search**; no result under a filter while
other rows match says so with **Search all**, which clears the filter; **Packages** with none says how to
make one (open a built-in game type and save a copy, or start one in
Rules) with **Show all**.

### Game type page

A row opens one game type (`App::game_type_open`) in the rules editor's
document (`Doc::Rules`), seen through its lenses. The page offers **Map
setup** only to a game type that has one, Firefight and Siege
(`game_script::lenses`; `game_type.status` says which it offers):

| Lens | Shows | Save writes |
|---|---|---|
| Rules | the rules script editor | the file, rules and presets, to the edit target |
| Presets | the file's presets and the selected one's form | the same file |
| Map setup | the open map's Firefight or Siege editor | the map variant of the open map |

Rules and Presets are one file: one dirty mark (Presets adds the numbers
typed and not yet entered) and one Save (`App::game_type_save`), which
commits those numbers first (`App::presets_flush`). Map setup has its own.

A built-in or example script opens clean:
it is dirty only once edited, so closing or quitting over an untouched one
asks nothing. Until it is saved its Save reads **Save a copy** and writes
it into the edit target (`RulesEditor::is_starter`). Opening another game type, or a new or
opened script (New, Open, a starter), over a changed script asks
**Save**, **Discard** or **Cancel** first (`App::rules_replace`,
`RulesEditor::replacing`); the changed script comes forward to ask,
reopened when its tab was closed, and stays open until the next one
loads; a failed save keeps it. The request waits whole
(`game_type::Held`): its lens opens only once the script is replaced, and
Cancel puts back the page and lens it came from.

The page head holds the game type's name and its kind (a built-in
starter's label `Slayer (built in)` reads **Slayer**, **Built-in game
type**; an example's **Example game type**; else **Game type**), the
lenses and **Save**, the primary button only while the lens has unsaved
changes (`game_script::head`); the Rules toolbar has no Save of its own.
Under the head a status line says **Unsaved changes** (**Map setup has
unsaved changes**) while there are some, and where Save writes
(`App::rules_save_place`): **Saves to <file> in <package>** for the opened
file when it is in the edit target, else **Saves a copy to
rules/<name> in <package>**, or **Save asks which package to keep it in**
with no edit target. The package is named as the bar names it
(`patch_store::package_label`).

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
| Head | the page head: the game type's name and kind, the lenses, **Save**; the status line under it |
| List | a section head **Presets** with the count, then a row each in source order, its name and how many values it changes faint at its right (**11 changed**, counted as **Changed** counts the form's rows: `ui::game_presets::shown_values`; its about as its tooltip), the shown one selected; **New preset** (a free name, nothing set; off at 32 presets) and **Start from…** under them. A hairline parts it from the form |
| Form | the preset's name, **All** and **Changed** with their counts, **Playtest**, **Export…** and **⋯** (**Duplicate**, **Delete...**, which asks Cancel or Delete); under them what the preset changes in at most two lines, the second cut (`presets::preset_summary`: **First to 50 · Time limit: 8 minutes · Shields: Overshields · Motion sensor off**, each value named by what it is, so a **None** says what is none); **Name** (Enter renames, at most 280 points) and **About** (at most 560; a line wider than its field is whole on hover); with no disc one blue line, **Built-in settings: a disc gives the game's own names and ranges**, with **Open disc or map…** beside it; the record's settings in the variant's sections (`Schema::pages_for`), each a fold that opens when it holds a value the preset sets; then **Script options** |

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
(`theme::code_pane`), with the caret brought into sight when it opens,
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

The `game_content.*`, `game_type.*` (with `game_type.preset.*`), `skulls.*`, `campaign.*`, `firefight.*` and `siege.*` methods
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

- A preset's exported `.h2variant` has been checked by `game_type.preset.*` tests and the library's own, not played through Custom Games or a playlist from a Studio-made file.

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
