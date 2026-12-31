# Game setup in Studio: skulls, campaigns, game types and presets, Firefight and Siege

Status: Built, tests only for what the game does with a saved skull set and campaign. Studio edits and saves all four; the game plays a package's skull set ([skulls.md](../../extensions/game/skulls.md#skull-sets)) and lists and plays its campaign ([game-campaigns.md](game-campaigns.md#what-a-missions-settings-do)). "Not verified" lists what only a run shows.
Code: `crates/apps/studio/src/app/game_setup.rs` and `app/game_setup/` (state and edits; `MapMode` and the modes' availability), `app/game_setup/game_content.rs`, `one_open.rs` (Save, Undo and what waits on the open set or campaign), `game_type.rs` and `presets.rs` (Game content, the game type page and its Presets lens), `ui/screens/game_content/` (Game content), `ui/screens/game_type/presets/` (the Presets lens; `lines.rs` is what its form has in it), `ui/screens/setup/` (Skulls, Campaigns), `ui/screens/world/mode/` (what Firefight and Siege ask of a level), `ui/screens/game_type/` (the game type screen; `map.rs` is its Map setup), `app/commands/catalogue.rs` (the Content rows and command pane rows), `viewport/game_setup.rs` (overlays), `api/game_setup.rs` (methods). Tests: `app/game_setup.rs`, `app/game_setup/*.rs`, `app/commands/menu_bar.rs`, `api/tests/game_setup_tests.rs`, `headless/game_type_shots.rs`, `crates/formats/content/src/skull_set.rs`, `content/src/campaign_list/tests.rs`.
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

A tab that holds unsaved edits asks Save and close, Discard or Cancel in the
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

Game type page, Match
+----------------------+--------------------------------------+----------------------+
| Presets              | Start from   Export   Only changed   | Options              |
| Search   + Copy Take |                                      | Name and description |
|  SWAT                |       Test level and objectives      | Find an option       |
|  Duel                |                                      | Match options        |
| Test level           |                                      | Team options         |
| Search               | Time of day    Level light           | Equipment            |
|  Level pictures      | Use level light   Sun moves   Length | Script options       |
|                      | 00       06       12       18     24 |                      |
+----------------------+--------------------------------------+----------------------+
```

## How it works

### Skulls

The centre shows fifteen Halo 2 skulls and six extras in engine order.
The model is read from the campaign disc, shaded with the game's silver
or gold bone and engraved with its own mark from `font::strokes`.
While the model loads or when there is no disc, the kit engraves the
same mark on the corresponding painted base from `content/ui/art`.
The skull's name lights up
when picked. Full brightness and the tick mean it belongs to the set.
Click to inspect, then double-click or press Space to change membership.
The tick on a member takes it out. Search matches words across names,
effects and missions.
Filter by membership or multiplayer eligibility. **Show all skulls** clears
both the search and the filter when nothing matches.

Search the saved rows at the left. Each shows its member count and
miniatures of members with artwork.
**Duplicate set…** (Cmd+D) makes a named copy with the same dials in the
current edit target. Save, Discard or Cancel resolves a changed set first.
Undo restores the original file until the copy is saved.

**Properties** has the set (its name, difficulty and where it saves) and the skull
picked: its box, what it does, its tier, whether a multiplayer game may
name it (`live_proto::skulls::MULTIPLAYER`) and the level that stocks it.
A matching mission in the disc catalogue opens from its picture or name. The
difficulty and tier come from `content::skull_about::ABOUT`.
**Also in this set** opens another member without changing the set.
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

The Skulls status bar shows how many skulls are on and opens **Properties**,
where the destination line gives the file and package Save writes
(`App::skulls_destination`). The Campaigns status bar shows the destination
and opens **Mission > Campaign folder** (`App::campaign_destination`). The
destination tells you why Save is unavailable (`ui::screens::setup::saves`).
With no edit target Save goes to Unsorted (`scratch`), as every other Save
does (`App::save_package`), and the place names Unsorted.

A page's saved list and where Save writes are read again after a write
(`GameSetup::written`) and when the edit target changes.

Save overwrites only the set or campaign opened from, or last saved to,
that file in that package. Two names can give one skull set file
(`Winter Storm` and `Winter-Storm`), and a new campaign can reuse a saved
one's key. When the file holds a different one, Save refuses and
the destination offers **Save as** a copy under a free name (`Winter-Storm 2`, key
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

**Game content** (`Doc::GameContent`, drawn by `ui/screens/game_content/`)
switches between **Objects** and **Game types**. The catalogue has no Save
or dirty mark. Without an open level it starts on Game types.

**Content** groups the displayed map's object tags by kind and lists game
types by package, Built in and Examples. Skull sets and campaigns link to
their editors. Search matches object names, kinds and tag paths as well as
the collections' names. **In these levels** shows the open level's picture
when it places the picked object.

The **Objects** shelf offers a picture grid and a compact list, sorted by
kind or name. Choose an object to turn its model and see its angle. Reset
restores the original view and Fit keeps the current angle. Use Look and
Damage above the model and the lighting controls on the picture. Return
opens its tag. **Edit model…** opens the referenced model where available.

**Placements** lists positions in the open scenario, including collection
spawn points where a particular object is one possible outcome. Step through
them beneath the picture to see each one's coordinates, facing and camera
view. Return or **Show in level** frames the actual scenario row.
**Select in Forge** opens Forge on that placement in desktop Studio.
A separate map browsed in Tags has no
open scenario. Its objects show no placements from the other map.
See `app/game_setup/objects.rs` and `game_content.list` with `objects` true.

**Game types** rows are `App::game_content_rows`, kept until a save or **Read them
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
| The bar | New game type, Edit rules, Test this type, Map setup, Show the file, Read them again and the search |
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
document (`Doc::Rules`), seen through its lenses. The switch puts Match before Script.
**Map setup** is always the third side. With a level open it is off for a type
other than Firefight and Siege, and its tooltip says why. Those types use Edit
in Forge from Match to change the level's own spawns.
The saved Map setup view still opens by address. When no level is open
it offers Open a level. A map setup with no multiplayer map open says what to
open, with **Open a level**. With one open, **Show on the map** goes to the
World with the same pane beside the picture (`ui/screens/game_type/map.rs`):

| Lens | Shows | Save writes |
|---|---|---|
| Script | the script, its options, scenarios and the running game ([Game types](design/game-types.md)) | the file, rules and presets, to the edit target |
| Match | the presets, test level, clock and options | the same file |
| Map setup | the open map's Firefight or Siege editor | the map variant of the open map |

Rules and Presets are one file: one dirty mark and one Save
(`App::game_type_save`). Map setup has its own.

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

The tab reads **Match**. Scripts, saved addresses and agent calls keep the lens name `presets`.

The source is the one truth: the lens reads the presets from the script's
text each time it changes (`presets::parse`), and every change it makes
is written back into that text (`Preset` → `rules::preset::render` →
`rules::preset::splice`), so the Rules lens shows it at once.

| Area | Holds |
|---|---|
| Bar | Start from a preset or import a variant, export the picked preset and show only changed values |
| Presets | Each row shows the game type's icon, the preset's name and its description. Search, add, duplicate and delete above the list. F2 renames the focused row. Delete removes it and Undo brings it back. F7 or the row menu plays the preset on the open level. The file holds up to 32 presets. |
| Test level | Filter multiplayer levels and open one from the person's disc. Pictures come from the level catalogue. |
| Centre | Drag or use arrows to turn, scroll or use + and - to zoom, pick a marker or press Return for the next one, and press F to fit. A menu picture without a camera has no markers or relighting. Drag the clock or use Left and Right for whole hours. Use level light clears the starting hour. Sun moves and day length control the cycle. These edit the script defaults, even with no preset selected. Each drag is one Match undo step. |
| Options | Search across the game variant settings and script options. A selected preset shows its name, description and editable values. With no preset, the pane shows the game type's own values and **New preset** creates one with those values. |
| Changes | Compares the selected preset's settings and script options with the game type's own values. |
| History | Lists changes made from Match and offers Undo and Redo for those changes. |

Numeric time limits show minutes, converted back to whole seconds in the
variant record. Disc choices retain their labels and values.

**Only what it changes** leaves out every value the preset does not set. A
value set by a line no source names is in neither count: the form says how
many such lines there are and that Rules shows them.

A value the preset changes has the kit's mark of a change, and after it what
the game type has (**was 25**: what the script makes with no preset,
`App::preset_defaults`). A press on those words puts it back, and so
takes the line out of the preset.

The form is a `variants::VariantEditor` over the record the preset makes
(`variants::game_type::record_for_preset`, opened with
`VariantEditor::open_record`); a change reads the record back into the
preset's lines (`game_type::preset_of`), refusing a change the preset
cannot hold.

Each setting gets the control its values call for (`presets/lines.rs`,
`control_of`):

| Setting | Control | Read from |
|---|---|---|
| two values, off and on | a box | the disc's choices; else `rules::settings::TABLE`'s `Bool`, or bounds `0..=1` |
| named values (shields, vehicle sets, respawn modifier) | a list of the names. More than 10 of them (the weapons) have the names that are no one choice first (Map Default, None, Random), then the rest from A to Z, and a long list has a search | the disc's choices; else the table's `Choice` names, a value it does not name shown as `N (unnamed)` |
| rounds | a list: **1 round**, **2 rounds**, **4 rounds**, **6 rounds**, **First to 2**, **First to 3**, **First to 4** (`presets::ROUNDS`, from the round resolution: [notes/2026-11-27-next-round.md](../../formats/rules/notes/2026-11-27-next-round.md)) | the disc's choices; else this |
| a real number | a number that is dragged or typed, held to what the setting stores (`presets::setting_bounds`), the unit in its name (**Respawn time (seconds)**), and in the box what the value means (`presets::number_meaning`): **No limit** for a score or time limit of 0, **Unlimited** lives at 0, **Off** for another setting whose 0 is none (a hill that never moves), a time of a minute or more in words (**8 minutes**) | the rest |

Without the disc's definitions the sections draw on the built-in model
(`variants::schema::FALLBACK_SECTIONS` and `fallback_section`), and the
settings note says how they were read
(`editor_core::variant_sources::NO_DISC`). A setting no source names
(`Setting <n>`, `presets::unidentified`) has no row: the form leaves its
value as the preset has it, and the Rules lens shows a line that sets one.

Each change is one step of the lens's own history (`PresetsPage::steps`), and
a value dragged is one for all it went through (`PresetsPage::seal`):
Edit > Undo and Redo, and Cmd+Z, while the lens is in front put back the
script's text before it. Typing in the Rules lens ends that history, so
an Undo there is the text's own.

**Play it** writes the preset as a `.h2variant` to Studio's cache
(`<temp>/h2studio-presets/`) and starts it in Launch on the open level.
**Export** writes the same file where the user picks, the script's
source with it (`game_type::from_preset`). **Import** makes a preset of
this file from a `.h2variant`: the values that differ from the defaults,
under its name or a free one (`game_type::import`); a variant of another
game type is refused.

A source that does not build shows its first error and nothing else
(`script_error`): **Line 6: expected `}`, found the end of the file**, with
**Go to line 6**, which puts the Rules lens's cursor on the error
(`RulesEditor::jump`) and shows that lens. Under it are the script's lines up
to the error's, numbered, in the code font, with a caret under its column; a
line too long for the page is cut round the caret (`lines::excerpt`). The
lens changes nothing until it builds. A file with no presets says so and
offers **New preset**.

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
included, and is refused for the reason Save is, or for defend points the game
would not build over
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
| A defend point for each team, or none: the game then finds the bases from the map's flags | no, but **Test my waves** does |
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

## In a browser

The browser's Studio has Skulls, Campaigns, the Presets lens and both map
setups over the same code.

| Part | In a browser |
|---|---|
| Game content | **Game > Game types** opens the same page (`Doc::GameContent`). Its rows are read again when the page's own packages change. **Play** is for Siege alone, whose test is Studio's own walk, and no file is shown in a folder |
| Save, in the pane or File > **Save into the package** | the open map's variant, in the package saves go to or in Unsorted, which the page keeps (`App::save_setup` in `crates/apps/studio/src/app/browser/map_setup.rs`) |
| The map it is for | its SHA-256, which the first Save on a map reads the whole map for, once ([web-editor.md](../studio-web/web-editor.md)) |
| A preset's Import and Export | the page's picker or a dropped `.h2variant`, and a download |
| **Play it**, **Test my waves** | off, with the reason: they start the game |
| **Walk phases** | the same: the walk is Studio's own |
| A skull set or a campaign | saves into the package saves go to. A campaign's levels are those of the open disc, and no mission starts ([web-editor.md](../studio-web/web-editor.md#skulls-and-campaigns)) |
| A map setup with no level open | **Open a level** goes to Home |
| **Open Forge** | not there |
| Leaving with a setup not saved | the page asks, as it does for the level |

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
