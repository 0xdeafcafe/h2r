# The level document

Status: Partly built. Resized data, bitmaps and sounds are not in it.
Code: `crates/formats/content/src/level_doc.rs` (`LevelDoc`), `crates/formats/content/src/level_doc/encounters.rs` (`EncountersDoc`), `crates/tools/scenario-core/src/scenario/level.rs` (`Scenario::level_doc`, `Scenario::load_level`), `crates/tools/scenario-core/src/scenario/level_encounters.rs`, `crates/tools/scenario-core/src/scenario/cameras.rs` (the camera points), `crates/tools/workspace/src/level_item.rs` (the build), `crates/tools/workspace/src/level_scripts.rs` and `crates/tools/workspace/src/level_recordings.rs` (the scripts and the recordings, for both), `crates/apps/studio/src/app/level_file.rs` (Save and open). Tests: beside each.
Switch: none.

What a level's author changed of its placements, its squads, its scripts, its
cutscene camera points and its recordings, as a file of ours in a package. The
editor writes it, and the package build turns it into the map's scenario. A
row nobody touched is only its number, and a script, a camera point or a
recording nobody touched is not in it. The source of a script the author
changed has the lines of the map's own script they kept.

```
 Studio                     package                      game's map
 ------                     -------                      ----------
 Scenario --level_doc-->  levels/<map>.level.toml  --level item-->  scnr
 Scenario <-load_level--  (kind = "level")
```

## The file

```toml
version = 1
map = "example"
scenario = 'scnr:scenarios\test\example'
next = 2

[[block]]
kind = "crates"
rows = 12
hash = "0f1e2d3c4b5a6978"
listed = 3
palette = ['bloc:objects\crate']
order = "0-4 11 6-10 +1"

[[block.row]]
id = "+1"

[block.row.set]
palette_index = 'bloc:objects\crate'
position = [1.0, 2.0, 3.0]
```

| Key | What it says |
|---|---|
| `version` | the format. A newer one than the build reads is refused |
| `scenario` | the scenario tag it is for, by path |
| `next` | the number the next added row takes, so a removed row's is never used again |
| `[[name]]` | an object name that changed or is new: `at` its place (compiled scripts hold it), `name`, and `of`, the row it names (`crates:+1`) |
| `rows`, `hash` | the map's own rows of the list, counted and hashed: the level the document was made over |
| `listed`, `palette` | how many entries the map's palette has, and the tags after them |
| `order` | every row the level has, by id, in order. Left out when no row was added, removed or moved |
| `row.set` | the fields that differ from the map's row (from zero for an added one), under their names in `map::scenario_layout`. An added row always has the fields that name something, so index 0 is said by name too |
| `row.like` | the map's row whose pathfinding references an added row has |
| `row.raw` | bytes no field names, by offset |

A row's **id** is its place in the map as shipped (`11`), or `+` and a
number given when it was added (`+1`). A field that refers to something
says it by name: a palette entry by tag path, an object name by its text,
a device group by its row id.

The lists are the placement blocks (`scenario_layout::BLOCKS`) and the
`trigger_volumes`, `kill_triggers` and `bsp_switches`. The volumes have no
identity in the editor, so a volume's id is worked out at each save: a row
equal to one of the map's is that one, then by place. An added volume's
number is its place.

### Areas of the flags

A netgame flag's area, the hill or the site round it, has no bytes in the
scenario, so the document has a list of its own:

```toml
[[area]]
flag = "+4"
area = "radius 3 below 0.5 above 1.5"
```

`flag` is the flag's row id, and `area` is the area as
`game_markers::Area` writes itself: `radius r`, `box x,y` (half lengths) or
`path x,y x,y ...`, each with `below` and `above`, or `sphere r`; `none`
for a flag whose area was taken off. The list has only the flags whose area
is not the one the map was opened with: the others keep theirs, and one that
moved takes it along.

### Marks for the AI ground

