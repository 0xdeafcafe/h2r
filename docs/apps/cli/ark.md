# h2 ark

Status: Built. Detection, the full-screen picker, the installs, and the same scan and installs in Studio's Home.
Code: `crates/extensions/game-core/src/ark_stamp.rs` (the stamp), `crates/apps/cmd-ark/src/lib.rs` (`scan`, `Scan::fingerprint`, `Kind::slug`), `run.rs` (flags, `Installer`), `ui.rs` (the screen); the installs in `crates/apps/ark-install/src/lib.rs` (`Ark`, the finishing steps) and `prepare.rs` (the converters); the command and the look before a launch in `crates/apps/cli/src/ark_cmd.rs`. Tests: `crates/apps/cmd-ark/src/tests.rs`, `ui_tests.rs`, `crates/apps/ark-install/src/lib.rs`.
Switch: `H2_DISC` names the default folder.

`h2 ark` installs what is in the disc folder. Studio's Home shows the same
scan, one section per game, and installs from it with the same installer
([home.md](../studio/home.md)). `scan(dir)` lists every source in
`dir` and its immediate subfolders by contents, never by file name, so a disc
renamed `halo3.iso` is still the Halo 1 disc. `Scan::fingerprint()` hashes each
source's kind, path, size and mtime (FNV-1a, stable across runs), so `h2 play`
can ask only when the folder changed.

## Command

`h2 ark [--disc DIR] [--list] [--yes] [--only GROUPS]`

| Flag | Meaning |
|---|---|
| `--disc DIR` | The folder to scan. Default: the folder of `H2_DISC` (the path itself when it is a folder), else the repo's `disc/` |
| `--list` | Print what was found and each source's status; no screen |
| `--yes` | Install every supported source that is new or stale; no screen |
| `--only a,b` | Install only these groups that the folder holds; no screen. Groups: `halo1` (Xbox, PC, CE), `halo1-xbox`, `halo1-pc`, `ce`, `halo2` (disc, Map Pack, DLC), `mappack`, `dlc`, `halo3` |

With stdout not a terminal, `--list` is implied unless `--yes` or `--only` is
given. Without a flag, on a terminal, the picker opens.

## The screen

A Halo ring turning in 3D around a block "2r" (`crates/apps/cmd-ark/src/ring.rs`:
a shaded band with a z-buffer, so the near half passes in front of the
glyph; cyan inner face, blue hull; 20 frames a second, and dropped on
terminals under 30 rows). Then one section per game (Halo 1, Halo 2,
Halo 3), each with its own two-line mark. One row per kind of source:
two folders of Custom Edition maps are one row. Rows:

| Row | Shown as |
|---|---|
| Halo 2 disc, Map Pack, h2x DLC | automatic; `✓ installed` when up to date. Enter installs the ones not up to date |
| Halo 1 Xbox disc, Halo PC levels, Custom Edition maps, Halo 3 disc | a checkbox, the size, the map count and `new`, `stale` or `up to date`. New and stale rows start ticked |
| Halo 2 Vista maps | `not supported yet`, never ticked |
| Unknown files | dimmed at the bottom, with the reason |

| Key | Action |
|---|---|
| up, down (`k`, `j`) | Move over the checkbox rows |
| space | Toggle the row |
| `a` | Tick all checkbox rows; again, clear all |
| enter | Install what is ticked |
| `q`, esc | Quit |

While installing, the screen shows a gauge per picked item and a log pane; keys
do nothing until the run ends, then any key quits. A gauge fills on the
installer's `Progress` events, and a converter that reports none jumps to full
when the item is done.

`ui::render` is a pure function of `ui::State`; `State::key` and
`State::apply` are the only changes, and the tests draw it on ratatui's
`TestBackend`.

## Installs

`cmd_ark::Installer` (`state`, `install`) is implemented by
`ark_install::Ark`, a crate of its own because the installs link the disc
readers: `h2 ark`, `h2 package prepare` (its converters,
`ark_install::prepare`) and Studio's Home (the `install-content` job) all run
it. `ark_install::opts_for` maps the picks to `prepare::Opts`: Halo 1 Xbox, PC
and CE run the Halo 1 import (`halo1`), the Map Pack runs the Map Pack install
(`map_pack`), Halo 3 the Halo 3 import (`halo3`), and the Halo 2 disc and the
h2x DLC run the store extract first.

Status comes from a dry run of each
converter (`prepare::look`): converted and unchanged is `up to date`,
converted and changed is `stale`, otherwise `new`. The Halo 2 disc and DLC
read the store's plan (`store_prepare::plan_only`): nothing to extract over
an extracted store is `up to date`, a plan over one is `stale`, no store is
`new`. The three Halo 1 kinds share one status.

## Finishing

After an install succeeds, ark runs the work that depends only on the disc
imports, so a launch does not (`ark_install::finish`). Each step stores its
result where the launch reads it, and the stamp `<data>/ark-stamp.toml`
(`game_core::ark_stamp`) holds the inputs hash each step was built from.

