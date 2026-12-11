# Imports

Status: Built. Halo 1 and Halo 3 conversions listed per map, with the running conversion, the last error and the gaps; Convert, Convert again and Open run the installer and Home's card open.
Code: `crates/apps/studio/src/app/imports.rs` (the reads and the actions), `ui/imports_dialog.rs` (the dialog), `api/imports.rs` (`imports.*`), `app/content_sources.rs` (`content_install_with`), `app/jobs/install.rs`, `crates/apps/ark-install/src/lib.rs` (`Ark::force`). Tests: `app/imports_tests.rs`, `api/tests/imports_tests.rs`.
Switch: none.

**Content > Imports...** answers one question: which Halo 1 and Halo 3 maps
are in the tag store, which are not, which failed and why. It reads what the
converters leave under `<data>/tags/<game>/` (see
[Halo 3 import](../../games/h3/import.md), "Console and log"), so a conversion
`h2 import`, `h2 play` or Studio ran all show alike. It has no state of its
own besides which tab is open.

```text
Imports                                       [ Halo 1 | Halo 3 ]
Converter h3.12 · last import 2026-12-11 14:03 UTC
11 converted · 0 stale · 1 failed · 4 not converted
Halo 3 (Xbox 360 disc)   [Out of date]  [Update]
  ▓▓▓▓▓░░░░ riverworld: structure BSP        (while it runs)
[search]  [ ] Problems only
  riverworld        Converted   3 gaps       <- click: gaps and actions
  guardian          Failed
  ...
  guardian   multiplayer       [Open] [Convert]
  Last error: scnr halo3\levels\guardian: not imported: the disc lacks it
  error: ...   left out: ...
[Open the log] [Read again] [Close]
```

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

**Gaps** are what the conversion named for the map: each error under its
level in `errors.txt`, each tag the level's closure refused, and each loss in
`losses.txt` (Halo 3: what a conversion leaves out or changes). A converted
map with gaps is playable; the count is what is missing from it.

| Store file (`<data>/tags/<game>/`) | Read as |
|---|---|
| `levels/<stem>.toml` | converted (kind, source) |
| `errors.txt` | per level: `error` and `refused` lines |
| `losses.txt` | per level: `== <stem> ==` sections |
| `converter` | the converter version the store was imported under |
| `import.log` | the last run, map by map under `== <stem> ==`; its modification time is "last import" |

## Actions

| Control | Does | Method |
|---|---|---|
| **Convert** / **Update** (a source) | runs the installer over the source, the console job `install-content`: every map of it that is new or stale | `imports.convert {game, source}` |
| **Convert again** (a source up to date, or a converted map) | the same with `force`: every unit converts again (`Ark::force`, the `force` job parameter) | `imports.convert {…, force: true}` |
| **Convert** (a map) | converts the source that holds the map; one conversion converts every map of its source that needs it | `imports.convert {game, map}` |
| **Open** | opens a converted map as Home's card does (`App::open_content`) | `imports.open {game, map}` |
| **Open the log** | the Console on the last install's log | `imports.view {log: true}` |
| the list and the dialog | the tab, search, Problems only, the picked map | `imports.list`, `imports.log`, `imports.view` |

Convert is refused while another install runs, for a source up to date
without `force`, and for a game the disc folder holds no source of. An
install cannot stop part way. A map is not converted alone: the converters
work per source, and skip every map already stamped under the current
converter.

## Methods

Documented with their params and answers in
[agent-api-workspace.md](agent-api/agent-api-workspace.md#imports).

## Not built

A conversion of one map alone, a per-map stale state from the converter's own
stamp (a source's state stands for its maps), and the loss list for Halo 1
(its converter records errors only) are not built.