A flag that marks ground for the AI
([game-types-without-carriers.md](../../formats/rules/game-types-without-carriers.md#in-studio))
is a row like another, with what it marks beside it:

```toml
[[label]]
flag = "+5"
label = "siege_line"
phase = 1
```

`label` is one of `LabelKind`'s texts, and only a `siege_line` has a
`phase`. The build checks that the flag is there and writes nothing for it:
the game builds the ground from the file **Save AI ground** writes.

### Squads and where they fight

`[encounters]` says what changed of the squads, in the same words:

```toml
[encounters]
hash = "0f1e2d3c4b5a6978"
listed = 2
characters = ['char:objects\brute']

[encounters.lists.squads]
rows = 4
order = "0-3 +4"

[[encounters.lists.squads.row]]
id = "+4"

[encounters.lists.squads.row.set]
name = "brutes"
character = 'char:objects\brute'
initial_zone = 0

[encounters.lists.squads.row.lists.starts]
rows = 0
order = "+0"
```

| List | In a row of it |
|---|---|
| `groups` | |
| `squads` | `starts` |
| `zones` | `positions`, `areas` |
| `orders` | `primary`, `secondary`: the areas its squads go to |
| `triggers` | `conditions`: what the AI trigger asks |

| Rule | |
|---|---|
| Places | the map's own groups, squads, zones, areas, orders and triggers keep theirs, for scripts and orders name them by it (`KEEP_SOURCE`). A field that names one is its number |
| Starts, positions and an order's areas | matched at each save as a volume is, for they have no identity in the editor |
| `characters` | the tags after the map's `listed` own. `character`, `initial_weapon`, `initial_secondary_weapon` and `vehicle` name a palette entry by its tag |
| What it does not say | an area's flight hints, and an order's triggers and endings: the map's row keeps its own, and an added one has none |
| `hash` | the fields and the names of the first four lists, and of `triggers` when the document changes one |

### The scripts

`[scripts]` has the source of each script and global that is not the map's own
(`content::level_doc::ScriptsDoc`):

```toml
[[scripts.define]]
kind = "script"
name = "opening"
was = "0f1e2d3c4b5a6978"
source = """
(script startup opening
  (begin
    (sleep 5)
    (invented_pair 1 2)))
"""

[[scripts.call]]
index = 300
name = "invented_pair"
returns = "void"
takes = ["short", "short"]
```

| Key | What it says |
|---|---|
| `kind`, `name` | the definition: a `script` or a `global` |
| `was` | the map's own source of it, hashed. Left out for a new one |
| `from` | what the map calls it, when the level gave it another name. The build renames it in the map's tables, with every use, before it compiles |
| `kept` | how many lines of the map's own scripts are in it. Left out when there are none |
| `source` | HaloScript, as `Scenario::decompile_each` prints it |
| `call` | how a function of the game is called, where the map's own scripts do not show it. A build has no executable, whose table says it ([haloscript.md](../../formats/hs/haloscript.md#compiling-source), "Without the executable") |

A document with a `kept` line is
[built from your disc](../../apps/studio/structure-pack.md#built-from-your-disc)
(`ScriptsDoc::of_the_disc`): its first line says so, and its package is not
shared or exported. A line counts when it is a call with what it is given
(`kept_lines`): any line of the script it is a change of, or two and more in a
row of another. `(begin` and a call that is given nothing are in every script.
A script written over from end to end, or a new one, has none.

```
 Studio, at a compile              the build, and opening the map
 --------------------              ------------------------------
 the map's tables --+              the map's tables --+
                    +-- said --> [scripts] --compile--+--> tables
 the new tables  ---+
        ^-- the tables its own document makes
```

`workspace::level_scripts` is the one reader and writer. `said` compiles what
it says before it gives it out, and the editor goes on with the tables that
makes, so the map in the editor has the scripts the build makes. What a script
names (an object, a volume, a squad, a device group, a recording) is found by
name in the level as the document leaves it (`content::script_names`), and a
tag or a string as the map's own scripts name it. So a script can play a take:
the build writes the recordings first.

### The camera points

`[cameras]` has the map's own cutscene camera points that were moved or turned
(`content::level_doc::CamerasDoc`):

```toml
[cameras]
rows = 12
hash = "0f1e2d3c4b5a6978"

[[cameras.point]]
at = 3
name = "opening_1"
position = [1.0, 2.0, 3.0]
orientation = [0.5, 0.0, 0.0]
```

| Key | What it says |
|---|---|
| `rows`, `hash` | the map's points, counted and hashed |
| `at`, `name` | the point, by its place in the list and its name |
| `position`, `orientation` | where it is, and its yaw, pitch and roll in radians. One that did not change is left out |

A map's points are neither added to nor taken from, and their names stay, for
the scripts name them. A cinematic made in Studio has points of its own
([cinematics.md](../../apps/studio/cinematics.md#package-cinematics)). The
editor keeps the edit as writes to the scenario
(`Scenario::set_cinematic_changes`), and the document is what those writes say
(`Scenario::cameras_doc`).

### The recordings

`[recordings]` has what changed of the map's own recordings
(`content::level_doc::RecordingsDoc`):

```toml
[recordings]
rows = 12
hash = "0f1e2d3c4b5a6978"
order = "0-4 6-11"

[[recordings.recording]]
at = 3
name = "arrive"
ticks = 42
stream = ["72 4 0000803f", "96 2"]
```

| Key | What it says |
|---|---|
| `rows`, `hash` | the map's recordings with their streams, counted and hashed |
| `order` | those the level has, by their place in the map. Left out when it has them all |
| `at`, `name` | a recording that changed, by its place and the map's name for it |
| `renamed`, `version`, `control_version`, `ticks` | what of it is not the map's: a take can have a name of its own |
| `stream` | each change of the stream: where it is in the map's, how many bytes go, and the ones put there |

So a moved event is a few bytes, and a take is the whole of its own stream. A
map's recordings are not added to
([rich-editors.md](../../apps/studio/rich-editors.md#recordings)).

`workspace::level_recordings` is the one reader and writer. `said` says the
Recordings tool's entries at each edit, `laid` makes them again when the level
opens, and the build puts the same ones into the map.

The same package item holds the squads, the scripts, the camera points and the
recordings, so on Changes they are listed, moved and taken out with the
placements.

## The build

`level` is an item kind of a package (`content::package::Kind::Level`).
Its builder reads the scenario's block tree as a `level_doc::Level`,
applies the document and writes back the lists that differ. A field the
document does not name stays the map's own. A package's level is built after
its other items, wherever the manifest lists it, so it can place a tag the
package adds.

The areas follow the map in the file the build makes, as the record the game
reads them from
([gametype-markers.md](../../formats/game-markers/gametype-markers.md#areas-saved-with-a-map),
`Report::tail`). Every build, with a level item or without, keeps the areas
and the Forge record the map it is made over has, each with the row it is of
(`forge_doc::tail`), and lays the document's areas over them. A
record that does not read is left out and noted.

A decal the document adds, takes off or moves is changed in the structures
too, which is where the game reads it
([structure-bsp.md](../../formats/tags/structure-bsp.md#decals)). One in no
structure is noted as left out.

| Refused | Why |
|---|---|
| another map, or a map whose rows were changed | the scenario's path, the row counts and the hashes. The hashes are checked on the map as the build found it, so a tag edit an earlier package makes is kept |
| encounters other than the ones the document was made over | their own hash, checked as the rows' are |
| a script that does not compile | the script, the line and what is wrong are in the refusal |
| a script of the map other than the one that was changed | its own source is hashed (`was`) |
| camera points or recordings other than the ones the document was made over | their own count and hash |
| a recording's stream past 4 MB | the bound every reader of one has (`hs::recording::MAX_STREAM`) |
| a second document for one scenario | each counts its rows from the map as shipped |
| a tag the map does not have | named in the refusal |

A refusal turns the package off for that map, as any does
([asset-store.md](../workspace/asset-store.md), "Conflicts").

## In Studio

| | |
|---|---|
| **Save** | writes the document to the package the level was read from, or to the write target at its first save (`App::save_level`). A level put back as the map has it takes the item out again |
| The document moved or taken out | Save writes to the package it was moved to. Taken out while the level is open, it is written to the write target (`App::settle_level_home`). A move takes the paths' recipes with it (`App::move_rows`) |
| Opening the map | reads the document of the first enabled local package that has one (`App::open_saved_level`). It counts as saved, and undo stops at it. The log names the package, and any other that has one |
| A document that does not read, or whose scripts do not compile | the map's own level is shown, the log says why, and Save does not write over it |
| A script that names what the level no longer has | the level is not saved, and Save says which script and what is wrong: the build would refuse the whole package |
| Placement patches | read into the level, one undo step ([below](#placement-patches)) |
| Paths | their recipes are kept beside it, `levels/<map>.paths.json` ([studio-path-tool.md](../path-array/studio-path-tool.md)) |
| Export map | writes the whole `.map`, the level in it |
| In a browser | the same code, by its one Save (`App::save_open_map` in `crates/apps/studio/src/app/browser/documents.rs`): the document, the recipes and the flocks go in the package saves go to |

A map opened from a file or a map package of its own
([maps-saving.md](../../formats/content/maps-saving.md)) saves there, whole, and has no document.

### Placement patches

A package can also say a placement edit as a patch of the scenario
([tag-workspace.md](../workspace/tag-workspace.md#patches)): a field of a
row set, a light's row added or removed. The level shown is the one home
of a placement, so opening the map reads the enabled packages' placement
patches into it (`App::read_level_patches`, `app::level_patches`):

```text
open  patches of scnr:<level> for this map ──> rows of the level, one undo step
save  the level ──> levels/<map>.level.toml     the patches ──> out of their packages
```

- The log says how many were read and from which package. With no level
  document yet, that package becomes its home.
- A patch names a row by its place in the list, so a list is read whole or
  left whole. One is left when a patch is for more than this map, changes
  another part of the scenario too, names a value the row does not hold or
  a row it lacks, or when the level document changes that list as well. The
  log names the list and the reason, and the patches stay in the package.
- A light's cone over pi is degrees, as the dial that wrote it showed.
- A map opened from a map package of its own keeps its level in that
  package. The log counts the patches, and they stay.

## Limits

- The tag editor also edits the scenario's rows, as patches. They are read
  into the level when the map is next opened.
- `Scenario::edits_beyond_lines` names what the document does not hold.
  Save names those as not saved and opens Export map. A mouth is no part of
  the document: the package has it as a file of its own
  ([lips.md](../../apps/studio/lips.md#what-is-kept)).
- A pathfinding reference is not edited: an added row's is a copy of a
  row's of the map.

## Not verified

- No game has loaded a map a `level` item changed. The tests build it on
  an invented scenario tree.
- Save to a running game that already has the level's package on: the
  game's row counts are then not the disc's, which the first comparison
  after it starts is made with (`play::sync`).