| Step | Stored result | Inputs hashed | Launch reads it in |
|---|---|---|---|
| store levels | `<data>/ark/store-keys.txt`, the tag store's key index (`boot::store_status::build_levels_index`) | the store's `extract.toml` and its level manifests (`<store>/<game>/levels/*.toml`, `ark_stamp::level_manifests`) | `store_status::level_serve` (no store scan) |
| bot nav meshes | `<data>/bots/<map>.<bsp>.bots` for the disc's multiplayer maps (`cmd_drive::bots_nav::build_all`) | the store's `extract.toml`, `bots::cache::GENERATOR` | the bots' map load; the in-game worker (`bots_nav_auto`) builds only a requested map whose file is missing or stale |
| game variant port | the variant store's `ported/` (`game_variants::port::port_for_ark`) | the save files' names, sizes and times, `PORT_VERSION` | `game_variants::install` opens the store |

A step runs when its stamped hash differs from the current inputs and is
stamped when it succeeds; one that stops is a line and stays pending. At
launch nothing is computed: with a matching stamp the stored results load; with
a mismatch they load as they are and `ark_stamp::ark_pending(data)` names the
pending steps for the pre-boot ark line (`package_prepare::before_boot`). A
missing result means the feature runs with nothing: no store levels served
(a warning names the missing index, since a requested store level then
falls back to the main menu), no saves ported (said once, at debug).
`h2 import halo1|halo3` runs the levels step itself when it finishes
(`ark_stamp::refresh_levels`, called from the CLI), so an import is served
at the next launch without `h2 ark`. The nav worker is the exception:
it stays in the game for maps ark does not build (Studio package maps, mod
maps, store levels, Map Pack maps; `H2_BOTS_NAV_AUTO=0` turns it off). The
pre-boot `ark:` line (`package_prepare::ark_line`) names the pending steps.

The map stage (`packages::prepare_maps`) and the new-maps offers
(`new_maps::install_at_boot`) stay at launch: Studio edits and Live mods
change their inputs, and they are keyed.

## How it works

| Source | Found by | Kind | Status |
|---|---|---|---|
| `.iso`, Map Pack layout | `/demos/dlc/<8 hex>/` packages with `ContentMeta.xbx` and maps (`xiso::mappack::is_map_pack`), checked first | `MapPack` | Supported |
| `.iso`, XBE title `4D530064` | `default.xbe` certificate | `Halo2Xbox` | Supported |
| `.iso`, XBE title `4D530004` | `default.xbe` certificate | `Halo1Xbox` | Supported |
| `.iso`, `default.xex` | first `/maps/*.map` reads `head`, cache version 11 | `Halo3Xbox` | Supported |
| folder of `.map`, `daeh` v`7` | cache version (`h1_map::PC_RETAIL_VERSION`) | `Halo1Pc` | Supported |
| folder of `.map`, `daeh` v`0x261` | cache version (`h1_map::CE_VERSION`) | `Halo1Ce` | Supported |
| folder of `.map`, `daeh` v`8`, build `02.09.27.09809` | `map::build::BUILD_STRING` at `0x120` | `Halo2XboxDlc` | Supported |
| folder of `.map`, `daeh` v`8`, other build | build string differs | `Halo2Pc` (Vista) | Unsupported |

A folder holding maps of two kinds gives one `Source` per kind. A source's
`maps` are lower-case file stems; a map folder's `bytes` is the maps' total
and its `mtime` the newest map's.

## On launch

`h2 play`, `run` and `serve` look at the disc folder (the folder of the game
disc) before they boot, through `package_prepare::before_boot` ->
`ark_cmd::on_launch`. The look never converts. The pure parts are in
`cmd_ark::prompt`.

| Step | What happens |
|---|---|
| Scan | `scan(folder)`, then `Scan::fingerprint()` |
| Compare | `<data>/ark.toml` (`fingerprint = "<16 hex>"`, `data` is the run's data root) holds the last answered fingerprint. Equal: silent |
| Pending | add-on sources (Halo 1 Xbox, PC, CE; Halo 3) that are `new` or `stale`, or a boot note (the Halo 2 store out of date, N maps not converted). None: silent |
| Terminal (stdin and stderr) | prints `Found Halo 3 (halo3.iso), not installed. Set up now? [y/N]`. `y` opens the picker with the pending rows ticked, then the boot goes on. `N` or Enter skips. Either answer records the fingerprint |
| No terminal, or the prompt off | one line per source, `found <label> (<path>): not installed; run `h2 ark``, and one line for the notes, `Halo 2 store out of date, 11 maps not converted; run `h2 ark` (the game starts with what is there)`. Nothing is recorded, so it repeats until `h2 ark` runs |

It asks again only when the fingerprint changes: a new ISO, a new or touched
map, a new Custom Edition folder. The notes line replaces the old `store:` and
`packages:` lines, which named `h2 package prepare`; on a terminal the question
replaces it. `--ark` (on `play`, `run` and `serve`) skips the question and installs every source new or changed, the same as `h2 ark --yes`, then records the fingerprint and boots. `--no-ark-prompt` and `H2_ARK_PROMPT=0` skip the question and
leave the log lines (lab, CI). The Halo 2 disc row of the picker runs the store
extract. Tests: `cmd_ark::prompt::tests`.

## Rules and limits

- `.iso` and `.map` files that match no row go in `Scan::unknown` with the
  reason (not an Xbox image, other title ID, unknown cache version, a Halo 1
  Xbox or Halo 3 map outside its disc). Other file types are ignored.
- The Halo 3 disc is found by layout and map header; its XEX title ID is not read.
- Unknown files are not in the fingerprint.

## Related

[Halo 1 import](../../games/h1/assets/map-format.md) · [Halo 2 map header](../../formats/map/map-format.md)
