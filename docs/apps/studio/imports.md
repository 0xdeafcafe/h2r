# Imports

Status: Built. Halo 1, Halo 3 and Campaign Evolved conversions listed per game and group on a page of the strip, with the running conversion's band, a state dot on each map, the game's sources and last conversion beside the list, and the picked map's failure, facts and gaps; Convert, Convert again and Open run the installer and Home's card open.
Code: `crates/apps/studio/src/app/imports.rs` (the reads and the actions), `app/imports_titles.rs` (titles and groups), `ui/imports_page.rs` (the page), `app/shell/view.rs` (`LinkPage::Imports`), `api/imports.rs` (`imports.*`), `app/content_sources.rs` (`content_install_with`), `app/jobs/install.rs`, `crates/apps/ark-install/src/lib.rs` (`Ark::force`). Tests: `app/imports_tests.rs`, `app/imports_titles.rs`, `ui/imports_page.rs`, `api/tests/imports_tests.rs`, `headless/imports_shots.rs` (the page in every state at 1440 x 900 and 1100 x 760).
Switch: none.

**File > Imports...** opens Imports as a page of the strip, one of it,
like Devices ([Pages and focus](frame.md#pages-and-focus)). It draws over
the whole work area, whatever the dock holds; a middle-click on its tab or
**Close page** takes it off the strip.

The page shows which Halo 1, Halo 3 and Campaign Evolved maps are in the tag store, which
failed and why, and what each conversion left out. Studio reads the files
under `<data>/tags/<game>/` for conversions run by `h2 import`, `h2 play`
or Studio (see [Halo 3 import](../../games/h3/import.md), "Console and log").

While a conversion runs, the footer's activity element shows it with the
other running work ([activity.md](activity.md)). A click on the activity
element, while the conversion leads it, opens the Imports page
(`App::imports_task`); the page's running band names what converts, its
share and the installer's latest line.

```text
▣ Imports                          [Halo 1|Halo 3|Campaign Evolved]  [Search maps]   Problems only ◯
─────────────────────────────────────────────────────────────────────────────────────────────────
11 converted · 3 not converted                                                       (stat line)
┃ Converting Halo 3 (Xbox 360 disc)                                                          37%
┃ ■■■■■■■■■■□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□□  040_voi
 ▣ Overview                   │ Sources ─────────────────────────────────────────────────────
 v Campaign (10)              │ Halo 3 (Xbox 360 disc)                                [Convert]
 ● Sierra 117       010_jungle│ 11 of 14 maps converted
 ○ The Storm         040_voi  │ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓░░░░░
 > Multiplayer (10)           │ Last conversion ─────────────────────────────────────────────
 > Other (2)                  │ Converter     h3.119
                              │ Last import   2026-12-11 15:46
                              │ Gaps          2,506 errors · 3 skipped · 41,200 left out across 11 maps
```

The head runs across the page ([Page head](design-standards.md#page-head)):
**Imports**, then the game filter, search and **Problems only**. The
converted counts are the stat line under it, exclusive so they add up to the maps (converted, out of date, failed, not converted; an out-of-date map still opens), so the head holds still as
they change. With multiple sources, the total counts each map once by
its code, while each conversion button counts all maps in its source.
The running band sits under that.

The maps by group fill the
list column on the left (a third of the page, 300 to 480 pt; 42 % under
640 pt); a hairline parts it from the picked map's view on the right
(`drawer::beside`). The list's first row, **Overview**, is picked until a
map is. Times are local.

Each map row has one full-width selection target and starts with a state
dot: green for converted, amber for out of date or converted with errors,
red for failed, accent on the map being converted, a ring for a map that
is not converted or is queued. After the title come two columns as wide as
the longest in the list, so they hold still from row to row: the status
(**Failed**, **Not converted**, **In this run**, the error and skipped counts; an out-of-date map shows only what differs, its amber dot says the rest)
and the map's code. In a narrow list (under 22 lines wide) the code and
status move below the title. Hover a row for its full text.

A group opens when the search or **Problems only** changes, so a match is
never behind a closed group; with no match the list says so and offers
**Clear filters**.

A game with no source and no map has no list, search or switch: the page is
one empty state with the folder Studio looked in and **Add Halo 3 source…**,
which picks the disc folder. When the folder already holds sources of other games it is not replaced: the state says so and its action is **Show disc folder**, which reveals it in the Finder.

## The overview

With no map picked, the pane beside the list answers what can be used and
what needs fixing.

| Part | Shows |
|---|---|
| Notice | **Nothing converted yet** while the store holds none of the sources' maps |
| **Sources** card | one block per source: its name, how many of its maps are converted, a bar of that share and its one command at the right, chosen by `source_action` from the installer's own state: **Convert** for a new source, **Update** for an out-of-date one, **Retry** (no map count) when the freshness check failed, **Convert again** (with `force`) for one the installer calls up to date, since it refuses a plain convert. The label, the `force`, the line under the button and the overview and failed-map buttons all read that one state; **Convert** and **Update** are the primary verb. While it converts its block says so and its command is off, with the reason |. A failed conversion adds **Show source**, which reveals the source in the Finder
| **Needs attention** card | the maps `MapRow::is_problem` names (failed, errors, skipped tags, out of date, not converted): one test for this list, the Problems switch and the counts. Worst first, each a row that picks the map; the first eight, then **Show all N** grows the list in place and **Show fewer** folds it back; it leaves the filter alone, and the search narrows it with the list beside it. It stays visible when every map failed, and hides only when nothing is converted and the only problems are maps still waiting |
| **Last conversion** card | the converter version, when the last import ended and the gaps across the maps |

The running band is the same for every conversion: a rail and the soft
accent fill, what converts (**Converting Halo 3 (Xbox 360 disc)**) and its
share at the right, one bar across the width (a sweep while the share is
unknown) and under it **Now:** the map in progress by its title and stem. It counts no maps: the installer's gauge has no stated unit, so only the percentage shows.
The stat line keeps the last
run's results as **last run: 12 converted**; the maps of the source show
the one converting and the rest **In this run** (the installer does not say which finished). A refused command (the last
refusal, or a failed import) is a red band under it with **Dismiss**.

## The picked map

The pane opens with the map's picture (its loading screen when the game's
files give one, else the game's poster), its name large, its code, group
and source, and a verdict that answers whether it can be used: **Ready to
open**, **Opens, but 4 tags could not be converted**, **Won't open: the
conversion failed**, **Not converted yet**, or out of date. Under it the
commands; the next valid step is the primary verb, **Open** once the map is
converted, else **Convert**.

A map cannot convert alone: the converters work per source. The command
says what it converts (**Convert disc (14 maps)**, **Update disc**,
**Convert disc again (14 maps)**) and a line under it says what converts: all maps for a source the installer calls up to date, the out-of-date and new ones for **Update**.

A failed map shows a band with what is missing and what to do (the source
holds no level geometry; the converter could not write a shader) and the
raw lines folded under **Technical details**. Then the gaps, split by what
they mean: **Missing** (tags that could not be converted; open) and **Looks
different** (dropped or changed on purpose; folded), each heading with its
count and meaning beside it, grouped by tag kind.

Select **Campaign Evolved** in the game filter. The importable levels list on the
left; the list's first row, **Source browser**, shows the live inventory
beside it, under the source commands **Open pak…** (one `.utoc` or legacy
`.pak`), **Open folder…** (an installation's Paks folder, in the same
background browser), **Definitions…** and **Import weapons and player**.
Import progress is the running band under the head. The file pickers open in
the window only.

**Definitions…** remembers the external tag definitions folder in Studio's
data root and reloads the open source. Choose the `haloce_evolved` schema
JSON folder, which contains `scenario.json` and `scenario_structure_bsp.json`.
The Paks folder holds assets and is refused as a definitions folder.

Browsing package paths needs no definitions. The same validated setting is
available through `campaign-evolved.definitions`.

Container, file and asset rows appear as indexing and
decoding progress, with errors beside the affected entries. Search and
**Problems only** filter errors. Container, file-kind and state filters narrow
the list; on-demand assets have their own state filter. Picking an asset opens
a read-only source document, and **Inspect** loads its fields on a worker.

The browser shows processed progress while loading, then ready, on-demand
and error counts. Studio reads tag definitions from `H2_CAMPAIGN_EVOLVED_DEFS`; the same
inventory and on-demand reads are available through
[`campaign-evolved.scan.state` and `campaign-evolved.scan.asset.open`](agent-api/campaign-evolved.md).

## State of a map

A row is one stem of the disc folder's sources and the store's levels. Its
`state` is the first that holds:

| State | When |
|---|---|
| `converting` | its source's install runs (`content.sources` `installing`); the whole source converts together |
| `failed` | `errors.txt` names errors or a refusal for the level and the store has no entry for it |
| `stale` | the store has its entry but its source is out of date against the converter (`content.sources` `stale`: the converter's version, a source's identity) |
| `converted` | the store has `levels/<stem>.toml` |
| `not_converted` | the folder holds the map and the store neither has it nor names an error |

A converted map shows its title, stem and any gap counts. Other rows show
the conversion state before the counts.

## State of a source

The list has one row per kind of source, not per folder: the installer's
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
| refused (shown as **skipped**) | a tag whose closure reaches an errored tag, so it was not written | each `refused` line |
| left out | what the conversion dropped or changed; the map plays | each line of the level's section in `losses.txt` (Halo 3) |

A converted map with gaps is playable; the counts are what is missing from it.
Each row of the list and the overview count them by severity
(`2,506 errors · 3 skipped · 41,200 left out across 11 maps`). **Problems
only** keeps the maps that are not converted (a converting map is not a problem), out of date, or have errors or skipped tags;
a map that only left things out is expected and not a problem.

The picked map's gaps list under **Errors** and **Left out**, grouped by tag
kind (the first word of the line: `bitm`, `shdr`, `effe`, shown as Bitmaps,
Shaders, Effects) and folded closed; each group lists up to 200 gaps, wrapped,
and counts the rest.

| Store file (`<data>/tags/<game>/`) | Read as |
|---|---|
| `levels/<stem>.toml` | converted (kind, source) |
| `errors.txt` | per level: `error` and `refused` lines |
| `losses.txt` | per level: `== <stem> ==` sections |
| `converter` | the converter version the store was imported under |
| `import.log` | the last run, map by map under `== <stem> ==`; its modification time is "last import" |

## Titles and groups

The list shows the game's name of a map, with the file stem beside it, under
**Campaign**, **Multiplayer** and **Other** (closed at first): `b30` is
The Silent Cartographer, `010_jungle` is Sierra 117, `bloodgulch` is Blood
Gulch. `app/imports_titles.rs` holds a static table of the shipped maps; a
stem it does not know reads as its prettified stem, in the group the store's
level entry says (`kind`), else by its shape (`a10`, `010_x` are missions),
else Other. The menus and shared resources (`ui`, `mainmenu`, `campaign`,
`shared`) are Other, whatever the store's entry says. `imports.list` gives
each map's `title` and `group`.

## Actions

| Control | Does | Method |
|---|---|---|
| **Convert** / **Update** (a source) | runs the installer over the source, the background job `install-content`: every map of it that is new or stale | `imports.convert {game, source}` |
| **Convert again** (a source all converted, or a converted map) | the same with `force`: every unit converts again (`Ark::force`, the `force` job parameter) | `imports.convert {…, force: true}` |
| **Convert** / **Update** (a map) | converts the source that holds the map; one conversion converts every map of its source that needs it | `imports.convert {game, map}` |
| **Open** | opens the converted level from its tag store and Halo 2 shared maps (`App::open_store_level`); the Imports page stays in the strip | `imports.open {game, map}` |
| **Open log** | the picked map's last conversion log, beside the list in place of its gaps; **Back to gaps** returns | `imports.view {log: true}` |
| the page | opening it, the game, search, Problems only, the picked map | `imports.view {open, game, query, problems, map}`, `imports.list`, `imports.log` |

`imports.view {game: "campaign-evolved"}` selects Campaign Evolved
([Campaign Evolved](#campaign-evolved)). `log: true` is refused there: the
game has no conversion log, and an import's progress is
`campaign-evolved.import.progress`.

`imports.view {open: true}` brings the page to the front, opening it in the
strip the first time; `{open: false}` closes it. `shell.open {page:
"imports"}`, `shell.panel {panel: "imports"}`, File →
**Imports...**, a Halo 1 map's **Show Imports** card and the footer's
activity element reach the same page. `chain.layout {drawer: "imports"}`
is refused: Imports is not a drawer tab.

Convert is refused while another install runs, for a source up to date
without `force`, and for a game the disc folder holds no source of. An
install cannot stop part way. A map is not converted alone: the converters
work per source, and skip every map already stamped under the current
converter.

## Methods

Documented with their params and answers in
[agent-api-workspace.md](agent-api/agent-api-workspace.md#imports).

## Not built

A Halo 1 or Halo 3 conversion of one map alone, a per-map stale state from the converter's own
stamp (a source's state stands for its maps), the loss list for Halo 1
(its converter records errors only), and a title for a map the table does
not know beyond its prettified stem (the scenario's own name is not read)
are not built.

## Campaign Evolved

Choose Campaign Evolved in the game filter, then select E10 and choose
**Import**. Studio uses the discovered source container, or asks for it,
and asks for the definitions folder on the first import. The folder is
remembered in the selected data root. The same list and picked-map view
show the background stage, counts, losses and errors, and offer **Open**
after completion. The current importer supports E10.
[Import details](../../games/campaign-evolved/import.md#studio-import)

## Picked map commands

**Open** and **Convert** keep their places on every map; only the emphasis (the primary look goes to Open on a map that opens, else to Convert) and whether Open is enabled change. A failed map adds **Show source**. The header counts maps exclusively: **up to date**, **out of date**, **failed**, **not converted**. A list row for an out-of-date map with errors reads **Out of date · 4 errors**. The running band's **Now:** line matches the job's own source as well as the stem. The Campaign Evolved pickers stay enabled; in a headless draw, pressing one says that pickers open in the window only. The installer reports no per-map progress, so the maps of a running source read **In this run**.
