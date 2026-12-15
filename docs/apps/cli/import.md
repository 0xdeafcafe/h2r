| Halo 2 Vista | none (the picker, `--yes`, at start) | the `halo2-vista` converter: each Vista campaign or multiplayer map the store lacks, over the Halo 2 store ([In the product](../../formats/map/vista-import.md#in-the-product)) | its converter version, a map's name, size or header checksum, or a Vista shared cache changed |
# h2 import

Status: Built. One import per source, the picker, and the import `h2 play` does at start.
Code: `crates/apps/cli/src/import_cmd.rs` (arguments and launch), `crates/apps/cmd-import/src/schedule.rs` (parts and progress), `crates/apps/ark-install/src/discovery.rs` (snapshot), `crates/apps/ark-install/src/lib.rs` (probes and finishing), `crates/apps/ark-install/src/prepare.rs` (converters), `crates/apps/ark-install/src/vista.rs` (the Vista converter), `crates/extensions/game-core/src/finish_stamp.rs` (stamp). Tests: `import_cmd::tests`, `cmd_import::schedule::tests`, `ark_install::discovery::tests`, `ark_install::vista::tests`, `workspace::convert_tests`.
Switch: `H2_DISC` names the default folder; `--no-import`, `H2_IMPORT=0` skip the import at start ([switches](../../runtime/switches.md)).

`h2 import` is the one way disc content gets into the data root. Every source
is one **part**, and a part imports only what is stale and does nothing when it
is current:

| Part | `h2 import` word | What runs | Stale when |
|---|---|---|---|
| Halo 2 | `halo2` | the tag extract into `<data>/tags` (`store_prepare::prepare`, as `h2 tags extract --update`: only what moved) | a map file, the extractor version or a group's layout changed; never extracted is `new` |
| Map Pack | `halo2` | the `map-pack` converter | its converter version or disc changed |
| Halo 1 | `halo1` | the `halo1` converter: the tag store import (`h2 import halo1`) | `h1_import::import::converter_version()` (the asset, object and `LEVEL_CONVERTER` versions) or a source changed |
| Halo 3 | `halo3` | the `halo3` converter: the tag store import | `h3_store_import::CONVERTER` or the disc changed |

A converter's staleness is its own stamp (`<data>/packages/stamps/<package>.toml`,
`workspace::pending`): each unit's key covers the converter's version, the
input's identity and the unit's own key, so raising any source's version makes
every unit of it stale and the next import converts them again. A part is
`new` when none of its units to convert was converted before (no stamp line,
no output in place: `Converted::again` is zero), else `stale`. The Halo 2
extract is first, since the Vista maps, Halo 1 and Halo 3 read its store.

A stopped import (Ctrl-C, a crash, the game closed) keeps what it finished,
and the next one converts only the rest:

| Part | Kept | Where |
|---|---|---|
| Halo 3 | each map, stamped as its own import ends | `h3_import_package::convert_batches`, [Prepare](../../games/h3/import.md#prepare) |
| Halo 1 | each level: the store records each source as it finishes, under the converter version written as the run starts; the next run skips those sources | `Store::forget_sources`, [asset-store.md](../../games/h1/asset-store.md), "Import CLI" |
| any converter | each unit `done` reports: its stamp line is written then, whole, through a temporary file | `workspace::convert`, `Stamp::write` |

After its last commit each store import removes the tag versions it
superseded and the temporary files of stopped writes
([asset-store.md](../../games/h1/asset-store.md), "Sweeping old variants").

## Command

| Form | Does |
|---|---|
| `h2 import` | scans the disc folder and opens the picker (below); `--list` prints it, `--yes` imports every part that is new or stale, no screen |
| `h2 import halo2 [iso] [--data DIR] [--no-mappack]` | the Halo 2 extract and the Map Pack, each only if stale |
| `h2 import halo1 ...`, `h2 import halo3 ...` | one source, with its own options (`--ce`, `--map`, `--force`, `--dry-run`, ...); a source already imported under the current converter is skipped ([Halo 1](../../games/h1/asset-store.md), [Halo 3](../../games/h3/import.md)) |
| `h2 import campaign-evolved [e10] [--data DIR]` | install the E10 stand-in; `--container FILE --definitions DIR` installs the [Campaign Evolved source scenario preview](../../games/campaign-evolved/import.md#source-scenario) |
| `h2 tags extract [--out REPO]` | the raw extractor; `REPO` defaults to `<data>/tags` |

`h2 import [--disc DIR] [--list] [--yes]`: `--disc` is the folder to scan
(default: the folder of `H2_DISC`, the path itself when it is a folder, else the
repo's `disc/`). With stdout not a terminal, `--list` is implied unless `--yes`
is given.

## At start

`h2 play`, `run` and `serve` import before they boot, with no question and no
flag (`package_prepare::before_boot` -> `import_cmd::at_start`): the disc folder
is scanned, every part it holds that is `new` or `stale` runs, and one
`import: <part>: ...` line per part says `up to date`, `imported` or why it
failed. The lines are the picker's log rows (`cmd_import::log::plain`, see
[Log](#log)). A failure is a line; the game starts with what is there. The converters
a run leaves out (`--no-mappack`, `--no-halo1`, `--no-halo3`, or `H2_MAPPACK=0`,
`H2_HALO1=0`, `H2_HALO3=0`) are not run; `--no-import` or `H2_IMPORT=0` skips
the import whole (lab, CI).

Direct `h2 play --level incursion` with its private native Director checks only
the Halo 2 base store and refreshes the installed level index when stale
(`import_cmd::incursion_at_start`). It skips sibling imports, deferred map
conversion, all-map bot navigation and variant preparation. The same import
skip switches leave the store and index untouched. The host still prepares
its Open squad kit from the installed store and uses the selected sandbox.

A stale Halo 3 map (multiplayer or campaign) whose level entry is in place
does not hold up the boot: the start leaves it for after boot
(`Defer::Stale`), says which in one `import: halo3:` line, and converts it in
the background while the game runs, multiplayer maps first and a picked level
before all ([Halo 3, After boot](../../games/h3/import.md#after-boot)).
This happens only with `H2_IMPORT_LATER=1`; unset, they convert before boot. `h2 import` and
`h2 package prepare` always convert every stale map.

Studio starts its editor game from installed content. For a lab run targeting
a Halo 2 disc level, `play_cmd.rs` checks the disc headers and leaves Halo 1
and Halo 3 conversion to runs that need them. Halo 2 and Map Pack preparation
still follow the selected switches. A menu launch or a request for a level
outside the disc keeps the full source scan.

### Discovery and execution

The CLI and Studio use `ark_install::discovery::Snapshot`. Registered
finders classify each disc and loose map from one folder read. The picker
lists paths in order. Studio groups the same sources by game and edition.

An explicit base disc takes precedence over the first matching path.

The Halo 3 converter uses the selected disc in both its probe and its
write, including a renamed image in a subfolder. The Vista converter uses
the first folder of Vista maps (`Snapshot::halo2_vista`), or the row Studio
picked. The other converters look
beside the base disc. The installer rechecks inputs before writing from an
open picker and asks for a refresh on a change.

A failed probe appears as **probe failed**. Automatic launch and `--yes` report the
failure and continue to independent parts. If the base is current,
`--yes` retries pending finishing steps without rerunning a converter.

A failed conversion waits for a changed input, a new converter key or a
forced run. If the failed conversion left usable output and that output
disappears, the next prepare retries the unit. Explicit picks reach the
converter even when the part looks current.

## Picker

The screen takes the look of Halo 2's Xbox menus (`ui::hue`):

| Element | Look |
|---|---|
| Ground | deep navy, `#040814`, the whole terminal |
| Text | cool cyan-blue, `#7fc4ff`; secondary text dim blue, `#3d638c` |
| Headings | UPPERCASE and letter-spaced (`ui::spaced`: `H A L O   2`), a thin rule under each |
| Focused row | a soft blue band (`#163d6b`) the full width, white-blue text (`#e8f4ff`), `▸` |
| Panes | corner brackets (`┌─`, `─┐`, `└─`, `─┘`) and a thin top rule with the heading, no boxes |
| Progress row | the name left, a thin bar (`━` done, `─` to go), the percent right |
| Footer | a rule, then the keys bright and what they do dim |

A Halo ring turning in 3D around a block "2r" (`crates/apps/cmd-import/src/ring.rs`:
a shaded band with a z-buffer, so the near half passes in front of the
glyph; cyan inner face, blue hull; 20 frames a second, and dropped on
terminals under 30 rows). Then one section per game (Halo 1, Halo 2,
Halo 3), each with its own two-line mark. One row per kind of source:
two folders of Custom Edition maps are one row. Rows:

| Row | Shown as |
|---|---|
| Halo 2 disc, Map Pack, h2x DLC | automatic; `✓ installed` when up to date. Enter imports the ones not up to date |
| Halo 1 Xbox disc, Halo PC levels, Custom Edition maps, Halo 2 Vista maps, Halo 3 disc | a checkbox, the size, the map count and `new`, `stale` or `up to date`. New and stale rows start ticked |
| Unknown files | dimmed at the bottom, with the reason |

| Key | Action |
|---|---|
| up, down (`k`, `j`) | Move over the checkbox rows |
| space | Toggle the row |
| `a` | Tick all checkbox rows; again, clear all |
| enter | Import what is ticked |
| `q`, esc | Quit |

While importing, the screen shows a progress row per picked item and the log
(below). A row fills on the installer's `Progress` events, and a converter that
reports none jumps to full when the item is done. Only the log's keys work
until the run ends; then any other key quits.

| Key (importing, done) | Action |
|---|---|
| PgUp, PgDn | Scroll the log 10 lines |
| up, down | Scroll one line |
| Home, End | The top; back to following the tail |

`ui::render` draws `ui::State` and records only how far the log can scroll
(`State::scroll_max`, which depends on the width); `State::key` and
`State::apply` are the only changes, and the tests draw it on ratatui's
`TestBackend`. The screen drives the same per-source import: `cmd_import::Installer`
(`state`, `install`) is implemented by `ark_install::Ark` over `ark_install::Import`, which `h2 import
halo2` and the import at start use too. A kind maps to its part (`Part::of`:
`Halo2Xbox` and `Halo2XboxDlc` to Halo 2, `MapPack`, `Halo2Vista` to Halo 2 Vista, `Halo1Xbox|Pc|Ce` to Halo 1,
`Halo3Xbox` and `Halo3XboxDlc` to Halo 3); its state is that part's staleness; a picked part runs
`Work::import`, which is the converter's own skip-what-is-current.

## Log

Every line a converter says reaches the installer's `progress` as one `Log`
event: a converter never prints (`workspace::Converter::convert` takes the
run's `say`), so nothing writes into the screen behind its back. The log keeps
one line per entry (`State::push_log` splits an entry at its newlines), and
`log::rows` shapes each for show:

| Raw line | Shown as |
|---|---|
| `halo3: chill: bitmaps new 3 ...` | the leading lower-case `word: ` tokens (at most two) as a dim prefix, `halo3 · chill`, then the message |
| leading spaces after the prefix | kept as an indent |
| a long message | wrapped at spaces, every later line hanging under the message's first column (`log::wrap`) |
| `key: text; key: text; ...`, every item `key: text` | a headline, `objects: 68 items (keys in the full log)`, then one row per distinct text, most frequent first: `text ×63`, or `key: text` when one item has it; past 12 texts, one `… N more kinds` row |

A `; ` list whose items have no `key: ` (a map's summary line) stays one row.

The screen's log follows the tail and scrolls (keys above). The full log,
every raw line whole with its keys, is `<data>/logs/import-<unix seconds>.log`
(`Installer::log_dir`, `log::Full`; one line per entry, each ending in a
newline), and the footer names it.

`h2 import --yes` prints the same rows (wrapped to the terminal's width when
stdout is one), writes the same full log and names it at the end. The import
at start prints them as `import: ` lines.

## Finishing

After an import, the work that depends only on the disc imports runs, so a
launch does not (`ark_install::Import::finish`; at start, when a disc is there and a step
is pending). Each step stores its result where the launch reads it, and the
stamp `<data>/finish-stamp.toml` (`game_core::finish_stamp`) holds the inputs hash
each step was built from.

| Step | Stored result | Inputs hashed | Launch reads it in |
|---|---|---|---|
| store levels | `<data>/finish/store-keys.txt`, the tag store's key index (`boot::store_status::build_levels_index`) | the store's `extract.toml` and its level manifests (`<store>/<game>/levels/*.toml`, `finish_stamp::level_manifests`) | `store_status::level_serve` (no store scan) |
| bot nav meshes | `<data>/bots/<map>.<bsp>.bots` for the disc's multiplayer maps (`cmd_drive::bots_nav::build_all`) | the store's `extract.toml`, `bots::cache::GENERATOR` | the bots' map load; the in-game worker (`bots_nav_auto`) builds only a requested map whose file is missing or stale |
| game variant port | the variant store's `ported/` (`game_variants::port::port_for_import`) | the save files' names, sizes and times, `PORT_VERSION` | `game_variants::install` opens the store |

A step runs when its stamped hash differs from the current inputs and is
stamped when it succeeds; one that stops is a line and stays pending. A missing
result means the feature runs with nothing: no store levels served (a warning
names the missing index, since a requested store level then falls back to the
main menu), no saves ported (said once, at debug). `h2 import halo1|halo3` runs
the levels step itself when it finishes (`finish_stamp::refresh_levels`, called
from the CLI). The nav worker stays in the game for maps the import does not
build (Studio package maps, mod maps, store levels, Map Pack maps;
`H2_BOTS_NAV_AUTO=0` turns it off).

The map stage (`packages::prepare_maps`) and the new-maps offers
(`new_maps::install_at_boot`) stay at launch: Studio edits and Live mods
change their inputs, and they are keyed.

## Detection

`scan(dir)` lists every source in `dir` and its immediate subfolders by
contents, never by file name, so a disc renamed `halo3.iso` is still the Halo 1
disc.

| Source | Found by | Kind | Status |
|---|---|---|---|
| `.iso`, Map Pack layout | `/demos/dlc/<8 hex>/` packages with `ContentMeta.xbx` and maps (`xiso::mappack::is_map_pack`), checked first | `MapPack` | Supported |
| `.iso`, XBE title `4D530064` | `default.xbe` certificate | `Halo2Xbox` | Supported |
| `.iso`, XBE title `4D530004` | `default.xbe` certificate | `Halo1Xbox` | Supported |
| `.iso`, `default.xex` | first `/maps/*.map` reads `head`, cache version 11 | `Halo3Xbox` | Supported |
| folder of `.map`, `daeh` v`7` | cache version (`h1_map::PC_RETAIL_VERSION`) | `Halo1Pc` | Supported |
| folder of `.map`, `daeh` v`0x261` | cache version (`h1_map::CE_VERSION`) | `Halo1Ce` | Supported |
| folder of `.map`, `daeh` v`8`, build `02.09.27.09809` | `map::build::BUILD_STRING` at `0x120` | `Halo2XboxDlc` | Supported |
| folder of `.map`, `daeh` v`8`, other build | build string differs | `Halo2Vista` (Vista) | Supported, over the Halo 2 store |
| folder of `.map`, `head` v`11` (an `h3x/`) | cache version (`h3_map::finder`) | `Halo3XboxDlc` | Supported, with the Halo 3 disc |

A folder holding maps of two kinds gives one `Source` per kind. A source's
`maps` are lower-case file stems; a map folder's `bytes` is the maps' total
and its `mtime` the newest map's.

## Rules and limits

- `.iso` and `.map` files that match no row go in `Scan::unknown` with the
  reason (not an Xbox image, other title ID, unknown cache version, a Halo 1
  Xbox map outside its disc). Other file types are ignored.
- Loose Halo 3 maps import with the Halo 3 disc: the shared maps they name
  come from it, and with no disc the Halo 3 import refuses, naming them
  ([Halo 3 import](../../games/h3/import.md#loose-maps)).
- The Halo 3 disc is found by layout and map header; its XEX title ID is not read.

## Related

[Halo 1 import](../../games/h1/assets/map-format.md) · [Halo 2 map header](../../formats/map/map-format.md)
