# Imports

Status: Built. Halo 1, Halo 3 and Campaign Evolved conversions listed per game and group on a page of the strip, with the running conversion's bar, gap counts by severity and the picked map's gaps by tag kind beside the list; Convert, Convert again and Open run the installer and Home's card open.
Code: `crates/apps/studio/src/app/imports.rs` (the reads and the actions), `app/imports_titles.rs` (titles and groups), `ui/imports_page.rs` (the page), `app/shell/view.rs` (`LinkPage::Imports`), `api/imports.rs` (`imports.*`), `app/content_sources.rs` (`content_install_with`), `app/jobs/install.rs`, `crates/apps/ark-install/src/lib.rs` (`Ark::force`). Tests: `app/imports_tests.rs`, `app/imports_titles.rs`, `ui/imports_page.rs`, `api/tests/imports_tests.rs`.
Switch: none.

**Content > Imports...** opens Imports as a page of the strip, one of it,
like Devices ([Pages and focus](frame.md#pages-and-focus)). It draws over
the whole work area, whatever the dock holds; a middle-click on its tab or
**Close page** takes it off the strip.

The page shows which Halo 1, Halo 3 and Campaign Evolved maps are in the tag store, which
failed and why, and what each conversion left out. Studio reads the files
under `<data>/tags/<game>/` for conversions run by `h2 import`, `h2 play`
or Studio (see [Halo 3 import](../../games/h3/import.md), "Console and log").

While a conversion runs, the footer's activity element shows it with the
other running work ([activity.md](activity.md)), and the stat line under the
page's head shows its share. A click on the activity element, while the
conversion leads it, opens the Imports page (`App::imports_task`); the page
shows the progress bar and the latest line of output.

```text
▣ Imports 37%  11 converted · 3 not converted   [Halo 1|Halo 3|Campaign Evolved]  [Search maps]   Problems only ◯
──────────────────────────────────────────────────────────────────────────────────────────────────────────────
[■■■■□□□□□□] Halo 3 (Xbox 360 disc) 37 %: 040_voi
 ▣ Sources and conversion     │ Sierra 117  010_jungle · 1,933 left out        [Open] [Convert again] [Open log]
                              │ ─────────────────────────────────────────────────────────────────────────────
 v Campaign (10)              │ 010_jungle · campaign · from disc
 ▌Sierra 117      010_jungle  │ Left out (1,933)
   The Storm      040_voi     │   > Shaders (1,800)
 > Multiplayer (10)           │   > Effects (133)
 > Other (2)                  │

with **Sources and conversion** picked, beside the list:
 Sources and conversion ─────────────────────────────────────────
 Converter h3.119 · last import 2026-12-11 15:46
 Halo 3 (Xbox 360 disc)    11/14 converted      [Convert]
 2,506 errors · 3 refused · 41,200 left out across 11 maps
```

The head runs across the page ([Page head](design-standards.md#page-head)):
**Imports**, then the game filter, search and **Problems only**. The
converted counts are the stat line under it, so the head holds still as
they change. Conversion progress sits under that. The maps by group
fill the list column on the left (a third of the page, 300 to 480 pt; 42 %
under 640 pt); a hairline parts it from the picked map's view on the right
(`drawer::beside`). The list's first row, **Sources and conversion**, shows
the game's converter, its sources with their Convert, and the gaps across
the maps; it is picked until a map is. Times are local.

Each map has one full-width selection target, including maps with no status
text. In a narrow list (under 22 lines wide) the stem and status move below
the title. Hover a shortened row to see its full text.

Select **Campaign Evolved** in the game filter. **Open pak…** opens one
`.utoc` or legacy `.pak`; **Open folder…** opens an installation's Paks
folder in the same background browser. The importable levels list on the
left; the list's first row, **Source browser**, shows the live inventory
beside it, with import progress kept visible under the head. The file
pickers open in the window only.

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
| refused | a tag whose closure reaches an errored tag, so it was not written | each `refused` line |
| left out | what the conversion dropped or changed; the map plays | each line of the level's section in `losses.txt` (Halo 3) |

A converted map with gaps is playable; the counts are what is missing from it.
Each row of the list and the **Sources and conversion** view count them by severity
(`2,506 errors · 3 refused · 41,200 left out across 11 maps`). **Problems
only** keeps the maps that are not converted, or have errors or refused tags;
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
"imports"}`, `shell.panel {panel: "imports"}`, the Content menu's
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
