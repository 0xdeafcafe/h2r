# What a conversion makes

Status: Built. Which levels of Halo, Halo 3 and Campaign Evolved are converted, which failed and why, and what each left out, read from the tag store's files.
Code: `crates/apps/studio/src/app/imports.rs` (the reads and the actions), `app/imports_titles.rs` (titles and groups), `api/imports.rs` (`imports.*`), `app/content_sources.rs` (`content_install_with`), `app/jobs/install.rs`, `crates/apps/ark-install/src/lib.rs` (`Ark::force`). Tests: `app/imports_tests.rs`, `app/imports_titles.rs`, `api/tests/imports_tests.rs`.
Switch: none.

ick reads the files under `<data>/tags/<game>/`, so a conversion that `h2
import` or `h2 play` ran is there too (see
[Halo 3 import](../../games/h3/import.md), "Console and log"). The page that
shows all of it, and where a conversion is started, is
[Games](design/games.md).

## State of a map

A row is one stem of the disc folder's sources and the store's levels. Its
`state` is the first that holds:

| State | When |
|---|---|
| `converting` | its source's install runs (`content.sources` `installing`); the whole source converts together |
| `failed` | `errors.txt` names errors or a refusal for the level and the store has no entry for it |
| `stale` | the store has its entry but its source is out of date against the converter (`content.sources` `stale`: the converter's version, a source's identity) |
| `converted` | the store has `levels/<stem>.toml` |
| `deleted` | the level was deleted in Games ([Deleting a level](../../games/h1/asset-store.md#deleting-a-level)); one that is held or whose map is in the folder |
| `not_converted` | the folder holds the map and the store neither has it nor names an error |

## State of a source

`imports.list` has one row per kind of source, not per folder: the installer's
states are by kind, so two folders of Custom Edition maps are one source with
their maps together. The row's state is what the store holds of the source's
maps, not only the installer's dry run (which reads `new` when no map is
stamped under the current converter):

| State | When |
|---|---|
| `converting` | its install runs |
| `stale` | the installer says `stale` and the store holds some of its maps |
| `converted` | the store holds every map of it (a level whose `source` is the source's kind) |
| `partial` | the store holds some: `N/M converted` |
| `not_converted` | the store holds none |

`imports.list` gives both: `state` is the store's, `install` the installer's.

## Gaps

**Gaps** are what the conversion named for the map, in three severities:

| Severity | Is | Source |
|---|---|---|
| errors | a tag the conversion could not write | each `error` under the level in `errors.txt` |
| refused | a tag whose closure reaches an errored tag, so it was not written | each `refused` line |
| left out | what the conversion dropped or changed; the map plays | each line of the level's section in `losses.txt` (Halo 3) |

A converted map with gaps is playable; the counts are what is missing from it.
A map that only left things out is expected and not a problem.

The Games page shows them by why in its **Left out** pane, what could not be
written first ([games.md](design/games.md)). `imports.list` groups them by tag
kind (the first word of the line: `bitm`, `shdr`, `effe`).

| Store file (`<data>/tags/<game>/`) | Read as |
|---|---|
| `levels/<stem>.toml` | converted (kind, source) |
| `errors.txt` | per level: `error` and `refused` lines |
| `losses.txt` | per level: `== <stem> ==` sections |
| `converter` | the converter version the store was imported under |
| `import.log` | the last run, map by map under `== <stem> ==`; its modification time is "last import" |

## Titles and groups

A map has the game's name, and is a level of the campaign, of multiplayer, or
neither: `b30` is
The Silent Cartographer, `010_jungle` is Sierra 117, `bloodgulch` is Blood
Gulch. `app/imports_titles.rs` holds a static table of the shipped maps and of
those that were downloaded for Halo 3 (`warehouse` is Foundry); a
stem it does not know reads as its prettified stem, in the group the store's
level entry says (`kind`), else by its shape (`a10`, `010_x` are missions),
else Other. The menus and shared resources (`ui`, `mainmenu`, `campaign`,
`shared`) are Other, whatever the store's entry says. `imports.list` gives
each map's `title` and `group`.

## Actions

| Method | Does | On the page |
|---|---|---|
| `imports.convert {game, source}` | Runs the installer over the source as the background job `install-content`: every map of it that is new or stale | **Convert**, **Update**, **Try again** |
| `imports.convert {…, force: true}` | The same, and every unit converts again (`Ark::force`, the `force` job parameter) | **Do all again** |
| `imports.convert {game, map}` | Converts that level and no other (`Ark::only`, the `levels` job parameter), again if it failed before | **Convert it**, **Try again**, **Convert it again** on a level |
| `imports.open {game, map}` | Opens the converted level from its tag store and Halo 2's shared maps (`App::open_store_level`) | **Open** |
| `imports.view {open, game, query, problems, map, log}` | Brings the Games page to the front, and sets what it shows: the first of that game's discs and folders, the search, only the games that need something, the level that is picked, the log | |
| `imports.list`, `imports.log` | The state, the gaps and the log | |

`shell.open {page: "imports"}` and `shell.panel {panel: "imports"}` open Games
too. `chain.layout {drawer: "imports"}` is refused: Games is a page, not a pane.

`imports.convert` is refused while another install runs, for a source up to
date without `force`, and for a game the disc folder holds no source of.
`games.convert` waits its turn instead. An install cannot stop part way. The
Map Pack and Halo 2 for Windows convert whole, and refuse a `map`.

`imports.view {log: true}` is refused for Campaign Evolved: it has no
conversion log, and an import's progress is `campaign-evolved.import.progress`.

The params and answers are in
[agent-api-workspace.md](agent-api/agent-api-workspace.md#imports).

## Not built

The loss list for Halo 1 (its converter records errors only), and a title for a
map the table does not know beyond its prettified stem (the scenario's own name
is not read).

## Campaign Evolved

`imports.list {game: "campaign-evolved"}` has the level that can be brought in,
e10, with the stage, counts, losses and errors of its import. The import uses
the discovered source container, or the one it is given, and the definitions
folder remembered in the data root
([Import details](../../games/campaign-evolved/import.md#studio-import)).

The definitions folder is the `haloce_evolved` schema JSON folder, which
contains `scenario.json` and `scenario_structure_bsp.json`. The Paks folder
holds assets and is refused as one. `campaign-evolved.definitions` reads and
sets it, and `H2_CAMPAIGN_EVOLVED_DEFS` names it for a run.

Listing what is in a container needs no definitions. The Games page's **Files**
pane shows the container, file and asset rows as they are indexed and decoded,
with errors beside what they are of, and filters by container, file kind and
state. Picking an asset opens a read-only source document, and **Inspect** loads
its fields on a worker. The same inventory is
[`campaign-evolved.scan.state` and `campaign-evolved.scan.asset.open`](agent-api/campaign-evolved.md).
