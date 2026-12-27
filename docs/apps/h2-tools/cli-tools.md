# The tools binary (`h2-tools`)

Status: Built. The Halo 1 importer, the map pack installer and the other offline commands listed under "Rules and limits" still run inside `h2`.
Code: `crates/apps/h2-tools/src/main.rs` (the command table), `crates/apps/cli/src/tools.rs` (`h2`'s forwarding), `crates/apps/cli-common/src/lib.rs` (what both share). Tests: `crates/apps/cli/src/tools.rs` (`tests`), `crates/apps/cli-common/src/lib.rs`, `crates/apps/h2-tools/tests/shader_all.rs` and each command's own `tests` module.
Switch: none.

`h2-tools` reads and writes map, tag, script and disc files in its own
process. Its scenario tools use placement and map transforms, and sound
export uses device-free codecs. `h2 <tool> ...` forwards the same words
and exit status. Commands that use `boot` or the local game session run in `h2`.

## How it works

`h2`'s `main` collects the words after the command name and asks
`tools::forwards` whether the command is a tool. If it is, `tools::run`
builds the process and replaces `h2` with it (`exec` on Unix; on Windows
it waits and exits with the tool's status), before `h2` does anything
else. The tool's standard streams, exit status and signals are therefore
its own, which `h2 rules lsp` and `h2 hs lsp` need: the editors start
them and talk to them over stdio.

Where `h2-tools` comes from (`tools::command`):

1. Under `cargo run` of the `cli` package (`cargo h2`): cargo sets
   `CARGO` and `CARGO_MANIFEST_DIR` for the program it runs, and the
   latter equals the directory `cli` was compiled from. `h2` then runs
   `cargo run -q --manifest-path crates/apps/h2-tools/Cargo.toml
   --bin h2-tools -- <words>`. It reads the build profile from the executable's
   Cargo directory for `dev`, `play` and `release`. Cargo rebuilds the tools
   when their inputs change.
2. Otherwise: `h2-tools` (`h2-tools.exe` on Windows) in the directory of
   the running `h2`, or of the file it links to. When neither has one, the
   command fails with `h2-tools not found next to <path to h2>`, followed
   by how to install it.

`h2-tools` itself (`crates/apps/h2-tools/src/main.rs`) is a plain table
from the command name to its module. Its command list is
`crates/apps/h2-tools/src/help_index.rs` (`h2-tools --help`, `h2-tools help
--all`), and each module declares its own `HELP`
([help.md](../cli/help.md)); `h2`'s list names the tools and points there.

## Interfaces

The commands `h2-tools` runs (`tools::TOOLS`):

| Command | Module in `crates/apps/h2-tools/src` |
|---|---|
| `rules check\|build\|run\|sim\|caps\|builtin\|settings\|lsp\|editors` | `rules_cmd.rs`, `rules_lsp.rs`, `rules_editors.rs` |
| `variants port\|migrate\|from-script` | `variants_cmd.rs` |
| `package check\|build` | `package_cmd.rs` (over `crates/tools/workspace`; [studio-redesign.md](../studio/studio-redesign.md), "Packages") |
| `sandbox explain` | `sandbox_cmd.rs` (the role ladder of a sandbox or mix, `workspace::facets`; [cross-game-data.md](../../dev/cross-game-data.md)) |
| `games list`, `games explain [GAME|CAPABILITY]` | `games_cmd.rs` (each registered game's answer to every capability, `game_registry`; [game-capabilities.md](../../dev/game-capabilities.md)) |
| `firefight kit` | `firefight_cmd.rs` |
| `forge build\|check` | `forge_cmd.rs` |
| `maps`, `maps widen`, `tags`, `tag` | `maps.rs` (`maps widen` writes a map's wide twin, its sections, collision and path refs, over `level_geo::twin::write` and `sim_collision_bridge::wide_twin`; [wide-geometry.md](../../engine/wide-geometry.md), "The twin"), `tag_repo_cmd.rs` (`tags extract\|build`), `tag_project_cmd.rs` (`tags project\|edits`) |
| `map testbuild` | `map_testbuild.rs` |
| `cache export\|check\|import\|info` | `cache_cmd.rs`, `cache_vista_mcc.rs`, `cache_import.rs`, `cache_info.rs` (over `tags::cache_export`, `vista_mcc_tags::export`, `vista_mcc_tags::import` and `vista-mcc-map`; [vista-import.md](../../formats/map/vista-import.md), [vista-mcc-container.md](../../formats/map/vista-mcc-container.md), [cache-targets.md](../../formats/map/cache-targets.md)) |
| `testmap` | `testmap_cmd.rs` |
| `collision`, `superbounce scan`, `playspace`, `hud preview\|sheet` | `collision.rs`, `superbounce_cmd.rs`, `playspace_cmd.rs`, `hud_cmd.rs` |
| `playspace terrain` | `playspace_terrain.rs` (over `pathfind::terrain` and the Director's `retail_disc` sampler; [retail-ground.md](../studio-director/retail-ground.md)) |
| `building report` | `building_cmd.rs`, `building_sheet.rs` (over `building-kit` and `level-read`; [building-pieces.md](../../tools/building-kit/building-pieces.md), "The disc report") |
| `building make` | `building_make.rs`, `building_hand.rs` (new buildings from a style's own structures, over `building-chunks` and `level-read`; [building-chunks.md](../../tools/building-chunks/building-chunks.md), "Making from the disc") |
| `building make` | `building_make.rs` (new buildings from a style's own structures, over `building-chunks` and `level-read`; [building-chunks.md](../../tools/building-chunks/building-chunks.md), "Making from the disc") |
| `building report` | `building_cmd.rs`, `building_sheet.rs` (over `building-kit` and `level-read`; [building-tool.md](../studio/building-tool.md), "The disc report") |
| `building make` | `building_make.rs` (new buildings from a style's own structures, over `building-chunks` and `level-read`; [building-tool.md](../studio/building-tool.md), "Making from the disc") |
| `building make` | `building_make.rs` (new buildings from a style's own structures, over `building-chunks`; [building-tool.md](../studio/building-tool.md), "Making from the disc") |
| `recipe share\|build\|show` | `recipe_cmd.rs` (a map others build from its recipe, over `starter_map::shared`; [shared-recipes.md](../studio/shared-recipes.md)) |
| `structures find\|show` | `structures_cmd.rs`, `structures_sheet.rs` (over `structure-pack` and `level-read`; [structure-pack.md](../studio/structure-pack.md), "Finding structures") |
| `playspace slopes` | `playspace_slopes.rs` (each level's outdoor ground by kind and slope, numbers only; [ground.md](../studio/ground.md), "Looks") |
| `playspace grounds` | `playspace_grounds.rs` (the materials Studio's ground is made of, at the size they have on their own levels; [ground.md](../studio/ground.md), "What it is made of") |
| `palettes list` | `palettes_cmd.rs` (over `level_read::palettes` and `level-palettes`; [level-palettes.md](../studio/level-palettes.md), "The command") |
| `siege layout` | `siege_cmd.rs` (docs/formats/rules/rules-engine.md, "Siege layouts") |
| `object`, `strings`, `effect`, `lights`, `shader`, `hs` | `object.rs`, `strings.rs`, `effects.rs`, `lights.rs`, `shader.rs`, `scripts.rs` |
| `hs lsp` | `hs_lsp.rs` (over `hs::ide`), `studio_link.rs` (the editor commands' calls to Studio) |
| `extract-shaders` | `extract_shaders.rs` |
| `sound`, `anim` | `sound.rs`, `anim.rs` |

Three subcommands of those stay in `h2` (`tools::forwards`): `h2 maps
install`, which runs the game's own installer (`boot::new_maps`,
`crates/apps/cli/src/maps.rs`), `h2 forge looks`, which reads the disc
the way Live's art extractor does (`crates/apps/cmd-live/src/forge_looks.rs`),
and `h2 package prepare`, which runs the packages' `convert` items with the
Halo 1, Halo 3 and Map Pack converters (`crates/apps/cli/src/package_prepare.rs`
over `crates/apps/ark-install/src/prepare.rs`).

`cli-common` holds what both binaries use: the default disc (`$H2_DISC`,
else the Halo 2 `.iso` in the checkout's `disc/`), opening a disc image or
its maps (`open_iso`, `load_xbe`, `load_map`, `disc_map`) and the
no-clobber output directory every exporter writes through (`safe_out`).
Opening a disc registers it with `safe_out` in either binary.

Building and installing:

- `cargo h2-tools <tool> ...` (`.cargo/config.toml`) builds and runs only
  `h2-tools`. `cargo h2 <tool> ...` builds `h2` first, then the tools
  ([build-speed.md](../../dev/build-speed.md), "The offline tools in their
  own binary").
- `cargo install --locked --path crates/apps/cli` and `cargo install
  --locked --path crates/apps/h2-tools` put both in `~/.cargo/bin`
  ([building.md](../cli/building.md)).
- Buck builds `//crates/apps/cli:h2` and `//crates/apps/h2-tools:h2-tools`
  ([buck.md](../../dev/buck.md)).

## Rules and limits

- The `h2` binary owns offline commands that share modules with runtime
  commands. They include `bitmap` (its reader is shared with `lighting`), `lighting`
  (Live's sky and the input crate), `font` and `ui` (`boot`'s icons and screens),
  `movies` (the Theater export), `import halo1`, `import halo3`, `h1` and `parity` (the
  importer `h2 play` runs), `import-mappack` (the kernel's content
  signature, and `h2 play`), `bots nav`, `server-map`, `info`, `ls`,
  `extract`, `extract-xbe`, `disasm`, `analyze`, `fpstats` and `symbols`
  (parsed with `lift` and `emit` in `main.rs`).
- `h2` with only the `host` feature (the dedicated host) forwards the same
  commands; the host container ships no `h2-tools`, and none of its
  commands are tools.
- `cargo h2 <tool>` uses the `play` profile for both binaries. For a custom
  profile outside `dev`, `play` and `release`, invoke `h2-tools` with the
  profile directly. Cargo reads `CARGO_TARGET_DIR` from the environment.

## Not verified

- That `exec` keeps `h2 rules lsp` and `h2 hs lsp` working from VS Code and Zed: the
  forwarding test checks the words and exit status with a script, not an
  editor session.
- The Windows path (wait, then exit with the tool's status) has no test.

## Related

- [building.md](../cli/building.md): `cargo h2` and installing.
- [build-speed.md](../../dev/build-speed.md): why the tools are a binary of
  their own.
- [rules-editors.md](../../formats/rules/rules-editors.md): the editors that start
  `h2 rules lsp` and `h2 hs lsp`.
