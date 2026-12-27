//! `h2-tools`: the offline map, tag and script tools. They read and write
//! map, tag, script and disc files. `h2 <tool> ...` runs the separate tool
//! binary with the same words
//! (crates/apps/cli/src/tools.rs, docs/apps/h2-tools/cli-tools.md).

// The tag definitions for this crate's tests (`tags::defs::install`), and
// the games, as `main` registers them.
#[cfg(test)]
fn install_for_tests(files: tags::defs::Files) {
    tags::defs::install(files);
    games_cmd::register();
}
#[cfg(test)]
tag_defs_data::install_for_tests!(crate::install_for_tests);

use anyhow::Result;
use cli_common::{default_disc, load_xbe, open_iso, safe_out};

mod anim;
mod anim_usage;
mod building_cmd;
mod building_hand;
mod building_make;
mod building_sheet;
mod building_stand;
mod cache_cmd;
mod cache_import;
mod cache_info;
mod cache_vista_mcc;
mod collision;
mod effects;
mod extract_shaders;
mod firefight_cmd;
mod forge_cmd;
mod games_cmd;
mod help_index;
mod hs_lsp;
mod hud_cmd;
mod lights;
mod map_testbuild;
mod maps;
mod object;
mod package_cmd;
mod palettes_cmd;
mod playspace_cmd;
mod playspace_interiors;
mod playspace_grounds;
mod playspace_slopes;
mod playspace_terrain;
mod recipe_cmd;
mod rules_cmd;
mod rules_editors;
mod rules_lsp;
mod sandbox_cmd;
mod scripts;
mod shader;
mod siege_cmd;
mod strings;
mod structures_cmd;
mod structures_pack;
mod structures_sheet;
mod sound;
mod sound_usage;
mod studio_link;
mod superbounce_cmd;
mod tag_project_cmd;
mod tag_repo_cmd;
mod testmap_cmd;
mod variants_cmd;

fn main() -> Result<()> {
    // The tag definitions, before any command reads one.
    tags::defs::install(tag_defs_data::FILES);
    // The games' manifests: a level build asks the Weapons axis's game
    // whether the match dual wields, and a sandbox file names its games by
    // their keys (docs/dev/game-capabilities.md).
    games_cmd::register();
    let mut args = std::env::args().skip(1);
    let Some(mut cmd) = args.next() else {
        help_index::print_index(false)
    };
    let mut rest: Vec<String> = args.collect();
    if cmd == "help" {
        // `help COMMAND...` is `COMMAND... --help`; bare `help` is the list.
        let mut words = help_index::help_command(rest)?.into_iter();
        cmd = words.next().unwrap_or_default();
        rest = words.collect();
    }
    match cmd.as_str() {
        "-h" | "--help" => help_index::print_index(false),
        "rules" => rules_cmd::run(rest),
        "variants" => variants_cmd::run(rest),
        "firefight" => firefight_cmd::run(rest),
        "forge" => forge_cmd::run(rest),
        "package" => package_cmd::run(rest),
        "sandbox" => sandbox_cmd::run(rest),
        "games" => games_cmd::run(rest),
        "map" => map_testbuild::run(rest),
        "cache" => cache_cmd::run(rest),
        "testmap" => testmap_cmd::run(rest),
        "tags" if tag_repo_cmd::handles(&rest) => tag_repo_cmd::run(rest),
        "tags" if tag_project_cmd::handles(&rest) => tag_project_cmd::run(rest),
        "maps" | "tags" | "tag" => maps::run(&cmd, rest),
        "sound" => sound::run(rest),
        "anim" => anim::run(rest),
        "collision" => collision::run(rest),
        "superbounce" => superbounce_cmd::run(rest),
        "playspace" => playspace_cmd::run(rest),
        "building" => building_cmd::run(rest),
        "structures" => structures_cmd::run(rest),
        "recipe" => recipe_cmd::run(rest),
        "palettes" => palettes_cmd::run(rest),
        "siege" => siege_cmd::run(rest),
        "hud" => hud_cmd::run(rest),
        "object" => object::run(rest),
        "strings" => strings::run(rest),
        "effect" => effects::run(rest),
        "lights" => lights::run(rest),
        "shader" => shader::run(rest),
        "hs" => scripts::run(rest),
        "extract-shaders" => extract_shaders::run(rest),
        _ => Err(help_index::unknown_command(&cmd)),
    }
}
